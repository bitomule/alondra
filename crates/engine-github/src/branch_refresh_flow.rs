// implements: branch-update
//! Bringing a pull request up to date with its base (machine M-GH-14): one the user accepted just
//! before it merges, and a stacked one whose lower pull request merged, whose own commits are replayed
//! onto the default branch. The update is recorded before it is pushed, the reading of GitHub that
//! reports the pushed head carries the delivery and the authorization to merge to it, and what the new
//! head left expired is reported: tests the merge queue runs itself, before the update is pushed when
//! the user accepted it, and judgments that go back to the node. Whatever cannot be done leaves the pull request as it was and says which kind of obstacle it
//! met, for the caller to try again or hand back.
use crate::domain_github::execute_system;
use alondra_engine_ports::github::Status;
use crate::domain_store::StoreError;
use alondra_core::clock;
use alondra_domain_model::{BranchRefresh, BranchRefreshState, Command, DeliveryTarget, DomainState, Instruction, MergeFailure, PrId, PrState, PullRequest, UpdateObstacle, WorktreeEnd};
use crate::domain_github::pr_url;
use alondra_engine_ports::Runtime;
use alondra_engine_ports::domain_api::RemoteBranches;
use alondra_engine_ports::branch_refresh::{BranchRefresher, Outcome, Owed, Planned, Refresh, RefreshRequest};
use alondra_engine_ports::github::{MergeState, PrMerger};
use alondra_engine_ports::spec_reading::{of_own_repository, uses_probata, worktree_of_pr};
use alondra_engine_ports::spec_worktrees::{SpecWorktrees, repository};
use anyhow::Result;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// How long git may take to plan or to push one update.
pub const LIMIT: Duration = Duration::from_secs(300);

const NO_WORKTREE: UpdateObstacle = UpdateObstacle::NoWorktree { error: None };

/// Whether merging `pr` resolves its conflicts, all in derived files, told by planning what
/// `bring_up_to_date` would do, from the project's repository while the task's folder is released.
/// Nothing is pushed and nothing in the worktree or on the remote changes; `branches` is read only
/// for a task whose branch Alondra can update.
pub async fn conflicts_only_in_derived_files(domain: &dyn Runtime, pr: &PullRequest, branches: impl Future<Output = Option<RemoteBranches>>) -> bool {
    let state = domain.state();
    let Some(refresher) = domain.ports().branch_refresher() else { return false };
    let Some(port) = domain.ports().spec_worktrees() else { return false };
    let own = port.own(&state, &pr.task_id).filter(|own| of_own_repository(&*port, own, pr));
    let released = own.is_none();
    if released && !released_while_idle(&state, pr) {
        return false;
    }
    let folder = match own {
        Some(own) => Some(own),
        None => repository_to_read(domain, pr).await,
    };
    let Some(worktree) = folder else { return false };
    let Some(RemoteBranches { head: head_ref, default }) = branches.await.filter(|branches| !branches.head.is_empty()) else { return false };
    let plan = |merged_below: Vec<String>| {
        let refresher = refresher.clone();
        let request = RefreshRequest { worktree: worktree.clone(), released, base: default.clone(), head_ref: head_ref.clone(), head: pr.head.clone(), method: state.branch_update, merged_below, catches_up: false, replaced: None };
        async move { clock::timeout(LIMIT, clock::spawn_blocking(move || refresher.plan(&request))).await.ok().and_then(Result::ok) }
    };
    let below = state.merged_below(pr, &default);
    let replayed = if below.is_empty() { Some(Planned::NotStacked) } else { plan(below).await };
    let moves = pr.base != default && moves_onto(&state, pr, &default);
    let merging = PullRequest { base: if moves { default.clone() } else { pr.base.clone() }, ..pr.clone() };
    let planned = match replayed {
        Some(Planned::NotStacked) => match left_as_pushed(&state, &merging, &default) {
            Some(why) => {
                log!("{} conflicts with {} and is left to its node: {why}", pr.id, pr.base);
                return false;
            }
            None => plan(vec![]).await,
        },
        replayed => replayed,
    };
    let why = match planned {
        Some(Planned::Ready(_)) => return true,
        Some(Planned::UpToDate) if moves => return true,
        Some(Planned::NotDerived { conflicted }) => format!("in files that are not derived: {}", conflicted.join(", ")),
        Some(Planned::Unavailable(reason) | Planned::OwnWork(reason)) => format!("in files that could not be told: {reason}"),
        Some(Planned::UpToDate) => "yet its branch already holds it".into(),
        Some(Planned::NotStacked) => "yet its branch is not stacked on what merged".into(),
        None => "in files that could not be read in time".into(),
    };
    log!("{} conflicts with {} {why}", pr.id, pr.base);
    false
}

