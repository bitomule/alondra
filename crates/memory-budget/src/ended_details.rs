use crate::allocation::{kept_by, live};
use crate::home::{Home, REALISTIC, SMALL, Shape, specs_of, stages_of, validation_of};
use crate::runtime::{agent, open, run, user};
use alondra_domain_model::*;
use alondra_engine_kernel::domain_runtime::DomainRuntime;
use rusqlite::{Connection, OpenFlags, params};

fn echo() -> TaskId {
    TaskId::from("running-0")
}

fn kept_by_opening(home: &Home) -> i64 {
    let (runtime, kept) = kept_by(|| open(home));
    drop(runtime);
    kept
}

/// A HOME with one running task, "Echo", and a few ended ones.
fn home_with_echo() -> Home {
    let home = Home::built(&Shape { tasks: 20, running: 1, ended_events: 60, busiest_events: 3, running_events: 2, cards: 0, validations: 0, outputs: 0, ..SMALL });
    Connection::open(home.database()).unwrap().execute("UPDATE tasks SET title='Echo' WHERE id='running-0'", []).unwrap();
    home
}

/// Gives "Echo" a validation, specs and stages of the sizes asked for, as the store keeps them.
fn give_echo(home: &Home, validation: &str, specs: &str, stages: &str) {
    let database = Connection::open(home.database()).unwrap();
    database.execute("INSERT INTO task_validations(task_id,validation) VALUES('running-0',?1)", [validation]).unwrap();
    database.execute("INSERT INTO task_specs(task_id,specs) VALUES('running-0',?1)", [specs]).unwrap();
    database.execute("INSERT INTO task_stages(task_id,stages) VALUES('running-0',?1)", [stages]).unwrap();
}

fn give_echo_details(home: &Home) {
    give_echo(home, &validation_of(40_000), &specs_of(70_000), &stages_of());
}

fn ask_and_answer(runtime: &DomainRuntime, id: &str, question: &str) {
    run(runtime, &agent(), &format!("ask-{id}"), Command::AskQuestion {
        attachments: vec![], interaction_id: id.into(), scope: Scope::Task { task_id: echo() }, recipient: Recipient::User,
        body: format!("{question}\n\n{}", "What the node weighed before asking, line after line of it. ".repeat(20)), blocking: true,
        options: vec![
            QuestionOption { id: "first".into(), label: "The first way".into(), description: Some("It is the one the node measured".into()) },
            QuestionOption { id: "second".into(), label: "The second way".into(), description: None },
        ],
        card: CardSpec::new(CardKind::Decide, question).why("The node goes on once it knows"),
    }).unwrap();
    run(runtime, &user(), &format!("answer-{id}"), Command::AnswerQuestion { attachments: vec![], interaction_id: id.into(), option_id: "first".into(), inputs: Default::default() }).unwrap();
}

fn answered_cards(runtime: &DomainRuntime, cards: usize) {
    for n in 0..cards {
        ask_and_answer(runtime, &format!("question-{n}"), &format!("Question {n}"));
    }
}

/// "Echo" delivers `body` as its final result on card `id`, the user accepts it and its node ends.
fn finish(runtime: &DomainRuntime, id: &str, body: &str) {
    let targets = vec![DeliveryTarget::Text { text: "The answer".into() }];
    let mut card = CardSpec::delivery("Review the result", &targets, true);
    card.content = Some(CardContent { kind: ContentKind::Report, summary: None, body: body.into() });
    run(runtime, &agent(), &format!("present-{id}"), Command::PresentResult {
        checklist: vec![], task_id: echo(), interaction_id: id.into(), body: body.into(),
        targets: targets.clone(), is_final: true, nothing_to_review: false, attachments: vec![], card,
    }).unwrap();
    run(runtime, &user(), &format!("accept-{id}"), Command::AcceptDelivery { presentation_id: id.into(), targets }).unwrap();
    run(runtime, &Actor::System, &format!("end-{id}"), Command::RecordNodeEnd { task_id: echo(), end: NodeEnd::Closed, agent_id: None }).unwrap();
    assert_eq!(runtime.state().unwrap().tasks[&echo()].state, TaskState::Done);
}

/// "Echo" ended with `cards` answered cards, a final result, a validation, specs and stages.
fn ended_echo(cards: usize) -> Home {
    let home = home_with_echo();
    give_echo_details(&home);
    let runtime = open(&home);
    answered_cards(&runtime, cards);
    finish(&runtime, "result", "Echo landed");
    drop(runtime);
    home
}

