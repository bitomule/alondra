use crate::domain_runtime::DomainRuntime;
use crate::live::LiveOf as _;
use super::*;
use alondra_domain_model::{Actor, Command, CommandEnvelope, QuestionOption, Scope, TaskId, PROTOCOL_VERSION};
use std::collections::BTreeSet;
use std::path::PathBuf;
use alondra_domain_rules::Apply as _;

struct Fixture(crate::test_support::Directory, DomainRuntime);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(domain: &DomainRuntime, actor: Actor, command: Command) {
    let state = domain.state().unwrap();
    domain.execute(&actor, &CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(),
        command_id: format!("c-{}", state.revision).into(), expected_revision: state.revision, command }, None, || Ok(())).unwrap();
}

fn user() -> Actor {
    Actor::User { user_id: "u".into() }
}

fn agent_a() -> Actor {
    Actor::Agent { agent_id: "agent-a".into() }
}

fn ask(domain: &DomainRuntime, id: &str, recipient: Recipient, scope: Scope, actor: Actor) {
    run(domain, actor, Command::AskQuestion { attachments: vec![], interaction_id: id.into(), scope, recipient,
        body: format!("Question {id}\nwith detail"), blocking: false,
        options: vec![QuestionOption { id: "yes".into(), label: "Yes".into(), description: None }], card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Provide, "Answer the question") });
}

/// Agent A runs Task t1 in App; t2 builds on t1 and nobody has it yet.
fn world() -> Fixture {
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    let domain = crate::wiring::open(&home).unwrap();
    for (id, name) in [("agent-a", "Instance A"), ("agent-b", "Instance B")] {
        run(&domain, Actor::System, Command::RegisterAgent { agent_id: id.into(), name: name.into(), at: 0 });
    }
    run(&domain, user(), Command::CreateRequest { request_id: "r".into(), body: "Make the editor readable".into(), auto_merge: false, maintenance: false, message: false });
    run(&domain, user(), Command::TitleRequest { request_id: "r".into(), title: "Readable editor".into() });
    let task = |id: &str, agent: Option<&str>, deps: &[&str]| Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: id.into(), request_id: "r".into(),
        title: format!("Title {id}"), agent_id: agent.map(Into::into), review_prs: false,
        dependencies: deps.iter().map(|d| TaskId::from(*d)).collect::<BTreeSet<_>>(), stack: None,
        launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")), };
    run(&domain, Actor::Orchestrator { generation: 0 }, task("t1", Some("agent-a"), &[]));
    run(&domain, Actor::Orchestrator { generation: 0 }, task("t2", None, &["t1"]));
    domain.live().observe(&json!({"session_id": "agent-a", "hook_event_name": "UserPromptSubmit", "cwd": "/Users/me/Projects/App", "prompt": "go"}));
    domain.report(serde_json::from_value(json!({"session_id": "agent-a", "event": "model", "model": "claude-sonnet-5-5"})).unwrap(), 1);
    domain.live().observe(&json!({"session_id": "stranger", "hook_event_name": "UserPromptSubmit", "cwd": "/Users/me/Projects/App", "prompt": "go"}));
    Fixture(home, domain)
}

#[test]
fn queued_tasks_keep_the_repository_from_their_launch_plan() {
    let f = world();
    let mut state = (*f.1.state().unwrap()).clone();
    state.tasks.get_mut(&TaskId::from("t2")).unwrap().project = Some("sample".into());
    let rows = tasks(&state);
    let queued = rows.iter().find(|t| t["id"] == "t2").unwrap();
    assert!(queued["assignee"].is_null());
    assert_eq!(queued["repo"], "sample");
}

