//! The closer suite of the component `task-close`: every end releases the task's worktrees, the
//! ones Alondra never recorded too, and each start of the daemon releases what earlier ends left.
use super::*;
use alondra_domain_model::discard_worktrees::{DISCARD_WORK_LABEL, KEEP_WORKTREES_LABEL};
use alondra_domain_model::close_problem::MERGED_CLOSE;
use alondra_domain_model::{CardKind, ContentKind, Hold, LifecycleRecord, MergeMethod, NodeEvent, Pause, PauseCleanup, PauseReason, PrId, PrState, Relaunch, WorktreeEnd, WorktreeOrigin};
use alondra_engine_doubles::worktrees as git;
use alondra_engine_ports::worktrees::Worktrees as _;
use proptest::prelude::*;
use std::path::{Path, PathBuf};

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

/// A projects root holding `repo`, where Alondra made and recorded the worktree of `t`.
struct World {
    rig: Rig,
    root: crate::test_support::Directory,
    own: PathBuf,
}

impl World {
    fn with(rig: Rig) -> Self {
        let root = crate::test_support::Directory::new();
        let own = git::testing::task_worktree(&root, "t");
        std::fs::write(rig._home.0.join("options.toml"), format!("projects_root = {:?}\n", root.to_path_buf())).unwrap();
        let world = Self { rig, root, own };
        world.record(&world.own.clone());
        world
    }

    fn undelivered() -> Self {
        Self::with(Rig::undelivered(thirty_minutes()))
    }

    fn record(&self, dir: &Path) {
        self.send(Actor::System, Command::RecordTaskWorktree { task_id: "t".into(), path: dir.display().to_string(), origin: WorktreeOrigin::Task, branch: None });
    }

    fn send(&self, actor: Actor, command_: Command) {
        command(&self.rig.domain, actor, &format!("c-{}", alondra_foundation::random_hex(8)), command_);
    }

    /// The project `name` beside `repo`.
    fn project(&self, name: &str) -> PathBuf {
        let repo = self.root.join(name);
        std::fs::create_dir_all(&repo).unwrap();
        git::repository(&repo);
        repo
    }

    /// A worktree at `path` of the project `name`, which Alondra never records.
    fn unrecorded(&self, name: &str, path: &str) -> PathBuf {
        let repo = self.root.join(name);
        if !repo.join(".git").is_dir() {
            self.project(name);
        }
        let dir = repo.join(path);
        git::make_worktree(&repo, &dir).unwrap();
        dir
    }

    fn register_pr(&self, id: &str, repository: &str, number: u64, head: &str) {
        self.register_pr_of("t", id, repository, number, head);
    }

    fn register_pr_of(&self, task: &str, id: &str, repository: &str, number: u64, head: &str) {
        let agent_id = if task == "t" { SESSION } else { "agent-b" };
        self.send(Actor::Agent { agent_id: agent_id.into() }, Command::RegisterPr { task_id: task.into(), pr_id: id.into(), host: "github.com".into(), repository: repository.into(), number,
            head: head.into(), base: "main".into(), branch: None, allowed_methods: vec![MergeMethod::Squash] });
    }

    fn release_node(&self) {
        self.send(Actor::System, Command::ReleaseTask { task_id: "t".into(), reason: "closed".into(), relaunch: Relaunch::ByItself, cwd: None });
    }

    fn merge(&self, id: &str, head: &str) {
        self.send(Actor::System, Command::ObservePrState { pr_id: id.into(), head: head.into(), base: "main".into(), state: PrState::Merged, merged_head: Some(head.into()) });
    }

    fn pause_by_user(&self) {
        self.send(Actor::System, Command::MoveNode { agent_id: SESSION.into(), event: NodeEvent::Paused {
            pause: Pause { reason: PauseReason::ByUser, since: T0, cut: None, turn_since: None, cleanup: PauseCleanup::Done, released: false } } });
        self.assert_paused();
    }

    fn assert_paused(&self) {
        let state = self.rig.domain.state().unwrap();
        assert!(state.node_pause(&SESSION.into()).is_some_and(|pause| pause.reason == PauseReason::ByUser), "paused by the user");
        assert!(!self.rig.task().state.terminal() && self.rig.task().ending.is_none(), "{:?}", self.rig.task().state);
    }