/// Whether merging `pr` first moves it onto `default`, where the pull request it is built on merged.
fn moves_onto(state: &DomainState, pr: &PullRequest, default: &str) -> bool {
    match state.tasks.get(&pr.task_id).and_then(|task| task.stack.as_ref()) {
        Some(stack) => state.merged_below(pr, default).contains(&stack.head),
        None => state.follows_the_merge_below(pr, &pr.base, default),
    }
}

/// Whether Alondra released the folder of the task of `pr`, and so makes it again to update the branch.
fn released_while_idle(state: &DomainState, pr: &PullRequest) -> bool {
    state.tasks.get(&pr.task_id).is_some_and(|task| task.worktrees.values().any(|worktree| worktree.end == Some(WorktreeEnd::ReleasedWhileIdle)))
}

/// Why merging `pr`, when its branch carries nothing that merged, leaves it as its node pushed it.
fn left_as_pushed(state: &DomainState, pr: &PullRequest, default: &str) -> Option<String> {
    let upstream_open = state.tasks.get(&pr.task_id).and_then(|task| task.stack.as_ref())
        .is_some_and(|stack| state.pull_requests.get(state.surviving_pr(&stack.pr_id)).is_none_or(|upstream| upstream.state != PrState::Merged));
    if upstream_open {
        return Some("the pull request is stacked on another".into());
    }
    (default != pr.base).then(|| format!("it targets {}, not the default branch {default}", pr.base))
}

/// Brings `pr` up to date, or finishes the update it already has, and says what its ledger lacks at
/// the head it ends at, or in its worktree while the update has tests to run before it is pushed.
/// `status` is what GitHub reported of it in this same round.
pub async fn bring_up_to_date(domain: &dyn Runtime, github: &impl PrMerger, pr: &PullRequest, status: &Status) -> Result<Outcome> {
    let Some(_claim) = domain.ports().branch_update_claims().claim(&pr.id) else { return Ok(Outcome::Pending) };
    if let Some(outcome) = finish_live(domain, github, pr, status, true).await? {
        return Ok(outcome);
    }
    let state = domain.state();
    let Some(pr) = state.pull_requests.get(&pr.id).filter(|pr| pr.state == PrState::Open) else { return Ok(Outcome::Pending) };
    let default = match github.default_branch(pr).await {
        Ok(default) => default,
        Err(reason) if reason.rate_limited() => return Ok(Outcome::Pending),
        Err(reason) => return Ok(Outcome::Unavailable(UpdateObstacle::BaseUnread { error: reason.to_string() })),
    };
    match restack(domain, github, pr, status, &default, true).await? {
        Restack::NotStacked => {}
        Restack::Done(outcome) => return Ok(outcome),
        Restack::Conflicts(files) => return Ok(Outcome::Conflicts(files)),
    }
    if let Some(why) = left_as_pushed(&state, pr, &default) {
        return Ok(Outcome::AsPushed(why));
    }
    match update(domain, github, pr, status, &default, vec![], true).await? {
        Restack::NotStacked => Ok(Outcome::Unavailable(said("the branch is not stacked"))),
        Restack::Done(outcome) => Ok(outcome),
        Restack::Conflicts(files) => Ok(Outcome::Conflicts(files)),
    }
}

/// Pushes the update of `pr` that is checked out in its worktree, whatever its tests still lack.
pub(crate) async fn push_unpushed(domain: &dyn Runtime, github: &impl PrMerger, pr: &PullRequest, status: &Status) -> Result<Outcome> {
    let Some(_claim) = domain.ports().branch_update_claims().claim(&pr.id) else { return Ok(Outcome::Pending) };
    Ok(finish_live(domain, github, pr, status, false).await?.unwrap_or(Outcome::Pending))
}

/// The head of the update of `pr` that GitHub does not report yet, if there is one.
pub(crate) fn unreported_head(state: &DomainState, pr: &PrId) -> Option<String> {
    state.live_refresh(pr).filter(|refresh| refresh.state == BranchRefreshState::Planned).map(|refresh| refresh.to_head.clone())
}

fn said(error: impl Into<String>) -> UpdateObstacle {
    UpdateObstacle::Said { error: error.into() }
}