#[test]
fn tasks_in_progress_lists_live_agents_what_waits_on_someone_and_the_requests() {
    let f = world();
    let task_scope = Scope::Task { task_id: "t1".into() };
    ask(&f.1, "q-open", Recipient::User, task_scope.clone(), agent_a());
    ask(&f.1, "q-gone", Recipient::User, task_scope.clone(), agent_a());
    run(&f.1, agent_a(), Command::Withdraw { interaction_id: "q-gone".into() });
    ask(&f.1, "q-orch", Recipient::Orchestrator, task_scope.clone(), agent_a());
    run(&f.1, Actor::System, Command::PublishInformation { attachments: vec![], interaction_id: "info".into(), scope: task_scope,
        recipient: Recipient::User, body: "Found the colour table".into(), card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Know, "Read the update") });
    let answer = tasks_in_progress(&f.1, json!({"cpus": 10}), json!(null)).unwrap();
    let nodes = answer["nodes"].as_array().unwrap();
    assert_eq!(nodes.len(), 1, "only sessions the domain knows as Agents: {nodes:?}");
    assert_eq!((nodes[0]["name"].as_str(), nodes[0]["project"].as_str()), (Some("Instance A"), Some("App")));
    assert_eq!(nodes[0]["model"], "claude-sonnet-5-5");
    let open: Vec<&str> = answer["open_questions"].as_array().unwrap().iter().map(|q| q["id"].as_str().unwrap()).collect();
    assert_eq!(open, ["q-open", "q-orch"], "a withdrawn question waits on nobody");
    assert_eq!(answer["open_questions"][1]["to_orchestrator"], true);
    assert_eq!(answer["open_questions"][0]["title"], "Answer the question", "the title of the card, not the first line of the body");
    let report = &answer["reports"][0];
    assert_eq!((report["id"].as_str(), report["read"].as_bool(), report["node_name"].as_str()), (Some("info"), Some(false), Some("Alondra")));
    assert_eq!(answer["orchestrator_messages"].as_array().unwrap().len(), 2, "the new request and the question for the orchestrator are on their way");
    assert_eq!(answer["requests"][0]["state"], "working");
    let t2 = answer["tasks"].as_array().unwrap().iter().find(|t| t["id"] == "t2").unwrap();
    assert_eq!((t2["depends_on"].clone(), t2["assignee"].clone()), (json!(["t1"]), Value::Null));
    assert_eq!(answer["machine"]["cpus"], 10);
}

/// A screenshot attached to a Request reaches the orchestrator in what it reads: its name and the
/// path it opens it at, not only the text.
#[test]
fn an_open_request_lists_its_attached_files_with_the_path_to_read_them_at() {
    let f = world();
    let state = f.1.state().unwrap();
    let file = alondra_domain_model::AttachmentRef { id: "att-1".into(), name: "shot.png".into(), content_digest: "d".repeat(64),
        content_reference: "files/uploads/att-1/shot.png".into(), bytes: 3 };
    let launch = crate::domain_store::RequestLaunch {
        project: None,
        options: alondra_core::options::OptionsFile::default().resolve(None, &Default::default()).unwrap(),
        issue: None, issue_text: None, attachments: vec![file],
    };
    f.1.execute_with(&user(), &CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(),
        command_id: "request-with-file".into(), expected_revision: state.revision,
        command: Command::CreateRequest { request_id: "with-file".into(), body: "What is this error?".into(), auto_merge: false, maintenance: false, message: false } },
        None, Some(&launch), || Ok(())).unwrap();
    let answer = tasks_in_progress(&f.1, json!({}), json!(null)).unwrap();
    let requests = answer["requests"].as_array().unwrap();
    let with_file = requests.iter().find(|r| r["id"] == "with-file").unwrap();
    assert_eq!(with_file["attachments"], json!([{"name": "shot.png", "path": f.0.join("files/uploads/att-1/shot.png").display().to_string()}]));
    assert!(requests.iter().find(|r| r["id"] == "r").unwrap().get("attachments").is_none(), "a request without files lists none");
}

