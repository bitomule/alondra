//! Bringing a pull request that is already in the user's hands up to date with its base when only
//! derived files conflict (machine M-GH-14). The update is recorded before it is pushed, the reading
//! of GitHub that reports the pushed head carries the delivery and the authorization to merge to it,
//! and what the new head left expired is settled: nothing expired lets the merge go on, something
//! expired goes back to the node as exactly that list, in the same step that settles the update.
//! Whatever cannot be done leaves the pull request as it was, for the caller to hand back as it
//! always did. One update of a pull request is made at a time, whichever loop starts it.
use crate::domain_github::execute_system;
use alondra_engine_ports::github::Status;
use crate::domain_store::StoreError;
use alondra_core::clock;
use alondra_domain_model::{BranchRefreshState, Command, DomainState, InteractionId, InteractionPayload, PrId, PrState, PullRequest, RefreshHandBack};
use crate::domain_github::pr_url;
use alondra_engine_ports::Runtime as _;
use alondra_engine_ports::Runtime;
use alondra_engine_ports::branch_refresh::{BranchRefresher, Combination, Listing, Outcome, Planned, RefreshRequest};
use alondra_engine_ports::github::PrMerger;
use anyhow::Result;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// How long git may take to fetch a base, read a combination, plan or push one update, or read where a branch is.
pub const LIMIT: Duration = Duration::from_secs(300);

/// Brings `pr` up to date, or finishes the update it already has. `status` is what GitHub reported
/// of it in this same round.
pub async fn bring_up_to_date(domain: &dyn Runtime, github: &impl PrMerger, pr: &PullRequest, status: &Status) -> Result<Outcome> {
    update(domain, github, pr, status, None, None).await
}

