//! When the worktrees open tasks have outside the configured folder move into it, and how their
//! conversations go on there.
use super::*;
use crate::worktree_moves::{Moves, pass};
use alondra_core::options::WorktreesRoot;
use alondra_domain_model::{TaskPriority, WorktreeEnd, WorktreeOrigin};
use alondra_engine_doubles::disk::{Disks, ROOMY};
use alondra_engine_doubles::worktrees::{self as double, testing};
use alondra_engine_ports::disk::{Disk, Space};
use alondra_engine_ports::worktrees::{Conversations, SessionWorktree, SessionWorktrees};
use std::sync::atomic::{AtomicBool, Ordering};

/// Claude Code's files of the sessions the slice's hosts run.
struct ClaudeFiles(PathBuf);

impl SessionWorktrees for ClaudeFiles {
    fn made_by(&self, _: &Conversations<'_>) -> Vec<SessionWorktree> {
        vec![]
    }
    fn follow(&self, conversations: &Conversations<'_>, from: &Path, to: &Path) -> Result<(), String> {
        alondra_provider_claude::follow_conversations(&self.0, conversations, from, to)
    }
}

struct World {
    slice: Slice,
    root: WorktreesRoot,
    disks: std::sync::Arc<Disks>,
}

/// A slice whose options name a worktrees folder.
fn with_folder() -> World {
    let slice = Slice::new();
    enable(&slice);
    let disks = std::sync::Arc::new(Disks::default());
    slice.domain.ports().provide::<dyn Disk>(disks.clone());
    slice.domain.ports().provide::<dyn SessionWorktrees>(std::sync::Arc::new(ClaudeFiles(Path::new(&slice.backend.native_environment["HOME"]).join(".claude"))));
    let folder = slice._home.join("volume");
    std::fs::create_dir(&folder).unwrap();
    let root = slice.domain.ports().worktrees().capture_root(&folder).unwrap();
    World { slice, root, disks }
}

impl World {
    fn configure(&self) {
        let options = alondra_core::options::path_in(self.slice.domain.home());
        let text = std::fs::read_to_string(&options).unwrap_or_default();
        std::fs::write(&options, alondra_core::options::with_worktrees_root(&text, Some(&self.root)).unwrap()).unwrap();
    }

    fn record(&self, task: &str, path: &Path, origin: WorktreeOrigin) {
        self.slice.domain.execute_system_command(Command::RecordTaskWorktree { task_id: task.into(), path: path.to_str().unwrap().into(), origin, branch: None }).unwrap();
    }

    /// The task's own worktree in its repository, with work not saved.
    fn own_worktree(&self) -> PathBuf {
        let directory = task_worktree(&self.slice);
        std::fs::write(directory.join("draft.txt"), "draft").unwrap();
        self.record(TASK, &directory, WorktreeOrigin::Task);
        self.slice.domain.set_task_worktree(&TASK.into(), directory.to_str().unwrap()).unwrap();
        directory
    }

    /// Another open task that waits with no node, and its worktree.
    fn waiting_task(&self, id: &str) -> PathBuf {
        self.slice.run(&Actor::Orchestrator { generation: 0 }, &format!("task-{id}"), Command::CreateTask {
            priority: Default::default(), plan_items: None, continues: None, task_id: id.into(), request_id: "sdk-slice-request".into(), title: id.into(),
            agent_id: None, review_prs: false, dependencies: Default::default(), stack: None, launch: Some(LaunchPlan::new("node", self.slice.worktree.to_str().unwrap())),
        });
        let directory = testing::task_worktree(&self.slice._home.join(format!("of-{id}")), id);
        std::fs::write(directory.join("draft.txt"), "draft").unwrap();
        self.record(id, &directory, WorktreeOrigin::Task);
        self.slice.domain.set_task_worktree(&id.into(), directory.to_str().unwrap()).unwrap();
        directory
    }