/// A plan whose body opens with a heading of its own is still listed under the title of its card.
#[test]
fn a_held_plan_and_a_notice_are_listed_under_the_title_of_their_card_not_the_first_line_of_their_body() {
    let f = world();
    let task_scope = Scope::Task { task_id: "t1".into() };
    let plan_body = "## Qué propongo\n\n- [ ] Fix the editor";
    run(&f.1, Actor::System, Command::HoldHook {
        interaction_id: "plan-call".into(), task_id: "t1".into(), agent_id: "agent-a".into(), hold: alondra_domain_model::Hold::Plan,
        body: plan_body.into(), options: alondra_domain_model::Hold::Plan.options(),
        card: alondra_domain_model::CardSpec::new(alondra_domain_model::CardKind::Review, "Title t1")
            .content(alondra_domain_model::ContentKind::Plan, plan_body),
    });
    run(&f.1, Actor::System, Command::PublishInformation { attachments: vec![], interaction_id: "info".into(), scope: task_scope,
        recipient: Recipient::User, body: "## Qué encontré\n\nThe colour table".into(),
        card: alondra_domain_model::CardSpec::new(alondra_domain_model::CardKind::Know, "Colour table found") });
    let answer = tasks_in_progress(&f.1, json!({}), json!(null)).unwrap();
    let plan = answer["open_questions"].as_array().unwrap().iter().find(|q| q["id"] == "plan-call").expect("the plan waits on the user");
    assert_eq!(plan["title"], "Title t1");
    assert_eq!(plan["detail"], plan_body, "the detail keeps the whole body");
    let notice = answer["reports"].as_array().unwrap().iter().find(|r| r["id"] == "info").unwrap();
    assert_eq!(notice["title"], "Colour table found");
}

/// A card stored before cards had a title has only its body to name it.
#[test]
fn a_card_stored_without_a_title_is_listed_under_the_first_line_of_its_body() {
    let f = world();
    let mut state = (*f.1.state().unwrap()).clone();
    ask(&f.1, "q-old", Recipient::User, Scope::Task { task_id: "t1".into() }, agent_a());
    state = (*f.1.state().unwrap()).clone();
    let mut old = state.interactions[&"q-old".into()].clone();
    old.card.title = None;
    assert_eq!(question(&old, &state).unwrap()["title"], "Question q-old");
}

#[test]
fn tasks_in_progress_shows_the_orchestrator_the_relations_the_verdict_and_the_rounds_of_each_task() {
    let f = world();
    run(&f.1, Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: "t3".into(), request_id: "r".into(), title: "Review".into(), agent_id: Some("agent-b".into()),
        review_prs: false, dependencies: BTreeSet::new(), stack: None,
        launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")), });
    run(&f.1, user(), Command::SetRelations {
        task_id: "t3".into(), delivered_dependencies: BTreeSet::from(["t1".into()]), blocks: BTreeSet::from(["t1".into()]),
    });
    let answer = tasks_in_progress(&f.1, json!({}), json!(null)).unwrap();
    let find = |id: &str| answer["tasks"].as_array().unwrap().iter().find(|t| t["id"] == id).unwrap().clone();
    let (reviewer, reviewed) = (find("t3"), find("t1"));
    assert_eq!((reviewer["delivered_dependencies"].clone(), reviewer["blocks"].clone()), (json!(["t1"]), json!(["t1"])));
    assert_eq!((reviewed["blocked_by"].clone(), reviewed["review_rounds"].clone(), reviewed["verdict"].clone()), (json!(["t3"]), json!(0), Value::Null));
}

#[test]
fn a_node_is_found_by_name_or_id_with_its_questions_results_and_undelivered_messages() {
    let f = world();
    ask(&f.1, "q", Recipient::User, Scope::Task { task_id: "t1".into() }, agent_a());
    run(&f.1, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: "q".into(), option_id: "yes".into(), inputs: Default::default() });
    let by_name = node(&f.1, "Instance A").unwrap();
    assert_eq!(by_name, node(&f.1, "agent-a").unwrap());
    assert_eq!(by_name["node"]["name"], "Instance A");
    assert_eq!(by_name["node"]["model"], "claude-sonnet-5-5");
    assert_eq!(by_name["questions"][0]["status"], "answered");
    assert_eq!(by_name["messages"].as_array().unwrap().len(), 1, "the answer waits for its next turn");
    let offline = node(&f.1, "Instance B").unwrap();
    assert_eq!((offline["node"]["alive"].as_bool(), offline["node"]["name"].as_str()), (Some(false), Some("Instance B")));
    assert_eq!(node(&f.1, "nobody").unwrap_err().code, "not_found");
}

fn apply(state: &mut DomainState, actor: Actor, command: Command) {
    let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(),
        command_id: format!("c-{}", state.revision).into(), expected_revision: state.revision, command };
    state.execute(&actor, &envelope).unwrap();
}