/// `default` is the default branch GitHub already reported at this look, so that a second
/// question GitHub's spent API limit refuses cannot turn into a decline. `added` is what the
/// combined reading that starts the update added: the record keeps it, so the node is told only
/// that whichever look settles the update.
async fn update(domain: &dyn Runtime, github: &impl PrMerger, pr: &PullRequest, status: &Status, default: Option<&str>, added: Option<&str>) -> Result<Outcome> {
    let Some(claim) = Claim::take(domain, &pr.id).map(Arc::new) else {
        log!("{} is already being brought up to date with {}: this look waits for that update", pr.id, pr.base);
        return Ok(Outcome::Pending);
    };
    let state = domain.state();
    if let Some(refresh) = state.live_refresh(&pr.id).cloned() {
        match refresh.state {
            BranchRefreshState::Planned if status.head == refresh.to_head && status.state == PrState::Open => {
                observe_status(domain, &pr.id, status)?;
                return settle(domain, &pr.id).await;
            }
            BranchRefreshState::Planned => {
                if status.state == PrState::Open && status.head == refresh.from_head {
                    match branch_head(domain, &state, pr, &status.head_ref).await {
                        Some(Ok(Some(head))) if head == refresh.to_head => {
                            log!("{}'s update to {head} is on the remote branch and GitHub does not report it yet: it is waited for", pr.id);
                            return Ok(Outcome::Pending);
                        }
                        Some(Err(reason)) => return Ok(Outcome::Failed(format!("where the branch of the update is could not be read: {reason}"))),
                        Some(Ok(_)) | None => {}
                    }
                }
                recorded(execute_system(domain, Command::DropBranchRefresh { pr_id: pr.id.clone() }))?;
                if refresh.added.is_some() && added.is_none() {
                    log!("{}'s update was never pushed: its combination with {} is read again before another one", pr.id, pr.base);
                    return Ok(Outcome::Pending);
                }
            }
            BranchRefreshState::Pushed => return settle(domain, &pr.id).await,
            BranchRefreshState::Settled | BranchRefreshState::Dropped => {}
        }
    }
    let Some(refresher) = domain.ports().branch_refresher() else { return Ok(Outcome::Declined("Alondra has no way to update branches".into())) };
    let state = domain.state();
    let Some(pr) = state.pull_requests.get(&pr.id).filter(|pr| pr.state == PrState::Open) else { return Ok(Outcome::Declined("the pull request is not open".into())) };
    let Some(task) = state.tasks.get(&pr.task_id) else { return Ok(Outcome::Declined("the pull request has no task".into())) };
    if task.stack.is_some() {
        return Ok(Outcome::Declined("the pull request is stacked on another".into()));
    }
    let default = match default {
        Some(default) => Ok(default.to_owned()),
        None => github.default_branch(pr).await,
    };
    match default {
        Ok(default) if default == pr.base => {}
        Ok(default) => return Ok(Outcome::Declined(format!("it targets {}, not the default branch {default}", pr.base))),
        Err(reason) if reason.rate_limited() => {
            log!("GitHub's API limit is spent: {} is brought up to date once the default branch can be read ({reason})", pr.id);
            return Ok(Outcome::Pending);
        }
        Err(reason) => return Ok(Outcome::Declined(format!("the default branch could not be read: {reason}"))),
    }
    let Some(worktree) = domain.ports().spec_worktrees().and_then(|port| port.own(&state, &pr.task_id)) else {
        return Ok(Outcome::Declined("the task has no worktree of its own".into()));
    };
    let request = RefreshRequest { worktree, base: pr.base.clone(), head_ref: status.head_ref.clone(), head: pr.head.clone(), method: state.branch_update };
    let delivery = Delivery::of(&state, pr);
    let pr = pr.clone();
    let pr = &pr;
    drop(state);
    let planner = refresher.clone();
    let planning = request.clone();
    // Each git step holds the claim until it really ends: a look that stops waiting for it at LIMIT
    // releases nothing while git still works in the worktree or on the remote.
    let held = claim.clone();
    let refresh = match clock::timeout(LIMIT, clock::spawn_blocking(move || {
        let _held = held;
        planner.plan(&planning)
    })).await {
        Ok(Ok(Planned::Ready(refresh))) => refresh,
        Ok(Ok(Planned::NotDerived { conflicted })) => return Ok(Outcome::Declined(format!("files that are not derived conflict: {}", conflicted.join(", ")))),
        Ok(Ok(Planned::Unavailable(reason))) => return Ok(Outcome::Declined(reason)),
        Ok(Ok(Planned::Failed(reason))) => return Ok(Outcome::Failed(reason)),
        Ok(Err(_)) | Err(_) => return Ok(Outcome::Failed("planning the update did not finish".into())),
    };
    if Delivery::of(&domain.state(), pr) != delivery {
        log!("{}'s delivery changed while its update with {} was planned: nothing is pushed", pr.id, pr.base);
        return Ok(Outcome::Pending);
    }
    if !recorded(execute_system(domain, Command::RecordBranchRefresh {
        pr_id: pr.id.clone(), from_head: pr.head.clone(), to_head: refresh.new_head.clone(), added: added.map(str::to_owned),
    }))? {
        return Ok(Outcome::Declined("the update could not be recorded".into()));
    }
    let publisher = refresher.clone();
    let publishing = (request, refresh.clone());
    let held = claim.clone();
    match clock::timeout(LIMIT, clock::spawn_blocking(move || {
        let _held = held;
        publisher.publish(&publishing.0, &publishing.1)
    })).await {
        Ok(Ok(Ok(()))) => {}
        Ok(Ok(Err(reason))) => {
            let state = domain.state();
            match branch_head(domain, &state, pr, &status.head_ref).await {
                Some(Ok(Some(head))) if head == refresh.new_head => {
                    log!("pushing {}'s update reported a failure, but the remote branch is at {head}: it is waited for ({reason})", pr.id);
                    return Ok(Outcome::Pending);
                }
                Some(Err(unread)) => {
                    log!("pushing {}'s update reported a failure and the remote branch could not be read: the update is kept until it can be", pr.id);
                    return Ok(Outcome::Failed(format!("pushing the update failed ({reason}), and where the branch is could not be read: {unread}")));
                }
                Some(Ok(_)) | None => {}
            }
            recorded(execute_system(domain, Command::DropBranchRefresh { pr_id: pr.id.clone() }))?;
            return Ok(Outcome::Failed(format!("pushing the update failed: {reason}")));
        }
        Ok(Err(_)) | Err(_) => return Ok(Outcome::Pending),
    }
    match github.status(pr).await {
        Ok(now) if now.head == refresh.new_head && now.state == PrState::Open => {
            observe_status(domain, &pr.id, &now)?;
            settle(domain, &pr.id).await
        }
        _ => Ok(Outcome::Pending),
    }
}

