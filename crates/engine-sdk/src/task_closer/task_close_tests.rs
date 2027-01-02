//! The closer suite of the component `task-close`: every end releases the task's worktrees, the
//! ones Alondra never recorded too, and each start of the daemon releases what earlier ends left.
use super::*;
use alondra_domain_model::discard_worktrees::{DISCARD_WORK_LABEL, KEEP_WORKTREES_LABEL};
use alondra_domain_model::close_problem::MERGED_CLOSE;
use alondra_core::text::Lang;
use alondra_domain_model::{CardKind, ContentKind, Hold, LifecycleRecord, MergeMethod, NodeEvent, Pause, PauseCleanup, PauseReason, PrId, PrState, Relaunch, WorktreeEnd, WorktreeOrigin};
use alondra_engine_doubles::worktrees as git;
use alondra_engine_ports::worktrees::Worktrees as _;
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHERS_REASON: &str = "release running";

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
            head: head.into(), base: "main".into(), branch: None, allowed_methods: vec![MergeMethod::Squash], worktree: None });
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

// spec: task-close/worktree-removal/every-end-removes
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

// spec: task-close/worktree-removal/archive-removes-a-leftover
#[tokio::test]
async fn archiving_a_finished_task_removes_the_worktree_it_still_has() {
    let world = World::left_open_by_an_older_release();
    world.rig.pass(T0).await;
    assert!(world.own.exists(), "nothing happens until the user archives it");
    world.send(user(), Command::ArchiveTask { task_id: "t".into(), archived: true });
    world.rig.pass(T0 + MINUTE).await;
    assert_removed(&world, &world.own).await;
}

// spec: task-close/worktree-removal/unsaved-work-asks-once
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

// spec: task-close/worktree-removal/unsaved-answers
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

// spec: task-close/worktree-removal/leave-session-open-still-removes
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

// spec: task-close/worktree-removal/squash-merged-branch-is-saved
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
    Lock,
    LockOther,
    Unlock,
    UnlockOther,
}

/// The cards about unsaved work that nobody has answered yet.
fn open_cards(world: &World) -> Vec<alondra_domain_model::Interaction> {
    world.rig.discard_cards().into_iter()
        .filter(|card| !card.withdrawn && matches!(card.payload, InteractionPayload::Question { answer: None, .. })).collect()
}

fn answer_open_card(world: &World, option: &str) {
    world.send(user(), Command::AnswerQuestion { attachments: vec![], interaction_id: open_cards(world)[0].id.clone(), option_id: option.into(), inputs: Default::default() });
}

fn open_paths(world: &World) -> Vec<String> {
    open_cards(world).iter()
        .flat_map(|card| DiscardWorktrees::from_body(&card.body).unwrap().tasks.into_iter().flat_map(|entry| entry.paths))
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 32, failure_persistence: None, ..ProptestConfig::default() })]
    // spec: task-close/worktree-removal/ended-task-never-done-with-open-records
    #[test]
    fn an_ended_task_has_no_worktree_that_is_neither_removed_kept_asked_about_nor_left_locked(steps in proptest::collection::vec(
        prop_oneof![Just(Step::Cancel), Just(Step::Merge), Just(Step::Dirty), Just(Step::DirtyOther), Just(Step::Pass), Just(Step::Start),
            Just(Step::Answer("keep")), Just(Step::Answer("discard")),
            Just(Step::Lock), Just(Step::LockOther), Just(Step::Unlock), Just(Step::UnlockOther)], 1..16)) {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let world = World::undelivered();
            let other = world.unrecorded("other", ".claude/worktrees/t");
            world.record(&other);
            let mut ended = false;
            let mut locked = BTreeSet::new();
            let mut locked_when_tried = BTreeMap::new();
            for step in steps {
                if matches!(step, Step::Start) || matches!(step, Step::Pass) && !world.rig.task().state.terminal() {
                    locked_when_tried = [&world.own, &other].map(|dir| (dir.display().to_string(), locked.contains(dir))).into();
                }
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
                    Step::Answer(answer) if !open_paths(&world).is_empty() => answer_open_card(&world, answer),
                    Step::Lock | Step::LockOther => {
                        let dir = if matches!(step, Step::Lock) { &world.own } else { &other };
                        if dir.exists() {
                            git::lock_by_other(dir, OTHERS_REASON);
                            locked.insert(dir.clone());
                        }
                    }
                    Step::Unlock | Step::UnlockOther => {
                        let dir = if matches!(step, Step::Unlock) { &world.own } else { &other };
                        git::unlock_by_other(dir);
                        locked.remove(dir);
                    }
                    _ => {}
                }
                let task = world.rig.task();
                if task.state.terminal() {
                    let asked = open_paths(&world);
                    for (path, worktree) in &task.worktrees {
                        let left_locked = worktree.end == Some(WorktreeEnd::LeftLocked) && locked_when_tried[path];
                        assert!(matches!(worktree.end, Some(WorktreeEnd::Removed | WorktreeEnd::KeptByUser)) || asked.contains(path) || left_locked, "{path}: {:?}", worktree.end);
                        assert!(worktree.end != Some(WorktreeEnd::Removed) || !Path::new(path).exists(), "{path} is on disk");
                    }
                    for dir in &locked {
                        assert!(dir.exists(), "{} is locked by another program and gone", dir.display());
                    }
                }
            }
        });
    }
}

// spec: task-close/unrecorded-worktrees/found-by-folder-name
#[tokio::test]
async fn a_worktree_in_another_repository_named_after_the_task_goes_with_it() {
    let world = World::undelivered();
    let other = world.unrecorded("other", ".claude/worktrees/t");
    world.cancel(user());
    world.close().await;
    assert!(!world.own.exists() && !other.exists());
    assert_eq!(world.record_of(&other), Some(WorktreeEnd::Removed));
}

/// Where an agent makes a worktree of another repository, none of them a folder Alondra keeps for it.
const OTHERS_FOLDERS: [&str; 3] = ["no record", "the record of another repository", "beside the checkout"];

/// A worktree of the project `other` that the agent of `t` made in `folder`, and that Alondra
/// recorded when its pull request was registered.
fn made_by_the_agent(world: &World, folder: &str) -> PathBuf {
    let other = world.project("other");
    let dir = match folder {
        "no record" => world.root.join("volume/other/parse-config"),
        "beside the checkout" => world.root.join("other-parse-config"),
        _ => on_the_volume(world, "release").with_file_name("parse-config"),
    };
    git::make_worktree(&other, &dir).unwrap();
    git::checkout(&dir, "fix/parse-config");
    world.entered(&dir);
    dir
}

impl World {
    fn entered(&self, dir: &Path) {
        self.send(Actor::System, Command::RecordTaskWorktree { task_id: "t".into(), path: dir.display().to_string(),
            origin: WorktreeOrigin::Entered, branch: Some("fix/parse-config".into()) });
    }

    /// Task `t` done with the worktree its agent made recorded as the user's own, as a release that
    /// could not tell who made it left it.
    async fn done_as_the_users_own() -> (Self, PathBuf) {
        let world = Self::undelivered();
        let made = made_by_the_agent(&world, "no record");
        let at = alondra_core::now_millis();
        git::made_at(&made, BEFORE_ANY_TASK);
        world.end_merged().await;
        assert_eq!(world.rig.task().state, TaskState::Done);
        assert_eq!(world.record_of(&made), Some(WorktreeEnd::UsersOwn));
        git::made_at(&made, at);
        (world, made)
    }
}

const BEFORE_ANY_TASK: i64 = 1;

// spec: task-close/agent-made-worktrees/a-clean-worktree-the-agent-made-goes-when-its-task-ends
#[tokio::test]
async fn a_worktree_of_another_repository_the_agent_made_goes_with_its_task() {
    for folder in OTHERS_FOLDERS {
        for end in ["cancelled", "merged"] {
            let world = World::undelivered();
            let made = made_by_the_agent(&world, folder);
            if end == "merged" {
                world.end_merged().await;
            } else {
                world.cancel(user());
                world.close().await;
            }
            assert_eq!((world.record_of(&made), made.exists()), (Some(WorktreeEnd::Removed), false), "{folder}, {end}");
            let branch = format!("worktree-{}", made.file_name().unwrap().to_string_lossy());
            assert!(git::branch_exists(&world.root.join("other"), &branch), "{folder}, {end}: its branch stays");
            world.assert_no_card(folder);
        }
    }
}

// spec: task-close/agent-made-worktrees/unsaved-work-in-a-worktree-the-agent-made-goes-to-the-card
#[tokio::test]
async fn unsaved_work_in_a_worktree_of_another_repository_goes_to_the_card() {
    for said in ["1 uncommitted file", "1 commit not pushed"] {
        let world = World::undelivered();
        let made = made_by_the_agent(&world, "no record");
        if said == "1 uncommitted file" {
            std::fs::write(made.join("notes.md"), "draft").unwrap();
        } else {
            git::local_commit(&made);
        }
        let before = files_of(&made);
        world.cancel(user());
        world.close().await;
        assert_eq!(files_of(&made), before, "{said}");
        let detail = world.card().detail(Lang::En);
        assert!(detail.contains(&format!("volume/other/parse-config`: {said}")), "{detail}");
        world.rig.answer_discard("discard");
        world.close().await;
        assert!(!made.exists(), "{said}: the user discarded it");
        assert_eq!(world.record_of(&made), Some(WorktreeEnd::Removed), "{said}");
    }
}

// spec: task-close/agent-made-worktrees/a-worktree-the-agent-did-not-make-stays-as-the-user-s-own
#[tokio::test]
async fn a_recorded_worktree_the_agent_did_not_make_stays_as_the_users_own() {
    for whose in ["made before the task", "the main checkout"] {
        let world = World::undelivered();
        let dir = if whose == "the main checkout" {
            let other = world.project("other");
            std::fs::write(other.join("README.md"), "other").unwrap();
            git::commit(&other);
            world.entered(&other);
            other
        } else {
            let dir = made_by_the_agent(&world, "no record");
            git::made_at(&dir, BEFORE_ANY_TASK);
            dir
        };
        let before = files_of(&dir);
        assert!(!before.is_empty());
        world.cancel(user());
        world.close().await;
        world.start().await;
        assert_eq!(files_of(&dir), before, "{whose}");
        assert_eq!(world.record_of(&dir), Some(WorktreeEnd::UsersOwn), "{whose}");
        world.assert_no_card(whose);
    }
}

// spec: task-close/agent-made-worktrees/a-worktree-an-earlier-task-s-agent-made-goes-with-the-task-that-took-it-over
#[tokio::test]
async fn a_worktree_an_earlier_tasks_agent_made_goes_with_the_task_that_took_it_over() {
    let world = World::undelivered();
    let made = made_by_the_agent(&world, "no record");
    let elsewhere = crate::test_support::Directory::new();
    world.never_started("t-b", &elsewhere);
    world.taken_over_by("t-b", &made);
    world.cancel(user());
    world.close().await;
    assert_eq!((world.record_of(&made), made.exists()), (Some(WorktreeEnd::HandedOver), true));
    world.send(user(), Command::CancelTask { task_id: "t-b".into(), reason: None });
    world.close().await;
    assert_eq!((world.end_of("t-b", &made), made.exists()), (Some(Some(WorktreeEnd::Removed)), false));
    world.assert_no_card("taken over");
}

// spec: task-close/agent-made-worktrees/the-start-releases-what-an-older-version-recorded-as-the-user-s-own
#[tokio::test]
async fn the_start_releases_a_worktree_an_older_version_took_for_the_users() {
    let (world, made) = World::done_as_the_users_own().await;
    world.start().await;
    assert_eq!((world.record_of(&made), made.exists()), (Some(WorktreeEnd::Removed), false));
    world.assert_no_card("clean");
}

// spec: task-close/agent-made-worktrees/the-start-releases-what-an-older-version-recorded-as-the-user-s-own
#[tokio::test]
async fn the_start_asks_once_about_unsaved_work_an_older_version_took_for_the_users() {
    let (world, made) = World::done_as_the_users_own().await;
    std::fs::write(made.join("notes.md"), "draft").unwrap();
    let before = files_of(&made);
    for _ in 0..2 {
        world.start().await;
        assert_eq!(files_of(&made), before);
        let detail = world.card().detail(Lang::En);
        assert!(detail.contains("volume/other/parse-config`: 1 uncommitted file"), "{detail}");
    }
}

