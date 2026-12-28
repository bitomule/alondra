//! The spec writer on a slice of the daemon with a fake Claude: the plan of a task without stages
//! is approved while its turn runs, and the approved spec reaches the worktree between turns,
//! before the reminder that the turn ended reaches the agent.
use super::*;
use crate::sdk_owner::fixtures::*;
use crate::sdk_owner::Driver;
use alondra_engine_ports::spec_worktrees::{SpecSource, SpecWorktrees};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const PARTIAL_PATH: &str = "specs/billing/partial.feature";
const PARTIAL: &str = "@spec:billing.partial\nFeature: Partial refunds\n  Part of an order comes back.\n\n  @id:part\n  Scenario: Part of an order\n    Given a paid order of 30 EUR\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n";
const FULL_DISK: &str = "No space left on device";

/// The task's worktree as the spec writer sees it: what it was asked to write, and how many
/// prompts the agent had got when it was.
struct Worktree {
    root: PathBuf,
    fails: AtomicBool,
    writes: Mutex<Vec<FileBytes>>,
}

impl SpecWorktrees for Worktree {
    fn own(&self, _: &DomainState, _: &TaskId) -> Option<PathBuf> {
        self.root.is_dir().then(|| self.root.clone())
    }
    fn repository(&self, _: &DomainState, _: &TaskId) -> Option<PathBuf> {
        Some(self.root.clone())
    }
    fn all(&self, _: &DomainState, _: &TaskId) -> Vec<PathBuf> {
        vec![self.root.clone()]
    }
    fn head(&self, _: &Path) -> Result<SpecSource, String> {
        Err("not read here".into())
    }
    fn base(&self, _: &Path) -> Result<SpecSource, String> {
        Err("not read here".into())
    }
    fn head_commit(&self, _: &Path) -> Result<String, String> {
        Err("not read here".into())
    }
    fn commit(&self, _: &Path, _: &str) -> Result<SpecSource, String> {
        Err("not read here".into())
    }
    fn base_commit(&self, _: &Path, _: &str) -> Result<String, String> {
        Err("not read here".into())
    }
    fn merge_base(&self, _: &Path, _: &str, _: &str) -> Result<String, String> {
        Err("not read here".into())
    }
    fn changed(&self, _: &Path, _: &str, _: &str) -> Result<Vec<String>, String> {
        Err("not read here".into())
    }
    fn uncommitted(&self, _: &Path) -> Result<Vec<String>, String> {
        Ok(vec![])
    }
    fn settings(&self, _: &Path) -> Result<Option<Vec<u8>>, String> {
        Ok(None)
    }
    fn file(&self, _: &Path, _: &str, _: usize) -> Result<Vec<u8>, String> {
        Err("not read here".into())
    }
    fn write(&self, _: &Path, files: &FileBytes) -> Result<BTreeMap<String, String>, String> {
        if self.fails.load(Ordering::Relaxed) {
            return Err(FULL_DISK.into());
        }
        self.writes.lock().unwrap().push(files.clone());
        Ok(files.iter().map(|(path, bytes)| {
            let content = bytes.as_ref().map(|bytes| SpecContent::Text(String::from_utf8(bytes.clone()).unwrap()));
            (path.clone(), specs::fingerprint(content.as_ref()))
        }).collect())
    }
}

impl Worktree {
    fn written(&self) -> Vec<String> {
        self.writes.lock().unwrap().iter().flat_map(|files| files.keys().cloned()).collect()
    }
}

/// A task without stages whose agent presented a plan with the spec of partial refunds, and the
/// card of that plan, with the worktree port `fails` or not.
fn presenting(fails: bool) -> (Slice, Arc<Worktree>, Driver, String) {
    presenting_in(fails, |slice| slice.worktree.clone())
}

