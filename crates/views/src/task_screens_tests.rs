//! The task screens, the views suite of the component `task-screens`: the list of tasks, the
//! header's counts and the detail of one task.
use super::*;
use alondra_core::accounts::{AccountBilling, AccountId, AccountState, AccountStatus, Provider};
use alondra_core::model_selection::{ModelKey, ModelProfile, ModelSelection, TaskSelection};
use alondra_core::usage::{AccountUsage, Share, UsageWindow, WindowKind, WindowReading};
use alondra_domain::{Capacity, LiveState, Several};
use alondra_domain_model::CameBack;

const CLIENTS: [Client; 3] = [Client::Tui, Client::Ios, Client::Mac];

/// Monday 30 November 2026 at 10:00; Bazel runs the tests in UTC.
const NOW: i64 = 1_796_032_800_000;

fn quiet() -> DomainState {
    let mut state = fixture();
    state.interactions.clear();
    state.tasks.get_mut(&"t-1".into()).unwrap().final_presentation = None;
    state
}

fn add_task(state: &mut DomainState, id: &str, title: &str, task_state: TaskState) {
    let mut task = state.tasks[&"t-1".into()].clone();
    task.id = id.into();
    task.title = title.into();
    task.state = task_state;
    task.agent_id = None;
    task.final_presentation = None;
    state.tasks.insert(task.id.clone(), task);
}

fn set_state(state: &mut DomainState, id: &str, task_state: TaskState) {
    state.tasks.get_mut(&id.into()).unwrap().state = task_state;
}

fn queued(task: &str, position: usize, hold: LiveHold) -> LiveQueued {
    LiveQueued { task_id: task.into(), position, of: 2, hold, pausable: true, node: None }
}

const SLOTS: LiveHold = LiveHold::Slots { working: 6, limit: 6, back: None };

fn row_ids(rows: &[Row]) -> Vec<String> {
    rows.iter().flat_map(|row| std::iter::once(row.id.clone()).chain(row_ids(&row.children))).collect()
}

fn facts(view: &View) -> Vec<(String, String)> {
    view.sections.iter().flat_map(|section| &section.items)
        .flat_map(|item| match item { Item::Facts(facts) => facts.items.clone(), _ => vec![] })
        .map(|fact| (fact.label, fact.value)).collect()
}

fn values(view: &View, label: &str) -> Vec<String> {
    facts(view).into_iter().filter(|(name, _)| name == label).map(|(_, value)| value).collect()
}

fn detail(state: &DomainState, live: &LiveSnapshot, client: Client, lang: Lang) -> View {
    render(state, live, client, lang, "task:t-1", "")
}

fn rows_of<'a>(view: &'a View, section: &str) -> Vec<&'a Row> {
    node_work_rows(view, section)
}

/// `holding` tasks whose node runs a turn of the Agent SDK, so each holds a slot, `queued` that wait
/// for a free slot and `asking` that wait for the user to answer a question.
fn mix(holding: usize, queued: usize, asking: usize) -> DomainState {
    let question = fixture().interactions[&"i-1".into()].clone();
    let mut state = quiet();
    for n in 0..holding {
        let id = format!("t-work-{n}");
        add_task(&mut state, &id, "Works", TaskState::Running);
        state.tasks.get_mut(&id.as_str().into()).unwrap().agent_id = Some(format!("a-work-{n}").as_str().into());
    }
    for n in 0..queued {
        add_task(&mut state, &format!("t-queue-{n}"), "Waits for a slot", TaskState::NotStarted);
    }
    for n in 0..asking {
        let id = format!("t-ask-{n}");
        add_task(&mut state, &id, "Asks", TaskState::NeedsYou);
        let mut card = question.clone();
        card.id = format!("q-{n}").into();
        card.scope = Scope::Task { task_id: id.as_str().into() };
        card.order = n as u64 + 1;
        state.interactions.insert(card.id.clone(), card);
    }
    set_state(&mut state, "t-1", TaskState::Done);
    state
}

fn block_tasks(block: &Row) -> Vec<String> {
    row_ids(&block.children).into_iter().filter(|id| !id.contains(':')).collect()
}

fn blocks_of(state: &DomainState, live: &LiveSnapshot, lang: Lang) -> Vec<(String, Vec<String>)> {
    active_blocks(state, live, Client::Tui, lang).iter().map(|block| (block.title.clone(), block_tasks(block))).collect()
}

fn task_counts(status: &Status) -> Vec<String> {
    status.counts.iter().filter(|count| !["inbox", "tasks"].contains(&count.id.as_str()))
        .map(|count| format!("{} {}", count.value, count.label)).collect()
}

fn subtitle_of(state: &DomainState, live: &LiveSnapshot, task: &str) -> Option<String> {
    active_rows(state, live, Client::Tui, Lang::Es).into_iter().find(|(_, row)| row.id == task).and_then(|(_, row)| row.subtitle)
}

/// A task `t` its request asked for, and the node `a` registered to take it.
fn created_task() -> DomainState {
    use alondra_domain_model::{Actor, Command};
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
    state
}

// spec: task-screens/waiting-group/one-group
#[test]
fn with_every_slot_taken_only_the_tasks_that_hold_one_are_working() {
    let state = mix(3, 4, 2);
    let blocks = blocks_of(&state, &pacing_live(vec![], vec![], Some(3)), Lang::Es);
    let shape: Vec<(&str, usize)> = blocks.iter().map(|(title, tasks)| (title.as_str(), tasks.len())).collect();
    assert_eq!(shape, [("Bandeja", 2), ("Trabajando", 3), ("En cola", 4)], "{blocks:?}");
    assert!(blocks[1].1.iter().all(|task| task.starts_with("t-work-")), "{blocks:?}");
}

// spec: task-screens/waiting-group/header-counts-once
#[test]
fn the_header_counts_every_open_task_once_in_one_of_three_counts() {
    let state = mix(3, 4, 2);
    let status = render(&state, &pacing_live(vec![], vec![], Some(3)), Client::Tui, Lang::Es, "tasks", "").status;
    assert_eq!(task_counts(&status), ["3 trabajando", "2 en bandeja", "4 en cola"]);
}

/// 23 December, 11:17: the first row of the waiting tasks read the second place of 88, and the task in the
/// first place, delivered and cleaning up, was listed some 90 rows below.
// spec: task-slot/slot/queue-listed-in-its-order
#[test]
fn the_tasks_in_the_queue_are_listed_by_their_place_whatever_their_state_ahead_of_the_other_waits() {
    let mut state = quiet();
    set_state(&mut state, "t-1", TaskState::NotStarted);
    add_task(&mut state, "t-b", "Third in the queue", TaskState::NotStarted);
    add_task(&mut state, "t-d", "Delivered, cleans up", TaskState::Closing);
    add_task(&mut state, "t-w", "Waits for another task", TaskState::WaitingDependency);
    state.tasks.get_mut(&"t-w".into()).unwrap().dependencies = ["t-1".into()].into();
    let mut live = pacing_live(vec![queued("t-d", 1, SLOTS), queued("t-1", 2, SLOTS), queued("t-b", 3, SLOTS)], vec![], None);
    for (id, at) in [("t-d", "2026-12-23T09:00:00"), ("t-1", "2026-12-23T09:10:00"), ("t-b", "2026-12-23T09:20:00"), ("t-w", "2026-12-23T11:00:00")] {
        live.task_since.insert(id.into(), at.into());
    }
    for client in [Client::Ios, Client::Mac, Client::Tui] {
        let blocks = active_blocks(&state, &live, client, Lang::Es);
        let waiting = blocks.iter().find(|block| block.id == "block:queued").expect("tasks wait");
        let listed: Vec<&str> = waiting.children.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(listed, ["t-d", "t-1", "t-b", "t-w"], "{client:?}");
    }
}

/// What the detail of `id` says of its state, with `hold` for the two tasks of the queue.
fn states_in_queue(state: &DomainState, queue: [&str; 2], hold: &LiveHold, lang: Lang) -> Vec<String> {
    let live = pacing_live(vec![queued(queue[0], 1, hold.clone()), queued(queue[1], 2, hold.clone())], vec![], None);
    queue.iter().map(|id| state_said(state, &live, id, lang)).collect()
}

fn state_said(state: &DomainState, live: &LiveSnapshot, id: &str, lang: Lang) -> String {
    render(state, live, Client::Tui, lang, &format!("task:{id}"), "").sections.iter().flat_map(|section| &section.items)
        .find_map(|item| match item {
            Item::Facts(facts) => facts.items.iter().find(|fact| fact.kind == Some(FactKind::State)).map(|fact| fact.value.clone()),
            _ => None,
        }).expect("the detail says the state")
}

fn two_not_started() -> DomainState {
    let mut state = quiet();
    set_state(&mut state, "t-1", TaskState::NotStarted);
    add_task(&mut state, "t-b", "Second in the queue", TaskState::NotStarted);
    state
}

// spec: task-slot/slot/next-is-the-first-position
#[test]
fn each_task_in_the_queue_reads_its_place_and_the_slots_taken_and_a_paused_one_no_place() {
    let mut state = two_not_started();
    add_task(&mut state, "t-p", "Paused by the user", TaskState::NotStarted);
    state.tasks.get_mut(&"t-p".into()).unwrap().paused_in_queue = Some(Default::default());
    let taken = LiveHold::Slots { working: 1, limit: 1, back: None };
    let said = states_in_queue(&state, ["t-1", "t-b"], &taken, Lang::Es);
    assert!(said[0].contains("1.º de 2 · 1 de 1 huecos ocupados"), "{said:?}");
    assert!(said[1].contains("2.º de 2 · 1 de 1 huecos ocupados"), "{said:?}");
    let live = pacing_live(vec![queued("t-1", 1, taken.clone()), queued("t-b", 2, taken)], vec![], None);
    let paused = state_said(&state, &live, "t-p", Lang::Es);
    assert!(!paused.contains(".º de"), "{paused}");
}