/// What replaying a stacked pull request came to.
pub(crate) enum Restack {
    /// Nothing below it merged, or its branch carries nothing of what did.
    NotStacked,
    Done(Outcome),
    /// Files that are not derived conflict: nothing was changed.
    Conflicts(Vec<String>),
}

/// Once a pull request below `pr` merged into `default`, replays only the commits of `pr` onto it. An
/// update whose tests run before it is pushed is left to them when `accepted`, and pushed otherwise.
pub(crate) async fn restack_onto(domain: &dyn Runtime, github: &impl PrMerger, pr: &PullRequest, status: &Status, default: &str, accepted: bool) -> Result<Restack> {
    let Some(_claim) = domain.ports().branch_update_claims().claim(&pr.id) else { return Ok(Restack::Done(Outcome::Pending)) };
    if let Some(outcome) = finish_live(domain, github, pr, status, accepted).await? {
        return Ok(Restack::Done(outcome));
    }
    restack(domain, github, pr, status, default, false).await
}

async fn restack(domain: &dyn Runtime, github: &impl PrMerger, pr: &PullRequest, status: &Status, default: &str, tests_first: bool) -> Result<Restack> {
    let below = domain.state().merged_below(pr, default);
    if below.is_empty() {
        return Ok(Restack::NotStacked);
    }
    update(domain, github, pr, status, default, below, tests_first).await
}

/// The outcome of an update recorded and not yet settled, if there is one. One that was never pushed
/// goes on from the worktree it is checked out in, also after a restart, and is dropped otherwise.
async fn finish_live(domain: &dyn Runtime, github: &impl PrMerger, pr: &PullRequest, status: &Status, tests_first: bool) -> Result<Option<Outcome>> {
    let state = domain.state();
    let Some(refresh) = state.live_refresh(&pr.id).cloned() else { return Ok(None) };
    match refresh.state {
        BranchRefreshState::Planned if status.head == refresh.to_head && status.state == PrState::Open => {
            observe_status(domain, &pr.id, status)?;
            settle(domain, &pr.id).await.map(Some)
        }
        BranchRefreshState::Planned if status.state == PrState::Open && pushed(domain, pr, &status.head_ref, &refresh.to_head).await => {
            github.branch_pushed(pr);
            Ok(Some(Outcome::Pending))
        }
        BranchRefreshState::Planned => {
            if status.state == PrState::Open && status.head == refresh.from_head
                && let Some(at) = checked_out_at(domain, pr, &refresh.to_head).await
            {
                return finish_checked_out(domain, github, pr, &status.head_ref, &refresh, at, tests_first).await.map(Some);
            }
            recorded(execute_system(domain, Command::DropBranchRefresh { pr_id: pr.id.clone() }))?;
            Ok(None)
        }
        BranchRefreshState::Pushed => settle(domain, &pr.id).await.map(Some),
        BranchRefreshState::Settled | BranchRefreshState::Dropped => Ok(None),
    }
}

/// Whether the branch of `pr` is at `head` on the remote whatever GitHub reports of it, which takes a
/// moment to follow a push. A remote that does not answer is asked again: it may hold the update.
async fn pushed(domain: &dyn Runtime, pr: &PullRequest, head_ref: &str, head: &str) -> bool {
    let Some(refresher) = domain.ports().branch_refresher() else { return false };
    let Some(root) = repository_to_read(domain, pr).await else { return false };
    let head_ref = head_ref.to_owned();
    match clock::timeout(LIMIT, clock::spawn_blocking(move || refresher.remote_head(&root, &head_ref))).await {
        Ok(Ok(Ok(now))) => now.as_deref() == Some(head),
        Ok(Ok(Err(reason))) => {
            log!("cannot tell whether the update of {} was pushed: {reason}", pr.id);
            true
        }
        Ok(Err(_)) | Err(_) => true,
    }
}

/// Where the update of `pr` checked out at `head` and never pushed is: its worktree, made again when
/// Alondra released it, or its repository once that is gone. `None` when the worktree is at another
/// commit: the update was never checked out, or its node went on from it.
async fn checked_out_at(domain: &dyn Runtime, pr: &PullRequest, head: &str) -> Option<ReadAt> {
    let port = domain.ports().spec_worktrees()?;
    let mut folder = folder_of(domain, pr).await;
    if folder.is_none() {
        let _ = make_folder_again(domain, pr).await;
        folder = folder_of(domain, pr).await;
    }
    let Some(folder) = folder else {
        let root = repository(domain.ports(), &domain.state(), &pr.task_id)?;
        return of_own_repository(&*port, &root, pr).then_some(ReadAt::Repository(root));
    };
    let (at, wanted) = (folder.clone(), head.to_owned());
    let there = clock::spawn_blocking(move || port.head_commit(&at).is_ok_and(|now| now == wanted)).await.unwrap_or(false);
    there.then_some(ReadAt::Worktree(folder))
}

