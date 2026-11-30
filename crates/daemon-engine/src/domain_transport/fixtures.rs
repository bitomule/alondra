//! The transport as the tests of the engine and of the crates above drive it. No library carries
//! it: each test crate compiles this file as a module, and gives it `crate::test_support` and
//! `crate::engine_opening`.
use alondra_engine_live::node_reports::ReportsOf as _;
use alondra_daemon_engine::domain_transport::handle;
use alondra_domain_model::*;
use alondra_engine_ports::Runtime;
use alondra_engine_ports::journal::OutboxMessage;
use alondra_foundation::locks::Poisonable as _;
use anyhow::Result;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;


pub struct Fixture(pub crate::test_support::Directory);
impl Fixture {
    pub fn new() -> Self {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir(&home).unwrap();
        Self(home)
    }
    pub fn open(&self) -> Arc<dyn Runtime> {
        self.open_domain()
    }
    pub fn open_domain(&self) -> Arc<alondra_engine_kernel::domain_runtime::DomainRuntime> {
        Arc::new(crate::engine_opening::open(&self.0).unwrap())
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The SDK execution of `task`, admitted for `agent`, launched in a remote workspace and in
/// its first turn.
pub fn admitted_sdk_execution(domain: &Arc<dyn Runtime>, task: &str, agent: &str, n: usize) {
    let state = domain.state();
    let admit = CommandEnvelope {
        protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: format!("admit-{n}").as_str().into(),
        expected_revision: state.revision, command: Command::AdmitExecution {
            provider: alondra_core::accounts::Provider::Claude, task_id: task.into(), agent_id: agent.into(),
            conversation: format!("conversation-{n}"), instance: format!("instance-{n}"), host: "fixture-service".into(),
            model: None, account: None, leaves_limit: None,
        },
    };
    let binding = alondra_provider_contract::ProviderBinding::new(format!("composite-binding-{n}"), "fixture-service".into(),
        format!("fixture-instance-{n}"), "fixture-config".into(), 1, 1,
        BTreeSet::from([alondra_provider_contract::Capability::OfferInput]), "fixture-credential-reference".into(), 1).unwrap();
    let task: TaskId = task.into();
    domain.own(alondra_store::AuthorityScope::new(state.data_epoch.clone()).unwrap(), |owner| {
        owner.stage_command(&Actor::System, &admit, alondra_engine_ports::journal::Attached::None)?;
        owner.with_lifecycle(&mut |journal| {
            let pending = journal.load(&task)?.pending_inputs()[0].clone();
            journal.give_input_text(&task, alondra_store::InputPayload::new(pending, "Work").unwrap())?;
            journal.stage_launch(&task, &alondra_provider_contract::Placement::RemoteWorkspace("sandbox/workspace".into()), &binding)?;
            let execution = journal.load(&task)?.execution().unwrap().clone();
            journal.reserve_owner(&execution, 0)?;
            Ok(())
        })
    }).unwrap();
    let state = domain.state();
    let Some(LifecycleRecord::Planned { input }) = state.lifecycle_journal.get(&task).and_then(|records| records.iter().next().cloned()) else {
        panic!("a task's journal starts planned")
    };
    command(domain, Actor::System, &format!("turn-{n}"), Command::RecordRuntimeFacts { task_id: task, generation: 1, facts: vec![
        RuntimeObservation::ResourceAvailable, RuntimeObservation::TurnStarted { turn: format!("turn-{n}").as_str().into(), input },
    ] });
}

pub fn command(domain: &Arc<dyn Runtime>, actor: Actor, id: &str, command: Command) {
    for (n, observation) in domain.state().mergeable_observations(&command).into_iter().enumerate() {
        let seen = domain.state();
        domain.execute(&Actor::System, &CommandEnvelope {
            protocol_version: PROTOCOL_VERSION, data_epoch: seen.data_epoch.clone(), command_id: format!("{id}-merge-verdict-{n}").into(),
            expected_revision: seen.revision, command: observation,
        }, None, || Ok(())).unwrap();
    }
    let state = domain.state();
    domain.execute(&actor, &CommandEnvelope {
        protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(),
        command_id: id.into(), expected_revision: state.revision, command,
    }, None, || Ok(())).unwrap();
}

pub fn free_text_question(domain: &Arc<dyn Runtime>, id: &str, actor: Actor, scope: Scope, recipient: Recipient, body: &str) {
    command(domain, actor, &format!("ask-{id}"), Command::AskQuestion {
        attachments: vec![], interaction_id: id.into(), scope, recipient,
        body: body.into(), blocking: false, options: vec![], card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Provide, "Answer the question"),
    });
}

pub fn free_text_answer(domain: &Arc<dyn Runtime>, actor: Actor, id: &str, text: &str) {
    command(domain, actor, &format!("answer-{id}"), Command::AnswerQuestion {
        attachments: vec![], interaction_id: id.into(), option_id: String::new(),
        inputs: BTreeMap::from([("text".into(), InputValue::Text(text.into()))]),
    });
}

pub fn outbox_message(domain: &Arc<dyn Runtime>, id: &str, recipient_kind: &str) -> OutboxMessage {
    domain.store().lock_or_recover("a test's fixture").pending_messages().unwrap().into_iter()
        .find(|message| message.interaction_id.as_deref() == Some(id) && message.recipient_kind == recipient_kind)
        .unwrap()
}

pub fn node_with_task(domain: &Arc<dyn Runtime>) {
    domain.reports().loaded_in("agent-a");
    command(domain, Actor::System, "register", Command::RegisterAgent {
        agent_id: "agent-a".into(), name: "Agent A".into(), at: 0
    });
    command(domain, Actor::User { user_id: "u".into() }, "request", Command::CreateRequest {
        request_id: "request".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false,
    });
    command(domain, Actor::Orchestrator { generation: 0 }, "task", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: "task".into(), request_id: "request".into(), title: "Task".into(),
        agent_id: Some("agent-a".into()), review_prs: false, dependencies: BTreeSet::new(), stack: None,
        launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
    });
}

