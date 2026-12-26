// implements: github-reads
//! What GitHub says about each open pull request that the domain does not keep: its
//! title, checks and whether it merges cleanly. Refreshed in the background and read from
//! memory, so a client's poll never waits on `gh`.
use crate::locks::Poisonable as _;
use alondra_domain_model::{
    Actor, AgentId, Command, CommandEnvelope, DeliveryTarget, DomainError, DomainState, Instruction, InteractionPayload,
    PrState, PullRequest, PROTOCOL_VERSION,
};
use alondra_core::pr::Check;
use alondra_view_model::{LiveCheck, LivePullRequest};
use alondra_view_model::pr_images::{PrImage, Shown};
use alondra_engine_ports::github::{GhFailure, GitHubImages, PrFacts};
use alondra_engine_ports::github_reads::afresh;
use crate::views::observation::{Observation as ViewObservation, Metric};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub use alondra_engine_ports::github::{PrView, ViaGh};
#[cfg(test)]
pub(crate) use alondra_engine_ports::github::Viewed;

/// GitHub as a test sets it: `None` is GitHub not answering.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct FakePrView(pub Mutex<Option<Value>>, Mutex<Option<alondra_engine_ports::github_limit::RateLimit>>);

#[cfg(test)]
impl FakePrView {
    pub(crate) fn answer(&self, view: Option<Value>) {
        *self.0.lock().unwrap() = view;
    }
    /// GitHub holds the reads of pull requests for `limit`.
    pub(crate) fn limit(&self, limit: alondra_engine_ports::github_limit::RateLimit) {
        *self.1.lock().unwrap() = Some(limit);
    }
}

#[cfg(test)]
impl PrView for FakePrView {
    /// An answer that does not say which pull request it is answers as GitHub does: the one at
    /// the address asked, whose database id is its number.
    fn view<'a>(&'a self, url: &'a str) -> Viewed<'a> {
        let view = self.0.lock().unwrap().clone().map(|mut view| {
            if view.get("url").is_none() && let Some(number) = url.rsplit('/').next() {
                view["url"] = Value::from(url);
                view["fullDatabaseId"] = Value::from(number);
                view["id"] = Value::from(format!("PR_{number}"));
            }
            view
        });
        Box::pin(async move { view })
    }
    fn limited(&self) -> Option<alondra_engine_ports::github_limit::RateLimit> {
        self.1.lock().unwrap().clone().filter(|limit| limit.left().is_some())
    }
}

struct PrViewObserver(Arc<dyn PrView>);

impl PrViewObserver {
    /// The facts in `view`, what GitHub answered for the pull request at `url`; asked over REST when
    /// it is nothing.
    async fn facts(&self, url: &str, view: Option<Value>) -> Result<PrFacts, GhFailure> {
        let answer = match view {
            Some(answer) => Some(answer),
            None => self.0.view_over_rest(url).await,
        };
        let answer = answer.ok_or_else(|| match self.0.limited() {
            Some(limit) => GhFailure::RateLimited(limit),
            None => GhFailure::Unreadable("GitHub did not report the pull request".to_owned()),
        })?;
        alondra_engine_ports::github::pr_facts(&answer).map_err(GhFailure::Unreadable)
    }
}