/// Pushes `refresh`, unless `tests_first` and its worktree lacks tests to run or results to share. When
/// the push fails, the worktree goes back to the head of the pull request.
async fn finish_checked_out<G: PrMerger + ?Sized>(domain: &dyn Runtime, github: &G, pr: &PullRequest, head_ref: &str, refresh: &BranchRefresh, at: ReadAt, tests_first: bool) -> Result<Outcome> {
    let Some(refresher) = domain.ports().branch_refresher() else { return Ok(Outcome::Pending) };
    let (root, in_worktree) = match at {
        ReadAt::Worktree(folder) => (folder, true),
        ReadAt::Repository(root) => (root, false),
    };
    if tests_first && in_worktree && let Some(owed) = tests_left(&refresher, &root, &refresh.to_head).await {
        return Ok(Outcome::Unpushed { head: refresh.to_head.clone(), owed });
    }
    let (head_ref, from, to) = (head_ref.to_owned(), refresh.from_head.clone(), refresh.to_head.clone());
    let push = move || {
        let pushed = refresher.push(&root, &head_ref, &from, &to);
        if pushed.is_err() && in_worktree && let Err(why) = refresher.follow(&root, &to, &from) {
            log!("the worktree at {to}, which was not pushed, stays there: {why}");
        }
        pushed
    };
    let pushed = clock::timeout(LIMIT, clock::spawn_blocking(push)).await.ok().and_then(Result::ok);
    after_the_push(domain, github, pr, &refresh.to_head, pushed).await
}

/// What the ledger lacks at `head`, checked out in `worktree`, when some of it is a test to run or a
/// result to share. What cannot be read is told once the update is pushed.
async fn tests_left(refresher: &Arc<dyn BranchRefresher>, worktree: &Path, head: &str) -> Option<Owed> {
    let (reader, worktree, head) = (refresher.clone(), worktree.to_owned(), head.to_owned());
    let read = clock::timeout(LIMIT, clock::spawn_blocking(move || reader.expired(&worktree, &head))).await;
    read.ok()?.ok()?.ok().filter(|owed| !owed.tests.is_empty() || !owed.unshared.is_empty())
}

async fn update<G: PrMerger + ?Sized>(domain: &dyn Runtime, github: &G, pr: &PullRequest, status: &Status, base: &str, merged_below: Vec<String>, tests_first: bool) -> Result<Restack> {
    let unavailable = |why: UpdateObstacle| Ok(Restack::Done(Outcome::Unavailable(why)));
    let (Some(refresher), Some(port)) = (domain.ports().branch_refresher(), domain.ports().spec_worktrees()) else {
        return Ok(Restack::Done(Outcome::AsPushed("Alondra has no way to update branches".into())));
    };
    let state = domain.state();
    let request = |worktree: PathBuf, released: bool| RefreshRequest { worktree, released, base: base.to_owned(), head_ref: status.head_ref.clone(), head: pr.head.clone(),
        method: state.branch_update, merged_below: merged_below.clone(), catches_up: false, replaced: None };
    let mut folder = folder_of(domain, pr).await;
    if folder.is_none() && status.merge_state != MergeState::Conflicting {
        let Some(root) = repository_to_read(domain, pr).await else { return unavailable(NO_WORKTREE) };
        if let Err(ended) = planned(domain, &refresher, pr, None, request(root, true)).await {
            return Ok(ended);
        }
    }
    if folder.is_none() {
        if let Err(error) = make_folder_again(domain, pr).await {
            return unavailable(UpdateObstacle::NoWorktree { error: Some(error) });
        }
        folder = folder_of(domain, pr).await;
    }
    let Some(folder) = folder else { return unavailable(NO_WORKTREE) };
    let replaced = replaced_by(&state, &pr.id, &pr.head);
    let request = RefreshRequest { catches_up: on_the_branch_of(&*port, &state, &folder, pr), replaced, ..request(folder.clone(), false) };
    let refresh = match planned(domain, &refresher, pr, Some(&folder), request.clone()).await {
        Ok(refresh) => refresh,
        Err(ended) => return Ok(ended),
    };
    publish_recorded(domain, github, pr, &refresher, request, refresh, tests_first).await.map(Restack::Done)
}

