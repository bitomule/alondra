//! When the worktrees open tasks have outside the configured folder move into it, and how their
//! conversations go on there.
use super::*;
use alondra_store_sqlite::AsSqlite as _;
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

// spec: worktree-volume/existing-worktrees/moves-when-the-turn-ends
// spec: worktree-volume/existing-worktrees/conversation-goes-on-there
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

// spec: worktree-volume/existing-worktrees/moves-when-the-turn-ends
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

// spec: worktree-volume/existing-worktrees/message-during-the-move-waits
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

// spec: worktree-volume/existing-worktrees/tried-again-on-the-next-change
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

// spec: worktree-volume/existing-worktrees/failed-copy-keeps-the-original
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

// spec: worktree-volume/existing-worktrees/restart-in-the-middle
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

// spec: worktree-volume/existing-worktrees/subagent-worktrees-move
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

// spec: worktree-volume/existing-worktrees/room-is-checked-first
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

// spec: worktree-volume/existing-worktrees/one-at-a-time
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

// spec: worktree-volume/existing-worktrees/released-worktree-comes-back-inside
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

// spec: worktree-volume/existing-worktrees/left-where-it-is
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

// spec: worktree-volume/existing-worktrees/nothing-moves-without-a-folder
#[tokio::test(flavor = "multi_thread")]
async fn without_a_folder_every_worktree_stays_in_its_repository() {
    let world = with_folder();
    let from = world.waiting_task("t-a");
    assert_eq!(world.look(&mut Moves::default()).await, 0);
    assert!(from.join("draft.txt").is_file() && from.parent().unwrap().ends_with(".claude/worktrees"));
}

// spec: worktree-volume/existing-worktrees/trust-follows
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

/// The daemon's gate loop, running as the daemon runs it until dropped.
struct GateLoop(tokio::task::JoinHandle<()>);

impl GateLoop {
    /// Ends the loop and waits for it, so nothing writes once the test removes its folder.
    async fn stop(self) {
        self.0.abort();
        let _ = self.0.await;
    }
}

/// The gate's loop with no periodic look, so only what wakes it makes it look again. Returns once
/// it is quiet, before whatever the test does next.
async fn gate_loop(slice: &Slice) -> GateLoop {
    let (looked, mut looks) = tokio::sync::mpsc::unbounded_channel();
    let running = GateLoop(tokio::spawn(crate::admission::run_every(slice.domain.clone(), slice.worktree.clone(), std::time::Duration::from_secs(86_400), move || {
        let _ = looked.send(());
    })));
    looks.recv().await.expect("the gate looks when it starts");
    while let Ok(look) = tokio::time::timeout(std::time::Duration::from_millis(500), looks.recv()).await {
        look.expect("the gate's loop goes on");
    }
    running
}

fn handed(slice: &Slice) -> usize {
    slice.prompts().iter().filter(|prompt| prompt.ends_with(TOLD)).count()
}

fn permit(domain: &DomainRuntime) -> bool {
    domain.admission().gave_slot(&TASK.into())
}

/// One look of the gate, from a thread of its own so it may be asked for from anywhere.
fn look_at_the_gate(domain: &std::sync::Arc<DomainRuntime>, home: &Path) {
    let (domain, home) = (std::sync::Arc::clone(domain), home.to_path_buf());
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
            .block_on(crate::admission::pass_at(&*domain, &home, alondra_core::now_millis())).unwrap();
    }).join().unwrap();
}

async fn handed_once_when_the_hold_ends(slice: &Slice) {
    let told = |prompts: &[String]| prompts.iter().any(|prompt| prompt.ends_with(TOLD));
    let read = tokio::task::block_in_place(|| slice.hosts.model().until_prompts(std::time::Duration::from_secs(60), told));
    assert!(read.is_ok(), "the message never reached the node: permit {}, {read:?}", permit(&slice.domain));
    assert_eq!(handed(slice), 1);
}