    fn there(&self, name: &str) -> PathBuf {
        self.root.path.join("repo").join(name)
    }

    fn own_there(&self) -> PathBuf {
        self.there(&alondra_engine_ports::worktrees::slug(TASK))
    }

    fn worktree(&self, task: &str, path: &Path) -> Option<alondra_domain_model::TaskWorktree> {
        self.slice.domain.state().unwrap().tasks[&TaskId::from(task)].worktrees.get(path.to_str().unwrap()).cloned()
    }

    /// The transcript of `session` is in the project folder of `folder`, and nowhere else.
    fn transcript_is_in(&self, session: &str, folder: &Path) {
        let projects = Path::new(&self.slice.backend.native_environment["HOME"]).join(".claude/projects");
        let found: Vec<_> = std::fs::read_dir(&projects).unwrap().map(|bucket| bucket.unwrap()).filter(|bucket| bucket.path().join(format!("{session}.jsonl")).is_file())
            .map(|bucket| bucket.file_name().into_string().unwrap()).collect();
        assert_eq!(found, [alondra_core::claude_account::project_folder(folder)]);
    }

    async fn look(&self, moves: &mut Moves) -> usize {
        let runtime: std::sync::Arc<dyn alondra_engine_ports::Runtime> = self.slice.domain.clone();
        pass(&runtime, moves).await
    }
}

fn is_gone(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_err()
}

fn moved_prompt(from: &Path, to: &Path) -> String {
    format!("from {} to {}", from.display(), to.display())
}

// spec: worktree-volume/existing-worktrees/moves-when-the-turn-ends [unit]
// spec: worktree-volume/existing-worktrees/conversation-goes-on-there [unit]
#[tokio::test(flavor = "multi_thread")]
async fn a_worktree_moves_once_its_turn_ends_and_the_conversation_goes_on_there() {
    let mut world = with_folder();
    world.configure();
    let from = world.own_worktree();
    let mut moves = Moves::default();
    let mut driver = first_host_in(&mut world.slice, &from);
    while lifecycle(&*world.slice.domain).turn().is_none() {
        driver.observe_written().unwrap();
    }
    assert_eq!(world.look(&mut moves).await, 0);
    assert!(from.join("draft.txt").is_file() && is_gone(&world.own_there()), "a worktree at work stays");
    world.slice.settle(&mut driver);
    let session = world.slice.starts().last().unwrap()["session"].as_str().unwrap().to_owned();
    world.slice.domain.add_sdk_owner(Owner::spawn(driver));

    let mut changed = world.slice.domain.subscribe();
    let moved = loop {
        let moved = world.look(&mut moves).await;
        if moved != 0 {
            break moved;
        }
        let _ = tokio::time::timeout(std::time::Duration::from_millis(20), changed.changed()).await;
    };
    assert_eq!(moved, 1);
    assert!(lifecycle(&*world.slice.domain).host_released(), "its agent process closes first");
    let to = world.own_there();
    assert_eq!(std::fs::read_to_string(to.join("draft.txt")).unwrap(), "draft");
    assert!(is_gone(&from));
    assert_eq!(world.slice.domain.task_worktree(&TASK.into()).unwrap().as_deref(), to.to_str());
    world.transcript_is_in(&session, &to);

    assert!(told(&world.slice).await.is_none(), "no card stops the task");
    let last = world.slice.starts().last().unwrap().clone();
    assert_eq!((last["resume"].as_str(), last["cwd"].as_str()), (Some(session.as_str()), to.to_str()), "{last:?}");
    assert_eq!(fresh_session(&world.slice), None);
    let prompt = world.slice.prompts().last().unwrap().clone();
    assert!(prompt.contains(&moved_prompt(&from, &to)) && prompt.ends_with(TOLD), "{prompt}");
    tell(&world.slice, TASK, "And the notes.").await;
    until_last_prompt_ends_with(&world.slice.domain, &world.slice.hosts, "And the notes.").await;
    assert!(!world.slice.prompts().last().unwrap().contains(from.to_str().unwrap()), "it is told once");
    world.slice.domain.stop_sdk_owners();
}

