//! What a task shows while Alondra runs the commands its node handed over with `run_command`.
use super::*;
use alondra_domain_model::command_runs::CommandToRun;
use alondra_domain_model::{Actor, Command, FreshSessionCause, HostEnd, HostOutcome};

pub(super) const TEST: &str = "bazelisk test //crates/core:core_test";
pub(super) const STARTED_MS: i64 = 1_765_000_000_000;

/// Task "t" of node "a", whose turn handed Alondra one command, which started, and ended.
pub(super) fn running_a_command() -> DomainState {
    let mut state = DomainState::new("test-epoch");
    for (actor, command) in [
        (Actor::System, Command::RegisterAgent { agent_id: "a".into(), name: "Node A".into(), at: 0 }),
        (Actor::User { user_id: "u".into() }, Command::CreateRequest { request_id: "r".into(), body: "Fix it".into(), auto_merge: false, maintenance: false, message: false }),
        (Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: "t".into(), request_id: "r".into(),
            title: "Fix it".into(), agent_id: None, review_prs: false, dependencies: BTreeSet::new(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")) }),
    ] {
        execute(&mut state, actor, command);
    }
    admit_sdk(&mut state, "t", "a");
    execute(&mut state, Actor::Agent { agent_id: "a".into() }, Command::RunCommands { task_id: "t".into(), interaction_id: "t-run-1".into(),
        commands: vec![CommandToRun { arguments: TEST.split(' ').map(str::to_owned).collect(), time_limit_minutes: None }] });
    execute(&mut state, Actor::System, Command::RecordCommandStarted { task_id: "t".into(), run: "t-run-1".into(), index: 0, boot: "boot-1".into(), at_ms: STARTED_MS });
    sdk_turn_ends(&mut state, "t");
    state
}

// spec: command-runs/run-and-wake/waiting-is-not-an-empty-turn [unit]
#[test]
fn a_task_whose_turn_ended_with_a_command_running_is_working_and_shows_the_command_and_when_it_started() {
    let state = running_a_command();
    for client in [Client::Ios, Client::Mac, Client::Tui] {
        let (block, _) = active_row(&state, &LiveSnapshot::default(), client, Lang::En, "t");
        assert_eq!(block, "block:working", "{client:?} lists it with the tasks that work");
    }
    let at = alondra_foundation::log::local_iso(STARTED_MS / 1000, 0)[11..16].to_owned();

    for (lang, shown) in [
        (Lang::En, format!("Running 1 command · `{TEST}` · since {at}")),
        (Lang::Es, format!("Ejecuta 1 comando · `{TEST}` · desde las {at}")),
    ] {
        for client in [Client::Ios, Client::Mac, Client::Tui] {
            let detail = serde_json::to_string(&render(&state, &LiveSnapshot::default(), client, lang, "task:t", "")).unwrap();
            assert!(detail.contains(&shown), "{client:?} shows «{shown}»: {detail}");
        }
    }
}

/// The line `client` shows for task `id` in the list, and the block it sits in.
fn listed(state: &DomainState, client: Client, lang: Lang, id: &str) -> (String, String) {
    let (block, row) = active_row(state, &LiveSnapshot::default(), client, lang, id);
    let line = match client {
        Client::Ios => active_rows(state, &LiveSnapshot::default(), client, lang).into_iter()
            .find(|(_, child)| child.id == "activity").map(|(_, child)| child.title),
        _ => row.subtitle,
    };
    (block, line.unwrap_or_default())
}

// spec: task-flow/slot/commands-are-working [unit]
#[test]
fn a_task_whose_command_runs_while_its_node_rests_is_working_everywhere_and_counted_once() {
    let state = running_a_command();
    let at = alondra_foundation::log::local_iso(STARTED_MS / 1000, 0)[11..16].to_owned();
    let running = format!("ejecutando `{TEST}` · desde las {at}");
    for client in [Client::Ios, Client::Mac, Client::Tui] {
        let (block, line) = listed(&state, client, Lang::Es, "t");
        assert_eq!(block, "block:working", "{client:?} lists it among the tasks that work");
        assert!(line.contains(&running), "{client:?} says what it runs: {line}");
        let detail = serde_json::to_string(&render(&state, &LiveSnapshot::default(), client, Lang::Es, "task:t", "")).unwrap();
        assert!(detail.contains(&format!("Ejecuta 1 comando · `{TEST}` · desde las {at}")), "{client:?} detail: {detail}");
    }
    let read = alondra_domain_model::ReadSnapshot::build(std::sync::Arc::new(state.clone()));
    assert_eq!(read.index().slots().len(), 1, "the gate counts it as one working task");
    let header = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::Es, "home", "").status.summary;
    assert!(header.ends_with("1 tarea trabajando"), "the header counts the same: {header}");
}

// spec: task-flow/slot/commands-are-working [unit]
#[test]
fn a_task_that_cannot_start_says_what_it_runs_while_its_command_runs() {
    let mut state = running_a_command();
    let generation = state.lifecycle_of(&"t".into()).unwrap().generation();
    let end = HostEnd { outcome: HostOutcome::EndedWithoutResult, error: "it said nothing".into(), session: None, release: "1.0.0".into(), counted_before: false };
    for host in 1..=6 {
        execute(&mut state, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation, resumes: true, ended_work: vec![], by_alondra: false, end: Some(end.clone()) });
        if host == 3 {
            execute(&mut state, Actor::System, Command::RecordFreshSession { task_id: "t".into(), cause: FreshSessionCause::ResumedSessionNeverStarted });
        }
    }
    assert!(state.cannot_start(&"t".into()));
    for client in [Client::Ios, Client::Mac, Client::Tui] {
        let (block, line) = listed(&state, client, Lang::Es, "t");
        assert_eq!(block, "block:working", "{client:?} lists it among the tasks that work");
        assert!(line.contains(&format!("ejecutando `{TEST}`")), "{client:?} says what it runs: {line}");
    }
}

