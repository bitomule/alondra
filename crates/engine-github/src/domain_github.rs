// implements: github-reads
//! GitHub facts for domain v2 pull requests, read with `gh`. An observation records remote
//! reality; a merged PR settles the final delivery that presented it. Merging is
//! `domain_merges`'s, with the same `gh`.
use alondra_core::clock;
use alondra_engine_ports::Runtime;
#[cfg(test)]
use crate::domain_runtime::DomainRuntime;
use crate::domain_store::StoreError;
use alondra_domain_model::{
    Command, CommandEnvelope, DomainState, MergeAttemptState, OpenPrPending, OpenPrStatus, OpenedPr,
    clip, hosted_pr_id, CardSpec, ChecksRead, ChecksRun, MergeVerdict, PrChecks, PrId, PrMergeable, PrState, PullRequest, Scope, Task, TaskId, PROTOCOL_VERSION,
};
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use alondra_engine_ports::github::GitHub;
use alondra_engine_ports::github_limit::{Origin, counted_as, current_origin};
pub use alondra_engine_ports::github::{Closed, GhFailure, HttpAnswer, Located, Observed, PrFacts, PrObserver, ReadIdentity, pr_url};
use crate::pr_identity::{identify, read_start, relocate};

pub fn execute_system(domain: &dyn alondra_engine_ports::Runtime, command: Command) -> Result<(), StoreError> {
    alondra_engine_kernel_api::domain_runtime::RuntimeRecords::execute_system_command(domain, command)
}

/// The pull requests Alondra follows on GitHub: the registered, open ones of tasks still alive, and
/// those of ended tasks Alondra still owes a close or a delivery. One final observation records a
/// remote close or merge, then removes the PR from this set; a task that ended owing nothing is no
/// longer read, even while its PR stays open on GitHub.
pub fn watched(state: &DomainState) -> Vec<PullRequest> {
    alondra_engine_ports::github::followed(state)
}

/// What GitHub reported of each pull request read in one round.
type Reads = BTreeMap<PrId, Result<PrFacts, GhFailure>>;

/// Reads `prs` with one call per repository. A rate limit stops the round: GitHub would refuse the
/// rest too.
async fn read_together(observer: &(impl PrObserver + ?Sized), prs: &[PullRequest]) -> Result<Reads, GhFailure> {
    let mut repositories: BTreeMap<(&str, &str), Vec<&PullRequest>> = BTreeMap::new();
    for pr in prs {
        repositories.entry((pr.host.as_str(), pr.repository.as_str())).or_default().push(pr);
    }
    let mut reads = Reads::new();
    for ((host, repository), prs) in repositories {
        let numbers: Vec<u64> = prs.iter().map(|pr| pr.number).collect();
        match observer.observe_many(host, repository, &numbers).await {
            Ok(read) => {
                let mut read: BTreeMap<u64, Result<PrFacts, GhFailure>> = read.into_iter().collect();
                for pr in prs {
                    let facts = read.remove(&pr.number)
                        .unwrap_or_else(|| Err(GhFailure::Unreadable(format!("GitHub did not report {repository}#{}", pr.number))));
                    reads.insert(pr.id.clone(), facts);
                }
            }
            Err(limit) if limit.rate_limited() => return Err(limit),
            Err(failure) => reads.extend(prs.iter().map(|pr| (pr.id.clone(), Err(failure.clone())))),
        }
    }
    Ok(reads)
}

/// The round's read of `pr`, or a read of its own when the round did not read it.
async fn read_of(observer: &impl PrObserver, reads: &Reads, pr: &PullRequest) -> Result<PrFacts, GhFailure> {
    match reads.get(&pr.id) {
        Some(read) => read.clone(),
        None => observer.observe(&pr.host, &pr.repository, pr.number).await,
    }
}

/// What the watcher waits on: the open PRs and the ones a node was seen opening.
fn awaited(state: &DomainState) -> BTreeSet<PrId> {
    let opened = noted(state).map(|(_, pr)| hosted_pr_id(&pr.host, &pr.repository, pr.number));
    watched(state).into_iter().map(|pr| pr.id).chain(opened).chain(held_back(state).map(|pr| pr.id.clone())).collect()
}

/// The pull requests of the tasks that wait for GitHub to answer, whatever their state: a delivery
/// is judged on a closed one too, which nothing else reads.
fn held_back(state: &DomainState) -> impl Iterator<Item = &PullRequest> {
    state.tasks.values().filter(|task| task.github_wait.is_some()).flat_map(|task| state.task_prs(task))
}

/// GitHub answered for a pull request: the node of each task whose delivery its rate limit held
/// back before the read, as `waited` has it, is told to present again.
fn end_waits(domain: &dyn Runtime, waited: &DomainState) -> Result<()> {
    let waiting: Vec<TaskId> = waited.tasks.values().filter(|task| task.github_wait.is_some()).map(|task| task.id.clone()).collect();
    for task_id in waiting {
        match execute_system(domain, Command::EndGithubWait { task_id: task_id.clone() }) {
            Ok(()) => (),
            Err(StoreError::Domain(error)) => log!("{task_id} was not told that GitHub answers again: {error}"),
            Err(StoreError::Storage(error)) => return Err(error),
        }
    }
    Ok(())
}

fn reading_prs(state: &DomainState) -> BTreeSet<(TaskId, OpenedPr)> {
    noted(state).map(|(task, pr)| (task.clone(), pr.clone())).collect()
}

/// The PRs nodes were seen opening that Alondra still reads: those of tasks that have not ended,
/// and of ended tasks Alondra still owes a close or a delivery. A task that ended owing nothing is
/// no longer Alondra's business.
fn noted(state: &DomainState) -> impl Iterator<Item = (&TaskId, &OpenedPr)> {
    state.tasks.values().filter(|task| !task.state.terminal() || task.open_pr.is_some())
        .flat_map(|task| task.opened_prs.iter().map(move |pr| (&task.id, pr)))
}

/// Reads from GitHub each PR a node was seen opening that Alondra still reads, of `task` or of every
/// task, and makes it its task's. One GitHub cannot report stays noted: its delivery waits, and the
/// next round tries again.
pub async fn read_opened(domain: &dyn Runtime, observer: &impl PrObserver, task: Option<&TaskId>) -> Result<bool> {
    let state = domain.state();
    let mut answered = false;
    let opened: Vec<(TaskId, OpenedPr)> = noted(&state).filter(|(id, _)| task.is_none_or(|task| task == *id))
        .map(|(id, pr)| (id.clone(), pr.clone())).collect();
    for (task_id, pr) in opened {
        let started = read_start();
        let facts = match observer.observe(&pr.host, &pr.repository, pr.number).await {
            Ok(facts) if !facts.allowed_methods.is_empty() || state.task_prs(&state.tasks[&task_id])
                .any(|known| known.answers_to(&pr.host, &pr.repository, pr.number)) => facts,
            Ok(_) => {
                answered = true;
                log!("GitHub does not say how {}#{} merges yet: its task keeps waiting for it", pr.repository, pr.number);
                continue;
            }
            Err(reason) => {
                answered |= reason.not_found();
                log!("could not read {}#{}, which {task_id} opened: {reason}", pr.repository, pr.number);
                continue;
            }
        };
        answered = true;
        let answer = || Ok((facts.identity.as_ref(), facts.head.as_str()));
        if let Some(known) = known_by_key(&*domain.state(), &pr, facts.identity.as_ref()) {
            identify(domain, &known, &pr.repository, started, answer())?;
        }
        if let Some(known) = living_at(&*domain.state(), &pr)
            && identify(domain, &known, &pr.repository, started, answer())?.is_none()
            && living_at(&*domain.state(), &pr).is_some()
        {
            log!("{}#{} answered as another pull request than the one Alondra has there: its task keeps waiting for it", pr.repository, pr.number);
            continue;
        }
        match execute_system(domain, Command::RecordOpenedPr {
            task_id: task_id.clone(), host: pr.host.clone(), repository: pr.repository.clone(), number: pr.number, head: facts.head.clone(),
            base: facts.base.clone(), state: facts.state, merged_head: facts.merged_head.clone(), allowed_methods: facts.allowed_methods.clone(),
        }) {
            Ok(()) => (),
            Err(StoreError::Domain(error)) => {
                log!("the PR a node opened was refused: {error}");
                continue;
            }
            Err(StoreError::Storage(error)) => return Err(error),
        }
        if let Some(made) = living_at(&*domain.state(), &pr).filter(|made| made.task_id == task_id) {
            identify(domain, &made, &pr.repository, started, answer())?;
        }
    }
    Ok(answered)
}

/// The record Alondra keeps of the pull request that answered at `pr`'s address while it lives at
/// another one: the repository moved. A read through the new address moves the record there, so
/// the pull request is not recorded a second time.
fn known_by_key(state: &DomainState, pr: &OpenedPr, read: Option<&ReadIdentity>) -> Option<PullRequest> {
    let key = &read?.key;
    state.pull_requests.values().find(|known| known.is_tracked() && known.host == pr.host && known.identity.key() == Some(key)
        && !known.lives_at(&pr.host, &pr.repository, pr.number)).cloned()
}

/// The record Alondra keeps at `pr`'s address, unless nobody can tell which pull request it is.
fn living_at(state: &DomainState, pr: &OpenedPr) -> Option<PullRequest> {
    state.pull_requests.values().find(|known| known.is_tracked() && !known.identity.is_unresolvable()
        && known.lives_at(&pr.host, &pr.repository, pr.number)).cloned()
}

/// What a node's delivery is judged on, read when it presents: the open PR of each branch the task
/// works on (a final delivery only, for a PR no command showed), what the node was seen opening,
/// and where its registered PRs are now. A closed PR can have reopened; a merged PR cannot.
pub async fn catch_up_task(domain: &dyn Runtime, github: &GitHub, task_id: &TaskId, is_final: bool) -> Result<()> {
    catch_up_task_using(domain, github, &github.observer, task_id, is_final).await
}

/// Branches and the PRs the node opened are read from `github`; registered PRs use the caller's
/// source of current facts. A final delivery reads its registered PRs while GitHub is asked for the
/// PR of each branch, and again after them only when the task turned out to have opened another.
pub async fn catch_up_task_using(domain: &dyn alondra_engine_ports::Runtime, github: &GitHub, source: &(impl PrObserver + ?Sized), task_id: &TaskId, is_final: bool) -> Result<()> {
    let state = domain.state();
    let Some(task) = state.tasks.get(task_id) else { return Ok(()) };
    let mut read = Judged::default();
    if is_final {
        let registered = judged_prs(&state, task, is_final);
        let (branches, registered) = tokio::join!(branch_prs(github, task), read_judged(source, &registered));
        for (path, (host, repository, number)) in branches {
            match execute_system(domain, Command::NotePrOpened { task_id: task_id.clone(), host, repository, number }) {
                Ok(()) => (),
                Err(StoreError::Domain(error)) => log!("the open PR of {path} was refused: {error}"),
                Err(StoreError::Storage(error)) => return Err(error),
            }
        }
        read = registered;
    }
    if noted(&domain.state()).any(|(id, _)| id == task_id) {
        read_opened(domain, &github.observer, Some(task_id)).await?;
        read.clear();
    }
    let state = domain.state();
    let Some(task) = state.tasks.get(task_id) else { return Ok(()) };
    let prs = judged_prs(&state, task, is_final);
    if !is_final && prs.len() < 2 {
        return Ok(());
    }
    let unread: Vec<PullRequest> = prs.iter().filter(|pr| !read.contains_key(&pr.id)).cloned().collect();
    read.extend(read_judged(source, &unread).await);
    for pr in &prs {
        let Some((started, facts)) = read.remove(&pr.id) else { continue };
        match facts {
            Ok(facts) => {
                if let Some((pr, _)) = identify(domain, pr, &pr.repository, started, Ok((facts.identity.as_ref(), &facts.head)))? {
                    apply(domain, &*domain.state(), &pr, &facts)?;
                }
            }
            Err(reason) => {
                identify(domain, pr, &pr.repository, started, Err(&reason))?;
                if is_final && !reason.not_found() {
                    anyhow::bail!("Could not read {}#{} before the final delivery: {reason}", pr.repository, pr.number);
                }
            }
        }
    }
    Ok(())
}

