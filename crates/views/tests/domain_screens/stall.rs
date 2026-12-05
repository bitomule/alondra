//! A task an older version closed for its node's stops still says so, with what got done.
use alondra_domain_model::*;
use std::collections::BTreeSet;
use alondra_domain_rules::Apply as _;

/// The task an older version closed for its stops says on every client that it closed without a
/// delivery, with what got done.
#[test]
fn a_task_an_older_version_closed_for_its_stops_says_so_with_its_result_on_every_client() {
    use alondra_core::text::Lang;
    use alondra_views::{Client, RenderContext, Transport, build, live::LiveSnapshot};
    let render = |s: &DomainState, client: Client, lang: Lang| {
        let index = ReadIndex::build(s);
        let live = LiveSnapshot::default();
        serde_json::to_string(&build("task:t", RenderContext { domain: s, index: &index, live: &live, client, lang,
            transport: Transport::Loopback, cursor: "test", rendered_at: "" }).unwrap()).unwrap()
    };
    let stored = |closing: StallClosing| {
        let mut s = world();
        sdk_turn(&mut s, "t", "a");
        must(&mut s, orchestrator(), Command::CancelTask { task_id: "t".into(), reason: None });
        s.tasks.get_mut(&TaskId::from("t")).unwrap().stall_closing = Some(closing);
        serde_json::from_value::<DomainState>(serde_json::to_value(&s).unwrap()).expect("the state an older version stored still reads")
    };
    let s = stored(StallClosing::Settled { result: "Half the fix is on branch fix/queue.".into() });
    let unsettled = stored(StallClosing::Unsettled);
    for client in [Client::Ios, Client::Mac, Client::Tui] {
        let en = render(&s, client, Lang::En);
        assert!(en.contains("Cancelled") && en.contains("Half the fix is on branch fix/queue."), "{client:?}: {en}");
        let es = render(&s, client, Lang::Es);
        assert!(es.contains("Cancelada") && es.contains("Half the fix is on branch fix/queue."), "{client:?}: {es}");
        let es = render(&unsettled, client, Lang::Es);
        assert!(es.contains("Cancelada") && es.contains("El encargo quedó sin atender"), "{client:?}: {es}");
    }
}

fn orchestrator() -> Actor {
    Actor::Orchestrator { generation: 0 }
}

pub(super) fn user() -> Actor {
    Actor::User { user_id: "u".into() }
}

pub(super) fn node(id: &str) -> Actor {
    Actor::Agent { agent_id: id.into() }
}

pub(super) fn exec(s: &mut DomainState, actor: Actor, command: Command) -> Result<CommandOutcome, DomainError> {
    s.seed_mergeable_for_presented(&command);
    s.execute(&actor, &CommandEnvelope {
        protocol_version: PROTOCOL_VERSION, data_epoch: s.data_epoch.clone(), command_id: format!("c-{}", s.revision).into(),
        expected_revision: s.revision, command,
    })
}

pub(super) fn must(s: &mut DomainState, actor: Actor, command: Command) -> CommandOutcome {
    let shown = format!("{command:?}");
    match exec(s, actor, command) {
        Ok(outcome) => outcome,
        Err(error) => panic!("{shown} was refused: {error}"),
    }
}

pub(super) fn task(s: &mut DomainState, id: &str, agent: Option<&str>) {
    must(s, orchestrator(), Command::CreateTask { priority: Default::default(),
        task_id: id.into(), request_id: "r".into(), title: format!("Task {id}"), agent_id: agent.map(Into::into), review_prs: false,
        dependencies: BTreeSet::new(), stack: None, launch: Some(LaunchPlan::new("node", "/tmp")), plan_items: None, continues: None,
    });
}

pub(super) fn world() -> DomainState {
    let mut s = DomainState::new("epoch");
    for agent in ["a", "b"] {
        must(&mut s, Actor::System, Command::RegisterAgent { agent_id: agent.into(), name: agent.into(), at: 0 });
    }
    must(&mut s, user(), Command::CreateRequest {
        request_id: "r".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false,
    });
    must(&mut s, orchestrator(), Command::TitleRequest { request_id: "r".into(), title: "Work".into() });
    s
}

/// An SDK task whose observed turn started: admitted, resource available, the planned input taken.
pub(super) fn sdk_turn(s: &mut DomainState, id: &str, node: &str) -> String {
    sdk_turn_named(s, id, node, "turn-1")
}

fn sdk_turn_named(s: &mut DomainState, id: &str, node: &str, turn: &str) -> String {
    sdk_turn_on(s, id, node, turn, None)
}

/// An SDK task whose observed turn started on `account`.
fn sdk_turn_on(s: &mut DomainState, id: &str, node: &str, turn: &str, account: Option<&str>) -> String {
    sdk_turn_on_provider(s,alondra_core::accounts::Provider::Claude,id,node,turn,account)
}

fn sdk_turn_on_provider(s: &mut DomainState, provider: alondra_core::accounts::Provider, id: &str, node: &str, turn: &str, account: Option<&str>) -> String {
    task(s, id, None);
    must(s, Actor::System, Command::AdmitExecution { provider,
        task_id: id.into(), agent_id: node.into(), conversation: format!("conversation-{id}"), instance: format!("instance-{id}"), host: "sdk-host".into(), model: None,
        account: account.map(|account| alondra_core::accounts::AccountId::parse(account).unwrap()), leaves_limit: None,
    });
    let LifecycleRecord::Planned { input } = s.lifecycle_journal[&TaskId::from(id)][0].clone() else { panic!("planned first") };
    must(s, Actor::System, Command::RecordRuntimeFacts { task_id: id.into(), generation: 1, facts: vec![
        RuntimeObservation::ResourceAvailable,
        RuntimeObservation::TurnStarted { turn: turn.into(), input },
    ] });
    format!("{TURN_ENDED_PREFIX}{id}-1-{turn}")
}

pub(super) fn last(s: &DomainState, task: &str) -> LifecycleRecord {
    s.lifecycle_journal[&TaskId::from(task)].last().unwrap().clone()
}