/// The update to push for `request`, or what `pr` came to when there is none.
async fn planned(domain: &dyn Runtime, refresher: &Arc<dyn BranchRefresher>, pr: &PullRequest, folder: Option<&Path>, request: RefreshRequest) -> std::result::Result<Refresh, Restack> {
    let planner = refresher.clone();
    Err(match clock::timeout(LIMIT, clock::spawn_blocking(move || planner.plan(&request))).await {
        Ok(Ok(Planned::Ready(refresh))) => return Ok(refresh),
        Ok(Ok(Planned::UpToDate)) => Restack::Done(up_to_date(domain, pr, folder).await),
        Ok(Ok(Planned::NotDerived { conflicted })) => Restack::Conflicts(conflicted),
        Ok(Ok(Planned::NotStacked)) => Restack::NotStacked,
        Ok(Ok(Planned::OwnWork(reason))) => Restack::Done(Outcome::OwnWork(reason)),
        Ok(Ok(Planned::Unavailable(reason))) => Restack::Done(Outcome::Unavailable(said(reason))),
        Ok(Err(_)) | Err(_) => Restack::Done(Outcome::Unavailable(UpdateObstacle::TooLong)),
    })
}

/// What the ledger lacks at the head of `pr`, which already holds its base. What the delivery left
/// read there stands for a ledger that cannot be read again, and needs no folder.
pub(crate) async fn up_to_date(domain: &dyn Runtime, pr: &PullRequest, folder: Option<&Path>) -> Outcome {
    let state = domain.state();
    let settled = || Outcome::Settled { head: pr.head.clone(), updated: false, owed: Default::default() };
    let known_whole = state.tasks.get(&pr.task_id).is_some_and(|task| task.validation.lacks_nothing_at(&pr.head));
    if known_whole && folder.is_none() {
        return settled();
    }
    match owed_at(domain, &state, &pr.id, &pr.head, updated_to(&state, pr)).await {
        Outcome::Settled { head, owed, .. } => Outcome::Settled { head, updated: false, owed },
        Outcome::Unavailable(_) | Outcome::Unreadable { .. } if known_whole => settled(),
        outcome => outcome,
    }
}

/// Whether the head `pr` is at is the one Alondra's own update left it at.
pub(crate) fn updated_to(state: &DomainState, pr: &PullRequest) -> bool {
    state.branch_refreshes.get(&pr.id).is_some_and(|refresh| refresh.state == BranchRefreshState::Settled && refresh.to_head == pr.head)
}

/// The commit other than `head` where Alondra's own update may have left the worktree of `pr`: the one
/// it replaced with `head`, or the one it checked out and never pushed.
fn replaced_by(state: &DomainState, pr: &PrId, head: &str) -> Option<String> {
    let refresh = state.branch_refreshes.get(pr)?;
    if refresh.to_head == head {
        return Some(refresh.from_head.clone());
    }
    matches!(refresh.state, BranchRefreshState::Planned | BranchRefreshState::Dropped).then(|| refresh.to_head.clone())
}

/// The worktree of the task of `pr` that has its branch or its commit, or the one `replaced_by` names,
/// or else the task's own of the same repository. `None` while Alondra has the one it
/// had released.
pub(crate) async fn folder_of(domain: &dyn Runtime, pr: &PullRequest) -> Option<PathBuf> {
    let (port, state, pr) = (domain.ports().spec_worktrees()?, domain.state(), pr.clone());
    clock::spawn_blocking(move || {
        let own = port.own(&state, &pr.task_id);
        let first = own.clone().or_else(|| port.all(&state, &pr.task_id).into_iter().next())?;
        let before = replaced_by(&state, &pr.id, &pr.head).map(|head| PullRequest { head, ..pr.clone() });
        worktree_of_pr(&*port, &state, &pr.task_id, &first, &pr)
            .or_else(|| worktree_of_pr(&*port, &state, &pr.task_id, &first, &before?))
            .or_else(|| own.filter(|own| !released_while_idle(&state, &pr) && of_own_repository(&*port, own, &pr)))
    }).await.ok().flatten()
}

