//! The largest views of delivered work fit what a client takes over the relay.
use alondra_domain_model::{DomainState, ReadSnapshot, Request, TaskState};
use alondra_views::{Client, Lang, RenderContext, Transport, build};
use alondra_views_budget_fixture::{Shape, live, serialized, unit};
use std::sync::Arc;

/// The largest view a client takes over the relay.
const VIEW_BYTES: usize = 761_856;

/// `requests` delivered requests of `each` tasks, every title 200 characters long.
fn delivered_work(requests: usize, each: usize) -> DomainState {
    let seed = unit(Shape::Done);
    let task = seed.tasks.values().find(|task| task.state == TaskState::Done).expect("a delivered task").clone();
    let mut state = DomainState::new("budget-epoch");
    for request in 0..requests {
        let id = format!("r-budget-{request:04}");
        let mut asked = Request::new(id.as_str().into(), format!("Synthetic request {request}"));
        asked.title = Some(format!("{:x<200}", format!("Synthetic request {request} ")));
        asked.closed = true;
        state.requests.insert(asked.id.clone(), asked);
        for index in 0..each {
            let mut task = task.clone();
            task.id = format!("t-budget-{request:04}-{index:02}").into();
            task.request_id = id.as_str().into();
            task.title = format!("{:x<200}", format!("tarea {request} {index} "));
            task.dependencies.clear();
            task.agent_id = None;
            task.final_presentation = None;
            state.tasks.insert(task.id.clone(), task);
        }
    }
    state
}

fn assert_within_view_bytes(state: DomainState, key: &str, clients: &[Client]) {
    let committed = ReadSnapshot::build(Arc::new(state));
    let (state, index) = (committed.state(), committed.index());
    let live = live(state);
    for client in clients {
        let view = build(key, RenderContext {
            domain: state, index, live: &live, client: *client, lang: Lang::Es, transport: Transport::Relay,
            cursor: "budget", rendered_at: "",
        }).expect("the view renders");
        let size = serialized(&view).len();
        println!("{key} ({client:?}): {size} bytes");
        assert!(size <= VIEW_BYTES, "{key} ({client:?}) is {size} bytes");
    }
}

// spec: task-lists/finished-sections/page-within-budget
#[test]
fn the_heaviest_page_of_delivered_fits_the_view_budget() {
    assert_within_view_bytes(delivered_work(20, 15), "tasks?section=finished&after=0", &[Client::Tui, Client::Ios, Client::Mac]);
}

// spec: task-lists/search/search-within-budget
#[test]
fn the_largest_search_fits_the_view_budget() {
    assert_within_view_bytes(delivered_work(2200, 1), "search?q=tarea", &[Client::Tui, Client::Mac]);
}