// spec: turn-permit/turn-permit/a-turn-whose-execution-is-held-gets-no-permit-and-goes-on-when-the-hold-ends
#[tokio::test(flavor = "multi_thread")]
async fn a_message_sent_while_the_worktree_moves_waits_without_a_permit_and_arrives_once() {
    for fails in [true, false] {
        let mut world = with_folder();
        let from = world.own_worktree();
        resting_in(&mut world.slice, &from).await;
        world.configure();
        let (domain, home, task) = (world.slice.domain.clone(), world.slice.worktree.clone(), TaskId::from(TASK));
        let before = world.slice.starts().len();
        double::copying_fails(&from, fails.then_some("Input/output error"));
        double::during_next_copy(&from, move || {
            crate::domain_messages::tell_sdk_node(&*domain, &task, crate::node_push::ALONDRA, TOLD, "tell-during", false).unwrap();
            look_at_the_gate(&domain, &home);
            assert!(!permit(&domain), "no permit while its worktree moves");
            assert!(!owned_now(&*domain, &task) && !being_retaken(&*domain, &task), "no host starts while its worktree moves");
        });
        let gate = gate_loop(&world.slice).await;
        assert_eq!(world.look(&mut Moves::default()).await, usize::from(!fails));
        handed_once_when_the_hold_ends(&world.slice).await;
        assert_eq!(world.slice.starts().len(), before + 1, "move fails: {fails}");
        gate.stop().await;
        world.slice.domain.stop_sdk_owners();
    }
}

#[derive(Clone, Copy, Debug)]
enum Held {
    SessionChange,
    AccountChange,
    SignInCard,
}

// spec: turn-permit/turn-permit/a-turn-whose-execution-is-held-gets-no-permit-and-goes-on-when-the-hold-ends
#[tokio::test(flavor = "multi_thread")]
async fn a_message_sent_during_a_change_of_the_session_arrives_once_it_ends() {
    arrives_once_when_the_hold_ends(Held::SessionChange).await;
}

// spec: turn-permit/turn-permit/a-turn-whose-execution-is-held-gets-no-permit-and-goes-on-when-the-hold-ends
#[tokio::test(flavor = "multi_thread")]
async fn a_message_sent_during_a_change_of_the_account_arrives_once_it_ends() {
    arrives_once_when_the_hold_ends(Held::AccountChange).await;
}

// spec: turn-permit/turn-permit/a-turn-whose-execution-is-held-gets-no-permit-and-goes-on-when-the-hold-ends
#[tokio::test(flavor = "multi_thread")]
async fn a_message_sent_during_a_card_that_asks_to_sign_in_arrives_once_it_ends() {
    arrives_once_when_the_hold_ends(Held::SignInCard).await;
}

async fn arrives_once_when_the_hold_ends(held: Held) {
    let mut world = with_folder();
    let from = world.own_worktree();
    resting_in(&mut world.slice, &from).await;
    let task = TaskId::from(TASK);
    let domain = world.slice.domain.clone();
    match held {
        Held::SessionChange => {
            let instance = domain.state().unwrap().lifecycle_of(&task).unwrap().execution().unwrap().instance().as_str().to_owned();
            let folder = world.slice.backend.state_root.join(instance);
            let scope = AuthorityScope::new(domain.state().unwrap().data_epoch.clone()).unwrap();
            domain.own(scope, |owner| crate::provider_transition::request_refresh(owner, &*domain, &task, folder, crate::provider_transition::Anew::CacheExpired { conversation_file: from.join("draft.txt") })).unwrap();
        }
        Held::AccountChange => {
            let state = domain.state().unwrap();
            let held = &state.tasks[&task];
            let plan = crate::domain_store::AccountMovePlan {
                from: held.account_key().account, to: AccountId::parse("work").unwrap(), card: "the-limit".into(), node: held.agent_id.clone().unwrap(),
                instance: state.lifecycle_of(&task).unwrap().execution().unwrap().instance().as_str().to_owned(), session: "the-session".into(), cwd: from.to_str().unwrap().into(), until: 1,
            };
            // A move an older release left planned: only the journal can still hold one.
            let store = domain.store().lock_or_exit("the domain store");
            store.sqlite().conn_for_test().execute("INSERT INTO account_move_steps(task_id,number,step,at,facts) VALUES(?1,1,'planned',0,?2)",
                rusqlite::params![TASK, serde_json::to_value(&plan).unwrap().to_string()]).unwrap();
        }
        Held::SignInCard => lost_on(&*domain, &task, "its Claude account is not signed in", true),
    }
    let before = world.slice.starts().len();
    tell(&world.slice, TASK, TOLD).await;
    look_at_the_gate(&domain, &world.slice.worktree);
    assert!(!permit(&domain), "{held:?}");
    assert_eq!((world.slice.starts().len(), handed(&world.slice)), (before, 0), "{held:?}");
    let gate = gate_loop(&world.slice).await;
    match held {
        Held::SessionChange => crate::provider_transition::abort(&*domain, &task, "given up", false, false).unwrap(),
        Held::AccountChange => {
            let runtime: std::sync::Arc<dyn alondra_engine_ports::Runtime> = domain.clone();
            assert_eq!(crate::account_move::advance(&runtime, &task).await.unwrap(), crate::domain_store::AccountMoveStep::Undone);
        }
        Held::SignInCard => {
            let card = open_card(&domain, HOST_LOST_PREFIX).expect("the card that asks the user to sign in");
            let state = domain.state().unwrap();
            let answer = Command::AnswerQuestion { interaction_id: card.id, option_id: RETAKE.into(), inputs: Default::default(), attachments: vec![] };
            domain.execute(&user(), &envelope(&state, "signed-in", answer), None, || Ok(())).unwrap();
        }
    }
    handed_once_when_the_hold_ends(&world.slice).await;
    assert_eq!(world.slice.starts().len(), before + 1, "{held:?}");
    gate.stop().await;
    world.slice.domain.stop_sdk_owners();
}