    /// The daemon stopped and its stored state opened again.
    fn reopen_domain(&mut self) {
        self.rig.domain = Arc::new(crate::engine_fixtures::open(&self.rig._home.0).unwrap());
    }

    fn merged_ends(&self) -> usize {
        let history = self.rig.domain.store.lock().unwrap().task_history(&"t".into()).unwrap();
        history.iter().filter(|step| step.summary == "Ended because its work was merged in example/repo#7").count()
    }

    fn cancel(&self, actor: Actor) {
        self.send(actor, Command::CancelTask { task_id: "t".into(), reason: None });
    }

    async fn close(&self) {
        for minute in 0..3 {
            self.rig.pass(T0 + minute * MINUTE).await;
        }
    }

    /// The daemon's closer started as it is at start, stopped once nothing changes any more.
    async fn start(&self) {
        let closer = tokio::spawn(crate::task_closer::run(self.rig.domain.clone(), self.rig.sessions.clone(), Timing::new(thirty_minutes())));
        let (mut last, mut quiet) = (self.activity(), 0);
        while quiet < 15 {
            tokio::time::sleep(Duration::from_millis(10)).await;
            let now = self.activity();
            quiet = if now == last { quiet + 1 } else { 0 };
            last = now;
        }
        closer.abort();
        let _ = closer.await;
    }

    fn activity(&self) -> (u64, usize) {
        let listings = std::fs::read_dir(&*self.root).unwrap().flatten().map(|entry| git::listings(&entry.path())).sum();
        (self.rig.domain.state().unwrap().revision, listings)
    }

    fn record_of(&self, dir: &Path) -> Option<WorktreeEnd> {
        let wanted = dir.canonicalize().ok();
        self.rig.task().worktrees.iter()
            .find(|(path, _)| Path::new(path.as_str()) == dir || (wanted.is_some() && Path::new(path.as_str()).canonicalize().ok() == wanted)
                || Path::new(path.as_str()).ends_with(dir.strip_prefix(&*self.root).unwrap_or(dir)))
            .and_then(|(_, worktree)| worktree.end)
    }

    fn card(&self) -> DiscardWorktrees {
        let cards = self.rig.discard_cards();
        assert_eq!(cards.len(), 1, "one card");
        DiscardWorktrees::from_body(&cards[0].body).unwrap()
    }

    /// The task done the way an older release left it after «Leave it open»: its worktree kept
    /// as the user's with nobody asked about it.
    fn left_open_by_an_older_release() -> Self {
        let world = Self::with(Rig::new(thirty_minutes()));
        world.send(Actor::System, Command::ReleaseTaskWorktree { task_id: "t".into(), path: world.own.display().to_string(), end: WorktreeEnd::KeptByUser });
        world.send(Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::KeptByUser, agent_id: Some(SESSION.into()) });
        assert_eq!(world.rig.task().state, TaskState::Done);
        world
    }
}

async fn assert_removed(world: &World, dir: &Path) {
    assert!(!dir.exists(), "{} stays", dir.display());
    assert_eq!(world.record_of(dir), Some(WorktreeEnd::Removed));
    let relative = dir.strip_prefix(&*world.root).unwrap();
    let repository = world.root.join(relative.components().next().unwrap());
    let name = dir.file_name().unwrap();
    let listed = git::Worktrees::default().list(&repository).await.unwrap();
    assert!(listed.iter().all(|worktree| worktree.path.file_name() != Some(name) || worktree.main), "git still lists {}: {listed:?}", dir.display());
}

// spec: task-close.worktree-removal/every-end-removes
#[tokio::test]
async fn every_way_a_task_ends_removes_a_clean_worktree() {
    for end in ["accepted", "merged", "cancelled by the user", "cancelled by the orchestrator", "without an agent"] {
        let world = World::undelivered();
        match end {
            "accepted" => {
                world.rig.accept_a_pr_and_merge_it(None);
                world.rig.confirm();
            }
            "merged" => {
                world.register_pr("pr", "example/repo", 7, HEAD);
                world.release_node();
                world.merge("pr", HEAD);
            }
            "cancelled by the user" => world.cancel(user()),
            "cancelled by the orchestrator" => world.cancel(Actor::Orchestrator { generation: 0 }),
            _ => {
                world.release_node();
                world.cancel(user());
            }
        }
        world.close().await;
        assert!(world.rig.task().state.terminal(), "{end}: {:?}", world.rig.task().state);
        assert_eq!(!world.rig.task().wrap_up.work_merged.is_empty(), end == "merged", "{end}");
        assert_removed(&world, &world.own).await;
        assert!(world.rig.discard_cards().is_empty(), "{end}");
    }
}