// spec: task-slot/slot/every-queued-task-shows-its-position
#[test]
fn a_delivered_task_that_cleans_up_before_closing_reads_its_place_beside_what_it_does() {
    let mut state = quiet();
    set_state(&mut state, "t-1", TaskState::NotStarted);
    add_task(&mut state, "t-d", "Delivered, cleans up", TaskState::Closing);
    state.tasks.get_mut(&"t-d".into()).unwrap().wrap_up.asked_at = Some(1);
    let said = states_in_queue(&state, ["t-d", "t-1"], &SLOTS, Lang::Es);
    assert_eq!(said[0], "Entregada · 1.º de 2 · Limpiando antes de cerrar");
    assert!(said[1].contains("2.º de 2"), "{said:?}");
}

// spec: task-slot/slot/over-the-limit-reads-apart
#[test]
fn the_tasks_that_work_beyond_the_limit_are_read_apart_from_the_slots_taken() {
    let state = two_not_started();
    for (working, back, extra) in [
        (6, Some(CameBack::Answer), "1 más que volvió de tu respuesta"),
        (7, Some(CameBack::Answer), "2 más que volvieron de tu respuesta"),
        (6, Some(CameBack::Pause), "1 más que volvió de una pausa"),
        (7, Some(CameBack::Pause), "2 más que volvieron de una pausa"),
        (6, None, "1 más hasta que haga una pausa"),
        (7, None, "2 más hasta que hagan una pausa"),
    ] {
        let said = states_in_queue(&state, ["t-1", "t-b"], &LiveHold::Slots { working, limit: 5, back }, Lang::Es);
        assert!(said[0].ends_with(&format!("1.º de 2 · 5 de 5 huecos ocupados · {extra}")), "{said:?}");
    }
}

// spec: task-slot/slot/over-the-limit-in-english
#[test]
fn the_tasks_that_work_beyond_the_limit_are_read_apart_in_english_too() {
    let said = states_in_queue(&two_not_started(), ["t-1", "t-b"], &LiveHold::Slots { working: 6, limit: 5, back: Some(CameBack::Answer) }, Lang::En);
    assert!(said[0].ends_with("1st of 2 · 5 of 5 slots taken · 1 more back from your answer"), "{said:?}");
}

// spec: task-screens/waiting-group/group-title-per-language
#[test]
fn the_groups_have_one_name_in_each_language() {
    let state = mix(1, 1, 1);
    for (lang, names) in [(Lang::Es, ["Bandeja", "Trabajando", "En cola"]), (Lang::En, ["Inbox", "Working", "Queued"])] {
        for client in CLIENTS {
            let blocks = active_blocks(&state, &LiveSnapshot::default(), client, lang);
            assert_eq!(blocks.iter().map(|block| block.title.as_str()).collect::<Vec<_>>(), names, "{client:?}");
            assert_eq!(blocks.iter().map(|block| block.id.as_str()).collect::<Vec<_>>(), ["block:inbox", "block:working", "block:queued"]);
        }
    }
}

// spec: task-screens/waiting-group/reviews-are-in-the-inbox
#[test]
fn a_result_or_a_plan_that_waits_for_the_users_review_is_in_the_inbox() {
    let mut state = fixture();
    let delivery = state.interactions[&"i-3".into()].clone();
    let mut plan = state.interactions[&"i-1".into()].clone();
    state.interactions.clear();
    set_state(&mut state, "t-1", TaskState::ForYourReview);
    state.interactions.insert(delivery.id.clone(), delivery);
    add_task(&mut state, "t-plan", "Plans", TaskState::NeedsYou);
    state.documents.insert("plan".into(), Document { id: "plan".into(), title: "Plan".into(), current_revision: "plan-r1".into() });
    state.document_revisions.insert("plan-r1".into(), DocumentRevision {
        id: "plan-r1".into(), document_id: "plan".into(), number: 1, content_digest: "c".repeat(64), content_reference: "stored/plan".into(),
    });
    plan.id = "plan-card".into();
    plan.scope = Scope::Task { task_id: "t-plan".into() };
    plan.subject = Some(InteractionSubject::DocumentReview { document_id: "plan".into(), revision_id: "plan-r1".into() });
    state.interactions.insert(plan.id.clone(), plan);
    let blocks = blocks_of(&state, &LiveSnapshot::default(), Lang::Es);
    assert_eq!(blocks, [("Bandeja".to_owned(), vec!["t-1".to_owned(), "t-plan".to_owned()])]);
}

/// The card a node leaves for the user as it ends its turn.
#[derive(Clone, Copy, Debug)]
enum LeftForTheUser {
    Question,
    Result,
    Plan,
    Action,
    Test,
}

impl LeftForTheUser {
    fn command(self) -> alondra_domain_model::Command {
        use alondra_domain_model::{CardKind, CardSpec, Command, ContentKind, DeliveryTarget, QuestionOption};
        let options = vec![QuestionOption { id: "yes".into(), label: "Yes".into(), description: None }];
        let report = CardSpec::new(CardKind::Review, "Review the scan").why("The report is beside it").content(ContentKind::Report, "The scan reads every page.");
        let card = if let Self::Plan = self { report.plan("- [ ] Scan every page") } else { report };
        match self {
            Self::Action => {
                let mut card = CardSpec::new(CardKind::Do, "Log in").why("The upload needs a session");
                card.verify = Some("I run asc whoami".into());
                Command::RequestAction { attachments: vec![], interaction_id: "card".into(), scope: Scope::Task { task_id: "t".into() },
                    recipient: Recipient::User, body: "Log in".into(), blocking: true, options: vec![], card }
            }
            Self::Test => Command::AskQuestion { attachments: vec![], interaction_id: "card".into(), scope: Scope::Task { task_id: "t".into() },
                recipient: Recipient::User, body: "Try the build".into(), blocking: true,
                card: CardSpec::new(CardKind::Test, "Try the build").why("Only you can try it"), options },
            Self::Question => Command::AskQuestion { attachments: vec![], interaction_id: "card".into(), scope: Scope::Task { task_id: "t".into() },
                recipient: Recipient::User, body: "Ship it?".into(), blocking: true, card: CardSpec::question("Ship it?", &options), options },
            Self::Result | Self::Plan => Command::PresentResult { checklist: vec![], attachments: vec![], task_id: "t".into(), interaction_id: "card".into(),
                body: "The scan is ready".into(), targets: vec![DeliveryTarget::Text { text: "The scan is ready".into() }], is_final: true, nothing_to_review: false, card },
        }
    }
}

// spec: task-screens/waiting-group/question-while-commands-run
#[test]
fn a_task_that_waits_for_the_user_while_its_command_runs_is_working_until_the_command_ends() {
    use alondra_domain_model::command_runs::{CommandEnd, CommandToRun};
    use alondra_domain_model::{Actor, Command};
    for left in [LeftForTheUser::Question, LeftForTheUser::Result, LeftForTheUser::Plan, LeftForTheUser::Action, LeftForTheUser::Test] {
        let mut state = created_task();
        admit_sdk(&mut state, "t", "a");
        let node = || Actor::Agent { agent_id: "a".into() };
        execute(&mut state, node(), Command::RunCommands { task_id: "t".into(), interaction_id: "t-run-1".into(),
            commands: vec![CommandToRun { arguments: vec!["make".into(), "scan-device".into()], time_limit_minutes: None }] });
        execute(&mut state, Actor::System, Command::RecordCommandStarted { task_id: "t".into(), run: "t-run-1".into(), index: 0, boot: "boot-1".into(), at_ms: NOW });
        execute(&mut state, node(), left.command());
        sdk_turn_ends(&mut state, "t");
        let live = pacing_live(vec![], vec![], Some(2));
        let counts = |state: &DomainState| task_counts(&render(state, &live, Client::Tui, Lang::Es, "tasks", "").status);

        assert_eq!(blocks_of(&state, &live, Lang::Es), [("Trabajando".to_owned(), vec!["t".to_owned()])], "{left:?}");
        assert_eq!(counts(&state), ["1 trabajando", "0 en bandeja", "0 en cola"], "{left:?}");
        assert_eq!(render(&state, &live, Client::Ios, Lang::Es, "home", "").sections[0].card_ids, ["card"], "{left:?}: its card is in the inbox from the start");

        execute(&mut state, Actor::System, Command::RecordCommandEnded { task_id: "t".into(), run: "t-run-1".into(), index: 0,
            end: CommandEnd::Exited { code: 0, millis: 60_000, tail: "ok".into(), output: String::new() } });
        sdk_told(&mut state, "t", "The commands you handed Alondra with run_command ended".into());
        sdk_turn_ends(&mut state, "t");

        assert_eq!(blocks_of(&state, &live, Lang::Es), [("Bandeja".to_owned(), vec!["t".to_owned()])], "{left:?}");
        assert_eq!(counts(&state), ["0 trabajando", "1 en bandeja", "0 en cola"], "{left:?}");
        assert_eq!(render(&state, &live, Client::Ios, Lang::Es, "home", "").sections[0].card_ids, ["card"], "{left:?}");
    }
}