// spec: task-close/agent-made-worktrees/the-start-releases-what-an-older-version-recorded-as-the-user-s-own
#[tokio::test]
async fn the_start_leaves_a_worktree_taken_for_the_users_that_is_locked_in_use_or_not_the_agents() {
    for (case, end) in [("locked", WorktreeEnd::LeftLocked), ("in use", WorktreeEnd::UsersOwn),
        ("made before the task", WorktreeEnd::UsersOwn), ("made after its end", WorktreeEnd::UsersOwn)] {
        let (world, made) = World::done_as_the_users_own().await;
        let elsewhere = crate::test_support::Directory::new();
        match case {
            "locked" => git::lock_by_other(&made, OTHERS_REASON),
            "in use" => {
                world.never_started("t-b", &elsewhere);
                world.taken_over_by("t-b", &made);
            }
            "made before the task" => git::made_at(&made, BEFORE_ANY_TASK),
            _ => git::made_at(&made, alondra_core::now_millis() + MINUTE),
        }
        let before = files_of(&made);
        assert!(!before.is_empty());
        world.start().await;
        assert_eq!(files_of(&made), before, "{case}");
        assert_eq!(world.record_of(&made), Some(end), "{case}");
        world.assert_no_card(case);
    }
}

// spec: task-close/unrecorded-worktrees/found-by-pull-request-branch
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

// spec: task-close/unrecorded-worktrees/unsaved-found-joins-the-card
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

// spec: task-close/unrecorded-worktrees/never-another-tasks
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

// spec: task-close/unrecorded-worktrees/one-listing-per-repository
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

// spec: task-close/unrecorded-worktrees/missing-checkout-is-skipped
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

// spec: task-close/unrecorded-worktrees/one-listing-per-repository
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

// spec: task-close/startup-sweep/leftover-of-leave-is-removed
#[tokio::test]
async fn a_worktree_an_older_release_kept_after_leave_it_open_is_removed_at_start() {
    let world = World::left_open_by_an_older_release();
    world.start().await;
    assert_removed(&world, &world.own).await;
}

// spec: task-close/startup-sweep/kept-on-purpose-stays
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

// spec: task-close/startup-sweep/a-clean-leftover-worktree-of-a-cancelled-task-is-removed-at-start
#[tokio::test]
async fn the_start_removes_the_leftover_of_a_cancelled_task() {
    let world = World::undelivered();
    let root = crate::test_support::Directory::new();
    let dir = world.never_started("tb", &root);
    world.send(user(), Command::CancelTask { task_id: "tb".into(), reason: None });
    assert!(dir.exists(), "nothing has released it yet");
    world.start().await;
    assert!(!dir.exists());
    assert_eq!(world.end_of("tb", &dir), Some(Some(WorktreeEnd::Removed)));
}

/// `t` cancelled and closed, with nothing of it on disk.
async fn ended() -> World {
    let world = World::undelivered();
    world.cancel(user());
    world.close().await;
    assert_eq!(world.rig.task().state, TaskState::Cancelled);
    world
}

// spec: task-close/startup-sweep/unrecorded-leftover-is-found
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

// spec: task-close/startup-sweep/unknown-folder-untouched
#[tokio::test]
async fn a_folder_named_after_no_task_is_not_touched() {
    let world = ended().await;
    let unknown = world.unrecorded("repo", ".claude/worktrees/release-0-3-30");
    std::fs::write(unknown.join("notes.md"), "draft").unwrap();
    world.start().await;
    assert!(unknown.exists());
}

// spec: task-close/startup-sweep/live-task-untouched
#[tokio::test]
async fn the_worktree_of_a_live_task_is_not_touched() {
    let world = World::undelivered();
    std::fs::create_dir_all(world.own.join("src")).unwrap();
    std::fs::write(world.own.join("src/a.rs"), "fn a() {}\n").unwrap();
    world.pause_by_user();
    let (_root, ended) = world.rig.cancelled_with_worktree("tb", &[]);
    world.start().await;
    assert!(!ended.exists(), "the start swept the ended task");
    assert!(world.own.exists());
    assert_eq!(world.record_of(&world.own), None);
    world.assert_paused();
}

/// The worktree "t-old" of `world`'s task, which it recorded and Alondra already recorded as
/// removed, still on disk: what only the sweep of ended tasks' worktrees removes.
fn left_by_the_task(world: &World) -> PathBuf {
    let old = world.unrecorded("repo", ".claude/worktrees/t-old");
    world.record(&old);
    world.send(Actor::System, Command::ReleaseTaskWorktree { task_id: "t".into(), path: old.display().to_string(), end: WorktreeEnd::Removed });
    old
}

// spec: task-close/orphan-worktrees/ended-task-worktree-removed
#[tokio::test]
async fn a_clean_published_worktree_of_an_ended_task_is_removed() {
    let done = World::with(Rig::new(thirty_minutes()));
    let old = left_by_the_task(&done);
    done.rig.confirm();
    done.start().await;
    assert_eq!(done.rig.task().state, TaskState::Done);
    assert!(!old.exists(), "the start removes the worktree a done task recorded");
    assert!(git::branch_exists(&done.root.join("repo"), "worktree-t-old"), "its branch stays");

    let cancelled = World::undelivered();
    let old = left_by_the_task(&cancelled);
    cancelled.cancel(user());
    cancelled.close().await;
    assert_eq!(cancelled.rig.task().state, TaskState::Cancelled);
    assert!(!old.exists(), "the end of a task removes the worktree a cancelled task recorded");
    assert!(git::branch_exists(&cancelled.root.join("repo"), "worktree-t-old"), "its branch stays");
}

/// Every file under `dir`, with its content.
fn files_of(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = vec![];
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                files.push((path.strip_prefix(dir).unwrap().to_path_buf(), std::fs::read(&path).unwrap()));
            }
        }
    }
    files.sort();
    files
}

/// A worktree `name` on the worktrees volume of `world`, of the project `repo`, that Alondra never recorded.
fn on_the_volume(world: &World, name: &str) -> PathBuf {
    use alondra_engine_ports::worktrees::Repository;
    let volume = world.root.join("volume");
    std::fs::create_dir_all(&volume).unwrap();
    let worktrees = world.rig.domain.ports().worktrees();
    let root = worktrees.capture_root(&volume).unwrap();
    let dir = root.path.join("repo").join(name);
    worktrees.restore(&dir, &Repository { repository: world.root.join("repo").canonicalize().unwrap(), root: root.clone() }).unwrap();
    git::make_worktree(&world.root.join("repo"), &dir).unwrap();
    dir
}

// spec: task-close/orphan-worktrees/unrecorded-worktree-kept-and-listed
#[tokio::test]
async fn a_worktree_no_task_recorded_stays_with_its_files_and_is_written_down_for_doctor() {
    for path in ["repo/.claude/worktrees/release-0-3-102", "volume"] {
        let world = World::undelivered();
        let unrecorded = match path {
            "volume" => on_the_volume(&world, "release-0-3-102"),
            _ => world.unrecorded("repo", path.strip_prefix("repo/").unwrap()),
        };
        assert!(world.rig.domain.ports().worktrees().stored(&unrecorded).is_some() || path != "volume", "the folder is on the volume");
        let before = files_of(&unrecorded);
        assert!(!before.is_empty());
        world.cancel(user());
        world.close().await;
        world.start().await;
        assert_eq!(files_of(&unrecorded), before, "{path}: the folder stays with every file it had");
        let listed = alondra_core::unrecorded_worktrees::read(&world.rig._home.0);
        assert!(listed.iter().any(|listed| canonical(listed) == canonical(&unrecorded)), "{path}: doctor lists it: {listed:?}");
    }
}

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

// spec: task-close/orphan-worktrees/unsafe-worktree-kept
#[tokio::test]
async fn a_worktree_of_an_ended_task_with_anything_to_lose_stays() {
    for state in ["modified", "untracked", "unpushed commit", "locked"] {
        let world = World::with(Rig::new(thirty_minutes()));
        let own = world.own.clone();
        std::fs::create_dir_all(own.join("src")).unwrap();
        std::fs::write(own.join("src/a.rs"), "fn a() {}\n").unwrap();
        match state {
            "modified" => {
                git::commit(&own);
                git::forget_own_commits(&own);
                std::fs::write(own.join("src/a.rs"), "fn a() { b() }\n").unwrap();
            }
            "untracked" => {}
            "unpushed commit" => {
                git::local_commit(&own);
            }
            _ => {
                git::commit(&own);
                git::forget_own_commits(&own);
                git::lock_by_other(&own, OTHERS_REASON);
            }
        }
        world.rig.confirm();
        world.start().await;
        assert!(own.join("src/a.rs").exists(), "{state}: every file stays");
    }
}

impl World {
    /// The task ends because its work was merged, with no agent running for it.
    async fn end_merged(&self) {
        self.register_pr("pr", "example/repo", 7, HEAD);
        self.release_node();
        self.merge("pr", HEAD);
        self.close().await;
    }

    fn assert_no_card(&self, case: &str) {
        assert!(self.rig.cards().is_empty() && self.rig.discard_cards().is_empty(), "{case}: {:?} {:?}", self.rig.cards(), self.rig.discard_cards());
    }

    /// Task `t` done while another program had its worktree, with nothing unsaved, locked.
    async fn done_left_locked() -> Self {
        let world = Self::undelivered();
        git::lock_by_other(&world.own, OTHERS_REASON);
        world.end_merged().await;
        world.assert_left_locked();
        world
    }

    fn assert_left_locked(&self) {
        assert_eq!(self.rig.task().state, TaskState::Done);
        assert_eq!(self.record_of(&self.own), Some(WorktreeEnd::LeftLocked));
    }
}

// spec: task-close/orphan-worktrees/locked-by-another-lets-the-task-end
#[tokio::test]
async fn a_task_ends_although_another_program_locked_its_worktree() {
    for (end, unsaved, state) in [("accepted", false, TaskState::Done), ("cancelled", false, TaskState::Cancelled), ("merged", false, TaskState::Done), ("cancelled", true, TaskState::Cancelled)] {
        let case = format!("{end}, unsaved work: {unsaved}");
        let world = World::undelivered();
        std::fs::write(world.own.join("a.rs"), "fn a() {}\n").unwrap();
        git::commit(&world.own);
        git::forget_own_commits(&world.own);
        if unsaved {
            std::fs::write(world.own.join("notes.md"), "draft").unwrap();
        }
        git::lock_by_other(&world.own, OTHERS_REASON);
        let before = files_of(&world.own);
        match end {
            "accepted" => {
                world.rig.accept_a_pr_and_merge_it(None);
                world.rig.confirm();
                world.close().await;
            }
            "merged" => world.end_merged().await,
            _ => {
                world.cancel(user());
                world.close().await;
            }
        }
        assert_eq!(world.rig.task().state, state, "{case}");
        world.assert_no_card(&case);
        assert_eq!(files_of(&world.own), before, "{case}: every file stays");
        assert_eq!(git::reason_of_other(&world.own).as_deref(), Some(OTHERS_REASON), "{case}");
        assert_eq!(world.record_of(&world.own), Some(WorktreeEnd::LeftLocked), "{case}");
    }
}

// spec: task-close/orphan-worktrees/still-locked-stays
#[tokio::test]
async fn a_worktree_still_locked_at_the_next_start_stays_without_a_card() {
    let world = World::done_left_locked().await;
    std::fs::write(world.own.join("notes.md"), "draft").unwrap();
    let before = files_of(&world.own);
    world.start().await;
    assert_eq!(files_of(&world.own), before);
    world.assert_left_locked();
    world.assert_no_card("still locked");
}

// spec: task-close/orphan-worktrees/lock-gone-clean-removed
#[tokio::test]
async fn a_clean_worktree_is_removed_once_the_other_programs_lock_is_gone() {
    for event in ["the daemon starts", "another task ends"] {
        let world = World::done_left_locked().await;
        git::unlock_by_other(&world.own);
        world.close().await;
        assert!(world.own.exists(), "no timer watches the lock");
        if event == "the daemon starts" {
            world.start().await;
        } else {
            let elsewhere = crate::test_support::Directory::new();
            world.never_started("t-b", &elsewhere);
            world.send(user(), Command::CancelTask { task_id: "t-b".into(), reason: None });
            world.close().await;
            assert_eq!(world.rig.domain.state().unwrap().tasks[&TaskId::from("t-b")].state, TaskState::Cancelled);
        }
        assert_removed(&world, &world.own).await;
        assert!(git::branch_exists(&world.root.join("repo"), "worktree-t"), "{event}: its branch stays");
        world.assert_no_card(event);
    }
}