// spec: task-flow/slot/commands-while-waiting-for-a-task [unit]
#[test]
fn a_task_that_waits_for_another_while_its_command_runs_is_working_until_the_command_ends() {
    let mut state = DomainState::new("test-epoch");
    for (actor, command) in [
        (Actor::System, Command::RegisterAgent { agent_id: "a".into(), name: "Node A".into(), at: 0 }),
        (Actor::User { user_id: "u".into() }, Command::CreateRequest { request_id: "r".into(), body: "Fix it".into(), auto_merge: false, maintenance: false, message: false }),
        (Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: "t".into(), request_id: "r".into(),
            title: "Fix it".into(), agent_id: None, review_prs: false, dependencies: BTreeSet::new(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")) }),
        (Actor::Orchestrator { generation: 0 }, Command::TitleRequest { request_id: "r".into(), title: "Fix it".into() }),
        (Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: "t-b".into(), request_id: "r".into(),
            title: "Other".into(), agent_id: None, review_prs: false, dependencies: BTreeSet::new(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("other", "/tmp")) }),
    ] {
        execute(&mut state, actor, command);
    }
    admit_sdk(&mut state, "t", "a");
    let node = Actor::Agent { agent_id: "a".into() };
    execute(&mut state, node.clone(), Command::RunCommands { task_id: "t".into(), interaction_id: "t-run-1".into(),
        commands: vec![CommandToRun { arguments: TEST.split(' ').map(str::to_owned).collect(), time_limit_minutes: None }] });
    execute(&mut state, Actor::System, Command::RecordCommandStarted { task_id: "t".into(), run: "t-run-1".into(), index: 0, boot: "boot-1".into(), at_ms: STARTED_MS });
    execute(&mut state, node, Command::WaitForTasks { task_id: "t".into(), tasks: [alondra_domain_model::TaskId::from("t-b")].into() });
    sdk_turn_ends(&mut state, "t");

    for client in [Client::Ios, Client::Mac, Client::Tui] {
        let (block, line) = listed(&state, client, Lang::Es, "t");
        assert_eq!(block, "block:working", "{client:?} lists it among the tasks that work");
        assert!(line.contains(&format!("ejecutando `{TEST}`")), "{client:?} says what it runs: {line}");
    }

    execute(&mut state, Actor::System, Command::RecordCommandEnded { task_id: "t".into(), run: "t-run-1".into(), index: 0,
        end: alondra_domain_model::command_runs::CommandEnd::Exited { code: 0, millis: 1_000, tail: "ok".into(), output: "ok".into() } });
    let outcome = alondra_domain_model::command_runs::outcome_message(&state.tasks[&"t".into()].command_runs);
    sdk_told(&mut state, "t", outcome);
    sdk_turn_ends(&mut state, "t");

    let task = &state.tasks[&"t".into()];
    assert_eq!(task.running_reason, Some(alondra_domain_model::RunningReason::Tasks), "it reads that it waits for t-b");
    assert!(!task.queued(), "it is not in the queue: {:?}", task.slot);
}