// spec: task-screens/waiting-group/resumed-task-that-waits-for-room
#[test]
fn a_task_the_user_paused_or_resumed_while_it_waits_for_a_slot_is_queued() {
    let mut state = quiet();
    node_in(&mut state, NodePhase::ThroughSdk);
    hold_pause(&mut state, "t-1", "a-1", PauseReason::ByUser);
    add_task(&mut state, "t-paused", "Paused", TaskState::Running);
    state.tasks.get_mut(&"t-paused".into()).unwrap().agent_id = Some("a-2".into());
    state.agents.insert("a-2".into(), Agent { id: "a-2".into(), name: "Node Two".into(), phase: NodePhase::ThroughSdk, since: 0 });
    hold_pause(&mut state, "t-paused", "a-2", PauseReason::ByUser);
    let live = pacing_live(vec![queued("t-1", 1, SLOTS)], vec![], None);
    let blocks = blocks_of(&state, &live, Lang::Es);
    assert_eq!(blocks, [("En cola".to_owned(), vec!["t-1".to_owned(), "t-paused".to_owned()])]);
    let paused = subtitle_of(&state, &live, "t-paused").unwrap_or_default();
    assert!(paused.to_lowercase().contains("la pausaste"), "{paused}");
}

// spec: task-screens/waiting-group/row-says-what-it-waits-for
#[test]
fn a_task_that_waits_for_room_to_start_is_queued_and_its_row_says_for_what() {
    for (in_state, said) in [
        (LiveState::WaitingCapacity(Capacity::Disk), Some("Espacio en disco · se reanuda sola")),
        (LiveState::WaitingCapacity(Capacity::Github), Some("GitHub · se reanuda sola")),
        (LiveState::WaitingCapacity(Capacity::Machine), None),
        (LiveState::WaitingCapacity(Capacity::Usage), None),
        (LiveState::WaitingCapacity(Capacity::ClaudeApi), None),
    ] {
        let mut state = quiet();
        set_state(&mut state, "t-1", TaskState::NotStarted);
        let view = render_in(&state, &LiveSnapshot::default(), Client::Tui, Lang::Es, "tasks", "", Some(&in_state));
        let active = view.sections.iter().find(|section| section.id == "active").unwrap();
        let [Item::Row(block)] = active.items.as_slice() else { panic!("{active:?}") };
        assert_eq!(block.title, "En cola", "{in_state:?}");
        if let Some(said) = said {
            assert_eq!(block.children[0].subtitle.as_deref(), Some(said));
        }
    }
}

// spec: task-screens/waiting-group/other-tasks-is-queued
#[test]
fn a_task_that_waits_for_another_task_is_queued() {
    let mut state = mix(1, 0, 0);
    add_task(&mut state, "t-after", "Waits for the parser", TaskState::WaitingDependency);
    state.tasks.get_mut(&"t-after".into()).unwrap().dependencies = ["t-work-0".into()].into();
    let blocks = blocks_of(&state, &LiveSnapshot::default(), Lang::Es);
    assert_eq!(blocks.iter().find(|(_, tasks)| tasks.contains(&"t-after".to_owned())).map(|(title, _)| title.as_str()), Some("En cola"), "{blocks:?}");
}

// spec: task-screens/waiting-group/held-starts-said-on-the-group
#[test]
fn the_queued_group_says_why_new_starts_are_held() {
    let mut state = quiet();
    set_state(&mut state, "t-1", TaskState::NotStarted);
    let live = pacing_live(vec![queued("t-1", 1, LiveHold::Memory { free: Some(9) })], vec![], None);
    let blocks = active_blocks(&state, &live, Client::Tui, Lang::Es);
    assert_eq!((blocks[0].title.as_str(), blocks[0].subtitle.as_deref()),
        ("En cola", Some("Los arranques nuevos esperan: el Mac va justo de memoria")));
}

// spec: task-screens/waiting-group/queued-row-never-says-working
#[test]
fn the_row_of_a_queued_task_says_it_waits_for_its_turn() {
    let mut state = mix(1, 0, 0);
    add_task(&mut state, "t-turn", "Waits for its turn", TaskState::Running);
    state.tasks.get_mut(&"t-turn".into()).unwrap().running_reason = Some(alondra_domain_model::RunningReason::Turn);
    let live = pacing_live(vec![queued("t-turn", 1, LiveHold::Slots { working: 1, limit: 1, back: None })], vec![], Some(1));
    let line = subtitle_of(&state, &live, "t-turn").unwrap_or_default();
    assert!(line.starts_with("En cola · espera su turno"), "{line}");
    let (block, row) = active_row(&state, &live, Client::Tui, Lang::Es, "t-work-0");
    assert_eq!((block.as_str(), row.badges[0].text.as_str()), ("block:working", "Trabajando"));
}

// spec: task-screens/waiting-group/cleanup-turn-is-closing
#[test]
fn a_task_whose_node_cleans_up_before_closing_counts_by_its_slot_and_its_row_says_it_is_closing() {
    let mut state = mix(1, 0, 0);
    for (id, slot_since) in [("t-owner", Some(1)), ("t-slotless", None)] {
        add_task(&mut state, id, "Cleans up", TaskState::Running);
        let task = state.tasks.get_mut(&id.into()).unwrap();
        task.agent_id = Some(format!("a-{id}").as_str().into());
        task.running_reason = Some(alondra_domain_model::RunningReason::Turn);
        task.wrap_up.asked_at = Some(5);
        task.slot_since = slot_since;
    }
    let live = pacing_live(vec![], vec![], Some(3));
    for (id, group) in [("t-owner", "block:working"), ("t-slotless", "block:queued")] {
        let (block, row) = active_row(&state, &live, Client::Tui, Lang::Es, id);
        assert_eq!(block, group, "{id}");
        assert!(row.badges.iter().all(|badge| badge.text != "Trabajando"), "{id}: {:?}", row.badges);
        let line = subtitle_of(&state, &live, id).unwrap_or_default();
        assert!(line.contains("Limpiando antes de cerrar"), "{id}: {line}");
    }
}

// spec: task-screens/waiting-group/commands-are-working
#[test]
fn a_task_whose_commands_still_run_is_working() {
    use alondra_domain_model::command_runs::CommandToRun;
    use alondra_domain_model::{Actor, Command};
    let mut state = created_task();
    admit_sdk(&mut state, "t", "a");
    let command = |test: &str| CommandToRun { arguments: vec!["bazelisk".into(), "test".into(), test.into()], time_limit_minutes: None };
    execute(&mut state, Actor::Agent { agent_id: "a".into() }, Command::RunCommands { task_id: "t".into(), interaction_id: "t-run-1".into(),
        commands: vec![command("//crates/core:core_test"), command("//crates/views:views_test")] });
    for index in 0..2 {
        execute(&mut state, Actor::System, Command::RecordCommandStarted { task_id: "t".into(), run: "t-run-1".into(), index, boot: "boot-1".into(), at_ms: NOW });
    }
    sdk_turn_ends(&mut state, "t");
    let live = pacing_live(vec![], vec![], Some(2));
    assert_eq!(blocks_of(&state, &live, Lang::Es), [("Trabajando".to_owned(), vec!["t".to_owned()])]);
    let status = render(&state, &live, Client::Tui, Lang::Es, "tasks", "").status;
    assert!(task_counts(&status).contains(&"1 trabajando".to_owned()), "{:?}", status.counts);
}

// spec: task-screens/waiting-group/commands-are-working
#[test]
fn a_task_whose_command_runs_while_alondra_holds_a_message_for_its_node_is_working_and_says_what_it_runs() {
    use alondra_domain_model::command_runs::CommandToRun;
    use alondra_domain_model::{Actor, Command, RunningReason};
    let mut state = created_task();
    admit_sdk(&mut state, "t", "a");
    execute(&mut state, Actor::Agent { agent_id: "a".into() }, Command::RunCommands { task_id: "t".into(), interaction_id: "t-run-1".into(),
        commands: vec![CommandToRun { arguments: vec!["make".into(), "scan-device".into()], time_limit_minutes: None }] });
    execute(&mut state, Actor::System, Command::RecordCommandStarted { task_id: "t".into(), run: "t-run-1".into(), index: 0, boot: "boot-1".into(), at_ms: NOW });
    sdk_turn_ends(&mut state, "t");
    execute(&mut state, Actor::System, Command::TellNode { task_id: "t".into(), text: "Also check the small faces".into(), from_user: true, answers: None });
    state.record_running_reasons();
    assert_eq!(state.tasks[&"t".into()].running_reason, Some(RunningReason::Commands));
    let live = pacing_live(vec![], vec![], Some(2));
    assert_eq!(blocks_of(&state, &live, Lang::Es), [("Trabajando".to_owned(), vec!["t".to_owned()])]);
    let (_, row) = active_row(&state, &live, Client::Tui, Lang::Es, "t");
    assert_eq!(row.badges[0].text, "Trabajando");
    let line = subtitle_of(&state, &live, "t").unwrap_or_default();
    assert!(line.starts_with("En marcha · ejecutando `make scan-device`"), "{line}");
}

// spec: task-screens/waiting-group/alondra-step-is-working
#[test]
fn a_task_whose_node_alondra_is_starting_is_working() {
    use alondra_domain_model::{Actor, AlondraStep, Command, Doing, Situation};
    let mut state = created_task();
    execute(&mut state, Actor::System, Command::AdmitExecution { provider: Default::default(), task_id: "t".into(), agent_id: "a".into(), conversation: "conversation-t".into(),
        instance: "instance-t".into(), host: "sdk-host".into(), model: None, account: None, leaves_limit: None });
    let index = alondra_domain_model::ReadIndex::build(&state);
    assert_eq!(index.task(&"t".into()).unwrap().situation, Situation::Working(Doing::Step(AlondraStep::Starting)));
    let live = pacing_live(vec![], vec![], Some(3));
    assert_eq!(blocks_of(&state, &live, Lang::Es), [("Trabajando".to_owned(), vec!["t".to_owned()])]);
}