// spec: task-close/orphan-worktrees/lock-gone-clean-removed
#[test]
fn no_virtual_time_passes_while_the_start_waits_for_git_to_remove_a_worktree() {
    clock::VirtualRuntime::new(T0).unwrap().block_on(async {
        let world = World::done_left_locked().await;
        git::unlock_by_other(&world.own);
        let repo = world.root.join("repo");
        let asked = git::listings(&repo);
        let answer = git::hold_next_listing(&repo);
        let closer = tokio::spawn(crate::task_closer::run(world.rig.domain.clone(), world.rig.sessions.clone(), Timing::new(thirty_minutes())));
        while git::listings(&repo) == asked {
            tokio::task::yield_now().await;
        }
        assert_ne!(clock::working(), 0, "the clock waits for the start while git has not answered");
        answer.send(()).unwrap();
        clock::sleep(Duration::from_secs(1)).await;
        assert!(!world.own.exists(), "the start removed the worktree before the clock moved");
        closer.abort();
        let _ = closer.await;
    });
}

// spec: task-close/orphan-worktrees/lock-gone-unsaved-asks
#[tokio::test]
async fn a_worktree_with_unsaved_work_goes_to_the_card_once_the_lock_is_gone() {
    for earlier in [None, Some("discard"), Some("keep")] {
        let world = match earlier {
            None => World::done_left_locked().await,
            Some(answer) => {
                let world = World::undelivered();
                std::fs::write(world.own.join("a.txt"), "a").unwrap();
                world.cancel(user());
                world.close().await;
                world.rig.answer_discard(answer);
                world.close().await;
                assert_eq!(world.own.exists(), answer == "keep");
                world.send(user(), Command::ReopenTask { task_id: "t".into() });
                world.send(user(), Command::AssignTask { task_id: "t".into(), agent_id: SESSION.into(), model: None });
                if !world.own.exists() {
                    git::make_worktree(&world.root.join("repo"), &world.own).unwrap();
                }
                world.record(&world.own);
                git::commit(&world.own);
                git::forget_own_commits(&world.own);
                git::lock_by_other(&world.own, OTHERS_REASON);
                world.rig.deliver_and_accept();
                world.rig.confirm();
                world.close().await;
                world.assert_left_locked();
                world
            }
        };
        git::unlock_by_other(&world.own);
        std::fs::write(world.own.join("notes.md"), "draft").unwrap();
        let before = files_of(&world.own);
        world.start().await;
        world.start().await;
        assert_eq!(files_of(&world.own), before, "{earlier:?}: every file stays");
        assert_eq!(world.rig.discard_cards().len(), 1 + usize::from(earlier.is_some()), "{earlier:?}: one new card");
        let open = open_cards(&world);
        assert_eq!(open.len(), 1, "{earlier:?}");
        let card = DiscardWorktrees::from_body(&open[0].body).unwrap();
        let detail = card.detail(Lang::En);
        assert!(detail.contains("repo/.claude/worktrees/t`: 1 uncommitted file"), "{earlier:?}: {detail}");
        assert_eq!(card.options().0.iter().map(|option| option.label.as_str()).collect::<Vec<_>>(), [DISCARD_WORK_LABEL, KEEP_WORKTREES_LABEL]);
    }
}

// spec: task-close/orphan-worktrees/discard-waits-for-the-lock
#[tokio::test]
async fn discarding_the_work_of_a_worktree_another_program_locked_waits_for_the_lock() {
    let world = World::undelivered();
    std::fs::write(world.own.join("notes.md"), "draft").unwrap();
    world.end_merged().await;
    assert_eq!(world.rig.task().state, TaskState::Done);
    git::lock_by_other(&world.own, OTHERS_REASON);
    let before = files_of(&world.own);
    world.rig.answer_discard("discard");
    world.close().await;
    world.start().await;
    assert_eq!(files_of(&world.own), before, "locked, every file stays");
    git::unlock_by_other(&world.own);
    world.start().await;
    assert_removed(&world, &world.own).await;
}

// spec: task-close/orphan-worktrees/locked-and-handed-over
#[tokio::test]
async fn a_locked_worktree_another_open_task_works_in_is_handed_over() {
    let world = World::undelivered();
    let elsewhere = crate::test_support::Directory::new();
    world.never_started("tb", &elsewhere);
    world.send(Actor::System, Command::RecordTaskWorktree { task_id: "tb".into(), path: world.own.display().to_string(), origin: WorktreeOrigin::Inherited, branch: None });
    git::lock_by_other(&world.own, OTHERS_REASON);
    let before = files_of(&world.own);
    world.cancel(user());
    world.close().await;
    assert_eq!(world.rig.task().state, TaskState::Cancelled);
    assert_eq!(world.record_of(&world.own), Some(WorktreeEnd::HandedOver));
    assert_eq!(files_of(&world.own), before);
}

// spec: task-close/orphan-worktrees/outside-worktrees-folder-untouched
#[tokio::test]
async fn a_worktree_outside_the_worktree_folders_is_never_removed() {
    let world = ended().await;
    let outside = world.unrecorded("repo", "scratch/fix");
    world.start().await;
    assert!(outside.exists());
}

// spec: task-close/orphan-worktrees/held-by-open-task-kept
#[tokio::test]
async fn a_second_worktree_an_open_task_records_is_kept() {
    let world = World::undelivered();
    let second = world.unrecorded("repo", ".claude/worktrees/t-reopened");
    world.record(&second);
    world.start().await;
    assert!(second.exists());
}

// spec: task-close/startup-sweep/reopened-task-keeps-it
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

// spec: task-close/startup-sweep/two-starts-act-once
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

// spec: task-close/startup-sweep/no-sweep-between-starts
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

// spec: task-close/merged-work/stored-task-ends-at-start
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

// spec: task-close/merged-work/unproven-checklist-answers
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

// spec: task-close/undone-points/the-agent-names-the-undone-point-and-the-user-gets-one-card
// spec: task-close/undone-points/the-user-s-answer-closes-the-task-or-sends-it-back-to-work
// spec: task-close/undone-points/the-undone-point-survives-a-restart
#[tokio::test]
async fn a_merged_task_closes_with_a_point_undone_once_the_user_says_so() {
    let mut world = World::undelivered();
    let plan = "- [ ] Prepare the release\n- [ ] Repeat the count two weeks later\n";
    world.send(Actor::System, Command::HoldHook {
        interaction_id: "plan".into(), task_id: "t".into(), agent_id: SESSION.into(), hold: Hold::Plan, body: plan.into(), options: Hold::Plan.options(),
        card: CardSpec::new(CardKind::Review, "Review the release plan").content(ContentKind::Plan, plan),
    });
    world.send(user(), Command::AnswerQuestion { attachments: vec![], interaction_id: "plan".into(), option_id: Hold::APPROVE.into(), inputs: Default::default() });
    world.register_pr("pr", "example/repo", 7, HEAD);
    world.send(agent(), Command::DeclarePostMergeWork { task_id: "t".into(), reason: Some("Repeat the count".into()), waits_for: vec![] });
    let pr = vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: HEAD.into() }];
    world.send(agent(), Command::PresentResult {
        checklist: vec![alondra_domain_model::ChecklistMark { item: "1".into(), evidence: vec![alondra_domain_model::Evidence {
            kind: alondra_domain_model::EvidenceKind::Commit, value: HEAD.into(), detail: None }] }],
        attachments: vec![], task_id: "t".into(), interaction_id: "final".into(), body: "Done".into(), targets: pr.clone(),
        is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the result", &pr, true),
    });
    world.send(user(), Command::AcceptDelivery { presentation_id: "final".into(), targets: pr });
    world.merge("pr", HEAD);
    let undone = vec![alondra_domain_model::PointNotDone { item: "2".into(), reason: "It is scheduled for 15 January".into() }];
    world.send(agent(), Command::ConfirmCleanup { task_id: "t".into(), discard: vec![], not_done: undone.clone() });
    world.close().await;
    assert_eq!(world.rig.task().state, TaskState::NeedsYou);
    assert!(world.own.exists(), "nothing is removed while the user decides");
    let card = world.rig.domain.state().unwrap().interactions.values()
        .find(|card| card.system_card == Some(SystemCard::MergedUnproven)).expect("the card about the undone point").id.clone();
    world.send(user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card, inputs: Default::default(),
        option_id: alondra_domain_model::close_problem::UNDONE_CLOSE.into() });
    world.close().await;
    assert_eq!(world.rig.task().state, TaskState::Done);
    assert_removed(&world, &world.own).await;
    world.reopen_domain();
    assert_eq!(world.rig.task().wrap_up.left_undone, undone);
    let state = world.rig.domain.state().unwrap();
    let marks = &state.checklist_marks[&InteractionId::from("final")];
    assert_eq!(marks.iter().map(|mark| mark.item.as_str()).collect::<Vec<_>>(), ["1"], "the point is not among the proved ones");
}

// spec: task-close/merged-work/merge-observed-twice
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

// spec: task-close/merged-work/no-work-no-end
#[tokio::test]
async fn a_paused_task_with_no_pull_request_keeps_its_worktree_when_the_daemon_starts() {
    let mut world = World::undelivered();
    std::fs::write(world.own.join("notes.md"), "draft").unwrap();
    world.pause_by_user();
    world.reopen_domain();
    world.start().await;
    world.assert_paused();
    assert!(world.own.exists());
    assert_eq!(world.record_of(&world.own), None);
}

impl World {
    /// Open task `id`, which never started, with the worktree Alondra made and recorded for it in a
    /// repository under `root`.
    fn never_started(&self, id: &str, root: &Path) -> PathBuf {
        self.send(user(), Command::CreateRequest { request_id: format!("r-{id}").into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false });
        self.send(Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: id.into(), request_id: format!("r-{id}").into(), title: format!("Task {id}"), agent_id: None, review_prs: false,
            dependencies: Default::default(), stack: None, launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")) });
        let dir = git::testing::task_worktree(root, id);
        self.rig.domain.store.lock().unwrap().set_task_worktree(&id.into(), dir.to_str().unwrap(), T0).unwrap();
        self.send(Actor::System, Command::RecordTaskWorktree { task_id: id.into(), path: dir.display().to_string(), origin: WorktreeOrigin::Task, branch: Some(format!("worktree-{id}")) });
        dir
    }

    fn taken_over_by(&self, id: &str, dir: &Path) {
        self.send(Actor::System, Command::RecordTaskWorktree { task_id: id.into(), path: dir.display().to_string(), origin: WorktreeOrigin::Inherited, branch: None });
    }

    /// How the record of `dir` in task `id` ended, if it is recorded.
    fn end_of(&self, id: &str, dir: &Path) -> Option<Option<WorktreeEnd>> {
        self.rig.domain.state().unwrap().tasks[&TaskId::from(id)].worktrees.get(dir.to_str().unwrap()).map(|worktree| worktree.end)
    }
}

/// How many lines of `log` say what was released of waiting tasks.
fn waiting_lines(log: &alondra_foundation::log::RunLog) -> Vec<String> {
    log.lines().into_iter().filter(|line| line.contains("waiting task")).collect()
}

// spec: task-close/idle-worktree-release/never-started-released-at-start
// spec: task-close/idle-worktree-release/never-started-released-at-start-2
// spec: task-close/idle-worktree-release/clean-released-when-back-in-queue
#[test]
fn the_start_releases_once_the_clean_worktrees_of_waiting_tasks() {
    clock::VirtualRuntime::new(T0).unwrap().block_on(async {
        let log = alondra_foundation::log::record_run();
        let world = World::undelivered();
        world.release_node();
        let (first, second) = (crate::test_support::Directory::new(), crate::test_support::Directory::new());
        let clean = world.never_started("t1", &first);
        for dir in [&clean, &world.own] {
            std::fs::File::create(dir.join("assets.bin")).unwrap().set_len(950_000_000).unwrap();
            git::commit(dir);
            git::forget_own_commits(dir);
        }
        let notes = world.never_started("t2", &second);
        std::fs::write(notes.join("notes.md"), "draft").unwrap();

        world.start().await;
        assert!(!clean.exists() && !world.own.exists(), "never started, and started with no agent left");
        assert_eq!(world.end_of("t1", &clean), Some(Some(WorktreeEnd::ReleasedWhileIdle)));
        assert!(git::branch_exists(&first.join("repo"), "worktree-t1"), "its branch stays");
        assert!(notes.join("notes.md").exists());
        assert_eq!(world.end_of("t2", &notes), Some(None));
        let lines = waiting_lines(&log);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].ends_with("alondrad: released the worktrees of 2 waiting tasks: 1.9 GB freed"), "{lines:?}");

        world.start().await;
        assert!(notes.join("notes.md").exists());
        assert_eq!(waiting_lines(&log).len(), 1, "a second start finds nothing to release and says nothing");
    });
}

