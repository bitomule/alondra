//! What GitHub says about each open pull request that the domain does not keep: its
//! title, checks and whether it merges cleanly. Refreshed in the background and read from
//! memory, so a client's poll never waits on `gh`.
use crate::locks::Poisonable as _;
use alondra_domain_model::{
    Actor, Command, CommandEnvelope, DeliveryTarget, DomainError, DomainState, Instruction, InteractionPayload,
    PrState, PullRequest, PROTOCOL_VERSION,
};
use alondra_core::pr::Check;
use alondra_view_model::{LiveCheck, LivePullRequest};
use alondra_view_model::pr_images::{PrImage, Shown};
use alondra_engine_ports::branch_refresh::{Planned, RefreshRequest};
use alondra_engine_ports::github::{GhFailure, GitHubImages};
use crate::views::observation::{Observation as ViewObservation, Metric};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(crate) type Viewed<'a> = Pin<Box<dyn Future<Output = Option<Value>> + Send + 'a>>;
pub(crate) type Answered<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// `gh pr view --json`, behind a pointer so a test can answer for GitHub.
pub trait PrView: Send + Sync + 'static {
    fn view<'a>(&'a self, url: &'a str) -> Viewed<'a>;

    /// `view`, with why GitHub did not answer: a spent API limit says when it resets.
    fn read<'a>(&'a self, url: &'a str) -> Answered<'a, Result<Value, GhFailure>> {
        Box::pin(async move { self.view(url).await.ok_or_else(|| GhFailure::Unreadable("GitHub did not report the pull request".to_owned())) })
    }

    /// Whether the round that keeps the details current reads a repository's pull requests
    /// together with `view_many`; otherwise it reads each one with `view`.
    fn batches(&self) -> bool {
        false
    }

    /// `view` of the pull requests `numbers` of one repository, each with the time its read
    /// started, for the round that keeps the details current.
    fn view_many<'a>(&'a self, host: &'a str, repository: &'a str, numbers: &'a [u64]) -> Answered<'a, Vec<(u64, i64, Result<Value, GhFailure>)>> {
        Box::pin(async move {
            let mut viewed = Vec::with_capacity(numbers.len());
            for number in numbers {
                let started = alondra_engine_ports::github::read_start();
                viewed.push((*number, started, self.read(&alondra_engine_ports::github::pr_url(host, repository, *number)).await));
            }
            viewed
        })
    }
}

/// GitHub as a test sets it: `None` is GitHub not answering.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct FakePrView(pub Mutex<Option<Value>>);

#[cfg(test)]
impl FakePrView {
    pub(crate) fn answer(&self, view: Option<Value>) {
        *self.0.lock().unwrap() = view;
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
}

/// Any `Gh` as the view of pull requests: the registered GitHub, or a scenario's whole GitHub.
pub struct ViaGh<G: ?Sized>(pub Arc<G>);

impl<G: alondra_engine_ports::github::Gh + Send + Sync + ?Sized + 'static> PrView for ViaGh<G> {
    fn view<'a>(&'a self, url: &'a str) -> Viewed<'a> {
        self.0.view(url)
    }
    fn read<'a>(&'a self, url: &'a str) -> Answered<'a, Result<Value, GhFailure>> {
        self.0.read(url)
    }
    fn batches(&self) -> bool {
        true
    }
    fn view_many<'a>(&'a self, host: &'a str, repository: &'a str, numbers: &'a [u64]) -> Answered<'a, Vec<(u64, i64, Result<Value, GhFailure>)>> {
        self.0.view_many(host, repository, numbers)
    }
}

struct PrViewObserver(Arc<dyn PrView>);