// spec: task-screens/waiting-group/every-open-task-once
proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig { cases: 64, failure_persistence: None, ..Default::default() })]
    #[test]
    fn every_open_task_is_counted_once_and_an_ended_one_is_not(picks in proptest::collection::vec(0usize..LIVE_STATES + 2, 1..12)) {
        let mut state = quiet();
        for n in 1..picks.len() {
            add_task(&mut state, &format!("t-{}", n + 1), "Another", TaskState::Running);
        }
        for (n, pick) in picks.iter().enumerate().filter(|(_, pick)| live_state(**pick).is_none()) {
            state.tasks.get_mut(&format!("t-{}", n + 1).into()).unwrap().state = if *pick == LIVE_STATES { TaskState::Done } else { TaskState::Cancelled };
        }
        let mut index = alondra_domain_model::ReadIndex::build(&state);
        for (n, pick) in picks.iter().enumerate() {
            if let Some(live) = live_state(*pick) {
                index.put_live(&format!("t-{}", n + 1).into(), live);
            }
        }
        let live = LiveSnapshot::default();
        let context = RenderContext { domain: &state, index: &index, live: &live, client: Client::Tui, lang: Lang::Es,
            transport: Transport::Loopback, cursor: "", rendered_at: "" };
        let status = build("tasks", context).unwrap().status;
        let count = |id: &str| status.counts.iter().find(|count| count.id == id).map_or(0, |count| count.value);
        let open = picks.iter().filter(|pick| live_state(**pick).is_some()).count() as u32;
        proptest::prop_assert_eq!(count("needs_you") + count("working") + count("queued"), open, "{:?}", status.counts);
        let holding = picks.iter().filter_map(|pick| live_state(*pick)).filter(holds_a_slot).count() as u32;
        proptest::prop_assert_eq!(count("working"), holding, "{:?}", status.counts);
    }
}

// spec: task-screens/waiting-group/every-open-task-once
#[test]
fn a_task_that_owns_a_slot_and_lends_it_is_queued_and_not_working() {
    use alondra_domain_model::{Actor, Command, NodeEvent, Pause, PauseCleanup};
    let live = pacing_live(vec![], vec![], Some(3));
    for reason in [PauseReason::ByUser, PauseReason::Usage, PauseReason::Memory, PauseReason::Disk] {
        let mut state = created_task();
        admit_sdk(&mut state, "t", "a");
        assert_eq!(blocks_of(&state, &live, Lang::Es), [("Trabajando".to_owned(), vec!["t".to_owned()])], "{reason:?}");
        execute(&mut state, Actor::System, Command::MoveNode { agent_id: "a".into(), event: NodeEvent::Paused {
            pause: Pause { reason: reason.clone(), since: 1, cut: None, turn_since: None, cleanup: PauseCleanup::Done, released: false } } });
        assert!(state.tasks[&"t".into()].owns_slot(), "{reason:?}: it owns its slot");
        assert_eq!(blocks_of(&state, &live, Lang::Es), [("En cola".to_owned(), vec!["t".to_owned()])], "{reason:?}");
        let status = render(&state, &live, Client::Tui, Lang::Es, "tasks", "").status;
        assert_eq!(task_counts(&status), ["0 trabajando", "0 en bandeja", "1 en cola"], "{reason:?}");
    }
}

const LIVE_STATES: usize = 12;

fn live_state(pick: usize) -> Option<LiveState> {
    use alondra_domain::{Step, Worker};
    Some(match pick {
        0 => LiveState::Working(Worker::Turn),
        1 => LiveState::Working(Worker::OwnWork),
        2 => LiveState::Working(Worker::AfterMerge),
        3 => LiveState::Working(Worker::Alondra(Step::Starting)),
        4 => LiveState::Working(Worker::Alondra(Step::Answering)),
        5 => LiveState::RunningCommands,
        6 => LiveState::WaitingCapacity(Capacity::Gate),
        7 => LiveState::WaitingCapacity(Capacity::Disk),
        8 => LiveState::WaitingCapacity(Capacity::Usage),
        9 => LiveState::WaitingTask(Several::new([alondra_domain_model::TaskId::from("t-1")]).unwrap()),
        10 => LiveState::Paused,
        11 => LiveState::WaitingUser(Several::new([alondra_domain_model::InteractionId::from("i-1")]).unwrap()),
        _ => return None,
    })
}

fn holds_a_slot(live: &LiveState) -> bool {
    use alondra_domain::Worker;
    matches!(live, LiveState::Working(Worker::Turn | Worker::OwnWork | Worker::AfterMerge) | LiveState::RunningCommands)
}

// spec: task-screens/waiting-group/mac-subtitle
#[test]
fn the_mac_window_says_the_same_three_counts() {
    let state = mix(3, 4, 2);
    let view = render(&state, &pacing_live(vec![], vec![], Some(3)), Client::Mac, Lang::Es, "sidebar", "");
    assert_eq!(view.status.summary, "2 en bandeja · 3 trabajando · 4 en cola");
}

/// A request that ended with `done` done tasks and `cancelled` cancelled ones.
fn ended(done: usize, cancelled: usize) -> DomainState {
    let mut state = quiet();
    state.requests.get_mut(&"r-1".into()).unwrap().title = Some("Ship it".into());
    let endings: Vec<_> = std::iter::repeat_n(TaskState::Done, done).chain(std::iter::repeat_n(TaskState::Cancelled, cancelled)).collect();
    set_state(&mut state, "t-1", endings[0]);
    for (n, ending) in endings.iter().enumerate().skip(1) {
        add_task(&mut state, &format!("t-{}", n + 1), "Another", *ending);
    }
    state
}

// spec: task-screens/request-groups/counts-by-ending
#[test]
fn a_group_that_ended_counts_its_tasks_by_how_they_ended() {
    for (done, cancelled, lang, badge) in [
        (2, 6, Lang::Es, "2 hechas · 6 canceladas"),
        (1, 1, Lang::Es, "1 hecha · 1 cancelada"),
        (3, 0, Lang::Es, "3 hechas"),
        (0, 4, Lang::Es, "4 canceladas"),
        (2, 6, Lang::En, "2 done · 6 cancelled"),
    ] {
        let section = if done == 0 { "cancelled" } else { "finished" };
        let view = render(&ended(done, cancelled), &LiveSnapshot::default(), Client::Tui, lang, &format!("tasks?section={section}&after=0"), "");
        let row = rows_of(&view, section)[0];
        assert_eq!(row.badges[0].text, badge);
    }
}

// spec: task-screens/request-groups/group-opens-no-detail
#[test]
fn a_groups_row_has_no_link_and_each_task_under_it_has_its_own() {
    let mut state = quiet();
    state.requests.get_mut(&"r-1".into()).unwrap().title = Some("Ship it".into());
    set_state(&mut state, "t-1", TaskState::Running);
    add_task(&mut state, "t-2", "Second", TaskState::Running);
    for id in ["t-1", "t-2"] {
        let agent = format!("a-{id}");
        state.tasks.get_mut(&id.into()).unwrap().agent_id = Some(agent.as_str().into());
    }
    let ended = ended(1, 1);
    for client in CLIENTS {
        let blocks = active_blocks(&state, &LiveSnapshot::default(), client, Lang::Es);
        let group = blocks.iter().flat_map(|block| &block.children).find(|row| row.id == "group:r-1").expect("a group");
        assert_eq!(group.title, "Ship it", "{client:?}");
        assert_eq!(group.link, None, "{client:?}");
        let links: Vec<_> = group.children.iter().map(|row| row.link.clone()).collect();
        for id in ["t-1", "t-2"] {
            assert!(links.contains(&Some(Link::View { key: format!("task:{id}") })), "{client:?} {links:?}");
        }
        let view = render(&ended, &LiveSnapshot::default(), client, Lang::Es, "tasks?section=finished&after=0", "");
        let row = rows_of(&view, "finished")[0];
        assert_eq!(row.link, None, "{client:?}");
        assert!(row.children.iter().all(|task| task.link.is_some()), "{client:?} {row:?}");
    }
}

// spec: task-screens/detail-without-internal-ids/no-folder
#[test]
fn the_detail_shows_no_folder_on_any_client() {
    let mut state = quiet();
    node_in(&mut state, NodePhase::ThroughSdk);
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    task.project = Some("app".into());
    task.worktrees.insert("/work/app/.claude/worktrees/t-fix-crash".into(), alondra_domain_model::TaskWorktree {
        origin: alondra_domain_model::WorktreeOrigin::Task, branch: None, discard: false, end: None,
    });
    for client in CLIENTS {
        let view = detail(&state, &LiveSnapshot::default(), client, Lang::Es);
        assert_eq!(values(&view, "Carpeta"), Vec::<String>::new(), "{client:?}");
        assert!(section_facts(&view, "options").contains(&("Proyecto".into(), "app".into())), "{client:?}");
        assert!(!serde_json::to_string(&view).unwrap().contains("t-fix-crash"), "{client:?}");
    }
}

// spec: task-screens/detail-without-internal-ids/no-line-for-a-node-that-closed
#[test]
fn an_ended_task_says_how_its_node_ended_only_when_the_user_chose_it() {
    use alondra_domain_model::NodeEnd;
    for (ending, node, lines) in [
        (TaskState::Done, NodeEnd::Closed, vec![]),
        (TaskState::Cancelled, NodeEnd::Gone, vec![]),
        (TaskState::Done, NodeEnd::KeptByUser, vec!["nodo abierto: elegiste dejarlo"]),
    ] {
        let mut state = quiet();
        let task = state.tasks.get_mut(&"t-1".into()).unwrap();
        task.state = ending;
        task.wrap_up.node = Some(node);
        let view = detail(&state, &LiveSnapshot::default(), Client::Tui, Lang::Es);
        assert_eq!(rows_of(&view, "now").iter().map(|row| row.title.as_str()).collect::<Vec<_>>(), lines, "{node:?}");
    }
}