// spec: task-close/idle-worktree-release/clean-released-when-back-in-queue
// spec: task-close/idle-worktree-release/running-never-released
#[tokio::test(flavor = "multi_thread")]
async fn a_task_that_comes_to_wait_while_the_daemon_runs_gives_up_its_worktree() {
    use crate::sdk_owner::fixtures::NoClaudeSessions;
    crate::engine_tests::wired();
    let mut node = crate::engine_fixtures::sdk_node_fixture::SdkNode::in_task_worktree("Write the notes");
    let dir = node.worktree();
    crate::engine_fixtures::sdk_node_fixture::settle(&mut node.driver);
    let closer = tokio::spawn(crate::task_closer::run(node.domain.clone(), Arc::new(NoClaudeSessions), Timing::new(None)));
    until_quiet(&node.domain).await;
    assert!(dir.exists(), "its host still runs");

    node.driver.release_host().unwrap();
    node.domain.sdk_owners().driven_by_hand.lock().unwrap().remove(node.driver.agent());
    node.driver.let_go();
    until_quiet(&node.domain).await;

    assert!(!dir.exists());
    assert_eq!(idle_end(&node), Some(Some(WorktreeEnd::ReleasedWhileIdle)));
    closer.abort();
    let _ = closer.await;
    node.domain.stop_sdk_owners();
}

// spec: task-close/idle-worktree-release/a-started-task-that-comes-to-wait-for-a-free-slot-gives-up-its-clean-worktree-while-the-daemon-runs
#[tokio::test]
async fn a_task_whose_node_closed_gives_up_its_worktree_while_it_waits_in_the_queue() {
    use alondra_engine_admission::AdmissionOf as _;
    use alondra_engine_admission::admission::{Limit, Tuning};
    let world = World::undelivered();
    world.rig.domain.admission().tune(Tuning { spacing: 0, limit: Some(Limit::Fixed(0)) });
    let mut seen = Default::default();
    assert_eq!(world.rig.domain.engine().release_waiting_worktrees(&mut seen, false).await, (0, 0), "its node still has it");
    assert!(world.own.exists());
    world.release_node();
    assert!(world.rig.task().agent_id.is_none() && world.rig.task().released.is_some(), "it waits for a new node");
    assert_eq!(world.rig.domain.engine().release_waiting_worktrees(&mut seen, false).await.0, 1);
    assert!(!world.own.exists());
    assert!(git::branch_exists(&world.root.join("repo"), "worktree-t"), "its branch stays");
    assert_eq!(world.record_of(&world.own), Some(WorktreeEnd::ReleasedWhileIdle));
}

// spec: task-close/idle-worktree-release/a-started-task-that-comes-to-wait-for-a-free-slot-gives-up-its-clean-worktree-while-the-daemon-runs
#[tokio::test(flavor = "multi_thread")]
async fn a_task_whose_next_turn_waits_for_a_slot_gives_up_its_worktree() {
    use crate::engine_fixtures::sdk_node_fixture::SDK_TASK;
    crate::engine_tests::wired();
    let mut node = crate::engine_fixtures::sdk_node_fixture::SdkNode::in_task_worktree("Write the notes");
    let dir = node.worktree();
    crate::engine_fixtures::sdk_node_fixture::settle(&mut node.driver);
    node.set_limit(0);
    node.give_slots_back(&[SDK_TASK]);
    node.driver.release_host().unwrap();
    node.domain.sdk_owners().driven_by_hand.lock().unwrap().remove(node.driver.agent());
    node.driver.let_go();
    node.tell(SDK_TASK, "Now the changelog");
    assert_eq!(node.waiting_turns(), [SDK_TASK]);
    assert_eq!(node.domain.engine().release_waiting_worktrees(&mut Default::default(), false).await.0, 1);
    assert!(!dir.exists());
    let branch = format!("worktree-{}", alondra_engine_ports::worktrees::slug(SDK_TASK));
    assert!(git::branch_exists(&node.home.join("repo"), &branch), "its branch stays");
    assert_eq!(idle_end(&node), Some(Some(WorktreeEnd::ReleasedWhileIdle)));
    node.domain.stop_sdk_owners();
}

/// The slot can be given after the closer saw the task in the queue and before it looks at the folder.
// spec: task-close/idle-worktree-release/a-started-task-that-comes-to-wait-for-a-free-slot-gives-up-its-clean-worktree-while-the-daemon-runs
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_got_its_slot_keeps_the_worktree_its_agent_is_about_to_start_in() {
    use crate::engine_fixtures::sdk_node_fixture::SDK_TASK;
    crate::engine_tests::wired();
    let mut node = crate::engine_fixtures::sdk_node_fixture::SdkNode::in_task_worktree("Write the notes");
    let dir = node.worktree();
    crate::engine_fixtures::sdk_node_fixture::settle(&mut node.driver);
    node.driver.release_host().unwrap();
    node.tell(SDK_TASK, "Now the changelog");
    let state = node.domain.state().unwrap();
    assert!(state.tasks[&TaskId::from(SDK_TASK)].owns_slot() && !state.lifecycle_of(&SDK_TASK.into()).unwrap().pending_inputs().is_empty());
    drop(state);
    assert_eq!(node.domain.engine().release_idle_worktrees(&SDK_TASK.into()).await.unwrap().0, 0);
    assert!(dir.exists());
    node.domain.stop_sdk_owners();
}

async fn until_quiet(domain: &DomainRuntime) {
    let (mut last, mut quiet) = (0, 0);
    while quiet < 30 {
        tokio::time::sleep(Duration::from_millis(10)).await;
        let now = domain.state().unwrap().revision;
        quiet = if now == last { quiet + 1 } else { 0 };
        last = now;
    }
}

// spec: task-close/idle-worktree-release/recreated-on-the-branch-it-had
#[tokio::test]
async fn a_worktree_released_on_another_branch_comes_back_on_it() {
    let world = World::undelivered();
    let root = crate::test_support::Directory::new();
    let dir = world.never_started("t1", &root);
    git::checkout(&dir, "port-x");
    world.start().await;
    assert!(!dir.exists());
    world.rig.domain.engine().restore_idle_worktrees(&"t1".into()).await.unwrap();
    assert_eq!(world.rig.domain.ports().worktrees().branch_in(&dir).await.as_deref(), Some("port-x"));
}

// spec: task-close/idle-worktree-release/launching-task-kept-at-start
#[tokio::test]
async fn the_start_keeps_the_worktree_of_a_task_being_launched() {
    let world = World::undelivered();
    let root = crate::test_support::Directory::new();
    let launching = world.never_started("t1", &root);
    let _launch = world.rig.domain.engine().begin_launch(&"t1".into()).expect("no launch of t1 under way yet");
    world.start().await;
    assert!(launching.exists());
    assert_eq!(world.end_of("t1", &launching), Some(None));
}

// spec: task-close/idle-worktree-release/end-after-idle-release
#[tokio::test]
async fn a_task_cancelled_while_its_worktree_is_released_ends_without_a_worktree_card() {
    let world = World::undelivered();
    let root = crate::test_support::Directory::new();
    let dir = world.never_started("t1", &root);
    world.start().await;
    assert_eq!(world.end_of("t1", &dir), Some(Some(WorktreeEnd::ReleasedWhileIdle)));
    world.send(user(), Command::CancelTask { task_id: "t1".into(), reason: None });
    world.close().await;
    let state = world.rig.domain.state().unwrap();
    assert!(state.tasks[&TaskId::from("t1")].state.terminal(), "{:?}", state.tasks[&TaskId::from("t1")].state);
    assert!(world.rig.discard_cards().is_empty(), "no card about worktrees");
    assert_eq!(world.end_of("t1", &dir), Some(Some(WorktreeEnd::Removed)));
}

/// The orchestrator's launch of task `t` of `f` in its project.
fn launch_of(f: &crate::engine_fixtures::orchestrator_tools::Fixture) -> alondra_daemon_engine::domain_orchestrator_tools::LaunchBody {
    serde_json::from_value(serde_json::json!({"name": "editor", "cwd": f.project.to_str().unwrap(), "task": "t", "model": "sonnet",
        "reason": "Colour tokens in one file: sonnet"})).unwrap()
}

/// How the record of `dir` in task `t` of `f` ended, if it is recorded.
fn launched_end(f: &crate::engine_fixtures::orchestrator_tools::Fixture, dir: &Path) -> Option<Option<WorktreeEnd>> {
    f.domain.state().unwrap().tasks[&TaskId::from("t")].worktrees.get(dir.to_str().unwrap()).map(|worktree| worktree.end)
}

// spec: task-close/idle-worktree-release/made-when-node-starts
// spec: task-close/idle-worktree-release/made-when-node-starts-2
#[tokio::test]
async fn a_launch_with_no_free_slot_makes_no_worktree_until_the_task_is_admitted() {
    use alondra_engine_admission::AdmissionOf as _;
    use alondra_engine_admission::admission::{Limit, Tuning};
    crate::engine_tests::wired();
    let f = crate::engine_fixtures::orchestrator_tools::world();
    git::repository(&f.project);
    f.domain.admission().tune(Tuning { spacing: 0, limit: Some(Limit::Fixed(0)) });
    let queued = alondra_daemon_engine::domain_orchestrator_tools::launch(&*f.domain, &f.home, launch_of(&f), |_| None).await.unwrap();
    assert_eq!(queued["queued"], true, "{queued}");
    let folder = f.project.join(".claude/worktrees/t");
    assert!(!folder.exists());
    assert!(f.domain.state().unwrap().tasks[&TaskId::from("t")].worktrees.is_empty(), "the task records no worktree");

    f.domain.admission().tune(Tuning { spacing: 0, limit: Some(Limit::Fixed(1)) });
    crate::admission::pass(&*f.domain, &f.home).await.unwrap();
    assert_eq!(f.launched(1).await.0, [folder.clone()], "the node starts in the worktree made for it");
    assert!(folder.join(".git").is_file());
    let state = f.domain.state().unwrap();
    assert_eq!(state.tasks[&TaskId::from("t")].worktrees[folder.to_str().unwrap()].branch.as_deref(), Some("worktree-t"));
}

// spec: task-close/idle-worktree-release/failed-start-keeps-no-worktree
#[tokio::test]
async fn a_start_that_fails_after_its_worktree_was_made_leaves_no_worktree() {
    crate::engine_tests::wired();
    for host_fails in [false, true] {
        let f = if host_fails { crate::engine_fixtures::orchestrator_tools::world() } else { crate::engine_fixtures::orchestrator_tools::bare_world() };
        git::repository(&f.project);
        if host_fails {
            f.sdk().refuse_starts(true);
        }
        let failed = alondra_daemon_engine::domain_orchestrator_tools::launch(&*f.domain, &f.home, launch_of(&f), |_| None).await;
        if host_fails {
            f.sdk().refuse_starts(false);
        }
        let folder = f.project.join(".claude/worktrees/t");
        assert!(failed.is_err(), "{failed:?}");
        assert!(!folder.exists(), "host fails: {host_fails}");
        assert_eq!(launched_end(&f, &folder), Some(Some(WorktreeEnd::ReleasedWhileIdle)), "host fails: {host_fails}");
        let state = f.domain.state().unwrap();
        let task = &state.tasks[&TaskId::from("t")];
        assert!(!task.started && !task.state.terminal(), "{:?}", task.state);
        drop(state);
        if host_fails {
            alondra_daemon_engine::domain_orchestrator_tools::launch(&*f.domain, &f.home, launch_of(&f), |_| None).await.unwrap();
            assert_eq!(f.launched(1).await.0, [folder.clone()], "the next start makes the worktree again at the same path");
            assert!(folder.join(".git").is_file());
            assert_eq!(launched_end(&f, &folder), Some(None));
        }
    }
}