/// The folder the commits of `pr` are read from: the main checkout of its repository, which stays when
/// a worktree of its task goes, or else the folder of its task when it is of that repository.
pub(crate) async fn repository_to_read(domain: &dyn Runtime, pr: &PullRequest) -> Option<PathBuf> {
    let (port, state) = (domain.ports().spec_worktrees()?, domain.state());
    if let Some(finder) = domain.ports().branch_refresher() {
        let (searched, wanted) = (state.clone(), pr.clone());
        let found = clock::spawn_blocking(move || finder.main_checkout_of(&searched, &wanted.task_id, &wanted.repository)).await.ok().flatten();
        if found.is_some() {
            return found;
        }
    }
    repository(domain.ports(), &state, &pr.task_id).filter(|root| of_own_repository(&*port, root, pr))
}

/// Whether what `folder` has checked out is the branch of `pr`: git says so, or its task has no other
/// open pull request in that repository.
fn on_the_branch_of(port: &dyn SpecWorktrees, state: &DomainState, folder: &Path, pr: &PullRequest) -> bool {
    pr.branch.is_some() && port.checked_out_branch(folder) == pr.branch
        || !state.pull_requests.values().any(|other| other.id != pr.id && other.task_id == pr.task_id && other.is_tracked() && other.state == PrState::Open && other.same_repository_as(pr))
}

/// Makes again the folder of the task of `pr` when Alondra released it, once a release under way ended.
pub(crate) async fn make_folder_again(domain: &dyn Runtime, pr: &PullRequest) -> std::result::Result<(), String> {
    let Some(worktrees) = domain.ports().port::<dyn alondra_engine_ports::task_worktrees::TaskWorktrees>() else { return Ok(()) };
    clock::real_time(worktrees.restore_idle(domain, &pr.task_id)).await.map(|_| ()).map_err(|error| {
        log!("the folder of {} was not made again to work on {}: {error:#}", pr.task_id, pr.id);
        format!("{error:#}")
    })
}

/// What the ledger still lacks at the head Alondra's own update left `pr` at, when the folder of its
/// task went before that was settled, as after a restart: for a project the queue does not serve, whose
/// pull requests are not updated only for being behind. `None` when there is no such head or folder
/// gone, when a reading of that head already says it lacks nothing, or when the pull request
/// conflicts, which needs another update first.
pub(crate) async fn left_by_the_update(domain: &dyn Runtime, pr: &PullRequest, status: &Status) -> Option<Outcome> {
    let state = domain.state();
    if !updated_to(&state, pr) || status.head != pr.head || status.merge_state == MergeState::Conflicting || domain.ports().spec_worktrees()?.own(&state, &pr.task_id).is_some() {
        return None;
    }
    if state.tasks.get(&pr.task_id).is_some_and(|task| task.validation.lacks_nothing_at(&pr.head)) {
        return None;
    }
    Some(match owed_at(domain, &state, &pr.id, &pr.head, true).await {
        Outcome::Settled { head, owed, .. } => Outcome::Settled { head, updated: !owed.is_empty(), owed },
        outcome => outcome,
    })
}

/// Records the update `from` the head `pr` is at `to` `refresh.new_head`, pushes it and, once GitHub
/// reports the pushed head, settles it. With `tests_first` it is checked out before it is pushed, and
/// waits there for the tests it left expired.
async fn publish_recorded<G: PrMerger + ?Sized>(domain: &dyn Runtime, github: &G, pr: &PullRequest, refresher: &Arc<dyn BranchRefresher>, request: RefreshRequest, refresh: Refresh, tests_first: bool) -> Result<Outcome> {
    if !recorded(execute_system(domain, Command::RecordBranchRefresh { pr_id: pr.id.clone(), from_head: pr.head.clone(), to_head: refresh.new_head.clone() }))? {
        return Ok(Outcome::Unavailable(said("the update could not be recorded")));
    }
    if tests_first && domain.ports().suite_runs().is_some() {
        let mover = refresher.clone();
        let moving = (request.clone(), refresh.clone());
        match clock::timeout(LIMIT, clock::spawn_blocking(move || mover.check_out(&moving.0, &moving.1))).await {
            Ok(Ok(Ok(()))) => {
                let update = BranchRefresh { pr_id: pr.id.clone(), from_head: pr.head.clone(), to_head: refresh.new_head, state: BranchRefreshState::Planned };
                return finish_checked_out(domain, github, pr, &request.head_ref, &update, ReadAt::Worktree(request.worktree), true).await;
            }
            Ok(Ok(Err(reason))) => log!("the update of {} is pushed without running its tests first: {reason}", pr.id),
            Ok(Err(_)) | Err(_) => return Ok(Outcome::Pending),
        }
    }
    let publisher = refresher.clone();
    let publishing = (request, refresh.clone());
    let published = clock::timeout(LIMIT, clock::spawn_blocking(move || publisher.publish(&publishing.0, &publishing.1))).await.ok().and_then(Result::ok);
    after_the_push(domain, github, pr, &refresh.new_head, published).await
}

