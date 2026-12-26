// implements: daemon-memory
//! What the daemon keeps allocated while a phone asks for screens and the domain changes.
use super::observation::{Metric, Observation};
use super::routes::respond;
use alondra_domain_model::{Actor, Command, CommandEnvelope, LaunchPlan, PROTOCOL_VERSION};
use alondra_view_model::Transport;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};

static KEPT: AtomicI64 = AtomicI64::new(0);

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        KEPT.fetch_add(layout.size() as i64, Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        KEPT.fetch_add(layout.size() as i64, Relaxed);
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        KEPT.fetch_sub(layout.size() as i64, Relaxed);
        unsafe { System.dealloc(pointer, layout) }
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        KEPT.fetch_add(size as i64 - layout.size() as i64, Relaxed);
        unsafe { System.realloc(pointer, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The bytes every thread of the process keeps allocated.
pub(super) fn kept_bytes() -> i64 { KEPT.load(Relaxed) }

const NODES: usize = 1_000;
const ROUNDS: usize = 25;
const CEILING: i64 = 8 * 1024 * 1024;

/// The bytes are the whole process's, so the loop runs in a process of its own: this same test,
/// started again alone.
// spec: daemon-memory/served-screens/phone-loop-stays-small [unit]
#[test]
fn the_phones_loop_keeps_no_whole_copy_of_the_live_data() {
    const ALONE: &str = "ALONDRA_LIVE_MEMORY_ALONE";
    if std::env::var_os(ALONE).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "views::live_memory_tests::the_phones_loop_keeps_no_whole_copy_of_the_live_data", "--nocapture"])
            .env(ALONE, "1").output().unwrap();
        let printed = String::from_utf8_lossy(&output.stdout);
        println!("{printed}");
        assert!(output.status.success(), "{printed}\n{}", String::from_utf8_lossy(&output.stderr));
        return;
    }
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    let domain: Arc<dyn alondra_engine_ports::Runtime> = Arc::new(crate::engine_tests::open(&home).unwrap());
    let observation = Observation::armed();
    observation.start();
    let client = crate::client_routes::Client::open_observed(domain.clone(), &home, Default::default(), observation.clone());
    let commit = |actor: Actor, id: String, command: Command| {
        let state = domain.state();
        let envelope = CommandEnvelope {
            protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: id.into(),
            expected_revision: state.revision, command,
        };
        domain.execute(&actor, &envelope, None, || Ok(())).unwrap();
    };
    let orchestrator = || Actor::Orchestrator { generation: 0 };
    commit(orchestrator(), "request".into(), Command::CreateRequest {
        request_id: "request".into(), body: "Export the reports".into(), auto_merge: false, maintenance: false, message: false,
    });
    commit(orchestrator(), "title".into(), Command::TitleRequest { request_id: "request".into(), title: "Export the reports".into() });
    for n in 0..ROUNDS {
        commit(orchestrator(), format!("task-{n}"), Command::CreateTask {
            priority: Default::default(), plan_items: None, continues: None, task_id: format!("task-{n}").into(),
            request_id: "request".into(), title: format!("Export report {n}"), agent_id: None, review_prs: true,
            dependencies: Default::default(), stack: None, launch: Some(LaunchPlan::new("node", home.to_str().unwrap())),
        });
    }
    let register = |n: usize| commit(Actor::System, format!("node-{n}"), Command::RegisterAgent {
        agent_id: format!("node-{n}").into(), name: format!("reports/node-{n}"), at: 0,
    });
    (0..NODES).for_each(register);

    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let round = |n: usize| {
        register(NODES + n);
        let open = ["home".to_owned(), "tasks".to_owned(), format!("task:task-{}", n % ROUNDS)];
        let views = open.iter().map(|key| format!("{key}@v0000000000000000")).collect::<Vec<_>>().join(",");
        runtime.block_on(async {
            let feed = super::feed::handle(&client, "phone", &format!("protocol=1&client=ios&lang=en&wait=0&views={views}"), Transport::Relay).await;
            assert_eq!(feed.status(), axum::http::StatusCode::OK);
            for key in &open {
                let view = respond(&client, key, "protocol=1&client=ios&lang=en", Transport::Relay, None).await;
                assert_eq!(view.status(), axum::http::StatusCode::OK, "{key}");
            }
        });
    };
    let before = kept_bytes();
    round(0);
    let first = kept_bytes();
    (1..ROUNDS).for_each(round);
    let kept = kept_bytes() - first;
    println!("the first round keeps {} bytes, the {} after it {kept}; live entries {:?}; whole copies made {}",
        first - before, ROUNDS - 1, client.live_snapshots.held(&client), observation.totals().metrics[Metric::Materializations as usize]);
    assert!(kept <= CEILING, "after the first round the phone's loop keeps {kept} bytes more, over the {CEILING} of the ceiling");
}
