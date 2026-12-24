use crate::allocation::{allocated_by, live};
use crate::home::{Home, REALISTIC, SMALL, Shape};
use crate::runtime::{agent, open, run, user};
use alondra_domain_model::{Actor, CardKind, CardSpec, Command, Recipient, Scope, TaskId};
use alondra_store_sqlite::DomainStore;
use alondra_store_sqlite::testing::execute;

fn question() -> Command {
    Command::AskQuestion {
        interaction_id: "echo-question".into(),
        scope: Scope::Task { task_id: "running-0".into() },
        recipient: Recipient::User,
        body: "Choose the next step".into(),
        attachments: vec![],
        blocking: true,
        options: vec![alondra_domain_model::QuestionOption { id: "continue".into(), label: "Continue".into(), description: None }],
        card: CardSpec::derived(CardKind::Provide, "Choose the next step"),
    }
}

fn with_open_question(home: Home) -> Home {
    let mut store = DomainStore::open(&home.database(), &alondra_domain_rules::Rules).unwrap();
    execute(&mut store, &agent(), "echo-question", question());
    drop(store);
    home
}

fn bytes_to_answer(home: Home) -> u64 {
    let home = with_open_question(home);
    let runtime = open(&home);
    let answer = Command::AnswerQuestion { interaction_id: "echo-question".into(), option_id: "continue".into(), inputs: Default::default(), attachments: vec![] };
    allocated_by(|| run(&runtime, &user(), "answer", answer).unwrap()).1
}

// spec: daemon-memory/command-cost/command-cost-independent-of-domain-size [unit]
#[test]
fn the_same_command_allocates_the_same_on_a_small_and_on_a_realistic_home() {
    let inbox = REALISTIC.waiting_notices;
    let small = bytes_to_answer(Home::built(&Shape { cards: SMALL.cards + inbox, waiting_notices: inbox, unarchived: 20, ..SMALL }));
    let realistic = bytes_to_answer(Home::realistic());

    assert!(realistic <= small + 1_000_000, "answering allocated {small} bytes on 100 tasks and {realistic} on 2,300");
}

// spec: daemon-memory/command-cost/no-copy-outlives-commands [unit]
#[test]
fn a_thousand_commands_on_running_tasks_leave_no_copy_of_the_domain_behind() {
    let home = Home::realistic();
    let runtime = open(&home);
    let tell = |n: usize| {
        let task = TaskId::from(format!("running-{}", n % REALISTIC.running).as_str());
        run(&runtime, &Actor::System, &format!("tell-{n}"), Command::TellNode { task_id: task, text: "Go on".into(), from_user: true, answers: None }).unwrap();
    };
    (0..REALISTIC.running).for_each(tell);

    let before = live();
    (REALISTIC.running..REALISTIC.running + 1_000).for_each(tell);

    let kept = live() - before;
    assert!(kept <= 2_000_000, "1,000 commands left {kept} more bytes allocated");
}