fn presenting_in(fails: bool, root: impl FnOnce(&Slice) -> PathBuf) -> (Slice, Arc<Worktree>, Driver, String) {
    let slice = Slice::new();
    let worktree = Arc::new(Worktree { root: root(&slice), fails: fails.into(), writes: Mutex::default() });
    slice.domain.ports().provide::<dyn SpecWorktrees>(worktree.clone());
    slice.run(&system(), "stages", Command::RecordTaskStages { task_id: TASK.into(), staged: false, reason: "Simple work".into(), selections: BTreeMap::new() });
    let mut driver = slice.launch_with("decide:plan");
    let files = vec![SpecFile::of(PARTIAL_PATH.into(), Some(PARTIAL.into()))];
    slice.run(&Actor::Agent { agent_id: driver.agent().clone() }, "specs", Command::ProposeSpecs { task_id: TASK.into(), level: SpecLevel::Light, files,
        check: SpecCheck { mode: SpecMode::Committed, ..Default::default() }, summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) });
    slice.until(&mut driver, |slice| !Slice::open_decision_cards(&slice.domain).is_empty());
    let card = Slice::open_decision_cards(&slice.domain).remove(0);
    (slice, worktree, driver, card)
}

/// Runs the owner until the agent's turn ended and the reminder that it ended empty is queued.
fn ended_with_the_reminder_queued(slice: &Slice, driver: &mut Driver) {
    while Slice::lifecycle(&*slice.domain).turn().is_some() {
        driver.step(&|| false).unwrap();
    }
    assert!(!Slice::lifecycle(&*slice.domain).pending_inputs().is_empty(), "the reminder that the turn ended empty is queued");
}

/// Runs the owner until the agent got every text of `expected` after its first `before` prompts,
/// in at most 400 steps of the owner: the prompts it got since.
fn received(slice: &Slice, driver: &mut Driver, before: usize, expected: &[&str]) -> String {
    for _ in 0..400 {
        let got = raw_prompts(slice)[before..].join("\n");
        if expected.iter().all(|text| got.contains(text)) {
            return got;
        }
        advance(driver);
    }
    panic!("the agent never got {expected:?}: {:?}, still queued {:?}", &raw_prompts(slice)[before..], Slice::lifecycle(&*slice.domain).pending_inputs());
}

fn raw_prompts(slice: &Slice) -> Vec<String> {
    slice.hosts.prompts()
}

// spec: spec-writes/writes/no-write-during-a-turn [unit]
#[test]
fn nothing_is_written_while_the_agents_turn_runs() {
    let (slice, worktree, mut driver, card) = presenting(false);
    slice.answer(&card, Hold::APPROVE, None).unwrap();
    assert!(Slice::lifecycle(&*slice.domain).turn().is_some(), "the agent's turn still runs");
    assert!(!write_due(&*slice.domain), "nothing is written while the turn runs");
    assert!(worktree.written().is_empty());
    driver.stop().unwrap();
}

/// The message reached the agent and its turn has not started yet: the agent is about to work.
// spec: spec-writes/writes/no-write-during-a-turn [unit]
#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_written_once_a_message_was_handed_to_the_agent() {
    let (slice, worktree, mut driver, card) = deciding_a_change();
    let written = worktree.written().len();
    let handed = || slice.observer().query_row("SELECT count(*) FROM lifecycle_dispatches WHERE task_id=?1 AND status='handed'", [TASK], |row| row.get::<_, i64>(0)).unwrap();
    let before = handed();
    slice.hosts.hold_prompts(&slice.backend.native);
    slice.run(&system(), "message", Command::TellNode { task_id: TASK.into(), text: "Also check the shipping".into(), from_user: true, answers: None });
    for _ in 0..400 {
        if handed() > before {
            break;
        }
        advance(&mut driver);
    }
    assert!(handed() > before, "the message was handed to the agent");
    slice.answer(&card, Hold::APPROVE, None).unwrap();
    assert!(Slice::lifecycle(&*slice.domain).turn().is_none(), "its turn has not started");
    assert!(!slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].specs.due().is_empty(), "the approved change is owed");
    assert!(!write_owed(&*slice.domain).await, "nothing is written while the agent is about to work");
    assert_eq!(worktree.written().len(), written);
    driver.stop().unwrap();
}