// spec: task-screens/detail-without-internal-ids/other-task-by-title
#[test]
fn a_task_a_cancel_reason_names_is_shown_by_its_title() {
    for (reason, lang, shown) in [
        ("continúa en t-new", Lang::Es, "continúa en «Fix the crash on launch»"),
        ("continues in t-new", Lang::En, "continues in “Fix the crash on launch”"),
        ("continúa en t-missing", Lang::Es, "continúa en t-missing"),
    ] {
        let mut state = quiet();
        set_state(&mut state, "t-1", TaskState::Cancelled);
        add_task(&mut state, "t-new", "Fix the crash on launch", TaskState::NotStarted);
        let live = LiveSnapshot { cancel_reasons: [("t-1".into(), reason.into())].into(), ..LiveSnapshot::default() };
        let said = detail_state_text(&state, &live, Client::Tui, lang);
        assert!(said.ends_with(&format!("· {shown}")), "{said}");
    }
}

// spec: task-screens/detail-without-internal-ids/commit-without-its-hash
#[test]
fn a_commit_given_as_evidence_is_named_without_its_hash() {
    use alondra_domain_model::{Checklist, ChecklistItem, ChecklistMark, Evidence, EvidenceKind};
    let mut state = fixture();
    state.interactions.retain(|id, _| id.0 == "i-3");
    set_state(&mut state, "t-1", TaskState::ForYourReview);
    state.checklists.insert("t-1".into(), Checklist { plan: "hold-plan".into(), items: vec![ChecklistItem { id: "1".into(), text: "Fix it".into() }] });
    state.checklist_marks.insert("i-3".into(), vec![ChecklistMark { item: "1".into(),
        evidence: vec![Evidence { kind: EvidenceKind::Commit, value: "0123456789abcdef0123".into(), detail: None }] }]);
    for client in CLIENTS {
        let view = detail(&state, &LiveSnapshot::default(), client, Lang::Es);
        let mut json = serde_json::to_value(&view).unwrap();
        without_links(&mut json);
        assert!(!json.to_string().contains("0123456"), "{client:?}: {json}");
        let card = render(&state, &LiveSnapshot::default(), client, Lang::Es, "card:i-3", "");
        let mut json = serde_json::to_value(&card).unwrap();
        without_links(&mut json);
        let text = json.to_string();
        assert!(text.contains("\"title\":\"Commit\""), "{client:?}: {text}");
        assert!(!text.contains("0123456"), "{client:?}: {text}");
    }
}

/// A link's address is not a text of the screen.
fn without_links(json: &mut serde_json::Value) {
    match json {
        serde_json::Value::Object(object) => {
            object.remove("link");
            object.values_mut().for_each(without_links);
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(without_links),
        _ => {}
    }
}

fn read_pr(title: &str, draft: bool) -> LivePullRequest {
    LivePullRequest { id: "pr-693".into(), title: Some(title.into()), fetched: true, draft,
        head_ref: Some("fix-crash".into()), base_ref: Some("main".into()), ..LivePullRequest::default() }
}

fn with_pr(state: &mut DomainState, task: &str, number: u64, pr_state: PrState) {
    let mut pr = pr_fixture().pull_requests[&"pr-1".into()].clone();
    pr.id = format!("pr-{number}").as_str().into();
    pr.task_id = task.into();
    pr.number = number;
    pr.state = pr_state;
    state.pull_requests.insert(pr.id.clone(), pr);
}

// spec: task-screens/detail-without-internal-ids/branch-stays-in-the-pull-request
#[test]
fn the_pull_requests_own_view_shows_its_branch() {
    let mut state = quiet();
    with_pr(&mut state, "t-1", 693, PrState::Open);
    let live = LiveSnapshot { pull_requests: vec![read_pr("Fix the crash on launch", false)], ..LiveSnapshot::default() };
    let view = render(&state, &live, Client::Tui, Lang::Es, "pull_request:pr-693", "");
    let branch = values(&view, "Rama");
    assert_eq!(branch, ["fix-crash"], "{:?}", facts(&view));
}

// spec: task-screens/detail-without-internal-ids/no-branch
#[test]
fn the_detail_shows_no_branch_on_any_client() {
    let mut state = quiet();
    open_worktree(&mut state, "t-1", "/w/one", alondra_domain_model::WorktreeOrigin::Task);
    state.tasks.get_mut(&"t-1".into()).unwrap().worktrees.values_mut().for_each(|worktree| worktree.branch = Some("fix-crash".into()));
    with_pr(&mut state, "t-1", 693, PrState::Open);
    let live = LiveSnapshot { pull_requests: vec![read_pr("Fix the crash on launch", false)], ..LiveSnapshot::default() };
    for client in CLIENTS {
        let view = detail(&state, &live, client, Lang::Es);
        assert_eq!(values(&view, "Rama"), Vec::<String>::new(), "{client:?}");
        let text = serde_json::to_string(&view).unwrap();
        assert!(!text.contains("fix-crash"), "{client:?} {text}");
    }
}

// spec: task-screens/pull-request-rows/title-and-state
#[test]
fn a_pull_requests_row_shows_its_title_and_its_state() {
    for (pr_state, draft, badge) in [(PrState::Merged, false, "Mergeado"), (PrState::Closed, false, "Cerrado"), (PrState::Open, true, "Borrador"),
        (PrState::Open, false, "Listo para merge")] {
        let mut state = quiet();
        with_pr(&mut state, "t-1", 693, pr_state);
        let live = LiveSnapshot { pull_requests: vec![read_pr("Fix the crash on launch", draft)], ..LiveSnapshot::default() };
        let view = detail(&state, &live, Client::Tui, Lang::Es);
        let rows = rows_of(&view, "pull_requests");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "PR #693 · Fix the crash on launch");
        assert_eq!(badges(rows[0]), [badge]);
        assert_eq!(rows[0].subtitle, None);
    }
}

// spec: task-screens/pull-request-rows/the-row-shows-the-state-the-view-of-the-pull-request-shows
#[test]
fn a_pull_requests_row_and_its_own_view_show_the_same_state() {
    let open = || read_pr("Fix the crash on launch", false);
    let checked = |state| LivePullRequest { checks: vec![LiveCheck { name: "build".into(), state }], ..open() };
    for (pr_state, live, shown) in [
        (PrState::Merged, open(), "Mergeado"),
        (PrState::Closed, open(), "Cerrado"),
        (PrState::Open, read_pr("Fix the crash on launch", true), "Borrador"),
        (PrState::Open, checked(CheckState::Fail), "Checks fallando"),
        (PrState::Open, checked(CheckState::Pending), "Checks en marcha"),
        (PrState::Open, LivePullRequest { conflicts: true, ..open() }, "Conflictos"),
        (PrState::Open, LivePullRequest { blocked: true, ..open() }, "Bloqueado en GitHub"),
        (PrState::Open, open(), "Listo para merge"),
        (PrState::Open, LivePullRequest { fetched: false, ..open() }, "Consultando GitHub…"),
    ] {
        let mut state = quiet();
        with_pr(&mut state, "t-1", 693, pr_state);
        let live = LiveSnapshot { pull_requests: vec![live], ..LiveSnapshot::default() };
        for client in CLIENTS {
            let task = detail(&state, &live, client, Lang::Es);
            assert_eq!(badges(rows_of(&task, "pull_requests")[0]), [shown], "{client:?}");
            let own = render(&state, &live, client, Lang::Es, "pull_request:pr-693", "");
            assert_eq!(values(&own, "Estado"), [shown], "{client:?}");
        }
    }
}

// spec: task-screens/pull-request-rows/title-not-read-yet
#[test]
fn a_pull_request_not_read_yet_is_named_by_its_number() {
    let mut state = quiet();
    with_pr(&mut state, "t-1", 693, PrState::Merged);
    let view = detail(&state, &LiveSnapshot::default(), Client::Tui, Lang::Es);
    let rows = rows_of(&view, "pull_requests");
    assert_eq!((rows[0].title.as_str(), badges(rows[0])), ("PR #693", vec!["Mergeado"]));
}

/// "Split the parser" (#690) <- "Fix the crash on launch" (#693) <- "Add the formatter" (#695).
fn stack_around_the_middle_task() -> (DomainState, LiveSnapshot) {
    let mut state = quiet();
    add_task(&mut state, "t-split", "Split the parser", TaskState::Running);
    add_task(&mut state, "t-format", "Add the formatter", TaskState::Running);
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    task.title = "Fix the crash on launch".into();
    task.dependencies = ["t-split".into()].into();
    state.tasks.get_mut(&"t-format".into()).unwrap().dependencies = ["t-1".into()].into();
    with_pr(&mut state, "t-split", 690, PrState::Open);
    with_pr(&mut state, "t-1", 693, PrState::Open);
    with_pr(&mut state, "t-format", 695, PrState::Open);
    let live = LiveSnapshot { pull_requests: vec![LivePullRequest { id: "pr-690".into(), title: Some("Move the lexer".into()), ..LivePullRequest::default() }],
        ..LiveSnapshot::default() };
    (state, live)
}

fn titles_and_subtitles(view: &View, section: &str) -> Vec<(String, Option<String>)> {
    rows_of(view, section).iter().map(|row| (row.title.clone(), row.subtitle.clone())).collect()
}

// spec: task-screens/pull-request-rows/only-its-own-pull-requests
#[test]
fn the_pull_requests_section_lists_only_the_pull_requests_of_the_task() {
    let (state, live) = stack_around_the_middle_task();
    let view = detail(&state, &live, Client::Tui, Lang::Es);
    assert_eq!(titles_and_subtitles(&view, "pull_requests"), [("PR #693".to_string(), None)]);
}