/// What reading a pull request combined with the tip of its base decided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gate {
    /// It may be merged at the head its node pushed.
    Merge,
    /// Its combination was read and the update of its branch that started is not settled yet: it
    /// is not merged at this look, and nobody is told.
    Wait,
    /// It is not merged at this look because its combination could not be read, for this reason.
    Unread(String),
    /// GitHub's spent API limit kept the default branch from being read: it is not merged at this
    /// look, and that never counts toward a card, since the limit resets by itself.
    Limited,
    /// Its branch was brought up to date and holds nothing more to validate: it is looked at again.
    Again,
    /// It went back to its node with only what the combination added.
    HandedBack,
    /// It goes back to its node for this reason, as a merge GitHub refused does.
    Refused(String),
}

/// Before an accepted pull request whose head does not hold the tip of its base is merged, its
/// combination with that tip is read in the task's own worktree (machine M-GH-14). What the tip
/// itself lists is the base's own debt. `held` keeps the head and tip each pull request was last
/// read as holding at, so that the same pair is read once while the process lives.
pub async fn combined_read(domain: &dyn Runtime, github: &impl PrMerger, pr: &PullRequest, head: &str, status: &Status, held: &mut std::collections::BTreeMap<PrId, (String, String)>) -> Result<Gate> {
    let (Some(refresher), Some(port)) = (domain.ports().branch_refresher(), domain.ports().spec_worktrees()) else { return Ok(Gate::Merge) };
    let state = domain.state();
    let Some(task) = state.tasks.get(&pr.task_id) else { return Ok(Gate::Merge) };
    if task.stack.is_some() || task.validation.reading_of(head, false).is_some_and(|reading| !reading.specs) {
        return Ok(Gate::Merge);
    }
    match github.default_branch(pr).await {
        Ok(default) if default == pr.base => {}
        Ok(_) => return Ok(Gate::Merge),
        Err(reason) if reason.rate_limited() => {
            log!("GitHub's API limit is spent: the default branch of {} is read again later ({reason})", pr.id);
            return Ok(Gate::Limited);
        }
        Err(reason) => {
            log!("the default branch of {} could not be read before its merge: {reason}", pr.id);
            return Ok(Gate::Unread(format!("the default branch of {} could not be read: {reason}", pr.repository)));
        }
    }
    let Some(worktree) = port.own(&state, &pr.task_id) else {
        log!("{} has no worktree of its own to read its combination with {} in", pr.id, pr.base);
        return Ok(Gate::Merge);
    };
    drop(state);
    let (fetcher, at, base) = (refresher.clone(), worktree.clone(), pr.base.clone());
    let tip = match clock::timeout(LIMIT, clock::spawn_blocking(move || fetcher.fetch_base(&at, &base))).await {
        Ok(Ok(Ok(tip))) => tip,
        Ok(Ok(Err(reason))) => {
            log!("{} is not merged yet: {} could not be fetched ({reason})", pr.id, pr.base);
            return Ok(Gate::Unread(format!("{} could not be fetched: {reason}", pr.base)));
        }
        Ok(Err(_)) | Err(_) => {
            log!("{} is not merged yet: fetching {} did not finish", pr.id, pr.base);
            return Ok(Gate::Unread(format!("fetching {} did not finish", pr.base)));
        }
    };
    let pair = (head.to_owned(), tip.clone());
    if held.get(&pr.id) == Some(&pair) {
        return Ok(Gate::Merge);
    }
    let (reader, at, commits) = (refresher.clone(), worktree.clone(), pair.clone());
    let combination = clock::timeout(LIMIT, clock::spawn_blocking(move || match reader.holds(&at, &commits.0, &commits.1)? {
        true => Ok(None),
        false => reader.combine(&at, &commits.0, &commits.1).map(Some),
    })).await;
    let combination = match combination {
        Ok(Ok(Ok(None))) => {
            held.insert(pr.id.clone(), pair);
            return Ok(Gate::Merge);
        }
        Ok(Ok(Ok(Some(combination)))) => combination,
        Ok(Ok(Err(reason))) => {
            log!("{} is not merged yet: its combination with {} at {tip} could not be read ({reason})", pr.id, pr.base);
            return Ok(Gate::Unread(format!("its combination with {} at {tip} could not be read: {reason}", pr.base)));
        }
        Ok(Err(_)) | Err(_) => {
            log!("{} is not merged yet: reading its combination with {} at {tip} did not finish", pr.id, pr.base);
            return Ok(Gate::Unread(format!("reading its combination with {} at {tip} did not finish", pr.base)));
        }
    };
    let Some(what) = added(&combination) else {
        held.insert(pr.id.clone(), pair);
        return Ok(Gate::Merge);
    };
    log!("{} combined with {} at {tip} does not read as validated: {what}", pr.id, pr.base);
    match update(domain, github, pr, status, Some(&pr.base), Some(&what)).await? {
        Outcome::Declined(reason) => Ok(Gate::Refused(format!("combined with {} it does not read as validated, and Alondra could not bring it up to date ({reason}): {what}", pr.base))),
        Outcome::Failed(reason) => {
            log!("{} is not merged yet: bringing it up to date with {} failed ({reason})", pr.id, pr.base);
            Ok(Gate::Unread(format!("bringing it up to date with {} failed: {reason}", pr.base)))
        }
        Outcome::Pending => Ok(Gate::Wait),
        Outcome::Current { head } => {
            log!("{} was brought up to date with {} at {head} and nothing is owed there", pr.id, pr.base);
            Ok(Gate::Again)
        }
        Outcome::Expired { .. } => Ok(Gate::HandedBack),
    }
}

