// implements: merge-queue
//! Alondra merges the PR of a final delivery, with the same `gh` the watcher reads it with: once
//! the user accepts the delivery (or presses Merge), or, for an auto-merge Request, once its
//! checks pass. Every merge first takes a durable system claim, which checks the head, the base
//! and the stack (dependencies only hold back a start), and the delivery is read again right
//! before `gh pr merge`. A
//! merge counts only when GitHub reports the PR merged. A merge GitHub refuses goes back to the
//! node with GitHub's reason, as feedback on that delivery. A merge the user authorized does not
//! wait for required checks the rulesets let the signed-in account bypass: it merges past them.
use alondra_engine_ports::github_reads;
use alondra_domain_model::Millis;
use alondra_daemon_support::locks::Poisonable as _;
use alondra_core::clock;
use alondra_core::clock::Instant;
use crate::branch_refresh_flow::{Restack, bring_up_to_date, up_to_date, hand_back_expired, hand_back_tests, folder_of, left_by_the_update, make_folder_again, observe_status, push_unpushed, read_new_head, recorded, repository_to_read, restack_onto, unreported_head, updated_to};
use crate::merge_queue::{Runs, Touched, touched};
use crate::update_tries::{Seen, UpdateTries};
use alondra_engine_ports::branch_refresh::{FailedUpdate, Outcome, Owed};
use alondra_engine_ports::suite_runs::{FailedTest, Ran, RunRequest, SuiteRuns, Unmet};
use crate::domain_github::{GhFailure, execute_system, pr_url};
use crate::pr_identity::{identify, read_start};
use alondra_engine_ports::Runtime;
use alondra_engine_ports::github_limit::{Origin, counted_as};
use alondra_domain_model::{MergeNote, 
    AuthorizationId, BranchRefreshState, CardSpec, Command, DeliveryTarget, DomainError, DomainState, Feedback, FeedbackTarget, Instruction, InteractionId, InteractionPayload,
    MergeAttemptState, MergeBlocker, MergeMethod, MergeVerdict, PrId, PrState, ProviderPrKey, PullRequest, Revision, Scope, Task, clip,
};
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

pub use alondra_engine_ports::github::{Checks, MergeState, Pending, PrMerger, Status};

/// One PR of a final delivery Alondra should merge now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Due {
    pub presentation: InteractionId,
    pub targets: Vec<DeliveryTarget>,
    pub pr: PullRequest,
    pub head: String,
    pub method: MergeMethod,
    /// The authorization to merge, absent until Alondra authorizes an auto-merge itself.
    pub authorization: Option<AuthorizationId>,
}

/// The open PRs of current final deliveries the user authorized (accepting or pressing Merge),
/// or that an auto-merge Request lets Alondra merge, and that nobody handed back since.
pub fn due(state: &DomainState) -> Vec<Due> {
    let mut due = vec![];
    for task in state.tasks.values().filter(|task| !task.over()) {
        let Some(p) = task.final_presentation.as_ref().and_then(|p| state.interactions.get(p)) else { continue };
        let InteractionPayload::Delivery { targets, acceptance, feedback, .. } = &p.payload else { continue };
        if !state.open_blockers(&task.id).is_empty() || state.stack_ready(task).is_err() {
            continue;
        }
        for target in targets {
            let DeliveryTarget::PullRequest { pr_id, head } = target else { continue };
            let feedback_target = FeedbackTarget::PullRequest { pr_id: pr_id.clone(), head: head.clone() };
            let auto = acceptance.is_none() && feedback.iter().all(|feedback| !feedback.target.affects(&feedback_target))
                && state.requests.get(&task.request_id).is_some_and(|r| r.auto_merge);
            let Some(pr) = state.pull_requests.get(pr_id).filter(|pr| pr.is_tracked() && pr.state == PrState::Open && &pr.head == head) else { continue };
            let authorization = state.merge_authorizations.values().find(|a| {
                a.valid && a.presentation_id == p.id && &a.pr_id == pr_id && &a.head == head
                    && matches!(a.attempt, MergeAttemptState::Unclaimed | MergeAttemptState::Claimed | MergeAttemptState::Uncertain)
            });
            let authorized_by = authorization.map_or(alondra_domain_model::Feedback::ALONDRA, |a| a.user_id.as_str());
            if state.authorized_merge_held(p, authorized_by, &feedback_target)
                || waits_for_the_user(task, authorized_by) {
                continue;
            }
            let (method, authorization) = match (authorization, MergeMethod::for_pr(state.merge_method, &pr.allowed_methods)) {
                (Some(a), _) => (a.method, Some(a.id.clone())),
                (None, Some(method)) if auto => (method, None),
                _ => continue,
            };
            due.push(Due { presentation: p.id.clone(), targets: targets.clone(), pr: pr.clone(), head: head.clone(), method, authorization });
        }
    }
    due
}

/// What the user accepted first goes first: by the revision of the authorization each merge holds,
/// then by pull request number, so a stack accepted at once goes from the bottom up. One Alondra
/// authorizes itself for an auto-merge has no acceptance and goes after those the user accepted.
pub fn in_acceptance_order(state: &DomainState, mut due: Vec<Due>) -> Vec<Due> {
    let accepted_at = |item: &Due| -> Revision {
        item.authorization.as_ref().and_then(|id| state.merge_authorizations.get(id)).map_or(Revision::MAX, |authorization| authorization.at_revision)
    };
    due.sort_by(|a, b| accepted_at(a).cmp(&accepted_at(b)).then_with(|| a.pr.number.cmp(&b.pr.number)).then_with(|| a.pr.id.cmp(&b.pr.id)));
    due
}

/// Alondra merges nothing on its own while changes the user asked for wait to be sent, or their
/// edit of the specs waits to be applied.
fn waits_for_the_user(task: &Task, authorized_by: &str) -> bool {
    authorized_by == alondra_domain_model::Feedback::ALONDRA && (!task.specs.requested.is_empty() || task.specs.edit.is_some())
}

fn said_of(state: &DomainState, item: &Due) -> Option<MergeVerdict> {
    state.merge_verdicts.get(&item.pr.id).filter(|observed| observed.head == item.head).map(|observed| observed.verdict.clone())
}

/// The delivery is still the one to merge, and Alondra's claim on it still stands.
fn still_due(state: &DomainState, item: &Due, authorization: &AuthorizationId) -> bool {
    let Some(task) = state.tasks.get(&item.pr.task_id).filter(|task| !task.over()) else { return false };
    let Some(p) = task.final_presentation.as_ref().filter(|p| **p == item.presentation).and_then(|p| state.interactions.get(p)) else {
        return false;
    };
    let authorized_by = state.merge_authorizations.get(authorization).map_or(alondra_domain_model::Feedback::ALONDRA, |a| a.user_id.as_str());
    state.stack_ready_for_merge(&item.pr.id).is_ok()
        && !state.authorized_merge_held(p, authorized_by, &FeedbackTarget::PullRequest { pr_id: item.pr.id.clone(), head: item.head.clone() })
        && !waits_for_the_user(task, authorized_by)
        && state.pull_requests.get(&item.pr.id).is_some_and(|pr| pr.state == PrState::Open && pr.head == item.head)
        && state.merge_authorizations.get(authorization).is_some_and(|a| a.valid && a.claimed_by.is_none()
            && matches!(a.attempt, MergeAttemptState::Claimed | MergeAttemptState::Uncertain))
}

/// What a failing check means for a merge, by what GitHub said of merging the PR at this head.
enum FailingChecks {
    /// GitHub lets it merge: the failing checks are not ones its base requires.
    NotRequired,
    /// Nothing required is failing; something else (a review, say) blocks the merge and a person gives it.
    BlockedByOthers,
    /// A required check failed, or GitHub has not said: the node fixes it.
    Required,
}

fn failing_checks(state: &DomainState, item: &Due) -> FailingChecks {
    match state.merge_verdicts.get(&item.pr.id).filter(|observed| observed.head == item.head).map(|observed| &observed.verdict) {
        Some(MergeVerdict::Mergeable { .. }) => FailingChecks::NotRequired,
        Some(MergeVerdict::Blocked { blockers }) if !blockers.iter().any(|blocker| matches!(blocker, MergeBlocker::RequiredCheckFailing { .. } | MergeBlocker::Conflicts)) => {
            FailingChecks::BlockedByOthers
        }
        _ => FailingChecks::Required,
    }
}

/// A final delivery whose PR GitHub confirms is still a draft cannot be merged, so it is refused;
/// when GitHub does not answer, the delivery is accepted and the merger marks the PR ready itself.
pub async fn draft_refusal(state: &DomainState, targets: &[DeliveryTarget], github: &(impl PrMerger + ?Sized)) -> Option<DomainError> {
    for target in targets {
        let DeliveryTarget::PullRequest { pr_id, .. } = target else { continue };
        let Some(pr) = state.pull_requests.get(pr_id) else { continue };
        if github.is_draft(pr).await == Ok(true) {
            return Some(DomainError::new("pull_request_is_draft", format!(
                "PR #{} is a draft: mark it ready with gh pr ready before delivering", pr.number)));
        }
    }
    None
}

/// Whether a stacked pull request can go on to merge this round.
enum Ready {
    Continue(Status),
    Stop(Step),
}

const WAIT: Ready = Ready::Stop(Step::Wait);

/// Whether a pull request `pr` may be built on has merged, read without asking GitHub anything.
fn something_merged_below(state: &DomainState, pr: &PullRequest) -> bool {
    let upstream = state.tasks.get(&pr.task_id).and_then(|task| task.stack.as_ref()).map(|stack| state.surviving_pr(&stack.pr_id));
    state.pull_requests.values().any(|other| other.id != pr.id && other.state == PrState::Merged && (other.task_id == pr.task_id || upstream == Some(&other.id)))
}

/// Whether `base` is neither `default` nor the branch of a pull request below `pr` that merged into
/// it: `pr` was opened into that branch and no merge moves it away.
fn stays_on_its_base(state: &DomainState, pr: &PullRequest, base: &str, default: &str) -> bool {
    base != default && !state.follows_the_merge_below(pr, base, default)
}

/// The open pull requests of final deliveries the user has not decided on nor sent back.
fn undecided(state: &DomainState) -> Vec<(InteractionId, PullRequest, String)> {
    let mut undecided = vec![];
    for task in state.tasks.values().filter(|task| !task.over()) {
        let Some(p) = task.final_presentation.as_ref().and_then(|p| state.interactions.get(p)) else { continue };
        let InteractionPayload::Delivery { targets, acceptance, .. } = &p.payload else { continue };
        if acceptance.as_ref().is_some_and(|acceptance| acceptance.valid) || state.handed_back(p).is_some() {
            continue;
        }
        for target in targets {
            let DeliveryTarget::PullRequest { pr_id, head } = target else { continue };
            if let Some(pr) = state.pull_requests.get(pr_id).filter(|pr| pr.is_tracked() && pr.state == PrState::Open && &pr.head == head) {
                undecided.push((p.id.clone(), pr.clone(), head.clone()));
            }
        }
    }
    undecided
}

enum Step {
    Wait,
    /// A merge GitHub failed transiently, tried again once its backoff is over rather than after the poll.
    Retry,
    Settled,
}

/// What bringing a pull request up to date leaves the step that merges it to do.
enum Refreshed {
    Ended(Step),
    /// It holds its base and its ledger lacks nothing, or it conflicts and nothing could be done.
    GoesOn,
    /// It merges at the head the node pushed, for this reason.
    AsPushed(String),
}

/// What this look at the pull request found of what starts another try to bring it up to date.
fn seen(github: &impl PrMerger, item: &Due, status: &Status) -> Seen {
    Seen::of(item.authorization.as_ref(), status, github.answered_again(&item.pr))
}

/// What merging a pull request at `head` into the default branch at `tip` leaves to validate; none
/// when it could not be read.
struct MergeLeaves {
    head: String,
    tip: String,
    left: Option<Vec<String>>,
}

struct Trouble {
    count: u32,
    since: Instant,
    card: Option<InteractionId>,
}