/// The registered PRs a delivery of `task` is judged on: the open ones, and for a final delivery the
/// closed ones too.
fn judged_prs(state: &DomainState, task: &Task, is_final: bool) -> Vec<PullRequest> {
    state.task_prs(task).filter(|pr| pr.state == PrState::Open || (is_final && pr.state == PrState::Closed)).cloned().collect()
}

/// What GitHub reported of each PR a delivery is judged on, with when its read started.
type Judged = BTreeMap<PrId, (alondra_domain_model::Millis, Result<PrFacts, GhFailure>)>;

/// Reads `prs` with one call per repository; a rate limit leaves every one of them refused for it.
async fn read_judged(source: &(impl PrObserver + ?Sized), prs: &[PullRequest]) -> Judged {
    let started = read_start();
    match read_together(source, prs).await {
        Ok(reads) => reads.into_iter().map(|(id, facts)| (id, (started, facts))).collect(),
        Err(limit) => prs.iter().map(|pr| (pr.id.clone(), (started, Err(limit.clone())))).collect(),
    }
}

/// The open PR GitHub has for the branch of each worktree of `task`, asked for all of them at once.
async fn branch_prs(github: &GitHub, task: &Task) -> Vec<(String, (String, String, u64))> {
    let mut asked = tokio::task::JoinSet::new();
    for (index, (path, _)) in task.open_worktrees().enumerate() {
        let (reads, path) = (github.reads.clone(), path.to_owned());
        asked.spawn(counted_as(current_origin(), async move {
            let found = reads.branch_pr(std::path::Path::new(&path)).await;
            (index, path, found)
        }));
    }
    let mut found = BTreeMap::new();
    while let Some(answer) = asked.join_next().await {
        if let Ok((index, path, Some(pr))) = answer {
            found.insert(index, (path, pr));
        }
    }
    found.into_values().collect()
}

/// Bring the domain's view of each watched PR up to date with GitHub. A PR
/// GitHub cannot report is left as it was.
pub async fn reconcile(
    domain: &dyn Runtime, observer: &impl PrObserver, failures: &mut ObservationFailures,
) -> Result<()> {
    if observer.limited().is_some() {
        return Ok(());
    }
    let state = domain.state();
    let mut due: Vec<PullRequest> = watched(&state).into_iter()
        .filter(|pr| failures.gone_read_due(pr) || matches!(pending(&state, pr), Some(OpenPrPending::Deliver { .. })))
        .collect();
    let unread: Vec<PullRequest> = held_back(&state).filter(|pr| !due.iter().any(|read| read.id == pr.id)).cloned().collect();
    due.extend(unread);
    let started = read_start();
    let Ok(reads) = read_together(observer, &due).await else { return Ok(()) };
    read_held(domain, observer, &reads).await?;
    deliver_held(domain, observer, &reads).await?;
    let answered = read_opened(domain, observer, None).await?
        || reads.values().any(|read| read.as_ref().map_or_else(GhFailure::not_found, |_| true));
    if answered && observer.limited().is_none() {
        end_waits(domain, &state)?;
    }
    let state = domain.state();
    failures.forget_untracked(domain, &state);
    for pr in watched(&state) {
        let Some(read) = reads.get(&pr.id) else { continue };
        let facts = match read {
            Ok(facts) => facts.clone(),
            Err(reason) => {
                identify(domain, &pr, &pr.repository, started, Err(reason))?;
                if !reason.rate_limited() && !reason.not_found() && !matches!(reason, GhFailure::Postponed(_)) {
                    failures.failed(domain, &pr, &reason.to_string());
                }
                continue;
            }
        };
        failures.recovered(domain, &domain.state(), &pr);
        let Some((pr, key)) = identify(domain, &pr, &pr.repository, started, Ok((facts.identity.as_ref(), &facts.head)))? else {
            log!("{}#{} did not answer as the pull request Alondra has there: nothing of it is recorded or changed", pr.repository, pr.number);
            continue;
        };
        let state = domain.state();
        apply(domain, &state, &pr, &facts)?;
        settle(domain, &pr, &facts)?;
        note_checks(domain, observer, &pr.id, &facts).await?;
        if facts.state == PrState::Open
            && let Some(OpenPrPending::Close { comment }) = pending(&state, &pr)
            && failures.close_due(&pr.id)
        {
            match observer.close(&pr.host, &pr.repository, pr.number, &key, comment).await {
                Ok(()) => {
                    failures.closed(domain, &pr);
                    let closed = PrFacts { state: PrState::Closed, merged_head: None, ..facts.clone() };
                    apply(domain, &*domain.state(), &pr, &closed)?;
                }
                Err(reason) if reason.rate_limited() => {
                    log!("GitHub's rate limit holds closing {}#{} until GitHub lets calls through ({reason})", pr.repository, pr.number);
                    break;
                }
                Err(reason) => failures.close_failed(domain, &pr, &reason.to_string()),
            }
        }
    }
    relocate(domain, observer, &mut failures.2).await?;
    Ok(())
}

/// Tells the domain that the checks of `pr_id` run or ended, once each time that changes. The end of
/// checks with failures waits until GitHub says which ones the base requires: a rate limit leaves it
/// for the next round, and any other refusal leaves every failure as one that counts.
async fn note_checks(domain: &dyn Runtime, observer: &impl PrObserver, pr_id: &PrId, facts: &PrFacts) -> Result<()> {
    let state = domain.state();
    let Some(pr) = state.pull_requests.get(pr_id).filter(|pr| pr.state == PrState::Open && pr.head == facts.head) else { return Ok(()) };
    let known = state.pr_checks.get(pr_id).filter(|checks| checks.head == pr.head).map(|checks| &checks.run);
    let run = match &facts.checks_run {
        ChecksRead::Unreported if known.is_some() => return Ok(()),
        ChecksRead::Unreported | ChecksRead::Running => ChecksRun::Running,
        ChecksRead::Finished { failed } if known.is_some_and(|known| known.ended_with(failed)) => return Ok(()),
        ChecksRead::Finished { failed } => {
            let verdict = if failed.is_empty() { MergeVerdict::Unknown } else {
                match observer.verdict_of(pr).await {
                    Ok(verdict) => verdict,
                    Err(limit) if limit.rate_limited() => return Ok(()),
                    Err(reason) => {
                        log!("GitHub did not say which checks {}#{} needs: every failed one counts: {reason}", pr.repository, pr.number);
                        MergeVerdict::Unknown
                    }
                }
            };
            ChecksRun::finished(failed.clone(), &verdict)
        }
    };
    if known == Some(&run) {
        return Ok(());
    }
    match execute_system(domain, Command::ObservePrChecks { pr_id: pr_id.clone(), head: pr.head.clone(), run }) {
        Ok(()) => Ok(()),
        Err(StoreError::Domain(error)) => {
            log!("the checks of {}#{} were not recorded: {error}", pr.repository, pr.number);
            Ok(())
        }
        Err(StoreError::Storage(error)) => Err(error),
    }
}

/// What Alondra still does with `pr` because its task was closed while it was open.
fn pending<'a>(state: &'a DomainState, pr: &PullRequest) -> Option<&'a OpenPrPending> {
    alondra_engine_ports::github::owed(state, pr)
}

/// A delivery Alondra holds for a task in stages waits until Alondra has read the commits of its
/// pull requests with the spec engine: they are read here, and the delivery goes out once the
/// domain's guard of its validation admits it.
async fn read_held(domain: &dyn Runtime, observer: &impl PrObserver, reads: &Reads) -> Result<()> {
    let Some(port) = domain.ports().spec_worktrees() else { return Ok(()) };
    let state = domain.state();
    for task in state.tasks.values().filter(|task| matches!(task.open_pr, Some(OpenPrPending::Deliver { .. }))) {
        let mut tips = std::collections::BTreeMap::new();
        for pr in state.open_prs(task).filter(|pr| task.validation.awaits_reading(&pr.head)) {
            let Ok(facts) = read_of(observer, reads, pr).await else { continue };
            let (Some(tip), Ok(default_branch)) = (facts.base_head, observer.default_branch_of(&pr.host, &pr.repository).await) else { continue };
            tips.insert(pr.id.clone(), alondra_engine_ports::spec_reading::GitHubBase { branch: facts.base, tip, default_branch });
        }
        for reading in alondra_engine_ports::spec_reading::read_held(&*port, &state, &task.id, &tips) {
            let head = reading.commit.clone();
            if let Err(error) = execute_system(domain, Command::RecordCommitReading { task_id: task.id.clone(), reading }) {
                log!("the reading of {head} for {} was not kept: {error}", task.id);
            }
        }
    }
    Ok(())
}

/// A close an older build left waiting for GitHub reaches the user now: as GitHub reports the PR
/// when it answers, as Alondra last knew it when it does not.
async fn deliver_held(domain: &dyn Runtime, observer: &impl PrObserver, reads: &Reads) -> Result<()> {
    let state = domain.state();
    for pr in watched(&state).into_iter().filter(|pr| matches!(pending(&state, pr), Some(OpenPrPending::Deliver { .. }))) {
        let started = read_start();
        let read = read_of(observer, reads, &pr).await;
        if read.as_ref().is_err_and(GhFailure::rate_limited) {
            return Ok(());
        }
        let checked = match &read {
            Ok(facts) => identify(domain, &pr, &pr.repository, started, Ok((facts.identity.as_ref(), &facts.head)))?,
            Err(reason) => identify(domain, &pr, &pr.repository, started, Err(reason))?,
        };
        let status = match (read, checked) {
            (Ok(facts), Some((pr, _))) => {
                apply(domain, &*domain.state(), &pr, &facts)?;
                facts.status()
            }
            (Ok(_), None) => {
                log!("delivering the open PR {} as last known: its address answered as another pull request", pr.id);
                OpenPrStatus { state: pr.state, head: pr.head.clone(), base: pr.base.clone(), mergeable: PrMergeable::Computing, checks: PrChecks::None }
            }
            (Err(reason), _) => {
                log!("delivering the open PR {} as last known: GitHub did not report it: {reason}", pr.id);
                OpenPrStatus { state: pr.state, head: pr.head.clone(), base: pr.base.clone(), mergeable: PrMergeable::Computing, checks: PrChecks::None }
            }
        };
        settle_status(domain, &pr, status)?;
    }
    Ok(())
}

/// Hands what GitHub reported to the task closed while its PR was open, without waiting for its
/// checks: only the merge depends on them.
fn settle(domain: &dyn Runtime, pr: &PullRequest, facts: &PrFacts) -> Result<()> {
    settle_status(domain, pr, facts.status())
}

fn settle_status(domain: &dyn Runtime, pr: &PullRequest, status: OpenPrStatus) -> Result<()> {
    let state = domain.state();
    if !matches!(pending(&state, pr), Some(OpenPrPending::Deliver { .. })) {
        return Ok(());
    }
    match execute_system(domain, Command::SettleOpenPr { task_id: pr.task_id.clone(), status }) {
        Ok(()) => Ok(()),
        Err(StoreError::Domain(error)) => {
            log!("settling the open PR {} refused: {error}", pr.id);
            Ok(())
        }
        Err(StoreError::Storage(error)) => Err(error),
    }
}

fn pending_prs(state: &DomainState) -> BTreeSet<PrId> {
    watched(state).into_iter().filter(|pr| pending(state, pr).is_some()).map(|pr| pr.id).collect()
}

const OBSERVATION_FAILURES_BEFORE_PROBLEM: u32 = 5;
const CLOSE_FAILURES_BEFORE_PROBLEM: u32 = 5;
const CLOSE_WAIT_MAX_ROUNDS: u32 = 32;

/// Consecutive failed reads per PR. The log records each failure up to the
/// threshold; at the threshold the user gets one Problem and the log stops
/// repeating itself. Closes that GitHub refused count apart: each failure
/// doubles the rounds Alondra lets pass before it tries again.
#[derive(Default)]
pub struct ObservationFailures(BTreeMap<PrId, u32>, BTreeMap<PrId, CloseFailure>, BTreeMap<PrId, alondra_domain_model::Millis>, BTreeMap<PrId, clock::Instant>);

#[derive(Default)]
struct CloseFailure {
    count: u32,
    wait: u32,
}