// spec: spec-writes/writes/written-before-the-reminder [unit]
// spec: spec-writes/writes/written-before-the-reminder-2 [unit]
#[test]
fn the_approved_specs_are_written_before_the_reminder_of_the_turns_end_reaches_the_agent() {
    let (slice, worktree, mut driver, card) = presenting(false);
    slice.answer(&card, Hold::APPROVE, None).unwrap();
    ended_with_the_reminder_queued(&slice, &mut driver);
    let before = raw_prompts(&slice).len();
    for _ in 0..3 {
        driver.step(&|| false).unwrap();
    }
    assert_eq!(raw_prompts(&slice).len(), before, "the reminder waits while the approved spec is not written: {:?}", raw_prompts(&slice));
    assert!(write_due(&*slice.domain), "the spec is written with the reminder queued");
    assert_eq!(worktree.written(), vec![PARTIAL_PATH.to_owned()]);
    received(&slice, &mut driver, before, &["Your turn ended", PARTIAL_PATH, "Commit them exactly as they are"]);
    driver.stop().unwrap();
}

// spec: spec-writes/writes/failed-write-lets-messages-through [unit]
#[test]
fn a_failed_write_lets_the_reminder_through() {
    let (slice, worktree, mut driver, card) = presenting(true);
    slice.answer(&card, Hold::APPROVE, None).unwrap();
    ended_with_the_reminder_queued(&slice, &mut driver);
    let before = raw_prompts(&slice).len();
    let logged = alondra_core::clock::VirtualRuntime::new(alondra_core::clock::now_millis()).unwrap().block_on(async {
        let log = alondra_foundation::log::record_run();
        assert!(!write_due(&*slice.domain), "the write fails");
        assert!(!write_due(&*slice.domain), "and fails again");
        log.lines()
    });
    let said = format!("the approved specs of {TASK} could not be written: {FULL_DISK}");
    assert_eq!(logged.iter().filter(|line| line.contains(&said)).count(), 1, "the daemon's log says it once: {logged:?}");
    assert!(worktree.written().is_empty());
    assert!(!slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].specs.due().is_empty(), "the spec is still owed");
    received(&slice, &mut driver, before, &["Your turn ended"]);
    driver.stop().unwrap();
}

// spec: finished-checks/alondra-step/step-without-owner-wakes [unit]
#[tokio::test(flavor = "multi_thread")]
async fn a_node_whose_specs_cannot_be_written_is_woken_once_with_the_reason() {
    let (slice, worktree, mut driver, card) = deciding_a_change();
    let before = raw_prompts(&slice).len();
    worktree.fails.store(true, Ordering::Relaxed);
    slice.answer(&card, Hold::APPROVE, None).unwrap();
    let reads_step = |slice: &Slice| slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].running_reason == Some(RunningReason::AlondraStep);
    assert!(reads_step(&slice), "Alondra writes the specs");

    for _ in 0..5 {
        assert!(!write_owed(&*slice.domain).await, "the write fails");
    }

    assert!(!reads_step(&slice), "the step ended with the write that failed");
    received(&slice, &mut driver, before, &[FULL_DISK, PARTIAL_PATH]);
    assert_eq!(raw_prompts(&slice)[before..].iter().filter(|prompt| prompt.contains(FULL_DISK)).count(), 1, "it is told once: {:?}", &raw_prompts(&slice)[before..]);
    assert!(!slice.domain.state().unwrap().interactions.values().any(|card| card.recipient == Recipient::User && slice.domain.state().unwrap().open(card)), "the user has no card");
    driver.stop().unwrap();
}

/// A task whose agent rests while the user decides the change of its specs it drafted, with the
/// driver of its host, its worktree and the card of the change.
fn deciding_a_change() -> (Slice, Arc<Worktree>, Driver, String) {
    let (slice, worktree, mut driver, card) = presenting_in(false, |slice|
        alondra_engine_doubles::worktrees::testing::task_worktree(&slice._home.join("repository"), &alondra_engine_ports::worktrees::slug(TASK)));
    let path = worktree.root.to_str().unwrap().to_owned();
    slice.run(&system(), "worktree", Command::RecordTaskWorktree { task_id: TASK.into(), path, origin: WorktreeOrigin::Task, branch: None });
    slice.answer(&card, Hold::APPROVE, None).unwrap();
    ended_with_the_reminder_queued(&slice, &mut driver);
    let before = raw_prompts(&slice).len();
    assert!(write_due(&*slice.domain), "the approved spec is written");
    received(&slice, &mut driver, before, &["Commit them exactly as they are"]);
    let agent = Actor::Agent { agent_id: driver.agent().clone() };
    slice.run(&agent, "ask-change", Command::RequestSpecChange { task_id: TASK.into(), reason: "A refund also returns the shipping".into() });
    let summary = serde_json::from_value(serde_json::json!({ "headline": "Refunds return the shipping", "why": "The customer paid it too", "language": "en",
        "blocks": [{ "kind": "text", "text": "A partial refund returns 12 EUR" }] })).unwrap();
    slice.run(&agent, "draft-change", Command::ProposeAmendment { task_id: TASK.into(), amendment_id: "a1".into(),
        files: vec![SpecFile::of(PARTIAL_PATH.into(), Some(PARTIAL.replace("receives 10 EUR", "receives 12 EUR").as_str().into()))],
        check: SpecCheck { mode: SpecMode::Committed, ..Default::default() }, summary: Some(summary) });
    for _ in 0..400 {
        if Slice::lifecycle(&*slice.domain).activity() == ActivityView::Resting && Slice::lifecycle(&*slice.domain).pending_inputs().is_empty() {
            return (slice, worktree, driver, format!("{}{TASK}-a1", spec_card::AMENDMENT_PREFIX));
        }
        advance(&mut driver);
    }
    panic!("the agent never rested: {:?}", Slice::lifecycle(&*slice.domain).activity());
}

