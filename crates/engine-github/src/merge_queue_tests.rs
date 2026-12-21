use crate::domain_merges::tests::{HEAD, Home, accept, accepted, command, feedback, now, observe_verdict, presented, problems, told, user};
use crate::domain_merges::{Checks, FakeGithub, MergeState, Merger};
use crate::domain_runtime::DomainRuntime;
use alondra_domain_model::specs::Files;
use alondra_domain_model::*;
use alondra_engine_ports::branch_refresh::{BRANCH_MOVED, BranchRefresher, Owed, Planned, Refresh, RefreshRequest};
use alondra_engine_ports::spec_worktrees::{FileBytes, SpecSource, SpecWorktrees};
use alondra_engine_ports::suite_runs::{Ran, RunRequest, SuiteRuns};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

const SECOND: &str = "2222222222222222222222222222222222222222";
const UPDATED: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const RECORDED: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const OTHER: &str = "cccccccccccccccccccccccccccccccccccccccc";
const SECOND_UPDATED: &str = "dddddddddddddddddddddddddddddddddddddddd";
const SECOND_RECORDED: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn component(id: &str, depends_on: &[&str]) -> Vec<(String, Vec<u8>)> {
    let depends = if depends_on.is_empty() { String::new() } else { format!("depends_on = [{}]\n", depends_on.iter().map(|other| format!("\"{other}\"")).collect::<Vec<_>>().join(", ")) };
    vec![
        (format!("specs/{id}/boundary.toml"), format!("id = \"{id}\"\nowns = [\"crates/{id}/**\"]\n{depends}\n[[suite]]\nid = \"unit\"\nrun = [\"true\"]\ntests = [\"crates/{id}/tests/*.rs\"]\n").into_bytes()),
        (format!("specs/{id}/partial.feature"), format!("@spec:{id}.partial\nFeature: Partial refunds\n  Any amount up to what is left of the order comes back.\n\n  @id:part\n  Scenario: Part of an order\n    Given a paid order of 30 EUR\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n\n  @id:alone @boundary:dependencies\n  Scenario: The component uses no other\n    Given the crate\n    When its dependencies are listed\n    Then they are the ones its boundary names\n").into_bytes()),
        (format!("crates/{id}/tests/refunds.rs"), format!("// spec: {id}.partial/part\n#[test]\nfn part() {{}}\n\n// spec: {id}.partial/alone\n#[test]\nfn alone() {{}}\n").into_bytes()),
    ]
}

/// The repository every task's worktree holds: billing, shipping and invoices, which depends on billing.
struct Project(BTreeMap<String, Vec<u8>>);

impl Project {
    fn new() -> Self {
        let mut files = BTreeMap::new();
        files.insert("alondra.toml".to_owned(), b"format = 2\n\n[specs]\nenabled = true\n".to_vec());
        for (id, depends) in [("billing", &[][..]), ("shipping", &[][..]), ("invoices", &["billing"][..])] {
            files.extend(component(id, depends));
        }
        Self(files)
    }
}

impl Files for Project {
    fn paths(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.0.get(path).cloned()
    }
}

/// Task worktrees that hold the project and say which files each pull request changes.
struct Worktrees {
    changes: Mutex<BTreeMap<PathBuf, Vec<String>>>,
}

fn worktree_of(task: &str) -> PathBuf {
    PathBuf::from(format!("/worktree/{task}"))
}