// spec: task-close.worktree-removal/archive-removes-a-leftover
#[tokio::test]
async fn archiving_a_finished_task_removes_the_worktree_it_still_has() {
    let world = World::left_open_by_an_older_release();
    world.rig.pass(T0).await;
    assert!(world.own.exists(), "nothing happens until the user archives it");
    world.send(user(), Command::ArchiveTask { task_id: "t".into(), archived: true });
    world.rig.pass(T0 + MINUTE).await;
    assert_removed(&world, &world.own).await;
}

// spec: task-close.worktree-removal/unsaved-work-asks-once
#[tokio::test]
async fn unsaved_work_raises_one_card_that_names_each_worktree() {
    let world = World::undelivered();
    std::fs::write(world.own.join("a.txt"), "a").unwrap();
    std::fs::write(world.own.join("b.txt"), "b").unwrap();
    let other = world.unrecorded("other", ".claude/worktrees/t");
    git::local_commit(&other);
    world.record(&other);
    world.cancel(user());
    world.close().await;
    assert_eq!(world.rig.task().state, TaskState::Cancelled);
    assert!(world.own.exists() && other.exists());
    let card = world.card();
    let detail = card.detail(Lang::En);
    assert!(detail.contains("repo/.claude/worktrees/t`: 2 uncommitted files"), "{detail}");
    assert!(detail.contains("other/.claude/worktrees/t`: 1 commit not pushed"), "{detail}");
    assert_eq!(card.options().0.iter().map(|option| option.label.as_str()).collect::<Vec<_>>(), [DISCARD_WORK_LABEL, KEEP_WORKTREES_LABEL]);
}

// spec: task-close.worktree-removal/unsaved-answers
#[tokio::test]
async fn the_answer_to_the_unsaved_work_card_discards_or_keeps() {
    for answer in ["discard", "keep"] {
        let world = World::undelivered();
        std::fs::write(world.own.join("a.txt"), "a").unwrap();
        world.cancel(user());
        world.close().await;
        world.rig.answer_discard(answer);
        world.close().await;
        world.start().await;
        assert_eq!(world.own.exists(), answer == "keep");
        assert_eq!(world.record_of(&world.own), Some(if answer == "keep" { WorktreeEnd::KeptByUser } else { WorktreeEnd::Removed }));
        assert_eq!(world.rig.discard_cards().len(), 1, "no card asks again");
    }
}

// spec: task-close.worktree-removal/leave-session-open-still-removes
#[tokio::test]
async fn leaving_the_session_open_does_not_keep_the_worktree() {
    let world = World::with(Rig::new(thirty_minutes()));
    failed_three_times(&world.rig).await;
    answer(&world.rig, "leave");
    world.rig.pass(T0 + 11 * MINUTE).await;
    world.rig.assert_done(NodeEnd::KeptByUser);
    assert_eq!(world.rig.sessions.removals(), 0, "the session is not stopped");
    assert_removed(&world, &world.own).await;
}

// spec: task-close.worktree-removal/squash-merged-branch-is-saved
#[tokio::test]
async fn a_branch_merged_by_squash_whose_remote_branch_is_gone_counts_as_saved() {
    let world = World::undelivered();
    let head = git::local_commit(&world.own);
    world.register_pr("pr", "example/repo", 7, &head);
    world.release_node();
    world.merge("pr", &head);
    world.close().await;
    assert_eq!(world.rig.task().state, TaskState::Done);
    assert_removed(&world, &world.own).await;
    assert!(world.rig.discard_cards().is_empty());
}