// spec: turn-permit/turn-permit/a-restart-of-alondra-starts-with-no-permits-and-loses-no-input
#[tokio::test(flavor = "multi_thread")]
async fn a_restart_starts_with_no_permits_and_hands_the_input_once() {
    let mut world = with_folder();
    let from = world.own_worktree();
    let mut driver = first_host_in(&mut world.slice, &from);
    world.slice.settle(&mut driver);
    crate::domain_messages::tell_sdk_node(&*world.slice.domain, &TASK.into(), crate::node_push::ALONDRA, TOLD, "tell-before", false).unwrap();
    assert!(world.slice.domain.admission().may_take_turn(&*world.slice.domain, &TASK.into(), alondra_core::now_millis()));
    assert!(permit(&world.slice.domain), "its turn had a permit when Alondra stopped");
    world.slice.kill_host_and_daemon(driver);
    let restarted = world.slice.restart();
    assert!(!permit(&restarted), "a start of Alondra has no permits");
    restarted.enable_sdk(world.slice.backend.clone());
    look_at_the_gate(&restarted, &world.slice.worktree);
    let read = tokio::time::timeout(std::time::Duration::from_secs(60), until_last_prompt_ends_with(&restarted, &world.slice.hosts, TOLD)).await;
    assert!(read.is_ok(), "the message never reached the node");
    assert_eq!(handed(&world.slice), 1);
    restarted.stop_sdk_owners();
}