/// What "Echo" holds of its details in `state`: its cards, validation, specs and stages.
fn details_of(state: &DomainState) -> (Vec<Interaction>, TaskValidation, TaskSpecs, TaskStages) {
    let task = &state.tasks[&echo()];
    let cards = state.interactions.values().filter(|card| card.scope == Scope::Task { task_id: echo() }).cloned().collect();
    (cards, task.validation.clone(), task.specs.clone(), task.stages.clone())
}

fn assert_echo_holds_nothing(state: &DomainState) {
    let (cards, validation, specs, stages) = details_of(state);
    assert!(state.ended_details.is_released(&echo()));
    assert!(cards.is_empty(), "{} cards of Echo are in memory", cards.len());
    assert!(validation.is_default() && specs.is_default() && stages.is_default(), "Echo keeps its validation, specs or stages in memory");
}

/// "Echo"'s details as they are on disk, read back into a copy of `state`.
fn whole_details(state: &DomainState) -> (Vec<Interaction>, TaskValidation, TaskSpecs, TaskStages) {
    details_of(&state.with_details_of([&echo()]).unwrap())
}

// spec: daemon-memory.ended-details/ended-details-hold-no-memory
#[test]
fn ended_tasks_cards_validations_specs_and_stages_take_no_memory_once_loaded() {
    let realistic = Home::built(&REALISTIC);
    let waiting = REALISTIC.waiting_notices;
    let cut = Home::built(&Shape { cards: waiting, results: 0, validations: 0, specs: 0, stages: 0, ..REALISTIC });

    let kept = kept_by_opening(&realistic);
    let kept_cut = kept_by_opening(&cut);

    assert!(kept <= kept_cut + 2 * 1024 * 1024, "the realistic HOME keeps {kept} bytes, the one without the details of its ended tasks {kept_cut}");
}

// spec: daemon-memory.ended-details/task-ending-releases-details
#[test]
fn a_task_that_ends_releases_its_details() {
    let with = home_with_echo();
    give_echo(&with, &validation_of(2_000_000), &specs_of(200_000), &stages_of());
    let runtime = open(&with);
    answered_cards(&runtime, 200);
    drop(runtime);
    let weight = kept_by_opening(&with) - kept_by_opening(&home_with_echo());
    let before = live();
    let runtime = open(&with);
    let held = live() - before;

    finish(&runtime, "result", "Echo landed");

    let after = live() - before;
    assert_echo_holds_nothing(&runtime.state().unwrap());
    assert!(held - after >= weight * 9 / 10, "ending Echo freed {} of the {weight} bytes its details took", held - after);
}

