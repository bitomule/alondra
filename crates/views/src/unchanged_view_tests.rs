use super::*;

const SCREENS: [&str; 6] = ["task:t-1", "request:r-1", "new_request", "schedule:new", "accounts", "machine"];
const CLIENTS: [Client; 3] = [Client::Ios, Client::Mac, Client::Tui];

fn shown(state: &DomainState, client: Client, key: &str) -> View {
    render(state, &LiveSnapshot::default(), client, Lang::En, key, "2026-09-30T10:00:00Z")
}

fn version_of(state: &DomainState, client: Client, key: &str) -> String {
    shown(state, client, key).version
}

/// The screens read again after the change, each with what it shows different.
fn read_again(before: &DomainState, after: &DomainState, keys: &[&str]) -> Vec<String> {
    CLIENTS.iter().flat_map(|client| keys.iter().map(move |key| (*client, *key)))
        .map(|(client, key)| (client, key, shown(before, client, key), shown(after, client, key)))
        .filter(|(.., before, after)| before.version != after.version)
        .map(|(client, key, before, after)| {
            let lines = |view: &View| serde_json::to_string_pretty(view).unwrap().lines().map(str::to_owned).collect::<Vec<_>>();
            let (before, after) = (lines(&before), lines(&after));
            let different: Vec<_> = after.iter().filter(|line| !before.contains(line) && !line.contains("\"version\"")).collect();
            format!("{client:?} {key}: {different:?}")
        }).collect()
}

/// The fixture after the commands that made it.
fn at_rest() -> DomainState {
    let mut state = fixture();
    state.revision = 9;
    state
}

/// Another request with a task of its own, both made by the last command.
fn work_elsewhere(state: &mut DomainState) {
    state.revision += 1;
    state.requests.insert("r-9".into(), Request::new("r-9".into(), "Something else".into()));
    let mut task = state.tasks[&"t-1".into()].clone();
    (task.id, task.request_id, task.title) = ("t-9".into(), "r-9".into(), "Something else".into());
    (task.final_presentation, task.state, task.revision) = (None, TaskState::Running, state.revision);
    state.tasks.insert(task.id.clone(), task);
}

// spec: app-resend/reads/what-happens-elsewhere-in-alondra-leaves-the-other-screens-unread
#[test]
fn what_happens_elsewhere_keeps_the_version_of_every_other_screen() {
    let before = at_rest();
    let mut after = at_rest();
    work_elsewhere(&mut after);
    assert_ne!(version_of(&before, Client::Ios, "tasks"), version_of(&after, Client::Ios, "tasks"), "the list shows the new task");
    assert_eq!(read_again(&before, &after, &SCREENS), Vec::<String>::new());
}

#[test]
fn a_command_that_no_screen_shows_keeps_every_version() {
    let (before, mut after) = (at_rest(), at_rest());
    after.revision += 1;
    let keys = ["tasks", "card:i-1", "card:i-2", "card:i-3", "schedules", "mcp_servers", "programs", "model_prices"];
    assert_eq!(read_again(&before, &after, &[&SCREENS[..], &keys[..]].concat()), Vec::<String>::new());
    for (client, key) in [(Client::Ios, "home"), (Client::Mac, "sidebar"), (Client::Tui, "home")] {
        assert_eq!(version_of(&before, client, key), version_of(&after, client, key), "{client:?} {key}");
    }
}

#[test]
fn what_a_screen_shows_changes_its_version() {
    let (before, mut after) = (at_rest(), at_rest());
    after.revision += 1;
    let task = after.tasks.get_mut(&"t-1".into()).unwrap();
    (task.title, task.revision) = ("Build another feature".into(), 10);
    assert_eq!(read_again(&before, &after, &["task:t-1", "request:r-1", "tasks"]).len(), 9);
}

/// The apps take the general counts from the feed's answer, and only the screens that draw the ones
/// that came inside them are read again for them.
#[test]
fn the_general_counts_change_only_the_screens_that_draw_them() {
    let of = |client: Client, key: &str, badge: u32| {
        let mut view = render(&fixture(), &LiveSnapshot::default(), client, Lang::En, key, "");
        view.status.badge = badge;
        crate::version(&view)
    };
    let moved = |client: Client, key: &str| of(client, key, 1) != of(client, key, 2);
    for (client, key) in [(Client::Mac, "sidebar"), (Client::Tui, "home"), (Client::Tui, "tasks"), (Client::Tui, "schedules")] {
        assert!(moved(client, key), "{client:?} {key}");
    }
    for (client, key) in [(Client::Ios, "home"), (Client::Ios, "tasks"), (Client::Mac, "tasks"), (Client::Tui, "task:t-1")] {
        assert!(!moved(client, key), "{client:?} {key}");
    }
}

#[test]
fn a_page_of_ended_work_stays_the_same_while_active_work_changes() {
    let mut before = at_rest();
    before.requests.insert("r-8".into(), Request::new("r-8".into(), "Done before".into()));
    let mut ended = before.tasks[&"t-1".into()].clone();
    (ended.id, ended.request_id, ended.state, ended.final_presentation) = ("t-8".into(), "r-8".into(), TaskState::Done, None);
    before.tasks.insert(ended.id.clone(), ended);
    let mut after = before.clone();
    work_elsewhere(&mut after);
    after.tasks.get_mut(&"t-1".into()).unwrap().state = TaskState::Running;
    let page = "tasks?section=finished&after=0";
    let shown = render(&after, &LiveSnapshot::default(), Client::Ios, Lang::En, page, "");
    assert_eq!(shown.sections.iter().map(|section| (section.id.as_str(), section.items.len())).collect::<Vec<_>>(), [("finished", 1)]);
    assert_eq!(read_again(&before, &after, &[page]), Vec::<String>::new());
}