impl SpecWorktrees for Worktrees {
    fn own(&self, _: &DomainState, task: &TaskId) -> Option<PathBuf> { Some(worktree_of(&task.to_string())) }
    fn repository(&self, _: &DomainState, _: &TaskId) -> Option<PathBuf> { unimplemented!() }
    fn all(&self, _: &DomainState, _: &TaskId) -> Vec<PathBuf> { unimplemented!() }
    fn head(&self, _: &Path) -> Result<SpecSource, String> { unimplemented!() }
    fn base(&self, _: &Path) -> Result<SpecSource, String> { unimplemented!() }
    fn head_commit(&self, _: &Path) -> Result<String, String> { unimplemented!() }
    fn commit(&self, _: &Path, _: &str) -> Result<SpecSource, String> { Ok(Box::new(Project::new())) }
    fn base_commit(&self, _: &Path, _: &str) -> Result<String, String> { unimplemented!() }
    fn merge_base(&self, _: &Path, _: &str, _: &str) -> Result<String, String> { Ok("f".repeat(40)) }
    fn changed(&self, root: &Path, _: &str, _: &str) -> Result<Vec<String>, String> { Ok(lock(&self.changes).get(root).cloned().unwrap_or_default()) }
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
    results: BTreeMap<PathBuf, VecDeque<Result<(), String>>>,
    pull_requests: BTreeMap<PathBuf, u64>,
    requests: Vec<RefreshRequest>,
    attempts: Vec<(RefreshRequest, Refresh)>,
    publications: Vec<(RefreshRequest, Refresh)>,
}

/// What git says of each task's branch, scripted by worktree: the update it can build, what the
/// ledger lacks at a commit, and whether pushing works. Publishing moves the fake GitHub's pull request.
struct Git {
    github: Arc<FakeGithub>,
    events: Events,
    state: Mutex<GitState>,
}

impl Git {
    fn plans(&self, task: &str, planned: Planned) {
        lock(&self.state).planned.entry(worktree_of(task)).or_default().push_back(planned);
    }

    fn owes(&self, task: &str, commit: &str, owed: Owed) {
        lock(&self.state).owed.insert((worktree_of(task), commit.to_owned()), owed);
    }

    fn pushes(&self, task: &str, result: Result<(), String>) {
        lock(&self.state).results.entry(worktree_of(task)).or_default().push_back(result);
    }

    fn publications(&self) -> Vec<(RefreshRequest, Refresh)> {
        lock(&self.state).publications.clone()
    }

    fn attempts(&self) -> usize {
        lock(&self.state).attempts.len()
    }
}