/// 22 October: “simpool: un simulador reutilizado no arrastra el estado del teclado” asked the user
/// and ended its turn, and the tasks_in_progress answer the orchestrator and Claude read listed a
/// stop card as an open question, “…” stopped without del…. The turn waits on the question and
/// creates no card; once nothing explains the stop and the woken node stops again, its case for
/// the orchestrator is listed, and no card asks the user.
#[test]
fn tasks_in_progress_lists_no_turn_ended_card_while_the_node_waits_and_lists_its_case_once_nothing_explains_the_stop() {
    use alondra_domain_model::{LifecycleRecord, RuntimeObservation, TURN_ENDED_PREFIX, stalled_card_id};
    let mut state = DomainState::new("epoch");
    apply(&mut state, Actor::System, Command::RegisterAgent { agent_id: "agent-b".into(), name: "Instance B".into(), at: 0 });
    apply(&mut state, user(), Command::CreateRequest { request_id: "r".into(), body: "Keyboard".into(), auto_merge: false, maintenance: false, message: false });
    apply(&mut state, Actor::Orchestrator { generation: 0 }, Command::TitleRequest { request_id: "r".into(), title: "Keyboard".into() });
    apply(&mut state, Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: "t3".into(), request_id: "r".into(), title: "Keyboard".into(),
        agent_id: None, review_prs: false, dependencies: BTreeSet::new(), stack: None, launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")) });
    apply(&mut state, Actor::System, Command::AdmitExecution { provider: alondra_core::accounts::Provider::Claude, task_id: "t3".into(), agent_id: "agent-b".into(), conversation: "conversation-t3".into(),
        instance: "instance-t3".into(), host: "sdk-host".into(), model: None, account: None, leaves_limit: None });
    let LifecycleRecord::Planned { input } = state.lifecycle_journal[&TaskId::from("t3")][0].clone() else { panic!("planned first") };
    apply(&mut state, Actor::System, Command::RecordRuntimeFacts { task_id: "t3".into(), generation: 1, facts: vec![
        RuntimeObservation::ResourceAvailable, RuntimeObservation::TurnStarted { turn: "turn-1".into(), input },
    ] });
    apply(&mut state, Actor::Agent { agent_id: "agent-b".into() }, Command::AskQuestion { attachments: vec![], interaction_id: "q-keyboard".into(),
        scope: Scope::Task { task_id: "t3".into() }, recipient: Recipient::User, body: "Close without changes in simpool?".into(), blocking: true,
        options: vec![QuestionOption { id: "close".into(), label: "Close".into(), description: None },
            QuestionOption { id: "reset".into(), label: "Reset the keyboard".into(), description: None }],
        card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Decide, "Choose what simpool does with the keyboard") });
    apply(&mut state, Actor::System, Command::RecordTurnBoundary { task_id: "t3".into(), generation: 1, turn: "turn-1".into(), failure: None, failed: None });
    assert!(!state.interactions.contains_key(&format!("{TURN_ENDED_PREFIX}t3-1-turn-1").as_str().into()), "the turn waits on the question: no card says it stopped");
    let open = |state: &DomainState| -> Vec<String> { open_questions(state).iter().map(|q| q["id"].as_str().unwrap().to_owned()).collect() };
    assert_eq!(open(&state), ["q-keyboard"], "the node waits on the user's answer, not on a stop");

    apply(&mut state, Actor::Agent { agent_id: "agent-b".into() }, Command::Withdraw { interaction_id: "q-keyboard".into() });
    assert!(open(&state).is_empty(), "with nothing to wait for, Alondra wakes the node first: {:?}", open(&state));
    let Some(LifecycleRecord::AwaitEnded { wake: Some(mut wake), .. }) = state.lifecycle_journal[&TaskId::from("t3")].last().cloned() else { panic!("woken") };
    for n in 2..=alondra_domain::EMPTY_TURN_WAKES {
        let turn = format!("turn-woken-{n}");
        apply(&mut state, Actor::System, Command::RecordRuntimeFacts { task_id: "t3".into(), generation: 1, facts: vec![
            RuntimeObservation::TurnStarted { turn: turn.clone(), input: wake },
        ] });
        apply(&mut state, Actor::System, Command::RecordTurnBoundary { task_id: "t3".into(), generation: 1, turn, failure: None, failed: None });
        assert!(open(&state).is_empty(), "wake {n} in a row asks nobody");
        let Some(LifecycleRecord::TurnEnded { wake: Some(next), .. }) = state.lifecycle_journal[&TaskId::from("t3")].last().cloned() else { panic!("woken again") };
        wake = next;
    }
    apply(&mut state, Actor::System, Command::RecordRuntimeFacts { task_id: "t3".into(), generation: 1, facts: vec![
        RuntimeObservation::TurnStarted { turn: "turn-2".into(), input: wake },
    ] });
    apply(&mut state, Actor::System, Command::RecordTurnBoundary { task_id: "t3".into(), generation: 1, turn: "turn-2".into(), failure: None, failed: None });
    assert_eq!(open(&state), [stalled_card_id(&"t3".into(), 1, "turn-2").0], "the next empty turn is the orchestrator's case");
    assert!(!state.interactions.contains_key(&format!("{TURN_ENDED_PREFIX}t3-1-turn-2").as_str().into()), "no card asks the user");
}