#[derive(Clone, Debug)]
enum Step {
    Cancel,
    Merge,
    Dirty,
    DirtyOther,
    Pass,
    Start,
    Answer(&'static str),
}

/// The paths named by cards about unsaved work that nobody has answered yet.
fn open_paths(world: &World) -> Vec<String> {
    world.rig.discard_cards().iter()
        .filter(|card| !card.withdrawn && matches!(card.payload, InteractionPayload::Question { answer: None, .. }))
        .flat_map(|card| DiscardWorktrees::from_body(&card.body).unwrap().tasks.into_iter().flat_map(|entry| entry.paths))
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 32, failure_persistence: None, ..ProptestConfig::default() })]
    // spec: task-close.worktree-removal/ended-task-never-done-with-open-records
    #[test]
    fn an_ended_task_has_no_worktree_that_is_neither_removed_kept_nor_asked_about(steps in proptest::collection::vec(
        prop_oneof![Just(Step::Cancel), Just(Step::Merge), Just(Step::Dirty), Just(Step::DirtyOther), Just(Step::Pass), Just(Step::Start),
            Just(Step::Answer("keep")), Just(Step::Answer("discard"))], 1..12)) {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let world = World::undelivered();
            let other = world.unrecorded("other", ".claude/worktrees/t");
            world.record(&other);
            let mut ended = false;
            for step in steps {
                match step {
                    Step::Cancel if !ended => {
                        world.cancel(user());
                        ended = true;
                    }
                    Step::Merge if !ended => {
                        world.register_pr("pr", "example/repo", 7, HEAD);
                        world.release_node();
                        world.merge("pr", HEAD);
                        ended = true;
                    }
                    Step::Dirty if world.own.exists() => std::fs::write(world.own.join("a.txt"), "a").unwrap(),
                    Step::DirtyOther if other.exists() => std::fs::write(other.join("b.txt"), "b").unwrap(),
                    Step::Pass => world.close().await,
                    Step::Start => world.start().await,
                    Step::Answer(answer) if !open_paths(&world).is_empty() => world.rig.answer_discard(answer),
                    _ => {}
                }
                let task = world.rig.task();
                if task.state.terminal() {
                    let asked = open_paths(&world);
                    for (path, worktree) in &task.worktrees {
                        assert!(matches!(worktree.end, Some(WorktreeEnd::Removed | WorktreeEnd::KeptByUser)) || asked.contains(path), "{path}: {:?}", worktree.end);
                        assert!(worktree.end != Some(WorktreeEnd::Removed) || !Path::new(path).exists(), "{path} is on disk");
                    }
                }
            }
        });
    }
}

// spec: task-close.unrecorded-worktrees/found-by-folder-name
#[tokio::test]
async fn a_worktree_in_another_repository_named_after_the_task_goes_with_it() {
    let world = World::undelivered();
    let other = world.unrecorded("other", ".claude/worktrees/t");
    world.cancel(user());
    world.close().await;
    assert!(!world.own.exists() && !other.exists());
    assert_eq!(world.record_of(&other), Some(WorktreeEnd::Removed));
}

// spec: task-close.unrecorded-worktrees/found-by-pull-request-branch
#[tokio::test]
async fn a_worktree_on_the_branch_of_a_pull_request_of_the_task_goes_with_it() {
    let world = World::undelivered();
    world.register_pr("pr", "example/other", 3, HEAD);
    world.rig.domain.store.lock().unwrap().record_pr_branch(&PrId::from("pr"), "fix/output-base").unwrap();
    let other = world.unrecorded("other", "scratch/fix");
    git::checkout(&other, "fix/output-base");
    world.release_node();
    world.merge("pr", HEAD);
    world.close().await;
    assert!(!other.exists());
}

// spec: task-close.unrecorded-worktrees/unsaved-found-joins-the-card
#[tokio::test]
async fn unsaved_work_in_a_found_worktree_goes_to_the_same_card() {
    let world = World::undelivered();
    let other = world.unrecorded("other", ".claude/worktrees/t");
    git::local_commit(&other);
    world.cancel(user());
    world.close().await;
    assert!(other.exists());
    let detail = world.card().detail(Lang::En);
    assert!(detail.contains("other/.claude/worktrees/t`: 1 commit not pushed"), "{detail}");
}