impl alondra_engine_ports::github::PrObserver for PrViewObserver {
    fn observe<'a>(&'a self, host: &'a str, repository: &'a str, number: u64) -> alondra_engine_ports::github::Observed<'a> {
        Box::pin(async move {
            let url = alondra_engine_ports::github::pr_url(host, repository, number);
            let view = self.0.view(&url).await;
            self.facts(&url, view).await
        })
    }
    fn observe_many<'a>(&'a self, host: &'a str, repository: &'a str, numbers: &'a [u64]) -> alondra_engine_ports::github::ObservedMany<'a> {
        Box::pin(async move {
            let mut observed = Vec::with_capacity(numbers.len());
            for (number, view) in self.0.view_many(host, repository, numbers).await {
                let url = alondra_engine_ports::github::pr_url(host, repository, number);
                observed.push((number, self.facts(&url, view).await));
            }
            Ok(observed)
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(crate) struct Details {
    pub title: Option<String>,
    pub body: Option<String>,
    pub head_ref: Option<String>,
    pub head_sha: Option<String>,
    pub base_ref: Option<String>,
    pub checks: Vec<Check>,
    pub additions: u64,
    pub deletions: u64,
    pub changed_files: u64,
    pub conflicts: bool,
    pub mergeability_unknown: bool,
    /// The images of `body` as the daemon brought them from GitHub.
    pub images: Vec<PrImage>,
    pub draft: bool,
    /// GitHub's `BLOCKED`: something other than conflicts stops the merge, such as a required review.
    pub blocked: bool,
    #[serde(skip)]
    observed_at: Option<i64>,
}

/// Whether a PR merges into its base, as far as GitHub has told us.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Merge {
    Clean,
    Conflicts,
    Unknown,
}

const CLEAN_CACHE_MILLIS: i64 = 60_000;

impl Details {
    fn into_live(self) -> LivePullRequest {
        LivePullRequest {
            title: self.title,
            body: self.body,
            head_ref: self.head_ref,
            base_ref: self.base_ref,
            checks: self.checks.into_iter().map(|check| LiveCheck {
                name: check.name,
                state: match check.state {
                    alondra_core::pr::CheckState::Passed => alondra_view_model::CheckState::Pass,
                    alondra_core::pr::CheckState::Failed => alondra_view_model::CheckState::Fail,
                    alondra_core::pr::CheckState::Running | alondra_core::pr::CheckState::Other => alondra_view_model::CheckState::Pending,
                },
            }).collect(),
            additions: self.additions,
            deletions: self.deletions,
            changed_files: self.changed_files,
            fetched: true,
            draft: self.draft,
            blocked: self.blocked,
            mergeability_unknown: self.mergeability_unknown,
            conflicts: self.conflicts,
            images: self.images,
            ..Default::default()
        }
    }

    fn fresh_at(&self, now: i64) -> bool {
        self.observed_at.and_then(|at| now.checked_sub(at))
            .is_some_and(|age| (0..CLEAN_CACHE_MILLIS).contains(&age))
    }

    fn matches_revision(&self, head: &str, base: &str) -> bool {
        self.head_sha.as_deref() == Some(head) && self.base_ref.as_deref() == Some(base)
    }

    fn merge(&self) -> Merge {
        if self.conflicts {
            Merge::Conflicts
        } else if self.mergeability_unknown {
            Merge::Unknown
        } else {
            Merge::Clean
        }
    }
}

#[derive(Default)]
pub(crate) struct PrDetails {
    observation: ViewObservation,
    /// A holder that panics leaves it whole, so it is recovered: a cache of GitHub reads the next
    /// refresh writes again.
    cache: Mutex<Observations>,
    refresh: tokio::sync::Mutex<()>,
    #[cfg(test)]
    clock: Mutex<Option<Arc<dyn Fn() -> i64 + Send + Sync>>>,
}

#[derive(Default)]
struct Observations {
    next: u64,
    changes: u64,
    entries: BTreeMap<String, Observation>,
}

#[derive(Default)]
struct Observation {
    accepted: u64,
    details: Option<Details>,
    images: Option<Images>,
    /// The head and base whose conflicts are only in derived files, which Alondra resolves itself.
    only_derived: Option<(String, String)>,
}

impl Observation {
    fn effective(&self) -> Option<Details> {
        let mut details = self.details.clone()?;
        match self.images.as_ref() {
            Some(images) if images.read > self.accepted && !images.brought.is_empty() => {
                details.body = Some(images.body.clone());
                details.images = images.brought.clone();
            }
            Some(images) if details.body.as_deref() == Some(images.body.as_str()) => details.images = images.brought.clone(),
            _ => {}
        }
        Some(details)
    }

    /// The details as the user sees them: a conflict only in derived files is not one for them.
    fn live(&self) -> Option<LivePullRequest> {
        let mut details = self.effective()?;
        if self.only_derived.as_ref().is_some_and(|(head, base)| details.matches_revision(head, base)) {
            details.conflicts = false;
        }
        Some(details.into_live())
    }
}

/// The images brought for one description at one head, read by request `read`.
struct Images {
    body: String,
    head: String,
    brought: Vec<PrImage>,
    retry: bool,
    read: u64,
}

fn is_missing(image: &PrImage) -> bool {
    matches!(&image.shown, Shown::Unavailable { problem, .. } if problem.missing())
}

impl PrDetails {
    pub(crate) fn observed(observation: ViewObservation) -> Self {
        Self { observation, ..Self::default() }
    }

    fn now(&self) -> i64 {
        #[cfg(test)]
        if let Some(clock) = self.clock.lock_or_recover("the pull request clock").clone() { return clock(); }
        alondra_core::now_millis()
    }

    /// Grows whenever the details any pull request shows change.
    pub(crate) fn version(&self) -> u64 {
        self.cache.lock_or_recover("the pull request details").changes
    }

    pub(crate) fn get(&self, pr_id: &str) -> Option<Details> {
        let cache = self.cache.lock_or_recover("the pull request details");
        cache.entries.get(pr_id)?.effective()
    }

    pub(crate) fn live(&self, pr_id: &str) -> LivePullRequest {
        let cache = self.cache.lock_or_recover("the pull request details");
        cache.entries.get(pr_id).and_then(Observation::live).unwrap_or_default()
    }

    /// Brings from GitHub the images of each open pull request's description not brought yet.
    pub(crate) async fn bring_images(&self, state: &DomainState, github: &dyn GitHubImages, home: &std::path::Path) {
        for pr in state.pull_requests.values().filter(|pr| pr.is_tracked() && pr.state == PrState::Open) {
            self.bring(pr, github, home).await;
        }
    }

    /// The images of `pr`'s description as last read, brought now when they were not yet.
    async fn bring(&self, pr: &PullRequest, github: &dyn GitHubImages, home: &std::path::Path) -> Vec<PrImage> {
        let (body, head, read) = {
            let cache = self.cache.lock_or_recover("the pull request details");
            let Some(entry) = cache.entries.get(&pr.id.0) else { return vec![] };
            let Some(details) = entry.details.as_ref() else { return vec![] };
            let Some(body) = details.body.clone() else { return vec![] };
            (body, details.head_sha.clone().unwrap_or_else(|| pr.head.clone()), entry.accepted)
        };
        self.bring_for(pr, &body, &head, read, github, home, false).await
    }

    /// The images of `body`, a description of `pr` at `head` read by request `read`, kept for the
    /// clients: a description read after the details shows in their place until they read it too.
    /// With `missing_again`, an image that did not exist is looked for again: its branch may have it now.
    #[allow(clippy::too_many_arguments)]
    async fn bring_for(&self, pr: &PullRequest, body: &str, head: &str, read: u64, github: &dyn GitHubImages, home: &std::path::Path, missing_again: bool) -> Vec<PrImage> {
        let target = alondra_engine_ports::pr_images::Target { host: &pr.host, repository: &pr.repository, number: pr.number, head };
        let known: BTreeMap<String, Shown> = {
            let cache = self.cache.lock_or_recover("the pull request details");
            let images = cache.entries.get(&pr.id.0).and_then(|entry| entry.images.as_ref());
            if let Some(images) = images.filter(|images| images.body == body && images.head == head && !images.retry && images.read >= read && !(missing_again && images.brought.iter().any(is_missing))) {
                return images.brought.clone();
            }
            let brought: Vec<PrImage> = images.iter().flat_map(|images| &images.brought).filter(|image| !(missing_again && is_missing(image))).cloned().collect();
            alondra_engine_ports::pr_images::lasting(&target, &brought, images.is_some_and(|images| images.head == head))
        };
        let brought = alondra_engine_ports::pr_images::bring(github, home, &target, body, &known).await;
        let mut cache = self.cache.lock_or_recover("the pull request details");
        let Some(entry) = cache.entries.get_mut(&pr.id.0) else { return brought.images };
        if entry.images.as_ref().is_some_and(|images| images.read > read) {
            return brought.images;
        }
        let changed = entry.images.as_ref().is_none_or(|images| images.body != body || images.brought != brought.images);
        entry.images = Some(Images { body: body.to_owned(), head: head.to_owned(), brought: brought.images.clone(), retry: brought.retry, read });
        if changed { cache.changes += 1; }
        brought.images
    }

    fn begin(&self, pr_id: &str) -> u64 {
        let mut cache = self.cache.lock_or_recover("the pull request details");
        cache.next = cache.next.checked_add(1).expect("pull request observation counter exhausted");
        let request = cache.next;
        cache.entries.entry(pr_id.to_owned()).or_default();
        request
    }

    fn complete(&self, pr_id: &str, request: u64, mut details: Details) -> bool {
        let mut cache = self.cache.lock_or_recover("the pull request details");
        let Some(entry) = cache.entries.get_mut(pr_id).filter(|entry| entry.accepted <= request) else {
            self.observation.add(Metric::PrRejected, 1);
            return false;
        };
        let before = entry.live();
        entry.accepted = request;
        details.observed_at = Some(self.now());
        entry.details = Some(details);
        self.observation.add(Metric::PrAccepted, 1);
        if entry.live() != before {
            cache.changes += 1;
            self.observation.add(Metric::PrVisibleChanged, 1);
        } else {
            self.observation.add(Metric::PrVisibleUnchanged, 1);
        }
        true
    }

    /// Notes whether the conflicts of `pr` with its base are only in derived files.
    fn note_derived_conflicts(&self, pr: &PullRequest, only_derived: bool) {
        let mut cache = self.cache.lock_or_recover("the pull request details");
        let Some(entry) = cache.entries.get_mut(&pr.id.0) else { return };
        let before = entry.live();
        entry.only_derived = only_derived.then(|| (pr.head.clone(), pr.base.clone()));
        if entry.live() != before { cache.changes += 1; }
    }

    #[cfg(test)]
    pub(crate) fn record(&self, pr_id: &str, details: Details) {
        self.complete(pr_id, self.begin(pr_id), details);
    }

    fn keep_only(&self, state: &DomainState) {
        let mut cache = self.cache.lock_or_recover("the pull request details");
        let before = cache.entries.len();
        cache.entries.retain(|id, _| state.pull_requests.iter().any(|(pr, record)| &pr.0 == id && record.is_tracked()));
        if cache.entries.len() != before { cache.changes += 1; }
    }

    /// Reads again the pull requests Alondra follows: one call per repository when the source
    /// reads a repository's pull requests together, otherwise one per pull request.
    pub(crate) async fn refresh(&self, state: &DomainState, source: &dyn PrView) {
        let _refresh = self.refresh.lock().await;
        self.keep_only(state);
        alondra_engine_ports::github::refresh_details(state, source, |pr| self.begin(&pr.id.0), |pr, request, view| {
            self.complete(&pr.id.0, request, parse(&pr.id.0, pr.number, &view));
        }).await;
    }
}

impl super::Client {
    /// GitHub as the root registered it.
    pub(crate) fn github_port(&self) -> alondra_engine_ports::github::GitHub {
        (*self.domain.ports().github()).clone()
    }

    pub fn use_pr_view(&self, view: Arc<dyn PrView>) {
        *self.pr_view.lock_or_recover("the pull request view") = Some(view);
    }

    pub(crate) fn pr_view(&self) -> Arc<dyn PrView> {
        let given = self.pr_view.lock_or_recover("the pull request view").clone();
        given.unwrap_or_else(|| Arc::new(ViaGh(self.github_port().reads)))
    }

    pub fn use_pr_merger(&self, github: Arc<dyn alondra_engine_ports::github::PrMerger>) {
        *self.pr_merger.lock_or_recover("the pull request merger") = Some(github);
    }

    pub(crate) fn pr_merger(&self) -> Arc<dyn alondra_engine_ports::github::PrMerger> {
        let given = self.pr_merger.lock_or_recover("the pull request merger").clone();
        given.unwrap_or_else(|| self.github_port().merger)
    }

    pub fn use_pr_images(&self, github: Arc<dyn GitHubImages>) {
        *self.pr_images.lock_or_recover("the pull request images") = Some(github);
    }

    fn pr_images(&self) -> Arc<dyn GitHubImages> {
        let given = self.pr_images.lock_or_recover("the pull request images").clone();
        given.unwrap_or_else(|| self.github_port().images)
    }

    pub(crate) async fn bring_pr_images(&self, state: &DomainState) {
        let github = self.pr_images();
        self.details.bring_images(state, &*github, &self.home).await;
    }

    /// The images `pr`'s description cites that do not exist where it says, read from GitHub now:
    /// the description may have changed a moment ago.
    async fn missing_images(&self, pr: &PullRequest) -> Vec<PrImage> {
        let view = self.pr_view();
        let url = alondra_engine_ports::github::pr_url(&pr.host, &pr.repository, pr.number);
        let read = self.details.begin(&pr.id.0);
        let Some(answer) = view.view(&url).await else { return vec![] };
        let fresh = parse(&pr.id.0, pr.number, &answer);
        let Some(body) = fresh.body else { return vec![] };
        let head = fresh.head_sha.unwrap_or_else(|| pr.head.clone());
        let github = self.pr_images();
        self.details.bring_for(pr, &body, &head, read, &*github, &self.home, true).await.into_iter().filter(is_missing).collect()
    }

    /// Whether `pr` merges at `head`, asked up to `attempts` times while GitHub is still computing.
    /// A recent clean answer for this head and base is trusted; a conflict or unknown is asked again, since a
    /// base that moved can clear either without a new head.
    pub(crate) async fn merge_state(&self, pr: &PullRequest, head: &str, attempts: usize, pause: Duration) -> Merge {
        if self.details.get(&pr.id.0)
            .is_some_and(|details| details.matches_revision(head, &pr.base) && details.merge() == Merge::Clean && details.fresh_at(self.details.now()))
        {
            return Merge::Clean;
        }
        self.ask_merge_state(pr, head, attempts, pause).await
    }

    /// `merge_state` without trusting an answer read before this call: a presentation counts only
    /// what is read for it.
    async fn ask_merge_state(&self, pr: &PullRequest, head: &str, attempts: usize, pause: Duration) -> Merge {
        let view = self.pr_view();
        let url = alondra_engine_ports::github::pr_url(&pr.host, &pr.repository, pr.number);
        for attempt in 0..attempts {
            if attempt > 0 {
                alondra_core::clock::sleep(pause).await;
            }
            let request = self.details.begin(&pr.id.0);
            let read = view.view(&url);
            let answer = if attempt > 0 { afresh(read).await } else { read.await };
            let Some(answer) = answer else { return Merge::Unknown };
            let details = parse(&pr.id.0, pr.number, &answer);
            if !details.matches_revision(head, &pr.base) { continue; }
            let merge = details.merge();
            if !self.details.complete(&pr.id.0, request, details) {
                if merge == Merge::Unknown { continue; }
                let Some(latest) = self.details.get(&pr.id.0).filter(|details| details.matches_revision(head, &pr.base)) else {
                    return Merge::Unknown;
                };
                let accepted = latest.merge();
                if latest.fresh_at(self.details.now()) && accepted != Merge::Unknown { return accepted; }
                return if merge == Merge::Conflicts { Merge::Conflicts } else { Merge::Unknown };
            }
            if merge != Merge::Unknown {
                return merge;
            }
        }
        Merge::Unknown
    }

    /// A node presenting a PR that GitHub says conflicts is told to resolve it first: the card and
    /// its push would only reach the user to be handed back a minute later.
    pub(crate) async fn verify_presentation(&self, command: &Command) -> Result<(), DomainError> {
        let Command::PresentResult { task_id, targets, interaction_id, .. } = command else { return Ok(()) };
        let state = self.domain.state();
        if state.interactions.contains_key(interaction_id) {
            return Ok(());
        }
        for target in &state.with_open_prs(task_id, targets) {
            let DeliveryTarget::PullRequest { pr_id, head } = target else { continue };
            let Some(pr) = state.pull_requests.get(pr_id).filter(|pr| pr.state == PrState::Open) else { continue };
            let head = if head.is_empty() { &pr.head } else { head };
            if *head != pr.head {
                continue;
            }
            let conflicts = self.ask_merge_state(pr, head, PRESENT_ATTEMPTS, PRESENT_PAUSE).await == Merge::Conflicts;
            let only_derived = conflicts && self.conflicts_only_in_derived_files(pr).await;
            self.details.note_derived_conflicts(pr, only_derived);
            if conflicts && !only_derived {
                return Err(conflicts_refusal(&state, task_id, pr));
            }
            let missing = self.missing_images(pr).await;
            if !missing.is_empty() {
                return Err(DomainError::new("pr_images_missing", missing_images_text(pr, &missing)));
            }
            if let Ok(mut verdict) = self.pr_merger().verdict(pr).await {
                if verdict.conflicts() && (only_derived || self.conflicts_only_in_derived_files(pr).await) {
                    verdict = alondra_domain_model::MergeVerdict::mergeable();
                }
                let refusal = verdict_refusal(&state, task_id, pr, &verdict);
                let _ = self.api.pull_requests.record_verdict(&*self.domain, pr, verdict);
                if let Some(refusal) = refusal {
                    return Err(refusal);
                }
            }
        }
        Ok(())
    }

    /// Each delivered pull request whose conflicts merging would not resolve goes back to its node.
    pub(crate) async fn hand_back_what_merging_leaves(&self) {
        let only_derived = self.derived_only_conflicts().await;
        hand_back_conflicts_except(&*self.domain, &self.details, &alondra_core::config::user_name(), &only_derived);
    }

    /// Whether merging `pr` resolves its conflicts, all in derived files: it is then delivered as the
    /// node pushed it, and the merge queue brings it up to date once the user accepts it.
    pub(crate) async fn conflicts_only_in_derived_files(&self, pr: &PullRequest) -> bool {
        let (view, merger) = (self.pr_view(), self.pr_merger());
        let url = alondra_engine_ports::github::pr_url(&pr.host, &pr.repository, pr.number);
        let branches = Box::pin(async move {
            let facts = alondra_engine_ports::github::pr_facts(&view.view(&url).await?).ok()?;
            let default = merger.default_branch(pr).await.ok()?;
            Some(alondra_engine_ports::domain_api::RemoteBranches { head: facts.identity?.head_ref, default })
        });
        self.api.pull_requests.conflicts_only_in_derived_files(&*self.domain, pr, branches).await
    }

    /// The delivered pull requests the user has not accepted whose conflicts with their base are only
    /// in derived files: their conflict is not the node's, and they stay as the node pushed them.
    async fn derived_only_conflicts(&self) -> std::collections::BTreeSet<alondra_domain_model::PrId> {
        let mut only_derived = std::collections::BTreeSet::new();
        let state = self.domain.state();
        for pr in state.pull_requests.values().filter(|pr| pr.state == PrState::Open) {
            let conflicting = self.details.get(&pr.id.0).is_some_and(|details| details.conflicts && details.matches_revision(&pr.head, &pr.base));
            if !conflicting {
                continue;
            }
            let Some(presentation) = crate::views::actions::pr_presentation(&state, pr) else { continue };
            let InteractionPayload::Delivery { acceptance, .. } = &presentation.payload else { continue };
            if acceptance.as_ref().is_some_and(|acceptance| acceptance.valid) || state.handed_back(presentation).is_some() || conflicts_sent(&state, pr) {
                continue;
            }
            let derived = self.conflicts_only_in_derived_files(pr).await;
            self.details.note_derived_conflicts(pr, derived);
            if derived {
                only_derived.insert(pr.id.clone());
            }
        }
        only_derived
    }

    /// A node presenting a result is judged on every PR of its task, the ones it just opened too.
    pub(crate) async fn catch_up_task(&self, agent_id: &AgentId, command: &Command) -> Result<(), DomainError> {
        let Command::PresentResult { task_id, interaction_id, is_final, .. } = command else { return Ok(()) };
        if self.domain.state().interactions.contains_key(interaction_id) {
            return Ok(());
        }
        let source = PrViewObserver(self.pr_view());
        let github = self.domain.ports().port::<alondra_engine_ports::github::GitHub>()
            .ok_or_else(|| DomainError::new("github_unreachable", "Alondra has no GitHub to confirm the task's pull requests"))?;
        if let Err(error) = self.api.pull_requests.catch_up_task(&*self.domain, &github, &source, task_id, *is_final).await {
            log!("could not read the PRs of {task_id} from GitHub: {error:#}");
            if let Some(held) = self.held_back(agent_id, command) {
                return Err(held);
            }
            return Err(DomainError::new("github_unreachable", "GitHub could not confirm the task's pull requests: present the result again when it answers"));
        }
        if *is_final && self.domain.state().tasks.get(task_id).is_some_and(|task| !task.opened_prs.is_empty())
            && let Some(held) = self.held_back(agent_id, command)
        {
            return Err(held);
        }
        Ok(())
    }

    /// The refusal of the final result `command` of `agent_id` while GitHub's rate limit holds what it is
    /// judged on: its task waits for GitHub, or the refusal says when to present it again. None when no
    /// limit holds the reads of pull requests.
    pub(crate) fn held_back(&self, agent_id: &AgentId, command: &Command) -> Option<DomainError> {
        let Command::PresentResult { task_id, interaction_id, is_final: true, .. } = command else { return None };
        let limit = self.pr_view().limited()?;
        let (until, left) = (limit.resumes_utc()?, limit.left()?);
        let next = match self.api.runtime.execute_system(&*self.domain,
            Command::RecordGithubWait { task_id: task_id.clone(), agent_id: agent_id.clone(), delivery: interaction_id.clone() }) {
            Ok(()) => "end your turn, and Alondra tells you when GitHub answers so you present the result again".to_owned(),
            Err(error) => {
                log!("{task_id} does not wait for GitHub: {error}");
                format!("present the result again after {until}")
            }
        };
        Some(DomainError::new("github_unreachable", format!("GitHub's rate limit holds Alondra's reads of pull requests until {until} \
            (in {} s), so the task's pull requests could not be confirmed and nothing was presented: {next}", left.as_secs())))
    }

    /// A node presenting a head Alondra has not seen has usually just pushed it, before the
    /// watcher's next round: Alondra asks GitHub for the PR and records what it reports, so the
    /// domain judges the head against the PR's real commit. GitHub can take a moment to move the
    /// PR after a push, so it is asked again while it still reports another commit.
    /// The commit GitHub reports each open pull request of `task` has its base branch at.
    pub(crate) async fn base_heads(&self, task: &alondra_domain_model::TaskId) -> std::collections::BTreeMap<alondra_domain_model::PrId, alondra_engine_ports::spec_reading::GitHubBase> {
        let state = self.domain.state();
        let (view, merger) = (self.pr_view(), self.pr_merger());
        let mut heads = std::collections::BTreeMap::new();
        let Some(task) = state.tasks.get(task) else { return heads };
        for pr in state.open_prs(task) {
            let url = alondra_engine_ports::github::pr_url(&pr.host, &pr.repository, pr.number);
            let answer = match view.view(&url).await {
                Some(answer) => Some(answer),
                None => view.view_over_rest(&url).await,
            };
            let Some(facts) = answer.and_then(|answer| alondra_engine_ports::github::pr_facts(&answer).ok()) else {
                log!("GitHub did not report {}, so its base branch is not read", pr.id);
                continue;
            };
            let Some(tip) = facts.base_head else {
                log!("GitHub did not report the commit of the base branch of {}", pr.id);
                continue;
            };
            let default_branch = match merger.default_branch(pr).await {
                Ok(default_branch) => default_branch,
                Err(error) => {
                    log!("GitHub did not report the default branch of {}: {error}", pr.repository);
                    continue;
                }
            };
            heads.insert(pr.id.clone(), alondra_engine_ports::spec_reading::GitHubBase { branch: facts.base, tip, default_branch });
        }
        heads
    }

    pub(crate) async fn catch_up_heads(&self, command: &Command) {
        let Command::PresentResult { targets, interaction_id, .. } = command else { return };
        let state = self.domain.state();
        if state.interactions.contains_key(interaction_id) {
            return;
        }
        let view = self.pr_view();
        for target in targets {
            let DeliveryTarget::PullRequest { pr_id, head } = target else { continue };
            let Some(pr) = state.pull_requests.get(pr_id).filter(|pr| pr.state == PrState::Open) else { continue };
            if head.is_empty() || *head == pr.head {
                continue;
            }
            let url = alondra_engine_ports::github::pr_url(&pr.host, &pr.repository, pr.number);
            for attempt in 0..HEAD_ATTEMPTS {
                if attempt > 0 {
                    alondra_core::clock::sleep(HEAD_PAUSE).await;
                }
                let Some(facts) = afresh(view.view(&url)).await.and_then(|answer| alondra_engine_ports::github::pr_facts(&answer).ok()) else { continue };
                if let Err(error) = self.api.pull_requests.observe(&*self.domain, pr_id, &facts) {
                    log!("could not record what GitHub reports of {}: {error}", pr.id);
                    return;
                }
                if facts.head == *head || facts.state != PrState::Open {
                    break;
                }
            }
        }
    }
}

const PRESENT_ATTEMPTS: usize = 3;
const PRESENT_PAUSE: Duration = Duration::from_secs(2);
const HEAD_ATTEMPTS: usize = 3;
const HEAD_PAUSE: Duration = if cfg!(test) { Duration::ZERO } else { Duration::from_secs(2) };

/// Why a presented PR, in whatever repository, is refused when GitHub's own verdict on merging it
/// now is a conflict or a failing required check: the one read that does not trust an earlier
/// clean answer after the base moved.
fn verdict_refusal(state: &alondra_domain_model::DomainState, task_id: &alondra_domain_model::TaskId, pr: &PullRequest, verdict: &alondra_domain_model::MergeVerdict) -> Option<DomainError> {
    use alondra_domain_model::{MergeBlocker, MergeVerdict};
    let MergeVerdict::Blocked { blockers } = verdict else { return None };
    if verdict.conflicts() {
        return Some(conflicts_refusal(state, task_id, pr));
    }
    let failing: Vec<&str> = blockers.iter().filter_map(|blocker| match blocker {
        MergeBlocker::RequiredCheckFailing { name } => Some(name.as_str()),
        _ => None,
    }).collect();
    (!failing.is_empty()).then(|| DomainError::new("pr_checks_failing", format!(
        "The pull request {} ({}#{}) cannot merge because its required checks fail: {}. Nothing was presented: fix them, push, then present the PR again with present_result and its new head.",
        alondra_engine_ports::github::pr_url(&pr.host, &pr.repository, pr.number), pr.repository, pr.number, failing.join(", "))))
}

/// Why the presentation of `task_id` is refused when its PR `pr` conflicts.
fn conflicts_refusal(state: &alondra_domain_model::DomainState, task_id: &alondra_domain_model::TaskId, pr: &PullRequest) -> DomainError {
    alondra_domain_model::presentation_conflicts(state, task_id, &alondra_engine_ports::github::pr_url(&pr.host, &pr.repository, pr.number), &pr.base)
}

fn missing_images_text(pr: &PullRequest, missing: &[PrImage]) -> String {
    let url = alondra_engine_ports::github::pr_url(&pr.host, &pr.repository, pr.number);
    let mut each: Vec<String> = missing.iter().map(|image| match &image.shown {
        Shown::Unavailable { problem, .. } => format!("{} ({})", image.url, problem.text(alondra_view_model::Lang::En)),
        Shown::Stored { .. } => image.url.clone(),
    }).collect();
    each.dedup();
    let host = alondra_domain_model::normalize_pr_host(&pr.host);
    format!("The description of {url} cites images that do not exist, so nothing was presented: {}. Commit each image to the \
        branch and cite it at the commit you present (https://{host}/{}/blob/<commit>/<path>?raw=true), or take it out of \
        the description with gh pr edit, then present the PR again.", each.join("; "), pr.repository)
}

/// A presented PR that GitHub says conflicts goes back to its Agent with the words of the user's
/// Resolve conflicts, once per head and without a card: the user only hears of it if the Agent
/// asks.
pub(crate) fn hand_back_conflicts(domain: &dyn alondra_engine_ports::Runtime, details: &PrDetails, name: &str) {
    hand_back_conflicts_except(domain, details, name, &std::collections::BTreeSet::new());
}

/// `hand_back_conflicts` for every conflicting pull request but `except`, which Alondra is bringing
/// up to date itself.
fn hand_back_conflicts_except(domain: &dyn alondra_engine_ports::Runtime, details: &PrDetails, name: &str, except: &std::collections::BTreeSet<alondra_domain_model::PrId>) {
    let state = domain.state();
    for pr_id in state.pull_requests.keys().filter(|pr_id| !except.contains(*pr_id)) {
        let state = domain.state();
        let Some(pr) = state.pull_requests.get(pr_id) else { continue };
        if !details.get(&pr.id.0).is_some_and(|details| details.conflicts && details.matches_revision(&pr.head, &pr.base)) || conflicts_sent(&state, pr) {
            continue;
        }
        let Some(presentation) = crate::views::actions::pr_presentation(&state, pr) else { continue };
        let InteractionPayload::Delivery { targets, acceptance, .. } = &presentation.payload else { continue };
        if acceptance.as_ref().is_some_and(|acceptance| acceptance.valid) || state.handed_back(presentation).is_some() {
            continue;
        }
        let envelope = CommandEnvelope {
            protocol_version: PROTOCOL_VERSION,
            data_epoch: state.data_epoch.clone(),
            command_id: crate::views::actions::conflicts_command_id(pr),
            expected_revision: state.revision,
            command: Command::SubmitFeedback {
                attachments: vec![],
                presentation_id: presentation.id.clone(),
                targets: targets.clone(),
                body: alondra_engine_ports::outbox::conflicts_text(name, pr, state.branch_update),
                instruction: Instruction::Conflicts,
                merge_failure: None,
            },
        };
        if let Err(error) = domain.execute(&Actor::System, &envelope, None, || Ok(())) {
            log!("could not hand the conflicts of {} back to its node: {error}", pr.id);
        }
    }
}

fn conflicts_sent(state: &DomainState, pr: &alondra_domain_model::PullRequest) -> bool {
    state.interactions.values().any(|interaction| matches!(&interaction.payload,
        InteractionPayload::Delivery { targets, feedback, .. }
            if feedback.iter().any(|f| f.instruction == Instruction::Conflicts && f.merge_failure.is_none())
                && targets.iter().any(|target| matches!(target, DeliveryTarget::PullRequest { pr_id, head }
                    if pr_id == &pr.id && head == &pr.head))))
}

fn parse(id: &str, number: u64, view: &Value) -> Details {
    let stub = alondra_core::pr::PullRequest::opened(0, &alondra_core::pr::canonical("o/r", number), id, None, 0)
        .expect("a canonical URL parses");
    let card = alondra_engine_ports::github::refreshed(&stub, view, None);
    Details {
        title: Some(card.title.clone()),
        body: card.body.clone(),
        head_ref: card.head.clone(),
        head_sha: card.head_sha.clone(),
        base_ref: card.base.clone(),
        conflicts: card.conflicts(),
        mergeability_unknown: card.mergeability_unknown(),
        draft: card.draft,
        blocked: card.merge_state.as_deref() == Some("BLOCKED"),
        additions: card.additions,
        deletions: card.deletions,
        changed_files: card.changed_files,
        checks: card.checks,
        images: vec![],
        observed_at: None,
    }
}

#[cfg(test)]
#[cfg(not(feature = "real-hosts"))]
mod tests {
    use alondra_domain_rules::Apply as _;
    use super::{Details, PrDetails, hand_back_conflicts, parse};
    use alondra_domain_model::{
        Actor, Command, CommandEnvelope, DeliveryTarget, Instruction, InteractionPayload, MergeMethod, PrState,
    };
    use serde_json::json;

    struct Home(std::path::PathBuf);
    impl Drop for Home {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    fn run(domain: &dyn alondra_engine_ports::Runtime, actor: Actor, id: &str, command: Command) {
        let state = domain.state();
        domain.execute(&actor, &CommandEnvelope { protocol_version: 2, data_epoch: state.data_epoch.clone(),
            command_id: id.into(), expected_revision: state.revision, command }, None, || Ok(())).unwrap();
    }

    fn present(domain: &dyn alondra_engine_ports::Runtime, id: &str, head: &str) {
        run(domain, Actor::Agent { agent_id: "agent".into() }, id, Command::PresentResult { checklist: Vec::new(), attachments: vec![],
            task_id: "task".into(), interaction_id: id.into(), body: "Ready".into(), is_final: true, nothing_to_review: false,
            targets: vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: head.into() }], card: alondra_domain_model::CardSpec::delivery("Review the result", &[], true) });
    }

    fn conflicts_told(domain: &dyn alondra_engine_ports::Runtime) -> Vec<(String, String)> {
        domain.state().interactions.values().flat_map(|interaction| match &interaction.payload {
            InteractionPayload::Delivery { feedback, .. } => feedback.iter()
                .filter(|f| f.instruction == Instruction::Conflicts)
                .map(|f| (interaction.id.0.clone(), f.body.clone())).collect(),
            _ => vec![],
        }).collect()
    }

    #[test]
    fn a_conflicting_presented_pr_goes_back_to_its_node_once_per_head() {
        let scratch_directory = crate::test_support::Directory::new();
        let home = Home(scratch_directory.parent().unwrap().join(format!("alondra-conflicts-{}", crate::auth::random_hex(8))));
        std::fs::create_dir(&home.0).unwrap();
        let domain = crate::engine_tests::open(&home.0).unwrap();
        let user = Actor::User { user_id: "user".into() };
        run(&domain, Actor::System, "agent", Command::RegisterAgent { agent_id: "agent".into(), name: "Agent".into(), at: 0 });
        run(&domain, user.clone(), "request", Command::CreateRequest { request_id: "request".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false });
        run(&domain, Actor::Orchestrator { generation: 0 }, "task", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: "task".into(), request_id: "request".into(), title: "Task".into(),
            agent_id: Some("agent".into()), review_prs: false, dependencies: Default::default(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")), });
        run(&domain, Actor::Agent { agent_id: "agent".into() }, "pr", Command::RegisterPr { task_id: "task".into(),
            pr_id: "pr".into(), host: "github.com".into(), repository: "me/app".into(), number: 7, head: "head1".into(),
            base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
        present(&domain, "first", "head1");
        let details = PrDetails::default();
        details.record("pr", Details { conflicts: false, ..Default::default() });
        hand_back_conflicts(&domain, &details, "Ana");
        assert!(conflicts_told(&domain).is_empty(), "a PR that merges cleanly stays with the user");

        details.record("pr", Details { conflicts: true, head_sha: Some("head1".into()), base_ref: Some("main".into()), ..Default::default() });
        hand_back_conflicts(&domain, &details, "Ana");
        hand_back_conflicts(&domain, &details, "Ana");
        let told = conflicts_told(&domain);
        assert_eq!(told.len(), 1, "once per head: {told:?}");
        assert!(told[0].1.starts_with("Ana asks you to resolve the conflicts of https://github.com/me/app/pull/7 with main"), "{}", told[0].1);
        assert!(domain.read().index().waiting().is_empty(), "no card for the user");

        present(&domain, "again", "head1");
        hand_back_conflicts(&domain, &details, "Ana");
        assert_eq!(conflicts_told(&domain).len(), 1, "presenting the same head again is not a new head");

        run(&domain, Actor::System, "observed", Command::ObservePrState { pr_id: "pr".into(), head: "head2".into(),
            base: "main".into(), state: PrState::Open, merged_head: None });
        present(&domain, "pushed", "head2");
        details.record("pr", Details { conflicts: true, head_sha: Some("head2".into()), base_ref: Some("main".into()), ..Default::default() });
        hand_back_conflicts(&domain, &details, "Ana");
        assert_eq!(conflicts_told(&domain).iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["first", "pushed"]);
    }

    #[test]
    fn a_merge_failure_is_not_a_conflict_already_sent() {
        let scratch_directory = crate::test_support::Directory::new();
        let home = Home(scratch_directory.parent().unwrap().join(format!("alondra-conflicts-merge-{}", crate::auth::random_hex(8))));
        std::fs::create_dir(&home.0).unwrap();
        let domain = crate::engine_tests::open(&home.0).unwrap();
        let user = Actor::User { user_id: "user".into() };
        run(&domain, Actor::System, "agent", Command::RegisterAgent { agent_id: "agent".into(), name: "Agent".into(), at: 0 });
        run(&domain, user.clone(), "request", Command::CreateRequest { request_id: "request".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false });
        run(&domain, Actor::Orchestrator { generation: 0 }, "task", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: "task".into(), request_id: "request".into(), title: "Task".into(),
            agent_id: Some("agent".into()), review_prs: false, dependencies: Default::default(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")), });
        run(&domain, Actor::Agent { agent_id: "agent".into() }, "pr", Command::RegisterPr { task_id: "task".into(),
            pr_id: "pr".into(), host: "github.com".into(), repository: "me/app".into(), number: 7, head: "head1".into(),
            base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
        present(&domain, "first", "head1");
        run(&domain, Actor::System, "merge-failed", Command::SubmitFeedback {
            merge_failure: Some(alondra_domain_model::MergeFailure { number: 7, reason: "review required".into() }), attachments: vec![], presentation_id: "first".into(),
            targets: vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: "head1".into() }],
            body: alondra_domain_model::merge_failed_text(7, "https://github.com/me/app/pull/7", "main", "review required"),
            instruction: Instruction::Conflicts });
        present(&domain, "again", "head1");
        let details = PrDetails::default();
        details.record("pr", Details { conflicts: true, head_sha: Some("head1".into()), base_ref: Some("main".into()), ..Default::default() });
        hand_back_conflicts(&domain, &details, "Ana");
        assert_eq!(conflicts_told(&domain).iter().filter(|(id, _)| id == "again").count(), 1,
            "a real conflict at the same head still goes back");
    }

    #[derive(Clone, Default)]
    struct ReadMetrics {
        started: Vec<u64>,
        active: usize,
        peak: usize,
        active_body_bytes: usize,
        peak_body_bytes: usize,
        completed: usize,
        errors: usize,
        returned_body_bytes: usize,
    }

    struct ControlledView {
        mergeable: &'static str,
        hold_all: bool,
        released: std::sync::atomic::AtomicBool,
        release: tokio::sync::Notify,
        metrics: std::sync::Mutex<ReadMetrics>,
    }

    impl ControlledView {
        fn new(hold_all: bool) -> Self {
            Self { mergeable: "MERGEABLE", hold_all, released: false.into(), release: Default::default(), metrics: Default::default() }
        }
        fn release(&self) {
            self.released.store(true, std::sync::atomic::Ordering::SeqCst);
            self.release.notify_waiters();
        }
        fn metrics(&self) -> ReadMetrics {
            self.metrics.lock().unwrap().clone()
        }
    }

    struct ActiveRead<'a> {
        source: &'a ControlledView,
        bytes: usize,
    }
    impl Drop for ActiveRead<'_> {
        fn drop(&mut self) {
            let mut metrics = self.source.metrics.lock().unwrap();
            metrics.active -= 1;
            metrics.active_body_bytes -= self.bytes;
        }
    }

    impl super::PrView for ControlledView {
        fn view<'a>(&'a self, url: &'a str) -> super::Viewed<'a> {
            Box::pin(async move {
                let number: u64 = url.rsplit('/').next().unwrap().parse().unwrap();
                let value = (number != 3).then(|| json!({
                    "title":format!("Provider PR {number}"),"body":"x".repeat(4096),
                    "headRefOid":"a".repeat(40),"headRefName":"branch","baseRefName":"main",
                    "state":"OPEN","mergeable":self.mergeable,"statusCheckRollup":[],
                }));
                let bytes = value.as_ref().map_or(0, |value| value["body"].as_str().unwrap().len());
                {
                    let mut metrics = self.metrics.lock().unwrap();
                    metrics.started.push(number);
                    metrics.active += 1;
                    metrics.peak = metrics.peak.max(metrics.active);
                    metrics.active_body_bytes += bytes;
                    metrics.peak_body_bytes = metrics.peak_body_bytes.max(metrics.active_body_bytes);
                }
                let _active = ActiveRead { source: self, bytes };
                if (self.hold_all || number == 1) && !self.released.load(std::sync::atomic::Ordering::SeqCst) {
                    self.release.notified().await;
                }
                {
                    let mut metrics = self.metrics.lock().unwrap();
                    metrics.completed += 1;
                    metrics.errors += usize::from(value.is_none());
                    metrics.returned_body_bytes += bytes;
                }
                value
            })
        }
    }

    fn watched_prs(count: u64) -> alondra_domain_model::DomainState {
        let mut state = alondra_domain_model::DomainState::new("provider-fixture");
        let mut apply = |actor, command| {
            state.execute(&actor, &CommandEnvelope {
                protocol_version: 2, data_epoch: state.data_epoch.clone(),
                command_id: format!("fixture-{}", state.revision).into(),
                expected_revision: state.revision, command,
            }).unwrap();
        };
        apply(Actor::User { user_id: "user".into() }, Command::CreateRequest {
            request_id: "request".into(), body: "Review the providers".into(),
            auto_merge: false, maintenance: false, message: false,
        });
        apply(Actor::User { user_id: "user".into() }, Command::TitleRequest {
            request_id: "request".into(), title: "Provider review".into(),
        });
        for number in 1..=count {
            let agent = format!("agent-{number}");
            let task = format!("task-{number}");
            apply(Actor::System, Command::RegisterAgent { agent_id: agent.clone().into(), name: "Fixture".into(), at: 0 });
            apply(Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
                task_id: task.clone().into(), request_id: "request".into(), title: "Review".into(),
                agent_id: Some(agent.clone().into()), review_prs: true, dependencies: Default::default(), stack: None,
                launch: Some(alondra_domain_model::LaunchPlan::new("node", "/synthetic")),
            });
            apply(Actor::Agent { agent_id: agent.into() }, Command::RegisterPr {
                task_id: task.into(), pr_id: format!("pr-{number}").into(), host: "github.com".into(),
                repository: format!("fixture/repo-{number}"), number, head: "a".repeat(40),
                base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
            });
        }
        state.validate().unwrap();
        state
    }

    fn poll_pending(future: std::pin::Pin<&mut impl std::future::Future>) {
        let waker = std::task::Waker::noop();
        assert!(future.poll(&mut std::task::Context::from_waker(waker)).is_pending());
    }

    fn foreground_fixture() -> (crate::test_support::Directory, std::sync::Arc<crate::client_routes::Client>, alondra_domain_model::PullRequest) {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir_all(&home).unwrap();
        let domain = std::sync::Arc::new(crate::engine_tests::open(&home).unwrap());
        run(&*domain, Actor::System, "agent", Command::RegisterAgent { agent_id: "agent".into(), name: "Fixture".into(), at: 0 });
        run(&*domain, Actor::User { user_id: "user".into() }, "request", Command::CreateRequest {
            request_id: "request".into(), body: "Review".into(), auto_merge: false, maintenance: false, message: false,
        });
        run(&*domain, Actor::Orchestrator { generation: 0 }, "task", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "task".into(), request_id: "request".into(), title: "Review".into(), agent_id: Some("agent".into()),
            review_prs: true, dependencies: Default::default(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/synthetic")),
        });
        run(&*domain, Actor::Agent { agent_id: "agent".into() }, "pr", Command::RegisterPr {
            task_id: "task".into(), pr_id: "pr-1".into(), host: "github.com".into(), repository: "fixture/repo".into(),
            number: 1, head: "a".repeat(40), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
        });
        let pr = domain.state().unwrap().pull_requests[&"pr-1".into()].clone();
        let client = crate::client_routes::Client::open(domain, &home, Default::default());
        client.details.record(&pr.id.0, Details {
            title: Some("Prior unknown observation".into()), head_sha: Some(pr.head.clone()),
            base_ref: Some(pr.base.clone()), mergeability_unknown: true, ..Default::default()
        });
        (home, client, pr)
    }

    fn foreground_presentation(pr: &alondra_domain_model::PullRequest) -> Command {
        let targets = vec![DeliveryTarget::PullRequest { pr_id: pr.id.clone(), head: pr.head.clone() }];
        Command::PresentResult {
            checklist: Vec::new(),
            attachments: vec![], task_id: pr.task_id.clone(), interaction_id: "candidate".into(), body: "Ready".into(),
            is_final: true, nothing_to_review: false,
            card: alondra_domain_model::CardSpec::delivery("Review", &targets, true), targets,
        }
    }

    #[tokio::test]
    async fn a_conflict_only_in_derived_files_is_not_shown_while_the_head_and_the_base_stay() {
        let (_home, client, pr) = foreground_fixture();
        let conflicting = |base: &str| Details { conflicts: true, head_sha: Some(pr.head.clone()), base_ref: Some(base.into()), ..Default::default() };
        client.details.record("pr-1", conflicting("main"));
        assert!(client.details.live("pr-1").conflicts);
        let version = client.details.version();
        client.details.note_derived_conflicts(&pr, true);
        assert!(!client.details.live("pr-1").conflicts);
        assert_eq!(client.details.version(), version + 1, "the clients read the card again");
        assert!(client.details.get("pr-1").unwrap().conflicts, "what GitHub said is kept as it was");
        client.details.record("pr-1", conflicting("next"));
        assert!(client.details.live("pr-1").conflicts, "nobody has told which files conflict with the new base");
        client.details.record("pr-1", conflicting("main"));
        client.details.note_derived_conflicts(&pr, false);
        assert!(client.details.live("pr-1").conflicts);
    }

    #[tokio::test]
    async fn a_presented_pr_whose_description_cites_an_image_missing_from_the_branch_is_refused_naming_it() {
        use alondra_engine_ports::pr_images::fake::{FakeGitHub, PNG};
        let (_home, client, pr) = foreground_fixture();
        let view = std::sync::Arc::new(super::FakePrView::default());
        let answer = |body: &str| json!({
            "title": "Duo", "body": body, "headRefOid": pr.head, "headRefName": "duo", "baseRefName": "main",
            "state": "OPEN", "mergeable": "MERGEABLE", "mergeStateStatus": "CLEAN", "statusCheckRollup": [],
        });
        view.answer(Some(answer("![areas](docs/areas.png)\n\n![gone](docs/gone.png)\n\n![](https://github.com/secret/repo/blob/main/a.png)")));
        client.use_pr_view(view.clone());
        client.use_pr_images(std::sync::Arc::new(FakeGitHub::with(&[("fixture/repo", &pr.head, "docs/areas.png", PNG)])));
        let error = client.verify_presentation(&foreground_presentation(&pr)).await.unwrap_err();
        assert_eq!(error.code, "pr_images_missing");
        assert!(error.message.contains("docs/gone.png (not in the branch (aaaaaaa))"), "{}", error.message);
        assert!(!error.message.contains("areas.png") && !error.message.contains("secret/repo"), "{}", error.message);
        let shown = client.details.get(&pr.id.0).unwrap().images;
        assert!(matches!(shown[0].shown, alondra_view_model::pr_images::Shown::Stored { .. }), "{shown:?}");

        view.answer(Some(answer("![areas](docs/areas.png)\n\n![](https://github.com/secret/repo/blob/main/a.png)")));
        client.verify_presentation(&foreground_presentation(&pr)).await.unwrap();
        let shown = client.details.get(&pr.id.0).unwrap();
        assert!(!shown.body.as_deref().unwrap().contains("gone"), "the description read to present it shows at once: {:?}", shown.body);
        assert!(matches!(shown.images[0].shown, alondra_view_model::pr_images::Shown::Stored { .. }), "{:?}", shown.images);
    }

    #[tokio::test]
    async fn provider_later_failed_background_read_preserves_a_valid_foreground_answer() {
        for (mergeable, expected) in [("MERGEABLE", super::Merge::Clean), ("CONFLICTING", super::Merge::Conflicts)] {
            let (_home, client, pr) = foreground_fixture();
            let state = client.domain.state();
            let source = std::sync::Arc::new(ControlledView { mergeable, ..ControlledView::new(false) });
            client.use_pr_view(source.clone());
            let previous = client.details.get(&pr.id.0).unwrap();
            let mut foreground = Box::pin(client.merge_state(&pr, &pr.head, 1, std::time::Duration::ZERO));
            poll_pending(foreground.as_mut());
            client.details.refresh(&state, &super::FakePrView::default()).await;
            assert_eq!(client.details.get(&pr.id.0).unwrap(), previous, "a failed later read preserves the old data and timestamp");
            source.release();
            assert_eq!(foreground.await, expected, "a failed later read is not authority to hide a valid foreground answer");
            let accepted = client.details.get(&pr.id.0).unwrap();
            assert_eq!(accepted.merge(), expected);
            assert_eq!(accepted.title.as_deref(), Some("Provider PR 1"));
            assert!(accepted.observed_at.is_some() && accepted.matches_revision(&pr.head, &pr.base));
            assert_eq!(client.domain.state(), state);
        }
    }

    #[tokio::test]
    async fn provider_later_failed_background_read_cannot_hide_foreground_presentation_conflicts() {
        let (_home, client, pr) = foreground_fixture();
        let state = client.domain.state();
        let source = std::sync::Arc::new(ControlledView { mergeable: "CONFLICTING", ..ControlledView::new(false) });
        client.use_pr_view(source.clone());
        let command = foreground_presentation(&pr);
        let mut foreground = Box::pin(client.verify_presentation(&command));
        poll_pending(foreground.as_mut());
        client.details.refresh(&state, &super::FakePrView::default()).await;
        source.release();
        assert_eq!(foreground.await.unwrap_err().code, "pr_conflicts", "known conflicts must still refuse the presentation");
        let accepted = client.details.get(&pr.id.0).unwrap();
        assert!(accepted.conflicts && accepted.observed_at.is_some());
        assert_eq!(client.domain.state(), state, "no presentation or effect is committed by readonly verification");
    }

    /// GitHub's verdict on merging, by the repository of the pull request; every other read fails.
    struct VerdictByRepository(Vec<(&'static str, alondra_domain_model::MergeVerdict)>);
    impl alondra_engine_ports::github::PrMerger for VerdictByRepository {
        fn verdict<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest) -> alondra_engine_ports::github::Pending<'a, alondra_domain_model::MergeVerdict> {
            let verdict = self.0.iter().find(|(repository, _)| *repository == pr.repository).map(|(_, verdict)| verdict.clone());
            Box::pin(async move { verdict.ok_or(alondra_engine_ports::github::GhFailure::Launch(std::io::ErrorKind::NotFound, "no verdict".into())) })
        }
        fn status<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest) -> alondra_engine_ports::github::Pending<'a, alondra_engine_ports::github::Status> { alondra_engine_doubles::github::Offline.status(pr) }
        fn default_branch<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest) -> alondra_engine_ports::github::Pending<'a, String> { alondra_engine_doubles::github::Offline.default_branch(pr) }
        fn retarget<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest, key: &'a alondra_domain_model::ProviderPrKey, base: &'a str) -> alondra_engine_ports::github::Pending<'a, ()> { alondra_engine_doubles::github::Offline.retarget(pr, key, base) }
        fn merge<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest, key: &'a alondra_domain_model::ProviderPrKey, head: &'a str, method: MergeMethod) -> alondra_engine_ports::github::Pending<'a, ()> { alondra_engine_doubles::github::Offline.merge(pr, key, head, method) }
        fn merge_bypassing<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest, key: &'a alondra_domain_model::ProviderPrKey, head: &'a str, method: MergeMethod) -> alondra_engine_ports::github::Pending<'a, ()> { alondra_engine_doubles::github::Offline.merge_bypassing(pr, key, head, method) }
        fn in_queue<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest) -> alondra_engine_ports::github::Pending<'a, bool> { alondra_engine_doubles::github::Offline.in_queue(pr) }
        fn is_draft<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest) -> alondra_engine_ports::github::Pending<'a, bool> { alondra_engine_doubles::github::Offline.is_draft(pr) }
        fn ready<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest, key: &'a alondra_domain_model::ProviderPrKey) -> alondra_engine_ports::github::Pending<'a, ()> { alondra_engine_doubles::github::Offline.ready(pr, key) }
        fn required_checks<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest, base: &'a str) -> alondra_engine_ports::github::Pending<'a, Vec<String>> { alondra_engine_doubles::github::Offline.required_checks(pr, base) }
        fn bypassable_checks<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest, base: &'a str) -> alondra_engine_ports::github::Pending<'a, Vec<String>> { alondra_engine_doubles::github::Offline.bypassable_checks(pr, base) }
        fn can_merge<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest) -> alondra_engine_ports::github::Pending<'a, bool> { alondra_engine_doubles::github::Offline.can_merge(pr) }
    }

    /// GraphQL held: only REST answers, as GitHub does while its GraphQL budget is spent.
    struct RestOnly(serde_json::Value);
    impl super::PrView for RestOnly {
        fn view<'a>(&'a self, _url: &'a str) -> super::Viewed<'a> { Box::pin(async { None }) }
        fn view_over_rest<'a>(&'a self, _url: &'a str) -> super::Viewed<'a> {
            let view = self.0.clone();
            Box::pin(async move { Some(view) })
        }
    }

    /// A merger that knows only the repository's default branch.
    struct DefaultsToMain;
    impl alondra_engine_ports::github::PrMerger for DefaultsToMain {
        fn default_branch<'a>(&'a self, _pr: &'a alondra_domain_model::PullRequest) -> alondra_engine_ports::github::Pending<'a, String> { Box::pin(async { Ok("main".to_owned()) }) }
        fn status<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest) -> alondra_engine_ports::github::Pending<'a, alondra_engine_ports::github::Status> { alondra_engine_doubles::github::Offline.status(pr) }
        fn retarget<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest, key: &'a alondra_domain_model::ProviderPrKey, base: &'a str) -> alondra_engine_ports::github::Pending<'a, ()> { alondra_engine_doubles::github::Offline.retarget(pr, key, base) }
        fn merge<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest, key: &'a alondra_domain_model::ProviderPrKey, head: &'a str, method: MergeMethod) -> alondra_engine_ports::github::Pending<'a, ()> { alondra_engine_doubles::github::Offline.merge(pr, key, head, method) }
        fn merge_bypassing<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest, key: &'a alondra_domain_model::ProviderPrKey, head: &'a str, method: MergeMethod) -> alondra_engine_ports::github::Pending<'a, ()> { alondra_engine_doubles::github::Offline.merge_bypassing(pr, key, head, method) }
        fn in_queue<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest) -> alondra_engine_ports::github::Pending<'a, bool> { alondra_engine_doubles::github::Offline.in_queue(pr) }
        fn is_draft<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest) -> alondra_engine_ports::github::Pending<'a, bool> { alondra_engine_doubles::github::Offline.is_draft(pr) }
        fn ready<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest, key: &'a alondra_domain_model::ProviderPrKey) -> alondra_engine_ports::github::Pending<'a, ()> { alondra_engine_doubles::github::Offline.ready(pr, key) }
        fn required_checks<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest, base: &'a str) -> alondra_engine_ports::github::Pending<'a, Vec<String>> { alondra_engine_doubles::github::Offline.required_checks(pr, base) }
        fn bypassable_checks<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest, base: &'a str) -> alondra_engine_ports::github::Pending<'a, Vec<String>> { alondra_engine_doubles::github::Offline.bypassable_checks(pr, base) }
        fn can_merge<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest) -> alondra_engine_ports::github::Pending<'a, bool> { alondra_engine_doubles::github::Offline.can_merge(pr) }
        fn verdict<'a>(&'a self, pr: &'a alondra_domain_model::PullRequest) -> alondra_engine_ports::github::Pending<'a, alondra_domain_model::MergeVerdict> { alondra_engine_doubles::github::Offline.verdict(pr) }
    }

    #[tokio::test]
    async fn the_base_of_a_delivered_pr_is_read_over_rest_while_graphql_is_held() {
        let (_home, client, pr) = foreground_fixture();
        let base = "b".repeat(40);
        client.use_pr_view(std::sync::Arc::new(RestOnly(json!({
            "state": "OPEN", "headRefOid": pr.head, "baseRefName": "main", "baseRefOid": base, "statusCheckRollup": [],
        }))));
        client.use_pr_merger(std::sync::Arc::new(DefaultsToMain));
        let heads = client.base_heads(&pr.task_id).await;
        let read = heads.get(&pr.id).expect("the base branch is read over REST");
        assert_eq!((read.branch.as_str(), read.tip.as_str(), read.default_branch.as_str()), ("main", base.as_str(), "main"));
    }

    #[tokio::test]
    async fn a_pr_of_another_repository_that_cannot_merge_refuses_the_presentation_naming_it() {
        use alondra_domain_model::{MergeBlocker, MergeVerdict};
        for (blocker, code, says) in [
            (MergeBlocker::Conflicts, "pr_conflicts", "conflicts with main"),
            (MergeBlocker::RequiredCheckFailing { name: "build".into() }, "pr_checks_failing", "required checks fail: build"),
        ] {
            let (_home, client, pr) = foreground_fixture();
            run(&*client.domain, Actor::Agent { agent_id: "agent".into() }, "other-pr", Command::RegisterPr {
                task_id: pr.task_id.clone(), pr_id: "pr-2".into(), host: "github.com".into(), repository: "other/repo".into(),
                number: 20, head: "b".repeat(40), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
            });
            client.use_pr_view(std::sync::Arc::new(CacheView::new(Some("MERGEABLE"))));
            client.use_pr_merger(std::sync::Arc::new(VerdictByRepository(vec![
                ("fixture/repo", MergeVerdict::mergeable()),
                ("other/repo", MergeVerdict::Blocked { blockers: vec![blocker] }),
            ])));
            let refused = client.verify_presentation(&foreground_presentation(&pr)).await.unwrap_err();
            assert_eq!(refused.code, code);
            assert!(refused.message.contains("other/repo") && refused.message.contains("/pull/20"), "names the repository and the PR: {}", refused.message);
            assert!(refused.message.contains(says), "{}", refused.message);
        }
    }

    #[tokio::test]
    async fn provider_later_successful_background_answer_keeps_matching_authority() {
        for (foreground_merge, background_merge, head, base, expected) in [
            ("MERGEABLE", "CONFLICTING", "a".repeat(40), "main", super::Merge::Conflicts),
            ("CONFLICTING", "MERGEABLE", "a".repeat(40), "main", super::Merge::Clean),
            ("MERGEABLE", "CONFLICTING", "b".repeat(40), "main", super::Merge::Unknown),
            ("MERGEABLE", "CONFLICTING", "a".repeat(40), "release", super::Merge::Unknown),
        ] {
            let (_home, client, pr) = foreground_fixture();
            let state = client.domain.state();
            let source = std::sync::Arc::new(ControlledView { mergeable: foreground_merge, ..ControlledView::new(false) });
            client.use_pr_view(source.clone());
            let mut foreground = Box::pin(client.merge_state(&pr, &pr.head, 1, std::time::Duration::ZERO));
            poll_pending(foreground.as_mut());
            let background = super::FakePrView::default();
            background.answer(Some(json!({"state":"OPEN", "title":"New background observation",
                "headRefOid":head, "baseRefName":base, "mergeable":background_merge})));
            client.details.refresh(&state, &background).await;
            let newest = client.details.get(&pr.id.0).unwrap();
            assert!(newest.observed_at.is_some());
            source.release();
            assert_eq!(foreground.await, expected, "a losing foreground read uses only matching accepted authority");
            assert_eq!(client.details.get(&pr.id.0).unwrap(), newest, "the newer successful answer and timestamp survive the older completion");
            assert_eq!(client.domain.state(), state);
        }
    }

    #[tokio::test]
    async fn provider_later_successful_background_conflicts_still_refuse_a_presentation() {
        let (_home, client, pr) = foreground_fixture();
        let state = client.domain.state();
        let source = std::sync::Arc::new(ControlledView::new(false));
        client.use_pr_view(source.clone());
        let command = foreground_presentation(&pr);
        let mut foreground = Box::pin(client.verify_presentation(&command));
        poll_pending(foreground.as_mut());
        let background = super::FakePrView::default();
        background.answer(Some(json!({"state":"OPEN", "headRefOid":pr.head, "baseRefName":pr.base, "mergeable":"CONFLICTING"})));
        client.details.refresh(&state, &background).await;
        let newest = client.details.get(&pr.id.0).unwrap();
        source.release();
        assert_eq!(foreground.await.unwrap_err().code, "pr_conflicts", "newer accepted conflicts cannot become Unknown");
        assert_eq!(client.details.get(&pr.id.0).unwrap(), newest);
        assert_eq!(client.domain.state(), state);
    }

    #[tokio::test]
    async fn a_conflicting_pr_presented_by_a_validator_tells_it_to_end_its_round_and_anyone_else_to_update_the_branch() {
        let (_home, client, pr) = foreground_fixture();
        client.use_pr_view(std::sync::Arc::new(CacheView::new(Some("CONFLICTING"))));
        let refused = client.verify_presentation(&foreground_presentation(&pr)).await.unwrap_err();
        assert_eq!(refused.code, "pr_conflicts");
        assert!(refused.message.contains("rebase") && !refused.message.contains("end_validation"), "a task without stages updates its branch: {}", refused.message);
        let mut state = (*client.domain.state()).clone();
        let task = state.tasks.get_mut(&pr.task_id).unwrap();
        task.stages.staged = true;
        for role in [alondra_domain_model::ExecutionRole::Implementer, alondra_domain_model::ExecutionRole::Validator] {
            task.stages.runs.push(alondra_domain_model::TaskRun { generation: 3, agent: "agent".into(), role: Some(role), provider: Default::default(), account: None, model: None, reported: None });
        }
        let implementer = { let mut state = state.clone(); state.tasks.get_mut(&pr.task_id).unwrap().stages.runs.pop(); state };
        assert!(super::conflicts_refusal(&implementer, &pr.task_id, &pr).message.contains("rebase"), "an implementer resolves the conflicts itself");
        let validator = super::conflicts_refusal(&state, &pr.task_id, &pr);
        assert_eq!(validator.code, "pr_conflicts");
        for wanted in ["end_validation", "stays recorded", "an implementer resolves the conflicts", "never rebases"] {
            assert!(validator.message.contains(wanted), "the validator is told «{wanted}»: {}", validator.message);
        }
        assert!(!validator.message.contains("git rebase"), "{}", validator.message);
    }

    struct CacheView {
        answer: Option<serde_json::Value>,
        reads: std::sync::atomic::AtomicUsize,
        errors: std::sync::atomic::AtomicUsize,
        bytes: std::sync::atomic::AtomicUsize,
    }
    impl CacheView {
        fn new(mergeable: Option<&str>) -> Self {
            Self {
                answer: mergeable.map(|mergeable| json!({"state":"OPEN", "headRefOid":"a".repeat(40),
                    "baseRefName":"main", "mergeable":mergeable, "title":"Current provider", "body":"x".repeat(4096)})),
                reads: 0.into(), errors: 0.into(), bytes: 0.into(),
            }
        }
        fn metrics(&self) -> (usize, usize, usize) {
            use std::sync::atomic::Ordering::SeqCst;
            (self.reads.load(SeqCst), self.errors.load(SeqCst), self.bytes.load(SeqCst))
        }
    }
    impl super::PrView for CacheView {
        fn view<'a>(&'a self, _: &'a str) -> super::Viewed<'a> {
            Box::pin(async move {
                use std::sync::atomic::Ordering::SeqCst;
                self.reads.fetch_add(1, SeqCst);
                self.errors.fetch_add(usize::from(self.answer.is_none()), SeqCst);
                self.bytes.fetch_add(self.answer.as_ref().and_then(|v| v["body"].as_str()).map_or(0, str::len), SeqCst);
                self.answer.clone()
            })
        }
    }

    fn cache_clock(details: &PrDetails) -> std::sync::Arc<std::sync::atomic::AtomicI64> {
        let clock = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(1000));
        let read = clock.clone();
        *details.clock.lock().unwrap() = Some(std::sync::Arc::new(move || read.load(std::sync::atomic::Ordering::SeqCst)));
        clock
    }
    fn cached_clean(client: &crate::client_routes::Client, pr: &alondra_domain_model::PullRequest) {
        client.details.record(&pr.id.0, Details { title: Some("Cached clean".into()), body: Some("Preserved body".into()),
            head_sha: Some(pr.head.clone()), base_ref: Some(pr.base.clone()), ..Default::default() });
    }

    #[tokio::test]
    async fn freshness_expired_clean_revalidates_and_failure_retains_data_without_authority() {
        let (_home, client, pr) = foreground_fixture();
        let state = client.domain.state();
        let clock = cache_clock(&client.details);
        let source = std::sync::Arc::new(CacheView::new(None));
        client.use_pr_view(source.clone());
        cached_clean(&client, &pr);
        let previous = client.details.get(&pr.id.0).unwrap();
        clock.store(1000 + 59_999, std::sync::atomic::Ordering::SeqCst);
        let fresh = client.merge_state(&pr, &pr.head, 1, std::time::Duration::ZERO).await;
        let fresh_metrics = source.metrics();
        clock.store(1000 + 60_000, std::sync::atomic::Ordering::SeqCst);
        let stale = client.merge_state(&pr, &pr.head, 1, std::time::Duration::ZERO).await;
        println!("clean_cache queries=2 fresh={fresh:?} fresh_provider={fresh_metrics:?} stale={stale:?} total_provider={:?}", source.metrics());
        assert_eq!(fresh, super::Merge::Clean);
        assert_eq!(fresh_metrics, (0, 0, 0), "recent matching clean remains a useful fast path");
        assert_eq!(stale, super::Merge::Unknown, "expired clean cannot certify the current base after provider failure");
        assert_eq!(source.metrics(), (1, 1, 0));
        assert_eq!(client.details.get(&pr.id.0).unwrap(), previous, "failure preserves body and provenance without renewing it");
        assert_eq!(previous.observed_at, Some(1000));
        assert_eq!(client.domain.state(), state);
    }

    #[tokio::test]
    async fn freshness_expired_clean_fetches_current_conflicts_before_presentation() {
        let (_home, client, pr) = foreground_fixture();
        let state = client.domain.state();
        let clock = cache_clock(&client.details);
        let source = std::sync::Arc::new(CacheView::new(Some("CONFLICTING")));
        client.use_pr_view(source.clone());
        cached_clean(&client, &pr);
        clock.store(61_000, std::sync::atomic::Ordering::SeqCst);
        let result = client.verify_presentation(&foreground_presentation(&pr)).await;
        println!("clean_cache expired_conflicts provider={:?} rejected={}", source.metrics(), result.is_err());
        assert_eq!(result.unwrap_err().code, "pr_conflicts");
        assert_eq!(source.metrics(), (1, 0, 4096));
        let accepted = client.details.get(&pr.id.0).unwrap();
        assert!(accepted.conflicts && accepted.matches_revision(&pr.head, &pr.base));
        assert_eq!(accepted.observed_at, Some(61_000));
        assert_eq!(client.domain.state(), state);
    }

    // spec: github-reads/delivery-reads/earlier-merge-answer-never-counts [unit]
    #[tokio::test]
    async fn freshness_recent_clean_read_before_a_presentation_does_not_hide_a_conflict() {
        let (_home, client, pr) = foreground_fixture();
        let clock = cache_clock(&client.details);
        let source = std::sync::Arc::new(CacheView::new(Some("CONFLICTING")));
        client.use_pr_view(source.clone());
        cached_clean(&client, &pr);
        clock.store(21_000, std::sync::atomic::Ordering::SeqCst);
        let result = client.verify_presentation(&foreground_presentation(&pr)).await;
        assert_eq!(result.unwrap_err().code, "pr_conflicts");
        assert_eq!(source.metrics().0, 1, "the presentation asked GitHub instead of trusting the read of 20 s before");
    }

    /// GitHub is computing whether the PR merges at the first read, held until released, and says it
    /// conflicts from then on.
    #[derive(Default)]
    struct ComputingThenConflicting { reads: std::sync::atomic::AtomicUsize, release: tokio::sync::Notify }
    impl super::PrView for ComputingThenConflicting {
        fn view<'a>(&'a self, _: &'a str) -> super::Viewed<'a> {
            Box::pin(async move {
                let first = self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0;
                if first { self.release.notified().await; }
                Some(json!({"state":"OPEN", "headRefOid":"a".repeat(40), "baseRefName":"main", "mergeable":if first { "UNKNOWN" } else { "CONFLICTING" }}))
            })
        }
    }

    #[tokio::test]
    async fn freshness_an_older_clean_kept_while_github_computes_does_not_end_a_presentation_s_question() {
        let (_home, client, pr) = foreground_fixture();
        let source = std::sync::Arc::new(ComputingThenConflicting::default());
        client.use_pr_view(source.clone());
        let mut asking = Box::pin(client.ask_merge_state(&pr, &pr.head, 2, std::time::Duration::ZERO));
        poll_pending(asking.as_mut());
        client.details.refresh(&client.domain.state(), &CacheView::new(Some("MERGEABLE"))).await;
        source.release.notify_one();
        assert_eq!(asking.await, super::Merge::Conflicts);
        assert!(client.details.get(&pr.id.0).unwrap().conflicts, "what the presentation read last is what stays");
    }

    #[tokio::test]
    async fn freshness_successful_revalidation_renews_clean_and_next_read_is_cached() {
        let (_home, client, pr) = foreground_fixture();
        let clock = cache_clock(&client.details);
        let source = std::sync::Arc::new(CacheView::new(Some("MERGEABLE")));
        client.use_pr_view(source.clone());
        cached_clean(&client, &pr);
        clock.store(61_000, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(client.merge_state(&pr, &pr.head, 1, std::time::Duration::ZERO).await, super::Merge::Clean);
        println!("clean_cache successful_revalidation provider={:?}", source.metrics());
        assert_eq!(source.metrics(), (1, 0, 4096));
        assert_eq!(client.details.get(&pr.id.0).unwrap().observed_at, Some(61_000));
        clock.store(61_001, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(client.merge_state(&pr, &pr.head, 1, std::time::Duration::ZERO).await, super::Merge::Clean);
        assert_eq!(source.metrics(), (1, 0, 4096), "a fresh renewed answer avoids another provider read");
    }

    #[tokio::test]
    async fn freshness_missing_future_or_overflowing_provenance_requires_revalidation() {
        for observed_at in [None, Some(1001), Some(i64::MIN)] {
            let (_home, client, pr) = foreground_fixture();
            cache_clock(&client.details);
            let source = std::sync::Arc::new(CacheView::new(None));
            client.use_pr_view(source.clone());
            cached_clean(&client, &pr);
            client.details.cache.lock().unwrap().entries.get_mut(&pr.id.0).unwrap().details.as_mut().unwrap().observed_at = observed_at;
            let previous = client.details.get(&pr.id.0).unwrap();
            assert_eq!(client.merge_state(&pr, &pr.head, 1, std::time::Duration::ZERO).await, super::Merge::Unknown);
            assert_eq!(source.metrics(), (1, 1, 0));
            assert_eq!(client.details.get(&pr.id.0).unwrap(), previous);
        }
    }

    #[tokio::test]
    async fn freshness_losing_foreground_cannot_certify_an_expired_background_clean() {
        let (_home, client, pr) = foreground_fixture();
        let state = client.domain.state();
        let clock = cache_clock(&client.details);
        let source = std::sync::Arc::new(ControlledView::new(false));
        client.use_pr_view(source.clone());
        let mut foreground = Box::pin(client.merge_state(&pr, &pr.head, 1, std::time::Duration::ZERO));
        poll_pending(foreground.as_mut());
        client.details.refresh(&state, &CacheView::new(Some("MERGEABLE"))).await;
        let previous = client.details.get(&pr.id.0).unwrap();
        assert_eq!(previous.observed_at, Some(1000));
        clock.store(61_000, std::sync::atomic::Ordering::SeqCst);
        source.release();
        assert_eq!(foreground.await, super::Merge::Unknown, "losing-completion fallback cannot bypass clean expiry");
        assert_eq!(client.details.get(&pr.id.0).unwrap(), previous);
        assert_eq!(client.domain.state(), state);
    }

    #[tokio::test]
    async fn freshness_boundary_expired_clean_cannot_hide_a_returned_foreground_conflict() {
        let (_home, client, pr) = foreground_fixture();
        let state = client.domain.state();
        let clock = cache_clock(&client.details);
        let source = std::sync::Arc::new(ControlledView { mergeable: "CONFLICTING", ..ControlledView::new(false) });
        client.use_pr_view(source.clone());
        let command = foreground_presentation(&pr);
        let mut foreground = Box::pin(client.verify_presentation(&command));
        poll_pending(foreground.as_mut());
        client.details.refresh(&state, &CacheView::new(Some("MERGEABLE"))).await;
        let newest = client.details.get(&pr.id.0).unwrap();
        clock.store(61_000, std::sync::atomic::Ordering::SeqCst);
        source.release();
        assert_eq!(foreground.await.unwrap_err().code, "pr_conflicts", "expired clean is not contradictory authority for matching live conflicts");
        assert_eq!(client.details.get(&pr.id.0).unwrap(), newest, "rejection need not replace or renew the newer cache row");
        assert_eq!(newest.observed_at, Some(1000));
        assert_eq!(client.domain.state(), state);
    }

    #[tokio::test]
    async fn freshness_boundary_fresh_unknown_cannot_hide_a_returned_foreground_conflict() {
        let (_home, client, pr) = foreground_fixture();
        let state = client.domain.state();
        let clock = cache_clock(&client.details);
        let source = std::sync::Arc::new(ControlledView { mergeable: "CONFLICTING", ..ControlledView::new(false) });
        client.use_pr_view(source.clone());
        let command = foreground_presentation(&pr);
        let mut foreground = Box::pin(client.verify_presentation(&command));
        poll_pending(foreground.as_mut());
        clock.store(61_000, std::sync::atomic::Ordering::SeqCst);
        client.details.refresh(&state, &CacheView::new(Some("UNKNOWN"))).await;
        let newest = client.details.get(&pr.id.0).unwrap();
        source.release();
        assert_eq!(foreground.await.unwrap_err().code, "pr_conflicts", "Unknown does not contradict matching live conflicts");
        assert_eq!(client.details.get(&pr.id.0).unwrap(), newest);
        assert_eq!(newest.observed_at, Some(61_000));
        assert_eq!(client.domain.state(), state);
    }

    #[tokio::test]
    async fn freshness_boundary_newer_fresh_clean_still_supersedes_foreground_conflicts() {
        let (_home, client, pr) = foreground_fixture();
        let state = client.domain.state();
        let clock = cache_clock(&client.details);
        let source = std::sync::Arc::new(ControlledView { mergeable: "CONFLICTING", ..ControlledView::new(false) });
        client.use_pr_view(source.clone());
        let command = foreground_presentation(&pr);
        let mut foreground = Box::pin(client.verify_presentation(&command));
        poll_pending(foreground.as_mut());
        clock.store(61_000, std::sync::atomic::Ordering::SeqCst);
        client.details.refresh(&state, &CacheView::new(Some("MERGEABLE"))).await;
        let newest = client.details.get(&pr.id.0).unwrap();
        source.release();
        assert!(foreground.await.is_ok(), "fresh matching later clean remains authoritative");
        assert_eq!(client.details.get(&pr.id.0).unwrap(), newest);
        assert_eq!(newest.observed_at, Some(61_000));
        assert_eq!(client.domain.state(), state);
    }

    #[tokio::test]
    async fn an_image_missing_from_another_branch_is_looked_for_again_when_the_pr_is_presented_again() {
        use alondra_engine_ports::pr_images::fake::{FakeGitHub, PNG};
        let (_home, client, pr) = foreground_fixture();
        let view = std::sync::Arc::new(super::FakePrView::default());
        view.answer(Some(json!({"body":"![shot](https://github.com/fixture/repo/blob/captures/shot.png)",
            "headRefOid":pr.head, "baseRefName":"main", "state":"OPEN", "mergeable":"MERGEABLE"})));
        client.use_pr_view(view);
        client.use_pr_images(std::sync::Arc::new(FakeGitHub::with(&[("fixture/repo", "main", "shot.png", PNG)])));
        assert_eq!(client.verify_presentation(&foreground_presentation(&pr)).await.unwrap_err().code, "pr_images_missing");
        client.use_pr_images(std::sync::Arc::new(FakeGitHub::with(&[("fixture/repo", "captures", "shot.png", PNG)])));
        assert_eq!(client.verify_presentation(&foreground_presentation(&pr)).await, Ok(()), "the branch has it now, at the same commit of the PR");
    }

    #[tokio::test]
    async fn freshness_boundary_wrong_head_or_base_still_returns_unknown() {
        for (field, value) in [("headRefOid", "b".repeat(40)), ("baseRefName", "release".into())] {
            let (_home, client, pr) = foreground_fixture();
            let state = client.domain.state();
            cache_clock(&client.details);
            let source = std::sync::Arc::new(ControlledView { mergeable: "CONFLICTING", ..ControlledView::new(false) });
            client.use_pr_view(source.clone());
            let mut foreground = Box::pin(client.merge_state(&pr, &pr.head, 1, std::time::Duration::ZERO));
            poll_pending(foreground.as_mut());
            let mut background = CacheView::new(Some("MERGEABLE"));
            background.answer.as_mut().unwrap()[field] = value.into();
            client.details.refresh(&state, &background).await;
            let newest = client.details.get(&pr.id.0).unwrap();
            source.release();
            assert_eq!(foreground.await, super::Merge::Unknown);
            assert_eq!(client.details.get(&pr.id.0).unwrap(), newest);
            assert_eq!(client.domain.state(), state);
        }
    }

    #[tokio::test]
    async fn provider_refresh_publishes_independent_prs_before_a_blocked_first_read() {
        let state = watched_prs(4);
        let unchanged = state.clone();
        let details = PrDetails::default();
        details.record("pr-3", Details { title: Some("Last successful observation".into()), ..Default::default() });
        let previous_failed = details.get("pr-3").unwrap();
        let source = ControlledView::new(false);
        let mut refresh = Box::pin(details.refresh(&state, &source));
        poll_pending(refresh.as_mut());
        let partial = details.get("pr-2").is_some() && details.get("pr-4").is_some();
        let pending = source.metrics();
        source.release();
        refresh.await;
        let completed = source.metrics();
        println!("provider_reads offered=4 completed={} errors={} peak_active={} peak_body_bytes={} returned_body_bytes={} partial_before_release={partial} pending_at_checkpoint={}",
            completed.completed, completed.errors, completed.peak, completed.peak_body_bytes,
            completed.returned_body_bytes, pending.active);
        assert_eq!(completed.started, [1, 2, 3, 4]);
        assert_eq!((completed.completed, completed.errors, completed.active), (4, 1, 0));
        assert_eq!(completed.returned_body_bytes, 3 * 4096);
        assert_eq!(details.get("pr-3").unwrap(), previous_failed, "a failed read never renews its last observation");
        assert!(details.get("pr-2").unwrap().observed_at.is_some());
        assert!(serde_json::to_value(details.get("pr-2").unwrap()).unwrap().get("observed_at").is_none(),
            "observation provenance remains private rather than an unused product field");
        assert_eq!(state, unchanged, "detail preparation never writes the domain");
        assert!(partial, "independent details must be published before the first provider read is released");
    }

    #[tokio::test]
    async fn provider_old_background_answer_cannot_replace_a_newer_foreground_observation() {
        let state = watched_prs(1);
        let details = PrDetails::default();
        let source = ControlledView::new(false);
        let mut refresh = Box::pin(details.refresh(&state, &source));
        poll_pending(refresh.as_mut());
        details.record("pr-1", Details {
            title: Some("New foreground observation".into()), head_sha: Some("b".repeat(40)),
            base_ref: Some("release".into()), ..Default::default()
        });
        let newest = details.get("pr-1").unwrap();
        source.release();
        refresh.await;
        assert_eq!(details.get("pr-1").unwrap(), newest, "an older provider answer cannot overwrite the newer head or base");
    }

    #[tokio::test]
    async fn provider_merge_state_requires_the_requested_head_and_base() {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir_all(&home).unwrap();
        let domain = std::sync::Arc::new(crate::engine_tests::open(&home).unwrap());
        let before = domain.state().unwrap();
        let client = crate::client_routes::Client::open(domain.clone(), &home, Default::default());
        let source = std::sync::Arc::new(super::FakePrView::default());
        client.use_pr_view(source.clone());
        let state = watched_prs(1);
        let pr = state.pull_requests.values().next().unwrap();
        for mergeable in ["MERGEABLE", "CONFLICTING"] {
            for (head, base) in [("b".repeat(40), "main"), (pr.head.clone(), "release")] {
                client.details.record(&pr.id.0, Details::default());
                source.answer(Some(json!({"state":"OPEN","headRefOid":head,"baseRefName":base,"mergeable":mergeable})));
                assert_eq!(client.merge_state(pr, &pr.head, 1, std::time::Duration::ZERO).await, super::Merge::Unknown,
                    "a different head or base is not an authoritative answer about the requested PR revision");
            }
        }
        for (mergeable, expected) in [("MERGEABLE", super::Merge::Clean), ("CONFLICTING", super::Merge::Conflicts)] {
            client.details.record(&pr.id.0, Details::default());
            source.answer(Some(json!({"state":"OPEN","headRefOid":pr.head,"baseRefName":"main","mergeable":mergeable})));
            assert_eq!(client.merge_state(pr, &pr.head, 1, std::time::Duration::ZERO).await, expected);
        }
        assert_eq!(domain.state().unwrap(), before, "provider preparation never writes or authorizes effects");
    }

    #[tokio::test]
    async fn provider_cached_clean_answer_for_another_base_is_not_authority() {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir_all(&home).unwrap();
        let domain = std::sync::Arc::new(crate::engine_tests::open(&home).unwrap());
        let client = crate::client_routes::Client::open(domain, &home, Default::default());
        let source = std::sync::Arc::new(super::FakePrView::default());
        client.use_pr_view(source);
        let state = watched_prs(1);
        let pr = state.pull_requests.values().next().unwrap();
        client.details.record(&pr.id.0, Details { head_sha: Some(pr.head.clone()), base_ref: Some("release".into()), ..Default::default() });
        assert_eq!(client.merge_state(pr, &pr.head, 1, std::time::Duration::ZERO).await, super::Merge::Unknown,
            "a cached clean answer about another base cannot bypass a failed current read");
    }

    #[test]
    fn provider_stale_conflicts_do_not_hand_back_a_new_head_or_base() {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir_all(&home).unwrap();
        let domain = crate::engine_tests::open(&home).unwrap();
        run(&domain, Actor::System, "agent", Command::RegisterAgent { agent_id: "agent".into(), name: "Fixture".into(), at: 0 });
        run(&domain, Actor::User { user_id: "user".into() }, "request", Command::CreateRequest {
            request_id: "request".into(), body: "Review".into(), auto_merge: false, maintenance: false, message: false,
        });
        run(&domain, Actor::Orchestrator { generation: 0 }, "task", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "task".into(), request_id: "request".into(), title: "Review".into(), agent_id: Some("agent".into()),
            review_prs: true, dependencies: Default::default(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/synthetic")),
        });
        run(&domain, Actor::Agent { agent_id: "agent".into() }, "pr", Command::RegisterPr {
            task_id: "task".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "fixture/repo".into(),
            number: 1, head: "new-head".into(), base: "release".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
        });
        present(&domain, "presentation", "new-head");
        let details = PrDetails::default();
        for (head, base) in [("old-head", "release"), ("new-head", "main")] {
            details.record("pr", Details { conflicts: true, head_sha: Some(head.into()), base_ref: Some(base.into()), ..Default::default() });
            hand_back_conflicts(&domain, &details, "User");
            assert!(conflicts_told(&domain).is_empty(), "conflicts from a different head or base are not authority for feedback");
        }
        details.record("pr", Details { conflicts: true, head_sha: Some("new-head".into()), base_ref: Some("release".into()), ..Default::default() });
        hand_back_conflicts(&domain, &details, "User");
        assert_eq!(conflicts_told(&domain).len(), 1, "matching provider facts still hand conflicts back once");
    }

    #[tokio::test]
    async fn provider_partial_details_are_visible_in_a_real_view_before_first_release() {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir_all(&home).unwrap();
        let domain = std::sync::Arc::new(crate::engine_tests::open(&home).unwrap());
        for number in 1..=2 {
            let agent = format!("agent-{number}");
            let request = format!("request-{number}");
            let task = format!("task-{number}");
            run(&*domain, Actor::System, &agent, Command::RegisterAgent { agent_id: agent.clone().into(), name: "Fixture".into(), at: 0 });
            run(&*domain, Actor::User { user_id: "user".into() }, &request, Command::CreateRequest {
                request_id: request.clone().into(), body: "Review".into(), auto_merge: false, maintenance: false, message: false,
            });
            run(&*domain, Actor::Orchestrator { generation: 0 }, &task, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
                task_id: task.clone().into(), request_id: request.into(), title: "Review".into(),
                agent_id: Some(agent.clone().into()), review_prs: true, dependencies: Default::default(), stack: None,
                launch: Some(alondra_domain_model::LaunchPlan::new("node", "/synthetic")),
            });
            run(&*domain, Actor::Agent { agent_id: agent.into() }, &format!("pr-{number}"), Command::RegisterPr {
                task_id: task.into(), pr_id: format!("pr-{number}").into(), host: "github.com".into(),
                repository: format!("fixture/repo-{number}"), number, head: "a".repeat(40),
                base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
            });
        }
        let state = domain.state().unwrap();
        let client = crate::client_routes::Client::open(domain.clone(), &home, Default::default());
        async fn get(client: &crate::client_routes::Client, path: &str) -> serde_json::Value {
            let response = crate::views::routes::relay(client, "fixture-device", path).await;
            assert_eq!(response.status(), axum::http::StatusCode::OK);
            let bytes = axum::body::to_bytes(response.into_body(), crate::views::VIEW_BUDGET_BYTES).await.unwrap();
            serde_json::from_slice(&bytes).unwrap()
        }
        let path = "/views/pull_request:pr-2?protocol=1&client=mac&lang=en";
        let initial = get(&client, path).await;
        assert_eq!(initial["title"], "PR #2");
        let source = ControlledView::new(false);
        let mut refresh = Box::pin(client.details.refresh(&state, &source));
        poll_pending(refresh.as_mut());
        let partial = get(&client, &format!("{path}&known={}", initial["version"].as_str().unwrap())).await;
        assert_eq!(partial["title"], "Provider PR 2", "the real view GET does not wait for the other PR's provider");
        assert_ne!(partial["unchanged"], true, "the previously rendered fallback does not mask the new details");
        assert!(client.details.get("pr-1").is_none(), "first provider remains held while the second is visible");
        assert_eq!(source.metrics().active, 1);
        assert_eq!(domain.state().unwrap(), state, "publishing readonly details changes no domain state");
        source.release();
        refresh.await;
    }

    #[tokio::test]
    async fn provider_overlapping_refreshes_share_the_pending_read_bound() {
        let state = watched_prs(6);
        let details = PrDetails::default();
        let source = ControlledView::new(true);
        let mut first = Box::pin(details.refresh(&state, &source));
        let mut second = Box::pin(details.refresh(&state, &source));
        poll_pending(first.as_mut());
        poll_pending(second.as_mut());
        let pending = source.metrics();
        assert!(pending.active <= 2 && pending.started.len() <= 2,
            "overlapping refreshes of the same cache may not admit two sets of pending reads");
        assert!(pending.peak_body_bytes <= 2 * 4096);
        drop(first);
        drop(second);
        assert_eq!((source.metrics().active, source.metrics().active_body_bytes), (0, 0));
    }

    #[tokio::test]
    async fn provider_pending_read_admission_and_cancellation_are_bounded() {
        let state = watched_prs(6);
        let details = PrDetails::default();
        let source = ControlledView::new(true);
        let mut refresh = Box::pin(details.refresh(&state, &source));
        poll_pending(refresh.as_mut());
        let pending = source.metrics();
        assert!(!pending.started.is_empty());
        assert!(pending.started.len() <= 2, "only two pending provider reads may be admitted");
        assert!(pending.active <= 2 && pending.peak_body_bytes <= 2 * 4096);
        drop(refresh);
        assert_eq!((source.metrics().active, source.metrics().active_body_bytes), (0, 0),
            "dropping the refresh drops all its owned provider futures and bodies");
    }

    #[test]
    fn details_keep_the_change_size_and_each_check_by_name() {
        let details = parse("pr-1", 7, &json!({
            "title": "Editor", "additions": 120, "deletions": 30, "changedFiles": 4,
            "mergeable": "MERGEABLE", "state": "OPEN",
            "statusCheckRollup": [
                {"name": "build", "status": "COMPLETED", "conclusion": "SUCCESS"},
                {"name": "ui tests", "status": "IN_PROGRESS"}]
        }));
        assert_eq!((details.additions, details.deletions, details.changed_files), (120, 30, 4));
        assert_eq!(details.checks.iter().map(|check| check.name.as_str()).collect::<Vec<_>>(), ["build", "ui tests"]);
    }
}