/// The node of `node`, which an owner of the daemon drives, paused: by the user, or for memory as an
/// older daemon left it. Returns once its host stopped for the pause.
async fn pause_for(node: &crate::engine_fixtures::sdk_node_fixture::SdkNode, reason: PauseReason) {
    use alondra_engine_admission::AdmissionOf as _;
    match reason {
        PauseReason::ByUser => {
            node.domain.admission().pause_by_user(&*node.domain, &node.agent(), alondra_core::now_millis()).unwrap();
            node.gate_look().await;
        }
        reason => {
            node.domain.execute_system_command(Command::MoveNode { agent_id: node.agent().into(),
                event: NodeEvent::Paused { pause: Pause { reason, since: alondra_core::now_millis(), cut: None, turn_since: None, cleanup: PauseCleanup::Done, released: false } } }).unwrap();
            crate::sdk_owner::halt(&*node.domain, crate::engine_fixtures::sdk_node_fixture::SDK_TASK.into(), alondra_domain_model::AgentId(node.agent()));
        }
    }
    node.domain.join_retakes();
}

/// The node of `node` declares that its task waits for another one, which is open.
fn wait_for_another_task(node: &crate::engine_fixtures::sdk_node_fixture::SdkNode) {
    use crate::engine_fixtures::sdk_node_fixture::{SDK_TASK, run};
    let orchestrator = || Actor::Orchestrator { generation: 0 };
    run(&node.domain, user(), Command::CreateRequest { request_id: "r-other".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false });
    run(&node.domain, orchestrator(), Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: "t-other".into(), request_id: "r-other".into(),
        title: "Another task".into(), agent_id: None, review_prs: false, dependencies: Default::default(), stack: None, launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")) });
    run(&node.domain, Actor::Agent { agent_id: node.agent().into() }, Command::WaitForTasks { task_id: SDK_TASK.into(), tasks: [TaskId::from("t-other")].into() });
}

fn idle_end(node: &crate::engine_fixtures::sdk_node_fixture::SdkNode) -> Option<Option<WorktreeEnd>> {
    let task = TaskId::from(crate::engine_fixtures::sdk_node_fixture::SDK_TASK);
    node.domain.state().unwrap().tasks[&task].worktrees.get(node.worktree().to_str().unwrap()).map(|worktree| worktree.end)
}

// spec: task-close/idle-worktree-release/clean-released-when-back-in-queue
#[tokio::test(flavor = "multi_thread")]
async fn a_paused_node_gives_up_its_worktree_while_it_holds_no_work_of_its_own() {
    crate::engine_tests::wired();
    for reason in [PauseReason::ByUser, PauseReason::Memory] {
        let mut node = crate::engine_fixtures::sdk_node_fixture::SdkNode::working_in_task_worktree();
        node.hand_to_daemon().await;
        let dir = node.worktree();
        let state_before = node.domain.state().unwrap().tasks[&TaskId::from(crate::engine_fixtures::sdk_node_fixture::SDK_TASK)].state;
        pause_for(&node, reason.clone()).await;
        assert!(!dir.exists(), "{reason:?}");
        let listed = node.domain.ports().worktrees().list(&node.home.join("repo")).await.unwrap();
        assert!(listed.iter().all(|worktree| worktree.path != dir), "git no longer lists it: {listed:?}");
        assert!(git::branch_exists(&node.home.join("repo"), &format!("worktree-{}", alondra_engine_ports::worktrees::slug(crate::engine_fixtures::sdk_node_fixture::SDK_TASK))));
        assert_eq!(idle_end(&node), Some(Some(WorktreeEnd::ReleasedWhileIdle)));
        let state = node.domain.state().unwrap();
        assert_eq!(state.tasks[&TaskId::from(crate::engine_fixtures::sdk_node_fixture::SDK_TASK)].state, state_before);
        assert!(state.node_pause(&alondra_domain_model::AgentId(node.agent())).is_some(), "it is still paused");
        node.domain.stop_sdk_owners();
    }
}

// spec: task-close/idle-worktree-release/own-work-kept
#[tokio::test(flavor = "multi_thread")]
async fn a_paused_node_keeps_a_worktree_with_work_of_its_own() {
    crate::engine_tests::wired();
    for work in ["modified", "untracked", "unpushed commit", "detached", "nested"] {
        let mut node = crate::engine_fixtures::sdk_node_fixture::SdkNode::working_in_task_worktree();
        let dir = node.worktree();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        match work {
            "modified" => {
                std::fs::write(dir.join("src/a.rs"), "fn a() {}\n").unwrap();
                git::commit(&dir);
                git::forget_own_commits(&dir);
                std::fs::write(dir.join("src/a.rs"), "fn a() { b() }\n").unwrap();
            }
            "untracked" => std::fs::write(dir.join("notes.md"), "draft").unwrap(),
            "unpushed commit" => {
                std::fs::write(dir.join("src/a.rs"), "fn a() {}\n").unwrap();
                git::local_commit(&dir);
            }
            "detached" => {
                std::fs::write(dir.join("src/a.rs"), "fn a() {}\n").unwrap();
                git::commit(&dir);
                git::forget_own_commits(&dir);
                git::detach(&dir);
            }
            _ => {
                std::fs::write(dir.join("src/a.rs"), "fn a() {}\n").unwrap();
                git::commit(&dir);
                git::forget_own_commits(&dir);
                let nested = dir.join(".scratch/p1");
                git::make_worktree(&node.home.join("repo"), &nested).unwrap();
                std::fs::write(nested.join("x"), "x").unwrap();
            }
        }
        node.hand_to_daemon().await;
        pause_for(&node, PauseReason::ByUser).await;
        assert!(dir.join("src/a.rs").exists() || dir.join("notes.md").exists(), "{work}: every file stays");
        assert_eq!(idle_end(&node), Some(None), "{work}: its record is unchanged");
        node.domain.stop_sdk_owners();
    }
}

// spec: task-close/idle-worktree-release/locked-by-another-kept
#[tokio::test(flavor = "multi_thread")]
async fn a_task_that_comes_to_wait_keeps_a_worktree_another_program_locked() {
    use crate::sdk_owner::fixtures::NoClaudeSessions;
    crate::engine_tests::wired();
    for paused in [true, false] {
        let case = if paused { "paused by the user" } else { "waiting for another task" };
        let mut node = if paused {
            crate::engine_fixtures::sdk_node_fixture::SdkNode::working_in_task_worktree()
        } else {
            crate::engine_fixtures::sdk_node_fixture::SdkNode::in_task_worktree("Write the notes")
        };
        let dir = node.worktree();
        std::fs::write(dir.join("a.rs"), "fn a() {}\n").unwrap();
        git::commit(&dir);
        git::forget_own_commits(&dir);
        git::lock_by_other(&dir, OTHERS_REASON);
        let asked = |node: &crate::engine_fixtures::sdk_node_fixture::SdkNode| {
            let state = node.domain.state().unwrap();
            state.interactions.values().filter(|card| state.open(card) && !state.node_pause_card(&card.id)).map(|card| card.id.clone()).collect::<Vec<_>>()
        };
        let (before, cards) = (files_of(&dir), asked(&node));
        let closer = if paused {
            node.hand_to_daemon().await;
            pause_for(&node, PauseReason::ByUser).await;
            None
        } else {
            wait_for_another_task(&node);
            crate::engine_fixtures::sdk_node_fixture::settle(&mut node.driver);
            let closer = tokio::spawn(crate::task_closer::run(node.domain.clone(), Arc::new(NoClaudeSessions), Timing::new(None)));
            node.driver.release_host().unwrap();
            node.domain.sdk_owners().driven_by_hand.lock().unwrap().remove(node.driver.agent());
            node.driver.let_go();
            until_quiet(&node.domain).await;
            Some(closer)
        };
        assert_eq!(files_of(&dir), before, "{case}: every file stays");
        assert_eq!(git::reason_of_other(&dir).as_deref(), Some(OTHERS_REASON), "{case}");
        assert_eq!(idle_end(&node), Some(None), "{case}: its record is unchanged");
        assert_eq!(asked(&node), cards, "{case}: nobody is asked about the worktree");
        if let Some(closer) = closer {
            closer.abort();
            let _ = closer.await;
        }
        node.domain.stop_sdk_owners();
    }
}

// spec: task-close/idle-worktree-release/locked-by-another-kept
// spec: task-close/idle-worktree-release/lock-gone-released
#[tokio::test]
async fn a_start_keeps_a_waiting_tasks_locked_worktree_and_releases_it_once_the_lock_is_gone() {
    let world = World::undelivered();
    let root = crate::test_support::Directory::new();
    let dir = world.never_started("t1", &root);
    git::lock_by_other(&dir, OTHERS_REASON);
    let before = files_of(&dir);
    world.start().await;
    assert_eq!(files_of(&dir), before, "every file stays");
    assert_eq!(git::reason_of_other(&dir).as_deref(), Some(OTHERS_REASON));
    assert_eq!(world.end_of("t1", &dir), Some(None), "its record is unchanged");
    world.assert_no_card("locked by another program");

    git::unlock_by_other(&dir);
    world.start().await;
    assert!(!dir.exists());
    assert_eq!(world.end_of("t1", &dir), Some(Some(WorktreeEnd::ReleasedWhileIdle)));
}

// spec: task-close/idle-worktree-release/published-commits-released
#[tokio::test(flavor = "multi_thread")]
async fn commits_a_remote_already_has_do_not_keep_the_folder() {
    crate::engine_tests::wired();
    let mut node = crate::engine_fixtures::sdk_node_fixture::SdkNode::working_in_task_worktree();
    let dir = node.worktree();
    std::fs::write(dir.join("a.rs"), "fn a() {}\n").unwrap();
    git::commit(&dir);
    node.hand_to_daemon().await;
    pause_for(&node, PauseReason::ByUser).await;
    assert!(!dir.exists());
    assert!(git::branch_exists(&node.home.join("repo"), &format!("worktree-{}", alondra_engine_ports::worktrees::slug(crate::engine_fixtures::sdk_node_fixture::SDK_TASK))));
    node.domain.stop_sdk_owners();
}

// spec: task-close/idle-worktree-release/vanished-folder-recreated
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_deleted_outside_alondra_is_made_again_before_the_next_input() {
    use alondra_engine_admission::AdmissionOf as _;
    crate::engine_tests::wired();
    let mut node = crate::engine_fixtures::sdk_node_fixture::SdkNode::working_in_task_worktree();
    let dir = node.worktree();
    std::fs::write(dir.join("notes.md"), "draft").unwrap();
    node.hand_to_daemon().await;
    pause_for(&node, PauseReason::ByUser).await;
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(node.domain.admission().resume_now(&*node.domain, &node.agent(), alondra_core::now_millis()));
    node.gate_look().await;
    node.domain.join_retakes();
    let mut changed = node.domain.subscribe();
    changed.wait_for(|_| node.prompts().iter().filter(|prompt| prompt.contains("resumed you")).count() == 2).await.unwrap();
    assert!(dir.join(".git").is_file());
    let branch = format!("worktree-{}", alondra_engine_ports::worktrees::slug(crate::engine_fixtures::sdk_node_fixture::SDK_TASK));
    assert_eq!(node.domain.ports().worktrees().branch_in(&dir).await, Some(branch));
    node.domain.stop_sdk_owners();
}

// spec: task-close/idle-worktree-release/running-never-released
#[tokio::test(flavor = "multi_thread")]
async fn the_worktree_of_a_running_node_stays_when_its_turn_ends() {
    crate::engine_tests::wired();
    let mut node = crate::engine_fixtures::sdk_node_fixture::SdkNode::in_task_worktree("Write the notes");
    let dir = node.worktree();
    crate::engine_fixtures::sdk_node_fixture::settle(&mut node.driver);
    assert!(node.turn_ended());
    node.domain.join_retakes();
    assert!(dir.exists());
    assert_eq!(idle_end(&node), Some(None));
    node.domain.stop_sdk_owners();
}

// spec: task-close/idle-worktree-release/relaunch-recreates-and-resumes
#[tokio::test(flavor = "multi_thread")]
async fn resuming_a_node_whose_worktree_was_released_makes_it_again_and_resumes_its_session() {
    use alondra_engine_admission::AdmissionOf as _;
    crate::engine_tests::wired();
    let mut node = crate::engine_fixtures::sdk_node_fixture::SdkNode::working_in_task_worktree();
    let dir = node.worktree();
    let session = node.starts()[0]["session"].as_str().unwrap().to_owned();
    node.hand_to_daemon().await;
    pause_for(&node, PauseReason::ByUser).await;
    assert!(!dir.exists());
    let cards = node.domain.state().unwrap().interactions.len();
    let sessions = node.starts().iter().filter(|start| start["resume"].is_null()).count();

    assert!(node.domain.admission().resume_now(&*node.domain, &node.agent(), alondra_core::now_millis()));
    node.gate_look().await;
    node.domain.join_retakes();
    let mut changed = node.domain.subscribe();
    changed.wait_for(|_| node.prompts().iter().filter(|prompt| prompt.contains("resumed you")).count() == 2).await.unwrap();
    assert!(dir.join(".git").is_file(), "the folder is back at the same path");
    assert_eq!(idle_end(&node), Some(None), "it is the task's worktree again");
    let starts = node.starts();
    assert_eq!(starts.last().unwrap()["resume"].as_str(), Some(session.as_str()), "the same session goes on: {starts:?}");
    assert_eq!(starts.iter().filter(|start| start["resume"].is_null()).count(), sessions, "no new session");
    assert_eq!(node.domain.state().unwrap().interactions.len(), cards, "no new card");
    node.domain.stop_sdk_owners();
}

const RUN: &str = "t-sdk-run-1";

/// Records `command` as the daemon does, on the revision its transaction finds: the owner of the node
/// may commit at the same time.
fn record(node: &crate::engine_fixtures::sdk_node_fixture::SdkNode, command: Command) {
    node.domain.execute_as_system(alondra_domain_model::CommandEnvelope {
        protocol_version: alondra_domain_model::PROTOCOL_VERSION, data_epoch: node.domain.state().unwrap().data_epoch.clone(),
        command_id: alondra_foundation::random_hex(8).into(), expected_revision: 0, command,
    }).unwrap();
}

/// The node hands Alondra a command, which starts in its worktree.
fn hand_over_a_command(node: &crate::engine_fixtures::sdk_node_fixture::SdkNode) {
    use crate::engine_fixtures::sdk_node_fixture::{SDK_TASK, run};
    run(&node.domain, Actor::Agent { agent_id: alondra_domain_model::AgentId(node.agent()) }, Command::RunCommands { task_id: SDK_TASK.into(), interaction_id: RUN.into(),
        commands: vec![alondra_domain_model::command_runs::CommandToRun { arguments: vec!["bazelisk".into(), "test".into(), "//app:tests".into()], time_limit_minutes: None }] });
    record(node, Command::RecordCommandStarted { task_id: SDK_TASK.into(), run: RUN.into(), index: 0, boot: "boot-1".into(), at_ms: 1_000 });
}

fn end_the_command(node: &crate::engine_fixtures::sdk_node_fixture::SdkNode) {
    use crate::engine_fixtures::sdk_node_fixture::SDK_TASK;
    record(node, Command::RecordCommandEnded { task_id: SDK_TASK.into(), run: RUN.into(), index: 0,
        end: alondra_domain_model::command_runs::CommandEnd::Exited { code: 0, millis: 60_000, tail: String::new(), output: String::new() } });
}

/// The message that tells the node how its command ended becomes an input of its task, as the
/// daemon's outbox does.
fn deliver_the_outcome(node: &crate::engine_fixtures::sdk_node_fixture::SdkNode) {
    use crate::engine_fixtures::sdk_node_fixture::SDK_TASK;
    let pending = node.domain.store.lock().unwrap().pending_messages().unwrap();
    let outcome = pending.into_iter().find(|message| message.recipient_kind == "agent" && message.message.contains("//app:tests")).expect("the node is owed the outcome");
    let claim = node.domain.store.lock().unwrap().claim_message(outcome.id).unwrap().unwrap();
    assert!(node.domain.store.lock().unwrap().owes_node_a_message(&SDK_TASK.into()).unwrap(), "it is owed until the node's task has it");
    node.tell(SDK_TASK, &claim.message.message);
    assert!(node.domain.store.lock().unwrap().finish_message(claim.attempt_id, claim.version, alondra_core::delivery::State::Handed, None).unwrap());
}

async fn resume(node: &crate::engine_fixtures::sdk_node_fixture::SdkNode) {
    use alondra_engine_admission::AdmissionOf as _;
    assert!(node.domain.admission().resume_now(&*node.domain, &node.agent(), alondra_core::now_millis()));
    node.gate_look().await;
    node.domain.join_retakes();
}

// spec: task-close/idle-worktree-release/running-commands-keep-folder
#[tokio::test(flavor = "multi_thread")]
async fn a_node_that_rests_while_its_command_runs_keeps_its_worktree() {
    use crate::sdk_owner::fixtures::NoClaudeSessions;
    crate::engine_tests::wired();
    let mut node = crate::engine_fixtures::sdk_node_fixture::SdkNode::in_task_worktree("Write the notes");
    let dir = node.worktree();
    hand_over_a_command(&node);
    crate::engine_fixtures::sdk_node_fixture::settle(&mut node.driver);
    let closer = tokio::spawn(crate::task_closer::run(node.domain.clone(), Arc::new(NoClaudeSessions), Timing::new(None)));
    node.driver.release_host().unwrap();
    node.domain.sdk_owners().driven_by_hand.lock().unwrap().remove(node.driver.agent());
    node.driver.let_go();
    until_quiet(&node.domain).await;
    assert!(dir.join(".git").is_file());
    assert_eq!(idle_end(&node), Some(None));
    closer.abort();
    let _ = closer.await;
    node.domain.stop_sdk_owners();
}

// spec: task-close/idle-worktree-release/running-commands-keep-folder
// spec: task-close/idle-worktree-release/released-once-commands-are-told
#[tokio::test(flavor = "multi_thread")]
async fn a_paused_node_keeps_its_worktree_until_it_was_told_how_its_command_ended() {
    crate::engine_tests::wired();
    for ended_before_the_pause in [false, true] {
        let mut node = crate::engine_fixtures::sdk_node_fixture::SdkNode::working_in_task_worktree();
        hand_over_a_command(&node);
        node.hand_to_daemon().await;
        let dir = node.worktree();
        if ended_before_the_pause {
            end_the_command(&node);
        }
        pause_for(&node, PauseReason::ByUser).await;
        assert!(dir.join(".git").is_file(), "ended before the pause: {ended_before_the_pause}");
        assert_eq!(idle_end(&node), Some(None));

        if !ended_before_the_pause {
            end_the_command(&node);
        }
        deliver_the_outcome(&node);
        assert_eq!(node.domain.engine().release_idle_worktrees(&crate::engine_fixtures::sdk_node_fixture::SDK_TASK.into()).await.unwrap(), (0, 0), "it has not read the outcome");
        resume(&node).await;
        let mut changed = node.domain.subscribe();
        changed.wait_for(|_| node.prompts().iter().any(|prompt| prompt.contains("//app:tests")) && {
            let state = node.domain.state().unwrap();
            let lifecycle = state.lifecycle_of(&crate::engine_fixtures::sdk_node_fixture::SDK_TASK.into()).unwrap();
            lifecycle.empty_turns() == alondra_domain::EMPTY_TURN_WAKES && lifecycle.pending_inputs().is_empty()
                && lifecycle.activity() == alondra_domain::ActivityView::Resting
        }).await.unwrap();
        pause_for(&node, PauseReason::ByUser).await;
        assert!(!dir.exists(), "ended before the pause: {ended_before_the_pause}");
        assert_eq!(idle_end(&node), Some(Some(WorktreeEnd::ReleasedWhileIdle)));
        node.domain.stop_sdk_owners();
    }
}

// spec: task-close/idle-worktree-release/branch-update-keeps-folder
#[tokio::test(flavor = "multi_thread")]
async fn a_worktree_where_alondra_brings_a_pull_request_up_to_date_stays_until_the_update_ends() {
    use crate::engine_fixtures::sdk_node_fixture::{SDK_TASK, run};
    crate::engine_tests::wired();
    #[derive(Debug, Clone, Copy)]
    enum Work { Building, PushedUnreported, StoppedBeforeSettling, Tests }
    let (old, new) = ("1".repeat(40), "2".repeat(40));
    for work in [Work::Building, Work::PushedUnreported, Work::StoppedBeforeSettling, Work::Tests] {
        let mut node = crate::engine_fixtures::sdk_node_fixture::SdkNode::working_in_task_worktree();
        run(&node.domain, Actor::Agent { agent_id: alondra_domain_model::AgentId(node.agent()) }, Command::RegisterPr { task_id: SDK_TASK.into(), pr_id: "pr".into(), host: "github.com".into(),
            repository: "owner/repo".into(), number: 7, head: old.clone(), base: "main".into(), branch: None, allowed_methods: vec![MergeMethod::Squash], worktree: None });
        node.hand_to_daemon().await;
        let dir = node.worktree();
        let system = |command| node.domain.execute_system_command(command).unwrap();
        let reported = || system(Command::ObservePrState { pr_id: "pr".into(), head: new.clone(), base: "main".into(), state: PrState::Open, merged_head: None });
        let claims = node.domain.ports().branch_update_claims();
        let (mut building, mut tests) = (None, None);
        match work {
            Work::Building => building = claims.claim(&"pr".into()),
            Work::Tests => tests = Some(claims.job(&"pr".into())),
            Work::PushedUnreported | Work::StoppedBeforeSettling => {
                system(Command::RecordBranchRefresh { pr_id: "pr".into(), from_head: old.clone(), to_head: new.clone() });
            }
        }
        if matches!(work, Work::StoppedBeforeSettling) {
            reported();
        }
        pause_for(&node, PauseReason::ByUser).await;
        let mut seen = Default::default();
        assert_eq!(node.domain.engine().release_waiting_worktrees(&mut seen, true).await, (0, 0), "{work:?}");
        assert!(dir.join(".git").is_file(), "{work:?}");
        assert_eq!(idle_end(&node), Some(None), "{work:?}");

        drop((building, tests));
        if matches!(work, Work::PushedUnreported) {
            reported();
        }
        if matches!(work, Work::PushedUnreported | Work::StoppedBeforeSettling) {
            system(Command::SettleBranchRefresh { pr_id: "pr".into() });
        }
        assert_eq!(node.domain.engine().release_waiting_worktrees(&mut seen, true).await.0, 1, "{work:?}: the look during the work does not count as its look");
        assert!(!dir.exists(), "{work:?}");
        assert_eq!(idle_end(&node), Some(Some(WorktreeEnd::ReleasedWhileIdle)), "{work:?}");
        node.domain.stop_sdk_owners();
    }
}

// spec: task-close/idle-worktree-release/release-is-logged
// spec: task-close/idle-worktree-release/deletion-cut-short
#[test]
fn each_release_is_logged_with_its_reason_and_a_deletion_cut_short_is_still_a_release() {
    clock::VirtualRuntime::new(T0).unwrap().block_on(async {
        for cut_short in [false, true] {
            let log = alondra_foundation::log::record_run();
            let world = World::undelivered();
            let root = crate::test_support::Directory::new();
            let dir = world.never_started("t1", &root);
            if cut_short {
                git::testing::deletion_is_cut_short(&dir);
            }
            world.start().await;
            assert!(!dir.exists());
            assert_eq!(world.end_of("t1", &dir), Some(Some(WorktreeEnd::ReleasedWhileIdle)));
            let lines: Vec<String> = log.lines().into_iter().filter(|line| line.contains("released the worktree ") && line.contains("of t1")).collect();
            assert_eq!(lines.len(), 1, "{lines:?}");
            for said in [dir.to_str().unwrap(), "it waits with no agent or command running and holds no work of its own", "worktree-t1", "freed"] {
                assert!(lines[0].contains(said), "{said} in {lines:?}");
            }
        }
    });
}

// spec: task-close/broken-worktree/released-folder-made-again-by-a-program
// spec: task-close/broken-worktree/restart-mid-repair
#[tokio::test(flavor = "multi_thread")]
async fn a_released_folder_another_program_made_again_is_made_whole_and_its_session_goes_on() {
    crate::engine_tests::wired();
    for stopped_halfway in [false, true] {
        let mut node = crate::engine_fixtures::sdk_node_fixture::SdkNode::working_in_task_worktree();
        let dir = node.worktree();
        let session = node.starts()[0]["session"].as_str().unwrap().to_owned();
        node.hand_to_daemon().await;
        pause_for(&node, PauseReason::ByUser).await;
        assert!(!dir.exists());
        let cards = node.domain.state().unwrap().interactions.len();
        let left = if stopped_halfway { dir.with_file_name(format!(".{}.leftover", dir.file_name().unwrap().to_str().unwrap())) } else { dir.clone() };
        git::testing::only_holds(&left, ".bazel-links/bazel-bin");

        resume(&node).await;
        let mut changed = node.domain.subscribe();
        changed.wait_for(|_| node.prompts().iter().filter(|prompt| prompt.contains("resumed you")).count() == 2 || node.host_lost_card().is_some()).await.unwrap();
        assert!(node.host_lost_card().is_none(), "{:?}", node.host_lost_card());
        assert!(dir.join(".git").is_file(), "it is a worktree again");
        assert_eq!(std::fs::read_to_string(dir.join(".bazel-links/bazel-bin")).unwrap(), "link");
        assert!(!left.exists() || left == dir);
        let branch = format!("worktree-{}", alondra_engine_ports::worktrees::slug(crate::engine_fixtures::sdk_node_fixture::SDK_TASK));
        assert_eq!(node.domain.ports().worktrees().branch_in(&dir).await, Some(branch));
        assert_eq!(idle_end(&node), Some(None));
        assert_eq!(node.starts().last().unwrap()["resume"].as_str(), Some(session.as_str()), "the same session goes on");
        assert_eq!(node.domain.state().unwrap().interactions.len(), cards, "no new card");
        node.domain.stop_sdk_owners();
    }
}

// spec: task-close/open-task-lock/existing-worktrees-locked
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

// spec: task-close/open-task-lock/end-unlocks-and-removes
#[tokio::test]
async fn cancelling_a_task_removes_its_locked_worktree_and_leaves_no_lock() {
    let world = World::undelivered();
    world.locked_while_open().await;
    world.cancel(user());
    world.close().await;
    world.ended_unlocked().await;
}

// spec: task-close/open-task-lock/end-unlocks-and-removes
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

// spec: task-close/open-task-lock/end-unlocks-and-removes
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

// spec: task-close/open-task-lock/kept-worktree-unlocked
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

/// A subagent folder of `repo` that Alondra never heard of, everything in it committed and pushed.
fn orphan(world: &World, name: &str) -> PathBuf {
    world.unrecorded("repo", &format!(".claude/worktrees/{name}"))
}

fn unsaved_orphan(world: &World, name: &str, files: usize) -> PathBuf {
    let dir = orphan(world, name);
    for file in 0..files {
        std::fs::write(dir.join(format!("{file}.txt")), "x").unwrap();
    }
    dir
}

async fn turn_ends(world: &World, minute: i64) {
    alondra_engine_ports::task_worktrees::of(world.rig.domain.ports()).orchestrator_turn_ended();
    world.rig.pass(T0 + minute * MINUTE).await;
}

// spec: task-close/orphan-subagent-worktrees/clean-orphan-removed
#[tokio::test]
async fn a_clean_subagent_folder_nobody_owns_is_deleted_without_a_card() {
    let world = World::undelivered();
    let dir = orphan(&world, "agent-a1");
    world.start().await;
    assert!(!dir.exists());
    assert!(git::branch_exists(&world.root.join("repo"), "worktree-agent-a1"), "its branch stays");
    assert!(world.rig.discard_cards().is_empty());
}

// spec: task-close/orphan-subagent-worktrees/the-log-names-each-clean-orphan-folder-deleted
#[test]
fn the_deletion_of_a_clean_orphan_folder_is_logged_with_its_path_and_the_space_freed() {
    clock::VirtualRuntime::new(T0).unwrap().block_on(async {
        let log = alondra_foundation::log::record_run();
        let world = World::undelivered();
        let dir = orphan(&world, "agent-a1");
        world.start().await;
        assert!(!dir.exists());
        let lines: Vec<String> = log.lines().into_iter().filter(|line| line.contains("repo/.claude/worktrees/agent-a1")).collect();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("which no task held, freed "), "{lines:?}");
    });
}