const NON_TRANSIENT_FAILURES_BEFORE_CARD: u32 = 3;
/// Tries of `gh pr merge` that fail transiently before the delivery goes back to its node.
const TRANSIENT_MERGE_TRIES: u32 = 6;
/// Tries of bringing the pull request up to date before the delivery goes back to its node.
const UPDATE_TRIES: u32 = 6;
const FIRST_MERGE_RETRY: Duration = Duration::from_secs(30);

/// The wait before retrying a merge that failed transiently `failures` times: 30 s doubling,
/// about 15 minutes across all tries.
fn merge_retry_wait(first: Duration, failures: u32) -> Duration {
    first * 2u32.pow(failures.saturating_sub(1))
}

struct Retry {
    failures: u32,
    at: Instant,
}

pub struct Merger {
    /// At most one GitHub read per PR this often while it waits.
    pub poll: Duration,
    /// How long GitHub may keep failing before the user is told.
    pub give_up: Duration,
    /// The wait before the first retry of a merge GitHub failed transiently; doubled after each.
    pub first_retry: Duration,
    waited: BTreeMap<PrId, Instant>,
    transient: BTreeMap<PrId, Retry>,
    /// The tries of bringing each PR up to date that failed in a row.
    updates: UpdateTries,
    trouble: BTreeMap<PrId, Trouble>,
    /// `gh pr merge` refused for lack of access while reads work: cleared only by a merge.
    merge_trouble: BTreeMap<PrId, Trouble>,
    queued: BTreeSet<PrId>,
    action: BTreeMap<PrId, InteractionId>,
    /// The card asking for the approving review GitHub requires before the merge.
    review: BTreeMap<PrId, InteractionId>,
    /// What GitHub had said of merging each PR when it was last looked at.
    said: BTreeMap<PrId, Option<MergeVerdict>>,
    /// Until when GitHub's rate limit holds the reads of each PR.
    held: BTreeMap<PrId, Millis>,
    /// The authorization each PR was last looked at with: a new one is the user pressing again.
    pressed: BTreeMap<PrId, AuthorizationId>,
    /// PRs whose merge past their required checks GitHub refused: they wait for the checks.
    bypass_refused: BTreeSet<PrId>,
    /// The tests Alondra is running, or results it is sharing, for the PRs it brought up to date.
    runs: Runs,
    /// The heads whose pending tests already ran and passed.
    tested: BTreeSet<(PrId, String)>,
    /// The runs of the tests of a head that ended without a result, in a row.
    without_result: BTreeMap<(PrId, String), u32>,
    /// What the node is told of the tests that did not pass at a head that is not pushed yet.
    failed: BTreeMap<(PrId, String), String>,
    /// How often the results of a head were found missing on the remote, and why sharing failed.
    unshared: BTreeMap<(PrId, String), (u32, Option<String>)>,
    /// The components each PR changes, by the head it was read at.
    touched: BTreeMap<(PrId, String), Touched>,
    /// The head and the reason of the last line that says why a PR is brought up to date.
    brought: BTreeMap<PrId, (String, String)>,
    /// What merging each PR would leave to validate, by its head and the one of the default branch.
    merges: BTreeMap<PrId, MergeLeaves>,
    /// The head of each undecided pull request that needs no replay.
    replayed_at: BTreeMap<PrId, String>,
}

impl Default for Merger {
    fn default() -> Self {
        Self::with(Duration::from_secs(60), Duration::from_secs(15 * 60))
    }
}

impl Merger {
    pub fn with(poll: Duration, give_up: Duration) -> Self {
        Self { poll, give_up, first_retry: FIRST_MERGE_RETRY, waited: BTreeMap::new(), transient: BTreeMap::new(), updates: UpdateTries::default(),
            trouble: BTreeMap::new(), merge_trouble: BTreeMap::new(), queued: BTreeSet::new(), action: BTreeMap::new(), review: BTreeMap::new(),
            said: BTreeMap::new(), held: BTreeMap::new(), pressed: BTreeMap::new(), bypass_refused: BTreeSet::new(), runs: Runs::default(), tested: BTreeSet::new(), without_result: BTreeMap::new(), failed: BTreeMap::new(), unshared: BTreeMap::new(), touched: BTreeMap::new(), brought: BTreeMap::new(), merges: BTreeMap::new(), replayed_at: BTreeMap::new() }
    }

    /// Merges what is due. `true` while something waits, so the caller looks again.
    pub async fn merge_due(&mut self, domain: &dyn Runtime, github: &impl PrMerger) -> Result<bool> {
        let due = in_acceptance_order(&domain.state(), due(&*domain.state()));
        let mut waiting = self.replay_undecided(domain, github, &due).await?;
        let open: BTreeSet<_> = due.iter().map(|item| item.pr.id.clone()).collect();
        self.forget_all_but(domain, &open);
        waiting |= push_left(domain, github, &open).await?;
        let mut ahead: Vec<(PrId, String, Touched)> = vec![];
        for item in due {
            let now = clock::instant();
            let repository = repository_of(&item.pr);
            let changes = self.touched_by(domain, &item).await;
            let blocked = ahead.iter().any(|(_, other, earlier)| *other == repository && changes.clash(earlier, &item.pr.base).is_some());
            ahead.push((item.pr.id.clone(), repository, changes));
            if blocked {
                waiting = true;
                continue;
            }
            // A new authorization is the user pressing Merge again: it is looked at now, not after
            // the wait the one before left behind.
            let new_order = item.authorization.as_ref()
                .is_some_and(|authorization| self.pressed.insert(item.pr.id.clone(), authorization.clone()).as_ref() != Some(authorization));
            // A new order, a new answer of GitHub or the end of its limit is looked at now.
            let answered = self.said.get(&item.pr.id).is_some_and(|said| *said != said_of(&domain.state(), &item));
            let resumed = self.held.get(&item.pr.id).is_some_and(|until| *until <= alondra_core::clock::now_millis());
            if resumed {
                self.held.remove(&item.pr.id);
            }
            if new_order || answered || resumed {
                self.waited.remove(&item.pr.id);
            }
            if self.transient.get(&item.pr.id).is_some_and(|retry| now < retry.at)
                || self.waited.get(&item.pr.id).is_some_and(|at| now.duration_since(*at) < self.poll)
            {
                waiting = true;
                continue;
            }
            let step = match new_order {
                true => github_reads::afresh(self.step(domain, github, &item)).await?,
                false => self.step(domain, github, &item).await?,
            };
            self.touched.retain(|(id, _), changes| *id != item.pr.id || !changes.unknown);
            self.said.insert(item.pr.id.clone(), said_of(&domain.state(), &item));
            match step {
                Step::Wait => {
                    waiting = true;
                    self.waited.insert(item.pr.id.clone(), now);
                }
                Step::Retry => {
                    waiting = true;
                    self.waited.remove(&item.pr.id);
                }
                Step::Settled => {
                    self.waited.remove(&item.pr.id);
                }
            }
            if domain.state().pull_requests.get(&item.pr.id).is_none_or(|pr| pr.state != PrState::Open) {
                ahead.retain(|(id, ..)| *id != item.pr.id);
            }
        }
        Ok(waiting)
    }

    /// The components `item` changes, kept for the head it was read at. What cannot be read clashes
    /// with every other change; with no way to read specs at all, nothing does.
    async fn touched_by(&mut self, domain: &dyn Runtime, item: &Due) -> Touched {
        let key = (item.pr.id.clone(), item.head.clone());
        if let Some(known) = self.touched.get(&key) {
            return known.clone();
        }
        let read = read_touched(domain, item).await;
        self.touched.insert(key, read.clone());
        read
    }

    /// Whether the accepted pull request of `item` merges as it is: what the default branch gained
    /// since both held the same commit does not clash with what it changes. The commit the default
    /// branch is at then, for `merges_whole`; otherwise why the pull request is brought up to date, which
    /// whatever cannot be told is a reason for; `None` leaves that to the update itself to say.
    async fn clear_of_main(&mut self, domain: &dyn Runtime, github: &impl PrMerger, item: &Due, status: &Status) -> std::result::Result<String, Option<String>> {
        let pr = &item.pr;
        let base = &status.base;
        let state = domain.state();
        if status.merge_state == MergeState::Conflicting {
            return Err(Some(format!("GitHub reports that it conflicts with {base}")));
        }
        if state.live_refresh(&pr.id).is_some() {
            return Err(None);
        }
        let unread = || Some(format!("what {base} gained could not be read"));
        let default = github.default_branch(pr).await.map_err(|_| unread())?;
        if *base != default {
            return Err(None);
        }
        if !updated_to(&state, pr) && !state.merged_below(pr, &default).is_empty() {
            return Err(Some("it carries the commits of a pull request that already merged".into()));
        }
        if !updated_to(&state, pr) && !state.tasks.get(&pr.task_id).is_some_and(|task| task.validation.lacks_nothing_at(&pr.head)) {
            return Err(Some("what is left to validate at its head is not known".into()));
        }
        let mine = self.touched_by(domain, item).await;
        let (tip, gained) = read_gained(domain, item, default).await.ok_or_else(unread)?;
        match mine.clash(&gained, base) {
            Some(reason) => Err(Some(reason)),
            None => Ok(tip),
        }
    }

    /// Whether merging `item` at its head into `base`, which is at `tip`, leaves every check with a
    /// valid result: two changes that do not clash can still both reach what a third component rests
    /// on. Otherwise why the pull request is brought up to date. Read once while neither side moves.
    async fn merges_whole(&mut self, domain: &dyn Runtime, item: &Due, base: &str, tip: &str) -> std::result::Result<(), String> {
        let known = self.merges.get(&item.pr.id).filter(|known| known.head == item.head && known.tip == tip);
        let left = match known {
            Some(known) => known.left.clone(),
            None => {
                let left = read_merge(domain, item, tip.to_owned()).await;
                self.merges.insert(item.pr.id.clone(), MergeLeaves { head: item.head.clone(), tip: tip.to_owned(), left: left.clone() });
                left
            }
        };
        match left {
            Some(left) if left.is_empty() => Ok(()),
            Some(left) => Err(format!("merging it into {base} would leave {} to validate", listed(&left))),
            None => Err(format!("what merging it into {base} would leave to validate could not be read")),
        }
    }

    fn say_why(&mut self, item: &Due, reason: String) {
        let why = (item.head.clone(), reason);
        if self.brought.get(&item.pr.id) != Some(&why) {
            log!("{} at {} is brought up to date because {}", pr_url(&item.pr.host, &item.pr.repository, item.pr.number), why.0, why.1);
            self.brought.insert(item.pr.id.clone(), why);
        }
    }

    /// How long the loop sleeps while something waits: the poll, or less when a merge retry is due sooner.
    pub fn pause(&self) -> Duration {
        let now = clock::instant();
        let wall = alondra_core::clock::now_millis();
        let limits = self.held.values().map(|until| Duration::from_millis(until.saturating_sub(wall).max(0) as u64));
        self.transient.values().filter(|retry| retry.at > now).map(|retry| retry.at - now).chain(limits).fold(self.poll, Duration::min)
    }