// spec: task-close.unrecorded-worktrees/never-another-tasks
#[tokio::test]
async fn a_worktree_that_is_not_the_tasks_is_never_touched() {
    let world = World::undelivered();
    world.send(user(), Command::CreateRequest { request_id: "r2".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false });
    world.send(Actor::System, Command::RegisterAgent { agent_id: "agent-b".into(), name: "B".into(), at: 0 });
    world.send(Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: "tb".into(), request_id: "r2".into(), title: "Live".into(), agent_id: Some("agent-b".into()), review_prs: false, dependencies: Default::default(), stack: None,
        launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")) });
    let branch = |pr: &str, name: &str| world.rig.domain.store.lock().unwrap().record_pr_branch(&PrId::from(pr), name).unwrap();
    world.register_pr("pr-main", "example/other", 3, HEAD);
    branch("pr-main", "fix/output-base");
    world.register_pr("pr-shared", "example/other", 4, HEAD);
    branch("pr-shared", "feature-b");
    world.register_pr_of("tb", "pr-live", "example/other", 5, HEAD);
    branch("pr-live", "feature-b");
    let named_after_another = world.unrecorded("other", ".claude/worktrees/tb");
    let on_another_branch = world.unrecorded("other", "scratch/b");
    git::checkout(&on_another_branch, "feature-b");
    let main = world.root.join("other");
    git::checkout(&main, "fix/output-base");
    world.cancel(user());
    world.close().await;
    assert!(named_after_another.exists(), "a folder named after a live task stays");
    assert!(on_another_branch.exists(), "a worktree on the head branch of a live task's pull request stays");
    assert!(main.join(".git").is_dir(), "a main checkout stays");
}

// spec: task-close.unrecorded-worktrees/one-listing-per-repository
#[tokio::test]
async fn the_local_copy_of_a_repository_outside_the_projects_folder_is_listed_once() {
    let world = World::undelivered();
    let outside = crate::test_support::Directory::new();
    let copy = outside.join("copy");
    std::fs::create_dir_all(&copy).unwrap();
    git::repository(&copy);
    let recorded = copy.join(".claude/worktrees/recorded");
    let by_name = copy.join(".claude/worktrees/t");
    git::make_worktree(&copy, &recorded).unwrap();
    git::make_worktree(&copy, &by_name).unwrap();
    world.record(&recorded);
    world.cancel(user());
    world.close().await;
    assert!(!recorded.exists() && !by_name.exists());
}

// spec: task-close.unrecorded-worktrees/missing-checkout-is-skipped
#[tokio::test]
async fn a_pull_request_repository_with_no_local_checkout_is_skipped() {
    let world = World::undelivered();
    world.register_pr("pr", "example/remote-only", 1, HEAD);
    world.release_node();
    world.merge("pr", HEAD);
    world.close().await;
    assert_eq!(world.rig.task().state, TaskState::Done);
    assert_removed(&world, &world.own).await;
}

// spec: task-close.unrecorded-worktrees/one-listing-per-repository
#[tokio::test]
async fn each_repository_is_listed_once_per_close() {
    let world = World::undelivered();
    let others = [world.project("other"), world.project("third")];
    world.register_pr("pr", "example/repo", 7, HEAD);
    world.register_pr("pr2", "example/other", 3, HEAD);
    let repositories: Vec<PathBuf> = others.into_iter().chain([world.root.join("repo")]).collect();
    let before: Vec<usize> = repositories.iter().map(|repo| git::listings(repo)).collect();
    world.release_node();
    world.merge("pr", HEAD);
    world.merge("pr2", HEAD);
    world.close().await;
    assert_eq!(world.rig.task().state, TaskState::Done);
    assert_eq!(repositories.iter().zip(before).map(|(repo, before)| git::listings(repo) - before).collect::<Vec<_>>(), [1, 1, 1]);
}

// spec: task-close.startup-sweep/leftover-of-leave-is-removed
#[tokio::test]
async fn a_worktree_an_older_release_kept_after_leave_it_open_is_removed_at_start() {
    let world = World::left_open_by_an_older_release();
    world.start().await;
    assert_removed(&world, &world.own).await;
}

// spec: task-close.startup-sweep/kept-on-purpose-stays
#[tokio::test]
async fn a_worktree_the_user_kept_on_the_unsaved_work_card_stays() {
    let world = World::undelivered();
    std::fs::write(world.own.join("a.txt"), "a").unwrap();
    world.cancel(user());
    world.close().await;
    world.rig.answer_discard("keep");
    std::fs::remove_file(world.own.join("a.txt")).unwrap();
    world.start().await;
    assert!(world.own.exists());
    assert_eq!(world.rig.discard_cards().len(), 1);
}

/// `t` cancelled and closed, with nothing of it on disk.
async fn ended() -> World {
    let world = World::undelivered();
    world.cancel(user());
    world.close().await;
    assert_eq!(world.rig.task().state, TaskState::Cancelled);
    world
}

// spec: task-close.startup-sweep/unrecorded-leftover-is-found
#[tokio::test]
async fn a_leftover_alondra_never_recorded_is_found_at_start() {
    let world = ended().await;
    let other = world.unrecorded("other", ".claude/worktrees/t");
    git::local_commit(&other);
    world.start().await;
    assert!(other.exists());
    let detail = world.card().detail(Lang::En);
    assert!(detail.contains("other/.claude/worktrees/t`: 1 commit not pushed"), "{detail}");
}

// spec: task-close.startup-sweep/unknown-folder-untouched
#[tokio::test]
async fn a_folder_named_after_no_task_is_not_touched() {
    let world = ended().await;
    let unknown = world.unrecorded("repo", ".claude/worktrees/release-0-3-30");
    world.start().await;
    assert!(unknown.exists());
}

// spec: task-close.startup-sweep/live-task-untouched
#[tokio::test]
async fn the_worktree_of_a_live_task_is_not_touched() {
    let world = World::undelivered();
    world.pause_by_user();
    let (_root, ended) = world.rig.cancelled_with_worktree("tb", &[]);
    world.start().await;
    assert!(!ended.exists(), "the start swept the ended task");
    assert!(world.own.exists());
    assert_eq!(world.record_of(&world.own), None);
    world.assert_paused();
}

// spec: task-close.startup-sweep/reopened-task-keeps-it
#[tokio::test]
async fn a_task_reopened_before_its_leftover_is_removed_keeps_it() {
    let world = World::with(Rig::new(thirty_minutes()));
    world.rig.confirm();
    world.close().await;
    assert_eq!(world.rig.task().state, TaskState::Done);
    let leftover = world.unrecorded("other", ".claude/worktrees/t");
    world.rig.domain.store.lock().unwrap().set_task_worktree(&"t".into(), leftover.to_str().unwrap(), T0).unwrap();
    let domain = world.rig.domain.clone();
    git::during_next_check(&leftover, move || command(&domain, user(), "reopen", Command::ReopenTask { task_id: "t".into() }));
    world.start().await;
    assert!(!world.rig.task().state.terminal());
    assert!(leftover.exists());
    assert_eq!(world.rig.domain.task_worktree(&"t".into()).unwrap().as_deref(), leftover.to_str());
}

// spec: task-close.startup-sweep/two-starts-act-once
#[tokio::test]
async fn two_starts_in_a_row_act_once() {
    let clean = ended().await;
    let leftover = clean.unrecorded("other", ".claude/worktrees/t");
    clean.start().await;
    let records = clean.rig.task().worktrees.len();
    clean.start().await;
    assert!(!leftover.exists());
    assert_eq!(clean.rig.task().worktrees.len(), records);
    let unsaved = ended().await;
    git::local_commit(&unsaved.unrecorded("other", ".claude/worktrees/t"));
    unsaved.start().await;
    unsaved.start().await;
    unsaved.card();
}

// spec: task-close.startup-sweep/no-sweep-between-starts
#[test]
fn nothing_is_swept_while_the_daemon_runs_and_no_task_ends() {
    clock::VirtualRuntime::new(T0).unwrap().block_on(async {
        let world = ended().await;
        let unswept = world.activity().1;
        let closer = tokio::spawn(crate::task_closer::run(world.rig.domain.clone(), world.rig.sessions.clone(), Timing::new(thirty_minutes())));
        clock::sleep(Duration::from_secs(60)).await;
        assert!(world.activity().1 > unswept, "the start swept");
        let leftover = world.unrecorded("other", ".claude/worktrees/t");
        let before = world.activity().1;
        let from = clock::instant();
        clock::sleep(Duration::from_secs(24 * 60 * 60)).await;
        assert!(clock::instant() - from >= Duration::from_secs(24 * 60 * 60));
        assert!(!closer.is_finished(), "the daemon's closer is still running");
        assert!(leftover.exists());
        assert_eq!(world.activity().1, before, "no worktree list was asked");
        closer.abort();
        let _ = closer.await;
    });
}

// spec: task-close.merged-work/stored-task-ends-at-start
#[tokio::test]
async fn a_task_stored_with_its_work_already_merged_ends_when_the_daemon_starts() {
    let mut world = World::undelivered();
    world.register_pr("pr", "example/repo", 7, HEAD);
    world.release_node();
    let database = crate::domain_store::active_path(&world.rig._home.0);
    rusqlite::Connection::open(database).unwrap()
        .execute("UPDATE pull_requests SET state='merged', merged_head=?1 WHERE id='pr'", [HEAD]).unwrap();
    world.reopen_domain();
    world.close().await;
    assert_eq!(world.rig.task().state, TaskState::Done);
    assert_eq!(world.rig.task().wrap_up.work_merged, ["example/repo#7"]);
    let history = world.rig.domain.store.lock().unwrap().task_history(&"t".into()).unwrap();
    assert!(history.iter().any(|step| step.summary == "Ended because its work was merged in example/repo#7"), "{history:?}");
}

// spec: task-close.merged-work/unproven-checklist-answers
#[tokio::test]
async fn closing_the_task_from_the_unproven_card_finishes_it_and_releases_its_worktrees() {
    let world = World::undelivered();
    let plan = "- [ ] Prepare the release\n- [ ] Publish the release\n";
    world.send(Actor::System, Command::HoldHook {
        interaction_id: "plan".into(), task_id: "t".into(), agent_id: SESSION.into(), hold: Hold::Plan, body: plan.into(), options: Hold::Plan.options(),
        card: CardSpec::new(CardKind::Review, "Review the release plan").content(ContentKind::Plan, plan),
    });
    world.send(user(), Command::AnswerQuestion { attachments: vec![], interaction_id: "plan".into(), option_id: Hold::APPROVE.into(), inputs: Default::default() });
    world.register_pr("pr", "example/repo", 7, HEAD);
    world.pause_by_user();
    world.merge("pr", HEAD);
    world.assert_paused();
    let card = world.rig.domain.state().unwrap().interactions.values()
        .find(|card| card.system_card == Some(SystemCard::MergedUnproven)).expect("the card about the unproven points").id.clone();
    assert!(world.own.exists());
    world.send(user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card, option_id: MERGED_CLOSE.into(), inputs: Default::default() });
    world.close().await;
    assert_eq!(world.rig.task().state, TaskState::Done);
    assert_removed(&world, &world.own).await;
}