#[cfg(test)]
#[cfg(not(feature = "real-hosts"))]
mod visible_projection_regression {
    use super::*;

    #[test]
    fn a_check_that_has_not_finished_is_pending_and_only_a_pass_is_green() {
        use alondra_core::pr::CheckState as Github;
        use alondra_view_model::CheckState as View;
        let details = Details {
            checks: [Github::Passed, Github::Failed, Github::Running, Github::Other].into_iter()
                .map(|state| Check { name: "build".into(), state, url: None }).collect(),
            ..Default::default()
        };
        assert_eq!(details.into_live().checks.into_iter().map(|check| check.state).collect::<Vec<_>>(),
            [View::Pass, View::Fail, View::Pending, View::Pending]);
    }
    use std::sync::atomic::{AtomicI64, Ordering};

    #[test]
    fn identical_visible_details_refresh_freshness_without_invalidating_views() {
        let details = PrDetails::default();
        let now = Arc::new(AtomicI64::new(1_000));
        let clock = now.clone();
        *details.clock.lock().unwrap() = Some(Arc::new(move || clock.load(Ordering::SeqCst)));
        let original = Details {
            title: Some("Export report".into()), body: Some("Ready for review".into()),
            head_sha: Some("head-one".into()), base_ref: Some("main".into()),
            checks: vec![Check { name: "build".into(), state: alondra_core::pr::CheckState::Running, url: None }],
            ..Default::default()
        };
        details.record("pr", original.clone());
        let version = details.version();
        now.store(61_000, Ordering::SeqCst);
        details.record("pr", original.clone());
        let fresh = details.get("pr").unwrap();
        assert_eq!(fresh.observed_at, Some(61_000));
        assert!(fresh.fresh_at(61_001), "freshness remains current for the merge path");
        assert_eq!(details.version(), version, "a timestamp-only refresh changes no view");

        let mut invisible = original.clone();
        invisible.head_sha = Some("head-two".into());
        invisible.checks[0].url = Some("https://example.com/build".into());
        invisible.checks[0].state = alondra_core::pr::CheckState::Other;
        details.record("pr", invisible.clone());
        assert_eq!(details.get("pr").unwrap().head_sha, invisible.head_sha);
        assert_eq!(details.version(), version, "both raw check states show Pending; head and check URLs are not shown");

        invisible.title = Some("Export report with totals".into());
        details.record("pr", invisible);
        assert_eq!(details.version(), version + 1, "a changed visible title invalidates views");
    }