impl alondra_engine_ports::github::PrObserver for PrViewObserver {
    fn observe<'a>(&'a self, host: &'a str, repository: &'a str, number: u64) -> alondra_engine_ports::github::Observed<'a> {
        Box::pin(async move {
            let url = alondra_engine_ports::github::pr_url(host, repository, number);
            let answer = self.0.read(&url).await?;
            alondra_engine_ports::github::pr_facts(&answer).map_err(GhFailure::Unreadable)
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

/// Why a delivery is refused when its pull requests could not be read: GitHub's spent API limit,
/// with when it resets, or GitHub not answering.
pub(crate) fn refusal_of(error: &anyhow::Error) -> DomainError {
    match error.chain().find_map(|cause| cause.downcast_ref::<GhFailure>()).filter(|failure| failure.rate_limited()) {
        Some(failure) => {
            let reset = failure.resets_at().map_or_else(|| "in under an hour".to_owned(), |reset| format!("at {}", alondra_engine_ports::github::utc_minute(reset)));
            DomainError::new("github_rate_limited", format!("GitHub's API limit for this account is spent; it resets {reset}: present the result again then"))
        }
        None => DomainError::new("github_unreachable", "GitHub could not confirm the task's pull requests: present the result again when it answers"),
    }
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

    fn live(&self) -> Option<LivePullRequest> {
        self.effective().map(Details::into_live)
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
        self.bring_for(pr, &body, &head, read, github, home).await
    }

    /// The images of `body`, a description of `pr` at `head` read by request `read`, kept for the
    /// clients: a description read after the details shows in their place until they read it too.
    async fn bring_for(&self, pr: &PullRequest, body: &str, head: &str, read: u64, github: &dyn GitHubImages, home: &std::path::Path) -> Vec<PrImage> {
        let target = alondra_engine_ports::pr_images::Target { host: &pr.host, repository: &pr.repository, number: pr.number, head };
        let known: BTreeMap<String, Shown> = {
            let cache = self.cache.lock_or_recover("the pull request details");
            let images = cache.entries.get(&pr.id.0).and_then(|entry| entry.images.as_ref());
            if let Some(images) = images.filter(|images| images.body == body && images.head == head && !images.retry && images.read >= read) {
                return images.brought.clone();
            }
            images.map(|images| alondra_engine_ports::pr_images::lasting(&target, &images.brought, images.head == head)).unwrap_or_default()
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

    fn complete(&self, pr_id: &str, request: u64, details: Details) -> bool {
        let now = self.now();
        self.accept(pr_id, request, details, now, false)
    }

    /// `complete` for a read another round may have made moments ago, which started at `started`:
    /// one that started before the details kept were read is older than them and is refused, and
    /// the details it brings are as old as it.
    fn complete_read_at(&self, pr_id: &str, request: u64, details: Details, started: i64) -> bool {
        self.accept(pr_id, request, details, started, true)
    }

    fn accept(&self, pr_id: &str, request: u64, mut details: Details, observed_at: i64, not_older: bool) -> bool {
        let mut cache = self.cache.lock_or_recover("the pull request details");
        let Some(entry) = cache.entries.get_mut(pr_id).filter(|entry| entry.accepted <= request
            && (!not_older || entry.details.as_ref().and_then(|kept| kept.observed_at).is_none_or(|kept| kept <= observed_at))) else {
            self.observation.add(Metric::PrRejected, 1);
            return false;
        };
        let before = entry.live();
        entry.accepted = request;
        details.observed_at = Some(observed_at);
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

    /// Two reads at a time, so one GitHub is slow to answer never holds back the others: of a
    /// repository's pull requests together when the source reads them so, one by one otherwise.
    pub(crate) async fn refresh(&self, state: &DomainState, source: &dyn PrView) {
        let _refresh = self.refresh.lock().await;
        self.keep_only(state);
        let open: Vec<&PullRequest> = state.pull_requests.values().filter(|pr| pr.is_tracked() && pr.state == PrState::Open).collect();
        if !source.batches() {
            let pending = Mutex::new(open.into_iter());
            let read = || async {
                loop {
                    let Some(pr) = pending.lock_or_recover("the pull request refresh").next() else { break };
                    let request = self.begin(&pr.id.0);
                    let url = alondra_engine_ports::github::pr_url(&pr.host, &pr.repository, pr.number);
                    if let Some(view) = source.view(&url).await {
                        self.complete(&pr.id.0, request, parse(&pr.id.0, pr.number, &view));
                    }
                }
            };
            tokio::join!(read(), read());
            return;
        }
        let mut repositories: Vec<(&str, &str)> = vec![];
        for pr in &open {
            if !repositories.contains(&(pr.host.as_str(), pr.repository.as_str())) {
                repositories.push((&pr.host, &pr.repository));
            }
        }
        let pending = Mutex::new(repositories.into_iter());
        let read = || async {
            loop {
                let Some((host, repository)) = pending.lock_or_recover("the pull request refresh").next() else { break };
                let of_repository: Vec<&PullRequest> = open.iter().copied().filter(|pr| pr.host == host && pr.repository == repository).collect();
                let requests: Vec<u64> = of_repository.iter().map(|pr| self.begin(&pr.id.0)).collect();
                let numbers: Vec<u64> = of_repository.iter().map(|pr| pr.number).collect();
                let viewed: BTreeMap<u64, (i64, Result<Value, GhFailure>)> = source.view_many(host, repository, &numbers).await
                    .into_iter().map(|(number, started, view)| (number, (started, view))).collect();
                for (pr, request) in of_repository.into_iter().zip(requests) {
                    if let Some((started, Ok(view))) = viewed.get(&pr.number) {
                        self.complete_read_at(&pr.id.0, request, parse(&pr.id.0, pr.number, view), *started);
                    }
                }
            }
        };
        tokio::join!(read(), read());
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
        self.details.bring_for(pr, &body, &head, read, &*github, &self.home).await.into_iter()
            .filter(|image| matches!(&image.shown, Shown::Unavailable { problem, .. } if problem.missing()))
            .collect()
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
        let view = self.pr_view();
        let url = alondra_engine_ports::github::pr_url(&pr.host, &pr.repository, pr.number);
        for attempt in 0..attempts {
            if attempt > 0 {
                alondra_core::clock::sleep(pause).await;
            }
            let request = self.details.begin(&pr.id.0);
            let Some(answer) = view.view(&url).await else { return Merge::Unknown };
            let details = parse(&pr.id.0, pr.number, &answer);
            if !details.matches_revision(head, &pr.base) { continue; }
            let merge = details.merge();
            if !self.details.complete(&pr.id.0, request, details) {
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
            if self.merge_state(pr, head, PRESENT_ATTEMPTS, PRESENT_PAUSE).await == Merge::Conflicts {
                if let Some(updated) = self.bring_up_to_date(&state, task_id, pr).await {
                    return Err(updated);
                }
                return Err(conflicts_refusal(&state, task_id, pr));
            }
            let missing = self.missing_images(pr).await;
            if !missing.is_empty() {
                return Err(DomainError::new("pr_images_missing", missing_images_text(pr, &missing)));
            }
            if let Some(github) = self.domain.ports().port::<alondra_engine_ports::github::GitHub>() {
                if let Ok(verdict) = github.merger.verdict(pr).await {
                    let _ = self.api.pull_requests.record_verdict(&*self.domain, pr, verdict);
                }
            }
        }
        Ok(())
    }

    /// A conflicting PR whose only files in conflict are derived is brought up to date with its
    /// base in the task's own worktree, and the node is told the head to present again: `None` when
    /// that cannot be done, and the conflict is the node's to resolve.
    async fn bring_up_to_date(&self, state: &alondra_domain_model::DomainState, task_id: &alondra_domain_model::TaskId, pr: &PullRequest) -> Option<DomainError> {
        let refresher = self.domain.ports().branch_refresher()?;
        let worktree = self.domain.ports().spec_worktrees()?.own(state, task_id)?;
        let url = alondra_engine_ports::github::pr_url(&pr.host, &pr.repository, pr.number);
        let facts = self.pr_view().view(&url).await.and_then(|answer| alondra_engine_ports::github::pr_facts(&answer).ok())?;
        let head_ref = facts.identity.map(|identity| identity.head_ref).filter(|head_ref| !head_ref.is_empty())?;
        let request = RefreshRequest { worktree, base: pr.base.clone(), head_ref, head: pr.head.clone(), method: state.branch_update };
        let work = alondra_core::clock::spawn_blocking(move || match refresher.plan(&request) {
            Planned::Ready(refresh) => refresher.publish(&request, &refresh).map(|()| refresh),
            Planned::NotDerived { conflicted } => Err(format!("files that are not derived conflict: {}", conflicted.join(", "))),
            Planned::Unavailable(reason) => Err(reason),
        });
        match alondra_core::clock::timeout(REFRESH_LIMIT, work).await {
            Ok(Ok(Ok(refresh))) => {
                log!("brought {} up to date with {} at {}, taking {} derived files from it", pr.id, pr.base, refresh.new_head, refresh.taken.len());
                Some(alondra_domain_model::presentation_brought_up_to_date(&url, &pr.base, &refresh.new_head, &refresh.taken))
            }
            Ok(Ok(Err(reason))) => {
                log!("did not bring {} up to date with {}: {reason}", pr.id, pr.base);
                None
            }
            Ok(Err(_)) | Err(_) => {
                log!("bringing {} up to date with {} did not finish", pr.id, pr.base);
                None
            }
        }
    }

    /// A delivered pull request the user has not accepted that conflicts with its base only in derived
    /// files is brought up to date, and one Alondra already updated is settled. The pull requests it
    /// took in hand, or is waiting on GitHub for, are returned: their conflict is not the node's.
    pub(crate) async fn bring_delivered_up_to_date(&self) -> std::collections::BTreeSet<alondra_domain_model::PrId> {
        use alondra_engine_ports::branch_refresh::Outcome;
        use alondra_engine_ports::github::PrMerger as _;
        let mut taken = std::collections::BTreeSet::new();
        let Some(updates) = self.domain.ports().delivered_updates() else { return taken };
        let state = self.domain.state();
        let github = self.pr_merger();
        for pr in state.pull_requests.values().filter(|pr| pr.state == PrState::Open) {
            let live = state.live_refresh(&pr.id).is_some();
            let conflicting = self.details.get(&pr.id.0).is_some_and(|details| details.conflicts && details.matches_revision(&pr.head, &pr.base));
            if !live && !conflicting {
                continue;
            }
            let Some(presentation) = crate::views::actions::pr_presentation(&state, pr) else { continue };
            let InteractionPayload::Delivery { acceptance, .. } = &presentation.payload else { continue };
            if acceptance.as_ref().is_some_and(|acceptance| acceptance.valid) || state.handed_back(presentation).is_some() || conflicts_sent(&state, pr) {
                continue;
            }
            let Ok(status) = github.status(pr).await else { continue };
            match updates.bring_up_to_date(&*self.domain, pr, &status).await {
                Ok(Outcome::Declined(reason)) => log!("{} is not brought up to date with {}: {reason}", pr.id, pr.base),
                Ok(Outcome::Pending | Outcome::Current { .. }) => {
                    taken.insert(pr.id.clone());
                }
                Ok(Outcome::Expired { head, what }) => {
                    taken.insert(pr.id.clone());
                    if let Err(error) = updates.hand_back_expired(&*self.domain, &pr.id, &head, &what) {
                        log!("could not hand {} back to its node: {error:#}", pr.id);
                    }
                }
                Err(error) => log!("could not bring {} up to date: {error:#}", pr.id),
            }
        }
        taken
    }

    /// A node presenting a result is judged on every PR of its task, the ones it just opened too.
    pub(crate) async fn catch_up_task(&self, command: &Command) -> Result<(), DomainError> {
        let Command::PresentResult { task_id, interaction_id, is_final, .. } = command else { return Ok(()) };
        if self.domain.state().interactions.contains_key(interaction_id) {
            return Ok(());
        }
        let source = PrViewObserver(self.pr_view());
        let github = self.domain.ports().port::<alondra_engine_ports::github::GitHub>()
            .ok_or_else(|| DomainError::new("github_unreachable", "Alondra has no GitHub to confirm the task's pull requests"))?;
        if let Err(error) = self.api.pull_requests.catch_up_task(&*self.domain, &github, &source, task_id, *is_final).await {
            log!("could not read the PRs of {task_id} from GitHub: {error:#}");
            return Err(refusal_of(&error));
        }
        Ok(())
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
            let Some(facts) = view.view(&url).await.and_then(|answer| alondra_engine_ports::github::pr_facts(&answer).ok()) else { continue };
            let (Some(tip), Ok(default_branch)) = (facts.base_head, merger.default_branch(pr).await) else { continue };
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
                let Some(facts) = view.view(&url).await.and_then(|answer| alondra_engine_ports::github::pr_facts(&answer).ok()) else { continue };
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
const REFRESH_LIMIT: Duration = Duration::from_secs(300);
const PRESENT_PAUSE: Duration = Duration::from_secs(2);
const HEAD_ATTEMPTS: usize = 3;
const HEAD_PAUSE: Duration = if cfg!(test) { Duration::ZERO } else { Duration::from_secs(2) };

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
pub(crate) fn hand_back_conflicts_except(domain: &dyn alondra_engine_ports::Runtime, details: &PrDetails, name: &str, except: &std::collections::BTreeSet<alondra_domain_model::PrId>) {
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
            base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None });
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
            base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None });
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

    pub(super) fn watched_prs(count: u64) -> alondra_domain_model::DomainState {
        watched_prs_in(count, count)
    }

    /// `count` watched pull requests, spread over `repositories` repositories in turn.
    pub(super) fn watched_prs_in(count: u64, repositories: u64) -> alondra_domain_model::DomainState {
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
                repository: format!("fixture/repo-{}", (number - 1) % repositories + 1), number, head: "a".repeat(40),
                base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None,
            });
        }
        state.validate().unwrap();
        state
    }

    fn poll_pending(future: std::pin::Pin<&mut impl std::future::Future>) {
        let waker = std::task::Waker::noop();
        assert!(future.poll(&mut std::task::Context::from_waker(waker)).is_pending());
    }

    pub(super) fn foreground_fixture() -> (crate::test_support::Directory, std::sync::Arc<crate::client_routes::Client>, alondra_domain_model::PullRequest) {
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
            number: 1, head: "a".repeat(40), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None,
        });
        let pr = domain.state().unwrap().pull_requests[&"pr-1".into()].clone();
        let client = crate::client_routes::Client::open(domain, &home, Default::default());
        client.details.record(&pr.id.0, Details {
            title: Some("Prior unknown observation".into()), head_sha: Some(pr.head.clone()),
            base_ref: Some(pr.base.clone()), mergeability_unknown: true, ..Default::default()
        });
        (home, client, pr)
    }

    pub(super) fn foreground_presentation(pr: &alondra_domain_model::PullRequest) -> Command {
        let targets = vec![DeliveryTarget::PullRequest { pr_id: pr.id.clone(), head: pr.head.clone() }];
        Command::PresentResult {
            checklist: Vec::new(),
            attachments: vec![], task_id: pr.task_id.clone(), interaction_id: "candidate".into(), body: "Ready".into(),
            is_final: true, nothing_to_review: false,
            card: alondra_domain_model::CardSpec::delivery("Review", &targets, true), targets,
        }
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
            task.stages.runs.push(alondra_domain_model::TaskRun { generation: 3, agent: "agent".into(), role: Some(role), provider: Default::default(), account: None, model: None });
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
            number: 1, head: "new-head".into(), base: "release".into(), allowed_methods: vec![MergeMethod::Squash], branch: None,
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
                base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None,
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

    /// GitHub as a delivery reads it while both of its limits are spent.
    struct Spent(u64);

    impl super::PrView for Spent {
        fn view<'a>(&'a self, _url: &'a str) -> super::Viewed<'a> {
            Box::pin(async { None })
        }
        fn read<'a>(&'a self, _url: &'a str) -> super::Answered<'a, Result<serde_json::Value, alondra_engine_ports::github::GhFailure>> {
            let reset = self.0;
            Box::pin(async move { Err(alondra_engine_ports::github::GhFailure::RateLimited("API rate limit already exceeded for user ID 1.".into(), Some(reset))) })
        }
    }

    // spec: legacy.github-api-limit/delivery-while-the-limit-is-spent
    #[tokio::test]
    async fn a_delivery_github_refuses_for_its_spent_limit_is_refused_naming_the_reset_never_as_unreachable() {
        use alondra_engine_ports::github::PrObserver as _;
        let observer = super::PrViewObserver(std::sync::Arc::new(Spent(1_800_000_000)));
        let read = observer.observe("github.com", "ana/site", 7).await.unwrap_err();
        assert_eq!(read.resets_at(), Some(1_800_000_000), "the delivery's read keeps GitHub's limit and its reset: {read:?}");
        let failed = anyhow::Error::new(read).context("Could not read ana/site#7 before the final delivery");
        let refused = super::refusal_of(&failed);
        assert_eq!(refused.code, "github_rate_limited");
        assert!(refused.message.contains("2027-01-15 08:00 UTC"), "{}", refused.message);
        let unreachable = super::refusal_of(&anyhow::Error::new(alondra_engine_ports::github::GhFailure::TimedOut("gh pr view did not finish within 30 s".into())));
        assert_eq!(unreachable.code, "github_unreachable");
    }

    /// GitHub for a delivery: what the read of each pull request answers, through REST or GraphQL.
    struct Answers(Result<serde_json::Value, alondra_engine_ports::github::GhFailure>);

    impl super::PrView for Answers {
        fn view<'a>(&'a self, _url: &'a str) -> super::Viewed<'a> {
            Box::pin(async { None })
        }
        fn read<'a>(&'a self, _url: &'a str) -> super::Answered<'a, Result<serde_json::Value, alondra_engine_ports::github::GhFailure>> {
            let answer = self.0.clone();
            Box::pin(async move { answer })
        }
    }

    // spec: legacy.github-api-limit/delivery-while-the-limit-is-spent
    /// The delivery route itself: a read GitHub refuses for both of its limits refuses the delivery
    /// as the limit, naming its reset, records nothing, and is never "unreachable"; a read REST
    /// answers lets the delivery go on.
    #[tokio::test]
    async fn a_delivery_is_refused_for_githubs_limit_through_its_route_and_goes_on_when_rest_answers() {
        let (_home, client, pr) = super::tests::foreground_fixture();
        let before = client.domain.state();
        let spent = alondra_engine_ports::github::GhFailure::RateLimited("API rate limit already exceeded for user ID 1.".into(), Some(1_800_000_000));
        client.use_pr_view(std::sync::Arc::new(Answers(Err(spent))));
        let refused = client.catch_up_task(&super::tests::foreground_presentation(&pr)).await.unwrap_err();
        assert_eq!(refused.code, "github_rate_limited", "{}", refused.message);
        assert!(refused.message.contains("2027-01-15 08:00 UTC"), "{}", refused.message);
        assert_eq!(client.domain.state(), before, "a refused delivery records nothing");

        let viewed = serde_json::json!({"state": "OPEN", "headRefOid": pr.head, "headRefName": "duo", "baseRefName": "main", "mergeable": "MERGEABLE",
            "mergeStateStatus": "CLEAN", "statusCheckRollup": [], "fullDatabaseId": "1", "id": "PR_1", "url": "https://github.com/fixture/repo/pull/1"});
        client.use_pr_view(std::sync::Arc::new(Answers(Ok(viewed))));
        client.catch_up_task(&super::tests::foreground_presentation(&pr)).await.unwrap();
    }

    /// GitHub behind the production view (`ViaGh` over an `Arc`): it reads a repository's pull
    /// requests together, and answers each read alone with the spent limit when `spent` says so.
    #[derive(Default)]
    struct Adapter {
        together: std::sync::Mutex<Vec<(String, Vec<u64>)>>,
        alone: std::sync::atomic::AtomicUsize,
        spent: Option<u64>,
    }

    impl alondra_engine_ports::github::Gh for Adapter {
        fn view<'a>(&'a self, _url: &'a str) -> alondra_engine_ports::github::Read<'a, Option<serde_json::Value>> {
            self.alone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async { None })
        }
        fn read<'a>(&'a self, _url: &'a str) -> alondra_engine_ports::github::Read<'a, Result<serde_json::Value, alondra_engine_ports::github::GhFailure>> {
            let spent = self.spent;
            Box::pin(async move {
                match spent {
                    Some(reset) => Err(alondra_engine_ports::github::GhFailure::RateLimited("API rate limit already exceeded for user ID 1.".into(), Some(reset))),
                    None => Ok(serde_json::json!({"state": "OPEN", "headRefOid": "a".repeat(40), "headRefName": "duo", "baseRefName": "main",
                        "mergeable": "MERGEABLE", "mergeStateStatus": "CLEAN", "statusCheckRollup": [], "fullDatabaseId": "1", "id": "PR_1",
                        "url": "https://github.com/fixture/repo/pull/1"})),
                }
            })
        }
        fn view_many<'a>(&'a self, _host: &'a str, repository: &'a str, numbers: &'a [u64])
            -> alondra_engine_ports::github::Read<'a, Vec<(u64, i64, Result<serde_json::Value, alondra_engine_ports::github::GhFailure>)>> {
            self.together.lock().unwrap().push((repository.to_owned(), numbers.to_vec()));
            let read = numbers.iter().map(|number| (*number, alondra_engine_ports::github::read_start(), Ok(serde_json::json!({"state": "OPEN",
                "headRefOid": "a".repeat(40), "baseRefName": "main", "title": format!("Change {number}")})))).collect();
            Box::pin(async move { read })
        }
    }

    // spec: legacy.github-api-limit/one-query-per-repository
    /// The details round through the view production uses reads each repository's pull requests
    /// together, and none alone.
    #[tokio::test]
    async fn the_production_view_reads_the_details_of_a_repository_together() {
        let state = super::tests::watched_prs_in(6, 2);
        let details = super::PrDetails::default();
        let adapter = std::sync::Arc::new(Adapter::default());
        details.refresh(&state, &super::ViaGh(adapter.clone())).await;
        let mut together = adapter.together.lock().unwrap().clone();
        together.sort();
        assert_eq!(together, [("fixture/repo-1".to_owned(), vec![1, 3, 5]), ("fixture/repo-2".to_owned(), vec![2, 4, 6])]);
        assert_eq!(adapter.alone.load(std::sync::atomic::Ordering::SeqCst), 0, "no pull request is read alone");
        assert_eq!(details.get("pr-4").unwrap().title.as_deref(), Some("Change 4"));
    }

    // spec: legacy.github-api-limit/delivery-while-the-limit-is-spent
    /// A delivery through the view production uses: the spent limit reaches the route as the
    /// limit, never as GitHub being unreachable, and a read that answers lets it go on.
    #[tokio::test]
    async fn a_delivery_through_the_production_view_is_refused_for_the_limit_and_goes_on_when_github_answers() {
        let (_home, client, pr) = super::tests::foreground_fixture();
        let before = client.domain.state();
        client.use_pr_view(std::sync::Arc::new(super::ViaGh(std::sync::Arc::new(Adapter { spent: Some(1_800_000_000), ..Adapter::default() }))));
        let refused = client.catch_up_task(&super::tests::foreground_presentation(&pr)).await.unwrap_err();
        assert_eq!(refused.code, "github_rate_limited", "{}", refused.message);
        assert!(refused.message.contains("2027-01-15 08:00 UTC"), "{}", refused.message);
        assert_eq!(client.domain.state(), before, "a refused delivery records nothing");
        client.use_pr_view(std::sync::Arc::new(super::ViaGh(std::sync::Arc::new(Adapter::default()))));
        client.catch_up_task(&super::tests::foreground_presentation(&pr)).await.unwrap();
    }

    /// A read another round made before the details kept were read is older than them: it is not
    /// shown in their place.
    #[tokio::test]
    async fn the_details_round_keeps_details_newer_than_a_shared_read() {
        struct Old;
        impl super::PrView for Old {
            fn view<'a>(&'a self, _url: &'a str) -> super::Viewed<'a> {
                Box::pin(async { None })
            }
            fn batches(&self) -> bool {
                true
            }
            fn view_many<'a>(&'a self, _host: &'a str, _repository: &'a str, numbers: &'a [u64])
                -> super::Answered<'a, Vec<(u64, i64, Result<serde_json::Value, alondra_engine_ports::github::GhFailure>)>> {
                let read = numbers.iter().map(|number| (*number, 1_000, Ok(serde_json::json!({"state": "OPEN", "headRefOid": "a".repeat(40),
                    "baseRefName": "main", "title": "Old title"})))).collect();
                Box::pin(async move { read })
            }
        }
        let state = super::tests::watched_prs(1);
        let details = super::PrDetails::default();
        details.record("pr-1", super::Details { title: Some("Newer title".into()), head_sha: Some("a".repeat(40)), base_ref: Some("main".into()),
            ..Default::default() });
        details.refresh(&state, &Old).await;
        assert_eq!(details.get("pr-1").unwrap().title.as_deref(), Some("Newer title"), "the older shared read is refused");
    }

    /// GitHub as the real adapter is: it reads a repository's pull requests together.
    #[derive(Default)]
    struct Batching {
        single: std::sync::atomic::AtomicUsize,
        together: std::sync::Mutex<Vec<(String, Vec<u64>)>>,
    }

    impl super::PrView for Batching {
        fn view<'a>(&'a self, _url: &'a str) -> super::Viewed<'a> {
            self.single.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async { None })
        }
        fn batches(&self) -> bool {
            true
        }
        fn view_many<'a>(&'a self, _host: &'a str, repository: &'a str, numbers: &'a [u64])
            -> super::Answered<'a, Vec<(u64, i64, Result<serde_json::Value, alondra_engine_ports::github::GhFailure>)>> {
            self.together.lock().unwrap().push((repository.to_owned(), numbers.to_vec()));
            let read = numbers.iter().map(|number| (*number, alondra_engine_ports::github::read_start(), Ok(serde_json::json!({"state": "OPEN",
                "headRefOid": "a".repeat(40), "baseRefName": "main", "title": format!("Change {number}")})))).collect();
            Box::pin(async move { read })
        }
    }

    // spec: legacy.github-api-limit/one-query-per-repository
    #[tokio::test]
    async fn the_details_round_reads_each_repository_together_and_no_pull_request_alone() {
        let state = super::tests::watched_prs_in(6, 2);
        let details = super::PrDetails::default();
        let source = Batching::default();
        details.refresh(&state, &source).await;
        let mut together = source.together.lock().unwrap().clone();
        together.sort();
        assert_eq!(together, [("fixture/repo-1".to_owned(), vec![1, 3, 5]), ("fixture/repo-2".to_owned(), vec![2, 4, 6])],
            "one read per repository, with all of its pull requests");
        assert_eq!(source.single.load(std::sync::atomic::Ordering::SeqCst), 0, "no pull request is read alone");
        assert_eq!(details.get("pr-3").unwrap().title.as_deref(), Some("Change 3"));
    }
}