// spec: task-screens/pull-request-rows/other-task-in-the-stack
#[test]
fn the_pull_requests_of_the_stack_are_in_a_collapsed_section_naming_their_task() {
    let (state, live) = stack_around_the_middle_task();
    let view = detail(&state, &live, Client::Tui, Lang::Es);
    let section = view.sections.iter().find(|section| section.id == "pull_requests_related").expect("related section");
    assert!(section.collapsed);
    assert_eq!(section.title.as_deref(), Some("Solicitudes de cambios relacionadas"));
    assert_eq!(titles_and_subtitles(&view, "pull_requests_related"), [
        ("PR #690 · Move the lexer".to_string(), Some("Split the parser".to_string())),
        ("PR #695".to_string(), Some("Add the formatter".to_string())),
    ]);
}

// spec: task-screens/pull-request-rows/no-related-section-without-neighbours
#[test]
fn a_task_stacked_with_no_other_pull_request_has_no_related_section() {
    let mut state = quiet();
    with_pr(&mut state, "t-1", 693, PrState::Open);
    let view = detail(&state, &LiveSnapshot::default(), Client::Tui, Lang::Es);
    assert!(view.sections.iter().all(|section| section.id != "pull_requests_related"));
}

fn launched(model: &str) -> Option<TaskModel> {
    Some(TaskModel { model: model.into(), chosen_by: ModelChooser::Orchestrator })
}

/// Task t-1, launched with Sonnet, whose node runs Opus at high effort.
fn running_opus() -> (DomainState, LiveSnapshot) {
    let mut state = quiet();
    node_in(&mut state, NodePhase::ThroughSdk);
    state.tasks.get_mut(&"t-1".into()).unwrap().model = launched("sonnet");
    let mut live = LiveSnapshot { nodes: vec![LiveNode { model: Some("claude-opus-5-5".into()), ..node_on_its_task() }], ..LiveSnapshot::default() };
    live.task_options.insert("t-1".into(), LiveTaskOptions { effort: Some("high".into()) });
    (state, live)
}

fn model_lines(view: &View, label: &str) -> Vec<String> {
    let options = section_facts(view, "options");
    assert!(facts(view).iter().all(|(name, _)| !["Modelo efectivo", "Modelo solicitado", "Modelo pendiente", "Motivo", "Esfuerzo", "Effort"]
        .contains(&name.as_str())), "{:?}", facts(view));
    options.into_iter().filter(|(name, _)| name == label).map(|(_, value)| value).collect()
}

// spec: task-screens/model-line/one-line
#[test]
fn the_detail_has_one_model_line_with_the_model_in_use_its_version_and_its_effort() {
    let (state, live) = running_opus();
    assert_eq!(model_lines(&detail(&state, &live, Client::Tui, Lang::Es), "Modelo"), ["Claude · Opus 5.5 · alto"]);
}

// spec: task-screens/model-line/english
#[test]
fn the_model_line_reads_in_english() {
    let (state, live) = running_opus();
    assert_eq!(model_lines(&detail(&state, &live, Client::Tui, Lang::En), "Model"), ["Claude · Opus 5.5 · high"]);
}

// spec: task-screens/model-line/before-it-runs
#[test]
fn a_task_that_has_not_run_shows_the_model_it_was_launched_with() {
    let mut state = quiet();
    set_state(&mut state, "t-1", TaskState::NotStarted);
    state.tasks.get_mut(&"t-1".into()).unwrap().model = launched("sonnet");
    assert_eq!(model_lines(&detail(&state, &LiveSnapshot::default(), Client::Tui, Lang::Es), "Modelo"), ["Claude · Sonnet"]);
}

// spec: task-screens/model-line/exact-version
#[test]
fn the_model_line_says_the_version_the_node_reports() {
    for (launch, reported, shown) in [
        ("opus", "claude-opus-5-5", "Claude · Opus 5.5 · alto"),
        ("opus", "claude-opus-5-6", "Claude · Opus 5.6 · alto"),
        ("sonnet", "claude-sonnet-5-6[1m]", "Claude · Sonnet 5.6 · alto"),
        ("haiku", "claude-haiku-4-5-20251001", "Claude · Haiku 4.5 · alto"),
    ] {
        let (mut state, mut live) = running_opus();
        state.tasks.get_mut(&"t-1".into()).unwrap().model = launched(launch);
        live.nodes[0].model = Some(reported.into());
        assert_eq!(model_lines(&detail(&state, &live, Client::Tui, Lang::Es), "Modelo"), [shown], "{reported}");
    }
}

// spec: task-screens/model-line/recommended-model
#[test]
fn claudes_recommended_model_and_an_automatic_effort_read_in_words() {
    let (state, mut live) = running_opus();
    live.nodes[0].model = Some("default".into());
    live.task_options.insert("t-1".into(), LiveTaskOptions { effort: Some("auto".into()) });
    assert_eq!(model_lines(&detail(&state, &live, Client::Tui, Lang::Es), "Modelo"), ["Claude · modelo recomendado · esfuerzo automático"]);
    assert_eq!(model_lines(&detail(&state, &live, Client::Tui, Lang::En), "Model"), ["Claude · recommended model · automatic effort"]);
}

// spec: task-screens/model-line/moved-to-another-provider
#[test]
fn a_task_moved_from_codex_to_claude_never_shows_the_codex_model() {
    use alondra_domain_model::TaskRun;
    let mut state = quiet();
    let run = |generation: u64, provider, reported: Option<&str>| TaskRun { generation, agent: format!("agent-{generation}").as_str().into(),
        role: None, provider, account: None, model: None, reported: reported.map(Into::into) };
    let mut selection = TaskSelection::automatic(ModelProfile::Implementation);
    selection.effective = Some(ModelSelection { model: ModelKey { provider: Provider::Codex, model: "gpt-5.5-codex".into() },
        reasoning_effort: Some("high".into()), catalog_revision: "catalog-one".into() });
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    task.provider = Provider::Claude;
    task.model = launched("gpt-5.5-codex");
    task.selection = Some(selection);
    for runs in [vec![run(1, Provider::Codex, Some("gpt-5.5-codex"))],
        vec![run(1, Provider::Codex, Some("gpt-5.5-codex")), run(2, Provider::Claude, None)]] {
        state.tasks.get_mut(&"t-1".into()).unwrap().stages.runs = runs;
        let view = detail(&state, &LiveSnapshot::default(), Client::Tui, Lang::Es);
        assert_eq!(model_lines(&view, "Modelo"), ["Claude"]);
        assert!(section_facts(&view, "options").iter().all(|(_, value)| !value.contains("GPT")));
    }
    let (state, mut live) = running_opus();
    live.nodes[0].model = Some("gpt-5.5-codex".into());
    let view = detail(&state, &live, Client::Tui, Lang::Es);
    assert!(section_facts(&view, "options").iter().all(|(_, value)| !value.contains("GPT")), "a node's stale report");
}

// spec: task-screens/model-line/executions-say-their-version
#[test]
fn each_execution_of_a_task_in_stages_says_the_version_it_ran_on() {
    use alondra_domain_model::{ExecutionRole, TaskRun, TaskStages};
    let mut state = quiet();
    let run = |generation: u64, role, model: &str, reported: Option<&str>| TaskRun { generation, agent: format!("agent-{generation}").as_str().into(),
        role: Some(role), provider: Provider::Claude, account: None,
        model: Some(TaskModel { model: model.into(), chosen_by: ModelChooser::Orchestrator }), reported: reported.map(Into::into) };
    state.tasks.get_mut(&"t-1".into()).unwrap().stages = TaskStages {
        staged: true,
        runs: vec![run(1, ExecutionRole::Author, "opus", Some("claude-opus-5-6")),
            run(2, ExecutionRole::Implementer, "sonnet", Some("claude-sonnet-5-5")),
            run(3, ExecutionRole::Validator, "opus", None)],
        ..TaskStages::default()
    };
    let shown = facts(&detail(&state, &LiveSnapshot::default(), Client::Tui, Lang::Es));
    for (label, start) in [("1. Autor", "Opus 5.6 · "), ("2. Implementador", "Sonnet 5.5 · "), ("3. Validador", "Opus · ")] {
        assert!(shown.iter().any(|(name, value)| name == label && value.starts_with(start)), "{label}: {shown:?}");
    }
}

const CODEX_COULD_NOT: &str = "Codex cannot serve this Sonnet-level task: No enabled compatible account is signed in with available quota; open Accounts to connect or refresh it. Requested model on the first compatible account";

fn account(provider: Provider, id: &str, name: &str, state: AccountState) -> AccountStatus {
    AccountStatus { antigravity: None, provider, id: AccountId::parse(id).unwrap(), name: name.into(), state, native_identity: None,
        email: None, plan: None, billing: AccountBilling::default(), sign_ins: 0, profile: None }
}

const CLAUDE_COULD_NOT: &str = "No Claude account has margin for this opus-level task: No enabled compatible account is signed in with available quota; open Accounts to connect or refresh it. Requested model on the first compatible account";

/// Task t-1 running `model` on the first of `accounts`, with the router's `reason`.
fn routed_with(reason: &str, model: &str, accounts: Vec<AccountStatus>) -> (DomainState, LiveSnapshot) {
    let (mut state, mut live) = running_opus();
    live.observed_at = Some(NOW);
    live.nodes[0].model = Some(model.into());
    let runs_on = &accounts[0];
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    task.provider = runs_on.provider;
    task.account = Some(runs_on.id.clone());
    let mut selection = TaskSelection::automatic(ModelProfile::Implementation);
    selection.effective = Some(ModelSelection { model: ModelKey { provider: runs_on.provider, model: model.into() },
        reasoning_effort: None, catalog_revision: "catalog-one".into() });
    selection.reason = Some(reason.into());
    task.selection = Some(selection);
    state.accounts = accounts;
    (state, live)
}