// spec: task-close/orphan-subagent-worktrees/unsaved-orphan-asks-once
#[tokio::test]
async fn unsaved_work_in_an_orphan_folder_raises_one_card_across_starts() {
    let mut world = World::undelivered();
    let dir = unsaved_orphan(&world, "agent-a1", 8);
    world.start().await;
    world.reopen_domain();
    world.start().await;
    assert!(dir.exists());
    let card = world.card();
    assert_eq!(card.text(Lang::Es).0, "Sin tarea y con trabajo sin guardar: ¿borro «agent-a1»?");
    let detail = card.detail(Lang::Es);
    assert!(detail.contains("repo/.claude/worktrees/agent-a1`: 8 ficheros sin guardar en un commit"), "{detail}");
    let (options, recommended) = card.options();
    let shown: Vec<_> = options.iter().map(|option| alondra_domain_model::discard_worktrees::option_text(&option.id, &option.label, Lang::Es).unwrap().0).collect();
    assert_eq!(shown, ["Borrar", "Conservar"]);
    assert_eq!(recommended, "keep");
}

// spec: task-close/orphan-subagent-worktrees/several-orphans-one-card
#[tokio::test]
async fn several_orphan_folders_share_one_card_with_a_tick_each() {
    let world = World::undelivered();
    unsaved_orphan(&world, "agent-a1", 2);
    git::local_commit(&orphan(&world, "agent-a2"));
    world.start().await;
    let card = world.card();
    assert_eq!(card.text(Lang::Es).0, "2 carpetas de subagente sin tarea tienen trabajo sin guardar: ¿las borro?");
    let form = card.form(Lang::Es).expect("a tick per folder");
    let alondra_core::requested_form::RequestedFieldKind::Choices { options, .. } = &form.fields[0].kind else { panic!("choices") };
    let mut titles: Vec<_> = options.iter().filter_map(|option| option.title.clone()).collect();
    titles.sort();
    assert_eq!(titles, ["agent-a1 · 2 ficheros sin guardar en un commit", "agent-a2 · 1 commit sin subir"]);
}