// spec: turn-permit/turn-permit/a-carrier-that-ends-before-handing-the-input-gives-the-turn-back
#[tokio::test(flavor = "multi_thread")]
async fn a_takeover_that_ends_with_no_host_gives_the_turn_back_to_the_next_one() {
    use std::os::unix::fs::PermissionsExt;
    let mut world = with_folder();
    let from = world.own_worktree();
    resting_in(&mut world.slice, &from).await;
    let task = TaskId::from(TASK);
    let domain = world.slice.domain.clone();
    let moving = WorktreeMoving::begin(&(domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>), &task).expect("the task rests");
    tell(&world.slice, TASK, TOLD).await;
    drop(moving);
    let instance = domain.state().unwrap().lifecycle_of(&task).unwrap().execution().unwrap().instance().as_str().to_owned();
    let folder = world.slice.backend.state_root.join(instance);
    let carried = std::sync::Arc::new(AtomicBool::new(false));
    let (gate, home, seen, closed) = (domain.clone(), world.slice.worktree.clone(), carried.clone(), folder.clone());
    let failing = AtomicBool::new(true);
    world.slice.hosts.hosts.refuse_startup_data(Some((alondra_engine_ports::agent_host::LaunchRefusal::StartupDataEmpty, Box::new(move |_: &[u8]| {
        if failing.swap(false, Ordering::SeqCst) {
            look_at_the_gate(&gate, &home);
            seen.store(permit(&gate), Ordering::SeqCst);
            std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o500)).unwrap();
        }
        false
    }))));
    let before = world.slice.starts().len();
    let runtime: std::sync::Arc<dyn alondra_engine_ports::Runtime> = domain.clone();
    let taken = tokio::task::block_in_place(|| take_over_unowned(&runtime, &world.slice.backend, &task, Some(&world.slice.plugin)));
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(taken.is_err(), "the takeover ends with no host");
    assert!(carried.load(Ordering::SeqCst), "the takeover under way carried the turn");
    assert!(!permit(&domain), "its turn waits again");
    assert_eq!((world.slice.starts().len(), handed(&world.slice)), (before, 0));
    look_at_the_gate(&domain, &world.slice.worktree);
    handed_once_when_the_hold_ends(&world.slice).await;
    assert_eq!(world.slice.starts().len(), before + 1);
    world.slice.domain.stop_sdk_owners();
}

// spec: turn-permit/turn-permit/a-carrier-that-ends-before-handing-the-input-gives-the-turn-back
#[tokio::test(flavor = "multi_thread")]
async fn a_takeover_the_gate_started_that_ends_with_no_host_gives_the_turn_back() {
    use std::os::unix::fs::PermissionsExt;
    let mut world = with_folder();
    let from = world.own_worktree();
    resting_in(&mut world.slice, &from).await;
    let task = TaskId::from(TASK);
    let domain = world.slice.domain.clone();
    let moving = WorktreeMoving::begin(&(domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>), &task).expect("the task rests");
    tell(&world.slice, TASK, TOLD).await;
    drop(moving);
    let instance = domain.state().unwrap().lifecycle_of(&task).unwrap().execution().unwrap().instance().as_str().to_owned();
    let folder = world.slice.backend.state_root.join(instance);
    let closed = folder.clone();
    let failing = AtomicBool::new(true);
    world.slice.hosts.hosts.refuse_startup_data(Some((alondra_engine_ports::agent_host::LaunchRefusal::StartupDataEmpty, Box::new(move |_: &[u8]| {
        if failing.swap(false, Ordering::SeqCst) {
            std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o500)).unwrap();
        }
        false
    }))));
    // The takeover cannot record its failure, so it ends without trying another host.
    domain.store().lock_or_exit("the domain store").sqlite().conn_for_test()
        .execute_batch("CREATE TRIGGER lose_the_failure BEFORE INSERT ON command_audit WHEN NEW.command_id LIKE 'host-lost-%' BEGIN SELECT RAISE(ABORT, 'disk I/O error'); END")
        .unwrap();
    let before = world.slice.starts().len();
    let mut woken = domain.subscribe();
    look_at_the_gate(&domain, &world.slice.worktree);
    assert!(being_retaken(&*domain, &task), "the gate started a takeover");
    loop {
        if domain.sdk_owners().retakes.lock().unwrap().iter().all(|(_, retake)| retake.is_finished()) {
            break;
        }
        tokio::time::timeout(std::time::Duration::from_secs(60), woken.changed()).await.expect("the takeover ends").unwrap();
    }
    let ended = std::mem::take(&mut *domain.sdk_owners().retakes.lock().unwrap());
    for (_, retake) in ended {
        retake.join().expect("the takeover ends");
    }
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(!owned_now(&*domain, &task), "the takeover ended with no host");
    assert!(!permit(&domain), "its turn waits again");
    assert_eq!((world.slice.starts().len(), handed(&world.slice)), (before, 0));
    domain.store().lock_or_exit("the domain store").sqlite().conn_for_test().execute_batch("DROP TRIGGER lose_the_failure").unwrap();
    look_at_the_gate(&domain, &world.slice.worktree);
    handed_once_when_the_hold_ends(&world.slice).await;
    assert_eq!(world.slice.starts().len(), before + 1);
    world.slice.domain.stop_sdk_owners();
}
