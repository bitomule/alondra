//! The closer suite of the component `task-close`: every end releases the task's worktrees, the
//! ones Alondra never recorded too, and each start of the daemon releases what earlier ends left.
use super::*;
use alondra_domain_model::discard_worktrees::{DISCARD_WORK_LABEL, KEEP_WORKTREES_LABEL};
use alondra_domain_model::{MergeMethod, PrId, PrState, Relaunch, WorktreeEnd, WorktreeOrigin};
use alondra_engine_doubles::worktrees as git;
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
        self.send(agent(), Command::RegisterPr { task_id: "t".into(), pr_id: id.into(), host: "github.com".into(), repository: repository.into(), number,
            head: head.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash] });
    }

    fn release_node(&self) {
        self.send(Actor::System, Command::ReleaseTask { task_id: "t".into(), reason: "closed".into(), relaunch: Relaunch::ByItself, cwd: None });
    }

    fn merge(&self, id: &str, head: &str) {
        self.send(Actor::System, Command::ObservePrState { pr_id: id.into(), head: head.into(), base: "main".into(), state: PrState::Merged, merged_head: Some(head.into()) });
    }

    fn cancel(&self, actor: Actor) {
        self.send(actor, Command::CancelTask { task_id: "t".into(), reason: None });
    }

    async fn close(&self) {
        for minute in 0..3 {
            self.rig.pass(T0 + minute * MINUTE).await;
        }
    }

    async fn start(&self) {
        crate::ended_worktrees::sweep(&*self.rig.domain).await.unwrap();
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

fn assert_removed(world: &World, dir: &Path) {
    assert!(!dir.exists(), "{} stays", dir.display());
    assert_eq!(world.record_of(dir), Some(WorktreeEnd::Removed));
}

// spec: task-close.worktree-removal/every-end-removes
#[tokio::test]
async fn every_way_a_task_ends_removes_a_clean_worktree() {
    for end in ["accepted", "merged", "cancelled by the user", "cancelled by the orchestrator", "without an agent"] {
        let world = match end {
            "accepted" => World::with(Rig::new(thirty_minutes())),
            _ => World::undelivered(),
        };
        match end {
            "accepted" => world.rig.confirm(),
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
        assert_removed(&world, &world.own);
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
    assert_removed(&world, &world.own);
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
    assert_removed(&world, &world.own);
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
    assert_removed(&world, &world.own);
    assert!(world.rig.discard_cards().is_empty());
}

#[derive(Clone, Debug)]
enum Step {
    Cancel,
    Dirty,
    Pass,
    Start,
    Answer(&'static str),
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 32, failure_persistence: None, ..ProptestConfig::default() })]
    // spec: task-close.worktree-removal/ended-task-never-done-with-open-records
    #[test]
    fn an_ended_task_has_no_worktree_that_is_neither_removed_kept_nor_asked_about(steps in proptest::collection::vec(
        prop_oneof![Just(Step::Cancel), Just(Step::Dirty), Just(Step::Pass), Just(Step::Start), Just(Step::Answer("keep")), Just(Step::Answer("discard"))], 1..10)) {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let world = World::undelivered();
            let mut cancelled = false;
            for step in steps {
                match step {
                    Step::Cancel if !cancelled => {
                        world.cancel(user());
                        cancelled = true;
                    }
                    Step::Dirty if world.own.exists() => std::fs::write(world.own.join("a.txt"), "a").unwrap(),
                    Step::Pass => world.close().await,
                    Step::Start => world.start().await,
                    Step::Answer(answer) if world.rig.discard_cards().iter().any(|card| matches!(card.payload, InteractionPayload::Question { answer: None, .. })) => world.rig.answer_discard(answer),
                    _ => {}
                }
                let task = world.rig.task();
                if task.state.terminal() {
                    let asked = !world.rig.discard_cards().is_empty();
                    for (path, worktree) in &task.worktrees {
                        assert!(matches!(worktree.end, Some(WorktreeEnd::Removed | WorktreeEnd::KeptByUser)) || asked, "{path}: {:?}", worktree.end);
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
    world.send(Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: "tb".into(), request_id: "r2".into(), title: "Live".into(), agent_id: None, review_prs: false, dependencies: Default::default(), stack: None,
        launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")) });
    world.register_pr("pr", "example/other", 3, HEAD);
    world.rig.domain.store.lock().unwrap().record_pr_branch(&PrId::from("pr"), "fix/output-base").unwrap();
    let anothers = world.unrecorded("other", ".claude/worktrees/tb");
    let main = world.root.join("other");
    git::checkout(&main, "fix/output-base");
    world.cancel(user());
    world.close().await;
    assert!(anothers.exists(), "the live task's worktree stays");
    assert!(main.join(".git").is_dir(), "a main checkout stays");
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
    assert_removed(&world, &world.own);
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
    assert_removed(&world, &world.own);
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
    world.start().await;
    assert!(world.own.exists());
}

// spec: task-close.startup-sweep/reopened-task-keeps-it
#[tokio::test]
async fn a_task_reopened_before_its_leftover_is_removed_keeps_it() {
    let world = ended().await;
    let leftover = world.unrecorded("other", ".claude/worktrees/t");
    let domain = world.rig.domain.clone();
    git::during_next_check(&leftover, move || command(&domain, user(), "reopen", Command::ReopenTask { task_id: "t".into() }));
    world.start().await;
    assert!(!world.rig.task().state.terminal());
    assert!(leftover.exists());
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
#[tokio::test]
async fn nothing_is_swept_while_the_daemon_runs_and_no_task_ends() {
    let world = ended().await;
    world.start().await;
    let leftover = world.unrecorded("other", ".claude/worktrees/t");
    let before = git::listings(&world.root.join("other"));
    for hour in 1..=24 {
        world.rig.pass(T0 + hour * 60 * MINUTE).await;
    }
    assert!(leftover.exists());
    assert_eq!(git::listings(&world.root.join("other")), before);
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
    world.rig.domain = Arc::new(crate::engine_fixtures::open(&world.rig._home.0).unwrap());
    world.close().await;
    assert_eq!(world.rig.task().state, TaskState::Done);
    assert_eq!(world.rig.task().wrap_up.work_merged, ["example/repo#7"]);
    let history = world.rig.domain.store.lock().unwrap().task_history(&"t".into()).unwrap();
    assert!(history.iter().any(|step| step.summary == "Ended because its work was merged in example/repo#7"), "{history:?}");
}