    async fn retarget_stack(&mut self, domain: &dyn Runtime, github: &impl PrMerger, item: &Due, key: &ProviderPrKey, status: Status) -> Result<Ready> {
        let state = domain.state();
        let Some(stack) = state.tasks.get(&item.pr.task_id).and_then(|task| task.stack.as_ref()).cloned() else {
            return self.retarget_sibling(domain, github, item, key, status).await;
        };
        if state.stack_ready(&state.tasks[&item.pr.task_id]).is_err() { return Ok(WAIT); }
        let Some(upstream) = state.pull_requests.get(state.surviving_pr(&stack.pr_id)).filter(|upstream| upstream.is_tracked()) else { return Ok(WAIT) };
        if !upstream.same_repository_as(&item.pr) { return Ok(WAIT); }
        let started = read_start();
        let remote = match github.status(upstream).await {
            Ok(remote) => remote,
            Err(error) => { self.troubled(domain, &item.pr, &error); return Ok(WAIT); }
        };
        let Some((upstream, _)) = identify(domain, upstream, &upstream.repository, started, Ok((remote.identity.as_ref(), &remote.head)))? else { return Ok(WAIT) };
        let upstream = &upstream;
        if remote.state == PrState::Open && status.merge_state == MergeState::Conflicting {
            let update = domain.state().branch_update;
            hand_back(domain, item, &format!("it has conflicts with {base}: {how}", base = status.base, how = update.summary(&status.base)))?;
            return Ok(Ready::Stop(Step::Settled));
        }
        if remote.state == PrState::Closed {
            hand_back(domain, item, &closed_below_reason(&domain.state(), upstream, &item.pr))?;
            return Ok(Ready::Stop(Step::Settled));
        }
        if remote.state != PrState::Merged || remote.head != stack.head { return Ok(WAIT); }
        let default = match github.default_branch(&item.pr).await {
            Ok(base) => base,
            Err(error) => { self.troubled(domain, &item.pr, &error); return Ok(WAIT); }
        };
        if remote.base != default { return Ok(WAIT); }
        record_merged(domain, upstream, &remote)?;
        let current = match github.status(&item.pr).await {
            Ok(current) => current,
            Err(error) => { self.troubled(domain, &item.pr, &error); return Ok(WAIT); }
        };
        if !observe_status(domain, &item.pr.id, &current)? { return Ok(WAIT); }
        if current.state != PrState::Open || current.head != item.head || current.base != status.base { return Ok(WAIT); }
        let state = domain.state();
        if state.tasks.get(&item.pr.task_id).and_then(|task| task.stack.as_ref()) != Some(&stack)
            || !due(&state).iter().any(|now| now.pr.id == item.pr.id && now.head == item.head
                && now.presentation == item.presentation && now.authorization == item.authorization)
        { return Ok(WAIT); }
        if current.state != PrState::Open || current.head != item.head {
            return Ok(WAIT);
        }
        if let Some(step) = self.replayed(domain, github, item, key, &current, &default).await? {
            return Ok(Ready::Stop(step));
        }
        if current.base != default {
            return self.move_onto(domain, github, item, key, &default).await;
        }
        Ok(Ready::Continue(current))
    }

    /// A pull request opened on the branch of another pull request of its own task, with no stack declared:
    /// it waits until that one is merged, then moves onto the default branch before it merges.
    async fn retarget_sibling(&mut self, domain: &dyn Runtime, github: &impl PrMerger, item: &Due, key: &ProviderPrKey, status: Status) -> Result<Ready> {
        let state = domain.state();
        let siblings: Vec<_> = state.pull_requests.values().filter(|other| other.id != item.pr.id && other.task_id == item.pr.task_id
            && other.is_tracked() && other.same_repository_as(&item.pr)).cloned().collect();
        if siblings.is_empty() { return Ok(Ready::Continue(status)); }
        let default = match github.default_branch(&item.pr).await {
            Ok(base) => base,
            Err(error) => { self.troubled(domain, &item.pr, &error); return Ok(WAIT); }
        };
        if status.base == default {
            return Ok(match self.replayed(domain, github, item, key, &status, &default).await? {
                Some(step) => Ready::Stop(step),
                None => Ready::Continue(status),
            });
        }
        for sibling in &siblings {
            let started = read_start();
            let remote = match github.status(sibling).await {
                Ok(remote) => remote,
                Err(error) => { self.troubled(domain, &item.pr, &error); return Ok(WAIT); }
            };
            let Some((sibling, _)) = identify(domain, sibling, &sibling.repository, started, Ok((remote.identity.as_ref(), &remote.head)))? else { continue };
            let sibling = &sibling;
            if remote.head_ref != status.base { continue; }
            match remote.state {
                PrState::Open => return Ok(WAIT),
                PrState::Closed => {
                    hand_back(domain, item, &closed_below_reason(&domain.state(), sibling, &item.pr))?;
                    return Ok(Ready::Stop(Step::Settled));
                }
                PrState::Merged if remote.base != default => return Ok(WAIT),
                PrState::Merged => record_merged(domain, sibling, &remote)?,
            }
            if let Some(step) = self.replayed(domain, github, item, key, &status, &default).await? {
                return Ok(Ready::Stop(step));
            }
            return self.move_onto(domain, github, item, key, &default).await;
        }
        Ok(Ready::Continue(status))
    }

    /// Replays a pull request whose lower one merged before its base moves; `None` when there was
    /// nothing to replay or it could not be done.
    async fn replayed(&mut self, domain: &dyn Runtime, github: &impl PrMerger, item: &Due, key: &ProviderPrKey, status: &Status, default: &str) -> Result<Option<Step>> {
        if self.runs.running_at(&item.pr.id).is_some() || self.updates.wait(&item.pr.id, &seen(github, item, status)) {
            return Ok(None);
        }
        let outcome = restack_onto(domain, github, &item.pr, status, default, true).await?;
        if matches!(outcome, Restack::Done(Outcome::Settled { .. } | Outcome::Unreadable { .. }) | Restack::Conflicts(_))
            && status.base != default
            && matches!(self.move_base(domain, github, item, key, default).await?, None)
        {
            return Ok(Some(Step::Wait));
        }
        match outcome {
            Restack::NotStacked | Restack::Done(Outcome::Unpushed { .. }) => Ok(None),
            Restack::Done(Outcome::AsPushed(reason) | Outcome::OwnWork(reason)) => {
                log!("{} is not replayed onto {default}: {reason}", item.pr.id);
                Ok(None)
            }
            Restack::Done(Outcome::Unavailable(reason)) => {
                log!("{} is not replayed onto {default}: {reason}", item.pr.id);
                Ok(None)
            }
            Restack::Done(Outcome::Pending) => Ok(Some(Step::Wait)),
            Restack::Done(Outcome::Settled { head, owed, .. }) if owed.is_empty() => {
                log!("{} was replayed onto {default} at {head}", item.pr.id);
                Ok(Some(Step::Retry))
            }
            Restack::Done(Outcome::Settled { head, owed, .. }) => {
                hand_back_expired(domain, &item.pr.id, &head, &every_owed(&owed))?;
                Ok(Some(Step::Settled))
            }
            Restack::Done(Outcome::Unreadable { head, what }) => {
                hand_back_expired(domain, &item.pr.id, &head, &what)?;
                Ok(Some(Step::Settled))
            }
            Restack::Conflicts(files) | Restack::Done(Outcome::Conflicts(files)) => {
                let below = domain.state().merged_below(&item.pr, default);
                let own = below.first().map(|below| format!(" Keep only your own commits: git rebase --onto origin/{default} {below}.")).unwrap_or_default();
                let update = domain.state().branch_update;
                hand_back(domain, item, &format!("it has conflicts with {default} in {}: {}{own}", files.join(", "), update.summary(default)))?;
                Ok(Some(Step::Settled))
            }
        }
    }

    async fn move_base(&mut self, domain: &dyn Runtime, github: &impl PrMerger, item: &Due, key: &ProviderPrKey, default: &str) -> Result<Option<Status>> {
        if let Err(error) = github.retarget(&item.pr, key, default).await {
            self.troubled(domain, &item.pr, &error);
            return Ok(None);
        }
        let current = match github.status(&item.pr).await {
            Ok(current) => current,
            Err(error) => { self.troubled(domain, &item.pr, &error); return Ok(None); }
        };
        if !observe_status(domain, &item.pr.id, &current)? { return Ok(None); }
        Ok((current.base == default).then_some(current))
    }

    async fn move_onto(&mut self, domain: &dyn Runtime, github: &impl PrMerger, item: &Due, key: &ProviderPrKey, default: &str) -> Result<Ready> {
        Ok(match self.move_base(domain, github, item, key, default).await? {
            Some(current) if current.state == PrState::Open && current.head == item.head => Ready::Continue(current),
            _ => WAIT,
        })
    }

    /// A delivered pull request the user has not decided on is replayed too once the one below it
    /// merged, so that it stays theirs to decide without a conflict.
    async fn replay_undecided(&mut self, domain: &dyn Runtime, github: &impl PrMerger, due: &[Due]) -> Result<bool> {
        let state = domain.state();
        let mut waiting = false;
        for (presentation, pr, head) in undecided(&state) {
            if due.iter().any(|item| item.pr.id == pr.id) || self.replayed_at.get(&pr.id) == Some(&head) || !something_merged_below(&state, &pr) {
                continue;
            }
            let Ok(default) = github.default_branch(&pr).await else { continue };
            if domain.state().merged_below(&pr, &default).is_empty() || stays_on_its_base(&domain.state(), &pr, &pr.base, &default) {
                continue;
            }
            let Ok(status) = github.status(&pr).await else { continue };
            let Some((_, key)) = identify(domain, &pr, &pr.repository, read_start(), Ok((status.identity.as_ref(), &status.head)))? else { continue };
            if status.state != PrState::Open || (status.head != pr.head && domain.state().live_refresh(&pr.id).is_none())
                || stays_on_its_base(&domain.state(), &pr, &status.base, &default) {
                continue;
            }
            let item = Due { presentation, targets: vec![], head: head.clone(), method: MergeMethod::Squash, authorization: None, pr: pr.clone() };
            let outcome = restack_onto(domain, github, &pr, &status, &default, false).await?;
            if matches!(outcome, Restack::Done(Outcome::Pending)) {
                waiting = true;
                continue;
            }
            let replayed = matches!(outcome, Restack::Done(Outcome::Settled { .. } | Outcome::Unreadable { .. }) | Restack::Conflicts(_));
            if (replayed || matches!(outcome, Restack::NotStacked)) && status.base != default && self.move_base(domain, github, &item, &key, &default).await?.is_none() {
                waiting = true;
                continue;
            }
            match outcome {
                Restack::Done(Outcome::Settled { owed, .. }) if owed.is_empty() => {}
                Restack::Done(Outcome::Settled { head, owed, .. }) => hand_back_expired(domain, &pr.id, &head, &every_owed(&owed))?,
                Restack::Done(Outcome::Unreadable { head, what }) => hand_back_expired(domain, &pr.id, &head, &what)?,
                _ => {
                    self.replayed_at.insert(pr.id.clone(), head);
                }
            }
        }
        Ok(waiting)
    }

