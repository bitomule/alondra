//! The spec writer on a slice of the daemon with a fake Claude: the plan of a task without stages
//! is approved while its turn runs, and the approved spec reaches the worktree between turns,
//! before the reminder that the turn ended reaches the agent.
use super::*;
use crate::sdk_owner::fixtures::*;
use crate::sdk_owner::Driver;
use alondra_engine_ports::spec_worktrees::{SpecSource, SpecWorktrees};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

const PARTIAL_PATH: &str = "specs/billing/partial.feature";
const PARTIAL: &str = "@spec:billing.partial\nFeature: Partial refunds\n  Part of an order comes back.\n\n  @id:part\n  Scenario: Part of an order\n    Given a paid order of 30 EUR\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n";
const FULL_DISK: &str = "No space left on device";

/// The task's worktree as the spec writer sees it: what it was asked to write, and how many
/// prompts the agent had got when it was.
struct Worktree {
    root: PathBuf,
    fails: bool,
    writes: Mutex<Vec<FileBytes>>,
}

impl SpecWorktrees for Worktree {
    fn own(&self, _: &DomainState, _: &TaskId) -> Option<PathBuf> {
        Some(self.root.clone())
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
        if self.fails {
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
    let slice = Slice::new();
    let worktree = Arc::new(Worktree { root: slice.worktree.clone(), fails, writes: Mutex::default() });
    slice.domain.ports().provide::<dyn SpecWorktrees>(worktree.clone());
    slice.run(&system(), "stages", Command::RecordTaskStages { task_id: TASK.into(), staged: false, reason: "Simple work".into(), selections: BTreeMap::new() });
    let mut driver = slice.launch_with("decide:plan");
    let files = vec![SpecFile::of(PARTIAL_PATH.into(), Some(PARTIAL.into()))];
    slice.run(&Actor::Agent { agent_id: driver.agent().clone() }, "specs", Command::ProposeSpecs { task_id: TASK.into(), level: SpecLevel::Light, files,
        check: SpecCheck { mode: SpecMode::Committed, ..Default::default() } });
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

// spec: spec-writes/writes/written-before-the-reminder [unit] spec-writes/writes/written-before-the-reminder-2 [unit]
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
    assert!(!write_due(&*slice.domain), "the write fails");
    assert!(worktree.written().is_empty());
    assert!(!slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].specs.due().is_empty(), "the spec is still owed");
    received(&slice, &mut driver, before, &["Your turn ended"]);
    let error = StoreError::Domain(DomainError::new("specs_unwritten", FULL_DISK));
    assert_eq!(failure_line(&TASK.into(), &error), format!("the approved specs of {TASK} could not be written: {FULL_DISK}"));
    driver.stop().unwrap();
}

const BOUNDARY: &str = include_str!("../../../specs/spec-writes/boundary.toml");

// spec: spec-writes/boundary/depends-only-on-task-flow [unit]
#[test]
fn the_only_component_the_spec_writer_depends_on_is_the_task_flow() {
    let listed: Vec<&str> = BOUNDARY.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, ["[\"task-flow\"]"]);
}