    fn image(label: &str) -> PrImage {
        PrImage {
            span: 0..1, dest: 0..1, url: "https://example.com/image.png".into(),
            alt: label.into(), html: false,
            shown: Shown::Stored { route: "/pr-images/example.png".into() },
        }
    }

    #[test]
    fn completing_identical_raw_details_invalidates_a_displaced_image_overlay() {
        let details = PrDetails::default();
        *details.clock.lock().unwrap() = Some(Arc::new(|| 1_000));
        let raw = Details { body: Some("Original body".into()), images: vec![image("original")], ..Default::default() };
        details.record("pr", raw.clone());
        let overlay = details.begin("pr");
        details.cache.lock().unwrap().entries.get_mut("pr").unwrap().images = Some(Images {
            body: "Newer image body".into(), head: "head".into(), brought: vec![image("newer")], retry: false, read: overlay,
        });
        assert_eq!(details.get("pr").unwrap().body.as_deref(), Some("Newer image body"));
        assert_eq!(details.live("pr").images, vec![image("newer")]);
        let version = details.version();
        details.record("pr", raw);
        assert_eq!(details.version(), version + 1, "accepted advancement changes the effective overlay even when raw details match");
        let latest = details.live("pr");
        assert_eq!(latest.body.as_deref(), Some("Original body"));
        assert_eq!(latest.images, vec![image("original")]);
    }