    async fn step(&mut self, domain: &dyn Runtime, github: &impl PrMerger, item: &Due) -> Result<Step> {
        let started = read_start();
        let (status, over_rest) = match github.status(&item.pr).await {
            Ok(status) => {
                self.recovered(domain, &item.pr);
                (status, false)
            }
            Err(reason) => match reason.rate_limited().then(|| github.status_over_rest(&item.pr)) {
                Some(read) => match read.await.ok().flatten() {
                    Some(status) => (status, true),
                    None => {
                        identify(domain, &item.pr, &item.pr.repository, started, Err(&reason))?;
                        self.troubled(domain, &item.pr, &reason);
                        return Ok(Step::Wait);
                    }
                },
                None => {
                    identify(domain, &item.pr, &item.pr.repository, started, Err(&reason))?;
                    self.troubled(domain, &item.pr, &reason);
                    return Ok(Step::Wait);
                }
            },
        };
        let Some((checked, key)) = identify(domain, &item.pr, &item.pr.repository, started, Ok((status.identity.as_ref(), &status.head)))? else {
            log!("{} did not answer as the pull request Alondra was asked to merge: nothing is changed on it", item.pr.id);
            return Ok(Step::Wait);
        };
        let item = &Due { pr: checked, ..item.clone() };
        let (pr, key) = (&item.pr, &key);
        match status.state {
            PrState::Merged => {
                record_merged(domain, pr, &status)?;
                self.forget(domain, &pr.id);
                return Ok(Step::Settled);
            }
            PrState::Closed => {
                observe_status(domain, &pr.id, &status)?;
                return Ok(Step::Settled);
            }
            PrState::Open if status.head != item.head => {
                observe_status(domain, &pr.id, &status)?;
                return Ok(Step::Settled);
            }
            PrState::Open => {}
        }
        // GitHub does not say when it has worked out whether it can merge: it is asked again.
        let status = match status.merge_state == MergeState::Computing && !over_rest {
            true => github_reads::afresh(github.status(pr)).await.unwrap_or(status),
            false => status,
        };
        if status.head != item.head {
            observe_status(domain, &pr.id, &status)?;
            return Ok(Step::Settled);
        }
        let status = match self.retarget_stack(domain, github, item, key, status).await? {
            Ready::Continue(status) => status,
            Ready::Stop(step) => return Ok(step),
        };
        if self.queued.contains(&pr.id) {
            return match github.in_queue(pr).await {
                Ok(true) => Ok(Step::Wait),
                Ok(false) => match github.status(pr).await {
                    Ok(now) if now.state == PrState::Merged => {
                        record_merged(domain, pr, &now)?;
                        self.forget(domain, &pr.id);
                        Ok(Step::Settled)
                    }
                    Ok(now) if now.state == PrState::Open && now.head == item.head => {
                        self.queued.remove(&pr.id);
                        self.failed(domain, item, "GitHub's merge queue removed it without merging it")?;
                        Ok(Step::Settled)
                    }
                    Ok(_) => Ok(Step::Settled),
                    Err(reason) => {
                        self.troubled(domain, pr, &reason);
                        Ok(Step::Wait)
                    }
                },
                Err(reason) => {
                    if reason.rate_limited() && let Some(now) = github.status_over_rest(pr).await.ok().flatten().filter(|now| now.state == PrState::Merged) {
                        record_merged(domain, pr, &now)?;
                        self.forget(domain, &pr.id);
                        return Ok(Step::Settled);
                    }
                    self.troubled(domain, pr, &reason);
                    Ok(Step::Wait)
                }
            };
        }
        let as_pushed = match self.brought_up_to_date(domain, github, item, &status).await? {
            Refreshed::Ended(step) => return Ok(step),
            Refreshed::GoesOn => None,
            Refreshed::AsPushed(reason) => Some(reason),
        };
        if status.merge_state == MergeState::Conflicting {
            self.clear_action(domain, pr);
            let update = domain.state().branch_update;
            hand_back(domain, item, &format!("it has conflicts with {base}: {how}", base = status.base, how = update.summary(&status.base)))?;
            return Ok(Step::Settled);
        }
        let mut bypass = false;
        match &status.checks {
            Checks::None | Checks::Pending | Checks::Passed if status.merge_state == MergeState::Computing => return Ok(Step::Wait),
            Checks::Failed(names) => match failing_checks(&*domain.state(), item) {
                FailingChecks::NotRequired => self.clear_action(domain, pr),
                FailingChecks::BlockedByOthers => return Ok(Step::Wait),
                FailingChecks::Required => {
                    self.clear_action(domain, pr);
                    hand_back(domain, item, &format!("its checks failed ({})", names.join(", ")))?;
                    return Ok(Step::Settled);
                }
            },
            Checks::ActionRequired(names) => {
                self.ask_action(domain, pr, names);
                return Ok(Step::Wait);
            }
            Checks::None if status.merge_state != MergeState::Clean => match github.required_checks(pr, &status.base).await {
                Ok(required) if !required.is_empty() => {
                    if !self.may_bypass(domain, github, item, &status.base, &required).await? { return Ok(Step::Wait) }
                    bypass = true;
                    self.clear_action(domain, pr);
                }
                Ok(_) => self.clear_action(domain, pr),
                Err(reason) => {
                    log!("cannot read the checks {} requires of {}: {reason}", status.base, pr.id);
                    return Ok(Step::Wait);
                }
            },
            Checks::Pending => match github.required_checks(pr, &status.base).await {
                Ok(required) if required.iter().any(|check| !status.passed.contains(check)) => {
                    let missing: Vec<String> = required.into_iter().filter(|check| !status.passed.contains(check)).collect();
                    if !self.may_bypass(domain, github, item, &status.base, &missing).await? { return Ok(Step::Wait) }
                    bypass = true;
                    self.clear_action(domain, pr);
                }
                Ok(_) => self.clear_action(domain, pr),
                Err(reason) => {
                    log!("cannot read the checks {} requires of {}: {reason}", status.base, pr.id);
                    return Ok(Step::Wait);
                }
            },
            Checks::None | Checks::Passed => self.clear_action(domain, pr),
        }
        if status.review_required && status.merge_state != MergeState::Clean {
            if !self.authorized_bypass(domain, item) {
                self.ask_review(domain, pr);
                return Ok(Step::Wait);
            }
            match github.verdict(pr).await {
                Ok(MergeVerdict::Mergeable { notes }) if notes.contains(&MergeNote::ReviewBypassed) => bypass = true,
                Ok(MergeVerdict::Blocked { blockers }) if !blockers.iter().any(review_blocks) => {
                    self.clear_review(domain, pr);
                    return Ok(Step::Wait);
                }
                Ok(_) => {
                    self.ask_review(domain, pr);
                    return Ok(Step::Wait);
                }
                Err(reason) => {
                    log!("cannot tell whether {} may merge without its review: {reason}", pr.id);
                    return Ok(Step::Wait);
                }
            }
        }
        self.clear_review(domain, pr);
        let authorization = match &item.authorization {
            Some(authorization) => authorization.clone(),
            None => {
                crate::domain_verdicts::read(domain, github, pr).await?;
                let revision = domain.state().revision;
                let authorization = AuthorizationId(format!("auto-{}-{}-{revision}", item.presentation, pr.id));
                let authorize = Command::AuthorizeMerge { authorization_id: authorization.clone(), presentation_id: item.presentation.clone(),
                    pr_id: pr.id.clone(), expected_head: item.head.clone(), method: item.method, despite_pending_message: false };
                if !recorded(execute_system(domain, authorize))? {
                    return Ok(Step::Wait);
                }
                authorization
            }
        };
        let state = domain.state();
        let Some(attempt) = state.merge_authorizations.get(&authorization) else { return Ok(Step::Wait) };
        if attempt.attempt == MergeAttemptState::Unclaimed || attempt.claimed_by.is_some() {
            let claim = Command::ClaimMergeAuthorization { authorization_id: authorization.clone(),
                remote_head: status.head.clone(), remote_base: status.base.clone(), base_verified: true };
            if !recorded(execute_system(domain, claim))? {
                return Ok(Step::Wait);
            }
        }
        if !still_due(&*domain.state(), item, &authorization) {
            return Ok(Step::Settled);
        }
        let marked = match over_rest {
            true => Ok(()),
            false => match github.is_draft(pr).await {
                Ok(false) => Ok(()),
                Ok(true) | Err(_) => github.ready(pr, key).await,
            },
        };
        if let Err(failure) = marked {
            return self.not_ready(domain, item, &failure);
        }
        if !still_due(&*domain.state(), item, &authorization) {
            return Ok(Step::Settled);
        }
        if domain.state().tasks.get(&pr.task_id).is_some_and(|task| task.stack.is_some()) {
            match github.status(pr).await {
                Ok(current) if current == status => {}
                Ok(current) if current.state == PrState::Merged => {
                    record_merged(domain, pr, &current)?;
                    return Ok(Step::Settled);
                }
                Ok(_) => return Ok(Step::Wait),
                Err(error) => { self.troubled(domain, pr, &error); return Ok(Step::Wait); }
            }
        }
        if !still_due(&*domain.state(), item, &authorization) { return Ok(Step::Settled); }
        let merged = if bypass {
            github.merge_bypassing(pr, key, &item.head, item.method).await
        } else if over_rest {
            let Some(merged) = github.merge_over_rest(pr, &item.head, item.method).await.ok().flatten() else { return Ok(Step::Wait) };
            merged
        } else {
            github.merge(pr, key, &item.head, item.method).await
        };
        match merged {
            Ok(()) => {
                self.transient.remove(&pr.id);
                if let Some(Trouble { card: Some(card), .. }) = self.merge_trouble.remove(&pr.id) {
                    let _ = domain.withdraw_problem(&card);
                }
                let past = if bypass { ", past its rules" } else { "" };
                let as_pushed = as_pushed.map(|reason| format!("; it was not brought up to date because {reason}")).unwrap_or_default();
                log!("asked GitHub to merge {} at {}{past}{as_pushed}", pr_url(&pr.host, &pr.repository, pr.number), item.head);
                self.confirm(domain, github, pr).await
            }
            Err(failure) => {
                if bypass {
                    log!("GitHub refused to merge {} past its rules, waiting for them: {failure}", pr.id);
                    self.bypass_refused.insert(pr.id.clone());
                }
                self.merge_failed(domain, github, item, &failure).await
            }
        }
    }

    /// The user authorized the merge and GitHub has not refused a bypass of it. An auto-merge
    /// never goes past a rule.
    fn authorized_bypass(&self, domain: &dyn Runtime, item: &Due) -> bool {
        let by_user = item.authorization.as_ref()
            .is_some_and(|authorization| domain.state().merge_authorizations.get(authorization).is_some_and(|a| a.user_id != Feedback::ALONDRA));
        by_user && !self.bypass_refused.contains(&item.pr.id)
    }

    /// The user authorized the merge and every required check still missing is one GitHub lets
    /// the signed-in account bypass. An auto-merge always waits for its checks.
    async fn may_bypass(&self, domain: &dyn Runtime, github: &impl PrMerger, item: &Due, base: &str, missing: &[String]) -> Result<bool> {
        if !self.authorized_bypass(domain, item) {
            return Ok(false);
        }
        match github.bypassable_checks(&item.pr, base).await {
            Ok(bypassable) => Ok(missing.iter().all(|check| bypassable.contains(check))),
            Err(reason) => {
                log!("cannot read which checks {base} lets {} merge past: {reason}", item.pr.id);
                Ok(false)
            }
        }
    }