// spec: worktree-volume/existing-worktrees/moves-when-the-turn-ends [unit]
#[tokio::test(flavor = "multi_thread")]
async fn a_task_whose_work_after_the_merge_waits_moves_and_one_that_only_cleans_up_stays() {
    use alondra_domain_model::{CardSpec, DeliveryTarget};
    for (owed, moved) in [(true, 1), (false, 0)] {
        let mut world = with_folder();
        let from = world.own_worktree();
        resting_in(&mut world.slice, &from).await;
        let agent = world.slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].agent_id.clone().unwrap();
        if owed {
            world.slice.run(&Actor::Agent { agent_id: agent.clone() }, "post-merge", Command::DeclarePostMergeWork { task_id: TASK.into(), reason: Some("Record Apple's answer".into()), waits_for: vec![] });
        }
        let targets = vec![DeliveryTarget::Text { text: "The notes".into() }];
        world.slice.run(&Actor::Agent { agent_id: agent }, "deliver", Command::PresentResult {
            checklist: vec![], attachments: vec![], task_id: TASK.into(), interaction_id: "notes".into(), body: "The notes are written.".into(),
            targets: targets.clone(), is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the notes", &targets, true),
        });
        world.slice.run(&user(), "accept", Command::AcceptDelivery { presentation_id: "notes".into(), targets });
        let state = world.slice.domain.state().unwrap();
        assert!(state.in_cleanup(&state.tasks[&TaskId::from(TASK)]), "its delivery is accepted");
        drop(state);
        world.configure();
        assert_eq!(world.look(&mut Moves::default()).await, moved, "work owed after the merge: {owed}");
        assert_eq!((is_gone(&from), world.own_there().join("draft.txt").is_file()), (owed, owed));
    }
}

// spec: worktree-volume/existing-worktrees/message-during-the-move-waits [unit]
#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_arrives_during_the_move_is_read_in_the_new_folder() {
    let mut world = with_folder();
    let from = world.own_worktree();
    let session = resting_in(&mut world.slice, &from).await;
    world.configure();
    let task = TaskId::from(TASK);
    let (domain, started) = (world.slice.domain.clone(), std::sync::Arc::new(AtomicBool::new(false)));
    let (backend, plugin, taker) = (world.slice.backend.clone(), world.slice.plugin.clone(), std::sync::Arc::clone(&started));
    let waiter = std::sync::Arc::new(std::sync::Mutex::new(None));
    let kept = std::sync::Arc::clone(&waiter);
    double::during_next_copy(&from, move || {
        crate::domain_messages::tell_sdk_node(&*domain, &task, crate::node_push::ALONDRA, TOLD, "tell-during", false).unwrap();
        let state = domain.state().unwrap();
        assert!(!to_take(&*domain, &state, &task), "nothing takes a task whose worktree moves");
        *kept.lock().unwrap() = Some(std::thread::spawn(move || {
            let runtime: std::sync::Arc<dyn alondra_engine_ports::Runtime> = domain;
            let taken = take_over_unowned(&runtime, &backend, &task, Some(&plugin));
            taker.store(true, Ordering::SeqCst);
            taken.map_err(|failed| failed.to_string())
        }));
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(!started.load(Ordering::SeqCst), "a takeover that began during the copy waits for its end");
    });
    let before = world.slice.starts().len();
    assert_eq!(world.look(&mut Moves::default()).await, 1);
    world.transcript_is_in(&session, &world.own_there());
    let taking = waiter.lock().unwrap().take().unwrap();
    taking.join().unwrap().unwrap();
    assert!(settled(&world.slice).await.is_none());
    let starts = world.slice.starts();
    assert_eq!(starts.len(), before + 1, "{starts:?}");
    let last = starts.last().unwrap();
    assert_eq!((last["resume"].as_str(), last["cwd"].as_str()), (Some(session.as_str()), world.own_there().to_str()));
    assert!(is_gone(&from));
    world.slice.domain.stop_sdk_owners();
}