// spec: task-close.merged-work/merge-observed-twice
#[tokio::test]
async fn a_merge_observed_twice_releases_the_worktrees_once() {
    let world = World::undelivered();
    world.register_pr("pr", "example/repo", 7, HEAD);
    world.pause_by_user();
    let repository = world.root.join("repo");
    let before = git::listings(&repository);
    world.merge("pr", HEAD);
    world.merge("pr", HEAD);
    world.close().await;
    world.merge("pr", HEAD);
    world.close().await;
    assert_eq!(world.rig.task().state, TaskState::Done);
    assert_eq!(world.merged_ends(), 1);
    let ends = world.rig.domain.state().unwrap().lifecycle_journal.read(&TaskId::from("t")).unwrap().iter()
        .filter(|record| matches!(record, LifecycleRecord::WorkMerged { .. })).count();
    assert_eq!(ends, 1);
    assert_eq!(git::listings(&repository) - before, 1, "one release listed the repository");
    assert_removed(&world, &world.own).await;
}

// spec: task-close.merged-work/no-work-no-end
#[tokio::test]
async fn a_paused_task_with_no_pull_request_keeps_its_worktree_when_the_daemon_starts() {
    let mut world = World::undelivered();
    world.pause_by_user();
    world.reopen_domain();
    world.start().await;
    world.assert_paused();
    assert!(world.own.exists());
    assert_eq!(world.record_of(&world.own), None);
}

