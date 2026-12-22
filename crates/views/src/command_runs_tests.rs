//! What a task shows while Alondra runs the commands its node handed over with `run_command`.
use super::*;
use alondra_domain_model::command_runs::CommandToRun;
use alondra_domain_model::{Actor, Command};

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