// spec: worktree-volume/existing-worktrees/tried-again-on-the-next-change [unit]
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_move_waits_for_a_change_of_its_task() {
    let world = with_folder();
    world.configure();
    let from = world.waiting_task("t-a");
    let mut moves = Moves::default();
    double::copying_fails(&from, Some("Input/output error"));
    assert_eq!(world.look(&mut moves).await, 0);
    assert!(from.join("draft.txt").is_file() && world.worktree("t-a", &from).unwrap().end.is_none(), "the task still names the original");
    double::copying_fails(&from, None);
    world.waiting_task("t-other");
    assert_eq!(world.look(&mut moves).await, 1, "another task's worktree moves");
    assert_eq!(double::copies_under(&from).len(), 1, "with nothing of its task changed no copy starts");
    world.slice.run(&user(), "priority", Command::SetPriority { task_id: "t-a".into(), priority: TaskPriority::High });
    assert_eq!(world.look(&mut moves).await, 1);
    assert!(world.there("t-a").join("draft.txt").is_file() && is_gone(&from));
}

// spec: worktree-volume/existing-worktrees/failed-copy-keeps-the-original [unit]
#[tokio::test(flavor = "multi_thread")]
async fn a_task_that_ends_during_the_copy_keeps_the_original_and_its_conversation() {
    let mut world = with_folder();
    let from = world.own_worktree();
    let session = resting_in(&mut world.slice, &from).await;
    world.configure();
    let domain = world.slice.domain.clone();
    double::during_next_copy(&from, move || {
        let state = domain.state().unwrap();
        domain.execute(&user(), &envelope(&state, "cancel", Command::CancelTask { task_id: TASK.into(), reason: None }), None, || Ok(())).unwrap();
    });
    assert_eq!(world.look(&mut Moves::default()).await, 0);
    assert!(from.join("draft.txt").is_file() && is_gone(&world.own_there()));
    assert!(world.worktree(TASK, &from).unwrap().end.is_none());
    assert!(alondra_engine_ports::claude_history::available(&world.slice.backend.native_environment, &session, &from));
}

// spec: worktree-volume/existing-worktrees/restart-in-the-middle [unit]
#[tokio::test(flavor = "multi_thread")]
async fn the_next_daemon_deletes_the_original_the_last_one_left() {
    let world = with_folder();
    world.configure();
    let from = world.waiting_task("t-a");
    double::original_stays(&from);
    assert_eq!(world.look(&mut Moves::default()).await, 1);
    assert!(!is_gone(&from) && world.there("t-a").join("draft.txt").is_file());
    let restarted = world.slice.restart();
    restarted.engine().finish_worktree_relocations().await.unwrap();
    assert!(is_gone(&from) && world.there("t-a").join("draft.txt").is_file());
    assert!(restarted.store.lock().unwrap().worktree_moves_with_original().unwrap().is_empty());
}

// spec: worktree-volume/existing-worktrees/subagent-worktrees-move [unit]
#[tokio::test(flavor = "multi_thread")]
async fn the_worktrees_of_a_tasks_subagents_move_beside_its_own() {
    let world = with_folder();
    world.configure();
    let from = world.waiting_task("t-a");
    let repository = from.ancestors().nth(3).unwrap();
    let (subagents, gone) = (from.with_file_name("agent-a1"), from.with_file_name("agent-a2"));
    double::make_worktree(repository, &subagents).unwrap();
    world.record("t-a", &subagents, WorktreeOrigin::Subagent);
    double::make_worktree(repository, &gone).unwrap();
    world.record("t-a", &gone, WorktreeOrigin::Subagent);
    std::fs::remove_dir_all(&gone).unwrap();
    assert_eq!(world.look(&mut Moves::default()).await, 2);
    let there = world.there("t-a--agent-a1");
    assert!(there.join(".git").is_file() && is_gone(&subagents));
    let recorded = world.worktree("t-a", &there).unwrap();
    assert_eq!((recorded.origin, recorded.end), (WorktreeOrigin::Subagent, None));
    assert_eq!(world.worktree("t-a", &gone).unwrap().end, Some(WorktreeEnd::Removed));
}

