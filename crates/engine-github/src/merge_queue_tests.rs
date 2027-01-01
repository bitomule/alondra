// implements: merge-queue
use crate::domain_merges::tests::{HEAD, Home, accept, accepted, command, feedback, now, observe_verdict, presented, problems, told, user};
use crate::domain_merges::{Checks, FakeGithub, MergeState, Merger};
use crate::domain_runtime::DomainRuntime;
use alondra_domain_model::delivery_validation::SharedLedger;
use alondra_domain_model::specs::Files;
use alondra_domain_model::*;
use alondra_engine_ports::branch_refresh::{BranchRefresher, DIRTY_WORKTREE, Owed, Planned, Refresh, RefreshRequest, WORKTREE_ELSEWHERE};
use alondra_engine_ports::probata_reading::{ProbataChanges, ProbataReading, ProbataUnread};
use alondra_engine_ports::github::{GhFailure, GitHub, Observed, Pending, PrFacts, PrObserver};
use alondra_engine_ports::spec_worktrees::{FileBytes, SpecSource, SpecWorktrees};
use alondra_engine_ports::suite_runs::{FailedTest, Ran, RunRequest, SuiteRuns, Unmet};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

const SECOND: &str = "2222222222222222222222222222222222222222";
const UPDATED: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER: &str = "cccccccccccccccccccccccccccccccccccccccc";
const SECOND_UPDATED: &str = "dddddddddddddddddddddddddddddddddddddddd";

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The head of "main" on the remote.
const TIP: &str = "ffffffffffffffffffffffffffffffffffffffff";

/// The settings of the repository every task's worktree holds: billing, shipping and invoices,
/// which depends on billing.
struct Project {
    probata: bool,
    settings: bool,
}

impl Files for Project {
    fn paths(&self) -> Vec<String> {
        vec!["alondra.toml".into()]
    }
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        let engine = if self.probata { "engine = \"probata\"\n" } else { "" };
        (self.settings && path == "alondra.toml").then(|| format!("format = 1\n\n[specs]\nenabled = true\n{engine}").into_bytes())
    }
}

/// Task worktrees that hold the project and say which files each pull request and "main" change.
struct Worktrees {
    /// By the head the node pushed.
    changes: Mutex<BTreeMap<String, Vec<String>>>,
    /// What "main" gained; files of billing unless a test says otherwise.
    main: Mutex<Vec<String>>,
    main_unreadable: AtomicBool,
    /// What merging each head into "main" would leave to validate, `None` when it cannot be read;
    /// nothing for a head not listed.
    merges: Mutex<BTreeMap<String, Option<Vec<String>>>>,
    /// The two commits of each merge that was read.
    merge_readings: Mutex<Vec<(String, String)>>,
    /// Invoices has a judgment on the rules of billing.
    judged: AtomicBool,
    other_engine: AtomicBool,
    without_settings: AtomicBool,
    missing: AtomicBool,
    unreadable: AtomicBool,
    /// The worktrees of a task that has several, each with the branch it has checked out.
    on_branches: Mutex<BTreeMap<PathBuf, String>>,
    folder: Mutex<Folder>,
    checked_out: CheckedOut,
}

/// What git finds in the folder of a task while its accepted pull request is read.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Folder {
    #[default]
    There,
    /// Deleted right after its path was looked up.
    Deleted,
    /// Deleted once what the pull request changes was read there.
    DeletedOnceRead,
    /// Deleted, and the only one the task still holds is of another repository.
    OfAnotherRepository,
}

impl Worktrees {
    fn found(&self, root: &Path) -> Result<(), String> {
        match *lock(&self.folder) {
            Folder::Deleted | Folder::OfAnotherRepository if root != Path::new(MAIN_CHECKOUT) => Err(format!("cannot change to '{}': No such file or directory", root.display())),
            _ => Ok(()),
        }
    }
}

/// The commit each worktree is at, once an update was checked out there.
type CheckedOut = Arc<Mutex<BTreeMap<PathBuf, String>>>;

fn worktree_of(task: &str) -> PathBuf {
    PathBuf::from(format!("/worktree/{task}"))
}

/// The main checkout of the repository, which is at a commit of its own.
const MAIN_CHECKOUT: &str = "/repository";

impl SpecWorktrees for Worktrees {
    fn own(&self, state: &DomainState, task: &TaskId) -> Option<PathBuf> {
        let path = worktree_of(&task.to_string());
        let released = state.tasks[task].worktrees.values().any(|worktree| worktree.end.is_some());
        (!released && !self.missing.load(Ordering::SeqCst)).then_some(path)
    }
    fn repository(&self, state: &DomainState, task: &TaskId) -> Option<PathBuf> { self.own(state, task).or_else(|| Some(MAIN_CHECKOUT.into())) }
    fn origin(&self, root: &Path) -> Option<String> {
        (*lock(&self.folder) == Folder::OfAnotherRepository && root != Path::new(MAIN_CHECKOUT)).then(|| "owner/another".into())
    }
    fn all(&self, _: &DomainState, _: &TaskId) -> Vec<PathBuf> { lock(&self.on_branches).keys().cloned().collect() }
    fn checked_out_branch(&self, root: &Path) -> Option<String> { lock(&self.on_branches).get(root).cloned() }
    fn head(&self, _: &Path) -> Result<SpecSource, String> { unimplemented!() }
    fn base(&self, _: &Path) -> Result<SpecSource, String> { unimplemented!() }
    fn head_commit(&self, root: &Path) -> Result<String, String> { lock(&self.checked_out).get(root).cloned().ok_or_else(|| "this world does not say where that worktree is".into()) }
    fn commit(&self, root: &Path, _: &str) -> Result<SpecSource, String> {
        self.found(root)?;
        if self.unreadable.load(Ordering::SeqCst) {
            return Err("git does not have that commit".into());
        }
        Ok(Box::new(Project { probata: !self.other_engine.load(Ordering::SeqCst), settings: !self.without_settings.load(Ordering::SeqCst) }))
    }
    fn base_commit(&self, _: &Path, _: &str) -> Result<String, String> { unimplemented!() }
    fn merge_base(&self, root: &Path, _: &str, _: &str) -> Result<String, String> { self.found(root).map(|()| "b".repeat(40)) }
    fn changed(&self, _: &Path, _: &str, _: &str) -> Result<Vec<String>, String> { unimplemented!() }
    fn probata(&self, _: &Path, _: &str, _: Option<&str>) -> Result<std::sync::Arc<ProbataReading>, ProbataUnread> { Ok(Default::default()) }
    fn fetched_tip(&self, root: &Path, _: &str) -> Result<String, String> { self.found(root).map(|()| TIP.into()) }
    fn probata_changes(&self, root: &Path, commit: &str, _: &str) -> Result<ProbataChanges, ProbataUnread> {
        self.found(root).map_err(ProbataUnread::Failed)?;
        let mut folder = lock(&self.folder);
        if *folder == Folder::DeletedOnceRead {
            *folder = Folder::Deleted;
        }
        drop(folder);
        let files = match commit {
            TIP if self.main_unreadable.load(Ordering::SeqCst) => return Err(ProbataUnread::Failed("git does not have that commit".into())),
            TIP => lock(&self.main).clone(),
            SECOND | SECOND_UPDATED => lock(&self.changes).get(SECOND).cloned().unwrap_or_default(),
            _ => lock(&self.changes).get(HEAD).cloned().unwrap_or_default(),
        };
        let judged = self.judged.load(Ordering::SeqCst);
        Ok(ProbataChanges {
            changed: files.iter().filter_map(|file| file.strip_prefix("crates/")?.split('/').next().map(str::to_owned)).collect(),
            rests: judged.then(|| ("invoices".to_owned(), BTreeSet::from(["billing".to_owned()]))).into_iter().collect(),
            everything: files.iter().find(|file| *file == "specs/probata.toml").cloned(),
        })
    }
    fn probata_merge(&self, root: &Path, ours: &str, theirs: &str) -> Result<Vec<String>, ProbataUnread> {
        self.found(root).map_err(ProbataUnread::Failed)?;
        lock(&self.merge_readings).push((ours.to_owned(), theirs.to_owned()));
        lock(&self.merges).get(ours).cloned().unwrap_or(Some(vec![])).ok_or_else(|| ProbataUnread::Failed("git could not merge them".into()))
    }
    fn uncommitted(&self, _: &Path) -> Result<Vec<String>, String> { unimplemented!() }
    fn settings(&self, _: &Path) -> Result<Option<Vec<u8>>, String> { unimplemented!() }
    fn file(&self, _: &Path, _: &str, _: usize) -> Result<Vec<u8>, String> { unimplemented!() }
    fn write(&self, _: &Path, _: &FileBytes) -> Result<BTreeMap<String, String>, String> { unimplemented!() }
}

type Events = Arc<Mutex<Vec<String>>>;

#[derive(Default)]
struct GitState {
    planned: BTreeMap<PathBuf, VecDeque<Planned>>,
    owed: BTreeMap<(PathBuf, String), Owed>,
    pull_requests: BTreeMap<PathBuf, u64>,
    branches: BTreeMap<String, PathBuf>,
    /// Building an update takes longer than Alondra waits for it.
    never_ends: bool,
    requests: Vec<RefreshRequest>,
    publications: Vec<(RefreshRequest, Refresh)>,
    /// The updates checked out to run their tests, by the branch they are for.
    unpushed: BTreeMap<String, (RefreshRequest, Refresh)>,
    refused_push: Option<String>,
    readings: Vec<(PathBuf, String)>,
    on_reading: Option<Box<dyn FnOnce() + Send>>,
}

/// What git says of each task's branch, scripted by worktree: the update it can build, what the
/// ledger lacks at a commit, and whether pushing works. Publishing moves the fake GitHub's pull request.
/// An update looked at from the main checkout is the one its worktree builds once it is there again.
struct Git {
    github: Arc<FakeGithub>,
    events: Events,
    state: Mutex<GitState>,
    /// What happens to the world after a plan built from the main checkout.
    on_released_plan: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// What an update that takes too long waits for.
    too_long: Arc<Gate>,
    checked_out: CheckedOut,
}

impl Git {
    fn plans(&self, task: &str, planned: Planned) {
        lock(&self.state).planned.entry(worktree_of(task)).or_default().push_back(planned);
    }

    fn owes(&self, task: &str, commit: &str, owed: Owed) {
        lock(&self.state).owed.insert((worktree_of(task), commit.to_owned()), owed);
    }

    /// Every folder and commit whose pending validations were read since the last call.
    fn readings(&self) -> Vec<(PathBuf, String)> {
        std::mem::take(&mut lock(&self.state).readings)
    }

    fn publications(&self) -> Vec<(RefreshRequest, Refresh)> {
        lock(&self.state).publications.clone()
    }
}

fn task_of(worktree: &Path) -> String {
    worktree.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

impl BranchRefresher for Git {
    fn main_checkout_of(&self, _: &DomainState, _: &TaskId, _: &str) -> Option<PathBuf> { Some(MAIN_CHECKOUT.into()) }
    fn plan(&self, request: &RefreshRequest) -> Planned {
        lock(&self.events).push(format!("plan {} after {} merged", task_of(&request.worktree), lock(&self.github.merged).len()));
        let mut state = lock(&self.state);
        state.requests.push(request.clone());
        if state.never_ends {
            drop(state);
            self.too_long.wait();
            return Planned::UpToDate;
        }
        let worktree = if request.released { state.branches[&request.head_ref].clone() } else { request.worktree.clone() };
        let Some(plans) = state.planned.get_mut(&worktree) else { return Planned::UpToDate };
        match plans.front() {
            Some(Planned::Ready(refresh)) if request.released => {
                let planned = Planned::Ready(refresh.clone());
                drop(state);
                let after = lock(&self.on_released_plan).take();
                if let Some(after) = after {
                    after();
                }
                planned
            }
            _ => plans.pop_front().unwrap_or(Planned::UpToDate),
        }
    }

    fn publish(&self, request: &RefreshRequest, refresh: &Refresh) -> Result<(), String> {
        let mut state = lock(&self.state);
        state.publications.push((request.clone(), refresh.clone()));
        if let Some(refusal) = state.refused_push.clone() {
            return Err(refusal);
        }
        let number = state.pull_requests[&request.worktree];
        drop(state);
        lock(&self.events).push(format!("publish {}", task_of(&request.worktree)));
        if let Some(Ok(status)) = lock(&self.github.statuses).get_mut(&number) {
            status.head = refresh.new_head.clone();
            if status.merge_state == MergeState::Conflicting {
                status.merge_state = MergeState::Clean;
            }
        }
        Ok(())
    }

    fn check_out(&self, request: &RefreshRequest, refresh: &Refresh) -> Result<(), String> {
        lock(&self.checked_out).insert(request.worktree.clone(), refresh.new_head.clone());
        lock(&self.state).unpushed.insert(request.head_ref.clone(), (request.clone(), refresh.clone()));
        Ok(())
    }

    fn push(&self, _: &Path, head_ref: &str, from: &str, to: &str) -> Result<(), String> {
        let (request, refresh) = lock(&self.state).unpushed[head_ref].clone();
        assert_eq!((request.head.as_str(), refresh.new_head.as_str()), (from, to));
        self.publish(&request, &refresh)
    }

    fn remote_head(&self, worktree: &Path, _: &str) -> Result<Option<String>, String> {
        Ok(lock(&self.state).publications.iter().rfind(|(request, _)| request.worktree == worktree || worktree == Path::new(MAIN_CHECKOUT)).map(|(_, refresh)| refresh.new_head.clone()))
    }

    fn follow(&self, worktree: &Path, from: &str, to: &str) -> Result<(), ProbataUnread> {
        if let Some(at) = lock(&self.checked_out).get_mut(worktree).filter(|at| at.as_str() == from) {
            *at = to.to_owned();
        }
        Ok(())
    }

    fn expired(&self, worktree: &Path, commit: &str) -> Result<Owed, String> {
        lock(&self.state).readings.push((worktree.to_path_buf(), commit.to_owned()));
        let on_reading = lock(&self.state).on_reading.take();
        if let Some(hook) = on_reading {
            hook();
        }
        if worktree == Path::new(MAIN_CHECKOUT) {
            return Err(ProbataUnread::NotCheckedOut { head: OTHER.into() }.to_string());
        }
        Ok(lock(&self.state).owed.get(&(worktree.to_path_buf(), commit.to_owned())).cloned().unwrap_or_default())
    }
}

/// What GitHub says of a pull request when Alondra reads the head it carried it to.
struct Reads(Arc<FakeGithub>);

impl PrObserver for Reads {
    fn observe<'a>(&'a self, _: &'a str, _: &'a str, number: u64) -> Observed<'a> {
        let status = lock(&self.0.statuses).get(&number).cloned();
        Box::pin(async move {
            let Some(Ok(status)) = status else { return Err(GhFailure::Unreadable("no such pull request".into())) };
            Ok(PrFacts { head: status.head, base: status.base, base_head: Some("b".repeat(40)), state: status.state, merged_head: None,
                allowed_methods: vec![MergeMethod::Squash], mergeable: PrMergeable::Clean, checks: PrChecks::None, checks_run: ChecksRead::Unreported, identity: status.identity })
        })
    }

    fn default_branch_of<'a>(&'a self, _: &'a str, _: &'a str) -> Pending<'a, String> {
        Box::pin(async { Ok("main".into()) })
    }
}

struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    fn wait(&self) {
        let mut open = lock(&self.open);
        while !*open {
            open = self.changed.wait(open).unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn open(&self) {
        *lock(&self.open) = true;
        self.changed.notify_all();
    }
}

/// Opens its gate when it goes, also when a test fails, so no thread stays waiting there.
struct OpensAtTheEnd(Arc<Gate>);

impl Drop for OpensAtTheEnd {
    fn drop(&mut self) {
        self.0.open();
    }
}

/// The tests Alondra runs and the results it shares for a pull request, scripted by worktree: how
/// each job ends and what the ledger lacks once it did.
struct Suites {
    git: Arc<Git>,
    events: Events,
    script: Mutex<BTreeMap<PathBuf, VecDeque<(Ran, Owed)>>>,
    requests: Mutex<Vec<RunRequest>>,
    shares: Mutex<Vec<RunRequest>>,
    gate: Option<Arc<Gate>>,
    hold: Duration,
    running: AtomicUsize,
    peak: AtomicUsize,
}

impl Suites {
    fn new(git: Arc<Git>, events: Events, gate: Option<Arc<Gate>>, hold: Duration) -> Self {
        Self { git, events, script: Mutex::default(), requests: Mutex::default(), shares: Mutex::default(), gate, hold, running: AtomicUsize::new(0), peak: AtomicUsize::new(0) }
    }

    fn ends(&self, task: &str, ran: Ran, after: Owed) {
        lock(&self.script).entry(worktree_of(task)).or_default().push_back((ran, after));
    }

    fn requests(&self) -> Vec<RunRequest> {
        lock(&self.requests).clone()
    }

    fn end(&self, request: &RunRequest) -> Ran {
        let Some((ran, after)) = lock(&self.script).get_mut(&request.worktree).and_then(VecDeque::pop_front) else { return Ran::Tested(vec![]) };
        self.git.owes(&task_of(&request.worktree), &request.head, after);
        ran
    }
}

impl SuiteRuns for Suites {
    fn run(&self, request: &RunRequest) -> Ran {
        lock(&self.requests).push(request.clone());
        lock(&self.events).push(format!("start {}", task_of(&request.worktree)));
        let running = self.running.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(running, Ordering::SeqCst);
        if let Some(gate) = &self.gate {
            gate.wait();
        }
        std::thread::sleep(self.hold);
        self.running.fetch_sub(1, Ordering::SeqCst);
        lock(&self.events).push(format!("end {}", task_of(&request.worktree)));
        self.end(request)
    }

    fn share(&self, request: &RunRequest) -> Ran {
        lock(&self.shares).push(request.clone());
        lock(&self.events).push(format!("share {}", task_of(&request.worktree)));
        self.end(request)
    }
}

/// What the delivery of `task` left read of the head its node pushed.
fn nothing_left_to_validate(domain: &DomainRuntime, task: &str, head: &str) {
    let reading = CommitReading { commit: head.into(), worktree: false, specs: true, owed: vec![], problems: vec![], since: None, changed: vec![],
        base: Some("b".repeat(40)), tip: Some("b".repeat(40)), pr_base: Some("main".into()), default_branch: Some("main".into()), spec_changes: vec![], uncovered: vec![], uncovered_count: 0,
        rejected: vec![], repository: None, merged: None, shared_ledger: Some(SharedLedger::default()) };
    command(domain, Actor::System, &format!("probata-reading-{task}"), Command::RecordCommitReading { task_id: task.into(), reading });
}

struct World {
    _home: Home,
    domain: Arc<DomainRuntime>,
    github: Arc<FakeGithub>,
    git: Arc<Git>,
    suites: Arc<Suites>,
    worktrees: Arc<Worktrees>,
    events: Events,
}

fn world(gate: Option<Arc<Gate>>, hold: Duration) -> World {
    let (home, domain, github) = presented("queue", false);
    let github = Arc::new(github);
    domain.ports().provide(Arc::new(GitHub { observer: Arc::new(Reads(github.clone())), merger: github.clone(), ..alondra_engine_doubles::github::offline() }));
    let events: Events = Arc::default();
    let checked_out = CheckedOut::default();
    let git = Arc::new(Git { github: github.clone(), events: events.clone(), state: Mutex::default(), on_released_plan: Mutex::default(), too_long: open_gate(), checked_out: checked_out.clone() });
    let suites = Arc::new(Suites::new(git.clone(), events.clone(), gate, hold));
    let worktrees = Arc::new(Worktrees { changes: Mutex::default(), main: Mutex::new(vec![BILLING.to_owned()]), main_unreadable: AtomicBool::new(false), merges: Mutex::default(), merge_readings: Mutex::default(), judged: AtomicBool::new(false), other_engine: AtomicBool::new(false), without_settings: AtomicBool::new(false), missing: AtomicBool::new(false), unreadable: AtomicBool::new(false), on_branches: Mutex::default(), folder: Mutex::default(), checked_out });
    domain.ports().provide::<dyn SpecWorktrees>(worktrees.clone());
    domain.ports().provide::<dyn BranchRefresher>(git.clone());
    domain.ports().provide::<dyn SuiteRuns>(suites.clone());
    nothing_left_to_validate(&domain, "t", HEAD);
    World { _home: home, domain, github, git, suites, worktrees, events }
}

impl World {
    /// Pull request 7 of task "t", from branch "refunds", changing `files`; its presentation is not accepted yet.
    fn first(&self, files: &[&str]) {
        self.github.open(7, HEAD, Checks::Passed);
        self.describe(7, "t", "refunds", files);
    }

    /// Pull request 8 of task "t8", from branch "shipping-fix", changing `files`; its presentation is not accepted yet.
    fn second(&self, files: &[&str]) {
        let domain = &self.domain;
        command(domain, Actor::Orchestrator { generation: 0 }, "title-request", Command::TitleRequest { request_id: "r".into(), title: "Two changes".into() });
        command(domain, Actor::System, "agent-8", Command::RegisterAgent { agent_id: "b".into(), name: "B".into(), at: 0 });
        command(domain, Actor::Orchestrator { generation: 0 }, "task-8", Command::CreateTask { priority: Default::default(),
            task_id: "t8".into(), request_id: "r".into(), title: "Second".into(), agent_id: Some("b".into()),
            review_prs: true, dependencies: BTreeSet::new(), plan_items: None, continues: None, stack: None,
            launch: Some(LaunchPlan::new("node", "/synthetic/repository")),
        });
        command(domain, Actor::Agent { agent_id: "b".into() }, "pr-8", Command::RegisterPr {
            task_id: "t8".into(), pr_id: "pr8".into(), host: "github.com".into(), repository: "owner/repo".into(),
            number: 8, head: SECOND.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None,
        });
        command(domain, Actor::Agent { agent_id: "b".into() }, "present-8", Command::PresentResult {
            checklist: vec![], attachments: vec![], task_id: "t8".into(), interaction_id: "d8".into(),
            body: "Second ready".into(), targets: vec![DeliveryTarget::PullRequest { pr_id: "pr8".into(), head: SECOND.into() }],
            is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the change", &[], true),
        });
        nothing_left_to_validate(domain, "t8", SECOND);
        observe_verdict(domain, "pr8", SECOND, MergeVerdict::mergeable());
        self.github.open(8, SECOND, Checks::Passed);
        self.describe(8, "t8", "shipping-fix", files);
    }

    fn describe(&self, number: u64, task: &str, branch: &str, files: &[&str]) {
        if let Some(Ok(status)) = lock(&self.github.statuses).get_mut(&number) {
            status.head_ref = branch.into();
        }
        lock(&self.worktrees.changes).insert(if number == 7 { HEAD } else { SECOND }.to_owned(), files.iter().map(|file| (*file).to_owned()).collect());
        let mut git = lock(&self.git.state);
        git.pull_requests.insert(worktree_of(task), number);
        git.branches.insert(branch.into(), worktree_of(task));
    }

    fn main_changes(&self, files: &[&str]) {
        *lock(&self.worktrees.main) = files.iter().map(|file| (*file).to_owned()).collect();
    }

    /// Merging `head` into "main" would leave `left` to validate; `None` when that cannot be read.
    fn merging_leaves(&self, head: &str, left: Option<&[&str]>) {
        lock(&self.worktrees.merges).insert(head.to_owned(), left.map(|left| left.iter().map(|check| (*check).to_owned()).collect()));
    }

    fn merge_readings(&self) -> Vec<(String, String)> {
        lock(&self.worktrees.merge_readings).clone()
    }

    /// The lines of the log that say why pull request 7, at `head`, is brought up to date.
    fn why(log: &[String], head: &str) -> Vec<String> {
        let start = format!("owner/repo/pull/7 at {head} is brought up to date because ");
        log.iter().filter_map(|line| line.split_once(&start).map(|(_, why)| why.to_owned())).collect()
    }

    fn accept_first(&self) {
        accept(&self.domain);
    }

    fn accept_second(&self) {
        command(&self.domain, user(), "accept-8", Command::AcceptDelivery {
            presentation_id: "d8".into(),
            targets: vec![DeliveryTarget::PullRequest { pr_id: "pr8".into(), head: SECOND.into() }],
        });
    }

    fn merged(&self) -> Vec<(u64, String)> {
        lock(&self.github.merged).iter().map(|(number, head, _)| (*number, head.clone())).collect()
    }

    fn events(&self) -> Vec<String> {
        lock(&self.events).clone()
    }

    fn checked_out(&self, task: &str) -> Option<String> {
        lock(&self.git.checked_out).get(&worktree_of(task)).cloned()
    }

    fn update_of_seven(&self) -> Option<BranchRefreshState> {
        self.domain.state().unwrap().branch_refreshes.get(&PrId::from("pr")).map(|refresh| refresh.state)
    }

    /// The daemon stops and starts again: the store is opened anew, with the same git, suites and
    /// worktrees wired in, and nothing of the old process is kept.
    fn restart(self) -> World {
        let World { _home, domain, github, git, suites, worktrees, events } = self;
        drop(domain);
        let domain = Arc::new(crate::unwired(&_home.0).unwrap());
        domain.ports().provide::<dyn SpecWorktrees>(worktrees.clone());
        domain.ports().provide::<dyn BranchRefresher>(git.clone());
        domain.ports().provide::<dyn SuiteRuns>(suites.clone());
        World { _home, domain, github, git, suites, worktrees, events }
    }

    fn update_to(&self, task: &str, new_head: &str) {
        self.git.plans(task, Planned::Ready(Refresh { new_head: new_head.into(), base_tip: "f".repeat(40), taken: vec![] }));
    }
}

async fn rounds(world: &World, merger: &mut Merger, count: usize) {
    for _ in 0..count {
        merger.merge_due(&*world.domain, &*world.github).await.unwrap();
    }
}

/// Rounds in which a plan that never ends runs out of the time git has for it.
async fn rounds_out_of_time(world: &World, merger: &mut Merger, count: usize) {
    for _ in 0..count {
        let planned = || lock(&world.git.state).requests.len();
        let before = planned();
        let mut round = std::pin::pin!(merger.merge_due(&*world.domain, &*world.github));
        let mut waited = !lock(&world.git.state).never_ends;
        loop {
            tokio::select! {
                biased;
                ended = &mut round => {
                    ended.unwrap();
                    break;
                }
                () = tokio::task::yield_now() => {}
            }
            if !waited && planned() > before {
                waited = true;
                alondra_core::clock::advance(crate::branch_refresh_flow::LIMIT).await;
            }
        }
    }
}

/// Looks again until `done` holds: the suites run on threads of their own.
async fn until(world: &World, merger: &mut Merger, done: impl Fn(&World) -> bool) {
    for _ in 0..600 {
        if done(world) {
            return;
        }
        merger.merge_due(&*world.domain, &*world.github).await.unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("it never came to be; events: {:?}", world.events());
}

fn report(github: &FakeGithub, number: u64, head: &str) {
    if let Some(Ok(status)) = lock(&github.statuses).get_mut(&number) {
        status.head = head.to_owned();
        status.merge_state = MergeState::Clean;
    }
}

fn open_gate() -> Arc<Gate> {
    Arc::new(Gate { open: Mutex::new(false), changed: Condvar::new() })
}

const UNIT: &str = "billing/refund-in-part [unit]";

fn owes_test(test: &str) -> Owed {
    Owed { tests: vec![test.into()], ..Owed::default() }
}

fn owes_judgment(judgment: &str) -> Owed {
    Owed { judgments: vec![judgment.into()], ..Owed::default() }
}

fn unshared() -> Owed {
    Owed { unshared: vec![UNIT.into()], ..Owed::default() }
}

fn passed() -> Ran {
    Ran::Tested(vec![])
}

fn not_passed(check: &str, why: Unmet, detail: &str) -> Ran {
    Ran::Tested(vec![FailedTest { check: check.into(), why, detail: detail.into() }])
}

/// The only thing the node hears is that its task closed after the merge, never that its branch was updated or a test ran.
fn assert_only_told_to_clean_up(world: &World) {
    let told = told(&world.domain);
    assert!(told.len() == 1 && told[0].contains("is finished and is closing"), "{told:?}");
}

const CUT: &str = "failed (exit status: 1): Bazel reported its end but did not exit within 60s: cut, nothing recorded";

const BILLING: &str = "crates/billing/src/lib.rs";
const SHIPPING: &str = "crates/shipping/src/lib.rs";
const INVOICES: &str = "crates/invoices/src/lib.rs";

// spec: merge-queue/queue/behind-is-brought-up-to-date-before-merging
#[tokio::test]
async fn an_accepted_pull_request_that_clashes_with_main_is_brought_up_to_date_and_merged_at_its_new_head() {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    world.update_to("t", UPDATED);
    let mut merger = now();

    rounds(&world, &mut merger, 3).await;

    let publications = world.git.publications();
    assert_eq!(publications.len(), 1);
    assert_eq!((publications[0].0.head.as_str(), publications[0].1.new_head.as_str()), (HEAD, UPDATED));
    assert_eq!(world.merged(), [(7, UPDATED.to_owned())]);
    assert!(world.suites.requests().is_empty(), "no test ran");
    assert_only_told_to_clean_up(&world);
    assert!(feedback(&world.domain).is_empty() && problems(&world.domain).is_empty());
}

// spec: merge-queue/queue/up-to-date-is-merged-as-is
#[tokio::test]
async fn an_accepted_pull_request_that_already_holds_the_default_branch_is_merged_at_the_head_the_node_pushed() {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    world.git.plans("t", Planned::UpToDate);
    let mut merger = now();

    rounds(&world, &mut merger, 2).await;

    assert_eq!(world.merged(), [(7, HEAD.to_owned())]);
    assert!(world.git.publications().is_empty());
    assert!(world.domain.state().unwrap().branch_refreshes.is_empty(), "no branch update is recorded");
}

#[derive(Debug, Clone, Copy)]
enum Obstacle {
    DirtyWorktree,
    WorktreeElsewhere,
    NoWorktree,
    ReleasedWorktree,
    PushRefused,
    OtherBase,
}

const ROUNDS: usize = 3;

/// Alondra released the worktree of task "t" while it waited.
fn release_worktree(world: &World) {
    release_worktree_of(world, "t", "refunds");
}

fn release_worktree_of(world: &World, task: &str, branch: &str) {
    if world.domain.ports().port::<alondra_engine_doubles::sdk::Engine>().is_none() {
        alondra_engine_doubles::sdk::Engine::wire(world.domain.ports());
    }
    let path = alondra_engine_doubles::worktrees::testing::task_worktree(&world._home.0, branch).display().to_string();
    command(&world.domain, Actor::System, &format!("worktree-{task}"), Command::RecordTaskWorktree { task_id: task.into(), path: path.clone(), origin: WorktreeOrigin::Task, branch: Some(branch.into()) });
    command(&world.domain, Actor::System, &format!("released-{task}"), Command::ReleaseTaskWorktree { task_id: task.into(), path, end: WorktreeEnd::ReleasedWhileIdle });
}

/// Pull request 7 goes into "release", not into the default branch.
fn targets_release(world: &World) {
    command(&world.domain, Actor::System, "base", Command::ObservePrState { pr_id: "pr".into(), head: HEAD.into(), base: "release".into(), state: PrState::Open, merged_head: None });
    if let Some(Ok(status)) = lock(&world.github.statuses).get_mut(&7) {
        status.base = "release".into();
    }
}

/// Pull request 7 accepted at the head the node pushed, which GitHub reports as `merge_state`,
/// while `obstacle` keeps Alondra from bringing it up to date every time it looks.
fn not_updatable(obstacle: Obstacle, merge_state: MergeState) -> World {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    if matches!(obstacle, Obstacle::ReleasedWorktree) {
        release_worktree(&world);
    }
    if matches!(obstacle, Obstacle::OtherBase) {
        targets_release(&world);
    }
    world.accept_first();
    if let Some(Ok(status)) = lock(&world.github.statuses).get_mut(&7) {
        status.merge_state = merge_state;
    }
    for _ in 0..ROUNDS {
        match obstacle {
            Obstacle::DirtyWorktree => world.git.plans("t", Planned::OwnWork(DIRTY_WORKTREE.into())),
            Obstacle::WorktreeElsewhere => world.git.plans("t", Planned::OwnWork(WORKTREE_ELSEWHERE.into())),
            Obstacle::PushRefused | Obstacle::OtherBase => world.update_to("t", UPDATED),
            Obstacle::NoWorktree => world.worktrees.missing.store(true, Ordering::SeqCst),
            Obstacle::ReleasedWorktree => {}
        }
    }
    if matches!(obstacle, Obstacle::PushRefused) {
        lock(&world.git.state).refused_push = Some("the remote refused the push".into());
    }
    world
}

fn assert_no_update_left(world: &World, obstacle: Obstacle) {
    let pushes = world.git.publications().len();
    assert_eq!(pushes, usize::from(matches!(obstacle, Obstacle::PushRefused)), "{obstacle:?}");
    assert!(world.domain.state().unwrap().live_refresh(&PrId::from("pr")).is_none(), "{obstacle:?}");
}

// spec: merge-queue/queue/an-accepted-pull-request-that-clashes-with-main-is-brought-up-to-date-although-its-worktree-was-released
#[tokio::test]
async fn a_pull_request_that_clashes_is_updated_and_tested_in_its_released_worktree_made_again() {
    let gate = open_gate();
    let world = world(Some(gate.clone()), Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    release_worktree(&world);
    world.update_to("t", UPDATED);
    world.git.owes("t", UPDATED, owes_test(UNIT));
    world.suites.ends("t", passed(), Owed::default());
    let released = worktrees_of(&world);
    let cards = world.domain.state().unwrap().interactions.len();
    let mut merger = now();

    until(&world, &mut merger, |world| world.suites.requests().len() == 1).await;

    let again = worktrees_of(&world);
    assert_eq!(released, [(released[0].0.clone(), Some("refunds".to_owned()), Some(WorktreeEnd::ReleasedWhileIdle))]);
    assert_eq!(again, [(released[0].0.clone(), Some("refunds".to_owned()), None)], "the same folder on the same branch");
    assert!(world.merged().is_empty(), "the merge waits for the test");
    gate.open();
    until(&world, &mut merger, |world| !world.merged().is_empty()).await;

    assert_eq!(world.suites.requests(), [request_of("t", UPDATED)]);
    assert_eq!(world.git.publications().iter().map(|(request, _)| request.worktree.clone()).collect::<Vec<_>>(), [worktree_of("t")]);
    assert_eq!(world.merged(), [(7, UPDATED.to_owned())]);
    assert_only_told_to_clean_up(&world);
    assert!(feedback(&world.domain).is_empty());
    assert_eq!(world.domain.state().unwrap().interactions.len(), cards, "the user got no card");
}

// spec: merge-queue/queue/an-accepted-pull-request-that-already-holds-the-default-branch-is-merged-with-its-worktree-released
#[tokio::test]
async fn a_pull_request_that_already_holds_the_default_branch_is_merged_with_its_worktree_released() {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    release_worktree(&world);
    let mut merger = now();

    rounds(&world, &mut merger, 2).await;

    assert_eq!(world.merged(), [(7, HEAD.to_owned())]);
    assert_eq!(lock(&world.git.state).requests.iter().map(|request| request.released).collect::<Vec<_>>(), [true], "git was asked from the repository");
    assert_eq!(ends_of_worktrees(&world), [Some(WorktreeEnd::ReleasedWhileIdle)]);
    assert!(world.domain.state().unwrap().branch_refreshes.is_empty());
}

fn status_of_seven(world: &World) -> (PrState, String) {
    let status = lock(&world.github.statuses)[&7].clone().unwrap();
    (status.state, status.head)
}

/// Pull request 7 went back to its node once, not merged and still at the head the node pushed.
fn assert_back_once(world: &World, reason: &str) {
    let handed_back = feedback(&world.domain);
    assert_eq!(handed_back.len(), 1, "{handed_back:?}");
    assert!(handed_back[0].contains(reason), "{reason}: {}", handed_back[0]);
    assert!(world.merged().is_empty(), "{reason}");
    assert_eq!(status_of_seven(world), (PrState::Open, HEAD.to_owned()), "{reason}");
    assert!(world.domain.state().unwrap().live_refresh(&PrId::from("pr")).is_none(), "{reason}");
}

// spec: merge-queue/queue/an-accepted-pull-request-whose-worktree-holds-work-it-does-not-have-goes-back-to-the-node
#[tokio::test]
async fn a_pull_request_whose_worktree_holds_work_of_its_own_goes_back_at_once() {
    for (obstacle, released, reason) in [(Obstacle::DirtyWorktree, false, DIRTY_WORKTREE), (Obstacle::WorktreeElsewhere, false, WORKTREE_ELSEWHERE), (Obstacle::ReleasedWorktree, true, WORKTREE_ELSEWHERE)] {
        let world = not_updatable(obstacle, MergeState::Other);
        if released {
            world.git.plans("t", Planned::Ready(Refresh { new_head: UPDATED.into(), base_tip: "f".repeat(40), taken: vec![] }));
            let git = world.git.clone();
            *lock(&world.git.on_released_plan) = Some(Box::new(move || {
                lock(&git.state).planned.insert(worktree_of("t"), VecDeque::from([Planned::OwnWork(WORKTREE_ELSEWHERE.into())]));
            }));
        }
        let mut merger = now();

        rounds(&world, &mut merger, 1).await;
        assert_back_once(&world, &format!(": it could not be brought up to date with main because {reason}."));
        rounds(&world, &mut merger, ROUNDS).await;

        assert_back_once(&world, reason);
        assert!(world.git.publications().is_empty(), "{obstacle:?}");
        assert_eq!(ends_of_worktrees(&world), if released { vec![None] } else { vec![] }, "{obstacle:?}");
    }
}

// spec: merge-queue/queue/a-clean-worktree-with-nothing-of-its-own-is-moved-to-the-head-of-the-pull-request
#[tokio::test]
async fn git_is_told_the_commit_alondra_replaced_and_whether_the_worktree_is_on_the_branch() {
    let world = delivered_again_at_the_updated_head().await;
    world.update_to("t", OTHER);

    rounds(&world, &mut now(), 3).await;

    let (request, _) = world.git.publications().pop().unwrap();
    assert_eq!((request.head.as_str(), request.replaced.as_deref(), request.catches_up), (UPDATED, Some(HEAD), true));
    assert_eq!(world.merged(), [(7, OTHER.to_owned())]);
}

// spec: merge-queue/queue/a-clean-worktree-with-nothing-of-its-own-is-moved-to-the-head-of-the-pull-request
#[tokio::test]
async fn a_worktree_that_may_be_on_the_branch_of_another_pull_request_of_the_task_is_not_moved() {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    command(&world.domain, Actor::Agent { agent_id: "a".into() }, "pr-9", Command::RegisterPr {
        task_id: "t".into(), pr_id: "pr9".into(), host: "github.com".into(), repository: "owner/repo".into(),
        number: 9, head: OTHER.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None,
    });
    world.github.open(9, OTHER, Checks::Passed);
    world.accept_first();
    world.update_to("t", UPDATED);

    rounds(&world, &mut now(), 1).await;

    let requests = lock(&world.git.state).requests.clone();
    assert_eq!(requests.iter().map(|request| request.catches_up).collect::<Vec<_>>(), [false]);
}

// spec: merge-queue/queue/each-pull-request-of-a-task-is-brought-up-to-date-in-the-worktree-that-has-its-branch
#[tokio::test]
async fn the_second_pull_request_of_a_task_is_updated_in_its_own_worktree() {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    let node = || Actor::Agent { agent_id: "a".into() };
    command(&world.domain, node(), "pr-9", Command::RegisterPr {
        task_id: "t".into(), pr_id: "pr9".into(), host: "github.com".into(), repository: "owner/repo".into(),
        number: 9, head: OTHER.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: Some("labels".into()), worktree: None,
    });
    let reading = CommitReading { commit: OTHER.into(), ..world.domain.state().unwrap().tasks[&TaskId::from("t")].validation.reading(HEAD).unwrap().clone() };
    command(&world.domain, Actor::System, "reading-9", Command::RecordCommitReading { task_id: "t".into(), reading });
    let seventh = DeliveryTarget::PullRequest { pr_id: "pr".into(), head: HEAD.into() };
    let ninth = DeliveryTarget::PullRequest { pr_id: "pr9".into(), head: OTHER.into() };
    command(&world.domain, node(), "present-9", Command::PresentResult {
        checklist: vec![], attachments: vec![], task_id: "t".into(), interaction_id: "d9".into(), body: "Both ready".into(),
        targets: vec![seventh, ninth], is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the change", &[], true),
    });
    observe_verdict(&world.domain, "pr9", OTHER, MergeVerdict::mergeable());
    world.github.open(9, OTHER, Checks::Passed);
    world.describe(9, "t-labels", "labels", &[SHIPPING]);
    *lock(&world.worktrees.on_branches) = BTreeMap::from([(worktree_of("t"), "refunds".to_owned()), (worktree_of("t-labels"), "labels".to_owned())]);
    world.git.plans("t", Planned::OwnWork(WORKTREE_ELSEWHERE.into()));
    world.update_to("t-labels", SECOND_UPDATED);
    command(&world.domain, user(), "accept-9", Command::AuthorizeMerge { authorization_id: "auth-9".into(),
        presentation_id: "d9".into(), pr_id: "pr9".into(), expected_head: OTHER.into(), method: MergeMethod::Squash, despite_pending_message: false });

    rounds(&world, &mut now(), ROUNDS).await;

    assert_eq!(world.merged(), [(9, SECOND_UPDATED.to_owned())], "{:?}", feedback(&world.domain));
    let requests: Vec<_> = lock(&world.git.state).requests.iter().filter(|request| request.head_ref == "labels").cloned().collect();
    assert!(!requests.is_empty() && requests.iter().all(|request| request.worktree == worktree_of("t-labels") && request.catches_up), "{requests:?}");
    assert_eq!(world.git.publications().iter().map(|(request, _)| request.worktree.clone()).collect::<Vec<_>>(), [worktree_of("t-labels")]);
    assert!(feedback(&world.domain).is_empty());
}

#[derive(Debug, Clone, Copy)]
enum Failure {
    NotMadeAgain,
    NoWorktree,
    Fetch,
    TooLong,
    PushRefused,
}

fn failing(failure: Failure) -> World {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    if matches!(failure, Failure::NotMadeAgain) {
        release_worktree(&world);
    }
    world.accept_first();
    if matches!(failure, Failure::NotMadeAgain | Failure::NoWorktree) {
        world.worktrees.missing.store(true, Ordering::SeqCst);
    }
    lock(&world.git.state).never_ends = matches!(failure, Failure::TooLong);
    for _ in 0..TRIES {
        match failure {
            Failure::Fetch => world.git.plans("t", Planned::Unavailable("git fetch failed: could not read from remote".into())),
            _ => world.update_to("t", UPDATED),
        }
    }
    if matches!(failure, Failure::PushRefused) {
        lock(&world.git.state).refused_push = Some("git push failed: denied".into());
    }
    world
}

const TRIES: usize = 6;

// spec: merge-queue/queue/what-keeps-failing-to-bring-an-accepted-pull-request-up-to-date-sends-it-back-after-6-tries
#[test]
fn what_keeps_an_accepted_pull_request_from_being_updated_is_tried_six_times_and_then_goes_back() {
    for (failure, reason) in [
        (Failure::NotMadeAgain, "the task has no worktree of its own"),
        (Failure::NoWorktree, "the task has no worktree of its own"),
        (Failure::Fetch, "could not read from remote"),
        (Failure::TooLong, "planning the update did not finish"),
        (Failure::PushRefused, "denied"),
    ] {
        alondra_core::clock::VirtualRuntime::new(1_000_000).unwrap().block_on(async {
            let world = failing(failure);
            let _ends = OpensAtTheEnd(world.git.too_long.clone());
            let mut merger = now();

            for _ in 1..TRIES {
                main_gains_a_commit(&world);
                rounds_out_of_time(&world, &mut merger, 1).await;
            }

            assert!(world.merged().is_empty() && accepted(&world.domain), "{failure:?}");
            assert!(feedback(&world.domain).is_empty() && told(&world.domain).is_empty(), "{failure:?}: {:?}", feedback(&world.domain));
            assert_eq!(status_of_seven(&world), (PrState::Open, HEAD.to_owned()));

            main_gains_a_commit(&world);
            rounds_out_of_time(&world, &mut merger, 1).await;
            assert_back_once(&world, "it could not be brought up to date with main after 6 tries: ");
            rounds(&world, &mut merger, ROUNDS).await;
            assert_back_once(&world, reason);
        });
    }
}

#[derive(Clone, Copy, Debug)]
enum Happens {
    MainGainsACommit,
    ChecksEnd,
    GithubAnswersAgain,
    DaemonStarts,
    UserPressesRetry,
}

// spec: merge-queue/queue/a-failed-try-to-bring-an-accepted-pull-request-up-to-date-is-repeated-when-something-happens
#[tokio::test]
async fn each_thing_that_can_change_the_answer_starts_one_more_try() {
    for happens in [Happens::MainGainsACommit, Happens::ChecksEnd, Happens::GithubAnswersAgain, Happens::DaemonStarts, Happens::UserPressesRetry] {
        let mut world = failing(Failure::Fetch);
        checks(&world, Checks::Pending);
        let mut merger = now();
        rounds(&world, &mut merger, ROUNDS).await;
        assert_eq!(fetches(&world), 1, "{happens:?}");

        match happens {
            Happens::MainGainsACommit => main_gains_a_commit(&world),
            Happens::ChecksEnd => checks(&world, Checks::Passed),
            Happens::GithubAnswersAgain => _ = world.github.answered_again.fetch_add(1, Ordering::SeqCst),
            Happens::DaemonStarts => {
                world = world.restart();
                merger = now();
            }
            Happens::UserPressesRetry => authorize(&world, "retry"),
        }
        rounds(&world, &mut merger, ROUNDS).await;

        assert_eq!(fetches(&world), 2, "{happens:?}");
        assert!(accepted(&world.domain) && feedback(&world.domain).is_empty(), "{happens:?}");
    }
}

// spec: merge-queue/queue/a-failed-try-to-bring-an-accepted-pull-request-up-to-date-is-not-repeated-because-time-passed
#[test]
fn a_day_in_which_nothing_happens_starts_no_other_try() {
    alondra_core::clock::VirtualRuntime::new(1_000_000).unwrap().block_on(async {
        let world = failing(Failure::Fetch);
        let mut merger = Merger::default();
        for _ in 0..24 * 60 {
            rounds(&world, &mut merger, 1).await;
            alondra_core::clock::advance(Duration::from_secs(60)).await;
        }

        assert_eq!(fetches(&world), 1);
        assert!(accepted(&world.domain) && feedback(&world.domain).is_empty() && told(&world.domain).is_empty());
    });
}

// spec: merge-queue/queue/a-task-whose-accepted-pull-request-could-not-be-brought-up-to-date-says-why-and-offers-to-try-again
#[tokio::test]
async fn the_screens_are_told_which_try_failed_and_why_until_it_no_longer_stands() {
    let world = failing(Failure::Fetch);
    let failed = || world.domain.ports().failed_updates().all();
    let mut changes = world.domain.ports().failed_updates().subscribe();
    let mut merger = now();

    tries(&world, &mut merger, 2).await;

    let standing = failed().remove(&PrId::from("pr")).unwrap();
    assert_eq!((standing.base.as_str(), standing.tries, standing.of), ("main", 2, 6));
    assert_eq!(standing.why.to_string(), "git fetch failed: could not read from remote");
    assert!(changes.has_changed().unwrap() && problems(&world.domain).is_empty());

    changes.mark_unchanged();
    tries(&world, &mut merger, 4).await;
    assert!(failed().is_empty() && changes.has_changed().unwrap());
    assert_back_once(&world, "after 6 tries");
}

fn fetches(world: &World) -> usize {
    lock(&world.git.state).requests.len()
}

fn checks(world: &World, now: Checks) {
    if let Some(Ok(status)) = lock(&world.github.statuses).get_mut(&7) {
        status.checks = now;
    }
}

fn main_gains_a_commit(world: &World) {
    if let Some(Ok(status)) = lock(&world.github.statuses).get_mut(&7) {
        let gained = status.base_head.as_deref().map_or(0, |tip| u64::from_str_radix(&tip[24..], 16).unwrap_or(0)) + 1;
        status.base_head = Some(format!("{gained:040x}"));
    }
}

/// Tries to bring pull request 7 up to date `count` times, each after main gained a commit.
async fn tries(world: &World, merger: &mut Merger, count: usize) {
    for _ in 0..count {
        main_gains_a_commit(world);
        rounds(world, merger, 1).await;
    }
}

fn authorize(world: &World, id: &str) {
    let state = world.domain.state().unwrap();
    let presentation_id = state.tasks[&TaskId::from("t")].final_presentation.clone().unwrap();
    command(&world.domain, user(), id, Command::AuthorizeMerge { authorization_id: id.into(), presentation_id,
        pr_id: "pr".into(), expected_head: HEAD.into(), method: MergeMethod::Squash, despite_pending_message: false });
}

// spec: merge-queue/queue/other-engine-merges-as-before
// spec: merge-queue/queue/what-keeps-failing-to-bring-an-accepted-pull-request-up-to-date-sends-it-back-after-6-tries
#[tokio::test]
async fn only_a_delivery_read_without_specs_merges_as_pushed_when_its_commit_cannot_be_read() {
    for read_at_delivery in [true, false] {
        let world = failing(Failure::Fetch);
        world.worktrees.unreadable.store(true, Ordering::SeqCst);
        let mut reading = world.domain.state().unwrap().tasks[&TaskId::from("t")].validation.reading_of(HEAD, false).unwrap().clone();
        reading.shared_ledger = None;
        reading.specs = !read_at_delivery;
        if !read_at_delivery {
            reading.base = None;
            reading.problems = vec!["Alondra could not read the commit".into()];
        }
        command(&world.domain, Actor::System, "read-at-delivery", Command::RecordCommitReading { task_id: "t".into(), reading });

        tries(&world, &mut now(), TRIES).await;

        match read_at_delivery {
            true => assert_eq!(world.merged(), [(7, HEAD.to_owned())]),
            false => assert_back_once(&world, "after 6 tries"),
        }
    }
}

// spec: merge-queue/queue/a-failure-that-passes-lets-the-pull-request-merge-without-the-node
#[tokio::test]
async fn a_failure_that_passes_before_the_sixth_try_lets_the_pull_request_merge() {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    for _ in 1..TRIES {
        world.git.plans("t", Planned::Unavailable("git fetch failed: could not read from remote".into()));
    }
    world.update_to("t", UPDATED);
    let mut merger = now();

    tries(&world, &mut merger, TRIES - 1).await;
    assert!(world.merged().is_empty() && world.git.publications().is_empty());
    main_gains_a_commit(&world);
    rounds(&world, &mut merger, 2).await;

    assert_eq!(world.merged(), [(7, UPDATED.to_owned())]);
    assert_only_told_to_clean_up(&world);
    assert!(feedback(&world.domain).is_empty() && problems(&world.domain).is_empty());
}

// spec: merge-queue/queue/a-conflict-that-only-appears-when-the-commits-are-replayed-goes-back-to-the-node
#[tokio::test]
async fn a_conflict_github_does_not_see_goes_back_with_its_files() {
    for released in [false, true] {
        let world = world(None, Duration::ZERO);
        world.first(&[BILLING]);
        world.accept_first();
        if released {
            release_worktree(&world);
        }
        world.git.plans("t", Planned::NotDerived { conflicted: vec!["src/refund.rs".into()] });

        rounds(&world, &mut now(), ROUNDS).await;

        assert_back_once(&world, ": it has conflicts with main in src/refund.rs: rebase its branch on main and resolve them.");
        assert!(world.git.publications().is_empty());
    }
}

// spec: merge-queue/queue/an-accepted-pull-request-that-does-not-clash-with-what-main-gained-is-merged-at-the-head-the-node-pushed
#[tokio::test]
async fn an_accepted_pull_request_that_does_not_clash_is_merged_at_the_head_the_node_pushed() {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    release_worktree(&world);
    world.main_changes(&[SHIPPING]);
    world.update_to("t", UPDATED);
    let cards = world.domain.state().unwrap().interactions.len();

    rounds(&world, &mut now(), ROUNDS).await;

    assert_eq!(world.merged(), [(7, HEAD.to_owned())]);
    assert!(world.domain.state().unwrap().branch_refreshes.is_empty() && lock(&world.git.state).requests.is_empty(), "no update was looked at");
    assert_eq!(ends_of_worktrees(&world), [Some(WorktreeEnd::ReleasedWhileIdle)]);
    assert!(world.suites.requests().is_empty() && feedback(&world.domain).is_empty());
    assert_eq!(world.domain.state().unwrap().interactions.len(), cards, "the user got no card");
}

// spec: merge-queue/queue/an-accepted-pull-request-that-does-not-clash-with-what-main-gained-is-merged-at-the-head-the-node-pushed
#[tokio::test]
async fn what_it_and_main_change_is_read_although_the_folder_of_its_task_is_gone() {
    for folder in [Folder::Deleted, Folder::DeletedOnceRead, Folder::OfAnotherRepository] {
        let world = world(None, Duration::ZERO);
        world.first(&[BILLING]);
        world.main_changes(&[SHIPPING]);
        world.update_to("t", UPDATED);
        world.accept_first();
        *lock(&world.worktrees.folder) = folder;

        rounds(&world, &mut now(), ROUNDS).await;

        assert_eq!(world.merged(), [(7, HEAD.to_owned())], "{folder:?}");
        assert!(world.domain.state().unwrap().branch_refreshes.is_empty() && lock(&world.git.state).requests.is_empty(), "{folder:?}: no update was looked at");
    }
}

const COMPOSITION: &str = "orders/checkout";

// spec: merge-queue/queue/an-accepted-pull-request-that-does-not-clash-with-main-is-brought-up-to-date-when-merging-it-would-leave-something-to-validate
#[tokio::test]
async fn a_pull_request_whose_merge_would_leave_something_to_validate_is_brought_up_to_date_and_goes_back_to_judge_it() {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.main_changes(&[SHIPPING]);
    world.merging_leaves(HEAD, Some(&[COMPOSITION]));
    world.accept_first();
    world.update_to("t", UPDATED);
    world.git.owes("t", UPDATED, owes_judgment(COMPOSITION));

    rounds(&world, &mut now(), ROUNDS).await;

    assert_eq!(world.merge_readings()[0], (HEAD.to_owned(), TIP.to_owned()));
    let publications = world.git.publications();
    assert_eq!(publications.iter().map(|(request, refresh)| (request.head.as_str(), refresh.new_head.as_str())).collect::<Vec<_>>(), [(HEAD, UPDATED)]);
    assert!(world.merged().is_empty(), "{:?}", world.merged());
    let told = feedback(&world.domain);
    assert!(told.len() == 1 && told[0].contains(COMPOSITION) && told[0].contains(UPDATED), "{told:?}");
    assert!(world.suites.requests().is_empty(), "no test ran");
}

// spec: merge-queue/queue/an-accepted-pull-request-that-does-not-clash-with-main-is-brought-up-to-date-when-merging-it-would-leave-something-to-validate
#[tokio::test]
async fn a_head_alondra_updated_is_not_merged_when_what_main_gained_since_leaves_something_to_validate() {
    let gate = open_gate();
    let world = world(Some(gate.clone()), Duration::ZERO);
    let _open = OpensAtTheEnd(gate.clone());
    world.first(&[BILLING]);
    world.accept_first();
    world.update_to("t", UPDATED);
    world.git.owes("t", UPDATED, owes_test(UNIT));
    world.suites.ends("t", passed(), Owed::default());
    let mut merger = now();
    until(&world, &mut merger, |world| world.suites.requests().len() == 1).await;

    world.main_changes(&[SHIPPING]);
    world.merging_leaves(UPDATED, Some(&[COMPOSITION]));
    world.update_to("t", OTHER);
    world.git.owes("t", OTHER, owes_judgment(COMPOSITION));
    gate.open();
    until(&world, &mut merger, |world| !world.merged().is_empty() || !feedback(&world.domain).is_empty()).await;

    assert!(world.merged().is_empty(), "{:?}", world.merged());
    assert_eq!(world.git.publications().last().map(|(_, refresh)| refresh.new_head.clone()).as_deref(), Some(OTHER));
    let told = feedback(&world.domain);
    assert!(told.len() == 1 && told[0].contains(COMPOSITION) && told[0].contains(OTHER), "{told:?}");
}

// spec: merge-queue/queue/what-a-merge-would-leave-to-validate-is-read-once-while-neither-side-moves
#[tokio::test]
async fn what_a_merge_leaves_is_read_once_while_the_pull_request_waits_for_a_check() {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.main_changes(&[SHIPPING]);
    world.accept_first();
    checks(&world, Checks::Pending);
    lock(&world.github.required).insert(7, Ok(vec!["CI".into()]));
    let mut merger = now();

    rounds(&world, &mut merger, 3).await;
    assert!(world.merged().is_empty());
    assert_eq!(world.merge_readings(), [(HEAD.to_owned(), TIP.to_owned())]);

    checks(&world, Checks::Passed);
    rounds(&world, &mut merger, 1).await;
    assert_eq!(world.merged(), [(7, HEAD.to_owned())]);
    assert_eq!(world.merge_readings().len(), 1);
}

// spec: merge-queue/queue/what-pull-request-7-and-main-change-decides-whether-it-is-brought-up-to-date
#[tokio::test]
async fn what_the_pull_request_and_main_change_decides_whether_it_is_brought_up_to_date() {
    const NOWHERE: &str = "tools/report.py";
    const METHODS: &str = "specs/probata.toml";
    for (pull_request, main, judged, updated) in [
        (BILLING, NOWHERE, false, false),
        (NOWHERE, BILLING, false, false),
        (NOWHERE, NOWHERE, false, false),
        (INVOICES, BILLING, false, false),
        (INVOICES, BILLING, true, true),
        (BILLING, METHODS, false, true),
        (METHODS, SHIPPING, false, true),
    ] {
        let world = world(None, Duration::ZERO);
        world.worktrees.judged.store(judged, Ordering::SeqCst);
        world.first(&[pull_request]);
        world.main_changes(&[main]);
        world.accept_first();
        world.update_to("t", UPDATED);

        rounds(&world, &mut now(), ROUNDS).await;

        let head = if updated { UPDATED } else { HEAD };
        assert_eq!(world.merged(), [(7, head.to_owned())], "{pull_request} against {main}, judged {judged}");
    }
}

/// Another pull request of task "t", from another branch, merged into "main".
fn merged_sibling(domain: &DomainRuntime) {
    let merged = "9".repeat(40);
    command(domain, Actor::Agent { agent_id: "a".into() }, "register-sibling", Command::RegisterPr {
        task_id: "t".into(), pr_id: "sibling".into(), host: "github.com".into(), repository: "owner/repo".into(),
        number: 6, head: merged.clone(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: Some("parser".into()), worktree: None,
    });
    command(domain, Actor::System, "sibling-merged", Command::ObservePrState {
        pr_id: "sibling".into(), head: merged.clone(), base: "main".into(), state: PrState::Merged, merged_head: Some(merged.clone()),
    });
}

#[derive(Debug, Clone, Copy)]
enum Doubt {
    MainUnreadable,
    MergeUnreadable,
    ValidationUnknown,
    DerivedConflict,
    CarriesMerged,
}

// spec: merge-queue/queue/a-pull-request-that-shares-no-component-with-main-is-still-brought-up-to-date-when-it-cannot-be-told-it-is-safe
// spec: merge-queue/queue/the-log-says-what-made-a-pull-request-be-brought-up-to-date
#[test]
fn a_pull_request_that_cannot_be_told_to_be_safe_is_brought_up_to_date_and_the_log_says_why() {
    let cases = [
        (Doubt::MainUnreadable, Some("what main gained could not be read")),
        (Doubt::MergeUnreadable, Some("what merging it into main would leave to validate could not be read")),
        (Doubt::ValidationUnknown, Some("what is left to validate at its head is not known")),
        (Doubt::DerivedConflict, Some("GitHub reports that it conflicts with main")),
        (Doubt::CarriesMerged, None),
    ];
    for (doubt, why) in cases {
        alondra_core::clock::VirtualRuntime::new(1_000_000).unwrap().block_on(async {
            let world = world(None, Duration::ZERO);
            world.first(&[SHIPPING]);
            world.update_to("t", UPDATED);
            match doubt {
                Doubt::MainUnreadable => world.worktrees.main_unreadable.store(true, Ordering::SeqCst),
                Doubt::MergeUnreadable => world.merging_leaves(HEAD, None),
                Doubt::ValidationUnknown => {
                    let mut reading = world.domain.state().unwrap().tasks[&TaskId::from("t")].validation.reading_of(HEAD, false).unwrap().clone();
                    reading.owed = vec![ValidationItem { subject: "shipping/label [unit]".into(), kind: ValidationKind::Suite, inputs: "i".into() }];
                    command(&world.domain, Actor::System, "owed-reading", Command::RecordCommitReading { task_id: "t".into(), reading });
                }
                Doubt::DerivedConflict => {
                    if let Some(Ok(status)) = lock(&world.github.statuses).get_mut(&7) {
                        status.merge_state = MergeState::Conflicting;
                    }
                }
                Doubt::CarriesMerged => {
                    merged_sibling(&world.domain);
                    world.git.plans("t", Planned::NotStacked);
                }
            }
            world.accept_first();
            let log = alondra_foundation::log::record_run();

            rounds(&world, &mut now(), ROUNDS).await;

            assert_eq!(World::why(&log.lines(), HEAD), Vec::from_iter(why), "{doubt:?}");
            assert_eq!(world.merged().iter().filter(|(number, _)| *number == 7).collect::<Vec<_>>(), [&(7, UPDATED.to_owned())], "{doubt:?}");
        });
    }
}

// spec: merge-queue/queue/the-log-says-what-made-a-pull-request-be-brought-up-to-date
#[test]
fn the_line_names_the_components_or_the_file_that_made_the_pull_request_be_brought_up_to_date() {
    for (main, why) in [
        (&[BILLING, SHIPPING][..], "it and main both change billing, shipping"),
        (&["specs/probata.toml"][..], "specs/probata.toml says how every check runs"),
    ] {
        alondra_core::clock::VirtualRuntime::new(1_000_000).unwrap().block_on(async {
            let world = world(None, Duration::ZERO);
            world.first(&[BILLING, SHIPPING]);
            world.main_changes(main);
            world.accept_first();
            world.update_to("t", UPDATED);
            let log = alondra_foundation::log::record_run();

            rounds(&world, &mut now(), ROUNDS).await;

            assert_eq!(World::why(&log.lines(), HEAD), [why]);
        });
    }
}

// spec: merge-queue/queue/the-log-says-what-made-a-pull-request-be-brought-up-to-date
#[test]
fn the_line_names_what_the_merge_would_leave_to_validate() {
    let many: Vec<String> = (0..12).map(|number| format!("orders/rule-{number}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    for (left, why) in [
        (&[COMPOSITION][..], "merging it into main would leave orders/checkout to validate".to_owned()),
        (&many[..], format!("merging it into main would leave {} and 2 more to validate", many[..10].join(", "))),
    ] {
        alondra_core::clock::VirtualRuntime::new(1_000_000).unwrap().block_on(async {
            let world = world(None, Duration::ZERO);
            world.first(&[BILLING]);
            world.main_changes(&[SHIPPING]);
            world.merging_leaves(HEAD, Some(left));
            world.accept_first();
            world.update_to("t", UPDATED);
            let log = alondra_foundation::log::record_run();

            rounds(&world, &mut now(), ROUNDS).await;

            assert_eq!(World::why(&log.lines(), HEAD), [why]);
        });
    }
}

// spec: merge-queue/queue/a-pull-request-already-brought-up-to-date-is-looked-at-against-only-what-main-gained-after-that
#[tokio::test]
async fn a_pull_request_already_brought_up_to_date_is_looked_at_against_only_what_main_gained_after() {
    for (after, head) in [(SHIPPING, UPDATED), (BILLING, OTHER)] {
        let gate = open_gate();
        let world = world(Some(gate.clone()), Duration::ZERO);
        let _open = OpensAtTheEnd(gate.clone());
        world.first(&[BILLING]);
        world.accept_first();
        world.update_to("t", UPDATED);
        world.git.owes("t", UPDATED, owes_test(UNIT));
        world.suites.ends("t", passed(), Owed::default());
        let mut merger = now();
        until(&world, &mut merger, |world| world.suites.requests().len() == 1).await;

        world.main_changes(&[after]);
        world.update_to("t", OTHER);
        gate.open();
        until(&world, &mut merger, |world| !world.merged().is_empty()).await;

        assert_eq!(world.merged(), [(7, head.to_owned())], "{after}");
    }
}

// spec: merge-queue/queue/the-log-says-why-a-pull-request-was-merged-without-being-brought-up-to-date
#[test]
fn the_line_that_asks_for_the_merge_says_why_the_pull_request_was_not_brought_up_to_date() {
    let unread = "Probata does not read the specs of its project";
    let clear = "nothing main gained clashes with it";
    for (case, reason) in [("release", "it targets release, not the default branch main"), ("other engine", unread), ("no settings", unread), ("clear", clear), ("clashes", "")] {
        alondra_core::clock::VirtualRuntime::new(1_000_000).unwrap().block_on(async {
            let world = world(None, Duration::ZERO);
            world.worktrees.other_engine.store(case == "other engine", Ordering::SeqCst);
            world.worktrees.without_settings.store(case == "no settings", Ordering::SeqCst);
            world.first(&[BILLING]);
            if case == "clear" {
                world.main_changes(&[SHIPPING]);
            }
            if case == "release" {
                targets_release(&world);
            }
            world.accept_first();
            let log = alondra_foundation::log::record_run();

            rounds(&world, &mut now(), ROUNDS).await;

            assert_eq!(world.merged(), [(7, HEAD.to_owned())], "{case}");
            let lines: Vec<String> = log.lines().into_iter().filter(|line| line.contains("asked GitHub to merge") && line.contains("owner/repo/pull/7") && line.contains(HEAD)).collect();
            let [line] = &lines[..] else { panic!("{case}: one line expected: {lines:?}") };
            match reason {
                "" => assert!(!line.contains("not brought up to date"), "{line}"),
                reason => assert!(line.ends_with(&format!("it was not brought up to date because {reason}")), "{line}"),
            }
        });
    }
}

// spec: merge-queue/queue/other-branch-merges-as-pushed
#[tokio::test]
async fn a_pull_request_into_another_branch_that_conflicts_with_nothing_is_merged_as_the_node_pushed_it() {
    let world = not_updatable(Obstacle::OtherBase, MergeState::Other);
    let mut merger = now();

    rounds(&world, &mut merger, ROUNDS).await;

    assert_eq!(world.merged(), [(7, HEAD.to_owned())]);
    assert!(world.git.publications().is_empty() && world.domain.state().unwrap().branch_refreshes.is_empty());
    assert_only_told_to_clean_up(&world);
    assert!(feedback(&world.domain).is_empty() && problems(&world.domain).is_empty());
}

// spec: merge-queue/queue/released-worktree-is-made-again-for-a-conflict
#[tokio::test]
async fn an_accepted_pull_request_that_conflicts_only_in_derived_files_is_merged_from_its_worktree_made_again() {
    let world = not_updatable(Obstacle::ReleasedWorktree, MergeState::Conflicting);
    world.update_to("t", UPDATED);
    let mut merger = now();

    rounds(&world, &mut merger, ROUNDS).await;

    let state = world.domain.state().unwrap();
    assert_eq!(state.tasks[&TaskId::from("t")].worktrees.values().map(|worktree| worktree.branch.as_deref()).collect::<Vec<_>>(), [Some("refunds")]);
    assert_eq!(world.git.publications().iter().map(|(request, _)| request.worktree.clone()).collect::<Vec<_>>(), [worktree_of("t")]);
    assert_eq!(world.merged(), [(7, UPDATED.to_owned())]);
    assert_only_told_to_clean_up(&world);
    assert!(feedback(&world.domain).is_empty() && problems(&world.domain).is_empty());
}

fn worktrees_of(world: &World) -> Vec<(String, Option<String>, Option<WorktreeEnd>)> {
    world.domain.state().unwrap().tasks[&TaskId::from("t")].worktrees.iter().map(|(path, worktree)| (path.clone(), worktree.branch.clone(), worktree.end)).collect()
}

fn ends_of_worktrees_of(world: &World, task: &str) -> Vec<Option<WorktreeEnd>> {
    world.domain.state().unwrap().tasks[&TaskId::from(task)].worktrees.values().map(|worktree| worktree.end).collect()
}

fn ends_of_worktrees(world: &World) -> Vec<Option<WorktreeEnd>> {
    world.domain.state().unwrap().tasks[&TaskId::from("t")].worktrees.values().map(|worktree| worktree.end).collect()
}

/// Pull request 7 brought up to date at `UPDATED` and given back for a judgment that expired there,
/// which the node settled before delivering that same commit again; its worktree was released since.
async fn delivered_again_at_the_updated_head() -> World {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    world.update_to("t", UPDATED);
    world.git.owes("t", UPDATED, owes_judgment("billing/refund-in-part [agent]"));
    rounds(&world, &mut now(), 2).await;
    assert_eq!(feedback(&world.domain).len(), 1);
    world.git.owes("t", UPDATED, Owed::default());
    deliver_again(&world, UPDATED);
    release_worktree(&world);
    accept_again(&world, UPDATED);
    world
}

fn target_at(head: &str) -> Vec<DeliveryTarget> {
    vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: head.into() }]
}

/// The node of task "t" presents pull request 7 again at `head`, with nothing left to validate there.
fn deliver_again(world: &World, head: &str) {
    let state = world.domain.state().unwrap();
    let reading = CommitReading { commit: head.into(), ..state.tasks[&TaskId::from("t")].validation.reading(HEAD).unwrap().clone() };
    command(&world.domain, Actor::System, "reading-again", Command::RecordCommitReading { task_id: "t".into(), reading });
    command(&world.domain, Actor::Agent { agent_id: "a".into() }, "present-again", Command::PresentResult {
        checklist: vec![], attachments: vec![], task_id: "t".into(), interaction_id: "again".into(), body: "Ready again".into(),
        targets: target_at(head), is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the change", &[], true),
    });
    observe_verdict(&world.domain, "pr", head, MergeVerdict::mergeable());
}

fn accept_again(world: &World, head: &str) {
    command(&world.domain, user(), "accept-again", Command::AcceptDelivery { presentation_id: "again".into(), targets: target_at(head) });
}

// spec: merge-queue/queue/a-pull-request-delivered-again-with-nothing-left-to-validate-is-merged-although-its-worktree-was-released
#[tokio::test]
async fn a_pull_request_delivered_again_at_the_updated_head_is_merged_with_its_worktree_released() {
    let world = delivered_again_at_the_updated_head().await;
    let told_before = told(&world.domain).len();
    world.git.readings();

    rounds(&world, &mut now(), 2).await;

    assert_eq!(world.merged(), [(7, UPDATED.to_owned())]);
    assert!(world.git.readings().is_empty(), "what the delivery already read is not read again");
    assert_eq!(ends_of_worktrees(&world), [Some(WorktreeEnd::ReleasedWhileIdle)]);
    let told = told(&world.domain);
    assert!(told[told_before..].iter().all(|message| message.contains("is finished and is closing")), "{told:?}");
}

/// Pull request 7 accepted and brought up to date at `UPDATED`, whose worktree was released before
/// Alondra read what that head lacks.
async fn released_before_the_updated_head_was_read() -> World {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    let system = |id: &str, step: Command| command(&world.domain, Actor::System, id, step);
    system("planned", Command::RecordBranchRefresh { pr_id: "pr".into(), from_head: HEAD.into(), to_head: UPDATED.into() });
    system("pushed", Command::ObservePrState { pr_id: "pr".into(), head: UPDATED.into(), base: "main".into(), state: PrState::Open, merged_head: None });
    system("settled", Command::SettleBranchRefresh { pr_id: "pr".into() });
    report(&world.github, 7, UPDATED);
    release_worktree(&world);
    world
}

// spec: merge-queue/queue/a-worktree-released-before-the-updated-head-was-read-is-made-again-to-read-it
#[tokio::test]
async fn an_updated_head_is_read_in_the_worktree_made_again_and_never_in_the_main_checkout() {
    let world = released_before_the_updated_head_was_read().await;
    assert_eq!(ends_of_worktrees(&world), [Some(WorktreeEnd::ReleasedWhileIdle)]);
    let kept_while_read = Arc::new(Mutex::new(None));
    let (domain, kept) = (world.domain.clone(), kept_while_read.clone());
    lock(&world.git.state).on_reading = Some(Box::new(move || {
        *lock(&kept) = Some(domain.ports().branch_update_claims().use_worktree(&domain.state().unwrap(), &"t".into()));
    }));

    rounds(&world, &mut now(), 2).await;

    assert_eq!(*lock(&kept_while_read), Some(true), "the worktree is not released while it is read");
    assert_eq!(world.git.readings(), [(worktree_of("t"), UPDATED.to_owned())]);
    assert_eq!(ends_of_worktrees(&world), [None]);
    assert_eq!(world.merged(), [(7, UPDATED.to_owned())]);
    assert_only_told_to_clean_up(&world);
    assert!(feedback(&world.domain).is_empty());
}

// spec: merge-queue/queue/an-updated-head-with-no-worktree-to-read-it-in-goes-back-to-the-node-saying-so
#[tokio::test]
async fn an_updated_head_with_no_worktree_to_read_it_in_goes_back_saying_so() {
    let world = released_before_the_updated_head_was_read().await;
    world.worktrees.missing.store(true, Ordering::SeqCst);

    rounds(&world, &mut now(), 2).await;

    let handed_back = feedback(&world.domain);
    assert_eq!(handed_back.len(), 1, "{handed_back:?}");
    assert!(handed_back[0].contains(UPDATED) && handed_back[0].contains("could not read") && handed_back[0].contains("the task has no worktree"), "{}", handed_back[0]);
    assert!(world.git.readings().is_empty() && world.merged().is_empty());
}

// spec: merge-queue/queue/not-updatable-with-conflict-goes-back
#[tokio::test]
async fn a_pull_request_that_cannot_be_brought_up_to_date_and_conflicts_goes_back_to_the_node() {
    for obstacle in [Obstacle::DirtyWorktree, Obstacle::WorktreeElsewhere, Obstacle::NoWorktree, Obstacle::ReleasedWorktree, Obstacle::PushRefused, Obstacle::OtherBase] {
        let world = not_updatable(obstacle, MergeState::Conflicting);
        if matches!(obstacle, Obstacle::ReleasedWorktree) {
            world.git.plans("t", Planned::NotDerived { conflicted: vec!["crates/billing/src/lib.rs".into()] });
        }
        let base = if matches!(obstacle, Obstacle::OtherBase) { "release" } else { "main" };
        let mut merger = now();

        rounds(&world, &mut merger, 1).await;

        let handed_back = feedback(&world.domain);
        assert_eq!(handed_back.len(), 1, "{obstacle:?}: {handed_back:?}");
        assert!(handed_back[0].contains(&format!(": it has conflicts with {base}: rebase its branch on {base} and resolve them.")), "{obstacle:?}: {}", handed_back[0]);
        assert!(world.merged().is_empty(), "{obstacle:?}");
        let status = lock(&world.github.statuses)[&7].clone().unwrap();
        assert_eq!((status.state, status.head.as_str()), (PrState::Open, HEAD), "{obstacle:?}");
        assert_no_update_left(&world, obstacle);
    }
}

// spec: merge-queue/queue/merged-only-at-the-head-it-checked
#[tokio::test]
async fn the_merge_request_names_the_head_alondra_checked_and_a_head_pushed_after_it_is_not_merged() {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    world.update_to("t", UPDATED);
    let mut merger = now();
    rounds(&world, &mut merger, 1).await;
    assert!(world.merged().is_empty(), "brought up to date, not merged yet");
    let github = world.github.clone();
    *lock(&world.github.before_merge) = Some(Box::new(move || report(&github, 7, OTHER)));

    rounds(&world, &mut merger, 2).await;

    assert_eq!(lock(&world.github.merge_requests)[0], (7, UPDATED.to_owned()), "the request names the head Alondra checked, not the one pushed after it");
    assert!(world.merged().is_empty(), "{:?}", world.merged());
    assert_eq!(world.github.statuses.lock().unwrap()[&7].as_ref().unwrap().state, PrState::Open);
}

// spec: merge-queue/queue/disjoint-merge-without-waiting
#[tokio::test]
async fn pull_requests_that_do_not_clash_are_merged_while_the_test_of_another_still_runs() {
    let gate = open_gate();
    let world = world(Some(gate.clone()), Duration::ZERO);
    let _open = OpensAtTheEnd(gate.clone());
    world.first(&[BILLING]);
    world.second(&[SHIPPING]);
    world.accept_first();
    world.accept_second();
    world.update_to("t", UPDATED);
    world.update_to("t8", SECOND_UPDATED);
    world.git.owes("t", UPDATED, owes_test(UNIT));
    world.suites.ends("t", passed(), Owed::default());
    let mut merger = now();

    until(&world, &mut merger, |world| world.merged().contains(&(8, SECOND.to_owned())) && !world.suites.requests().is_empty()).await;

    assert_eq!(world.merged(), [(8, SECOND.to_owned())], "the pull request of billing is still waiting for its test");
    assert!(!world.git.publications().iter().any(|(request, _)| request.worktree == worktree_of("t8")), "pull request 8 stays as pushed");
    gate.open();
    until(&world, &mut merger, |world| world.merged().len() == 2).await;
    assert_eq!(world.merged()[1], (7, UPDATED.to_owned()));
}

// spec: merge-queue/queue/pull-requests-that-do-not-clash-do-not-wait-for-each-other-although-their-worktrees-were-released
#[tokio::test]
async fn pull_requests_that_do_not_clash_do_not_wait_although_their_worktrees_were_released() {
    let gate = open_gate();
    let world = world(Some(gate.clone()), Duration::ZERO);
    let _open = OpensAtTheEnd(gate.clone());
    world.first(&[BILLING]);
    world.second(&[SHIPPING]);
    world.accept_first();
    world.accept_second();
    release_worktree(&world);
    release_worktree_of(&world, "t8", "shipping-fix");
    world.update_to("t", UPDATED);
    world.update_to("t8", SECOND_UPDATED);
    world.git.owes("t", UPDATED, owes_test(UNIT));
    world.suites.ends("t", passed(), Owed::default());
    let mut merger = now();

    until(&world, &mut merger, |world| !world.merged().is_empty() && !world.suites.requests().is_empty()).await;

    assert_eq!(world.merged(), [(8, SECOND.to_owned())], "the test of pull request 7 still runs");
    assert_eq!(ends_of_worktrees_of(&world, "t8"), [Some(WorktreeEnd::ReleasedWhileIdle)]);
    gate.open();
    until(&world, &mut merger, |world| world.merged().len() == 2).await;
}

// spec: merge-queue/queue/same-component-in-acceptance-order
#[tokio::test]
async fn pull_requests_that_change_the_same_component_enter_in_the_order_they_were_accepted() {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.second(&[BILLING]);
    world.accept_second();
    world.accept_first();
    world.update_to("t8", SECOND_UPDATED);
    world.update_to("t", UPDATED);
    world.git.owes("t", UPDATED, owes_test(UNIT));
    world.suites.ends("t", passed(), Owed::default());
    let mut merger = now();

    until(&world, &mut merger, |world| world.merged().len() == 2).await;

    assert_eq!(world.merged(), [(8, SECOND_UPDATED.to_owned()), (7, UPDATED.to_owned())]);
    let events = world.events();
    let first_plan_of_seven = events.iter().position(|event| event.starts_with("plan t after")).unwrap();
    assert_eq!(events[first_plan_of_seven], "plan t after 1 merged", "pull request 7 is brought up to date with the main that holds pull request 8: {events:?}");
    assert_eq!(world.suites.requests().len(), 1);
    assert_eq!(world.suites.requests()[0].head, UPDATED);
}

// spec: merge-queue/queue/dependent-component-in-acceptance-order
#[tokio::test]
async fn a_pull_request_that_changes_a_component_with_a_judgment_on_another_waits_for_it() {
    let world = world(None, Duration::ZERO);
    world.worktrees.judged.store(true, Ordering::SeqCst);
    world.first(&[BILLING]);
    world.second(&[INVOICES]);
    world.accept_first();
    world.accept_second();
    world.update_to("t", UPDATED);
    world.update_to("t8", SECOND_UPDATED);
    let mut merger = now();

    until(&world, &mut merger, |world| world.merged().len() == 2).await;

    assert_eq!(world.merged(), [(7, UPDATED.to_owned()), (8, SECOND_UPDATED.to_owned())]);
    assert!(world.events().iter().any(|event| event == "plan t8 after 1 merged"), "{:?}", world.events());
    assert!(!world.events().iter().any(|event| event == "plan t8 after 0 merged"), "{:?}", world.events());
}

// spec: merge-queue/queue/order-survives-a-restart
#[tokio::test]
async fn after_a_restart_the_pull_request_accepted_first_is_still_merged_first() {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.second(&[BILLING]);
    world.accept_second();
    world.accept_first();
    let world = world.restart();
    let mut restarted = now();

    rounds(&world, &mut restarted, 6).await;

    assert_eq!(world.merged().first().map(|(number, _)| *number), Some(8), "{:?}", world.merged());
}

// spec: merge-queue/queue/other-engine-merges-as-before
#[tokio::test]
async fn a_project_of_the_other_engine_is_merged_at_the_head_the_node_pushed_without_being_brought_up_to_date() {
    let world = world(None, Duration::ZERO);
    world.worktrees.other_engine.store(true, Ordering::SeqCst);
    world.first(&[BILLING]);
    world.accept_first();
    world.update_to("t", UPDATED);
    let mut merger = now();

    rounds(&world, &mut merger, 3).await;

    assert_eq!(world.merged(), [(7, HEAD.to_owned())]);
    assert!(world.git.publications().is_empty() && world.suites.requests().is_empty());
    assert!(world.domain.state().unwrap().branch_refreshes.is_empty(), "no branch update is recorded");
}

// spec: merge-queue/expired-suites/expired-suite-runs-without-the-node
// spec: merge-queue/boundary/runs-only-in-the-task-worktree
#[tokio::test]
async fn an_expired_test_is_run_without_the_node_and_the_pull_request_is_merged_at_the_same_head() {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    world.update_to("t", UPDATED);
    world.git.owes("t", UPDATED, owes_test(UNIT));
    world.suites.ends("t", passed(), Owed::default());
    let tasks = world.domain.state().unwrap().tasks.len();
    let cards = world.domain.state().unwrap().interactions.len();
    let mut merger = now();

    until(&world, &mut merger, |world| !world.merged().is_empty()).await;

    assert_eq!(world.suites.requests(), [request_of("t", UPDATED)]);
    let publications = world.git.publications();
    assert_eq!(publications.len(), 1, "only the branch update is pushed");
    assert_eq!((publications[0].0.head_ref.as_str(), publications[0].1.new_head.as_str()), ("refunds", UPDATED));
    assert_eq!(world.merged(), [(7, UPDATED.to_owned())]);
    assert!(feedback(&world.domain).is_empty());
    assert_only_told_to_clean_up(&world);
    assert_eq!(world.domain.state().unwrap().interactions.len(), cards, "the user got no card");
    assert_eq!(world.domain.state().unwrap().tasks.len(), tasks, "no task was created");
    assert!(accepted(&world.domain));
}

async fn back_to_the_node(ran: Ran, after: Owed) -> (World, String) {
    back_to_the_node_after(vec![ran], after).await
}

/// Each run leaves `after` owed; the pull request goes back once, after the last of them.
async fn back_to_the_node_after(runs: Vec<Ran>, after: Owed) -> (World, String) {
    let expected = runs.len();
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    world.update_to("t", UPDATED);
    world.git.owes("t", UPDATED, owes_test(UNIT));
    for ran in runs {
        world.suites.ends("t", ran, after.clone());
    }
    let mut merger = now();
    until(&world, &mut merger, |world| !feedback(&world.domain).is_empty()).await;
    rounds(&world, &mut merger, 2).await;
    assert_eq!(world.suites.requests(), vec![request_of("t", UPDATED); expected], "how often the tests ran");
    let handed_back = feedback(&world.domain);
    assert_eq!(handed_back.len(), 1, "{handed_back:?}");
    assert!(world.merged().is_empty());
    assert_eq!(world.git.publications().len(), 1, "only the update was pushed: the branch stays where the update left it");
    assert_eq!(status_of_seven(&world), (PrState::Open, UPDATED.to_owned()));
    let events = world.events();
    let at = |event: &str| events.iter().position(|each| each == event);
    assert!(at("end t").is_some() && at("end t") < at("publish t"), "the update is pushed once its tests ended: {events:?}");
    let body = handed_back[0].clone();
    (world, body)
}

// spec: merge-queue/expired-suites/failed-suite-goes-back
#[tokio::test]
async fn a_failed_test_goes_back_to_the_node_with_what_its_runner_said() {
    let (_world, told) = back_to_the_node(not_passed(UNIT, Unmet::Failed, "refunds::partial failed"), owes_test(UNIT)).await;
    assert!(told.contains("billing/refund-in-part [unit] failed after its branch was brought up to date with main") && told.contains("refunds::partial failed"), "{told}");
}

// spec: merge-queue/expired-suites/timed-out-suite-goes-back
// spec: merge-queue/expired-suites/tests-the-repository-s-bazel-runner-stops-at-their-time-limit-go-back-at-once
#[tokio::test]
async fn a_test_that_ran_out_of_time_goes_back_to_the_node_naming_its_method() {
    let (_world, told) = back_to_the_node(not_passed("unit/tests", Unmet::TimedOut, "no answer within 1800s: stopped"), owes_test(UNIT)).await;
    assert!(told.contains("tests of the runner unit ran out of their time limit after its branch was brought up to date with main"), "{told}");
}

// spec: merge-queue/expired-suites/unstartable-suite-goes-back
#[tokio::test]
async fn a_test_without_a_result_in_three_runs_goes_back_to_the_node_with_the_last_reason() {
    for reason in ["cannot run extensions/unit: No such file", CUT] {
        let runs = vec![not_passed("unit", Unmet::NotRun, "an earlier reason"), Ran::Unavailable("another reason".into()), not_passed("unit", Unmet::NotRun, reason)];
        let (_world, told) = back_to_the_node_after(runs, owes_test(UNIT)).await;
        assert!(told.contains("tests of the runner unit could not be run after 3 tries") && told.contains(reason) && !told.contains("earlier reason"), "{told}");
    }
}

// spec: merge-queue/expired-suites/a-run-cut-without-a-result-is-run-again-and-the-pull-request-merges
#[test]
fn a_run_cut_without_a_result_runs_again_and_the_accepted_merge_goes_on() {
    alondra_core::clock::VirtualRuntime::new(1_000_000).unwrap().block_on(async {
        let world = world(None, Duration::ZERO);
        world.first(&[BILLING]);
        world.accept_first();
        world.update_to("t", UPDATED);
        world.git.owes("t", UPDATED, owes_test(UNIT));
        world.suites.ends("t", not_passed("unit", Unmet::NotRun, CUT), owes_test(UNIT));
        world.suites.ends("t", passed(), Owed::default());
        let cards = world.domain.state().unwrap().interactions.len();
        let log = alondra_foundation::log::record_run();
        let mut merger = now();

        until(&world, &mut merger, |world| !world.merged().is_empty()).await;

        assert_eq!(world.suites.requests(), [request_of("t", UPDATED), request_of("t", UPDATED)]);
        assert_eq!(world.merged(), [(7, UPDATED.to_owned())]);
        assert!(feedback(&world.domain).is_empty() && accepted(&world.domain));
        assert_only_told_to_clean_up(&world);
        assert_eq!(world.domain.state().unwrap().interactions.len(), cards, "the user got no card");
        let said: Vec<String> = log.lines().into_iter().filter(|line| line.contains("try 1 of 3")).collect();
        assert!(said.len() == 1 && said[0].contains(" pr left no result") && said[0].contains(CUT), "{said:?}");
    });
}

// spec: merge-queue/expired-suites/a-test-that-fails-beside-one-left-without-a-result-goes-back-at-once
#[tokio::test]
async fn a_failed_test_goes_back_at_once_although_another_was_left_without_a_result() {
    let failed = FailedTest { check: UNIT.into(), why: Unmet::Failed, detail: "refunds::partial failed".into() };
    let cut = FailedTest { check: "slow".into(), why: Unmet::NotRun, detail: CUT.into() };
    let (_world, told) = back_to_the_node(Ran::Tested(vec![cut, failed]), owes_test(UNIT)).await;
    assert!(told.contains("billing/refund-in-part [unit] failed") && told.contains("tests of the runner slow could not be run"), "{told}");
}

// spec: merge-queue/expired-suites/expired-judgment-goes-back
#[tokio::test]
async fn what_someone_has_to_judge_goes_back_to_the_node_after_the_tests_ran() {
    for named in ["billing/refund-in-part [agent]", "billing/refund-screen [capture]", "billing/refunds"] {
        let (world, told) = back_to_the_node(passed(), owes_judgment(named)).await;
        assert_eq!(world.suites.requests().len(), 1, "the test ran before the judgment went back");
        assert!(told.contains(named) && told.contains(UPDATED) && told.contains("there is nothing to commit") && !told.contains(UNIT), "{told}");
    }
}

// spec: merge-queue/expired-suites/passes-are-shared-before-the-push
#[tokio::test]
async fn the_passes_of_an_updated_branch_reach_origin_before_the_branch_does() {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    world.update_to("t", UPDATED);
    world.git.owes("t", UPDATED, owes_test(UNIT));
    world.suites.ends("t", passed(), unshared());
    world.suites.ends("t", Ran::Shared(None), Owed::default());
    let mut merger = now();

    until(&world, &mut merger, |world| !world.merged().is_empty()).await;

    let events: Vec<String> = world.events().into_iter().filter(|event| !event.starts_with("plan")).collect();
    assert_eq!(events, ["start t", "end t", "share t", "publish t"]);
    assert_eq!(world.suites.requests(), [request_of("t", UPDATED)], "the test ran once, at the head that was pushed after it");
    assert_eq!(world.git.publications().len(), 1);
    assert_eq!(world.merged(), [(7, UPDATED.to_owned())]);
    assert_only_told_to_clean_up(&world);
}

// spec: merge-queue/queue/what-keeps-failing-to-bring-an-accepted-pull-request-up-to-date-sends-it-back-after-6-tries
#[tokio::test]
async fn an_update_whose_push_is_refused_after_its_tests_passed_leaves_the_worktree_at_the_head_of_the_pull_request() {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    world.update_to("t", UPDATED);
    world.git.owes("t", UPDATED, owes_test(UNIT));
    world.suites.ends("t", passed(), Owed::default());
    lock(&world.git.state).refused_push = Some("git push failed: denied".into());
    let mut merger = now();

    until(&world, &mut merger, |world| !world.git.publications().is_empty()).await;

    assert_eq!(world.checked_out("t").as_deref(), Some(HEAD));
    assert_eq!(world.update_of_seven(), Some(BranchRefreshState::Dropped));
    assert_eq!(status_of_seven(&world), (PrState::Open, HEAD.to_owned()));
    assert!(accepted(&world.domain) && feedback(&world.domain).is_empty(), "it is tried again");
}

#[tokio::test]
async fn an_update_whose_pull_request_the_user_sends_back_while_its_tests_run_is_pushed_for_the_node_to_go_on_from() {
    let gate = open_gate();
    let world = world(Some(gate.clone()), Duration::ZERO);
    let _open = OpensAtTheEnd(gate.clone());
    world.first(&[BILLING]);
    world.accept_first();
    world.update_to("t", UPDATED);
    world.git.owes("t", UPDATED, owes_test(UNIT));
    let mut merger = now();
    until(&world, &mut merger, |world| world.suites.requests().len() == 1).await;
    assert_eq!(status_of_seven(&world), (PrState::Open, HEAD.to_owned()));

    command(&world.domain, user(), "changes", Command::SubmitFeedback { merge_failure: None, attachments: vec![], presentation_id: "d".into(),
        targets: target_at(HEAD), body: "One more fix".into(), instruction: Instruction::Changes });
    rounds(&world, &mut merger, 1).await;

    assert_eq!(status_of_seven(&world), (PrState::Open, UPDATED.to_owned()));
    assert_eq!(world.checked_out("t").as_deref(), Some(UPDATED));
    assert_eq!(world.update_of_seven(), Some(BranchRefreshState::Settled));
    assert!(world.merged().is_empty());
}

// spec: merge-queue/expired-suites/results-reach-origin-later
#[tokio::test]
async fn results_that_did_not_reach_origin_are_shared_again_without_running_the_tests_again() {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    world.update_to("t", UPDATED);
    world.git.owes("t", UPDATED, owes_test(UNIT));
    world.suites.ends("t", passed(), unshared());
    world.suites.ends("t", Ran::Shared(Some("push refused".into())), unshared());
    world.suites.ends("t", Ran::Shared(None), Owed::default());
    let mut merger = now();

    until(&world, &mut merger, |world| !world.merged().is_empty()).await;

    assert_eq!(world.merged(), [(7, UPDATED.to_owned())]);
    assert_eq!(world.suites.requests().len(), 1, "the tests ran once");
    assert_eq!(lock(&world.suites.shares).len(), 2);
    assert_only_told_to_clean_up(&world);
}

// spec: merge-queue/expired-suites/results-never-reach-origin
#[tokio::test]
async fn results_that_never_reach_origin_send_the_pull_request_back_after_six_tries() {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    world.update_to("t", UPDATED);
    world.git.owes("t", UPDATED, owes_test(UNIT));
    world.suites.ends("t", passed(), unshared());
    for _ in 0..5 {
        world.suites.ends("t", Ran::Shared(Some("permission denied".into())), unshared());
    }
    let mut merger = now();

    until(&world, &mut merger, |world| !feedback(&world.domain).is_empty()).await;

    assert!(world.merged().is_empty());
    assert_eq!(lock(&world.suites.shares).len(), 5, "the run shared once, then five times again");
    assert_eq!(status_of_seven(&world), (PrState::Open, UPDATED.to_owned()), "the updated branch is pushed all the same");
    let told = feedback(&world.domain)[0].clone();
    assert!(told.contains(UNIT) && told.contains("did not reach origin") && told.contains("permission denied"), "{told}");
}

// spec: merge-queue/expired-suites/one-suite-command-at-a-time
#[tokio::test]
async fn the_tests_of_two_pull_requests_run_one_after_the_other() {
    let world = world(None, Duration::from_millis(80));
    world.first(&[BILLING]);
    world.second(&[SHIPPING]);
    world.main_changes(&[BILLING, SHIPPING]);
    world.accept_first();
    world.accept_second();
    world.update_to("t", UPDATED);
    world.update_to("t8", SECOND_UPDATED);
    world.git.owes("t", UPDATED, owes_test(UNIT));
    world.git.owes("t8", SECOND_UPDATED, owes_test("shipping/label-carries-address [unit]"));
    world.suites.ends("t", passed(), Owed::default());
    world.suites.ends("t8", passed(), Owed::default());
    let mut merger = now();

    until(&world, &mut merger, |world| world.merged().len() == 2).await;

    assert_eq!(world.suites.peak.load(Ordering::SeqCst), 1);
    let runs: Vec<String> = world.events().into_iter().filter(|event| event.starts_with("start") || event.starts_with("end")).collect();
    assert_eq!(runs, ["start t", "end t", "start t8", "end t8"], "the tests of the one accepted first run first");
}

// spec: merge-queue/expired-suites/moved-branch-is-not-overwritten
#[tokio::test]
async fn a_branch_that_moved_while_its_tests_ran_is_neither_merged_nor_overwritten() {
    let gate = open_gate();
    let world = world(Some(gate.clone()), Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    world.update_to("t", UPDATED);
    world.git.owes("t", UPDATED, owes_test(UNIT));
    world.suites.ends("t", passed(), Owed::default());
    let mut merger = now();
    until(&world, &mut merger, |world| world.suites.requests().len() == 1).await;

    report(&world.github, 7, OTHER);
    gate.open();
    tokio::time::sleep(Duration::from_millis(50)).await;
    rounds(&world, &mut merger, 3).await;

    assert!(world.git.publications().is_empty());
    assert_eq!(world.github.statuses.lock().unwrap()[&7].as_ref().unwrap().head, OTHER);
    assert!(world.merged().is_empty());

    deliver_again(&world, OTHER);
    accept_again(&world, OTHER);
    rounds(&world, &mut merger, 1).await;
    let request = lock(&world.git.state).requests.last().cloned().unwrap();
    assert_eq!((request.head.as_str(), request.replaced.as_deref()), (OTHER, Some(UPDATED)), "the update left in the worktree is not the node's own work");
}

// spec: merge-queue/expired-suites/restart-during-a-run
#[tokio::test]
async fn after_a_restart_in_the_middle_of_a_run_the_tests_run_again_and_the_merge_waits_for_them() {
    let gate = open_gate();
    let world = world(Some(gate.clone()), Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    world.update_to("t", UPDATED);
    world.git.owes("t", UPDATED, owes_test(UNIT));
    world.suites.ends("t", passed(), Owed::default());
    world.suites.ends("t", passed(), Owed::default());
    let mut before = now();
    until(&world, &mut before, |world| world.suites.requests().len() == 1).await;
    drop(before);
    let mut after = now();

    until(&world, &mut after, |world| world.suites.requests().len() == 2).await;
    assert!(world.merged().is_empty());
    gate.open();
    until(&world, &mut after, |world| !world.merged().is_empty()).await;

    assert_eq!(world.suites.requests(), [request_of("t", UPDATED), request_of("t", UPDATED)]);
    assert_eq!(world.merged(), [(7, UPDATED.to_owned())]);
}

// spec: merge-queue/expired-suites/a-restart-starts-the-count-of-runs-again
#[tokio::test]
async fn a_restart_starts_the_count_of_runs_again() {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    world.update_to("t", UPDATED);
    world.git.owes("t", UPDATED, owes_test(UNIT));
    for _ in 0..6 {
        world.suites.ends("t", not_passed("unit", Unmet::NotRun, CUT), owes_test(UNIT));
    }
    let mut before = now();
    until(&world, &mut before, |world| world.suites.requests().len() == 2).await;
    drop(before);
    assert!(feedback(&world.domain).is_empty(), "two runs are not enough to go back");
    let mut after = now();

    until(&world, &mut after, |world| !feedback(&world.domain).is_empty()).await;
    rounds(&world, &mut after, 2).await;

    assert_eq!(world.suites.requests(), vec![request_of("t", UPDATED); 5], "2 runs before the restart and 3 after it");
    assert_eq!(feedback(&world.domain).len(), 1);
    assert!(world.merged().is_empty());
}

/// Pull request 7 at the head Alondra's update left it at, with a test to run there, after the daemon
/// stopped in the middle of that test and released the folder of its task as it started.
async fn stopped_during_a_run(gate: Arc<Gate>) -> World {
    let world = world(Some(gate), Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    world.update_to("t", UPDATED);
    world.git.owes("t", UPDATED, owes_test(UNIT));
    world.suites.ends("t", passed(), Owed::default());
    world.suites.ends("t", passed(), Owed::default());
    let mut before = now();
    until(&world, &mut before, |world| world.suites.requests().len() == 1).await;
    release_worktree(&world);
    world
}

// spec: merge-queue/expired-suites/released-worktree-is-made-again-to-run-them
#[tokio::test]
async fn a_folder_released_before_its_tests_ran_is_made_again_to_run_them() {
    let gate = open_gate();
    let world = stopped_during_a_run(gate.clone()).await;
    let ends = |world: &World| world.domain.state().unwrap().tasks[&TaskId::from("t")].worktrees.values().map(|worktree| worktree.end).collect::<Vec<_>>();
    assert_eq!(ends(&world), [Some(WorktreeEnd::ReleasedWhileIdle)]);
    let mut after = now();

    rounds(&world, &mut after, 1).await;
    assert_eq!(ends(&world), [None], "the folder is back before the test runs");
    assert!(world.merged().is_empty());
    gate.open();
    until(&world, &mut after, |world| !world.merged().is_empty()).await;

    assert_eq!(world.suites.requests(), [request_of("t", UPDATED), request_of("t", UPDATED)]);
    assert_eq!(world.merged(), [(7, UPDATED.to_owned())]);
    assert_only_told_to_clean_up(&world);
}

// spec: merge-queue/expired-suites/no-worktree-goes-back
#[tokio::test]
async fn expired_tests_with_no_folder_to_run_in_go_back_to_the_node() {
    let gate = open_gate();
    let world = stopped_during_a_run(gate.clone()).await;
    world.worktrees.missing.store(true, Ordering::SeqCst);

    rounds(&world, &mut now(), 2).await;
    gate.open();

    let handed_back = feedback(&world.domain);
    assert_eq!(handed_back.len(), 1, "{handed_back:?}");
    assert!(handed_back[0].contains("could not run the tests") && handed_back[0].contains("the task has no worktree"), "{}", handed_back[0]);
    assert!(world.merged().is_empty());
    assert_eq!(world.suites.requests().len(), 1, "only the run the daemon stopped in");
}

// spec: task-close/idle-worktree-release/branch-update-keeps-folder
#[tokio::test]
async fn the_folder_is_kept_while_the_tests_an_update_left_expired_run() {
    let gate = open_gate();
    let world = world(Some(gate.clone()), Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    world.update_to("t", UPDATED);
    world.git.owes("t", UPDATED, owes_test(UNIT));
    world.suites.ends("t", passed(), Owed::default());
    let kept = |world: &World| world.domain.ports().branch_update_claims().use_worktree(&world.domain.state().unwrap(), &"t".into());
    let mut merger = now();
    until(&world, &mut merger, |world| world.suites.requests().len() == 1).await;
    assert_eq!(world.update_of_seven(), Some(BranchRefreshState::Planned), "the update is not pushed before its tests ran");
    assert!(kept(&world));
    gate.open();
    until(&world, &mut merger, |world| !world.merged().is_empty()).await;
    assert!(!kept(&world));
}

fn request_of(task: &str, head: &str) -> RunRequest {
    RunRequest { worktree: worktree_of(task), head: head.into() }
}

#[tokio::test]
async fn a_run_still_waiting_for_the_machine_never_starts_once_its_pull_request_is_forgotten() {
    let gate = open_gate();
    let events: Events = Arc::default();
    let git = Arc::new(Git { github: Arc::new(FakeGithub::new()), events: events.clone(), state: Mutex::default(), on_released_plan: Mutex::default(), too_long: open_gate(), checked_out: CheckedOut::default() });
    let suites = Arc::new(Suites::new(git, events, Some(gate.clone()), Duration::ZERO));
    let mut runs = crate::merge_queue::Runs::default();
    let claims = alondra_engine_ports::branch_refresh::Claims::default();
    let (first, second, third) = (PrId::from("pr7"), PrId::from("pr8"), PrId::from("pr9"));
    let run: fn(&dyn SuiteRuns, &RunRequest) -> Ran = |runner, request| runner.run(request);
    runs.start(&first, suites.clone(), request_of("t", UPDATED), claims.job(&first), run);
    while suites.requests().is_empty() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    runs.start(&second, suites.clone(), request_of("t8", SECOND_UPDATED), claims.job(&second), run);
    runs.forget(&second);
    gate.open();
    runs.start(&third, suites.clone(), request_of("t9", OTHER), claims.job(&third), run);

    for pr in [&first, &third] {
        while runs.ended(pr).await.is_none() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
    tokio::time::sleep(Duration::from_millis(50)).await;

    let started: Vec<String> = suites.requests().iter().map(|request| task_of(&request.worktree)).collect();
    assert_eq!(started, ["t", "t9"], "the run of the forgotten pull request did not start");
}
