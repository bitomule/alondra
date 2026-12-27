//! The task list in the terminal, the TUI suite of the component `task-screens`: where the
//! selection goes around a group of several tasks.
use super::screens::{app_on, build, busy, rendered, task, turn_runs};
use super::*;
use alondra_domain_model::{Agent, DomainState, Request, Task, TaskState};
use alondra_views::LiveSnapshot;

/// A request «Ship it» with two tasks in `state`, beside the screens' own tasks.
fn with_group(state: TaskState) -> (DomainState, LiveSnapshot) {
    let (mut domain, live) = busy();
    let mut request = Request::new("r-ship".into(), "Ship it".into());
    request.title = Some("Ship it".into());
    request.closed = state == TaskState::Done;
    domain.requests.insert(request.id.clone(), request);
    for (id, title) in [("t-first", "First step"), ("t-second", "Second step")] {
        let mut task: Task = domain.tasks[&"t-weekly".into()].clone();
        (task.id, task.request_id, task.title, task.state, task.started) = (id.into(), "r-ship".into(), title.into(), state, true);
        if state == TaskState::Running {
            let agent = format!("a-{id}");
            task.agent_id = Some(agent.as_str().into());
            domain.agents.insert(agent.as_str().into(), Agent { id: agent.as_str().into(), name: title.into(), since: 0,
                phase: alondra_domain_model::NodePhase::ThroughSdk });
            turn_runs(&mut domain, id, &agent);
        }
        domain.tasks.insert(task.id.clone(), task);
    }
    (domain, live)
}

fn press(app: &mut App, code: KeyCode) {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
}

// spec: task-screens/request-groups/selection-skips-the-group [unit]
#[test]
fn moving_down_goes_from_the_row_above_a_group_to_its_first_task() {
    let (domain, live) = with_group(TaskState::Running);
    let mut app = app_on(Screen::Tasks, build(&domain, &live, "tasks"));
    let shown = app.shown_home().unwrap();
    let rows = view_render::rows(&shown);
    let group = rows.iter().position(|(row, _)| row.id.contains("group:r-ship")).expect("a group");
    let group_id = rows[group].0.id.clone();
    let first = rows[group].0.children[0].id.clone();
    let entries = view_render::entries(&shown, &app.open_sections, &app.open_rows);
    let at = entries.iter().position(|(id, _, _)| *id == first).unwrap();
    let above = entries[..at].iter().rev().find(|(id, _, link)| link.is_some() && *id != group_id).unwrap().0.clone();
    drop(rows);
    drop(shown);
    app.sel = Some(Key(above));
    app.reconcile();
    let _ = rendered(&mut app, 120, 40);
    press(&mut app, KeyCode::Down);
    assert_eq!(app.sel.as_ref().map(|key| key.0.as_str()), Some(first.as_str()));
}

// spec: task-screens/request-groups/folded-group-shows-its-tasks [unit]
#[test]
fn enter_on_a_folded_group_shows_its_tasks_on_the_list() {
    let (domain, live) = with_group(TaskState::Done);
    let mut app = app_on(Screen::Tasks, build(&domain, &live, "tasks"));
    app.open_sections.insert("finished".into());
    app.on_msg(Msg::ViewSection { section: "finished".into(), key: "tasks?section=finished&after=0".into(), result: Ok(build(&domain, &live, "tasks?section=finished&after=0")) });
    app.sel = Some(Key("r-ship".into()));
    app.reconcile();
    let folded = rendered(&mut app, 120, 40);
    assert!(folded.contains("Ship it") && !folded.contains("First step"), "{folded}");
    press(&mut app, KeyCode::Enter);
    let open = rendered(&mut app, 120, 40);
    assert!(open.contains("First step") && open.contains("Second step"), "{open}");
    assert!(app.screen == Screen::Tasks && app.view_navigation.is_empty() && app.reader.is_none(), "still the list");
}

/// 2 tasks whose question waits for the user, 3 whose node runs a turn and 4 that wait for a free slot.
fn three_groups() -> DomainState {
    use alondra_domain_model::{Author, CardKind, CardSpec, Interaction, InteractionPayload, Recipient, Scope};
    let mut domain = DomainState::new("screens");
    domain.revision = 1;
    domain.requests.insert("r".into(), Request::new("r".into(), "Work".into()));
    for n in 0..3 {
        let (id, agent) = (format!("t-work-{n}"), format!("a-work-{n}"));
        domain.agents.insert(agent.as_str().into(), Agent { id: agent.as_str().into(), name: agent.clone(), since: 0,
            phase: alondra_domain_model::NodePhase::ThroughSdk });
        domain.tasks.insert(id.as_str().into(), task(&id, "r", Some(&agent), "Works", TaskState::Running));
        turn_runs(&mut domain, &id, &agent);
    }
    for n in 0..4 {
        let id = format!("t-queue-{n}");
        domain.tasks.insert(id.as_str().into(), task(&id, "r", None, "Waits for a slot", TaskState::NotStarted));
    }
    for n in 0..2 {
        let id = format!("t-ask-{n}");
        domain.tasks.insert(id.as_str().into(), task(&id, "r", None, "Asks", TaskState::NeedsYou));
        let card = format!("q-{n}");
        domain.interactions.insert(card.as_str().into(), Interaction {
            id: card.as_str().into(), scope: Scope::Task { task_id: id.as_str().into() }, author: Author::System,
            recipient: Recipient::User, body: "Which way?".into(), blocking: true, subject: None,
            payload: InteractionPayload::Question { options: vec![], answer: None }, revision: 1, order: n as u64 + 1, withdrawn: false,
            card: CardSpec::new(CardKind::Decide, "Choose the way"), attachments: vec![], system_card: None, clarification: None,
            snoozed_until: None, resurfaced_at_revision: None, shortened: false,
        });
    }
    domain
}

// spec: task-screens/waiting-group/tui-header [unit]
#[test]
fn the_header_shows_the_same_three_counts() {
    let domain = three_groups();
    let mut app = app_on(Screen::Tasks, build(&domain, &LiveSnapshot::default(), "tasks"));
    app.loaded = true;
    let header = rendered(&mut app, 200, 30).lines().next().unwrap_or_default().to_owned();
    for count in ["2 en bandeja", "3 trabajando", "4 en cola"] {
        assert!(header.contains(count), "«{count}» in {header}");
    }
    assert!(!header.contains("en espera") && !header.contains("en pausa"), "{header}");
}