/// What the combination lists that the tip of the base does not, as the node is told it; `None`
/// when it adds nothing.
fn added(combination: &Combination) -> Option<String> {
    let Combination::Read { combined, tip } = combination else { return None };
    let beyond = |listed: &[String], debt: &[String]| -> Vec<String> { listed.iter().filter(|item| !debt.contains(item)).cloned().collect() };
    match (combined, tip) {
        (Listing::Off, _) => None,
        (Listing::Owed(listed), tip) => {
            let debt = match tip { Listing::Owed(debt) => debt.as_slice(), _ => &[] };
            let beyond = beyond(listed, debt);
            (!beyond.is_empty()).then(|| alondra_domain_model::expired_entries(&beyond))
        }
        (Listing::Unloadable(problems), tip) => {
            let debt = match tip { Listing::Unloadable(debt) => debt.as_slice(), _ => &[] };
            let beyond = beyond(problems, debt);
            (!beyond.is_empty()).then(|| alondra_domain_model::unloadable_specs(&beyond))
        }
    }
}

async fn settle(domain: &dyn Runtime, pr_id: &PrId) -> Result<Outcome> {
    let state = domain.state();
    let Some(refresh) = state.branch_refreshes.get(pr_id).filter(|refresh| refresh.state == BranchRefreshState::Pushed).cloned() else {
        return Ok(Outcome::Pending);
    };
    let outcome = match (expired_at(domain, &state, pr_id, &refresh.to_head).await, refresh.added) {
        (Outcome::Expired { head, .. }, Some(added)) => Outcome::Expired { head, what: added },
        (outcome, _) => outcome,
    };
    let hand_back = match &outcome {
        Outcome::Expired { head, what } => hand_back(&domain.state(), pr_id, head, what),
        _ => None,
    };
    let handing_back = hand_back.is_some();
    if !recorded(execute_system(domain, Command::SettleBranchRefresh { pr_id: pr_id.clone(), hand_back }))? && handing_back {
        log!("{pr_id}'s update could not be settled with its delivery handed back: it is settled at the next look");
        return Ok(Outcome::Pending);
    }
    if matches!(outcome, Outcome::Current { .. }) {
        read_new_head(domain, pr_id).await;
    }
    Ok(outcome)
}