/// What the push of the recorded update of `pr` to `head` came to: refused, it is dropped; `None` when
/// it did not end in time, and it may still be pushed.
async fn after_the_push<G: PrMerger + ?Sized>(domain: &dyn Runtime, github: &G, pr: &PullRequest, head: &str, pushed: Option<std::result::Result<(), String>>) -> Result<Outcome> {
    github.branch_pushed(pr);
    match pushed {
        Some(Ok(())) => {}
        Some(Err(reason)) => {
            recorded(execute_system(domain, Command::DropBranchRefresh { pr_id: pr.id.clone() }))?;
            return Ok(Outcome::Unavailable(said(reason)));
        }
        None => return Ok(Outcome::Pending),
    }
    match github.status(pr).await {
        Ok(now) if now.head == head && now.state == PrState::Open => {
            observe_status(domain, &pr.id, &now)?;
            settle(domain, &pr.id).await
        }
        _ => Ok(Outcome::Pending),
    }
}

async fn settle(domain: &dyn Runtime, pr_id: &PrId) -> Result<Outcome> {
    let state = domain.state();
    let Some(refresh) = state.branch_refreshes.get(pr_id).filter(|refresh| refresh.state == BranchRefreshState::Pushed).cloned() else {
        return Ok(Outcome::Pending);
    };
    let outcome = owed_at(domain, &state, pr_id, &refresh.to_head, true).await;
    recorded(execute_system(domain, Command::SettleBranchRefresh { pr_id: pr_id.clone() }))?;
    if matches!(&outcome, Outcome::Settled { owed, .. } if owed.is_empty()) {
        read_new_head(domain, pr_id).await;
    }
    Ok(outcome)
}