// spec: worktree-volume/existing-worktrees/room-is-checked-first [unit]
#[tokio::test(flavor = "multi_thread")]
async fn a_worktree_that_would_leave_the_volume_low_is_not_copied() {
    let world = with_folder();
    world.configure();
    let from = world.waiting_task("t-a");
    let big = std::fs::File::create(from.join("big.bin")).unwrap();
    big.set_len(3_000_000_000).unwrap();
    let low = (0..400).rev().map(|gb| Space { free: gb * 1_000_000_000, ..ROOMY }).find(|space| space.low(false)).unwrap();
    world.disks.set_own(Space { free: low.free + 2_000_000_000, ..ROOMY });
    let mut moves = Moves::default();
    assert_eq!(world.look(&mut moves).await, 0);
    assert!(from.join("big.bin").is_file() && double::copies_under(&from).is_empty(), "nothing is copied");
    world.disks.set_own(ROOMY);
    world.slice.run(&user(), "priority", Command::SetPriority { task_id: "t-a".into(), priority: TaskPriority::High });
    assert_eq!(world.look(&mut moves).await, 1);
}

// spec: worktree-volume/existing-worktrees/one-at-a-time [unit]
#[tokio::test(flavor = "multi_thread")]
async fn each_worktree_is_copied_once_the_one_before_has_moved() {
    let world = with_folder();
    world.configure();
    let tasks = ["t-a", "t-b", "t-c"];
    let from: Vec<PathBuf> = tasks.iter().map(|task| world.waiting_task(task)).collect();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    for path in &from {
        let (seen, others) = (std::sync::Arc::clone(&seen), from.clone());
        double::during_next_copy(path, move || seen.lock().unwrap().push(others.iter().filter(|path| is_gone(path)).count()));
    }
    assert_eq!(world.look(&mut Moves::default()).await, 3);
    assert_eq!(*seen.lock().unwrap(), [0, 1, 2], "when each copy begins, every one before it has moved");
    let folders: Vec<_> = tasks.iter().map(|task| world.slice.domain.task_worktree(&(*task).into()).unwrap().unwrap()).collect();
    assert!(folders.iter().all(|folder| Path::new(folder).starts_with(&world.root.path) && Path::new(folder).join("draft.txt").is_file()), "{folders:?}");
}

// spec: worktree-volume/existing-worktrees/released-worktree-comes-back-inside [unit]
#[tokio::test(flavor = "multi_thread")]
async fn a_released_worktree_is_made_again_in_the_folder_and_resumes_its_session() {
    let mut world = with_folder();
    let from = task_worktree(&world.slice);
    world.record(TASK, &from, WorktreeOrigin::Task);
    world.slice.domain.set_task_worktree(&TASK.into(), from.to_str().unwrap()).unwrap();
    let session = resting_in(&mut world.slice, &from).await;
    assert_eq!(world.slice.domain.engine().release_idle_worktrees(&TASK.into()).await.unwrap().0, 1);
    world.configure();
    assert_eq!(world.look(&mut Moves::default()).await, 1);
    let to = world.own_there();
    world.transcript_is_in(&session, &to);
    assert!(double::copies_under(&from).is_empty() && is_gone(&to), "nothing is copied");
    assert_eq!(world.worktree(TASK, &to).unwrap().end, Some(WorktreeEnd::ReleasedWhileIdle));
    assert!(told(&world.slice).await.is_none());
    assert!(to.join(".git").is_file() && is_gone(&from));
    let branch = world.slice.domain.ports().worktrees().branch_in(&to).await;
    assert_eq!(branch, Some(format!("worktree-{}", alondra_engine_ports::worktrees::slug(TASK))));
    let last = world.slice.starts().last().unwrap().clone();
    assert_eq!((last["resume"].as_str(), last["cwd"].as_str()), (Some(session.as_str()), to.to_str()), "{last:?}");
    world.slice.domain.stop_sdk_owners();
}