// spec: daemon-memory.ended-details/waiting-card-stays
#[test]
fn a_card_of_an_ended_task_that_still_waits_stays_in_memory_and_in_the_inbox() {
    let home = home_with_echo();
    let runtime = open(&home);
    answered_cards(&runtime, 20);
    run(&runtime, &Actor::Orchestrator { generation: 0 }, "notice", Command::PublishInformation {
        attachments: vec![], interaction_id: "build-finished".into(), scope: Scope::Task { task_id: echo() }, recipient: Recipient::User,
        body: "Build finished".into(), card: CardSpec::new(CardKind::Know, "Build finished"),
    }).unwrap();
    finish(&runtime, "result", "Echo landed");
    drop(runtime);
    let notice = InteractionId::from("build-finished");

    let runtime = open(&home);

    let read = runtime.read();
    assert!(read.index().waiting().iter().any(|item| matches!(&item.subject, InboxSubject::Interaction { interaction_id, .. } if *interaction_id == notice)), "the inbox shows Build finished");
    let state = read.state();
    assert!(state.interactions.contains_key(&notice), "Build finished is in memory");
    assert!((0..20).all(|n| !state.interactions.contains_key(&InteractionId::from(format!("question-{n}")))), "an answered card of Echo is in memory");
    run(&runtime, &user(), "read", Command::MarkRead { interaction_id: notice.clone() }).unwrap();
    assert!(!runtime.state().unwrap().interactions.contains_key(&notice), "Build finished stays in memory once read");
    let database = Connection::open_with_flags(home.database(), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let reads: i64 = database.query_row("SELECT count(*) FROM interaction_reads WHERE interaction_id='build-finished'", [], |row| row.get(0)).unwrap();
    assert_eq!(reads, 1, "the store keeps that the user read it");
}

fn screen(state: &DomainState, index: &ReadIndex, key: &str) -> serde_json::Value {
    let live = alondra_view_model::LiveSnapshot::default();
    let context = alondra_view_model::RenderContext {
        domain: state, index, live: &live, client: alondra_view_model::Client::Ios, lang: alondra_view_model::Lang::En,
        transport: alondra_view_model::Transport::Loopback, cursor: "c", rendered_at: "",
    };
    serde_json::to_value(alondra_views::build(key, context).unwrap()).unwrap()
}

const SCREENS: [&str; 3] = ["task:running-0", "task_specs:running-0", "card:result"];

// spec: daemon-memory.ended-details/screens-read-disk
#[test]
fn the_screens_of_an_ended_task_show_what_they_showed_with_it_in_memory() {
    let home = ended_echo(12);
    let runtime = open(&home);
    let read = runtime.read();
    assert_echo_holds_nothing(read.state());

    let before = live();
    let screens: Vec<serde_json::Value> = SCREENS.iter().map(|key| screen(read.state(), read.index(), key)).collect();
    let kept = live() - before - screens.iter().map(|screen| kept_by(|| screen.clone()).1).sum::<i64>();

    let whole = read.state().with_details_of([&echo()]).unwrap().into_owned();
    let index = ReadIndex::build(&whole);
    for (key, shown) in SCREENS.iter().zip(&screens) {
        assert_eq!(*shown, screen(&whole, &index, key), "the screen {key} differs from the one built with Echo in memory");
    }
    assert!(kept <= 64 * 1024, "building the screens left {kept} bytes allocated");
}

// spec: daemon-memory.ended-details/command-on-ended-card
#[test]
fn a_command_that_names_a_card_of_an_ended_task_gets_the_outcome_it_got_with_the_card_in_memory() {
    let home = home_with_echo();
    let runtime = open(&home);
    ask_and_answer(&runtime, "pick-database", "Pick a database");
    finish(&runtime, "result", "Echo landed");
    let state = runtime.state().unwrap();
    let again = CommandEnvelope {
        protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: "answer-again".into(), expected_revision: 0,
        command: Command::AnswerQuestion { attachments: vec![], interaction_id: "pick-database".into(), option_id: "second".into(), inputs: Default::default() },
    };
    let whole = state.with_details_of([&echo()]).unwrap().into_owned();
    let expected = alondra_domain_rules::Rules.transition(&whole, &user(), &CommandEnvelope { expected_revision: whole.revision, ..again.clone() }).unwrap_err();

    let refused = runtime.execute_fixture(&user(), again).unwrap_err();

    let alondra_engine_ports::journal::StoreError::Domain(refused) = refused else { panic!("{refused:?}") };
    assert_eq!((refused.code, refused.message), (expected.code, expected.message));
    assert_echo_holds_nothing(&runtime.state().unwrap());
}

fn reopening() -> [(Actor, &'static str, Command); 3] {
    [
        (user(), "reopen", Command::ReopenTask { task_id: echo() }),
        (Actor::System, "go-on", Command::TellNode { task_id: echo(), text: "Go on".into(), from_user: false, answers: None }),
        (Actor::Orchestrator { generation: 0 }, "assign", Command::AssignTask { task_id: echo(), agent_id: "agent-1".into(), model: None }),
    ]
}

fn reopen_and_tell(runtime: &DomainRuntime) {
    for (actor, name, command) in reopening() {
        run(runtime, &actor, name, command).unwrap();
    }
}

/// Echo's details once reopened and given its node again, as told, by a domain that kept them all in memory.
fn reopened_whole(state: &DomainState) -> (Vec<Interaction>, TaskValidation, TaskSpecs, TaskStages) {
    let mut whole = state.with_details_of([&echo()]).unwrap().into_owned();
    for (actor, name, command) in reopening().into_iter().filter(|(_, name, _)| *name != "go-on") {
        let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: whole.data_epoch.clone(), command_id: name.into(), expected_revision: whole.revision, command };
        whole = alondra_domain_rules::Rules.transition(&whole, &actor, &envelope).unwrap().0;
    }
    details_of(&whole)
}

fn assert_holds(state: &DomainState, ended: &(Vec<Interaction>, TaskValidation, TaskSpecs, TaskStages)) {
    let (cards, validation, specs, stages) = details_of(state);
    assert!(!state.ended_details.is_released(&echo()));
    for card in &ended.0 {
        assert_eq!(cards.iter().find(|held| held.id == card.id), Some(card), "card {} of Echo differs from the one a domain keeping it in memory reopened", card.id);
    }
    assert_eq!((&validation, &specs, &stages), (&ended.1, &ended.2, &ended.3));
}

// spec: daemon-memory.ended-details/reopened-task-has-its-details
#[test]
fn a_reopened_task_goes_on_with_all_its_details() {
    let home = ended_echo(30);
    let runtime = open(&home);
    let state = runtime.state().unwrap();
    assert_echo_holds_nothing(&state);
    assert_eq!(whole_details(&state).0.len(), 31, "Echo ended with 30 answered cards and its result");
    let ended = reopened_whole(&state);

    reopen_and_tell(&runtime);

    assert_holds(&runtime.state().unwrap(), &ended);
    finish(&runtime, "second-result", "Echo landed again");
    assert_echo_holds_nothing(&runtime.state().unwrap());
}

// spec: daemon-memory.ended-details/restart-keeps-details-on-disk
#[test]
fn after_a_restart_an_ended_tasks_details_stay_on_disk_and_still_reopen() {
    let home = ended_echo(30);
    let ended = reopened_whole(&open(&home).state().unwrap());

    let runtime = open(&home);

    assert_echo_holds_nothing(&runtime.state().unwrap());
    reopen_and_tell(&runtime);
    assert_holds(&runtime.state().unwrap(), &ended);
}

fn records(count: usize) -> (TaskValidation, Vec<LedgerEntry>) {
    let records: Vec<ValidationRecord> = (0..count).map(|n| ValidationRecord {
        subject: format!("component/suite-{n}"), kind: ValidationKind::Suite, inputs: format!("sha256:{n:064x}"), verdict: ValidationVerdict::Met,
        round: 1, generation: 1, reasoning: None, nearest_wrong: None, output: None, evidence: vec![], revision: 1,
    }).collect();
    let ledger = records.iter().map(|record| LedgerEntry { subject: record.subject.clone(), kind: record.kind, inputs: record.inputs.clone(), verdict: record.verdict }).collect();
    (TaskValidation { records, ..TaskValidation::default() }, ledger)
}

// spec: daemon-memory.ended-details/related-tasks-read-ended-details
#[test]
fn a_task_that_builds_on_an_ended_one_reads_its_validation_and_final_result_from_disk() {
    let home = home_with_echo();
    let (validation, ledger) = records(12);
    give_echo(&home, &serde_json::to_string(&validation).unwrap(), &specs_of(10_000), &stages_of());
    let runtime = open(&home);
    finish(&runtime, "result", "Echo landed");
    let orchestrator = Actor::Orchestrator { generation: 0 };
    let create = |id: &str, continues: Option<TaskId>, dependencies: std::collections::BTreeSet<TaskId>| Command::CreateTask {
        priority: Default::default(), plan_items: None, continues, task_id: id.into(), request_id: "request-1".into(), title: id.into(),
        agent_id: None, review_prs: true, dependencies, stack: None, launch: Some(LaunchPlan::new("node", "/tmp")),
    };
    run(&runtime, &orchestrator, "foxtrot", create("foxtrot", Some(echo()), Default::default())).unwrap();
    run(&runtime, &orchestrator, "golf", create("golf", None, [echo()].into())).unwrap();
    let state = runtime.state().unwrap();
    assert_echo_holds_nothing(&state);
    let (foxtrot, golf) = (TaskId::from("foxtrot"), TaskId::from("golf"));

    let delivering = state.with_details_for(&foxtrot).unwrap();
    let starting = state.with_details_for(&golf).unwrap();

    let in_memory = state.with_details_of([&echo()]).unwrap();
    assert!(in_memory.unrecorded(&foxtrot, &ledger).is_empty(), "with Echo in memory Foxtrot counts its records");
    assert_eq!(delivering.unrecorded(&foxtrot, &ledger), in_memory.unrecorded(&foxtrot, &ledger), "Foxtrot counts Echo's 12 records");
    let context = alondra_daemon_engine::domain_orchestrator_tools::follow_up_context(&starting, &starting.tasks[&golf]);
    assert!(context.contains("Echo landed"), "Golf starts from {context:?}");
}

// spec: daemon-memory.ended-details/ended-cards-keep-their-text
#[test]
fn a_card_of_an_ended_task_keeps_its_whole_text() {
    let home = home_with_echo();
    let result: String = "Echo measured what the user asked for, line after line. ".chars().cycle().take(9_000).collect();
    let runtime = open(&home);
    finish(&runtime, "result", &result);

    runtime.retain(crate::home::NOW + 8 * crate::home::DAY).unwrap();

    let state = runtime.state().unwrap();
    assert_echo_holds_nothing(&state);
    let whole = state.with_details_of([&echo()]).unwrap();
    let read_back = &whole.interactions[&InteractionId::from("result")];
    assert_eq!((read_back.body.chars().count(), read_back.shortened), (9_000, false), "Echo's final result read back from disk keeps its 9,000 characters");
    let database = Connection::open_with_flags(home.database(), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let kept: String = database.query_row("SELECT body FROM interactions WHERE id=?1", params!["result"], |row| row.get(0)).unwrap();
    assert_eq!(kept.chars().count(), 9_000);
}
