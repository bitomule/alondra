use crate::allocation::{kept_by, live};
use crate::home::{Home, REALISTIC, SMALL, Shape, specs_of, stages_of, validation_of};
use crate::runtime::{agent, open, run, user};
use alondra_domain_model::*;
use alondra_engine_kernel::domain_runtime::DomainRuntime;
use rusqlite::{Connection, OpenFlags, params};

fn echo() -> TaskId {
    TaskId::from("running-0")
}

const LANDED: &str = "Echo landed";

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

/// The commands by which "Echo" delivers `body` as its final result on card `id`, the user
/// accepts it and its node ends.
fn finishing(id: &str, body: &str) -> [(Actor, String, Command); 3] {
    let targets = vec![DeliveryTarget::Text { text: "The answer".into() }];
    let mut card = CardSpec::delivery("Review the result", &targets, true);
    card.content = Some(CardContent { kind: ContentKind::Report, summary: None, body: body.into() });
    [
        (agent(), format!("present-{id}"), Command::PresentResult {
            checklist: vec![], task_id: echo(), interaction_id: id.into(), body: body.into(),
            targets: targets.clone(), is_final: true, nothing_to_review: false, attachments: vec![], card,
        }),
        (user(), format!("accept-{id}"), Command::AcceptDelivery { presentation_id: id.into(), targets }),
        (Actor::System, format!("end-{id}"), Command::RecordNodeEnd { task_id: echo(), end: NodeEnd::Closed, agent_id: None }),
    ]
}

fn finish(runtime: &DomainRuntime, id: &str, body: &str) {
    for (actor, name, command) in finishing(id, body) {
        run(runtime, &actor, &name, command).unwrap();
    }
    assert_eq!(runtime.state().unwrap().tasks[&echo()].state, TaskState::Done);
}

/// `state` after `commands`, applied by the rules alone: a domain that never lets go of anything.
fn in_memory(state: &DomainState, commands: impl IntoIterator<Item = (Actor, String, Command)>) -> DomainState {
    let mut whole = state.clone();
    for (actor, name, command) in commands {
        let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: whole.data_epoch.clone(), command_id: name.into(), expected_revision: whole.revision, command };
        whole = alondra_domain_rules::Rules.transition(&whole, &actor, &envelope).unwrap().0;
    }
    whole
}

/// "Echo" ended with `cards` answered cards, a final result, a validation, specs and stages; and
/// the domain it ended in had it kept every detail in memory, never written or read back.
fn ended_echo(cards: usize) -> (Home, DomainState) {
    let home = home_with_echo();
    give_echo_details(&home);
    let runtime = open(&home);
    answered_cards(&runtime, cards);
    let running = runtime.state().unwrap();
    assert!(!running.ended_details.is_released(&echo()) && !details_of(&running).1.is_default(), "running Echo holds its details");
    let kept = in_memory(&running, finishing("result", LANDED));
    finish(&runtime, "result", LANDED);
    drop(runtime);
    assert!(!kept.ended_details.is_released(&echo()));
    (home, kept)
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

// spec: daemon-memory/ended-details/ended-details-hold-no-memory [unit]
#[test]
fn ended_tasks_cards_validations_specs_and_stages_take_no_memory_once_loaded() {
    let realistic = Home::realistic();
    let waiting = REALISTIC.waiting_notices;
    let cut = Home::built(&Shape { cards: waiting, results: 0, validations: 0, specs: 0, stages: 0, ..REALISTIC });

    let kept = kept_by_opening(&realistic);
    let kept_cut = kept_by_opening(&cut);

    assert!(kept <= kept_cut + 2 * 1024 * 1024, "the realistic HOME keeps {kept} bytes, the one without the details of its ended tasks {kept_cut}");
}

// spec: daemon-memory/ended-details/task-ending-releases-details [unit]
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

    finish(&runtime, "result", LANDED);

    let after = live() - before;
    assert_echo_holds_nothing(&runtime.state().unwrap());
    assert!(held - after >= weight * 9 / 10, "ending Echo freed {} of the {weight} bytes its details took", held - after);
}