// spec: task-close.open-task-lock/existing-worktrees-locked
#[tokio::test]
async fn each_start_of_the_daemon_locks_the_worktrees_of_the_tasks_that_are_open() {
    let world = World::undelivered();
    assert!(!git::is_locked(&world.own), "the previous version made it unlocked");
    world.start().await;
    assert!(git::is_locked(&world.own));
    assert_eq!(git::locked_for(&world.own).as_deref(), Some(alondra_engine_ports::worktrees::slug("t").as_str()), "the lock names the open task");
}

impl World {
    /// The task's worktree is locked for it, as it is while the task is open.
    async fn locked_while_open(&self) {
        self.start().await;
        let repository = self.root.join("repo");
        assert!(git::is_locked(&self.own) && git::locks_of(&repository) == 1, "the worktree of the open task is locked");
    }

    /// The task ended and its worktree is gone and no lock of it is left in git.
    async fn ended_unlocked(&self) {
        assert_removed(self, &self.own).await;
        assert_eq!(git::locks_of(&self.root.join("repo")), 0, "no lock of the removed worktree is left");
    }
}

// spec: task-close.open-task-lock/end-unlocks-and-removes
#[tokio::test]
async fn cancelling_a_task_removes_its_locked_worktree_and_leaves_no_lock() {
    let world = World::undelivered();
    world.locked_while_open().await;
    world.cancel(user());
    world.close().await;
    world.ended_unlocked().await;
}