/// The delivery goes on at the new head only once Alondra has read it with the spec engine, as it
/// reads the head a node delivers.
pub(crate) async fn read_new_head(domain: &dyn Runtime, pr_id: &PrId) {
    let (Some(github), Some(port)) = (domain.ports().port::<alondra_engine_ports::github::GitHub>(), domain.ports().spec_worktrees()) else { return };
    let state = domain.state();
    let Some(pr) = state.pull_requests.get(pr_id) else { return };
    if state.tasks.get(&pr.task_id).is_none_or(|task| !task.validation.awaits_reading(&pr.head)) { return }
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

/// Where a commit is read: a worktree the task holds, which follows an update, or the repository
/// itself, which is never moved.
enum ReadAt {
    Worktree(PathBuf),
    Repository(PathBuf),
}

/// Where what the ledger lacks at `head` is read: the worktree of `pr`, or its repository
/// once that was released. Probata reads a commit only where it is checked out, which another
/// checkout of the repository never promises, so for its projects a released worktree is made again.
/// A commit git cannot read is left for the refresher to say why. `None` when nothing of the task is
/// on this Mac.
async fn readable_at(domain: &dyn Runtime, state: &DomainState, pr: &PullRequest, head: &str) -> std::result::Result<Option<ReadAt>, String> {
    let Some(port) = domain.ports().spec_worktrees() else { return Ok(None) };
    if let Some(folder) = folder_of(domain, pr).await {
        return Ok(Some(ReadAt::Worktree(folder)));
    }
    let Some(root) = repository_to_read(domain, pr).await.or_else(|| repository(domain.ports(), state, &pr.task_id)) else { return Ok(None) };
    let (reader, at, commit) = (port.clone(), root.clone(), head.to_owned());
    let read = clock::spawn_blocking(move || reader.commit(&at, &commit).map(|files| uses_probata(&*files)));
    match clock::timeout(LIMIT, read).await {
        Ok(Ok(Ok(false) | Err(_))) => return Ok(Some(ReadAt::Repository(root))),
        Ok(Ok(Ok(true))) => {}
        Ok(Err(_)) | Err(_) => return Err("it took too long".into()),
    }
    let made = make_folder_again(domain, pr).await;
    folder_of(domain, pr).await.map(|folder| Some(ReadAt::Worktree(folder))).ok_or_else(|| {
        let why = made.err().map(|error| format!(" ({error})")).unwrap_or_default();
        format!("the task has no worktree, so it could not run the tests either{why}")
    })
}

/// What the ledger lacks at `head`, read where `readable_at` says, once a worktree there follows the
/// update that made `head`. One that cannot be read is tried again for a branch Alondra did not touch,
/// and goes back to its node for one it updated.
async fn owed_at(domain: &dyn Runtime, state: &DomainState, pr_id: &PrId, head: &str, updated: bool) -> Outcome {
    let settled = |owed| Outcome::Settled { head: head.to_owned(), updated, owed };
    let unread = |reason: String| match updated {
        true => Outcome::Unreadable { head: head.to_owned(), what: format!("Alondra could not read which ledger entries expired there ({reason}).") },
        false => Outcome::Unavailable(UpdateObstacle::LedgerUnread { head: head.to_owned(), error: reason }),
    };
    let Some(refresher) = domain.ports().branch_refresher() else { return settled(Default::default()) };
    let Some(pr) = state.pull_requests.get(pr_id) else { return settled(Default::default()) };
    let read_at = match readable_at(domain, state, pr, head).await {
        Ok(Some(read_at)) => read_at,
        Ok(None) => return settled(Default::default()),
        Err(reason) => return unread(reason),
    };
    let reader: Arc<dyn BranchRefresher> = refresher;
    let (replaced, pr_id, commit) = (replaced_by(state, pr_id, head), pr_id.clone(), head.to_owned());
    let read = move || {
        let (worktree, stayed) = match read_at {
            ReadAt::Repository(root) => (root, None),
            ReadAt::Worktree(worktree) => {
                let stayed = replaced.and_then(|replaced| reader.follow(&worktree, &replaced, &commit).err());
                (worktree, stayed)
            }
        };
        if let Some(why) = &stayed {
            log!("the worktree of {pr_id} stays where it was, not at {commit}: {why}");
        }
        reader.expired(&worktree, &commit).map_err(|unread| stayed.map_or(unread, |why| why.to_string()))
    };
    match clock::timeout(LIMIT, clock::spawn_blocking(read)).await {
        Ok(Ok(Ok(owed))) => settled(owed),
        Ok(Ok(Err(reason))) => unread(reason),
        Ok(Err(_)) | Err(_) => unread("it took too long".into()),
    }
}

/// The delivery of `pr_id` goes back to its node, which finds no conflict but `what` to validate
/// again: Alondra carried the delivery to `head`, and that is the head it is handed back at.
pub fn hand_back_expired(domain: &dyn Runtime, pr_id: &PrId, head: &str, what: &str) -> Result<()> {
    hand_back_at(domain, pr_id, head, what, alondra_domain_model::refreshed_but_expired_text)
}

/// The delivery of `pr_id` goes back to its node because the tests Alondra ran after the update did
/// not pass: `what` says how they ended.
pub fn hand_back_tests(domain: &dyn Runtime, pr_id: &PrId, head: &str, what: &str) -> Result<()> {
    hand_back_at(domain, pr_id, head, what, |number, url, base, head, what, _| alondra_domain_model::refreshed_but_tests_failed_text(number, url, base, head, what))
}

fn hand_back_at(domain: &dyn Runtime, pr_id: &PrId, head: &str, what: &str, text: fn(u64, &str, &str, &str, &str, bool) -> String) -> Result<()> {
    let state = domain.state();
    let Some(pr) = state.pull_requests.get(pr_id) else { return Ok(()) };
    let task = state.tasks.get(&pr.task_id);
    let shared_ledger = task.is_some_and(|task| task.validation.by_probata());
    let Some(presentation) = task.and_then(|task| task.final_presentation.clone()) else {
        log!("{} was brought up to date, but its task has no delivery to hand back", pr.id);
        return Ok(());
    };
    let url = pr_url(&pr.host, &pr.repository, pr.number);
    let reason = alondra_domain_model::refreshed_but_expired_reason(&pr.base, what);
    log!("handing {} back to its node: {reason}", pr.id);
    recorded(execute_system(domain, Command::SubmitFeedback {
        attachments: vec![], presentation_id: presentation,
        targets: vec![DeliveryTarget::PullRequest { pr_id: pr.id.clone(), head: head.to_owned() }],
        body: text(pr.number, &url, &pr.base, head, what, shared_ledger), instruction: Instruction::Conflicts,
        merge_failure: Some(MergeFailure { number: pr.number, reason: reason.trim().trim_end_matches('.').to_owned() }),
    })).map(|_| ())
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