// spec: daemon-memory/ended-details/waiting-card-stays [unit]
#[test]
fn a_card_of_an_ended_task_that_still_waits_stays_in_memory_and_in_the_inbox() {
    let home = home_with_echo();
    let runtime = open(&home);
    answered_cards(&runtime, 20);
    run(&runtime, &Actor::Orchestrator { generation: 0 }, "notice", Command::PublishInformation {
        attachments: vec![], interaction_id: "build-finished".into(), scope: Scope::Task { task_id: echo() }, recipient: Recipient::User,
        body: "Build finished".into(), card: CardSpec::new(CardKind::Know, "Build finished"),
    }).unwrap();
    finish(&runtime, "result", LANDED);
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

// spec: daemon-memory/ended-details/screens-read-disk [unit]
#[test]
fn the_screens_of_an_ended_task_show_what_they_showed_with_it_in_memory() {
    let (home, in_memory_echo) = ended_echo(12);
    let runtime = open(&home);
    let read = runtime.read();
    assert_echo_holds_nothing(read.state());

    let before = live();
    let screens: Vec<serde_json::Value> = SCREENS.iter().map(|key| screen(read.state(), read.index(), key)).collect();
    let kept = live() - before - screens.iter().map(|screen| kept_by(|| screen.clone()).1).sum::<i64>();

    let index = ReadIndex::build(&in_memory_echo);
    for (key, shown) in SCREENS.iter().zip(&screens) {
        assert_eq!(*shown, screen(&in_memory_echo, &index, key), "the screen {key} differs from the one built with Echo in memory");
    }
    assert!(kept <= 64 * 1024, "building the screens left {kept} bytes allocated");
}

// spec: daemon-memory/ended-details/command-on-ended-card [unit]
#[test]
fn a_command_that_names_a_card_of_an_ended_task_gets_the_outcome_it_got_with_the_card_in_memory() {
    let home = home_with_echo();
    let runtime = open(&home);
    ask_and_answer(&runtime, "pick-database", "Pick a database");
    let running = runtime.state().unwrap();
    let kept = in_memory(&running, finishing("result", LANDED));
    finish(&runtime, "result", LANDED);
    let state = runtime.state().unwrap();
    assert_echo_holds_nothing(&state);
    let again = |revision| CommandEnvelope {
        protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: "answer-again".into(), expected_revision: revision,
        command: Command::AnswerQuestion { attachments: vec![], interaction_id: "pick-database".into(), option_id: "second".into(), inputs: Default::default() },
    };
    let expected = alondra_domain_rules::Rules.transition(&kept, &user(), &again(kept.revision)).unwrap_err();

    let refused = runtime.execute_fixture(&user(), again(0)).unwrap_err();

    let alondra_engine_ports::journal::StoreError::Domain(refused) = refused else { panic!("{refused:?}") };
    assert_eq!(expected.code, "question_already_answered", "{expected:?}");
    assert_eq!((refused.code, refused.message), (expected.code, expected.message));
    assert_echo_holds_nothing(&runtime.state().unwrap());
}

fn reopening() -> [(Actor, String, Command); 3] {
    [
        (user(), "reopen".into(), Command::ReopenTask { task_id: echo() }),
        (Actor::System, "go-on".into(), Command::TellNode { task_id: echo(), text: "Go on".into(), from_user: false, answers: None }),
        (Actor::Orchestrator { generation: 0 }, "assign".into(), Command::AssignTask { task_id: echo(), agent_id: "agent-1".into(), model: None }),
    ]
}

fn reopen_and_tell(runtime: &DomainRuntime) {
    for (actor, name, command) in reopening() {
        run(runtime, &actor, &name, command).unwrap();
    }
}

/// Echo's details once reopened and given its node again, as told, by the domain `kept` that
/// held them all in memory.
fn reopened_whole(kept: &DomainState) -> (Vec<Interaction>, TaskValidation, TaskSpecs, TaskStages) {
    details_of(&in_memory(kept, reopening().into_iter().filter(|(_, name, _)| name != "go-on")))
}

fn assert_holds(state: &DomainState, ended: &(Vec<Interaction>, TaskValidation, TaskSpecs, TaskStages)) {
    let (cards, validation, specs, stages) = details_of(state);
    assert!(!state.ended_details.is_released(&echo()));
    for card in &ended.0 {
        assert_eq!(cards.iter().find(|held| held.id == card.id), Some(card), "card {} of Echo differs from the one a domain keeping it in memory reopened", card.id);
    }
    assert_eq!((&validation, &specs, &stages), (&ended.1, &ended.2, &ended.3));
}

// spec: daemon-memory/ended-details/reopened-task-has-its-details [unit]
#[test]
fn a_reopened_task_goes_on_with_all_its_details() {
    let (home, kept) = ended_echo(30);
    let runtime = open(&home);
    assert_echo_holds_nothing(&runtime.state().unwrap());
    let ended = reopened_whole(&kept);
    assert_eq!(ended.0.len(), 31, "Echo ended with 30 answered cards and its result");
    assert!(!ended.1.is_default() && !ended.2.is_default() && !ended.3.is_default(), "Echo ended with a validation, specs and stages");

    reopen_and_tell(&runtime);

    assert_holds(&runtime.state().unwrap(), &ended);
    finish(&runtime, "second-result", "Echo landed again");
    assert_echo_holds_nothing(&runtime.state().unwrap());
}

// spec: daemon-memory/ended-details/restart-keeps-details-on-disk [unit]
#[test]
fn after_a_restart_an_ended_tasks_details_stay_on_disk_and_still_reopen() {
    let (home, kept) = ended_echo(30);
    let ended = reopened_whole(&kept);
    drop(open(&home));

    let runtime = open(&home);

    assert_echo_holds_nothing(&runtime.state().unwrap());
    reopen_and_tell(&runtime);
    assert_holds(&runtime.state().unwrap(), &ended);
}

fn records(count: usize) -> TaskValidation {
    let records: Vec<ValidationRecord> = (0..count).map(|n| ValidationRecord {
        subject: format!("component/suite-{n}"), kind: ValidationKind::Suite, inputs: format!("sha256:{n:064x}"), verdict: ValidationVerdict::Met,
        round: 1, generation: 1, reasoning: None, nearest_wrong: None, output: None, evidence: vec![], revision: 1,
    }).collect();
    TaskValidation { records, ..TaskValidation::default() }
}

/// Gives "Foxtrot" approved specs and a reading of its worktree's commit, as an earlier version
/// stored it with the ledger entries of `records` its branch changed.
fn give_foxtrot(home: &Home, records: &[ValidationRecord]) {
    let specs = serde_json::json!({ "approved": { "card": "plan", "revision": 1, "level": "light", "mode": "committed", "files": {} } });
    let ledger: Vec<serde_json::Value> = records.iter().map(|record| serde_json::json!({ "subject": record.subject, "kind": "suite", "inputs": record.inputs, "verdict": "met" })).collect();
    let reading = serde_json::json!({ "commit": "c1", "worktree": true, "specs": true, "ledger": ledger, "base": "c0" });
    let validation = serde_json::json!({ "readings": [reading] });
    let database = Connection::open(home.database()).unwrap();
    database.execute("INSERT INTO task_specs(task_id,specs) VALUES('foxtrot',?1)", [specs.to_string()]).unwrap();
    database.execute("INSERT INTO task_validations(task_id,validation) VALUES('foxtrot',?1)", [validation.to_string()]).unwrap();
}

fn foxtrot_delivers() -> Command {
    let targets = vec![DeliveryTarget::Text { text: "Foxtrot's answer".into() }];
    Command::PresentResult {
        checklist: vec![], task_id: "foxtrot".into(), interaction_id: "foxtrot-result".into(), body: "Foxtrot landed".into(),
        targets: targets.clone(), is_final: true, nothing_to_review: false, attachments: vec![], card: CardSpec::delivery("Review the result", &targets, true),
    }
}

// spec: daemon-memory/ended-details/related-tasks-read-ended-details [unit]
#[test]
fn a_task_that_builds_on_an_ended_one_reads_its_validation_and_final_result_from_disk() {
    let home = home_with_echo();
    let validation = records(12);
    give_echo(&home, &serde_json::to_string(&validation).unwrap(), &specs_of(10_000), &stages_of());
    let runtime = open(&home);
    finish(&runtime, "result", LANDED);
    let orchestrator = Actor::Orchestrator { generation: 0 };
    let create = |id: &str, continues: Option<TaskId>, dependencies: std::collections::BTreeSet<TaskId>| Command::CreateTask {
        priority: Default::default(), plan_items: None, continues, task_id: id.into(), request_id: "request-1".into(), title: id.into(),
        agent_id: None, review_prs: true, dependencies, stack: None, launch: Some(LaunchPlan::new("node", "/tmp")),
    };
    run(&runtime, &orchestrator, "foxtrot", create("foxtrot", Some(echo()), Default::default())).unwrap();
    run(&runtime, &orchestrator, "golf", create("golf", None, [echo()].into())).unwrap();
    run(&runtime, &Actor::System, "foxtrot-node", Command::RegisterAgent { agent_id: "agent-2".into(), name: "Foxtrot's node".into(), at: 0 }).unwrap();
    run(&runtime, &orchestrator, "assign-foxtrot", Command::AssignTask { task_id: "foxtrot".into(), agent_id: "agent-2".into(), model: None }).unwrap();
    drop(runtime);
    give_foxtrot(&home, &validation.records);
    let runtime = open(&home);
    let state = runtime.state().unwrap();
    assert_echo_holds_nothing(&state);
    let (foxtrot, golf) = (TaskId::from("foxtrot"), TaskId::from("golf"));
    assert!(state.tasks[&foxtrot].gated());
    let targets = vec![DeliveryTarget::Text { text: "Foxtrot's answer".into() }];
    let counted = |state: &DomainState| validation.records.iter().filter(|record| state.validation_record(&foxtrot, &record.subject, record.kind, &record.inputs).is_some()).count();
    assert_eq!(counted(&state), 0, "without Echo's details in memory Foxtrot's validation counts none of its records");
    assert_eq!(counted(&*state.with_details_for(&foxtrot).unwrap()), 12, "read from disk, Echo's 12 records count for Foxtrot as with its details in memory");
    assert_eq!(state.delivery_check(&foxtrot, &targets), DeliveryCheck::Validated, "the reading an earlier version stored, ledger and all, still reads");
    assert!(!alondra_daemon_engine::domain_orchestrator_tools::follow_up_context(&state, &state.tasks[&golf]).contains(LANDED), "without Echo's result Golf's context does not quote it");

    run(&runtime, &Actor::Agent { agent_id: "agent-2".into() }, "foxtrot-delivers", foxtrot_delivers()).unwrap();
    let (_, context) = alondra_daemon_engine::domain_orchestrator_tools::start_reading(runtime.state().unwrap(), &golf).unwrap();

    assert!(runtime.state().unwrap().interactions.contains_key(&InteractionId::from("foxtrot-result")), "Foxtrot's delivery is recorded");
    assert!(context.contains(LANDED), "Golf starts from {context:?}");
}

// spec: daemon-memory/ended-details/ended-cards-keep-their-text [unit]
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