    #[test]
    fn matching_body_keeps_the_image_overlay_without_invalidating_identical_output() {
        let details = PrDetails::default();
        let raw = Details { body: Some("Same body".into()), ..Default::default() };
        details.record("pr", raw.clone());
        let overlay = details.begin("pr");
        details.cache.lock().unwrap().entries.get_mut("pr").unwrap().images = Some(Images {
            body: "Same body".into(), head: "head".into(), brought: vec![image("kept")], retry: false, read: overlay,
        });
        let before = details.live("pr");
        let version = details.version();
        details.record("pr", raw);
        assert_eq!(details.live("pr"), before);
        assert_eq!(details.version(), version, "the matching-body fallback retains the same effective images");
    }

    #[test]
    fn visible_check_image_and_merge_state_changes_each_invalidate() {
        let details = PrDetails::default();
        let raw = Details {
            checks: vec![Check { name: "build".into(), state: alondra_core::pr::CheckState::Running, url: None }],
            ..Default::default()
        };
        details.record("pr", raw.clone());
        let version = details.version();
        let mut changed = raw;
        changed.checks[0].state = alondra_core::pr::CheckState::Passed;
        details.record("pr", changed.clone());
        assert_eq!(details.version(), version + 1);
        assert_eq!(details.live("pr").checks[0].state, alondra_view_model::CheckState::Pass);
        changed.images = vec![image("published")];
        details.record("pr", changed.clone());
        assert_eq!(details.version(), version + 2);
        assert_eq!(details.live("pr").images, changed.images);
        changed.blocked = true;
        details.record("pr", changed);
        assert_eq!(details.version(), version + 3);
        assert!(details.live("pr").blocked);
    }

    #[test]
    fn an_older_completion_cannot_change_effective_details_or_freshness() {
        let details = PrDetails::default();
        let old = details.begin("pr");
        let new = details.begin("pr");
        assert!(details.complete("pr", new, Details { title: Some("New observation".into()), ..Default::default() }));
        let before = details.get("pr").unwrap();
        let version = details.version();
        assert!(!details.complete("pr", old, Details { title: Some("Older observation".into()), ..Default::default() }));
        assert_eq!(details.get("pr").unwrap(), before);
        assert_eq!(details.version(), version);
    }
}