/// The delivery goes on at the new head only once Alondra has read it with the spec engine, as it
/// reads the head a node delivers.
async fn read_new_head(domain: &dyn Runtime, pr_id: &PrId) {
    let (Some(github), Some(port)) = (domain.ports().port::<alondra_engine_ports::github::GitHub>(), domain.ports().spec_worktrees()) else { return };
    let state = domain.state();
    let Some(pr) = state.pull_requests.get(pr_id) else { return };
    let Ok(facts) = github.observer.observe(&pr.host, &pr.repository, pr.number).await else { return };
    let (Some(tip), Ok(default_branch)) = (facts.base_head, github.observer.default_branch_of(&pr.host, &pr.repository).await) else { return };
    let tips = std::collections::BTreeMap::from([(pr.id.clone(), alondra_engine_ports::spec_reading::GitHubBase { branch: facts.base, tip, default_branch })]);
    for reading in alondra_engine_ports::spec_reading::read_held(&*port, &state, &pr.task_id, &tips) {
        let head = reading.commit.clone();
        if let Err(error) = execute_system(domain, Command::RecordCommitReading { task_id: pr.task_id.clone(), reading }) {
            log!("the reading of {head} for {} was not kept: {error}", pr.task_id);
        }
    }
}

async fn expired_at(domain: &dyn Runtime, state: &DomainState, pr_id: &PrId, head: &str) -> Outcome {
    let current = |head: &str| Outcome::Current { head: head.to_owned() };
    let (Some(refresher), Some(port)) = (domain.ports().branch_refresher(), domain.ports().spec_worktrees()) else { return current(head) };
    let Some(worktree) = state.pull_requests.get(pr_id).and_then(|pr| port.own(state, &pr.task_id)) else { return current(head) };
    let reader: Arc<dyn BranchRefresher> = refresher;
    let commit = head.to_owned();
    match clock::timeout(LIMIT, clock::spawn_blocking(move || reader.expired(&worktree, &commit))).await {
        Ok(Ok(Ok(subjects))) if subjects.is_empty() => current(head),
        Ok(Ok(Ok(subjects))) => Outcome::Expired { head: head.to_owned(), what: alondra_domain_model::expired_entries(&subjects) },
        Ok(Ok(Err(reason))) => Outcome::Expired { head: head.to_owned(), what: format!("Alondra could not read which ledger entries expired there ({reason}).") },
        Ok(Err(_)) | Err(_) => Outcome::Expired { head: head.to_owned(), what: "Alondra could not read which ledger entries expired there in time.".into() },
    }
}