pub fn agent_actor() -> Actor {
    Actor::Agent { agent_id: "agent-a".into() }
}

pub fn user_actor() -> Actor {
    Actor::User { user_id: "u".into() }
}

pub fn task_scope() -> Scope {
    Scope::Task { task_id: "task".into() }
}

pub fn option(id: &str) -> QuestionOption {
    QuestionOption { id: id.into(), label: id.into(), description: None }
}


pub struct Silent;
impl alondra_daemon_engine::usage_pause::Alerts for Silent {
    async fn tell(&self, _: impl Fn(bool) -> String + Send + Sync, _: bool) {}
}

pub async fn hook(domain: &Arc<dyn Runtime>, payload: Value, ack: Option<u8>) -> (Value, Result<()>) {
    let (mut client, server) = UnixStream::pair().unwrap();
    let body = serde_json::to_vec(&json!({"launched": true, "payload": payload})).unwrap();
    client.write_u32(body.len() as u32).await.unwrap();
    client.write_all(&body).await.unwrap();
    let mut bytes = vec![];
    let (result, _) = tokio::join!(handle(server, domain), async {
        client.read_to_end(&mut bytes).await.unwrap();
        if let Some(ack) = ack {
            let _ = client.write_u8(ack).await;
        }
        drop(client);
    });
    assert_eq!(u16::from_be_bytes([bytes[0], bytes[1]]), 200);
    (serde_json::from_slice(&bytes[2..]).unwrap(), result)
}

pub async fn send_hook(client: &mut UnixStream, payload: Value) {
    let body = serde_json::to_vec(&json!({"launched": true, "payload": payload})).unwrap();
    client.write_u32(body.len() as u32).await.unwrap();
    client.write_all(&body).await.unwrap();
}

pub fn working_agent(domain: &Arc<dyn Runtime>, agent: &str) {
    working_agent_without_mod(domain, agent);
    domain.reports().loaded_in(agent);
}

pub fn working_agent_without_mod(domain: &Arc<dyn Runtime>, agent: &str) {
    let user = || Actor::User { user_id: "u".into() };
    command(domain, Actor::System, &format!("register-{agent}"), Command::RegisterAgent { agent_id: agent.into(), name: agent.into(), at: 0 });
    command(domain, user(), &format!("request-{agent}"),
        Command::CreateRequest { request_id: format!("request-{agent}").into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false });
    command(domain, Actor::Orchestrator { generation: 0 }, &format!("task-{agent}"), Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: format!("task-{agent}").into(), request_id: format!("request-{agent}").into(),
        title: "Task".into(), agent_id: Some(agent.into()), review_prs: false, dependencies: BTreeSet::new(), stack: None,
        launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
    });
}

pub fn single_question(agent: &str) -> Value {
    let mut card = ask(agent);
    card["input"]["questions"].as_array_mut().unwrap().truncate(1);
    card
}

pub fn ask(agent: &str) -> Value {
    json!({"session_id": agent, "id": "toolu-ask", "kind": "question",
        "input": {"questions": [
            {"header":"Database", "question": "Which database?", "options": [{"label": "Postgres", "description": "Shared server"}, {"label": "SQLite"}]},
            {"question": "Also migrate the old rows?"}]}})
}

pub async fn reply(client: &mut UnixStream) -> Value {
    let mut bytes = vec![];
    client.read_to_end(&mut bytes).await.unwrap();
    let _ = client.write_u8(6).await;
    assert_eq!(u16::from_be_bytes([bytes[0], bytes[1]]), 200);
    serde_json::from_slice(&bytes[2..]).unwrap()
}

pub fn answer(domain: &Arc<dyn Runtime>, id: &InteractionId, option: &str, note: Option<&str>) {
    answer_with(domain, id, option, note.map(|note| BTreeMap::from([(Hold::NOTE.to_owned(), InputValue::Text(note.into()))])).unwrap_or_default());
}

pub fn answer_with(domain: &Arc<dyn Runtime>, id: &InteractionId, option: &str, inputs: BTreeMap<String, InputValue>) {
    command(domain, Actor::User { user_id: "u".into() }, &format!("answer-{id}"), Command::AnswerQuestion {
        attachments: vec![], interaction_id: id.clone(), option_id: option.into(), inputs,
    });
}

pub fn three_questions(agent: &str) -> Value {
    json!({"session_id": agent, "id": "toolu-three", "kind": "question",
        "input": {"questions": [
            {"question": "How do the devices reach the Mac?", "header": "Network", "options": [
                {"label": "LAN and Tailscale (Recommended)", "description": "Works at home and away"},
                {"label": "LAN only", "description": "Only at home"}]},
            {"question": "Which port should it listen on?", "options": [{"label": "7777"}, {"label": "8080 (Recommended)"}]},
            {"question": "Keep the old pairings?", "options": [{"label": "Keep them"}, {"label": "Pair again"}]}]}})
}