// spec: task-close/orphan-subagent-worktrees/delete-answer-deletes
#[tokio::test]
async fn answering_delete_removes_the_orphan_folder() {
    let world = World::undelivered();
    let dir = unsaved_orphan(&world, "agent-a1", 1);
    world.start().await;
    world.rig.answer_discard("discard");
    world.rig.pass(T0).await;
    assert!(!dir.exists());
    let again = unsaved_orphan(&world, "agent-a1", 1);
    world.rig.pass(T0 + MINUTE).await;
    assert!(again.exists(), "an answer about a folder never deletes a later one at its path");
}

// spec: task-close/orphan-subagent-worktrees/keep-answer-stays
#[tokio::test]
async fn a_kept_orphan_folder_is_never_asked_about_again() {
    let mut world = World::undelivered();
    let dir = unsaved_orphan(&world, "agent-a1", 1);
    world.start().await;
    world.rig.answer_discard("keep");
    world.reopen_domain();
    world.start().await;
    assert!(dir.exists());
    assert_eq!(world.rig.discard_cards().len(), 1);
}

// spec: task-close/orphan-subagent-worktrees/owned-folders-untouched
#[tokio::test]
async fn a_folder_somebody_owns_or_no_subagents_is_left_alone() {
    let world = World::undelivered();
    let noted = alondra_engine_doubles::session_worktrees::Noted::default();
    world.rig.domain.ports().provide::<dyn alondra_engine_ports::worktrees::SessionWorktrees>(std::sync::Arc::new(noted.clone()));
    let noted_dir = orphan(&world, "agent-a1");
    noted.note(SESSION, &noted_dir, None);
    let recorded = orphan(&world, "agent-a2");
    world.record(&recorded);
    let locked = orphan(&world, "agent-a3");
    git::lock_by_other(&locked, OTHERS_REASON);
    let launched = orphan(&world, "agent-a4");
    world.rig.domain.store.lock().unwrap()
        .change_launch_plan(&"t".into(), &alondra_domain_model::LaunchPlan::new("node", launched.to_str().unwrap()), None, T0).unwrap();
    let elsewhere = world.unrecorded("repo", "scratch/agent-a5");
    let nobodys = orphan(&world, "agent-a6");
    world.start().await;
    for dir in [&noted_dir, &recorded, &locked, &launched, &elsewhere] {
        assert!(dir.exists(), "{} is gone", dir.display());
    }
    assert!(!nobodys.exists(), "the sweep did run");
    assert!(world.rig.discard_cards().is_empty());
}

// spec: task-close/orphan-subagent-worktrees/orchestrator-turn-end
#[tokio::test]
async fn an_orphan_that_appears_later_goes_when_the_orchestrator_ends_a_turn() {
    let world = World::undelivered();
    world.start().await;
    let dir = orphan(&world, "agent-a1");
    world.rig.pass(T0).await;
    assert!(dir.exists(), "a pass with no turn ended looks for nothing");
    turn_ends(&world, 1).await;
    assert!(!dir.exists());
}

// spec: task-close/orphan-subagent-worktrees/one-listing-per-sweep
#[tokio::test]
async fn a_sweep_lists_each_repository_once() {
    let world = World::undelivered();
    let repositories = [world.root.join("repo"), world.project("other"), world.project("third")];
    let before: Vec<_> = repositories.iter().map(|repo| git::listings(repo)).collect();
    turn_ends(&world, 0).await;
    let after: Vec<_> = repositories.iter().map(|repo| git::listings(repo)).collect();
    assert_eq!(after, before.iter().map(|count| count + 1).collect::<Vec<_>>());
}

// spec: task-close/orphan-subagent-worktrees/two-sweeps-one-card
#[tokio::test]
async fn two_sweeps_at_once_ask_once() {
    let world = World::undelivered();
    let dir = unsaved_orphan(&world, "agent-a1", 1);
    git::slow(&dir, Duration::from_millis(50));
    let worktrees = alondra_engine_ports::task_worktrees::of(world.rig.domain.ports());
    let (first, second) = tokio::join!(worktrees.sweep_orphans(&*world.rig.domain), worktrees.sweep_orphans(&*world.rig.domain));
    first.unwrap();
    second.unwrap();
    assert_eq!(world.rig.discard_cards().len(), 1);
}

/// What the closer keeps of `TASK`'s close, if it keeps anything: no failed attempt is in it.
fn assert_no_failed_close(slice: &crate::sdk_owner::fixtures::Slice) {
    let row = slice.domain.store.lock().unwrap().task_closing(&crate::sdk_owner::fixtures::TASK.into()).unwrap();
    if let Some(row) = row {
        assert_eq!((row.failures, row.last_error.as_deref(), row.next_attempt), (0, None, 0), "no close attempt failed or waits for the retry");
    }
}