// spec: task-close.open-task-lock/end-unlocks-and-removes
#[tokio::test]
async fn a_task_that_ends_because_its_work_is_merged_removes_its_locked_worktree_and_leaves_no_lock() {
    let world = World::undelivered();
    world.register_pr("pr", "example/repo", 7, HEAD);
    world.locked_while_open().await;
    world.pause_by_user();
    world.merge("pr", HEAD);
    world.close().await;
    assert_eq!(world.rig.task().state, TaskState::Done);
    world.ended_unlocked().await;
}

// spec: task-close.open-task-lock/end-unlocks-and-removes
#[tokio::test]
async fn accepting_the_close_of_merged_work_removes_the_locked_worktree_and_leaves_no_lock() {
    let world = World::undelivered();
    let plan = "- [ ] Prepare the release\n- [ ] Publish the release\n";
    world.send(Actor::System, Command::HoldHook {
        interaction_id: "plan".into(), task_id: "t".into(), agent_id: SESSION.into(), hold: Hold::Plan, body: plan.into(), options: Hold::Plan.options(),
        card: CardSpec::new(CardKind::Review, "Review the release plan").content(ContentKind::Plan, plan),
    });
    world.send(user(), Command::AnswerQuestion { attachments: vec![], interaction_id: "plan".into(), option_id: Hold::APPROVE.into(), inputs: Default::default() });
    world.register_pr("pr", "example/repo", 7, HEAD);
    world.locked_while_open().await;
    world.pause_by_user();
    world.merge("pr", HEAD);
    let card = world.rig.domain.state().unwrap().interactions.values()
        .find(|card| card.system_card == Some(SystemCard::MergedUnproven)).expect("the card about the unproven points").id.clone();
    world.send(user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card, option_id: MERGED_CLOSE.into(), inputs: Default::default() });
    world.close().await;
    assert_eq!(world.rig.task().state, TaskState::Done);
    world.ended_unlocked().await;
}

// spec: task-close.open-task-lock/kept-worktree-unlocked
#[tokio::test]
async fn a_worktree_the_user_keeps_with_unsaved_work_is_unlocked() {
    let world = World::undelivered();
    world.start().await;
    std::fs::write(world.own.join("a.txt"), "a").unwrap();
    world.cancel(user());
    world.close().await;
    world.rig.answer_discard("keep");
    world.close().await;
    assert!(world.own.exists());
    assert!(!git::is_locked(&world.own), "it is the user's from then on");
}