impl ObservationFailures {
    /// The failed reads and the failed closes counted for `pr` in a row.
    #[cfg(test)]
    pub(crate) fn counted(&self, pr: &PrId) -> (u32, u32) {
        (self.0.get(pr).copied().unwrap_or(0), self.1.get(pr).map_or(0, |close| close.count))
    }

    /// A record that joined another or that the user removed is never read again: what its reads
    /// and closes failed is forgotten, with the problems they raised.
    fn forget_untracked(&mut self, domain: &dyn Runtime, state: &DomainState) {
        for pr in state.pull_requests.values().filter(|pr| !pr.is_tracked()) {
            self.recovered(domain, state, pr);
            self.closed(domain, pr);
        }
    }

    /// A record whose repository is gone is read again at most once per [`alondra_domain_model::STRIKE_GAP`]:
    /// every read of it costs several calls to GitHub, and a repository that comes back is found then.
    fn gone_read_due(&mut self, pr: &PullRequest) -> bool {
        let gone = matches!(pr.identity, alondra_domain_model::PrIdentity::Unresolvable { reason: alondra_domain_model::UnresolvableReason::Gone, .. });
        if !gone {
            self.3.remove(&pr.id);
            return true;
        }
        let now = alondra_core::clock::instant();
        let wait = std::time::Duration::from_millis(alondra_domain_model::STRIKE_GAP as u64);
        if self.3.get(&pr.id).is_some_and(|last| now < *last + wait) {
            return false;
        }
        self.3.insert(pr.id.clone(), now);
        true
    }

    /// GitHub reported `pr`: its card saying Alondra cannot read it closes, also one an earlier
    /// run of the daemon raised, whose failures this one never counted.
    fn recovered(&mut self, domain: &dyn Runtime, state: &DomainState, pr: &PullRequest) {
        self.0.remove(&pr.id);
        let card = alondra_domain_model::InteractionId::from(format!("problem-pr-unreadable-{}", pr.slug()));
        if state.interactions.get(&card).is_some_and(|open| state.open(open)) {
            let _ = domain.withdraw_problem(&card);
        }
    }

    fn close_due(&mut self, pr: &PrId) -> bool {
        match self.1.get_mut(pr) {
            Some(failure) if failure.wait > 0 => {
                failure.wait -= 1;
                false
            }
            _ => true,
        }
    }

    fn closed(&mut self, domain: &dyn Runtime, pr: &PullRequest) {
        if self.1.remove(&pr.id).is_some_and(|failure| failure.count >= CLOSE_FAILURES_BEFORE_PROBLEM) {
            let _ = domain.withdraw_problem(&format!("problem-pr-close-{}", pr.slug()).into());
        }
    }

    fn close_failed(&mut self, domain: &dyn Runtime, pr: &PullRequest, reason: &str) {
        let failure = self.1.entry(pr.id.clone()).or_default();
        failure.count += 1;
        failure.wait = (1 << (failure.count - 1).min(5)).min(CLOSE_WAIT_MAX_ROUNDS);
        let url = format!("{}/{}#{}", pr.host, pr.repository, pr.number);
        log!("Alondra could not close {url} on GitHub ({} in a row): {reason}", failure.count);
        if failure.count != CLOSE_FAILURES_BEFORE_PROBLEM {
            return;
        }
        let need = clip(&format!("Close PR {}#{} on GitHub", pr.repository, pr.number), CardSpec::NEED_MAX);
        let why = clip(&format!("Its task was cancelled and GitHub refused to close it {} times in a row: {reason}", failure.count), CardSpec::WHY_MAX);
        let diagnosis = format!(
            "The task of {url} was cancelled, so Alondra closes its PR, and GitHub refused it {} times in a row. Last error: {reason}. Alondra keeps trying, less and less often; closing the PR on GitHub yourself also ends this.",
            failure.count);
        let _ = domain.raise_problem(
            &format!("problem-pr-close-{}", pr.slug()), None,
            Some(&format!("pr-close:{}", pr.slug())),
            Scope::Task { task_id: pr.task_id.clone() },
            need, why, diagnosis, vec![],
        );
    }

    fn failed(&mut self, domain: &dyn Runtime, pr: &PullRequest, reason: &str) {
        let count = self.0.entry(pr.id.clone()).or_default();
        *count += 1;
        let url = format!("{}/{}#{}", pr.host, pr.repository, pr.number);
        if *count < OBSERVATION_FAILURES_BEFORE_PROBLEM {
            log!("GitHub could not report {url}: {reason}");
            return;
        }
        if *count > OBSERVATION_FAILURES_BEFORE_PROBLEM {
            return;
        }
        log!("GitHub could not report {url} {count} times in a row: {reason}; raising a Problem");
        let need = clip(&format!("Alondra cannot read PR {}#{} on GitHub", pr.repository, pr.number), CardSpec::NEED_MAX);
        let why = clip(&format!("{reason} (host \"{}\")", pr.host), CardSpec::WHY_MAX);
        let diagnosis = format!(
            "Alondra asked GitHub about {url} {count} times in a row and every read failed, so it cannot see new pushes, merges or closes of this PR. Last error: {reason}. If the host looks wrong, the node can register the same PR again with the right host."
        );
        let _ = domain.raise_problem(
            &format!("problem-pr-unreadable-{}", pr.slug()), None,
            Some(&format!("pr-unreadable:{}", pr.slug())),
            Scope::Task { task_id: pr.task_id.clone() },
            need, why, diagnosis, vec![],
        );
    }
}

/// Records what GitHub reported of one PR, outside the watcher's round.
pub fn observe(domain: &dyn alondra_engine_ports::Runtime, pr_id: &PrId, facts: &PrFacts) -> Result<()> {
    let state = domain.state();
    let Some(pr) = state.pull_requests.get(pr_id) else { return Ok(()) };
    apply(domain, &state, pr, facts)
}

fn apply(domain: &dyn Runtime, state: &DomainState, pr: &PullRequest, facts: &PrFacts) -> Result<()> {
    let unchanged = pr.head == facts.head && pr.base == facts.base
        && pr.state == facts.state && pr.merged_head == facts.merged_head;
    if !unchanged {
        match execute_system(domain, Command::ObservePrState {
            pr_id: pr.id.clone(), head: facts.head.clone(), base: facts.base.clone(),
            state: facts.state, merged_head: facts.merged_head.clone(),
        }) {
            Ok(()) => (),
            Err(StoreError::Domain(error)) => log!("PR observation for {} refused: {error}", pr.id),
            Err(StoreError::Storage(error)) => return Err(error),
        }
    }
    if !facts.allowed_methods.is_empty() && facts.allowed_methods != pr.allowed_methods {
        match execute_system(domain, Command::ObservePrMergeMethods {
            pr_id: pr.id.clone(), allowed_methods: facts.allowed_methods.clone(),
        }) {
            Ok(()) => (),
            Err(StoreError::Domain(error)) => log!("merge methods observation for {} refused: {error}", pr.id),
            Err(StoreError::Storage(error)) => return Err(error),
        }
    }
    // A claimed attempt cannot succeed any more once GitHub merged another
    // head, closed the PR or moved it to a newer head; a merge at the
    // authorized head is confirmed by the observation itself.
    for authorization in state.merge_authorizations.values().filter(|authorization| {
        authorization.pr_id == pr.id
            && matches!(authorization.attempt, MergeAttemptState::Claimed | MergeAttemptState::Uncertain)
    }) {
        let failed = match facts.state {
            PrState::Closed => true,
            PrState::Merged => facts.merged_head.as_deref() != Some(authorization.head.as_str()),
            PrState::Open => facts.head != authorization.head,
        };
        if failed {
            match execute_system(domain, Command::ObserveMergeAttempt {
                authorization_id: authorization.id.clone(), state: MergeAttemptState::Failed,
            }) {
                Ok(()) => (),
                Err(StoreError::Domain(error)) => log!("merge attempt observation for {} refused: {error}", authorization.id),
                Err(StoreError::Storage(error)) => return Err(error),
            }
        }
    }
    Ok(())
}

/// The PR watcher, its calls to GitHub counted as its own.
pub async fn run(domain: Arc<dyn Runtime>, observer: Arc<impl PrObserver>, poll: Duration) -> Result<()> {
    counted_as(Origin::Watcher, watch(domain, observer, poll)).await
}

async fn watch(domain: Arc<dyn Runtime>, observer: Arc<impl PrObserver>, poll: Duration) -> Result<()> {
    let mut changed = domain.subscribe();
    let mut failures = ObservationFailures::default();
    loop {
        let mut open = awaited(&*domain.state());
        if open.is_empty() {
            // No timer exists while there is no open PR. A registration wakes
            // this receiver because it commits a new domain revision.
            changed.changed().await?;
            continue;
        }
        let mut known = open;
        let mut known_pending = pending_prs(&*domain.state());
        reconcile(&*domain, &*observer, &mut failures).await?;
        let mut known_reading = reading_prs(&*domain.state());
        open = awaited(&*domain.state());
        if open.is_empty() {
            continue;
        }
        let mut interval = clock::interval(poll);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        interval.tick().await; // consume the immediate tick after the initial read
        loop {
            tokio::select! {
                change = changed.changed() => { change?; }
                _ = interval.tick() => { reconcile(&*domain, &*observer, &mut failures).await?; }
                () = until_github_answers(&*observer) => { reconcile(&*domain, &*observer, &mut failures).await?; }
            }
            open = awaited(&*domain.state());
            if open.is_empty() {
                break;
            }
            let current_pending = pending_prs(&*domain.state());
            let current_reading = reading_prs(&*domain.state());
            if !open.is_subset(&known) || !current_pending.is_subset(&known_pending) || !current_reading.is_subset(&known_reading) {
                // A node opened a PR, a new one was registered, or a task closed while its PR is open.
                reconcile(&*domain, &*observer, &mut failures).await?;
            }
            known = open.clone();
            known_reading = reading_prs(&*domain.state());
            known_pending = pending_prs(&*domain.state());
        }
    }
}

/// Ends when GitHub lets calls through again after a rate limit; never while none holds them.
async fn until_github_answers(observer: &impl PrObserver) {
    match observer.limited().and_then(|limit| limit.left()) {
        Some(left) => clock::sleep(left).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
/// GitHub from memory: the facts of each PR, the closes it took, the ones it was asked for, and
/// the error it refuses closes with, if any. A close it takes leaves the PR closed.
pub struct FakeObserver(
    pub std::sync::Mutex<std::collections::BTreeMap<u64, Result<PrFacts, GhFailure>>>,
    pub std::sync::Mutex<Vec<(u64, String)>>,
    pub std::sync::Mutex<Option<GhFailure>>,
    pub std::sync::atomic::AtomicUsize,
    /// What GitHub says keeps every pull request from merging.
    pub std::sync::Mutex<Result<MergeVerdict, GhFailure>>,
);
#[cfg(test)]
impl FakeObserver {
    pub fn new() -> Self {
        Self(Default::default(), Default::default(), Default::default(), Default::default(), std::sync::Mutex::new(Ok(MergeVerdict::Unknown)))
    }
    pub fn answer_verdict(&self, verdict: Result<MergeVerdict, GhFailure>) {
        *self.4.lock().unwrap() = verdict;
    }
    pub fn set(&self, number: u64, facts: Result<PrFacts, GhFailure>) {
        self.0.lock().unwrap().insert(number, facts);
    }
}
#[cfg(test)]
impl PrObserver for FakeObserver {
    /// A PR set without an identity answers as the fake GitHub's one pull request of that number,
    /// at whichever address it is asked.
    fn observe<'a>(&'a self, _: &'a str, repository: &'a str, number: u64) -> Observed<'a> {
        let facts = self.0.lock().unwrap().get(&number).cloned()
            .unwrap_or_else(|| Err("no such PR".into()))
            .map(|mut facts| {
                facts.identity.get_or_insert_with(|| fake_identity(repository, number));
                facts
            });
        Box::pin(async move { facts })
    }
    fn verdict_of<'a>(&'a self, _: &'a PullRequest) -> alondra_engine_ports::github::Pending<'a, MergeVerdict> {
        let verdict = self.4.lock().unwrap().clone();
        Box::pin(async move { verdict })
    }
    fn close<'a>(&'a self, _: &'a str, _: &'a str, number: u64, expected: &'a alondra_domain_model::ProviderPrKey, comment: &'a str) -> Closed<'a> {
        self.3.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let answered = self.0.lock().unwrap().get(&number).and_then(|facts| facts.as_ref().ok()).and_then(|facts| facts.identity.as_ref())
            .map_or_else(|| crate::domain_merges::fake_key(number), |read| read.key.clone());
        if answered != *expected {
            return Box::pin(async move { Err(GhFailure::IdentityMismatch(format!("PR {number} is {} here", answered.0))) });
        }
        let refused = self.2.lock().unwrap().clone();
        if refused.is_none() {
            self.1.lock().unwrap().push((number, comment.to_owned()));
            if let Some(Ok(facts)) = self.0.lock().unwrap().get_mut(&number) {
                facts.state = PrState::Closed;
            }
        }
        Box::pin(async move { refused.map_or(Ok(()), Err) })
    }
}