fn on_claude_2() -> Vec<AccountStatus> {
    vec![account(Provider::Claude, "claude-2", "Claude 2", AccountState::SignedIn),
        account(Provider::Codex, "default", "default", AccountState::Disabled)]
}

fn full_week(id: &str) -> AccountUsage {
    AccountUsage { provider: Provider::Claude, account: AccountId::parse(id).unwrap(), plan: None, day_start: None,
        windows: vec![UsageWindow { measured_at: NOW, reading: WindowReading { kind: WindowKind::Weekly, used: Share::of(1.0),
            resets_at: Some(NOW + 2 * 24 * 60 * 60 * 1000 + 60_000), exhausted: true, models: vec![] } }] }
}

fn model_and_reason(view: &View, labels: [&str; 2]) -> Vec<(String, String)> {
    section_facts(view, "options").into_iter().filter(|(name, _)| labels.contains(&name.as_str())).collect()
}

// spec: task-screens/model-line/requested-provider-could-not-take-it
#[test]
fn a_task_its_requested_provider_could_not_take_keeps_the_reason_beside_the_model_line() {
    const NEUTRAL: &str = "Requested model on the first compatible account";
    for recorded in [false, true] {
        let mut codex_could_not = routed_with(if recorded { NEUTRAL } else { CODEX_COULD_NOT }, "claude-opus-5-5", on_claude_2());
        let mut claude_could_not = routed_with(if recorded { NEUTRAL } else { CLAUDE_COULD_NOT }, "gpt-5.5-codex",
            vec![account(Provider::Codex, "codex-1", "Codex 1", AccountState::SignedIn),
                account(Provider::Claude, "default", "default", AccountState::SignedIn)]);
        claude_could_not.0.account_usage = vec![full_week("default")];
        if recorded {
            for (world, provider) in [(&mut codex_could_not, Provider::Codex), (&mut claude_could_not, Provider::Claude)] {
                world.0.tasks.update_all(|_, task| {
                    if let Some(selection) = task.selection.as_mut() { selection.unavailable_provider = Some(provider); }
                });
            }
        }
        for ((state, live), model, account, spanish, english) in [
            (codex_could_not, "Claude · Opus 5.5", "Claude 2", "Codex desactivado", "Codex is disabled"),
            (claude_could_not, "Codex · GPT-5.5 Codex", "Codex 1", "Claude sin margen, vuelve en 2 d", "Claude has no room, back in 2 d"),
        ] {
            let es = detail(&state, &live, Client::Tui, Lang::Es);
            let en = detail(&state, &live, Client::Tui, Lang::En);
            assert_eq!(model_and_reason(&es, ["Modelo", "Motivo"]),
                [("Modelo".into(), format!("{model} · alto")), ("Motivo".into(), format!("{spanish}: va en {account}"))], "recorded: {recorded}");
            assert_eq!(model_and_reason(&en, ["Model", "Reason"]),
                [("Model".into(), format!("{model} · high")), ("Reason".into(), format!("{english}: running on {account}"))], "recorded: {recorded}");
            let all: Vec<String> = facts(&es).into_iter().map(|(name, _)| name).collect();
            assert!(["Modelo efectivo", "Modelo solicitado", "Modelo pendiente"].iter().all(|label| !all.iter().any(|name| name == label)), "{all:?}");
        }
    }
}

// spec: task-screens/model-line/requested-provider-could-not-take-it
#[test]
fn a_reason_for_a_task_on_the_only_default_account_names_its_provider_never_the_model_id() {
    let (state, live) = routed_with(CODEX_COULD_NOT, "claude-opus-5-5",
        vec![account(Provider::Claude, "default", "default", AccountState::SignedIn)]);
    let view = detail(&state, &live, Client::Tui, Lang::Es);
    let said = model_and_reason(&view, ["Modelo", "Motivo"]);
    assert!(said.len() == 2 && said[1].1.ends_with(": va en Claude"), "{said:?}");
}

// spec: task-screens/model-line/no-reason-for-other-changes
#[test]
fn a_model_changed_for_any_other_reason_shows_no_reason_line() {
    let (state, live) = routed_with("needs a stronger model", "claude-opus-5-5", on_claude_2());
    let view = detail(&state, &live, Client::Tui, Lang::Es);
    assert_eq!(model_lines(&view, "Modelo"), ["Claude · Opus 5.5 · alto"]);
    assert!(facts(&view).iter().all(|(name, _)| name != "Motivo" && name != "Modelo solicitado"), "{:?}", facts(&view));
}

fn paused_at(at: &str, reason: LivePauseReason) -> LivePaused {
    LivePaused { task_id: "t-1".into(), session: Some("a-1".into()), at: at.into(), reason, fine_minutes: None, next: false, waits_for: None, retry: None }
}

fn at_now(paused: LivePaused) -> LiveSnapshot {
    LiveSnapshot { observed_at: Some(NOW), ..pacing_live(vec![], vec![paused], None) }
}

// spec: task-screens/pause-time/paused-at
#[test]
fn the_time_a_task_was_paused_reads_as_a_day_the_reader_knows() {
    let mut state = quiet();
    node_in(&mut state, NodePhase::ThroughSdk);
    for (at, lang, line) in [
        ("2026-11-30T09:15:00.000+00:00", Lang::Es, "La pausaste a las 09:15"),
        ("2026-11-29T22:10:00.000+00:00", Lang::Es, "La pausaste ayer a las 22:10"),
        ("2026-11-27T18:34:00.000+00:00", Lang::Es, "La pausaste el viernes a las 18:34"),
        ("2026-11-20T08:00:00.000+00:00", Lang::Es, "La pausaste el 20 nov a las 08:00"),
        ("2026-11-30T09:15:00.000+00:00", Lang::En, "You paused it at 09:15"),
        ("2026-11-29T22:10:00.000+00:00", Lang::En, "You paused it yesterday at 22:10"),
        ("2026-11-27T18:34:00.000+00:00", Lang::En, "You paused it on Friday at 18:34"),
        ("2026-11-20T08:00:00.000+00:00", Lang::En, "You paused it on 20 Nov at 08:00"),
    ] {
        let said = detail_state_text(&state, &at_now(paused_at(at, LivePauseReason::User)), Client::Tui, lang);
        assert!(said.ends_with(&format!("· {line}")), "{said} lacks «{line}»");
    }
}

// spec: task-screens/pause-time/service-down-since
#[test]
fn the_time_the_service_went_down_reads_as_a_day_the_reader_knows() {
    let mut state = quiet();
    node_in(&mut state, NodePhase::ThroughSdk);
    let live = at_now(LivePaused { session: None, ..paused_at("2026-11-27T18:34:00.000+00:00", LivePauseReason::ApiOutage) });
    let down = LiveState::WaitingCapacity(Capacity::ClaudeApi);
    for (lang, line) in [(Lang::Es, "Esperando al servicio de Claude desde el viernes a las 18:34"), (Lang::En, "Waiting for the Claude service since Friday at 18:34")] {
        let view = render_in(&state, &live, Client::Tui, lang, "task:t-1", "", Some(&down));
        let said = facts(&view).remove(0).1;
        assert!(said.ends_with(&format!("· {line}")), "{said} lacks «{line}»");
    }
}

// spec: task-screens/background-words/command-kind
#[test]
fn a_command_in_the_background_is_named_in_the_readers_language() {
    let mut state = quiet();
    node_in(&mut state, NodePhase::ThroughSdk);
    let mut node = node_on_its_task();
    node.background = vec![LiveBackground { kind: "shell".into(), label: "make test".into(), since: "2026-11-30T09:00:00Z".into(), state: RunState::Running }];
    let live = LiveSnapshot { nodes: vec![node], ..LiveSnapshot::default() };
    for (lang, title, kind) in [(Lang::Es, "En segundo plano", "Comando"), (Lang::En, "In the background", "Command")] {
        let view = detail(&state, &live, Client::Tui, lang);
        let section = view.sections.iter().find(|section| section.id == "background").unwrap();
        assert_eq!(section.title.as_deref(), Some(title));
        let rows = rows_of(&view, "background");
        assert_eq!((rows[0].title.as_str(), rows[0].subtitle.as_deref()), ("make test", Some(kind)));
    }
}

// spec: task-screens/background-words/badge-counts
#[test]
fn the_badge_counts_subagents_and_commands_in_the_readers_language() {
    let mut state = quiet();
    node_in(&mut state, NodePhase::ThroughSdk);
    for (subagents, commands, lang, label, badge) in [
        (1, 2, Lang::Es, "En segundo plano", "1 subagente · 2 comandos"),
        (0, 1, Lang::Es, "En segundo plano", "1 comando"),
        (2, 1, Lang::En, "In the background", "2 subagents · 1 command"),
    ] {
        let node = LiveNode { background_running: LiveBackgroundCounts { subagents, commands, other: 0 }, ..node_on_its_task() };
        let live = LiveSnapshot { nodes: vec![node], ..LiveSnapshot::default() };
        assert_eq!(values(&detail(&state, &live, Client::Tui, lang), label), [badge]);
    }
}