    /// A pull request that conflicts only in derived files is brought up to date by Alondra itself,
    /// and one it already updated is settled. An accepted pull request of a project the queue serves
    /// is brought up to date before it merges when it clashes with what the default branch gained, or when
    /// the merge would leave something to validate, so the ledger certifies what enters the base;
    /// otherwise it merges as it is. What the ledger lacks then is settled here: Alondra runs
    /// the tests in the background, before it pushes the update they are for, and what someone has to
    /// judge goes back to the node. What keeps it
    /// from being brought up to date never lets it through: it is tried again or goes back.
    async fn brought_up_to_date(&mut self, domain: &dyn Runtime, github: &impl PrMerger, item: &Due, status: &Status) -> Result<Refreshed> {
        let pr = &item.pr;
        if let Some(step) = self.job_running(domain, item, status).await? {
            return Ok(Refreshed::Ended(step));
        }
        let conflicting = status.merge_state == MergeState::Conflicting;
        let seen = seen(github, item, status);
        let queued = self.touched.get(&(pr.id.clone(), item.head.clone())).is_some_and(|changes| changes.queued);
        let mut clear = match queued {
            true => Some(self.clear_of_main(domain, github, item, status).await),
            false => None,
        };
        let updated = updated_to(&domain.state(), pr);
        let whole = domain.state().tasks.get(&pr.task_id).is_some_and(|task| task.validation.lacks_nothing_at(&pr.head));
        if whole && let Some(Ok(tip)) = &clear {
            match self.merges_whole(domain, item, &status.base, tip).await {
                Ok(()) => {
                    self.updated(domain, &pr.id);
                    return Ok(match updated {
                        true => Refreshed::GoesOn,
                        false => Refreshed::AsPushed(format!("nothing {} gained clashes with it", status.base)),
                    });
                }
                Err(reason) => clear = Some(Err(Some(reason))),
            }
        }
        if !conflicting && self.updates.wait(&pr.id, &seen) {
            return Ok(Refreshed::Ended(Step::Wait));
        }
        let _in_worktree = domain.ports().branch_update_claims().job(&pr.id);
        let outcome = match (clear, queued || conflicting || domain.state().live_refresh(&pr.id).is_some()) {
            (Some(Ok(tip)), _) => {
                let folder = folder_of(domain, pr).await;
                let settled = up_to_date(domain, pr, folder.as_deref()).await;
                let lacks_nothing = matches!(&settled, Outcome::Settled { owed, .. } if owed.is_empty());
                match lacks_nothing {
                    true => match self.merges_whole(domain, item, &status.base, &tip).await {
                        Ok(()) => settled,
                        Err(reason) => {
                            self.say_why(item, reason);
                            bring_up_to_date(domain, github, pr, status).await?
                        }
                    },
                    false => settled,
                }
            }
            (clear, true) => {
                if let Some(Err(Some(reason))) = clear {
                    self.say_why(item, reason);
                }
                bring_up_to_date(domain, github, pr, status).await?
            }
            (_, false) => match left_by_the_update(domain, pr, status).await {
                Some(outcome) => outcome,
                None if updated_to(&domain.state(), pr) => return Ok(Refreshed::GoesOn),
                None => return Ok(Refreshed::AsPushed("Probata does not read the specs of its project".into())),
            },
        };
        let outcome = match outcome {
            Outcome::Unpushed { head, owed } => {
                if let Some(job) = self.next_job(&pr.id, &head, &owed)
                    && let Some(step) = self.start_job(domain, item, &status.base, head, job).await?
                {
                    return Ok(Refreshed::Ended(step));
                }
                push_unpushed(domain, github, pr, status).await?
            }
            outcome => outcome,
        };
        let (base, how) = (&status.base, domain.state().branch_update.summary(&status.base));
        if !matches!(outcome, Outcome::Unavailable(_) | Outcome::Pending) {
            self.updated(domain, &pr.id);
        }
        let reason = match outcome {
            Outcome::Pending | Outcome::Unpushed { .. } => return Ok(Refreshed::Ended(Step::Wait)),
            Outcome::Unreadable { head, what } => {
                self.clear_action(domain, pr);
                hand_back_expired(domain, &pr.id, &head, &what)?;
                return Ok(Refreshed::Ended(Step::Settled));
            }
            Outcome::Settled { head, updated, owed } => {
                return Ok(match self.owed_at(domain, item, status, head, updated, owed).await? {
                    Some(step) => Refreshed::Ended(step),
                    None => {
                        read_new_head(domain, &pr.id).await;
                        Refreshed::GoesOn
                    }
                });
            }
            Outcome::AsPushed(reason) if !conflicting => return Ok(Refreshed::AsPushed(reason)),
            Outcome::AsPushed(reason) | Outcome::OwnWork(reason) if conflicting => {
                log!("{} was not brought up to date: {reason}", pr.id);
                return Ok(Refreshed::GoesOn);
            }
            Outcome::Unavailable(reason) if conflicting => {
                log!("{} was not brought up to date: {reason}", pr.id);
                return Ok(Refreshed::GoesOn);
            }
            Outcome::Conflicts(files) if conflicting => {
                log!("{} was not brought up to date: files that are not derived conflict: {}", pr.id, files.join(", "));
                return Ok(Refreshed::GoesOn);
            }
            Outcome::Unavailable(reason) => {
                let failures = self.updates.failed(&pr.id, seen);
                if failures < UPDATE_TRIES {
                    log!("bringing {} up to date with {base} failed, try {failures} of {UPDATE_TRIES}; the next one waits for something to happen: {reason}", pr.id);
                    domain.ports().failed_updates().record(&pr.id, FailedUpdate { base: base.clone(), tries: failures, of: UPDATE_TRIES, why: reason });
                    return Ok(Refreshed::Ended(Step::Wait));
                }
                self.updated(domain, &pr.id);
                format!("it could not be brought up to date with {base} after {failures} tries: {reason}")
            }
            Outcome::AsPushed(reason) | Outcome::OwnWork(reason) => format!("it could not be brought up to date with {base} because {reason}"),
            Outcome::Conflicts(files) => format!("it has conflicts with {base} in {}: {how}", files.join(", ")),
        };
        self.clear_action(domain, pr);
        hand_back(domain, item, &reason)?;
        Ok(Refreshed::Ended(Step::Settled))
    }

    /// What the ledger lacks at `head`, where the PR now is: nothing lets the merge go on; tests are
    /// run by Alondra, results the remote lacks are shared again, and the rest goes back to the node.
    async fn owed_at(&mut self, domain: &dyn Runtime, item: &Due, status: &Status, head: String, updated: bool, owed: Owed) -> Result<Option<Step>> {
        let pr = &item.pr;
        let key = (pr.id.clone(), head.clone());
        if let Some(what) = self.failed.remove(&key) {
            return self.tests_failed(domain, pr, head, what);
        }
        if owed.is_empty() {
            if updated {
                log!("{} was brought up to date with {} at {head} and nothing is left to validate there", pr.id, status.base);
                return Ok(Some(Step::Retry));
            }
            return Ok(None);
        }
        if let Some(job) = self.next_job(&pr.id, &head, &owed) {
            return self.start_job(domain, item, &status.base, head, job).await;
        }
        if !owed.tests.is_empty() {
            let what = format!("The tests {} still hold no result after running them on its branch, brought up to date with {}.", owed.tests.join(", "), status.base);
            return self.tests_failed(domain, pr, head, what);
        }
        if !owed.unshared.is_empty() {
            let why = self.unshared.get(&key).and_then(|(_, why)| why.clone()).unwrap_or_else(|| "the remote's ledger does not hold them".into());
            self.clear_action(domain, pr);
            let what = format!("The results of {} did not reach origin after {SHARE_TRIES} tries: {why}.", owed.unshared.join(", "));
            hand_back_expired(domain, &pr.id, &head, &what)?;
            return Ok(Some(Step::Settled));
        }
        self.clear_action(domain, pr);
        hand_back_expired(domain, &pr.id, &head, &alondra_domain_model::expired_entries(&owed.judgments))?;
        Ok(Some(Step::Settled))
    }

    /// What is left to do at `head` before the node has to: running the tests it lacks once, then sharing
    /// the results the remote lacks up to `SHARE_TRIES` times, the run included.
    fn next_job(&mut self, pr: &PrId, head: &str, owed: &Owed) -> Option<SuiteJob> {
        let key = (pr.clone(), head.to_owned());
        if self.failed.contains_key(&key) {
            return None;
        }
        if !owed.tests.is_empty() {
            if self.tested.contains(&key) {
                return None;
            }
            log!("running the tests {pr} lacks at {head}: {}", owed.tests.join(", "));
            let run: SuiteJob = |runner, request| runner.run(request);
            return Some(run);
        }
        if owed.unshared.is_empty() {
            return None;
        }
        let (tries, _) = self.unshared.entry(key).or_default();
        *tries += 1;
        if *tries >= SHARE_TRIES {
            return None;
        }
        let share: SuiteJob = |runner, request| runner.share(request);
        Some(share)
    }

    /// The tests of `pr` at `head` did not pass or could not run, as `what` says: it goes back to its
    /// node, once `head` is pushed.
    fn tests_failed(&mut self, domain: &dyn Runtime, pr: &PullRequest, head: String, what: String) -> Result<Option<Step>> {
        if unreported_head(&domain.state(), &pr.id).as_ref() == Some(&head) {
            self.failed.insert((pr.id.clone(), head), what);
            return Ok(None);
        }
        self.clear_action(domain, pr);
        hand_back_tests(domain, &pr.id, &head, &what)?;
        Ok(Some(Step::Settled))
    }

    /// Runs `job` in the task's own worktree in the background, made again when Alondra released it
    /// and kept until the job ends; without one the pull request goes back to its node. `None` when
    /// Alondra has no way to run tests, or none in a worktree whose update is not pushed yet.
    async fn start_job(&mut self, domain: &dyn Runtime, item: &Due, base: &str, head: String, job: SuiteJob) -> Result<Option<Step>> {
        let pr = &item.pr;
        let Some(runner) = domain.ports().suite_runs() else {
            log!("{} lacks results at {head}, and Alondra has no way to run them", pr.id);
            return Ok(None);
        };
        let in_worktree = domain.ports().branch_update_claims().job(&pr.id);
        let made = make_folder_again(domain, pr).await;
        let Some(worktree) = folder_of(domain, pr).await else {
            let why = made.err().map(|error| format!(" ({error})")).unwrap_or_default();
            return self.tests_failed(domain, pr, head, format!("Alondra could not run the tests left after its branch was brought up to date with {base}: the task has no worktree{why}."));
        };
        self.runs.start(&pr.id, runner, RunRequest { worktree, head }, in_worktree, job);
        Ok(Some(Step::Wait))
    }

    /// The job of a PR, at its head or at the update of it that is not pushed yet: it waits while it
    /// runs. A test that failed or ran out of time goes back to the node at once; a run that left no
    /// result says nothing of the code, so its tests run again, up to `RUN_TRIES` in all. Otherwise the
    /// PR is looked at again.
    async fn job_running(&mut self, domain: &dyn Runtime, item: &Due, status: &Status) -> Result<Option<Step>> {
        let pr = &item.pr;
        let unreported = unreported_head(&domain.state(), &pr.id);
        if self.runs.running_at(&pr.id).is_some_and(|head| head == item.head || unreported.as_deref() == Some(head)) {
            return Ok(Some(Step::Wait));
        }
        let Some((head, ran)) = self.runs.ended(&pr.id).await else { return Ok(None) };
        if status.head != head && unreported.as_ref() != Some(&head) {
            log!("the job of {} ran at {head}, and the PR is at {} now", pr.id, status.head);
            return Ok(Some(Step::Settled));
        }
        let base = &status.base;
        let without_result = match &ran {
            Ran::Tested(failed) => !failed.is_empty() && failed.iter().all(|test| test.why == Unmet::NotRun),
            Ran::Unavailable(_) => true,
            Ran::Shared(_) => false,
        };
        let mut tries = 1;
        if without_result {
            let count = self.without_result.entry((pr.id.clone(), head.clone())).or_default();
            *count += 1;
            tries = *count;
        }
        let what = match ran {
            Ran::Tested(failed) if failed.is_empty() => {
                self.without_result.remove(&(pr.id.clone(), head.clone()));
                self.tested.insert((pr.id.clone(), head));
                return Ok(None);
            }
            Ran::Shared(why) => {
                self.unshared.entry((pr.id.clone(), head)).or_default().1 = why;
                return Ok(None);
            }
            Ran::Tested(failed) => failed.iter().map(|test| not_passed(test, base, tries)).collect::<Vec<_>>().join("\n"),
            Ran::Unavailable(reason) => format!("Alondra could not run the tests left{} after its branch was brought up to date with {base}: {reason}.", after_tries(tries)),
        };
        if without_result && tries < RUN_TRIES {
            log!("the tests of {} left no result at {head}, try {tries} of {RUN_TRIES}; they run again: {what}", pr.id);
            return Ok(None);
        }
        self.without_result.remove(&(pr.id.clone(), head.clone()));
        self.tests_failed(domain, pr, head, what)
    }

    /// `gh pr merge` failed: what GitHub says of the PR now decides, never what gh wrote.
    async fn merge_failed(&mut self, domain: &dyn Runtime, github: &impl PrMerger, item: &Due, failure: &GhFailure) -> Result<Step> {
        let pr = &item.pr;
        if failure.needs_setup() {
            self.merge_troubled(domain, pr, failure);
            return Ok(Step::Wait);
        }
        if failure.rate_limited() {
            log!("GitHub's API limit is spent: merging {} waits for it ({failure})", pr.id);
            return Ok(Step::Wait);
        }
        let status = match github.status(pr).await {
            Ok(status) => status,
            Err(read) if read.rate_limited() => return Ok(Step::Wait),
            Err(_) => return self.retry(domain, item, failure),
        };
        match status.state {
            PrState::Merged => {
                record_merged(domain, pr, &status)?;
                self.forget(domain, &pr.id);
                return Ok(Step::Settled);
            }
            PrState::Closed => return Ok(Step::Settled),
            PrState::Open if status.head != item.head => return Ok(Step::Settled),
            PrState::Open => {}
        }
        if github.in_queue(pr).await == Ok(true) {
            self.queued.insert(pr.id.clone());
            return Ok(Step::Wait);
        }
        if status.merge_state == MergeState::Other
            && let Ok(verdict) = github.verdict(pr).await
        {
            crate::domain_verdicts::record(domain, pr, verdict.clone())?;
            if matches!(&verdict, MergeVerdict::Blocked { blockers } if !blockers.contains(&MergeBlocker::Conflicts)) {
                return Ok(Step::Wait);
            }
        }
        if status.merge_state == MergeState::Other && !matches!(status.checks, Checks::Failed(_) | Checks::ActionRequired(_)) {
            match github.required_checks(pr, &status.base).await {
                Ok(required) if required.iter().any(|check| !status.passed.contains(check)) => return Ok(Step::Wait),
                Ok(_) => {}
                Err(read) if read.rate_limited() => return Ok(Step::Wait),
                Err(_) => return self.retry(domain, item, failure),
            }
        }
        if status.review_required {
            self.ask_review(domain, pr);
            return Ok(Step::Wait);
        }
        if github.can_merge(pr).await == Ok(false) {
            self.merge_troubled(domain, pr, failure);
            return Ok(Step::Wait);
        }
        if failure.timed_out() || status.merge_state == MergeState::Clean {
            return self.retry(domain, item, failure);
        }
        self.transient.remove(&pr.id);
        self.failed(domain, item, &failure.to_string())?;
        Ok(Step::Settled)
    }

