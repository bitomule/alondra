use crate::*;
use std::collections::{BTreeMap, BTreeSet};

fn moved_task() -> Task {
    Task {
        id: "moved".into(), request_id: "request".into(), agent_id: None, title: "Moved task".into(), state: TaskState::NotStarted,
        revision: 0, started: false, review_prs: false, created_revision: 0, pending_user_inputs: Default::default(), final_presentation: None, pr_id: None, later_prs: vec![], opened_prs: Default::default(), dependencies: BTreeSet::new(), stack: None,
        documents: BTreeMap::new(), archived: false, model: None, ended_task_waits: Default::default(), command_runs: Default::default(), github_wait: None, delivered_dependencies: Default::default(), blocks: Default::default(),
        verdict: None, review_rounds: 0, wrap_up: WrapUp::default(), priority: Default::default(), paused_in_queue: None, running_reason: None, turn_held: None, slot_since: None, slot: Default::default(), host_failures: Default::default(), node_tools: None, ending: None, stalls: 0, stall_closing: None, open_pr: None, released: None, stages: Default::default(), specs: Default::default(), validation: Default::default(), continues: None, worktrees: Default::default(), provider: Default::default(), selection: None, pending_selection: None, move_refused: None, account: None, allowed: Default::default(), project: None, fresh_session: None, native_retries: None, cancelled_new_session: None, action_runs: Default::default(),
    }
}

fn state() -> DomainState {
    let mut state = DomainState::new("moved-task-start");
    let task = moved_task();
    state.tasks.insert(task.id.clone(), task);
    state
}

fn facts(start: Start) -> BTreeMap<TaskId, StartFacts> {
    BTreeMap::from([("moved".into(), StartFacts { planned: true, start, node: NodeFact::Gone, ..Default::default() })])
}

// spec: problem-cards/moved-task-start/moved-task-waits-for-a-slot-without-a-card
// spec: problem-cards/moved-task-start/moved-task-start-survives-a-restart
#[test]
fn a_task_whose_move_owes_its_start_waits_for_the_gate_without_a_card() {
    let state = state();
    let facts = facts(Start::Moving);
    assert!(state.react(&facts).is_empty(), "no card while the move starts it");
    assert_eq!(state.holder(&state.tasks[&TaskId::from("moved")], &facts[&TaskId::from("moved")]), Ok(Holder::Gate(GateCause::Room)));
}

// spec: problem-cards/moved-task-start/moved-task-waits-for-a-slot-without-a-card
#[test]
fn the_same_task_read_as_launched_without_its_move_gets_the_relaunch_card() {
    let state = state();
    assert_eq!(state.react(&facts(Start::Launched)), vec![Reaction::Ask("moved".into(), StartProblem::NodeClosed)]);
}