/// How the delivery of `pr_id` goes back to its node, which finds no conflict but `what` to
/// validate again at the head Alondra carried the delivery to; `None` when its task has no
/// delivery to hand back.
fn hand_back(state: &DomainState, pr_id: &PrId, head: &str, what: &str) -> Option<RefreshHandBack> {
    let pr = state.pull_requests.get(pr_id)?;
    let Some(presentation) = state.tasks.get(&pr.task_id).and_then(|task| task.final_presentation.clone()) else {
        log!("{} was brought up to date, but its task has no delivery to hand back", pr.id);
        return None;
    };
    let url = pr_url(&pr.host, &pr.repository, pr.number);
    let reason = alondra_domain_model::refreshed_but_expired_reason(&pr.base, what);
    log!("handing {} back to its node: {reason}", pr.id);
    Some(RefreshHandBack {
        presentation_id: presentation,
        body: alondra_domain_model::refreshed_but_expired_text(pr.number, &url, &pr.base, head, what),
        reason: reason.trim().trim_end_matches('.').to_owned(),
    })
}

/// Where the remote branch `branch` of `pr` is, read from its task's worktree; `None` when
/// Alondra has no way to read it.
async fn branch_head(domain: &dyn Runtime, state: &DomainState, pr: &PullRequest, branch: &str) -> Option<Result<Option<String>, String>> {
    let (refresher, port) = (domain.ports().branch_refresher()?, domain.ports().spec_worktrees()?);
    let worktree = port.own(state, &pr.task_id)?;
    let branch = branch.to_owned();
    Some(match clock::timeout(LIMIT, clock::spawn_blocking(move || refresher.branch_head(&worktree, &branch))).await {
        Ok(Ok(read)) => read,
        Ok(Err(_)) | Err(_) => Err("reading the remote branch did not finish".into()),
    })
}

/// What an update is made for: the delivery of the pull request at the head it was planned from.
/// An update planned for one is not pushed once it changed.
#[derive(PartialEq, Eq)]
struct Delivery {
    presentation: Option<InteractionId>,
    feedback: usize,
    head: Option<String>,
}

impl Delivery {
    fn of(state: &DomainState, pr: &PullRequest) -> Self {
        let presentation = state.tasks.get(&pr.task_id).and_then(|task| task.final_presentation.clone());
        let feedback = presentation.as_ref().and_then(|id| state.interactions.get(id)).map_or(0, |presentation| match &presentation.payload {
            InteractionPayload::Delivery { feedback, .. } => feedback.len(),
            _ => 0,
        });
        let head = state.pull_requests.get(&pr.id).filter(|pr| pr.state == PrState::Open).map(|pr| pr.head.clone());
        Self { presentation, feedback, head }
    }
}

/// The pull requests some loop of this daemon is bringing up to date.
#[derive(Default)]
struct Updating(Mutex<BTreeSet<PrId>>);

/// One loop's hold on bringing a pull request up to date, released when it is dropped.
struct Claim {
    updating: Arc<Updating>,
    pr: PrId,
}

impl Claim {
    /// `None` while another loop holds it.
    fn take(domain: &dyn Runtime, pr: &PrId) -> Option<Self> {
        let updating = domain.ports().shared::<Updating>();
        let taken = updating.0.lock().unwrap_or_else(PoisonError::into_inner).insert(pr.clone());
        taken.then(|| Self { updating, pr: pr.clone() })
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.updating.0.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.pr);
    }
}

pub(crate) fn observe_status(domain: &dyn Runtime, pr_id: &PrId, status: &Status) -> Result<bool> {
    recorded(execute_system(domain, Command::ObservePrState { pr_id: pr_id.clone(),
        head: status.head.clone(), base: status.base.clone(), state: status.state,
        merged_head: (status.state == PrState::Merged).then(|| status.head.clone()) }))
}

/// `false` when the domain refused the command, which is logged.
pub(crate) fn recorded(result: Result<(), StoreError>) -> Result<bool> {
    match result {
        Ok(()) => Ok(true),
        Err(StoreError::Domain(error)) => {
            log!("merge step refused: {error}");
            Ok(false)
        }
        Err(StoreError::Storage(error)) => Err(error),
    }
}