// spec: task-screens/background-words/subagent-without-its-kind
#[test]
fn a_subagent_shows_its_description_and_model_not_its_kind() {
    let mut state = quiet();
    node_in(&mut state, NodePhase::ThroughSdk);
    let mut node = node_on_its_task();
    node.subagents = vec![LiveRun { label: "Trace the texts".into(), kind: Some("general-purpose".into()), model: Some("sonnet".into()),
        since: "2026-11-30T09:00:00Z".into(), ..Default::default() }];
    let live = LiveSnapshot { nodes: vec![node], ..LiveSnapshot::default() };
    let view = detail(&state, &live, Client::Tui, Lang::Es);
    let section = view.sections.iter().find(|section| section.id == "subagents").unwrap();
    assert_eq!(section.title.as_deref(), Some("Subagentes"));
    let rows = rows_of(&view, "subagents");
    assert_eq!((rows[0].title.as_str(), rows[0].subtitle.as_deref()), ("Trace the texts", Some("Sonnet")));
}

fn open_worktree(state: &mut DomainState, task: &str, path: &str, origin: alondra_domain_model::WorktreeOrigin) {
    state.tasks.get_mut(&task.into()).unwrap().worktrees.insert(path.into(), alondra_domain_model::TaskWorktree {
        origin, branch: None, discard: false, end: None,
    });
}

fn worktrees_of(state: &DomainState, live: &LiveSnapshot, client: Client, task: &str) -> Vec<String> {
    fn find(rows: &[Row], task: &str) -> Option<Vec<String>> {
        rows.iter().find_map(|row| if row.id == task { Some(row.worktrees.clone()) } else { find(&row.children, task) })
    }
    find(&active_blocks(state, live, client, Lang::En), task).unwrap_or_else(|| panic!("{task} is in the active list"))
}

// spec: task-screens/task-worktrees/every-origin
#[test]
fn a_live_task_lists_its_worktrees_whatever_made_them() {
    use alondra_domain_model::WorktreeOrigin::{Entered, Inherited, Subagent, Task};
    let mut state = quiet();
    for (path, origin) in [("/w/task", Task), ("/w/inherited", Inherited), ("/w/subagent", Subagent), ("/w/entered", Entered)] {
        open_worktree(&mut state, "t-1", path, origin);
    }
    for client in CLIENTS {
        assert_eq!(worktrees_of(&state, &LiveSnapshot::default(), client, "t-1"),
            ["/w/entered", "/w/inherited", "/w/subagent", "/w/task"], "{client:?}");
    }
}

// spec: task-screens/task-worktrees/paused-or-waiting-task
#[test]
fn a_paused_task_and_a_waiting_task_still_list_their_worktrees() {
    use alondra_domain_model::WorktreeOrigin::Task;
    let mut state = quiet();
    add_task(&mut state, "t-after", "Wait for the parser", TaskState::WaitingDependency);
    state.tasks.get_mut(&"t-after".into()).unwrap().dependencies = ["t-1".into()].into();
    add_task(&mut state, "t-asks", "Ask about the parser", TaskState::NeedsYou);
    add_task(&mut state, "t-room", "Start the parser", TaskState::NotStarted);
    open_worktree(&mut state, "t-1", "/w/paused", Task);
    open_worktree(&mut state, "t-after", "/w/waiting", Task);
    let mut question = fixture().interactions[&"i-1".into()].clone();
    question.id = "q-asks".into();
    question.scope = Scope::Task { task_id: "t-asks".into() };
    state.interactions.insert(question.id.clone(), question);
    open_worktree(&mut state, "t-asks", "/w/asking", Task);
    open_worktree(&mut state, "t-room", "/w/room", Task);
    let live = pacing_live(vec![queued("t-room", 1, SLOTS)],
        vec![paused_at("2026-11-30T09:00:00.000+00:00", LivePauseReason::User)], None);
    assert_eq!(worktrees_of(&state, &live, Client::Tui, "t-1"), ["/w/paused"]);
    assert_eq!(worktrees_of(&state, &live, Client::Tui, "t-after"), ["/w/waiting"]);
    assert_eq!(worktrees_of(&state, &live, Client::Tui, "t-asks"), ["/w/asking"]);
    assert_eq!(worktrees_of(&state, &live, Client::Tui, "t-room"), ["/w/room"]);
}

// spec: task-screens/task-worktrees/ended-worktree-not-listed
#[test]
fn a_worktree_that_has_ended_is_not_listed() {
    use alondra_domain_model::{WorktreeEnd, WorktreeOrigin::{Subagent, Task}};
    let mut state = quiet();
    open_worktree(&mut state, "t-1", "/w/open", Task);
    open_worktree(&mut state, "t-1", "/w/removed", Subagent);
    state.tasks.get_mut(&"t-1".into()).unwrap().worktrees.get_mut("/w/removed").unwrap().end = Some(WorktreeEnd::Removed);
    assert_eq!(worktrees_of(&state, &LiveSnapshot::default(), Client::Tui, "t-1"), ["/w/open"]);
}

// spec: task-screens/task-worktrees/ended-task-lists-none
#[test]
fn a_task_that_has_ended_lists_no_worktree() {
    use alondra_domain_model::WorktreeOrigin::Task;
    let mut state = quiet();
    add_task(&mut state, "t-live", "Still working", TaskState::Running);
    open_worktree(&mut state, "t-1", "/w/left", Task);
    for ended in [TaskState::Done, TaskState::Cancelled] {
        set_state(&mut state, "t-1", ended);
        let view = render(&state, &LiveSnapshot::default(), Client::Tui, Lang::En, "tasks?section=finished&after=0", "");
        let json = serde_json::to_string(&view).unwrap();
        assert!(!json.contains("/w/left") && !json.contains("worktrees"), "{ended:?}: {json}");
    }
}

// spec: task-screens/task-worktrees/status-json-carries-them
#[test]
fn the_row_a_status_json_task_entry_is_made_of_carries_the_worktrees() {
    use alondra_domain_model::WorktreeOrigin::Task;
    let mut state = quiet();
    open_worktree(&mut state, "t-1", "/w/task", Task);
    let blocks = active_blocks(&state, &LiveSnapshot::default(), Client::Tui, Lang::En);
    let row = blocks.iter().flat_map(|block| &block.children).chain(&blocks).find(|row| row.id == "t-1").expect("t-1 row");
    assert_eq!(serde_json::to_value(row).unwrap()["worktrees"], serde_json::json!(["/w/task"]));
}

/// The first task, in stages, whose only execution ran on `provider` with `account` if given, a named account
/// when it has one.
fn one_run(provider: Provider, named_account: Option<(&str, &str)>) -> DomainState {
    use alondra_domain_model::{ExecutionRole, ModelChooser, TaskModel, TaskRun, TaskStages};
    let mut state = quiet();
    if let Some((id, name)) = named_account {
        state.accounts = vec![account(provider, id, name, AccountState::SignedIn)];
    }
    state.tasks.get_mut(&"t-1".into()).unwrap().stages = TaskStages {
        staged: true,
        runs: vec![TaskRun { generation: 1, agent: "author-agent".into(), role: Some(ExecutionRole::Author), provider,
            account: named_account.map(|(id, _)| AccountId::parse(id).unwrap()),
            model: Some(TaskModel { model: "sonnet".into(), chosen_by: ModelChooser::Orchestrator }), reported: None }],
        ..TaskStages::default()
    };
    state
}

fn first_run(state: &DomainState) -> String {
    first_run_in(state, &LiveSnapshot::default())
}

fn run_facts(state: &DomainState, live: &LiveSnapshot) -> Vec<(String, String)> {
    facts(&render(state, live, Client::Tui, Lang::En, "task:t-1", "")).into_iter()
        .filter(|(label, _)| label.split_once(". ").is_some_and(|(number, _)| number.parse::<usize>().is_ok()))
        .collect()
}

fn first_run_in(state: &DomainState, live: &LiveSnapshot) -> String {
    run_facts(state, live).into_iter().find(|(label, _)| label.starts_with("1. ")).expect("the first execution is listed").1
}

// spec: task-screens/run-list/names-the-cost
#[test]
fn an_execution_says_what_it_cost() {
    let mut live = LiveSnapshot::default();
    live.run_costs.insert("t-1".into(), [("author-agent".to_owned(), 312)].into());
    assert_eq!(first_run_in(&one_run(Provider::Claude, None), &live), "Sonnet · Claude · $3.12");
}

// spec: task-screens/run-list/latest-twelve
#[test]
fn only_the_latest_twelve_executions_are_listed() {
    let mut state = one_run(Provider::Claude, None);
    let runs = &mut state.tasks.get_mut(&"t-1".into()).unwrap().stages.runs;
    let first = runs[0].clone();
    for n in 2..=13 {
        runs.push(alondra_domain_model::TaskRun { generation: n, agent: format!("agent-{n}").as_str().into(), ..first.clone() });
    }
    let numbers: Vec<_> = run_facts(&state, &LiveSnapshot::default()).into_iter()
        .map(|(label, _)| label.split('.').next().unwrap().to_owned()).collect();
    assert_eq!(numbers, (2..=13).map(|n| n.to_string()).collect::<Vec<_>>());
}

// spec: task-screens/run-list/names-the-provider
#[test]
fn an_execution_with_no_recorded_account_still_names_its_provider() {
    for (provider, name) in [(Provider::Claude, "Claude"), (Provider::Codex, "Codex"), (Provider::Antigravity, "Antigravity")] {
        assert_eq!(first_run(&one_run(provider, None)), format!("Sonnet · {name}"));
    }
}

// spec: task-screens/run-list/names-the-account
#[test]
fn an_execution_on_a_named_account_says_which() {
    for (provider, name) in [(Provider::Claude, "Claude"), (Provider::Codex, "Codex"), (Provider::Antigravity, "Antigravity")] {
        assert_eq!(first_run(&one_run(provider, Some(("work", "Trabajo")))), format!("Sonnet · {name} · Trabajo"));
    }
}