    fn not_ready(&mut self, domain: &dyn Runtime, item: &Due, failure: &GhFailure) -> Result<Step> {
        if failure.needs_setup() {
            self.merge_troubled(domain, &item.pr, failure);
            return Ok(Step::Wait);
        }
        if failure.rate_limited() {
            return Ok(Step::Wait);
        }
        if failure.timed_out() {
            return self.retry(domain, item, failure);
        }
        self.transient.remove(&item.pr.id);
        self.failed(domain, item, &failure.to_string())?;
        Ok(Step::Settled)
    }

    /// A failure GitHub may not repeat: tried again after a doubling wait, then handed back.
    fn retry(&mut self, domain: &dyn Runtime, item: &Due, failure: &GhFailure) -> Result<Step> {
        let pr = &item.pr;
        let failures = self.transient.get(&pr.id).map_or(0, |retry| retry.failures) + 1;
        if failures < TRANSIENT_MERGE_TRIES {
            let wait = merge_retry_wait(self.first_retry, failures);
            log!("merging {} failed, trying again in {} s: {failure}", pr.id, wait.as_secs());
            self.transient.insert(pr.id.clone(), Retry { failures, at: clock::instant() + wait });
            return Ok(Step::Retry);
        }
        self.transient.remove(&pr.id);
        self.failed(domain, item, &format!("GitHub kept failing after {failures} tries: {failure}"))?;
        Ok(Step::Settled)
    }

    /// After `gh pr merge`, only GitHub saying MERGED records the merge; otherwise the PR waits
    /// in GitHub's merge queue.
    async fn confirm(&mut self, domain: &dyn Runtime, github: &impl PrMerger, pr: &PullRequest) -> Result<Step> {
        let status = match github.status(pr).await {
            Err(reason) if reason.rate_limited() => github.status_over_rest(pr).await.ok().flatten().ok_or(reason),
            read => read,
        };
        match status {
            Ok(status) if status.state == PrState::Merged => {
                record_merged(domain, pr, &status)?;
                Ok(Step::Settled)
            }
            _ => {
                self.queued.insert(pr.id.clone());
                Ok(Step::Wait)
            }
        }
    }

    fn failed(&mut self, domain: &dyn Runtime, item: &Due, reason: &str) -> Result<()> {
        let state = domain.state();
        for authorization in state.merge_authorizations.values().filter(|a| a.pr_id == item.pr.id
            && matches!(a.attempt, MergeAttemptState::Claimed | MergeAttemptState::Uncertain))
        {
            recorded(execute_system(domain, Command::ObserveMergeAttempt {
                authorization_id: authorization.id.clone(), state: MergeAttemptState::Failed,
            }))?;
        }
        hand_back(domain, item, reason)
    }

    /// Reading the PR failed. Only `gh` that needs installing or a sign-in counts toward the card
    /// at once; anything else raises it once it has gone on for `give_up`. GitHub's spent API
    /// limit never does: it resets by itself.
    fn troubled(&mut self, domain: &dyn Runtime, pr: &PullRequest, failure: &GhFailure) {
        if let Some(until) = failure.limit().and_then(|limit| limit.resumes) {
            self.held.insert(pr.id.clone(), until);
        }
        if failure.rate_limited() {
            log!("GitHub's API limit is spent: {} is read again later ({failure})", pr.id);
            return;
        }
        let trouble = self.trouble.entry(pr.id.clone()).or_insert_with(|| Trouble { count: 0, since: clock::instant(), card: None });
        raise_trouble(domain, pr, failure, failure.needs_setup(), trouble, self.give_up);
    }

    /// Merging needs `gh` set up or access to the repository, which only the user can give.
    fn merge_troubled(&mut self, domain: &dyn Runtime, pr: &PullRequest, failure: &GhFailure) {
        let trouble = self.merge_trouble.entry(pr.id.clone()).or_insert_with(|| Trouble { count: 0, since: clock::instant(), card: None });
        raise_trouble(domain, pr, failure, true, trouble, self.give_up);
    }

    /// No failed try to bring `pr` up to date stands any more.
    fn updated(&mut self, domain: &dyn Runtime, pr: &PrId) {
        self.updates.forget(pr);
        domain.ports().failed_updates().clear(pr);
    }

    /// Everything kept about a PR that is no longer due, with the cards raised for it.
    fn forget(&mut self, domain: &dyn Runtime, pr: &PrId) {
        self.waited.remove(pr);
        self.pressed.remove(pr);
        self.said.remove(pr);
        self.held.remove(pr);
        self.transient.remove(pr);
        self.updated(domain, pr);
        self.queued.remove(pr);
        self.bypass_refused.remove(pr);
        self.runs.forget(pr);
        self.tested.retain(|(id, _)| id != pr);
        self.without_result.retain(|(id, _), _| id != pr);
        self.failed.retain(|(id, _), _| id != pr);
        self.unshared.retain(|(id, _), _| id != pr);
        self.touched.retain(|(id, _), _| id != pr);
        self.brought.remove(pr);
        self.merges.remove(pr);
        let cards = [self.trouble.remove(pr).and_then(|t| t.card), self.merge_trouble.remove(pr).and_then(|t| t.card),
            self.action.remove(pr), self.review.remove(pr)];
        for card in cards.into_iter().flatten() {
            let _ = domain.withdraw_problem(&card);
        }
    }

    fn forget_all_but(&mut self, domain: &dyn Runtime, due: &BTreeSet<PrId>) {
        let known: BTreeSet<PrId> = self.waited.keys().chain(self.pressed.keys()).chain(self.said.keys()).chain(self.held.keys()).chain(self.transient.keys()).chain(self.updates.pr_ids()).chain(self.queued.iter())
            .chain(self.bypass_refused.iter()).chain(self.trouble.keys()).chain(self.merge_trouble.keys())
            .chain(self.action.keys()).chain(self.review.keys()).chain(self.touched.keys().map(|(id, _)| id)).chain(self.tested.iter().map(|(id, _)| id))
            .chain(self.unshared.keys().map(|(id, _)| id)).chain(self.merges.keys()).chain(self.without_result.keys().map(|(id, _)| id)).chain(self.failed.keys().map(|(id, _)| id)).chain(self.runs.pr_ids()).cloned().collect();
        for pr in known.difference(due) {
            self.forget(domain, pr);
        }
    }

    /// The tries of merging `pr` that failed, and the failed reads counted toward its card.
    #[cfg(test)]
    pub(crate) fn spent(&self, pr: &PrId) -> (u32, u32) {
        (self.transient.get(pr).map_or(0, |retry| retry.failures), self.trouble.get(pr).map_or(0, |trouble| trouble.count))
    }

    pub fn tracked(&self) -> usize {
        self.waited.len() + self.pressed.len() + self.transient.len() + self.updates.len() + self.queued.len() + self.bypass_refused.len() + self.trouble.len()
            + self.merge_trouble.len() + self.action.len() + self.review.len() + self.runs.len() + self.touched.len() + self.tested.len() + self.without_result.len() + self.failed.len() + self.unshared.len() + self.merges.len()
    }
}

/// Pushes each update whose pull request stopped being due while its tests ran, as when the user asks
/// for changes: its node goes on from the worktree where it is checked out. `true` while one waits.
async fn push_left(domain: &dyn Runtime, github: &impl PrMerger, due: &BTreeSet<PrId>) -> Result<bool> {
    let state = domain.state();
    let mut waiting = false;
    for refresh in state.branch_refreshes.values().filter(|refresh| refresh.state == BranchRefreshState::Planned && !due.contains(&refresh.pr_id)) {
        let Some(pr) = state.pull_requests.get(&refresh.pr_id).filter(|pr| pr.state == PrState::Open && state.tasks.get(&pr.task_id).is_some_and(|task| !task.over())) else { continue };
        let started = read_start();
        let Ok(status) = github.status(pr).await else {
            waiting = true;
            continue;
        };
        let Some((pr, _)) = identify(domain, pr, &pr.repository, started, Ok((status.identity.as_ref(), &status.head)))? else { continue };
        waiting |= push_unpushed(domain, github, &pr, &status).await? == Outcome::Pending;
    }
    Ok(waiting)
}

fn repository_of(pr: &PullRequest) -> String {
    format!("{}/{}", pr.host, pr.repository)
}

/// The components the pull request of `item` changes against its base, read from git in the
/// project's repository. A project the queue does not serve has nothing to order; one that cannot be
/// read clashes with every other, and is served unless what was read of its delivery says Probata
/// does not read its specs.
async fn read_touched(domain: &dyn Runtime, item: &Due) -> Touched {
    use alondra_engine_ports::spec_reading::uses_probata;
    let Some(port) = domain.ports().spec_worktrees() else { return Touched::default() };
    let state = domain.state();
    let known_unserved = state.tasks.get(&item.pr.task_id).and_then(|task| task.validation.reading_of(&item.head, false))
        .is_some_and(|reading| reading.shared_ledger.is_none() && reading.base.is_some() && reading.problems.is_empty());
    let unread = |reason: String| {
        log!("what {} changes could not be read: {reason}", item.pr.id);
        Touched::unknown(!known_unserved)
    };
    let Some(root) = repository_to_read(domain, &item.pr).await else { return unread("the project's repository is not on this Mac".into()) };
    let (head, base) = (item.head.clone(), format!("origin/{}", item.pr.base));
    let read = clock::spawn_blocking(move || {
        let files = port.commit(&root, &head)?;
        match uses_probata(&*files) {
            true => port.probata_changes(&root, &head, &base).map(Some).map_err(|unread| unread.to_string()),
            false => Ok(None),
        }
    });
    match clock::timeout(crate::branch_refresh_flow::LIMIT, read).await {
        Ok(Ok(Ok(Some(found)))) => touched(found),
        Ok(Ok(Ok(None))) => Touched::default(),
        Ok(Ok(Err(reason))) => unread(reason),
        Ok(Err(_)) | Err(_) => unread("it took too long".into()),
    }
}

/// The commit `default` is at and what it gained since the one it and the head of `item` both hold;
/// none when it cannot be read.
async fn read_gained(domain: &dyn Runtime, item: &Due, default: String) -> Option<(String, Touched)> {
    let (port, root) = (domain.ports().spec_worktrees()?, repository_to_read(domain, &item.pr).await?);
    let head = item.head.clone();
    let read = clock::spawn_blocking(move || {
        let tip = port.fetched_tip(&root, &default)?;
        port.probata_changes(&root, &tip, &head).map(|found| (tip, touched(found))).map_err(|unread| unread.to_string())
    });
    match clock::timeout(crate::branch_refresh_flow::LIMIT, read).await {
        Ok(Ok(Ok(gained))) => Some(gained),
        Ok(Ok(Err(reason))) => {
            log!("what {} gained since {} could not be read: {reason}", item.pr.base, item.pr.id);
            None
        }
        Ok(Err(_)) | Err(_) => None,
    }
}

/// The checks that would hold no valid result once `item` is merged into the default branch at
/// `tip`; none when it cannot be read. A head that already holds `tip` leaves what it lacks itself,
/// which the caller knows to be nothing.
async fn read_merge(domain: &dyn Runtime, item: &Due, tip: String) -> Option<Vec<String>> {
    let (port, root) = (domain.ports().spec_worktrees()?, repository_to_read(domain, &item.pr).await?);
    let head = item.head.clone();
    let read = clock::spawn_blocking(move || match port.merge_base(&root, &head, &tip)? == tip {
        true => Ok(vec![]),
        false => port.probata_merge(&root, &head, &tip).map_err(|unread| unread.to_string()),
    });
    let unread = |reason: &str| {
        log!("what merging {} into {} would leave to validate could not be read: {reason}", item.pr.id, item.pr.base);
        None
    };
    match clock::timeout(crate::branch_refresh_flow::LIMIT, read).await {
        Ok(Ok(Ok(left))) => Some(left),
        Ok(Ok(Err(reason))) => unread(&reason),
        Ok(Err(_)) => unread("its reading did not finish"),
        Err(_) => unread("it took too long"),
    }
}