// spec: worktree-volume/existing-worktrees/left-where-it-is [unit]
#[tokio::test(flavor = "multi_thread")]
async fn what_is_not_alondras_to_move_or_cannot_move_now_stays() {
    use alondra_domain_model::command_runs::CommandToRun;
    let mut world = with_folder();
    let own = world.own_worktree();
    resting_in(&mut world.slice, &own).await;
    let agent = world.slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].agent_id.clone().unwrap();
    world.slice.run(&Actor::Agent { agent_id: agent }, "run", Command::RunCommands { task_id: TASK.into(), interaction_id: "t-run-1".into(),
        commands: vec![CommandToRun { arguments: vec!["make".into()], time_limit_minutes: None }] });
    world.configure();

    let users = world.waiting_task("t-users");
    let folder = world.slice._home.join("mine");
    std::fs::rename(&users, &folder).unwrap();
    world.slice.domain.execute_system_command(Command::ReleaseTaskWorktree { task_id: "t-users".into(), path: users.to_str().unwrap().into(), end: WorktreeEnd::Removed }).unwrap();
    world.record("t-users", &folder, WorktreeOrigin::Task);

    let shared = world.waiting_task("t-a");
    world.waiting_task("t-b");
    world.record("t-b", &shared, WorktreeOrigin::Inherited);

    let inside = world.there("t-inside");
    world.waiting_task("t-inside");
    assert_eq!(world.look(&mut Moves::default()).await, 2, "t-b's own and t-inside's");
    assert!(inside.is_dir());
    let copies = double::copies_under(&world.root.path).len();
    assert_eq!(world.look(&mut Moves::default()).await, 0);
    assert_eq!(double::copies_under(&world.root.path).len(), copies, "one already there is not copied again");
    for stays in [&own, &folder, &shared] {
        assert!(stays.join("draft.txt").is_file(), "{} moved", stays.display());
    }
}

// spec: worktree-volume/existing-worktrees/nothing-moves-without-a-folder [unit]
#[tokio::test(flavor = "multi_thread")]
async fn without_a_folder_every_worktree_stays_in_its_repository() {
    let world = with_folder();
    let from = world.waiting_task("t-a");
    assert_eq!(world.look(&mut Moves::default()).await, 0);
    assert!(from.join("draft.txt").is_file() && from.parent().unwrap().ends_with(".claude/worktrees"));
}

// spec: worktree-volume/existing-worktrees/trust-follows [unit]
#[tokio::test(flavor = "multi_thread")]
async fn the_trust_of_the_old_folder_is_given_to_the_new_one() {
    let world = with_folder();
    world.configure();
    let accounts = world.slice.domain.ports().accounts();
    let (trusted, never) = (world.waiting_task("t-a"), world.waiting_task("t-b"));
    let elsewhere = world.slice._home.join("elsewhere");
    std::fs::create_dir_all(elsewhere.join(".git")).unwrap();
    accounts.grant_trust(&elsewhere, &[]).unwrap();
    accounts.carry_trust(&elsewhere, &trusted, &[]).unwrap();
    assert!(accounts.untrusted(None, &trusted).is_none() && accounts.untrusted(None, &never).is_some());
    assert_eq!(world.look(&mut Moves::default()).await, 2);
    assert_eq!(accounts.untrusted(None, &world.there("t-a")), None);
    assert!(accounts.untrusted(None, &world.there("t-b")).is_some(), "no trust is made up");
}