/// Delivered SDK task `TASK`, which the user accepted, so that it closes, while Alondra moves its
/// node to a new session: the request to clean up waits for that session, the host of the earlier
/// one ended, and Alondra holds its folder as the proof of that end. The change stops right before
/// its new session starts, as a change whose next look has not come yet does. Returns the node.
async fn closing_while_its_session_changes(slice: &crate::sdk_owner::fixtures::Slice) -> alondra_domain_model::AgentId {
    use crate::provider_transition::TransitionsOf as _;
    use crate::sdk_owner::SdkOwners as _;
    use alondra_engine_admission::AdmissionOf as _;
    use crate::sdk_owner::fixtures::TASK;
    slice.domain.enable_sdk(slice.backend.clone());
    slice.domain.admission().ignore_mac();
    slice.domain.admission().tune(crate::admission::Tuning { spacing: 0, limit: Some(crate::admission::Limit::Fixed(6)) });
    crate::sdk_owner::fixtures::claude_ready(slice);
    let mut selection = alondra_core::model_selection::TaskSelection::automatic(alondra_core::model_selection::ModelProfile::General);
    let key = alondra_core::model_selection::ModelKey { provider: alondra_core::accounts::Provider::Claude, model: "claude-fixture".into() };
    selection.request_model(Some(key.clone()));
    selection.effective = Some(alondra_core::model_selection::ModelSelection { model: key, reasoning_effort: Some("high".into()), catalog_revision: "claude-catalog-1".into() });
    selection.account = Some(alondra_core::accounts::AccountKey::native(alondra_core::accounts::Provider::Claude));
    selection.native_tool_denials = Some(vec![]);
    let mut driver = crate::sdk_owner::start_bound(slice.domain.clone(), &slice.backend, crate::sdk_owner::Launch {
        task: TASK.into(), name: "Release notes".into(), directory: slice.worktree.to_str().unwrap().into(), prompt: "Write the release notes".into(), plugin: slice.plugin.clone(),
        options: crate::sdk_owner::LaunchOptions { provider: alondra_core::accounts::Provider::Claude, model: Some("claude-fixture".into()), effort: Some("high".into()),
            selection: Some(selection), ..crate::sdk_owner::LaunchOptions::default() },
        model: None, account: alondra_core::accounts::AccountId::default_account(),
    }, alondra_provider_claude::capabilities(), None, None).unwrap();
    slice.settle(&mut driver);
    let agent = driver.agent().clone();
    let host_directory = driver.worker.state_directory().to_path_buf();
    slice.domain.add_sdk_owner(crate::sdk_owner::Owner::spawn(driver));
    let node = Actor::Agent { agent_id: agent.clone() };
    let targets = vec![DeliveryTarget::Text { text: "The notes".into() }];
    slice.run(&node, "deliver", Command::PresentResult {
        checklist: Vec::new(), attachments: vec![], task_id: TASK.into(), interaction_id: "final".into(), body: "Done".into(),
        targets: targets.clone(), is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the notes", &[], true),
    });
    slice.run(&crate::sdk_owner::fixtures::user(), "accept", Command::AcceptDelivery { presentation_id: "final".into(), targets });
    let scope = alondra_store::AuthorityScope::new(slice.domain.state().unwrap().data_epoch.clone()).unwrap();
    slice.domain.own(scope, |owner| crate::provider_transition::request_refresh(owner, &*slice.domain, &TASK.into(), host_directory,
        crate::provider_transition::Anew::Fresh { cause: alondra_domain_model::FreshSessionCause::TranscriptDeleted, directory: None })).unwrap();
    let title = slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].title.clone();
    slice.run(&Actor::System, "cleanup-request", Command::TellNode {
        task_id: TASK.into(), text: alondra_domain_model::cleanup_request(&title, &TASK.into(), &[]), from_user: false, answers: None,
    });
    *slice.domain.selection_changes().crash_at.lock().unwrap() = Some(crate::domain_store::provider_transition::Phase::ContextReady);
    let runtime: Arc<dyn Runtime> = slice.domain.clone();
    assert!(crate::provider_transition::advance(&runtime, &TASK.into()).await.is_err(), "the change stops before its new session starts");
    *slice.domain.selection_changes().crash_at.lock().unwrap() = None;
    let change = slice.domain.store.lock().unwrap().provider_transition(&TASK.into()).unwrap().expect("the change of session is under way");
    assert_eq!(change.phase, crate::domain_store::provider_transition::Phase::ContextReady);
    assert!(!slice.domain.owns_sdk_host(&agent), "the host of the earlier session ended");
    agent
}

// 21 December: the close of a delivered task woke it into a new session, and while that change ran
// the closer tried to take over the host of the earlier one, whose folder Alondra itself held: it
// failed on the lock and waited 300 seconds. The close waits for the change instead, and ends the
// new session's host once the change is done.
// spec: task-close/session-change/close-waits-for-the-change
#[tokio::test(flavor = "multi_thread")]
async fn a_close_that_starts_while_its_task_changes_session_closes_the_new_session_once_the_change_is_done() {
    use crate::sdk_owner::SdkOwners as _;
    use crate::sdk_owner::fixtures::{NoClaudeSessions, Slice, TASK};
    let slice = Slice::new();
    let agent = closing_while_its_session_changes(&slice).await;
    let timing = Timing::new(None);
    let now = alondra_core::now_millis();
    pass(&*slice.domain, &NoClaudeSessions, &timing, now).await.unwrap();
    assert_eq!(slice.starts().len(), 1, "no host resumed the earlier session to be taken over: {:?}", slice.starts());
    assert!(!slice.domain.owns_sdk_host(&agent));
    assert_no_failed_close(&slice);
    assert!(!slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].over());

    // The daemon's looks from then on: the change's, the gate's and the closer's, each change of the
    // domain looked at until the task is closed. How long the hosts take is the machine's to say.
    let runtime: Arc<dyn Runtime> = slice.domain.clone();
    let mut changed = slice.domain.subscribe();
    while !slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].over() {
        if slice.domain.store.lock().unwrap().provider_transition(&TASK.into()).unwrap().is_some() {
            match crate::provider_transition::advance(&runtime, &TASK.into()).await {
                Ok(_) => {}
                Err(error) if error.code == "selection_transition" => {}
                Err(error) => panic!("advancing the change of session: {error:?}"),
            }
        }
        crate::admission::pass_at(&*slice.domain, &slice._home, alondra_core::now_millis()).await.unwrap();
        slice.domain.join_retakes();
        pass(&*slice.domain, &NoClaudeSessions, &timing, now).await.unwrap();
        assert_no_failed_close(&slice);
        let _ = tokio::time::timeout(Duration::from_millis(100), changed.changed()).await;
    }

    let state = slice.domain.state().unwrap();
    let task = &state.tasks[&TaskId::from(TASK)];
    assert_eq!((task.state, task.wrap_up.node), (TaskState::Done, Some(NodeEnd::Closed)), "the new session's host is closed");
    assert_eq!(task.wrap_up.cleanup_turn, Some(alondra_domain_model::CleanupTurn::Rested), "after its turn on the request to clean up");
    let starts = slice.starts();
    assert_eq!(starts.len(), 2, "only the new session started: {starts:?}");
    assert!(starts[1]["resume"].is_null(), "a new session, not the earlier one resumed: {starts:?}");
    assert!(!slice.domain.owns_sdk_host(&agent));
    assert!(slice.domain.store.lock().unwrap().task_closings().unwrap().is_empty(), "the close finished with no attempt left to retry");
}

// spec: task-close/session-change/close-after-the-change-is-aborted
#[tokio::test(flavor = "multi_thread")]
async fn a_close_that_waits_for_a_change_of_session_that_is_aborted_closes_the_task() {
    use crate::sdk_owner::SdkOwners as _;
    use crate::sdk_owner::fixtures::{NoClaudeSessions, Slice, TASK};
    let slice = Slice::new();
    let agent = closing_while_its_session_changes(&slice).await;
    slice.run(&Actor::Agent { agent_id: agent.clone() }, "cleaned", Command::ConfirmCleanup { task_id: TASK.into(), discard: Vec::new(), not_done: vec![] });
    let timing = Timing::new(None);
    let now = alondra_core::now_millis();
    pass(&*slice.domain, &NoClaudeSessions, &timing, now).await.unwrap();
    assert!(!slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].over(), "the close waits for the change");
    assert_no_failed_close(&slice);

    crate::provider_transition::abort(&*slice.domain, &TASK.into(), "The new session could not be prepared", false, true).unwrap();
    assert!(slice.domain.store.lock().unwrap().provider_transition(&TASK.into()).unwrap().is_none(), "the change ended aborted");
    pass(&*slice.domain, &NoClaudeSessions, &timing, now + 1).await.unwrap();

    let state = slice.domain.state().unwrap();
    let task = &state.tasks[&TaskId::from(TASK)];
    assert_eq!((task.state, task.wrap_up.node), (TaskState::Done, Some(NodeEnd::Gone)), "the host of the task is ended and the task closed");
    assert_eq!(slice.starts().len(), 1, "no host started only to be closed: {:?}", slice.starts());
    assert!(!slice.domain.owns_sdk_host(&agent));
    assert!(slice.domain.store.lock().unwrap().task_closings().unwrap().is_empty(), "no close attempt failed");
}

// A close whose request to clean up went to a new session no host could start failed every time,
// because nobody could take the task over, and its third failure left the user a card.
// spec: task-close/session-change/close-after-the-change-is-aborted
#[tokio::test(flavor = "multi_thread")]
async fn a_close_whose_new_session_no_host_can_start_closes_the_task_without_a_card() {
    use crate::sdk_owner::SdkOwners as _;
    use crate::sdk_owner::fixtures::{NoClaudeSessions, Slice, TASK};
    let slice = Slice::new();
    let agent = closing_while_its_session_changes(&slice).await;
    slice.hosts.hosts.block_launches(true);
    let timing = Timing::new(None);
    let now = alondra_core::now_millis();
    let runtime: Arc<dyn Runtime> = slice.domain.clone();
    for _ in 0..10 {
        if slice.domain.store.lock().unwrap().provider_transition(&TASK.into()).unwrap().is_some() {
            let _ = crate::provider_transition::advance(&runtime, &TASK.into()).await;
        }
        crate::admission::pass_at(&*slice.domain, &slice._home, alondra_core::now_millis()).await.unwrap();
        slice.domain.join_retakes();
        pass(&*slice.domain, &NoClaudeSessions, &timing, now).await.unwrap();
        assert_no_failed_close(&slice);
    }

    let state = slice.domain.state().unwrap();
    let task = &state.tasks[&TaskId::from(TASK)];
    assert_eq!((task.state, task.wrap_up.node), (TaskState::Done, Some(NodeEnd::Gone)), "nobody can clean up, so the task closes");
    assert_eq!(slice.starts().len(), 1, "no host started: {:?}", slice.starts());
    assert!(!slice.domain.owns_sdk_host(&agent));
    let open: Vec<_> = state.interactions.values().filter(|card| state.open(card)).map(|card| card.id.clone()).collect();
    assert!(open.is_empty(), "neither the user nor the orchestrator has a card left: {open:?}");
    assert!(slice.domain.store.lock().unwrap().task_closings().unwrap().is_empty(), "no close attempt failed");
}

// spec: task-close/session-change/held-by-alondra-is-named
#[test]
fn a_host_folder_only_alondra_holds_is_named_so_when_its_end_fails() {
    use crate::sdk_owner::SdkOwners as _;
    use crate::sdk_owner::fixtures::{Slice, TASK};
    use alondra_engine_ports::agent_host::HeldByAlondra;
    let slice = Slice::new();
    slice.domain.enable_sdk(slice.backend.clone());
    let mut driver = slice.launch();
    slice.settle(&mut driver);
    let agent = driver.agent().clone();
    let folder = driver.worker.state_directory().to_path_buf();
    slice.domain.add_sdk_owner(crate::sdk_owner::Owner::spawn(driver));
    // As a change of session ends the host it moves the task from: the host stops, and Alondra
    // keeps its folder claimed as the proof of that end.
    slice.domain.stop_sdk_host(&agent).unwrap();
    let runtime: Arc<dyn Runtime> = slice.domain.clone();
    let proof = crate::sdk_owner::end_and_claim_unowned_host(runtime, &slice.backend, TASK.into()).unwrap()
        .expect("the ended host's folder is claimed as the proof of its end");
    assert_eq!(proof.state_dir(), folder.as_path());

    let hosts = alondra_engine_ports::agent_host::of(slice.domain.ports()).unwrap();
    let error = hosts.end_holders(&folder).err().expect("its lock is still held");
    assert_eq!(HeldByAlondra::of(&error), Some(&HeldByAlondra(folder.clone())), "{error}");
    let said = error.to_string();
    assert_eq!(said, format!("the host lock of {} is held by Alondra itself", folder.display()));
    assert!(!said.contains("0 holder(s) ended"), "{said}");
    drop(proof);
}