fn task_of(worktree: &Path) -> String {
    worktree.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

impl BranchRefresher for Git {
    fn plan(&self, request: &RefreshRequest) -> Planned {
        lock(&self.events).push(format!("plan {} after {} merged", task_of(&request.worktree), lock(&self.github.merged).len()));
        let mut state = lock(&self.state);
        state.requests.push(request.clone());
        state.planned.get_mut(&request.worktree).and_then(VecDeque::pop_front).unwrap_or(Planned::UpToDate)
    }

    fn publish(&self, request: &RefreshRequest, refresh: &Refresh) -> Result<(), String> {
        let mut state = lock(&self.state);
        state.attempts.push((request.clone(), refresh.clone()));
        let result = state.results.get_mut(&request.worktree).and_then(VecDeque::pop_front).unwrap_or(Ok(()));
        if result.is_ok() {
            state.publications.push((request.clone(), refresh.clone()));
            let number = state.pull_requests[&request.worktree];
            drop(state);
            lock(&self.events).push(format!("publish {}", task_of(&request.worktree)));
            if let Some(Ok(status)) = lock(&self.github.statuses).get_mut(&number) {
                status.head = refresh.new_head.clone();
            }
        }
        result
    }

    fn expired(&self, worktree: &Path, commit: &str) -> Result<Owed, String> {
        Ok(lock(&self.state).owed.get(&(worktree.to_path_buf(), commit.to_owned())).cloned().unwrap_or_default())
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

/// The commands Alondra runs for a pull request, scripted by worktree.
struct Suites {
    events: Events,
    script: Mutex<BTreeMap<PathBuf, VecDeque<Ran>>>,
    requests: Mutex<Vec<RunRequest>>,
    gate: Option<Arc<Gate>>,
    hold: Duration,
    running: AtomicUsize,
    peak: AtomicUsize,
}

impl Suites {
    fn ends(&self, task: &str, ran: Ran) {
        lock(&self.script).entry(worktree_of(task)).or_default().push_back(ran);
    }

    fn requests(&self) -> Vec<RunRequest> {
        lock(&self.requests).clone()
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
        lock(&self.script).get_mut(&request.worktree).and_then(VecDeque::pop_front).unwrap_or(Ran::NothingToRun)
    }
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
    let events: Events = Arc::default();
    let git = Arc::new(Git { github: github.clone(), events: events.clone(), state: Mutex::default() });
    let suites = Arc::new(Suites { events: events.clone(), script: Mutex::default(), requests: Mutex::default(), gate, hold, running: AtomicUsize::new(0), peak: AtomicUsize::new(0) });
    let worktrees = Arc::new(Worktrees { changes: Mutex::default() });
    domain.ports().provide::<dyn SpecWorktrees>(worktrees.clone());
    domain.ports().provide::<dyn BranchRefresher>(git.clone());
    domain.ports().provide::<dyn SuiteRuns>(suites.clone());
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
            number: 8, head: SECOND.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None,
        });
        command(domain, Actor::Agent { agent_id: "b".into() }, "present-8", Command::PresentResult {
            checklist: vec![], attachments: vec![], task_id: "t8".into(), interaction_id: "d8".into(),
            body: "Second ready".into(), targets: vec![DeliveryTarget::PullRequest { pr_id: "pr8".into(), head: SECOND.into() }],
            is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the change", &[], true),
        });
        observe_verdict(domain, "pr8", SECOND, MergeVerdict::mergeable());
        self.github.open(8, SECOND, Checks::Passed);
        self.describe(8, "t8", "shipping-fix", files);
    }

    fn describe(&self, number: u64, task: &str, branch: &str, files: &[&str]) {
        if let Some(Ok(status)) = lock(&self.github.statuses).get_mut(&number) {
            status.head_ref = branch.into();
        }
        lock(&self.worktrees.changes).insert(worktree_of(task), files.iter().map(|file| (*file).to_owned()).collect());
        lock(&self.git.state).pull_requests.insert(worktree_of(task), number);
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

fn built(head: &str, suites: &[&str]) -> Ran {
    Ran::Built { new_head: head.into(), suites: suites.iter().map(|suite| alondra_domain_model::ValidationItem {
        subject: (*suite).to_owned(), kind: alondra_domain_model::ValidationKind::Suite, inputs: format!("sha256:{suite}"),
    }).collect() }
}

fn owes_suite(suite: &str) -> Owed {
    Owed { suites: vec![suite.into()], judgments: vec![] }
}

/// The only thing the node hears is that its task closed after the merge, never that its branch was updated or a suite ran.
fn assert_only_told_to_clean_up(world: &World) {
    let told = told(&world.domain);
    assert!(told.len() == 1 && told[0].contains("is finished and is closing"), "{told:?}");
}

const BILLING: &str = "crates/billing/src/lib.rs";
const SHIPPING: &str = "crates/shipping/src/lib.rs";
const INVOICES: &str = "crates/invoices/src/lib.rs";

// spec: merge-queue.queue/behind-is-brought-up-to-date-before-merging
#[tokio::test]
async fn an_accepted_pull_request_that_is_only_behind_is_brought_up_to_date_and_merged_at_its_new_head() {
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
    assert!(world.suites.requests().is_empty(), "no suite ran");
    assert_only_told_to_clean_up(&world);
    assert!(feedback(&world.domain).is_empty() && problems(&world.domain).is_empty());
}

// spec: merge-queue.queue/up-to-date-is-merged-as-is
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

// spec: merge-queue.queue/merged-only-at-the-head-it-checked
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

// spec: merge-queue.queue/disjoint-merge-without-waiting
#[tokio::test]
async fn pull_requests_that_do_not_overlap_are_merged_while_the_suite_of_another_still_runs() {
    let gate = open_gate();
    let world = world(Some(gate.clone()), Duration::ZERO);
    world.first(&[BILLING]);
    world.second(&[SHIPPING]);
    world.accept_first();
    world.accept_second();
    world.update_to("t", UPDATED);
    world.update_to("t8", SECOND_UPDATED);
    world.git.owes("t", UPDATED, owes_suite("billing/unit"));
    world.suites.ends("t", built(RECORDED, &["billing/unit"]));
    let mut merger = now();

    until(&world, &mut merger, |world| world.merged().contains(&(8, SECOND_UPDATED.to_owned())) && !world.suites.requests().is_empty()).await;

    assert_eq!(world.merged(), [(8, SECOND_UPDATED.to_owned())], "the pull request of billing is still waiting for its suite");
    let second: Vec<_> = world.git.publications().into_iter().filter(|(request, _)| request.worktree == worktree_of("t8")).collect();
    assert_eq!(second.len(), 1, "pull request 8 was brought up to date");
    assert_eq!((second[0].0.head_ref.as_str(), second[0].1.new_head.as_str()), ("shipping-fix", SECOND_UPDATED));
    gate.open();
    until(&world, &mut merger, |world| world.merged().len() == 2).await;
    assert_eq!(world.merged()[1], (7, RECORDED.to_owned()));
}

// spec: merge-queue.queue/same-component-in-acceptance-order
#[tokio::test]
async fn pull_requests_that_change_the_same_component_enter_in_the_order_they_were_accepted() {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.second(&[BILLING]);
    world.accept_second();
    world.accept_first();
    world.update_to("t8", SECOND_UPDATED);
    world.update_to("t", UPDATED);
    world.git.owes("t", UPDATED, owes_suite("billing/unit"));
    world.suites.ends("t", built(RECORDED, &["billing/unit"]));
    let mut merger = now();

    until(&world, &mut merger, |world| world.merged().len() == 2).await;

    assert_eq!(world.merged(), [(8, SECOND_UPDATED.to_owned()), (7, RECORDED.to_owned())]);
    let events = world.events();
    let first_plan_of_seven = events.iter().position(|event| event.starts_with("plan t after")).unwrap();
    assert_eq!(events[first_plan_of_seven], "plan t after 1 merged", "pull request 7 is brought up to date with the main that holds pull request 8: {events:?}");
    assert_eq!(world.suites.requests().len(), 1);
    assert_eq!(world.suites.requests()[0].head, UPDATED);
}

// spec: merge-queue.queue/dependent-component-in-acceptance-order
#[tokio::test]
async fn a_pull_request_that_changes_a_component_depending_on_another_waits_for_it() {
    let world = world(None, Duration::ZERO);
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

// spec: merge-queue.queue/order-survives-a-restart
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

// spec: merge-queue.expired-suites/expired-suite-runs-without-the-node
// spec: merge-queue.expired-suites/only-expired-suites-run
// spec: merge-queue.boundary/runs-only-in-the-task-worktree
#[tokio::test]
async fn an_expired_suite_is_run_without_the_node_and_the_pull_request_is_merged_at_the_commit_that_records_it() {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    world.update_to("t", UPDATED);
    world.git.owes("t", UPDATED, owes_suite("billing/unit"));
    world.suites.ends("t", built(RECORDED, &["billing/unit"]));
    let tasks = world.domain.state().unwrap().tasks.len();
    let cards = world.domain.state().unwrap().interactions.len();
    let mut merger = now();

    until(&world, &mut merger, |world| !world.merged().is_empty()).await;

    assert_eq!(world.suites.requests(), [RunRequest { worktree: worktree_of("t"), head: UPDATED.into() }]);
    let publications = world.git.publications();
    assert_eq!(publications.len(), 2);
    assert_eq!((publications[0].0.head_ref.as_str(), publications[0].1.new_head.as_str()), ("refunds", UPDATED), "the branch update goes to the task's branch");
    assert_eq!((publications[1].0.head.as_str(), publications[1].0.head_ref.as_str(), publications[1].1.new_head.as_str()), (UPDATED, "refunds", RECORDED));
    assert_eq!(world.merged(), [(7, RECORDED.to_owned())]);
    assert!(feedback(&world.domain).is_empty());
    assert_only_told_to_clean_up(&world);
    assert_eq!(world.domain.state().unwrap().interactions.len(), cards, "the user got no card");
    assert_eq!(world.domain.state().unwrap().tasks.len(), tasks, "no task was created");
    assert!(accepted(&world.domain));
    let state = world.domain.state().unwrap();
    let recorded = state.validation_record(&"t".into(), "billing/unit", alondra_domain_model::ValidationKind::Suite, "sha256:billing/unit");
    assert!(recorded.is_some_and(|record| record.verdict == alondra_domain_model::ValidationVerdict::Met), "the suite the queue ran counts as validated at its fingerprint");
}

async fn back_to_the_node(ran: Ran) -> (World, String) {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    world.update_to("t", UPDATED);
    world.git.owes("t", UPDATED, owes_suite("billing/unit"));
    world.suites.ends("t", ran);
    let mut merger = now();
    until(&world, &mut merger, |world| !feedback(&world.domain).is_empty()).await;
    rounds(&world, &mut merger, 2).await;
    let handed_back = feedback(&world.domain);
    assert_eq!(handed_back.len(), 1, "{handed_back:?}");
    assert!(world.merged().is_empty());
    assert_eq!(world.git.publications().len(), 1, "only the update was pushed: the branch stays where the update left it");
    let body = handed_back[0].clone();
    (world, body)
}

// spec: merge-queue.expired-suites/failed-suite-goes-back
#[tokio::test]
async fn a_failed_suite_goes_back_to_the_node_with_the_end_of_its_output() {
    let (_world, told) = back_to_the_node(Ran::Failed { suite: "billing/unit".into(), output: "test refunds::partial failed".into() }).await;
    assert!(told.contains("billing/unit") && told.contains("failed after its branch was brought up to date with main") && told.contains("test refunds::partial failed"), "{told}");
}

// spec: merge-queue.expired-suites/timed-out-suite-goes-back
#[tokio::test]
async fn a_suite_that_ran_out_of_time_goes_back_to_the_node_naming_its_limit() {
    let (_world, told) = back_to_the_node(Ran::TimedOut { suite: "billing/unit".into(), minutes: 30 }).await;
    assert!(told.contains("billing/unit") && told.contains("ran out of its 30 minutes after its branch was brought up to date with main"), "{told}");
}

// spec: merge-queue.expired-suites/unstartable-suite-goes-back
#[tokio::test]
async fn a_suite_whose_command_cannot_start_goes_back_to_the_node_naming_the_program() {
    let (_world, told) = back_to_the_node(Ran::NotStartable { suite: "billing/unit".into(), program: "bazelisk".into() }).await;
    assert!(told.contains("billing/unit") && told.contains("could not be started") && told.contains("bazelisk"), "{told}");
}

// spec: merge-queue.expired-suites/expired-judgment-goes-back
#[tokio::test]
async fn an_expired_judgment_goes_back_to_the_node_after_the_suites_are_recorded() {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    world.update_to("t", UPDATED);
    let judgment = "billing.refunds/receipt-capture";
    world.git.owes("t", UPDATED, Owed { suites: vec!["billing/unit".into()], judgments: vec![judgment.into()] });
    world.git.owes("t", RECORDED, Owed { suites: vec![], judgments: vec![judgment.into()] });
    world.suites.ends("t", built(RECORDED, &["billing/unit"]));
    let mut merger = now();
    rounds(&world, &mut merger, 1).await;
    assert!(feedback(&world.domain).is_empty(), "the judgment is not handed back while a suite is still owed");

    until(&world, &mut merger, |world| !feedback(&world.domain).is_empty()).await;

    assert_eq!(world.suites.requests().len(), 1, "the suite ran before the judgment went back");
    let publications = world.git.publications();
    assert_eq!(publications.len(), 2);
    assert_eq!(publications[1].1.new_head, RECORDED);
    assert!(world.merged().is_empty());
    let told = feedback(&world.domain);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("billing.refunds/receipt-capture") && told[0].contains(RECORDED) && !told[0].contains("billing/unit"), "{}", told[0]);
}

// spec: merge-queue.expired-suites/one-suite-command-at-a-time
#[tokio::test]
async fn the_suites_of_two_pull_requests_run_one_after_the_other() {
    let world = world(None, Duration::from_millis(80));
    world.first(&[BILLING]);
    world.second(&[SHIPPING]);
    world.accept_first();
    world.accept_second();
    world.update_to("t", UPDATED);
    world.update_to("t8", SECOND_UPDATED);
    world.git.owes("t", UPDATED, owes_suite("billing/unit"));
    world.git.owes("t8", SECOND_UPDATED, owes_suite("shipping/unit"));
    world.suites.ends("t", built(RECORDED, &["billing/unit"]));
    world.suites.ends("t8", built(SECOND_RECORDED, &["shipping/unit"]));
    let mut merger = now();

    until(&world, &mut merger, |world| world.merged().len() == 2).await;

    assert_eq!(world.suites.peak.load(Ordering::SeqCst), 1);
    let runs: Vec<String> = world.events().into_iter().filter(|event| event.starts_with("start") || event.starts_with("end")).collect();
    assert_eq!(runs.len(), 4, "{runs:?}");
    assert_eq!(runs, ["start t", "end t", "start t8", "end t8"], "billing/unit, accepted first, runs before shipping/unit");
}

// spec: merge-queue.expired-suites/moved-branch-is-not-overwritten
#[tokio::test]
async fn a_branch_that_moved_while_its_suite_ran_is_not_overwritten_and_nothing_is_merged() {
    let world = world(None, Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    world.update_to("t", UPDATED);
    world.git.pushes("t", Ok(()));
    world.git.pushes("t", Err(BRANCH_MOVED.into()));
    world.git.owes("t", UPDATED, owes_suite("billing/unit"));
    world.suites.ends("t", built(RECORDED, &["billing/unit"]));
    let mut merger = now();

    until(&world, &mut merger, |world| world.git.attempts() == 2).await;

    assert_eq!(world.git.publications().len(), 1, "the ledger entry was not pushed over the new commit");
    assert_eq!(world.github.statuses.lock().unwrap()[&7].as_ref().unwrap().head, UPDATED);
    assert!(world.merged().is_empty());
    assert!(feedback(&world.domain).is_empty(), "the node is not asked anything: the branch is simply looked at again");
}

// spec: merge-queue.expired-suites/restart-during-a-run
#[tokio::test]
async fn after_a_restart_in_the_middle_of_a_run_the_suite_runs_again_and_the_merge_waits_for_its_commit() {
    let gate = open_gate();
    let world = world(Some(gate.clone()), Duration::ZERO);
    world.first(&[BILLING]);
    world.accept_first();
    world.update_to("t", UPDATED);
    world.git.owes("t", UPDATED, owes_suite("billing/unit"));
    world.suites.ends("t", built(RECORDED, &["billing/unit"]));
    world.suites.ends("t", built(RECORDED, &["billing/unit"]));
    let mut before = now();
    until(&world, &mut before, |world| world.suites.requests().len() == 1).await;
    drop(before);
    let mut after = now();

    until(&world, &mut after, |world| world.suites.requests().len() == 2).await;
    assert!(world.merged().is_empty());
    gate.open();
    until(&world, &mut after, |world| !world.merged().is_empty()).await;

    assert!(world.suites.requests().iter().all(|request| request.head == UPDATED));
    assert_eq!(world.merged(), [(7, RECORDED.to_owned())]);
}

fn request_of(task: &str, head: &str) -> RunRequest {
    RunRequest { worktree: worktree_of(task), head: head.into() }
}

#[tokio::test]
async fn a_run_still_waiting_for_the_machine_never_starts_once_its_pull_request_is_forgotten() {
    let gate = open_gate();
    let events: Events = Arc::default();
    let suites = Arc::new(Suites { events, script: Mutex::default(), requests: Mutex::default(), gate: Some(gate.clone()), hold: Duration::ZERO, running: AtomicUsize::new(0), peak: AtomicUsize::new(0) });
    let mut runs = crate::merge_queue::Runs::default();
    let (first, second, third) = (PrId::from("pr7"), PrId::from("pr8"), PrId::from("pr9"));
    runs.start(&first, suites.clone(), request_of("t", UPDATED));
    while suites.requests().is_empty() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    runs.start(&second, suites.clone(), request_of("t8", SECOND_UPDATED));
    runs.forget(&second);
    gate.open();
    runs.start(&third, suites.clone(), request_of("t9", OTHER));

    for pr in [&first, &third] {
        while runs.ended(pr).await.is_none() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
    tokio::time::sleep(Duration::from_millis(50)).await;

    let started: Vec<String> = suites.requests().iter().map(|request| task_of(&request.worktree)).collect();
    assert_eq!(started, ["t", "t9"], "the run of the forgotten pull request did not start");
}

const BOUNDARY: &str = include_str!("../../../specs/merge-queue/boundary.toml");
const OWN_SOURCES: [&str; 2] = [include_str!("domain_merges.rs"), include_str!("merge_queue.rs")];

/// The files the merge queue reaches that another component owns, and which component owns them.
const REACHED: [(&str, &str); 6] = [
    ("crate::branch_refresh_flow", "branch-update"),
    ("crate::domain_github", "github-reads"),
    ("crate::domain_verdicts", "github-reads"),
    ("crate::pr_identity", "task-close"),
    ("alondra_domain_model::specs", "task-flow"),
    ("ValidationItem", "task-flow"),
];

fn declared_dependencies() -> Vec<&'static str> {
    let listed = BOUNDARY.lines().find_map(|line| line.strip_prefix("depends_on")).expect("the boundary lists what it depends on");
    listed.split('"').skip(1).step_by(2).collect()
}

// spec: merge-queue.boundary/depends-on-branch-update-and-spec-engine
#[test]
fn the_components_the_merge_queue_depends_on_are_the_branch_update_the_spec_engine_the_spec_reading_the_github_reads_the_task_close_and_the_task_flow() {
    assert_eq!(declared_dependencies(), ["branch-update", "github-reads", "spec-engine", "spec-reading", "task-close", "task-flow"]);
}

// spec: merge-queue.boundary/depends-on-branch-update-and-spec-engine
#[test]
fn every_file_of_another_component_the_merge_queue_source_reaches_belongs_to_a_declared_dependency() {
    let declared = declared_dependencies();
    for source in OWN_SOURCES {
        for (reached, owner) in REACHED {
            assert!(!source.contains(reached) || declared.contains(&owner), "{reached} belongs to {owner}, which the boundary does not declare");
        }
        let modules: BTreeSet<&str> = source.split("crate::").skip(1).filter_map(|rest| rest.split(|c: char| !(c.is_alphanumeric() || c == '_')).next()).collect();
        for module in modules {
            let known = module == "merge_queue" || REACHED.iter().any(|(reached, _)| reached.ends_with(&format!("::{module}")));
            assert!(known, "crate::{module} is reached and no component is recorded as owning it");
        }
    }
}