/// A node of the Agent SDK is what its task's lifecycle says: alive while its session runs, at work
/// in its turn, and waiting on the user once they pause it. Its phase never moved, so it read
/// `starting` and, as soon as a card opened, `waiting_user`.
#[test]
fn the_orchestrator_reads_a_node_of_the_agent_sdk_from_its_task_s_lifecycle() {
    use alondra_domain_model::{LifecycleRecord, NodeEvent, Pause, PauseCleanup, PauseReason, RuntimeObservation};
    let mut state = DomainState::new("epoch");
    apply(&mut state, Actor::System, Command::RegisterAgent { agent_id: "agent-s".into(), name: "Instance S".into(), at: 0 });
    apply(&mut state, user(), Command::CreateRequest { request_id: "r".into(), body: "Notes".into(), auto_merge: false, maintenance: false, message: false });
    apply(&mut state, Actor::Orchestrator { generation: 0 }, Command::TitleRequest { request_id: "r".into(), title: "Notes".into() });
    apply(&mut state, Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: "t4".into(), request_id: "r".into(), title: "Notes".into(),
        agent_id: None, review_prs: false, dependencies: BTreeSet::new(), stack: None, launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")) });
    apply(&mut state, Actor::System, Command::AdmitExecution { provider: alondra_core::accounts::Provider::Claude, task_id: "t4".into(), agent_id: "agent-s".into(), conversation: "conversation-t4".into(),
        instance: "instance-t4".into(), host: alondra_engine_ports::hosts::HOST.into(), model: None, account: None, leaves_limit: None });
    let read = |state: &DomainState| {
        let mut row = json!({});
        live_fields(&mut row, state, &"agent-s".into());
        (row["state"].as_str().unwrap().to_owned(), row["alive"].as_bool().unwrap(), row["evidence"].as_str().unwrap().to_owned())
    };
    assert_eq!(read(&state), ("starting".into(), true, "Alondra is starting its session".into()));
    let LifecycleRecord::Planned { input } = state.lifecycle_journal[&TaskId::from("t4")][0].clone() else { panic!("planned first") };
    apply(&mut state, Actor::System, Command::RecordRuntimeFacts { task_id: "t4".into(), generation: 1, facts: vec![
        RuntimeObservation::ResourceAvailable, RuntimeObservation::TurnStarted { turn: "turn-1".into(), input },
    ] });
    assert_eq!(read(&state), ("working".into(), true, "a turn is running".into()));
    let pause = Pause { reason: PauseReason::ByUser, since: 3, cut: None, turn_since: None, cleanup: PauseCleanup::Done, released: false };
    apply(&mut state, Actor::System, Command::MoveNode { agent_id: "agent-s".into(), event: NodeEvent::Paused { pause }});
    assert_eq!(read(&state), ("waiting_user".into(), true, "the user paused it and only the user resumes it".into()), "its session still runs");
    assert_eq!(state.node_phase(&"agent-s".into()), Some(&NodePhase::ThroughSdk));
}