// 23 December: four tasks asked for a change of their specs and rested, and their worktrees were
// released while the user decided. The approval found no folder to write the files in, so nothing
// was written and nobody told the agents: each kept its slot for up to seven hours without a turn.
// spec: spec-writes/writes/released-folder-comes-back-first [unit]
#[tokio::test(flavor = "multi_thread")]
async fn a_change_approved_after_the_folder_was_released_is_written_and_wakes_the_agent() {
    let (slice, worktree, mut driver, card) = deciding_a_change();
    let git = slice.domain.ports().worktrees();
    alondra_engine_doubles::worktrees::checkout(&worktree.root, "refund-the-shipping");
    assert_eq!(slice.domain.engine().release_idle_worktrees(&TASK.into()).await.unwrap().0, 1);
    assert!(!worktree.root.exists(), "the folder is released while the user decides");
    let (before, written) = (raw_prompts(&slice).len(), worktree.written().len());

    slice.answer(&card, Hold::APPROVE, None).unwrap();
    assert!(write_owed(&*slice.domain).await, "the approved change is written");

    assert!(worktree.root.is_dir(), "the folder came back");
    assert_eq!(git.branch_in(&worktree.root).await.as_deref(), Some("refund-the-shipping"), "on the branch it was on");
    assert_eq!(worktree.written()[written..], [PARTIAL_PATH.to_owned()]);
    received(&slice, &mut driver, before, &[PARTIAL_PATH, "Commit them exactly as they are"]);
    driver.stop().unwrap();
}

// spec: finished-checks/alondra-step/stored-stuck-tasks-go-on [unit]
#[tokio::test(flavor = "multi_thread")]
async fn specs_approved_and_never_written_are_written_and_told_once_when_alondra_starts() {
    let (slice, worktree, mut driver, card) = deciding_a_change();
    assert_eq!(slice.domain.engine().release_idle_worktrees(&TASK.into()).await.unwrap().0, 1);
    slice.answer(&card, Hold::APPROVE, None).unwrap();
    let before = raw_prompts(&slice).len();

    slice.run(&Actor::System, "start", Command::RecoverStoppedTasks { release: "0.3.108".into() });
    assert!(write_owed(&*slice.domain).await, "the approved change is written");
    assert!(!write_owed(&*slice.domain).await, "and nothing is owed any more");

    assert!(worktree.root.is_dir(), "the folder came back");
    received(&slice, &mut driver, before, &[PARTIAL_PATH, "Commit them exactly as they are"]);
    assert!(slice.domain.state().unwrap().open_user_card(&TASK.into()).is_none());
    driver.stop().unwrap();
}

// spec: task-close/idle-worktree-release/approved-specs-keep-folder [unit]
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_approved_specs_are_about_to_be_written_in_is_not_released() {
    let (slice, worktree, mut driver, card) = deciding_a_change();
    slice.answer(&card, Hold::APPROVE, None).unwrap();
    assert_eq!(slice.domain.engine().release_idle_worktrees(&TASK.into()).await.unwrap().0, 0);
    assert!(worktree.root.is_dir());
    driver.stop().unwrap();
}