/// The first of `checks`, and how many more there are.
fn listed(checks: &[String]) -> String {
    const SHOWN: usize = 10;
    let shown = checks.iter().take(SHOWN).cloned().collect::<Vec<_>>().join(", ");
    match checks.len().saturating_sub(SHOWN) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

fn raise_trouble(domain: &dyn Runtime, pr: &PullRequest, failure: &GhFailure, counts: bool, trouble: &mut Trouble, give_up: Duration) {
    let reason = failure.to_string();
    log!("cannot merge {}: {reason}", pr.id);
    if counts {
        trouble.count += 1;
    }
    if trouble.card.is_some() || (trouble.count < NON_TRANSIENT_FAILURES_BEFORE_CARD && alondra_core::clock::since(trouble.since) < give_up) {
        return;
    }
    let id = format!("problem-merge-{}-{}", pr.slug(), alondra_foundation::random_hex(6));
    let need = clip(&format!("Alondra can't merge PR #{}: {}", pr.number, reason.trim()), CardSpec::NEED_MAX);
    let why = clip(&format!("GitHub keeps failing when Alondra reads or merges PR #{}, so it stays unmerged until this is fixed.", pr.number),
        CardSpec::WHY_MAX);
    let diagnosis = format!(
        "Alondra uses the GitHub CLI (gh) on this Mac to merge {}. Last error: {}. Check that gh is installed and logged in \
         (gh auth status) with access to {}. Alondra keeps trying and withdraws this card once it works.",
        pr_url(&pr.host, &pr.repository, pr.number), reason.trim(), pr.repository
    );
    match domain.raise_problem(&id, None, Some(&format!("merge:{}", pr.slug())), Scope::Task { task_id: pr.task_id.clone() }, need, why, diagnosis, vec![]) {
        Ok(_) => trouble.card = Some(id.into()),
        Err(error) => log!("could not tell the user Alondra cannot merge {}: {error:?}", pr.id),
    }
}

impl Merger {
    fn recovered(&mut self, domain: &dyn Runtime, pr: &PullRequest) {
        if let Some(Trouble { card: Some(card), .. }) = self.trouble.remove(&pr.id) {
            let _ = domain.withdraw_problem(&card);
        }
    }

    fn ask_action(&mut self, domain: &dyn Runtime, pr: &PullRequest, names: &[String]) {
        if self.action.contains_key(&pr.id) {
            return;
        }
        let id = format!("problem-checks-{}-{}", pr.slug(), alondra_foundation::random_hex(6));
        let need = clip(&format!("Act on the checks of PR #{} on GitHub", pr.number), CardSpec::NEED_MAX);
        let why = clip(&format!("GitHub says {} need someone to act before Alondra can merge PR #{}.", names.join(", "), pr.number),
            CardSpec::WHY_MAX);
        let diagnosis = format!("Open {} and act on {} (for example, approve the workflow run). Alondra merges the PR once its checks pass.",
            pr_url(&pr.host, &pr.repository, pr.number), names.join(", "));
        if domain.raise_problem(&id, None, Some(&format!("checks:{}", pr.slug())), Scope::Task { task_id: pr.task_id.clone() }, need, why, diagnosis, vec![]).is_ok() {
            self.action.insert(pr.id.clone(), id.into());
        }
    }

    /// GitHub holds the merge until someone approves the PR: the acceptance stands and the node
    /// has nothing to fix.
    fn ask_review(&mut self, domain: &dyn Runtime, pr: &PullRequest) {
        if self.review.contains_key(&pr.id) {
            return;
        }
        let id = format!("problem-review-{}-{}", pr.slug(), alondra_foundation::random_hex(6));
        let need = clip(&format!("Get PR #{} approved on GitHub", pr.number), CardSpec::NEED_MAX);
        let why = clip(&format!("GitHub requires an approving review before PR #{} can be merged; Alondra merges it once it is approved.", pr.number),
            CardSpec::WHY_MAX);
        let diagnosis = format!("Open {} and approve it, or ask a reviewer to (GitHub does not let a PR's author approve it). \
             Your acceptance stands: Alondra merges the PR as soon as GitHub reports the review.",
            pr_url(&pr.host, &pr.repository, pr.number));
        if domain.raise_problem(&id, None, Some(&format!("review:{}", pr.slug())), Scope::Task { task_id: pr.task_id.clone() }, need, why, diagnosis, vec![]).is_ok() {
            self.review.insert(pr.id.clone(), id.into());
        }
    }

    fn clear_review(&mut self, domain: &dyn Runtime, pr: &PullRequest) {
        if let Some(card) = self.review.remove(&pr.id) {
            let _ = domain.withdraw_problem(&card);
        }
    }

    fn clear_action(&mut self, domain: &dyn Runtime, pr: &PullRequest) {
        if let Some(card) = self.action.remove(&pr.id) {
            let _ = domain.withdraw_problem(&card);
        }
    }
}

/// Everything a replay left to validate, tests too: a replayed stack goes back to its node as a whole.
fn every_owed(owed: &Owed) -> String {
    alondra_domain_model::expired_entries(&[owed.tests.as_slice(), owed.judgments.as_slice(), owed.unshared.as_slice()].concat())
}

/// How often results are looked for on the remote before the pull request goes back to its node.
const SHARE_TRIES: u32 = 6;

/// Runs of the tests of a head that may end without a result before the pull request goes back to its node.
const RUN_TRIES: u32 = 3;

fn after_tries(tries: u32) -> String {
    if tries > 1 { format!(" after {tries} tries,") } else { String::new() }
}

/// What a job of the queue does in a task's worktree.
type SuiteJob = fn(&dyn SuiteRuns, &RunRequest) -> Ran;

/// What the node is told of a test that did not pass, from what its runner said.
fn not_passed(test: &FailedTest, base: &str, tries: u32) -> String {
    let after = format!("after its branch was brought up to date with {base}");
    let method = test.check.split('/').next().unwrap_or(&test.check);
    let detail = test.detail.trim_end();
    match test.why {
        Unmet::TimedOut => format!("The tests of the runner {method} ran out of their time limit {after} ({detail})."),
        Unmet::Failed => format!("{} failed {after}: {detail}", test.check),
        Unmet::NotRun => format!("The tests of the runner {method} could not be run{} {after}: {detail}", after_tries(tries)),
    }
}

fn review_blocks(blocker: &MergeBlocker) -> bool {
    matches!(blocker, MergeBlocker::ReviewRequired | MergeBlocker::ReviewRequiredOfAdmins | MergeBlocker::ReviewRequiredByRuleset { .. })
}

fn record_merged(domain: &dyn Runtime, pr: &PullRequest, status: &Status) -> Result<()> {
    log!("{} is merged at {}", pr_url(&pr.host, &pr.repository, pr.number), status.head);
    recorded(execute_system(domain, Command::ObservePrState {
        pr_id: pr.id.clone(), head: status.head.clone(), base: status.base.clone(),
        state: PrState::Merged, merged_head: Some(status.head.clone()),
    })).map(|_| ())
}

/// What a pull request is told when the one below it was closed without merging.
fn closed_below_reason(state: &DomainState, below: &PullRequest, pr: &PullRequest) -> String {
    let above: Vec<String> = state.stack_above(pr).into_iter().map(|other| format!("#{}", other.number)).collect();
    let also = if above.is_empty() { String::new() } else { format!("; {} build on it", above.join(", ")) };
    format!("#{}, the pull request it is built on, was closed without merging{also}", below.number)
}

fn hand_back(domain: &dyn Runtime, item: &Due, reason: &str) -> Result<()> {
    let pr = &item.pr;
    let body = alondra_domain_model::merge_failed_text(pr.number, &pr_url(&pr.host, &pr.repository, pr.number), &pr.base, reason);
    submit_hand_back(domain, item, body, reason)
}

fn submit_hand_back(domain: &dyn Runtime, item: &Due, body: String, reason: &str) -> Result<()> {
    log!("handing {} back to its node: {reason}", item.pr.id);
    let pr = &item.pr;
    recorded(execute_system(domain, Command::SubmitFeedback {
        attachments: vec![], presentation_id: item.presentation.clone(),
        targets: vec![DeliveryTarget::PullRequest { pr_id: pr.id.clone(), head: item.head.clone() }],
        body, instruction: Instruction::Conflicts,
        merge_failure: Some(alondra_domain_model::MergeFailure { number: pr.number, reason: reason.trim().trim_end_matches('.').to_owned() }),
    })).map(|_| ())
}

const FIRST_BACKOFF: Duration = Duration::from_secs(5);
const LAST_BACKOFF: Duration = Duration::from_secs(5 * 60);

fn next_backoff(backoff: Duration) -> Duration {
    (backoff * 2).min(LAST_BACKOFF)
}

/// The merger, its calls to GitHub counted as its own.
pub async fn run(domain: Arc<dyn Runtime>, github: Arc<impl PrMerger>, merger: Merger) {
    counted_as(Origin::Merger, merge(domain, github, merger)).await
}

async fn merge(domain: Arc<dyn Runtime>, github: Arc<impl PrMerger>, mut merger: Merger) {
    let mut changed = domain.subscribe();
    let mut backoff = FIRST_BACKOFF;
    loop {
        let pause = match merger.merge_due(&*domain, &*github).await {
            Ok(waiting) => {
                backoff = FIRST_BACKOFF;
                waiting.then(|| merger.pause())
            }
            Err(error) => {
                log!("merging pull requests failed, trying again in {} s: {error:#}", backoff.as_secs());
                let pause = backoff;
                backoff = next_backoff(backoff);
                Some(pause)
            }
        };
        let woke = match pause {
            Some(pause) => tokio::select! {
                change = changed.changed() => change.is_ok(),
                () = clock::sleep(pause) => true,
            },
            None => changed.changed().await.is_ok(),
        };
        if !woke {
            return;
        }
    }
}

pub struct FakeGithub {
    pub statuses: std::sync::Mutex<BTreeMap<u64, Result<Status, GhFailure>>>,
    pub merges: std::sync::Mutex<BTreeMap<u64, Result<(), GhFailure>>>,
    /// PRs a successful merge puts in GitHub's merge queue instead of merging.
    pub queue: std::sync::Mutex<BTreeMap<u64, bool>>,
    pub merged: std::sync::Mutex<Vec<(u64, String, MergeMethod)>>,
    /// The head each merge request names, as GitHub's `--match-head-commit` receives it, whether or not it merged.
    pub merge_requests: std::sync::Mutex<Vec<(u64, String)>>,
    /// Runs when a merge is asked, before GitHub compares the head it names with the PR's: someone pushing then.
    pub before_merge: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>,
    pub reads: std::sync::atomic::AtomicUsize,
    /// How many times this GitHub answered again after a request it did not answer.
    pub answered_again: std::sync::atomic::AtomicU64,
    pub on_read: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// PRs the queue merges between Alondra's status read and its queue check.
    pub merged_by_queue: std::sync::Mutex<BTreeSet<u64>>,
    /// What GitHub answers to "is it a draft", per PR; unlisted PRs are not drafts.
    pub drafts: std::sync::Mutex<BTreeMap<u64, Result<bool, GhFailure>>>,
    pub readies: std::sync::Mutex<BTreeMap<u64, Result<(), GhFailure>>>,
    /// `ready` and `merge` calls, in the order they happened.
    pub calls: std::sync::Mutex<Vec<String>>,
    /// The checks each PR's base requires; unlisted PRs require none.
    pub required: std::sync::Mutex<BTreeMap<u64, Result<Vec<String>, GhFailure>>>,
    /// The required checks the signed-in account may bypass on each PR's base; unlisted PRs none.
    pub bypassable: std::sync::Mutex<BTreeMap<u64, Result<Vec<String>, GhFailure>>>,
    /// What GitHub says of merging each PR; unlisted PRs are mergeable.
    pub verdicts: std::sync::Mutex<BTreeMap<u64, Result<MergeVerdict, GhFailure>>>,
    pub on_verdict: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// What a failed merge leaves GitHub reporting of the PR's merge state.
    pub refused_as: std::sync::Mutex<BTreeMap<u64, MergeState>>,
    /// PRs GitHub merges although `gh pr merge` reports a failure.
    pub merged_anyway: std::sync::Mutex<BTreeSet<u64>>,
    /// PRs the signed-in account may not merge into.
    pub no_access: std::sync::Mutex<BTreeSet<u64>>,
    pub default_base: std::sync::Mutex<Result<String, GhFailure>>,
    pub retargets: std::sync::Mutex<Vec<(u64, String)>>,
    pub after_retarget: std::sync::Mutex<BTreeMap<u64, Status>>,
    pub on_draft: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>,
    pub on_default: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// What REST says of a PR while GraphQL is held; unlisted PRs cannot be read over REST.
    pub rest_statuses: std::sync::Mutex<BTreeMap<u64, Status>>,
    /// The PRs whose branch Alondra said it pushed.
    pub pushed: std::sync::Mutex<Vec<u64>>,
}

impl FakeGithub {
    pub fn new() -> Self {
        Self { statuses: Default::default(), merges: Default::default(), queue: Default::default(),
            merged: Default::default(), merge_requests: Default::default(), before_merge: Default::default(), reads: Default::default(), answered_again: Default::default(), on_read: Default::default(), merged_by_queue: Default::default(),
            drafts: Default::default(), readies: Default::default(), calls: Default::default(),
            required: Default::default(), bypassable: Default::default(), verdicts: Default::default(), on_verdict: Default::default(), refused_as: Default::default(), merged_anyway: Default::default(),
            no_access: Default::default(), default_base: std::sync::Mutex::new(Ok("main".into())),
            retargets: Default::default(), after_retarget: Default::default(), on_draft: Default::default(), on_default: Default::default(), rest_statuses: Default::default(), pushed: Default::default() }
    }
    pub fn open(&self, number: u64, head: &str, checks: Checks) {
        self.statuses.lock_or_recover("a test's fixture").insert(number, Ok(Status { state: PrState::Open, head: head.into(), head_ref: String::new(), base: "main".into(), base_head: Some("b".repeat(40)), checks,
            passed: BTreeSet::new(), merge_state: MergeState::Clean, review_required: false, identity: None }));
    }
    /// An open PR whose `mergeStateStatus` is BLOCKED.
    pub fn open_blocked(&self, number: u64, head: &str, checks: Checks) {
        self.open(number, head, checks);
        if let Some(Ok(status)) = self.statuses.lock_or_recover("a test's fixture").get_mut(&number) {
            status.merge_state = MergeState::Other;
        }
    }
}


/// The key the fake GitHub has for PR `number`: one per number, the same at every address.
pub fn fake_key(number: u64) -> ProviderPrKey {
    ProviderPrKey(number.to_string())
}

impl FakeGithub {
    /// What the fake GitHub answers a change for `expected` at PR `number`'s address: the change
    /// goes through only when that address has that pull request.
    fn mismatch(&self, number: u64, expected: &ProviderPrKey) -> Option<GhFailure> {
        let statuses = self.statuses.lock_or_recover("a test's fixture");
        let answered = statuses.get(&number).and_then(|status| status.as_ref().ok()).and_then(|status| status.identity.as_ref())
            .map_or_else(|| fake_key(number), |read| read.key.clone());
        (answered != *expected).then(|| GhFailure::IdentityMismatch(format!("PR {number} is {} here, not {}", answered.0, expected.0)))
    }

    fn fake_merge<'a>(&'a self, pr: &'a PullRequest, expected: &'a ProviderPrKey, head: &'a str, method: MergeMethod, call: String) -> Pending<'a, ()> {
        if let Some(mismatch) = self.mismatch(pr.number, expected) {
            return Box::pin(async move { Err(mismatch) });
        }
        self.merge_requests.lock_or_recover("a test's fixture").push((pr.number, head.to_owned()));
        if let Some(hook) = self.before_merge.lock_or_recover("a test's fixture").take() {
            hook();
        }
        let moved = self.statuses.lock_or_recover("a test's fixture").get(&pr.number).and_then(|status| status.as_ref().ok()).is_some_and(|status| status.head != head);
        let result = if moved {
            Err(GhFailure::Exit(Some(1), "Head branch was modified".into()))
        } else {
            self.merges.lock_or_recover("a test's fixture").get(&pr.number).cloned().unwrap_or(Ok(()))
        };
        self.calls.lock_or_recover("a test's fixture").push(call);
        if result.is_err()
            && let Some(merge_state) = self.refused_as.lock_or_recover("a test's fixture").get(&pr.number)
            && let Some(Ok(status)) = self.statuses.lock_or_recover("a test's fixture").get_mut(&pr.number)
        {
            status.merge_state = *merge_state;
        }
        if result.is_err()
            && self.merged_anyway.lock_or_recover("a test's fixture").contains(&pr.number)
            && let Some(Ok(status)) = self.statuses.lock_or_recover("a test's fixture").get_mut(&pr.number)
        {
            status.state = PrState::Merged;
        }
        if result.is_ok() {
            self.merged.lock_or_recover("a test's fixture").push((pr.number, head.to_owned(), method));
            if !self.queue.lock_or_recover("a test's fixture").contains_key(&pr.number)
                && let Some(Ok(status)) = self.statuses.lock_or_recover("a test's fixture").get_mut(&pr.number)
            {
                status.state = PrState::Merged;
            }
        }
        Box::pin(async move { result })
    }
}

impl PrMerger for FakeGithub {
    fn answered_again(&self, _: &PullRequest) -> u64 {
        self.answered_again.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn branch_pushed(&self, pr: &PullRequest) {
        self.pushed.lock_or_recover("a test's fixture").push(pr.number);
    }
    fn default_branch<'a>(&'a self, _pr: &'a PullRequest) -> Pending<'a, String> {
        let hook = self.on_default.lock_or_recover("a test's fixture").take();
        if let Some(hook) = hook { hook(); }
        let base = self.default_base.lock_or_recover("a test's fixture").clone();
        Box::pin(async move { base })
    }
    fn retarget<'a>(&'a self, pr: &'a PullRequest, expected: &'a ProviderPrKey, base: &'a str) -> Pending<'a, ()> {
        if let Some(mismatch) = self.mismatch(pr.number, expected) {
            return Box::pin(async move { Err(mismatch) });
        }
        self.retargets.lock_or_recover("a test's fixture").push((pr.number, base.to_owned()));
        self.calls.lock_or_recover("a test's fixture").push(format!("retarget {} {base}", pr.number));
        if let Some(Ok(status)) = self.statuses.lock_or_recover("a test's fixture").get_mut(&pr.number) {
            status.base = base.to_owned();
            if let Some(next) = self.after_retarget.lock_or_recover("a test's fixture").remove(&pr.number) { *status = next; }
        }
        Box::pin(async { Ok(()) })
    }
    fn status<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, Status> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if let Some(hook) = self.on_read.lock_or_recover("a test's fixture").take() {
            hook();
        }
        let status = self.statuses.lock_or_recover("a test's fixture").get(&pr.number).cloned().unwrap_or_else(|| Err(GhFailure::Exit(Some(1), "no such PR".into())))
            .map(|mut status| {
                status.identity.get_or_insert_with(|| crate::domain_github::ReadIdentity { key: fake_key(pr.number),
                    locator: alondra_domain_model::ProviderLocator(format!("PR_{}", pr.number)), repository: pr.repository.clone(), head_ref: status.head_ref.clone() });
                status
            });
        Box::pin(async move { status })
    }
    fn status_over_rest<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, Option<Status>> {
        let status = self.rest_statuses.lock_or_recover("a test's fixture").get(&pr.number).cloned().map(|mut status| {
            status.identity.get_or_insert_with(|| crate::domain_github::ReadIdentity { key: fake_key(pr.number),
                locator: alondra_domain_model::ProviderLocator(format!("PR_{}", pr.number)), repository: pr.repository.clone(), head_ref: status.head_ref.clone() });
            status
        });
        Box::pin(async move { Ok(status) })
    }
    fn merge_over_rest<'a>(&'a self, pr: &'a PullRequest, head: &'a str, method: MergeMethod) -> Pending<'a, Option<Result<(), GhFailure>>> {
        let mut rest = self.rest_statuses.lock_or_recover("a test's fixture");
        let merged = rest.get_mut(&pr.number).map(|status| {
            status.state = PrState::Merged;
            self.merged.lock_or_recover("a test's fixture").push((pr.number, head.to_owned(), method));
            self.calls.lock_or_recover("a test's fixture").push(format!("merge {} over REST", pr.number));
            Ok(())
        });
        Box::pin(async move { Ok(merged) })
    }
    fn merge<'a>(&'a self, pr: &'a PullRequest, expected: &'a ProviderPrKey, head: &'a str, method: MergeMethod) -> Pending<'a, ()> {
        self.fake_merge(pr, expected, head, method, format!("merge {}", pr.number))
    }
    fn merge_bypassing<'a>(&'a self, pr: &'a PullRequest, expected: &'a ProviderPrKey, head: &'a str, method: MergeMethod) -> Pending<'a, ()> {
        self.fake_merge(pr, expected, head, method, format!("merge {} --admin", pr.number))
    }
    fn bypassable_checks<'a>(&'a self, pr: &'a PullRequest, _base: &'a str) -> Pending<'a, Vec<String>> {
        self.calls.lock_or_recover("a test's fixture").push(format!("bypassable {}", pr.number));
        let bypassable = self.bypassable.lock_or_recover("a test's fixture").get(&pr.number).cloned().unwrap_or(Ok(vec![]));
        Box::pin(async move { bypassable })
    }
    fn is_draft<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, bool> {
        let hook = self.on_draft.lock_or_recover("a test's fixture").take();
        if let Some(hook) = hook { hook(); }
        let draft = self.drafts.lock_or_recover("a test's fixture").get(&pr.number).cloned().unwrap_or(Ok(false));
        Box::pin(async move { draft })
    }
    fn ready<'a>(&'a self, pr: &'a PullRequest, expected: &'a ProviderPrKey) -> Pending<'a, ()> {
        if let Some(mismatch) = self.mismatch(pr.number, expected) {
            return Box::pin(async move { Err(mismatch) });
        }
        self.calls.lock_or_recover("a test's fixture").push(format!("ready {}", pr.number));
        let result = self.readies.lock_or_recover("a test's fixture").get(&pr.number).cloned().unwrap_or(Ok(()));
        Box::pin(async move { result })
    }
    fn required_checks<'a>(&'a self, pr: &'a PullRequest, _base: &'a str) -> Pending<'a, Vec<String>> {
        self.calls.lock_or_recover("a test's fixture").push(format!("required {}", pr.number));
        let required = self.required.lock_or_recover("a test's fixture").get(&pr.number).cloned().unwrap_or(Ok(vec![]));
        Box::pin(async move { required })
    }
    fn verdict<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, MergeVerdict> {
        self.calls.lock_or_recover("a test's fixture").push(format!("verdict {}", pr.number));
        let hook = self.on_verdict.lock_or_recover("a test's fixture").take();
        if let Some(hook) = hook { hook(); }
        let verdict = self.verdicts.lock_or_recover("a test's fixture").get(&pr.number).cloned().unwrap_or(Ok(MergeVerdict::mergeable()));
        Box::pin(async move { verdict })
    }
    fn can_merge<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, bool> {
        let allowed = !self.no_access.lock_or_recover("a test's fixture").contains(&pr.number);
        Box::pin(async move { Ok(allowed) })
    }
    fn in_queue<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, bool> {
        if self.merged_by_queue.lock_or_recover("a test's fixture").contains(&pr.number)
            && let Some(Ok(status)) = self.statuses.lock_or_recover("a test's fixture").get_mut(&pr.number)
        {
            status.state = PrState::Merged;
            return Box::pin(async { Ok(false) });
        }
        let queued = self.queue.lock_or_recover("a test's fixture").get(&pr.number).copied().unwrap_or(false);
        Box::pin(async move { Ok(queued) })
    }
}

#[cfg(test)]
pub(crate) mod tests;