/// The fake GitHub's one pull request of `number`, read at `repository`.
#[cfg(test)]
pub fn fake_identity(repository: &str, number: u64) -> ReadIdentity {
    ReadIdentity { key: crate::domain_merges::fake_key(number), locator: alondra_domain_model::ProviderLocator(format!("PR_{number}")),
        repository: repository.to_owned(), head_ref: String::new() }
}

#[cfg(test)]
pub mod tests {
    #[cfg(test)]
    use alondra_store_sqlite::AsSqlite as _;
    use super::*;
    use alondra_domain_model::*;
    use std::collections::BTreeSet;

    pub struct Fixture(pub(crate) crate::test_support::Directory);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The task waits in Closing for its node; Alondra records it closed and the task is done.
    fn end_node(domain: &DomainRuntime) {
        assert_eq!(domain.state().unwrap().tasks[&"t".into()].state, TaskState::Closing);
        command(domain, Actor::System, "node-end", Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: None });
    }

    pub(crate) fn command(domain: &DomainRuntime, actor: Actor, id: &str, command: Command) {
        for (n, observation) in domain.state().unwrap().mergeable_observations(&command).into_iter().enumerate() {
            let seen = domain.state().unwrap();
            domain.execute(&Actor::System, &CommandEnvelope {
                protocol_version: PROTOCOL_VERSION, data_epoch: seen.data_epoch.clone(), command_id: format!("{}-merge-verdict-{n}", id).into(),
                expected_revision: seen.revision, command: observation,
            }, None, || Ok(())).unwrap();
        }
        let state = domain.state().unwrap();
        domain.execute(&actor, &CommandEnvelope {
            protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(),
            command_id: id.into(), expected_revision: state.revision, command,
        }, None, || Ok(())).unwrap();
    }

    #[cfg(test)]
    use alondra_github_gh::GhCli;

    #[cfg(test)]
    fn github(gh: GhCli) -> GitHub {
        GitHub::of(Arc::new(gh))
    }

    pub const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
    const OTHER: &str = "89abcdef0123456789abcdef0123456789abcdef";

    pub(crate) fn facts(head: &str, state: PrState) -> PrFacts {
        PrFacts { head: head.into(), base: "main".into(), base_head: None, checks_run: ChecksRead::Unreported, state,
            merged_head: (state == PrState::Merged).then(|| head.to_owned()), allowed_methods: vec![],
            mergeable: PrMergeable::Computing, checks: PrChecks::None, identity: None }
    }

    /// A Task with a registered PR, a presented final and the user's merge authorization.
    pub(crate) fn authorized(domain: &DomainRuntime) {
        command(domain, Actor::System, "agent", Command::RegisterAgent { agent_id: "a".into(), name: "A".into(), at: 0 });
        command(domain, Actor::User { user_id: "u".into() }, "request", Command::CreateRequest { request_id: "r".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false });
        command(domain, Actor::Orchestrator { generation: 0 }, "task", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "t".into(), request_id: "r".into(), title: "Task".into(), agent_id: Some("a".into()),
            review_prs: true, dependencies: BTreeSet::new(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
        });
        command(domain, Actor::Agent { agent_id: "a".into() }, "pr", Command::RegisterPr {
            task_id: "t".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "owner/repo".into(),
            number: 7, head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
        });
        verified(domain, 7);
        command(domain, Actor::Agent { agent_id: "a".into() }, "present", Command::PresentResult {
            checklist: Vec::new(),
            attachments: vec![], task_id: "t".into(), interaction_id: "d".into(), body: "Ready".into(),
            targets: vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: HEAD.into() }], is_final: true, nothing_to_review: false, card: alondra_domain_model::CardSpec::delivery("Review the result", &[], true),
        });
        command(domain, Actor::User { user_id: "u".into() }, "authorize", Command::AuthorizeMerge {
            authorization_id: "auth".into(), presentation_id: "d".into(), pr_id: "pr".into(),
            expected_head: HEAD.into(), method: MergeMethod::Squash, despite_pending_message: false,
        });
    }

    /// PR `number` of `owner/repo` as a first read of the fake GitHub leaves it: confirmed as the
    /// fake's pull request of that number.
    pub fn verified(domain: &DomainRuntime, number: u64) {
        let read = super::fake_identity("owner/repo", number);
        command(domain, Actor::System, &format!("verify-{number}"), Command::ObservePrAddress {
            pr_id: domain.state().unwrap().pull_requests.values().find(|pr| pr.number == number).unwrap().id.clone(),
            read: alondra_domain_model::PrRead::Address { repository: "owner/repo".into() }, read_started_at: crate::pr_identity::read_start(),
            verdict: alondra_domain_model::PrAddressVerdict::Confirmed { key: read.key, locator: read.locator, current_repository: read.repository, branch: None },
        });
    }

    pub fn presented(domain: &DomainRuntime, auto_merge: bool) {
        command(domain, Actor::System, "agent", Command::RegisterAgent { agent_id: "a".into(), name: "A".into(), at: 0 });
        command(domain, Actor::User { user_id: "u".into() }, "request", Command::CreateRequest { request_id: "r".into(), body: "Work".into(), auto_merge, maintenance: false, message: false });
        command(domain, Actor::Orchestrator { generation: 0 }, "task", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "t".into(), request_id: "r".into(), title: "Task".into(), agent_id: Some("a".into()),
            review_prs: true, dependencies: BTreeSet::new(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
        });
        let register = Command::RegisterPr {
            task_id: "t".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "owner/repo".into(),
            number: 7, head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
        };
        command(domain, Actor::Agent { agent_id: "a".into() }, "pr", register.clone());
        command(domain, Actor::Agent { agent_id: "a".into() }, "present", Command::PresentResult {
            checklist: Vec::new(),
            attachments: vec![], task_id: "t".into(), interaction_id: "d".into(), body: "Ready".into(),
            targets: vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: HEAD.into() }], is_final: true, nothing_to_review: false, card: alondra_domain_model::CardSpec::delivery("Review the result", &[], true),
        });
    }

    #[tokio::test]
    async fn reconcile_replaces_the_methods_the_node_declared_with_the_repository_settings() {
        let (_fixture, domain) = open("methods");
        presented(&domain, false);
        let observer = FakeObserver::new();
        let mut github = facts(HEAD, PrState::Open);
        github.allowed_methods = vec![MergeMethod::Squash, MergeMethod::Merge, MergeMethod::Rebase];
        observer.set(7, Ok(github));
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        assert_eq!(
            domain.state().unwrap().pull_requests[&"pr".into()].allowed_methods,
            vec![MergeMethod::Squash, MergeMethod::Merge, MergeMethod::Rebase],
        );
    }

    #[tokio::test]
    async fn reconcile_keeps_the_node_methods_when_github_does_not_report_any() {
        let (_fixture, domain) = open("methods-silent");
        presented(&domain, false);
        let observer = FakeObserver::new();
        observer.set(7, Ok(facts(HEAD, PrState::Open)));
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        assert_eq!(domain.state().unwrap().pull_requests[&"pr".into()].allowed_methods, vec![MergeMethod::Squash]);
    }

    fn opened(domain: &DomainRuntime) {
        command(domain, Actor::System, "opened", Command::NotePrOpened {
            task_id: "t".into(), host: "github.com".into(), repository: "owner/site".into(), number: 6,
        });
    }

    #[tokio::test]
    async fn a_pr_a_node_opened_becomes_its_tasks_with_what_github_reports() {
        let (_fixture, domain) = open("opened");
        authorized(&domain);
        opened(&domain);
        assert!(awaited(&domain.state().unwrap()).contains(&hosted_pr_id("github.com", "owner/site", 6)), "the watcher wakes for it");

        let observer = FakeObserver::new();
        observer.set(6, Err("gh: could not resolve host".into()));
        observer.set(7, Ok(facts(HEAD, PrState::Open)));
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        assert_eq!(domain.state().unwrap().tasks[&"t".into()].opened_prs.len(), 1, "one GitHub cannot report stays noted");

        let mut github = facts(HEAD, PrState::Open);
        observer.set(6, Ok(github.clone()));
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        assert_eq!(domain.state().unwrap().tasks[&"t".into()].opened_prs.len(), 1, "a PR nobody can merge yet stays noted");

        github.allowed_methods = vec![MergeMethod::Squash];
        observer.set(6, Ok(github));
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        let state = domain.state().unwrap();
        let task = &state.tasks[&"t".into()];
        assert!(task.opened_prs.is_empty());
        assert_eq!(state.task_prs(task).map(|pr| (pr.repository.as_str(), pr.number)).collect::<Vec<_>>(), [("owner/repo", 7), ("owner/site", 6)]);
    }

    #[tokio::test]
    async fn a_noted_pr_and_a_second_pr_survive_a_restart() {
        let (fixture, domain) = open("opened-restart");
        authorized(&domain);
        opened(&domain);
        drop(domain);
        let domain = crate::unwired(&fixture.0).unwrap();
        assert_eq!(domain.state().unwrap().tasks[&"t".into()].opened_prs.len(), 1, "the note outlives the daemon");

        let observer = FakeObserver::new();
        let mut github = facts(HEAD, PrState::Open);
        github.allowed_methods = vec![MergeMethod::Squash];
        observer.set(6, Ok(github.clone()));
        observer.set(7, Ok(github));
        read_opened(&domain, &observer, None).await.unwrap();
        drop(domain);
        let domain = crate::unwired(&fixture.0).unwrap();
        let state = domain.state().unwrap();
        let task = &state.tasks[&"t".into()];
        assert_eq!(task.later_prs, vec![hosted_pr_id("github.com", "owner/site", 6)]);
        assert!(task.opened_prs.is_empty());
    }

    #[tokio::test]
    async fn a_final_delivery_finds_the_open_pr_of_a_branch_no_command_showed() {
        let (fixture, domain) = open("branch-pr");
        authorized(&domain);
        let worktree = alondra_engine_doubles::worktrees::testing::task_worktree(&fixture.0.join("checkout"), "worktree");
        command(&domain, Actor::System, "worktree", Command::RecordTaskWorktree {
            task_id: "t".into(), path: worktree.display().to_string(), origin: alondra_domain_model::WorktreeOrigin::Entered, branch: None,
        });
        let program = fixture.0.join("gh");
        std::fs::write(&program, format!("#!/bin/sh\ncase \"$*\" in\n\
            *\"--json url,state\"*) printf '%s' '{{\"url\":\"https://github.com/owner/site/pull/6\",\"state\":\"OPEN\"}}' ;;\n\
            *graphql*) printf 'HTTP/2.0 200 OK\\r\\n\\r\\n%s' '{{\"data\":{{\"repository\":{{\"mergeCommitAllowed\":false,\"squashMergeAllowed\":true,\"rebaseMergeAllowed\":false,\"p6\":{{\"state\":\"OPEN\",\"headRefOid\":\"{HEAD}\",\"baseRefName\":\"main\"}},\"p7\":{{\"state\":\"OPEN\",\"headRefOid\":\"{HEAD}\",\"baseRefName\":\"main\"}}}}}}}}' ;;\n\
            *) echo 'unexpected gh call' >&2; exit 1 ;;\nesac\n")).unwrap();
        std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let gh = GhCli::at(program).without_limits();

        catch_up_task(&domain, &github(gh.clone()), &"t".into(), false).await.unwrap();
        assert_eq!(domain.state().unwrap().tasks[&"t".into()].later_prs.len(), 0, "only a final delivery looks at the branches");
        catch_up_task(&domain, &github(gh.clone()), &"t".into(), true).await.unwrap();
        assert_eq!(domain.state().unwrap().tasks[&"t".into()].later_prs, vec![hosted_pr_id("github.com", "owner/site", 6)]);
    }

    #[tokio::test]
    async fn a_final_delivery_rereads_even_its_only_registered_pr() {
        let (fixture, domain) = open("closed-before-result");
        authorized(&domain);
        let program = fixture.0.join("gh");
        std::fs::write(&program, format!("#!/bin/sh\nprintf 'HTTP/2.0 200 OK\\r\\n\\r\\n%s' '{{\"data\":{{\"repository\":{{\"squashMergeAllowed\":true,\"p7\":{{\"fullDatabaseId\":\"7\",\"id\":\"PR_7\",\"url\":\"https://github.com/owner/repo/pull/7\",\"headRefName\":\"work\",\"state\":\"CLOSED\",\"headRefOid\":\"{HEAD}\",\"baseRefName\":\"main\"}}}}}}}}'\n")).unwrap();
        std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        catch_up_task(&domain, &github(GhCli::at(program).without_limits()), &"t".into(), true).await.unwrap();
        assert_eq!(domain.state().unwrap().pull_requests[&"pr".into()].state, PrState::Closed);
        assert!(alondra_domain_model::ReadIndex::build(&domain.state().unwrap()).cards_of(&"d".into()).is_empty());
    }

    #[tokio::test]
    async fn a_final_delivery_rereads_even_its_only_registered_pr_after_it_reopens() {
        let (_fixture, domain) = open("reopened-before-result");
        registered(&domain);
        command(&domain, Actor::System, "closed", Command::ObservePrState {
            pr_id: "pr".into(), head: HEAD.into(), base: "main".into(), state: PrState::Closed, merged_head: None,
        });
        let source = FakeObserver::new();
        source.set(7, Ok(facts(HEAD, PrState::Open)));
        catch_up_task_using(&domain, &github(GhCli::new()), &source, &"t".into(), true).await.unwrap();
        assert_eq!(domain.state().unwrap().pull_requests[&"pr".into()].state, PrState::Open);
        command(&domain, Actor::Agent { agent_id: "a".into() }, "reopened-result", Command::PresentResult {
            checklist: vec![], attachments: vec![], task_id: "t".into(), interaction_id: "reopened-result".into(), body: "Ready".into(),
            targets: vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: HEAD.into() }], is_final: true, nothing_to_review: false,
            card: alondra_domain_model::CardSpec::delivery("Review the result", &[], true),
        });
        assert_eq!(alondra_domain_model::ReadIndex::build(&domain.state().unwrap()).cards_of(&"reopened-result".into()).len(), 1);
    }

    #[tokio::test]
    async fn a_final_delivery_cannot_use_cached_pr_facts_when_github_fails() {
        let (fixture, domain) = open("unread-before-result");
        authorized(&domain);
        let program = fixture.0.join("gh");
        std::fs::write(&program, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        assert!(catch_up_task(&domain, &github(GhCli::at(program).without_limits()), &"t".into(), true).await.is_err());
        assert_eq!(domain.state().unwrap().pull_requests[&"pr".into()].state, PrState::Open);
    }

    #[tokio::test]
    async fn a_close_command_rechecks_its_registered_pr_even_without_merge_methods() {
        let (_fixture, domain) = open("close-command");
        authorized(&domain);
        let before = reading_prs(&domain.state().unwrap());
        command(&domain, Actor::System, "changed", Command::NotePrChanges { task_id: "t".into() });
        assert_eq!(reading_prs(&domain.state().unwrap()).len(), 1);
        assert!(!reading_prs(&domain.state().unwrap()).is_subset(&before), "the watcher wakes even though the set of PR ids has not changed");
        let observer = FakeObserver::new();
        observer.set(7, Ok(facts(HEAD, PrState::Closed)));
        read_opened(&domain, &observer, Some(&"t".into())).await.unwrap();
        let state = domain.state().unwrap();
        assert_eq!(state.pull_requests[&"pr".into()].state, PrState::Closed);
        assert!(state.tasks[&"t".into()].opened_prs.is_empty());
    }

    #[tokio::test]
    async fn an_observed_merge_settles_the_delivery_with_or_without_auto_merge() {
        for auto_merge in [true, false] {
            let (_fixture, domain) = open("observed-merge");
            presented(&domain, auto_merge);
            let observer = FakeObserver::new();
            observer.set(7, Ok(facts(HEAD, PrState::Merged)));
            reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
            let state = domain.state().unwrap();
            assert_eq!(state.pull_requests[&"pr".into()].state, PrState::Merged);
            end_node(&domain);
            assert_eq!(domain.state().unwrap().tasks[&"t".into()].state, TaskState::Done, "auto_merge {auto_merge}");
        }
    }


    pub fn open(_tag: &str) -> (Fixture, DomainRuntime) {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir(&home).unwrap();
        let domain = crate::unwired(&home).unwrap();
        (Fixture(home), domain)
    }

    #[tokio::test]
    async fn only_open_registered_prs_are_polled() {
        for (tag, remote) in [("closed-pr", PrState::Closed), ("merged-pr", PrState::Merged)] {
            let (_fixture, domain) = open(tag);
            presented(&domain, false);
            assert_eq!(watched(&domain.state().unwrap()).len(), 1);
            let observer = FakeObserver::new();
            observer.set(7, Ok(facts(HEAD, remote)));
            reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
            assert!(watched(&domain.state().unwrap()).is_empty());
            observer.set(7, Err("should not be queried again".into()));
            let before = domain.state().unwrap().revision;
            reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
            assert_eq!(domain.state().unwrap().revision, before);
        }
    }

    #[tokio::test]
    async fn registration_wakes_an_idle_observer() {
        struct SignallingObserver(tokio::sync::mpsc::UnboundedSender<u64>);
        impl PrObserver for SignallingObserver {
            fn observe<'a>(&'a self, _: &'a str, _: &'a str, number: u64) -> Observed<'a> {
                let _ = self.0.send(number);
                Box::pin(async move { Ok(facts(HEAD, PrState::Open)) })
            }
        }

        let (_fixture, domain) = open("wake");
        let domain = Arc::new(domain);
        let (tx, mut calls) = tokio::sync::mpsc::unbounded_channel();
        let worker = tokio::spawn(run(domain.clone(), Arc::new(SignallingObserver(tx)), Duration::from_secs(60)));
        tokio::task::yield_now().await;
        assert!(calls.try_recv().is_err(), "an empty registry makes no GitHub call");
        presented(&domain, false);
        assert_eq!(clock::timeout(Duration::from_secs(1), calls.recv()).await.unwrap(), Some(7));
        worker.abort();
    }

    #[tokio::test]
    async fn registration_during_reconciliation_is_observed_without_waiting_for_the_interval() {
        struct BlockingObserver {
            calls: tokio::sync::mpsc::UnboundedSender<u64>,
            first_release: std::sync::Mutex<Option<tokio::sync::oneshot::Receiver<()>>>,
        }
        impl PrObserver for BlockingObserver {
            fn observe<'a>(&'a self, _: &'a str, _: &'a str, number: u64) -> Observed<'a> {
                let calls = self.calls.clone();
                let release = self.first_release.lock().unwrap().take();
                Box::pin(async move {
                    let _ = calls.send(number);
                    if let Some(release) = release {
                        release
                            .await
                            .map_err(|_| GhFailure::Unreadable("test released observer was dropped".to_owned()))?;
                    }
                    Ok(facts(HEAD, PrState::Open))
                })
            }
        }

        let (_fixture, domain) = open("registration-during-reconcile");
        presented(&domain, false);
        let domain = Arc::new(domain);
        let (calls_tx, mut calls) = tokio::sync::mpsc::unbounded_channel();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel();
        let observer = Arc::new(BlockingObserver {
            calls: calls_tx,
            first_release: std::sync::Mutex::new(Some(release_rx)),
        });
        let worker = tokio::spawn(run(domain.clone(), observer, Duration::from_secs(60)));

        assert_eq!(calls.recv().await, Some(7), "the initial PR observation is in flight");
        command(
            &domain,
            Actor::User { user_id: "u".into() },
            "request-2",
            Command::CreateRequest {
                request_id: "r-2".into(),
                body: "Second task".into(),
                auto_merge: false, maintenance: false, message: false,
            },
        );
        command(&domain, Actor::System, "agent-b", Command::RegisterAgent { agent_id: "b".into(), name: "Instance B".into(), at: 0 });
        command(
            &domain,
            Actor::Orchestrator { generation: 0 },
            "task-2",
            Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
                task_id: "t-2".into(),
                request_id: "r-2".into(),
                title: "Second task".into(),
                agent_id: Some("b".into()),
                review_prs: false,
                dependencies: BTreeSet::new(),
                stack: None,
                launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
            },
        );
        command(
            &domain,
            Actor::Agent { agent_id: "b".into() },
            "pr-2",
            Command::RegisterPr {
                task_id: "t-2".into(),
                pr_id: "pr-2".into(),
                host: "github.com".into(),
                repository: "owner/repo".into(),
                number: 8,
                head: HEAD.into(),
                base: "main".into(),
                allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
            },
        );

        release_tx.send(()).unwrap();
        clock::timeout(Duration::from_secs(2), async {
            while calls.recv().await != Some(8) {}
        })
        .await
        .expect("the newly registered PR is reconciled after the in-flight older snapshot");
        worker.abort();
        let _ = worker.await;
    }

    #[tokio::test]
    async fn reconcile_records_remote_reality_and_the_authorized_merge_completes_the_task() {
        let (_fixture, domain) = open("reconcile");
        authorized(&domain);
        let observer = FakeObserver::new();
        let before = domain.state().unwrap().revision;
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        assert_eq!(domain.state().unwrap().revision, before, "an unreported PR is left alone");
        observer.set(7, Ok(facts(HEAD, PrState::Open)));
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        let read = domain.state().unwrap().revision;
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        assert_eq!(domain.state().unwrap().revision, read, "unchanged facts write nothing");

        command(&domain, Actor::System, "claim", Command::ClaimMergeAuthorization {
            authorization_id: "auth".into(), remote_head: HEAD.into(), remote_base: "main".into(), base_verified: true,
        });
        observer.set(7, Ok(facts(HEAD, PrState::Merged)));
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        let state = domain.state().unwrap();
        let pr = &state.pull_requests[&"pr".into()];
        assert_eq!(pr.state, PrState::Merged);
        assert_eq!(pr.merged_head.as_deref(), Some(HEAD), "the merged head is the PR head, not a merge commit");
        assert_eq!(state.merge_authorizations[&"auth".into()].attempt, MergeAttemptState::Confirmed);
        end_node(&domain);
        assert_eq!(domain.state().unwrap().tasks[&"t".into()].state, TaskState::Done, "the merge of the authorized head completes the Task");
    }

    #[tokio::test]
    async fn a_claimed_attempt_fails_when_github_merged_another_head_or_closed_the_pr() {
        for (tag, remote) in [("other-head", facts(OTHER, PrState::Merged)), ("closed", facts(HEAD, PrState::Closed)),
            ("newer-head", facts(OTHER, PrState::Open))] {
            let (_fixture, domain) = open(tag);
            authorized(&domain);
            domain.store.lock().unwrap().sqlite_mut().claim_as_node("auth", "a");
            domain.reload();
            let observer = FakeObserver::new();
            observer.set(7, Ok(remote.clone()));
            reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
            let state = domain.state().unwrap();
            assert_eq!(state.pull_requests[&"pr".into()].state, remote.state, "{tag}");
            assert_eq!(state.merge_authorizations[&"auth".into()].attempt, MergeAttemptState::Failed, "{tag}");
            let task = &state.tasks[&"t".into()];
            assert_eq!(task.wrap_up.asked_at.is_some(), remote.state == PrState::Closed,
                "{tag}: only a close settles this delivery; another head never inherits acceptance");
            if remote.state != PrState::Closed {
                assert!(!state.finished(task), "{tag}");
                assert!(task.final_presentation.is_none(), "{tag}");
                assert!(state.interactions[&InteractionId::from("d")].withdrawn, "{tag}");
                assert!(!state.merge_authorizations[&AuthorizationId::from("auth")].valid, "{tag}");
            }
            if remote.state == PrState::Merged {
                assert_eq!(state.pull_requests[&PrId::from("pr")].merged_head.as_deref(), Some(OTHER));
            }
        }
    }

    /// PR #727: a node claimed the merge of its first delivery, then resolved conflicts and
    /// delivered a newer head; the claim left behind held every new merge back.
    #[tokio::test]
    async fn a_node_claim_of_a_superseded_delivery_is_reconciled_and_the_user_can_merge_again() {
        let (_fixture, domain) = open("superseded-claim");
        authorized(&domain);
        domain.store.lock().unwrap().sqlite_mut().claim_as_node("auth", "a");
        domain.reload();
        let observer = FakeObserver::new();
        observer.set(7, Ok(facts(OTHER, PrState::Open)));
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        assert_eq!(domain.state().unwrap().merge_authorizations[&"auth".into()].attempt, MergeAttemptState::Failed);
        command(&domain, Actor::Agent { agent_id: "a".into() }, "present-2", Command::PresentResult {
            checklist: Vec::new(),
            attachments: vec![], task_id: "t".into(), interaction_id: "d2".into(), body: "Conflicts resolved".into(),
            targets: vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: OTHER.into() }], is_final: true,
            nothing_to_review: false,
            card: alondra_domain_model::CardSpec::delivery("Review the result", &[], true),
        });
        command(&domain, Actor::System, "verdict-2", Command::ObserveMergeVerdict {
            pr_id: "pr".into(), head: OTHER.into(), verdict: alondra_domain_model::MergeVerdict::mergeable(),
        });
        let read = domain.read();
        let item = read.index().item(read.state(), &read.state().interactions[&"d2".into()]);
        let merge = item.available_actions.iter().find(|action| action.kind == "authorize_merge").unwrap();
        assert!(merge.enabled, "{merge:?}");
        command(&domain, Actor::User { user_id: "u".into() }, "authorize-2", Command::AuthorizeMerge {
            authorization_id: "auth-2".into(), presentation_id: "d2".into(), pr_id: "pr".into(),
            expected_head: OTHER.into(), method: MergeMethod::Squash, despite_pending_message: false,
        });
    }

    #[tokio::test]
    async fn a_pr_that_cannot_be_read_five_times_raises_one_problem_and_recovery_withdraws_it() {
        let (_fixture, domain) = open("unreadable");
        presented(&domain, false);
        let observer = FakeObserver::new();
        observer.set(7, Err("error connecting to github".into()));
        let mut failures = ObservationFailures::default();
        let problems = |domain: &DomainRuntime| domain.state().unwrap().interactions.values().cloned()
            .filter(|card| card.card.kind == alondra_domain_model::CardKind::Problem)
            .collect::<Vec<_>>();
        for _ in 0..4 {
            reconcile(&domain, &observer, &mut failures).await.unwrap();
        }
        assert!(problems(&domain).is_empty(), "a few failures are a flaky network");
        for _ in 0..3 {
            reconcile(&domain, &observer, &mut failures).await.unwrap();
        }
        let raised = problems(&domain);
        assert_eq!(raised.len(), 1, "one Problem however long it keeps failing");
        assert_eq!(raised[0].scope, Scope::Task { task_id: "t".into() });
        assert!(raised[0].body.contains("error connecting to github") && raised[0].body.contains("github.com/owner/repo#7"));
        observer.set(7, Ok(facts(HEAD, PrState::Open)));
        reconcile(&domain, &observer, &mut failures).await.unwrap();
        assert!(problems(&domain).iter().all(|card| card.withdrawn), "reading works again");
    }

    /// The task `t` of PR #7, registered and never presented.
    pub(crate) fn registered(domain: &DomainRuntime) {
        command(domain, Actor::System, "agent", Command::RegisterAgent { agent_id: "a".into(), name: "A".into(), at: 0 });
        command(domain, Actor::User { user_id: "u".into() }, "request", Command::CreateRequest { request_id: "r".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false });
        command(domain, Actor::Orchestrator { generation: 0 }, "task", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "t".into(), request_id: "r".into(), title: "Task".into(), agent_id: Some("a".into()),
            review_prs: true, dependencies: BTreeSet::new(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
        });
        command(domain, Actor::Agent { agent_id: "a".into() }, "pr", Command::RegisterPr {
            task_id: "t".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "owner/repo".into(),
            number: 7, head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
        });
    }

    /// Task `t` with its PR open, closed by the orchestrator under a build that left the close
    /// waiting for GitHub to deliver the PR.
    fn held_by_an_older_build(fixture: &Fixture) -> DomainRuntime {
        let domain = crate::unwired(&fixture.0).unwrap();
        registered(&domain);
        drop(domain);
        let held = serde_json::to_string(&OpenPrPending::Deliver { result: None, unvalidated: false }).unwrap();
        rusqlite::Connection::open(crate::domain_store::active_path(&fixture.0)).unwrap()
            .execute("INSERT INTO task_open_prs(task_id,pending) VALUES('t',?1)", [held]).unwrap();
        let domain = crate::unwired(&fixture.0).unwrap();
        assert_eq!(domain.state().unwrap().tasks[&"t".into()].open_pr, Some(OpenPrPending::Deliver { result: None, unvalidated: false }));
        domain
    }

    #[tokio::test]
    async fn the_orchestrators_cancel_of_a_task_with_its_pr_open_closes_it_without_delivering_it() {
        let (_fixture, domain) = open("open-pr-cancel-now");
        registered(&domain);
        command(&domain, Actor::Orchestrator { generation: 0 }, "cancel", Command::CancelTask { task_id: "t".into(), reason: None });
        let state = domain.state().unwrap();
        let t = &state.tasks[&"t".into()];
        assert_eq!((t.state, t.open_pr.clone()), (TaskState::Closing, Some(OpenPrPending::Close { comment: "Cancelled in Alondra: Task".into() })),
            "cancelled in the same command, with its PR to close on GitHub");
        assert!(t.final_presentation.is_none(), "nothing is delivered");
    }

    #[tokio::test]
    async fn a_close_an_older_build_held_for_github_is_delivered_as_last_known_when_github_does_not_answer() {
        let (fixture, domain) = open("open-pr-held-unread");
        drop(domain);
        let domain = held_by_an_older_build(&fixture);
        let observer = FakeObserver::new();
        observer.set(7, Err("error connecting to github".into()));
        let _ = reconcile(&domain, &observer, &mut ObservationFailures::default()).await;
        let state = domain.state().unwrap();
        let t = &state.tasks[&"t".into()];
        assert_eq!((t.state, t.open_pr.clone()), (TaskState::ForYourReview, None), "an unreadable GitHub holds nothing");
        let card = alondra_domain_model::open_pr_delivery::OpenPrDelivery::from_body(&state.interactions[t.final_presentation.as_ref().unwrap()].body).unwrap();
        assert_eq!(card.readiness, alondra_domain_model::open_pr_delivery::PrReadiness::Unconfirmed);
    }

    /// A worktree that only says it exists: a reading that went further would reach a method that panics.
    struct OnlyAWorktree;
    impl alondra_engine_ports::spec_worktrees::SpecWorktrees for OnlyAWorktree {
        fn own(&self, _: &DomainState, _: &TaskId) -> Option<std::path::PathBuf> { Some("/worktree".into()) }
        fn repository(&self, _: &DomainState, _: &TaskId) -> Option<std::path::PathBuf> { unimplemented!() }
        fn all(&self, _: &DomainState, _: &TaskId) -> Vec<std::path::PathBuf> { unimplemented!() }
        fn head(&self, _: &std::path::Path) -> Result<alondra_engine_ports::spec_worktrees::SpecSource, String> { unimplemented!() }
        fn base(&self, _: &std::path::Path) -> Result<alondra_engine_ports::spec_worktrees::SpecSource, String> { unimplemented!() }
        fn head_commit(&self, _: &std::path::Path) -> Result<String, String> { unimplemented!() }
        fn commit(&self, _: &std::path::Path, _: &str) -> Result<alondra_engine_ports::spec_worktrees::SpecSource, String> { unimplemented!() }
        fn base_commit(&self, _: &std::path::Path, _: &str) -> Result<String, String> { unimplemented!() }
        fn merge_base(&self, _: &std::path::Path, _: &str, _: &str) -> Result<String, String> { unimplemented!() }
        fn changed(&self, _: &std::path::Path, _: &str, _: &str) -> Result<Vec<String>, String> { unimplemented!() }
        fn uncommitted(&self, _: &std::path::Path) -> Result<Vec<String>, String> { unimplemented!() }
        fn settings(&self, _: &std::path::Path) -> Result<Option<Vec<u8>>, String> { unimplemented!() }
        fn file(&self, _: &std::path::Path, _: &str, _: usize) -> Result<Vec<u8>, String> { unimplemented!() }
        fn write(&self, _: &std::path::Path, _: &alondra_engine_ports::spec_worktrees::FileBytes) -> Result<std::collections::BTreeMap<String, String>, String> { unimplemented!() }
    }

    #[tokio::test]
    async fn a_held_delivery_whose_pull_request_github_cannot_report_records_no_reading_to_retry_later() {
        let (fixture, domain) = open("held-read-github-down");
        drop(domain);
        let domain = held_by_an_older_build(&fixture);
        domain.ports().provide::<dyn alondra_engine_ports::spec_worktrees::SpecWorktrees>(Arc::new(OnlyAWorktree));
        let no_base_commit = PrFacts { base_head: None, ..facts(HEAD, PrState::Open) };
        let observer = FakeObserver::new();
        for answer in [Err("API rate limit already exceeded".into()), Ok(no_base_commit)] {
            observer.set(7, answer);
            read_held(&domain, &observer, &Reads::new()).await.unwrap();
            assert!(domain.state().unwrap().tasks[&"t".into()].validation.readings.is_empty(), "a read GitHub failed is not a reading of the commit");
        }
    }

    #[tokio::test]
    async fn the_open_pr_of_a_task_the_orchestrator_cancelled_reaches_the_user_without_waiting_for_its_checks() {
        let (fixture, domain) = open("open-pr-deliver");
        drop(domain);
        let domain = held_by_an_older_build(&fixture);
        let observer = FakeObserver::new();
        let mut github = facts(HEAD, PrState::Open);
        github.checks = PrChecks::Pending { names: vec!["lint".into()] };
        github.mergeable = PrMergeable::Clean;
        observer.set(7, Ok(github));
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        let state = domain.state().unwrap();
        let t = &state.tasks[&"t".into()];
        assert_eq!((t.state, t.open_pr.clone()), (TaskState::ForYourReview, None), "the first read delivers it");
        let card = alondra_domain_model::open_pr_delivery::OpenPrDelivery::from_body(&state.interactions[t.final_presentation.as_ref().unwrap()].body).unwrap();
        assert_eq!(card.readiness, alondra_domain_model::open_pr_delivery::PrReadiness::ChecksRunning { names: vec!["lint".into()] });
        assert!(card.text(alondra_view_model::Lang::En).1.contains("lint"));
        assert!(observer.1.lock().unwrap().is_empty(), "Alondra closes no PR it delivers");
    }

    #[tokio::test]
    async fn the_open_pr_of_a_task_with_failing_checks_reaches_the_user_saying_which() {
        let (fixture, domain) = open("open-pr-failed");
        drop(domain);
        let domain = held_by_an_older_build(&fixture);
        let observer = FakeObserver::new();
        let mut github = facts(HEAD, PrState::Open);
        github.checks = PrChecks::Failed { names: vec!["test".into()] };
        github.mergeable = PrMergeable::Clean;
        observer.set(7, Ok(github));
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        let state = domain.state().unwrap();
        let t = &state.tasks[&"t".into()];
        let card = alondra_domain_model::open_pr_delivery::OpenPrDelivery::from_body(&state.interactions[t.final_presentation.as_ref().unwrap()].body).unwrap();
        assert_eq!(card.readiness, alondra_domain_model::open_pr_delivery::PrReadiness::ChecksFailed { names: vec!["test".into()] });
    }

    #[tokio::test]
    async fn the_users_cancel_closes_the_pr_on_github_with_the_reason() {
        let (_fixture, domain) = open("open-pr-close");
        registered(&domain);
        command(&domain, Actor::User { user_id: "u".into() }, "cancel", Command::CancelTask { task_id: "t".into(), reason: None });
        let observer = FakeObserver::new();
        observer.set(7, Ok(facts(HEAD, PrState::Open)));
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        assert_eq!(*observer.1.lock().unwrap(), vec![(7, "Cancelled in Alondra: Task".to_owned())]);
        let state = domain.state().unwrap();
        assert_eq!((state.pull_requests[&"pr".into()].state, state.tasks[&"t".into()].open_pr.clone()), (PrState::Closed, None));
    }

    #[tokio::test]
    async fn a_pr_already_closed_on_github_is_not_closed_again() {
        let (_fixture, domain) = open("open-pr-closed-already");
        registered(&domain);
        command(&domain, Actor::User { user_id: "u".into() }, "cancel", Command::CancelTask { task_id: "t".into(), reason: None });
        let observer = FakeObserver::new();
        observer.set(7, Ok(facts(HEAD, PrState::Closed)));
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        assert_eq!(observer.3.load(std::sync::atomic::Ordering::Relaxed), 0, "nothing to close");
        assert_eq!(domain.state().unwrap().tasks[&"t".into()].open_pr, None);
    }

    #[tokio::test]
    async fn a_close_github_keeps_refusing_is_tried_less_and_less_often_and_the_fifth_raises_one_problem() {
        let (_fixture, domain) = open("open-pr-close-refused");
        registered(&domain);
        command(&domain, Actor::User { user_id: "u".into() }, "cancel", Command::CancelTask { task_id: "t".into(), reason: None });
        let observer = FakeObserver::new();
        observer.set(7, Ok(facts(HEAD, PrState::Open)));
        *observer.2.lock().unwrap() = Some("HTTP 502".into());
        let mut failures = ObservationFailures::default();
        let problems = |domain: &DomainRuntime| domain.state().unwrap().interactions.values()
            .filter(|card| card.id.0.starts_with("problem-pr-close-") && !card.withdrawn).count();
        let mut tried = vec![];
        for round in 1..=25 {
            let before = observer.3.load(std::sync::atomic::Ordering::Relaxed);
            reconcile(&domain, &observer, &mut failures).await.unwrap();
            if observer.3.load(std::sync::atomic::Ordering::Relaxed) > before {
                tried.push(round);
            }
            if round == 19 {
                assert_eq!(problems(&domain), 0, "four refusals are a bad moment on GitHub");
            }
        }
        assert_eq!(tried, [1, 3, 6, 11, 20], "each refusal doubles the wait");
        assert_eq!(problems(&domain), 1, "one Problem however long it keeps refusing");
        *observer.2.lock().unwrap() = None;
        for _ in 0..17 {
            reconcile(&domain, &observer, &mut failures).await.unwrap();
        }
        assert_eq!(*observer.1.lock().unwrap(), vec![(7, "Cancelled in Alondra: Task".to_owned())]);
        assert_eq!(domain.state().unwrap().pull_requests[&"pr".into()].state, PrState::Closed);
        assert_eq!(problems(&domain), 0, "the close went through");
    }

    /// The task `t` the user cancelled with its PR open, whose node has ended: Alondra is to close the PR.
    pub(crate) fn cancelled_with_its_pr_open(domain: &DomainRuntime) {
        registered(domain);
        command(domain, Actor::User { user_id: "u".into() }, "cancel", Command::CancelTask { task_id: "t".into(), reason: None });
        command(domain, Actor::System, "node-end", Command::RecordNodeEnd { task_id: "t".into(), end: alondra_domain_model::NodeEnd::Closed, agent_id: None });
        assert_eq!(domain.state().unwrap().tasks[&"t".into()].state, TaskState::Cancelled);
    }

    #[tokio::test]
    async fn the_pending_close_of_a_cancelled_tasks_pr_survives_a_restart_and_closes_it_on_github() {
        let (fixture, domain) = open("cancelled-close-restart");
        cancelled_with_its_pr_open(&domain);
        drop(domain);
        let domain = crate::unwired(&fixture.0).unwrap();
        let state = domain.state().unwrap();
        assert_eq!(state.tasks[&"t".into()].open_pr, Some(OpenPrPending::Close { comment: "Cancelled in Alondra: Task".into() }), "it outlives a restart");
        assert_eq!(state.pull_requests[&"pr".into()].state, PrState::Open);
        let observer = FakeObserver::new();
        observer.set(7, Ok(facts(HEAD, PrState::Open)));
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        assert_eq!(*observer.1.lock().unwrap(), vec![(7, "Cancelled in Alondra: Task".to_owned())]);
        let state = domain.state().unwrap();
        assert_eq!((state.pull_requests[&"pr".into()].state, state.tasks[&"t".into()].open_pr.clone()), (PrState::Closed, None));
        assert_eq!(state.tasks[&"t".into()].state, TaskState::Cancelled);
        assert!(state.tasks[&"t".into()].final_presentation.is_none());
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        assert_eq!(observer.3.load(std::sync::atomic::Ordering::Relaxed), 1, "a confirmed close is not repeated");
    }

    #[tokio::test]
    async fn a_close_github_refuses_for_a_cancelled_task_is_retried_across_a_restart_until_it_goes_through() {
        let (fixture, domain) = open("cancelled-close-retry");
        cancelled_with_its_pr_open(&domain);
        let observer = FakeObserver::new();
        observer.set(7, Ok(facts(HEAD, PrState::Open)));
        *observer.2.lock().unwrap() = Some("HTTP 502".into());
        let mut failures = ObservationFailures::default();
        reconcile(&domain, &observer, &mut failures).await.unwrap();
        reconcile(&domain, &observer, &mut failures).await.unwrap();
        reconcile(&domain, &observer, &mut failures).await.unwrap();
        assert_eq!(observer.3.load(std::sync::atomic::Ordering::Relaxed), 2, "the second refusal waits a round before trying again");
        assert!(observer.1.lock().unwrap().is_empty());
        drop(domain);
        let domain = crate::unwired(&fixture.0).unwrap();
        assert!(matches!(domain.state().unwrap().tasks[&"t".into()].open_pr, Some(OpenPrPending::Close { .. })), "the refusals did not lose the close");
        *observer.2.lock().unwrap() = None;
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        assert_eq!(*observer.1.lock().unwrap(), vec![(7, "Cancelled in Alondra: Task".to_owned())]);
        let state = domain.state().unwrap();
        assert_eq!((state.pull_requests[&"pr".into()].state, state.tasks[&"t".into()].open_pr.clone()), (PrState::Closed, None));
        assert_eq!(state.tasks[&"t".into()].state, TaskState::Cancelled);
        assert!(state.tasks[&"t".into()].final_presentation.is_none());
    }


    /// GitHub from memory that runs `hook` as the watcher reads PR `on`, or fails every read once
    /// it has closed a PR.
    struct Hooked {
        github: FakeObserver,
        on: u64,
        hook: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>,
        unreadable_after_close: bool,
    }
    impl PrObserver for Hooked {
        fn observe<'a>(&'a self, host: &'a str, repository: &'a str, number: u64) -> Observed<'a> {
            if number == self.on && let Some(hook) = self.hook.lock().unwrap().take() {
                hook();
            }
            if self.unreadable_after_close && self.github.3.load(std::sync::atomic::Ordering::Relaxed) > 0 {
                return Box::pin(async { Err(GhFailure::from("error connecting to api.github.com")) });
            }
            self.github.observe(host, repository, number)
        }
        fn close<'a>(&'a self, host: &'a str, repository: &'a str, number: u64, expected: &'a alondra_domain_model::ProviderPrKey, comment: &'a str) -> Closed<'a> {
            self.github.close(host, repository, number, expected, comment)
        }
    }

    /// F-GH-1: the user reopens the cancelled task while the watcher reads the PR it reads first.
    #[tokio::test]
    async fn the_watcher_reads_the_task_again_before_closing_its_pr() {
        let (_fixture, domain) = open("reopened-mid-round");
        let domain = Arc::new(domain);
        cancelled_with_its_pr_open(&domain);
        command(&domain, Actor::System, "agent-2", Command::RegisterAgent { agent_id: "b".into(), name: "B".into(), at: 0 });
        command(&domain, Actor::User { user_id: "u".into() }, "request-2", Command::CreateRequest { request_id: "r2".into(), body: "Other".into(), auto_merge: false, maintenance: false, message: false });
        command(&domain, Actor::Orchestrator { generation: 0 }, "task-2", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "t2".into(), request_id: "r2".into(), title: "Other".into(), agent_id: Some("b".into()),
            review_prs: true, dependencies: BTreeSet::new(), stack: None, launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")) });
        command(&domain, Actor::Agent { agent_id: "b".into() }, "pr-2", Command::RegisterPr {
            task_id: "t2".into(), pr_id: "a-pr".into(), host: "github.com".into(), repository: "owner/repo".into(),
            number: 1, head: OTHER.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
        let reopening = domain.clone();
        let observer = Hooked { github: FakeObserver::new(), on: 1, unreadable_after_close: false,
            hook: std::sync::Mutex::new(Some(Box::new(move || command(&reopening, Actor::User { user_id: "u".into() }, "reopen",
                Command::ReopenTask { task_id: "t".into() })))) };
        observer.github.set(1, Ok(facts(OTHER, PrState::Open)));
        observer.github.set(7, Ok(facts(HEAD, PrState::Open)));
        reconcile(&*domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        assert!(!domain.state().unwrap().tasks[&"t".into()].state.terminal(), "the reopen went through");
        assert!(observer.github.1.lock().unwrap().is_empty(), "a reopened task's PR stays open");
    }

    /// A close GitHub accepted is Alondra's one close, even when the read after it fails: a
    /// reopen after it is never closed again.
    #[tokio::test]
    async fn a_close_github_accepted_is_recorded_even_when_the_read_after_it_fails() {
        let (_fixture, domain) = open("closed-unread");
        cancelled_with_its_pr_open(&domain);
        let observer = Hooked { github: FakeObserver::new(), on: 0, hook: Default::default(), unreadable_after_close: true };
        observer.github.set(7, Ok(facts(HEAD, PrState::Open)));
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        let state = domain.state().unwrap();
        assert_eq!((state.pull_requests[&"pr".into()].state, state.tasks[&"t".into()].open_pr.clone()), (PrState::Closed, None));
        drop(state);
        let reopened = Hooked { unreadable_after_close: false, ..observer };
        reopened.github.set(7, Ok(facts(HEAD, PrState::Open)));
        for _ in 0..3 {
            reconcile(&domain, &reopened, &mut ObservationFailures::default()).await.unwrap();
        }
        assert_eq!(reopened.github.3.load(std::sync::atomic::Ordering::Relaxed), 1, "closed once");
    }

    /// F-GH-8: GitHub's spent API limit resets by itself: no read and no close raises a card.
    fn checks(run: ChecksRead) -> Result<PrFacts, GhFailure> {
        Ok(PrFacts { checks_run: run, ..facts(HEAD, PrState::Open) })
    }

    fn finished(failed: &[&str]) -> ChecksRead {
        ChecksRead::Finished { failed: failed.iter().map(|name| (*name).to_owned()).collect() }
    }

    fn recorded(domain: &DomainRuntime) -> Option<ChecksRun> {
        domain.state().unwrap().pr_checks.get(&"pr".into()).map(|checks| checks.run.clone())
    }

    fn ended(failed: &[&str], optional: &[&str]) -> Option<ChecksRun> {
        let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        Some(ChecksRun::Finished { failed: names(failed), optional: names(optional) })
    }

    // spec: finished-checks/finished-checks/each-finish-told-once [unit]
    #[tokio::test]
    async fn the_watcher_records_each_end_of_the_checks_once() {
        let (_fixture, domain) = open("checks-once");
        registered(&domain);
        let observer = FakeObserver::new();
        let mut failures = ObservationFailures::default();
        for (read, expected) in [
            (ChecksRead::Unreported, Some(ChecksRun::Running)), (ChecksRead::Running, Some(ChecksRun::Running)),
            (finished(&["lint"]), ended(&["lint"], &[])), (ChecksRead::Running, Some(ChecksRun::Running)), (finished(&[]), ended(&[], &[])),
        ] {
            observer.set(7, checks(read.clone()));
            reconcile(&domain, &observer, &mut failures).await.unwrap();
            assert_eq!(recorded(&domain), expected, "{read:?}");
            let revision = domain.state().unwrap().revision;
            for _ in 0..5 {
                reconcile(&domain, &observer, &mut failures).await.unwrap();
            }
            assert_eq!(domain.state().unwrap().revision, revision, "{read:?} read again changes nothing");
        }
    }

    // spec: finished-checks/finished-checks/optional-failure-delivers [unit]
    #[tokio::test]
    async fn a_failed_check_the_base_does_not_require_is_recorded_as_optional() {
        let (_fixture, domain) = open("checks-optional");
        registered(&domain);
        let observer = FakeObserver::new();
        let blocked = |name: &str| MergeVerdict::Blocked { blockers: vec![MergeBlocker::RequiredCheckFailing { name: name.into() }] };
        observer.answer_verdict(Ok(blocked("test")));
        observer.set(7, checks(finished(&["test", "coverage"])));
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        assert_eq!(recorded(&domain), ended(&["test"], &["coverage"]));
    }

    // spec: finished-checks/finished-checks/failed-checks-wake-the-node [unit]
    #[tokio::test]
    async fn failed_checks_wait_for_github_to_say_which_are_required_only_while_it_limits_the_calls() {
        let (_fixture, domain) = open("checks-limited");
        registered(&domain);
        let observer = FakeObserver::new();
        observer.set(7, checks(finished(&["lint"])));
        observer.answer_verdict(Err(GhFailure::RateLimited(alondra_engine_ports::github_limit::RateLimit::primary("API rate limit exceeded for user ID 1."))));
        let mut failures = ObservationFailures::default();
        reconcile(&domain, &observer, &mut failures).await.unwrap();
        assert_eq!(recorded(&domain), None, "the next round asks again");
        observer.answer_verdict(Err("HTTP 502".into()));
        reconcile(&domain, &observer, &mut failures).await.unwrap();
        assert_eq!(recorded(&domain), ended(&["lint"], &[]), "with no answer every failed check counts");
    }

    // spec: finished-checks/finished-checks/restart-neither-loses-nor-repeats [unit]
    #[tokio::test]
    async fn checks_that_finished_while_alondra_was_stopped_are_recorded_on_its_first_read() {
        let (fixture, domain) = open("checks-restart");
        registered(&domain);
        let observer = FakeObserver::new();
        observer.set(7, checks(ChecksRead::Running));
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        drop(domain);
        observer.set(7, checks(finished(&["lint"])));
        let domain = crate::unwired(&fixture.0).unwrap();
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        assert_eq!(recorded(&domain), ended(&["lint"], &[]));
        let revision = domain.state().unwrap().revision;
        drop(domain);
        let domain = crate::unwired(&fixture.0).unwrap();
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        assert_eq!(domain.state().unwrap().revision, revision, "a second restart repeats nothing");
    }

    /// Task `t`, its node in a turn of the Agent SDK, with owner/repo#7 registered.
    fn at_work(domain: &DomainRuntime) {
        registered(domain);
        alondra_engine_kernel::domain_store::admit_through_sdk(domain, &"t".into(), "a");
        let state = domain.state().unwrap();
        let lifecycle = state.lifecycle_of(&"t".into()).unwrap();
        let (generation, input) = (lifecycle.execution().unwrap().generation(), lifecycle.pending_inputs()[0].as_str().to_owned());
        command(domain, Actor::System, "turn", Command::RecordRuntimeFacts { task_id: "t".into(), generation, facts: vec![
            RuntimeObservation::ResourceAvailable, RuntimeObservation::TurnStarted { turn: "turn-1".into(), input }] });
    }

    /// `at_work`, whose final result `d1` GitHub's limit held back and whose node ended its turn.
    fn waiting_for_github(domain: &DomainRuntime) {
        at_work(domain);
        command(domain, Actor::System, "hold", Command::RecordGithubWait { task_id: "t".into(), agent_id: "a".into(), delivery: "d1".into() });
        let generation = domain.state().unwrap().lifecycle_of(&"t".into()).unwrap().execution().unwrap().generation();
        command(domain, Actor::System, "boundary", Command::RecordTurnBoundary { task_id: "t".into(), generation, turn: "turn-1".into(), failure: None, failed: None });
    }

    fn told_github_answers(domain: &DomainRuntime) -> usize {
        domain.state().unwrap().lifecycle_journal[&TaskId::from("t")].iter()
            .filter(|record| matches!(record, LifecycleRecord::Told { text: Some(text), .. } if text.contains("GitHub answers again") && text.contains("present_result")))
            .count()
    }

    fn waits_for_github(domain: &DomainRuntime) -> bool {
        domain.state().unwrap().tasks[&"t".into()].github_wait.is_some()
    }

    // spec: github-reads/delivery-wait/woken-once-on-the-first-good-read [unit]
    #[tokio::test]
    async fn the_first_good_read_tells_the_node_of_a_held_delivery_once_to_present_again() {
        let (_fixture, domain) = open("held-delivery");
        waiting_for_github(&domain);
        let observer = FakeObserver::new();
        observer.set(7, Ok(facts(HEAD, PrState::Open)));
        let mut failures = ObservationFailures::default();
        for _ in 0..4 {
            reconcile(&domain, &observer, &mut failures).await.unwrap();
        }
        assert_eq!(told_github_answers(&domain), 1);
        assert!(!waits_for_github(&domain));
    }

    // spec: github-reads/delivery-wait/refused-read-keeps-the-wait [unit]
    #[tokio::test]
    async fn a_read_github_refuses_or_fails_keeps_the_wait_and_tells_nothing() {
        let (_fixture, domain) = open("held-delivery-refused");
        waiting_for_github(&domain);
        let observer = FakeObserver::new();
        let mut failures = ObservationFailures::default();
        for failure in [GhFailure::RateLimited(alondra_engine_ports::github_limit::RateLimit::primary("API rate limit exceeded for user ID 1.")), "HTTP 502".into()] {
            observer.set(7, Err(failure.clone()));
            reconcile(&domain, &observer, &mut failures).await.unwrap();
            assert!(waits_for_github(&domain), "{failure:?}");
            assert_eq!(told_github_answers(&domain), 0, "{failure:?}");
        }
    }

    // spec: github-reads/delivery-wait/survives-a-restart [unit]
    #[tokio::test]
    async fn a_held_delivery_is_told_once_after_alondra_restarts() {
        let (fixture, domain) = open("held-delivery-restart");
        waiting_for_github(&domain);
        let before = domain.state().unwrap().tasks[&"t".into()].clone();
        let observer = FakeObserver::new();
        observer.set(7, Ok(facts(HEAD, PrState::Open)));
        drop(domain);
        let domain = crate::unwired(&fixture.0).unwrap();
        let after = domain.state().unwrap().tasks[&"t".into()].clone();
        assert_eq!((&after.github_wait, after.running_reason), (&before.github_wait, Some(RunningReason::Github)));
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        assert_eq!(told_github_answers(&domain), 1);
        drop(domain);
        let domain = crate::unwired(&fixture.0).unwrap();
        assert!(!waits_for_github(&domain));
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        assert_eq!(told_github_answers(&domain), 1, "a second restart repeats nothing");
    }

    // spec: github-reads/delivery-wait/closed-pull-request-is-still-read [unit]
    #[tokio::test]
    async fn the_watcher_reads_the_closed_pull_request_of_a_held_delivery_and_tells_its_node() {
        let (_fixture, domain) = open("held-delivery-closed");
        waiting_for_github(&domain);
        let pr = domain.state().unwrap().pull_requests.keys().next().unwrap().clone();
        command(&domain, Actor::System, "closed", Command::ObservePrState { pr_id: pr.clone(), head: HEAD.into(), base: "main".into(), state: PrState::Closed, merged_head: None });
        assert!(watched(&domain.state().unwrap()).is_empty());
        assert_eq!(awaited(&domain.state().unwrap()), BTreeSet::from([pr]), "the watcher has a read to do");
        let observer = FakeObserver::new();
        observer.set(7, Ok(facts(HEAD, PrState::Closed)));
        for _ in 0..3 {
            reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        }
        assert_eq!(told_github_answers(&domain), 1);
        assert!(awaited(&domain.state().unwrap()).is_empty());
    }

    #[tokio::test]
    async fn a_held_delivery_whose_pull_request_nobody_read_yet_is_told_once_its_read_answers() {
        let (_fixture, domain) = open("held-delivery-opened");
        command(&domain, Actor::System, "agent", Command::RegisterAgent { agent_id: "a".into(), name: "A".into(), at: 0 });
        command(&domain, Actor::User { user_id: "u".into() }, "request", Command::CreateRequest { request_id: "r".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false });
        command(&domain, Actor::Orchestrator { generation: 0 }, "task", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "t".into(), request_id: "r".into(), title: "Task".into(), agent_id: Some("a".into()),
            review_prs: true, dependencies: BTreeSet::new(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
        });
        alondra_engine_kernel::domain_store::admit_through_sdk(&domain, &"t".into(), "a");
        opened(&domain);
        command(&domain, Actor::System, "hold", Command::RecordGithubWait { task_id: "t".into(), agent_id: "a".into(), delivery: "d1".into() });
        let observer = FakeObserver::new();
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        assert!(waits_for_github(&domain), "that read failed");
        let mut read = facts(HEAD, PrState::Open);
        read.allowed_methods = vec![MergeMethod::Squash];
        observer.set(6, Ok(read));
        for round in 1..=3 {
            reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
            assert_eq!(told_github_answers(&domain), 1, "round {round}");
        }
        assert!(domain.state().unwrap().tasks[&"t".into()].opened_prs.is_empty(), "and its pull request is registered by then");
    }

    /// GitHub answers the read of a round, and its limit begins while that read is under way.
    struct LimitedOnceRead(FakeObserver, std::sync::atomic::AtomicBool);

    impl PrObserver for LimitedOnceRead {
        fn observe<'a>(&'a self, host: &'a str, repository: &'a str, number: u64) -> Observed<'a> {
            self.1.store(true, std::sync::atomic::Ordering::Relaxed);
            self.0.observe(host, repository, number)
        }
        fn limited(&self) -> Option<alondra_engine_ports::github_limit::RateLimit> {
            self.1.load(std::sync::atomic::Ordering::Relaxed).then(|| alondra_engine_ports::github_limit::RateLimit::primary("API rate limit exceeded for user ID 1."))
        }
    }

    #[tokio::test]
    async fn a_limit_that_begins_while_a_held_delivery_is_read_keeps_its_wait() {
        let (_fixture, domain) = open("held-delivery-limited-again");
        waiting_for_github(&domain);
        let observer = LimitedOnceRead(FakeObserver::new(), Default::default());
        observer.0.set(7, Ok(facts(HEAD, PrState::Open)));
        reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
        assert!(waits_for_github(&domain));
        assert_eq!(told_github_answers(&domain), 0);
    }

    #[tokio::test]
    async fn githubs_api_limit_never_raises_a_card_in_the_watcher() {
        let limit = GhFailure::RateLimited(alondra_engine_ports::github_limit::RateLimit::primary("API rate limit exceeded for user ID 1."));
        let problems = |domain: &DomainRuntime| domain.state().unwrap().interactions.values()
            .filter(|card| card.card.kind == alondra_domain_model::CardKind::Problem).count();
        let (_fixture, domain) = open("rate-limited-read");
        presented(&domain, false);
        let observer = FakeObserver::new();
        observer.set(7, Err(limit.clone()));
        let mut failures = ObservationFailures::default();
        for _ in 0..10 {
            reconcile(&domain, &observer, &mut failures).await.unwrap();
        }
        assert_eq!(problems(&domain), 0, "reads");
        let (_fixture, domain) = open("rate-limited-close");
        cancelled_with_its_pr_open(&domain);
        let observer = FakeObserver::new();
        observer.set(7, Ok(facts(HEAD, PrState::Open)));
        *observer.2.lock().unwrap() = Some(limit);
        let mut failures = ObservationFailures::default();
        for _ in 0..25 {
            reconcile(&domain, &observer, &mut failures).await.unwrap();
        }
        assert_eq!(problems(&domain), 0, "closes");
        assert_eq!(observer.3.load(std::sync::atomic::Ordering::Relaxed), 25, "tried again every round, not less and less often");
        *observer.2.lock().unwrap() = None;
        reconcile(&domain, &observer, &mut failures).await.unwrap();
        assert_eq!(domain.state().unwrap().pull_requests[&"pr".into()].state, PrState::Closed);
    }
}
