// implements: worktree-volume
//! The worktrees a node's hooks ask for, over the daemon's own route.
use crate::engine_tests::Kernel as _;
use crate::engine_tests::engine_fixtures::orchestrator_tools::*;
use crate::test_support::Directory;
use alondra_domain_model::*;
use alondra_engine_doubles::worktrees::{FAKE_VOLUME, repository};
use serde_json::{Value, json};

// spec: worktree-volume/placement/subagent-worktree-is-made-in-the-folder [unit]
#[tokio::test]
async fn a_worktree_a_nodes_hook_asks_for_is_made_in_the_worktrees_folder_and_recorded_as_its_tasks() {
    super::wired();
    let root = Directory::new();
    let (home, app, volume) = (root.join("home"), root.join("App"), root.join("volume"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&volume).unwrap();
    repository(&app);
    drop(crate::engine_tests::open(&home).unwrap());
    let daemon = crate::domain_bootstrap::DomainDaemon::open(&home, &alondra_store_sqlite::Sqlite(&alondra_domain_rules::Rules)).unwrap();
    let domain = daemon.domain();
    // The Mac has the dedicated volume and nothing names it yet.
    let volume = volume.canonicalize().unwrap();
    std::fs::write(home.join(FAKE_VOLUME), volume.to_str().unwrap()).unwrap();
    command(domain.kernel(), user(), Command::CreateRequest { request_id: "r".into(), body: "Parse the list".into(), auto_merge: false, maintenance: false, message: false });
    command(domain.kernel(), Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: "t".into(), request_id: "r".into(), title: "Parser".into(),
        agent_id: None, review_prs: false, dependencies: Default::default(), stack: None,
        launch: Some(LaunchPlan::new("node", app.to_str().unwrap())), });
    command(domain.kernel(), Actor::System, Command::RegisterAgent { agent_id: "worker".into(), name: "parser".into(), at: 0 });
    command(domain.kernel(), Actor::Orchestrator { generation: 0 }, Command::AssignTask { task_id: "t".into(), agent_id: "worker".into(), model: None });
    let worker = domain.bind_agent("worker").unwrap().expose_for_child_environment().to_owned();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/agents/worktree", listener.local_addr().unwrap());
    let router = crate::domain_bootstrap::router(daemon.clone()).layer(axum::middleware::from_fn_with_state(daemon.auth(), crate::auth::guard));
    let server = tokio::spawn(async move {
        axum::serve(listener, router.into_make_service_with_connect_info::<std::net::SocketAddr>()).await.unwrap();
    });
    let client = reqwest::Client::new();
    let call = async |bearer: &str, body: Value| -> Value {
        client.post(&url).bearer_auth(bearer).json(&body).send().await.unwrap().json().await.unwrap()
    };
    let create = |name: &str| json!({"action": "create", "cwd": app.to_str().unwrap(), "name": name});
    let record = |path: &str| domain.state().tasks[&"t".into()].worktrees.get(path).cloned();

    let made = call(&worker, create("agent-a1")).await;
    let subagent = volume.join("App/t--agent-a1").to_str().unwrap().to_owned();
    assert_eq!(made["path"], json!(subagent), "{made}");
    assert!(std::path::Path::new(&subagent).join(".git").is_file());
    let recorded = record(&subagent).expect("recorded as it is made");
    assert_eq!((recorded.origin, recorded.branch.as_deref(), recorded.end), (WorktreeOrigin::Subagent, Some("worktree-agent-a1"), None));

    let entered = call(&worker, create("fix/list")).await["path"].as_str().unwrap().to_owned();
    assert_eq!(entered, volume.join("App/t--fix+list").to_str().unwrap());
    assert_eq!(record(&entered).unwrap().origin, WorktreeOrigin::Entered);

    assert_eq!(call(&worker, create("../outside")).await["code"], "invalid_input");
    assert_eq!(call(&"0".repeat(64), create("agent-a2")).await["code"], "forbidden");

    let remove = |path: &str| json!({"action": "remove", "path": path});
    std::fs::write(std::path::Path::new(&subagent).join("draft.rs"), "half").unwrap();
    let refused = call(&worker, remove(&subagent)).await;
    assert_eq!(refused["code"], "worktree_unsaved", "{refused}");
    assert!(std::path::Path::new(&subagent).join("draft.rs").is_file());
    assert_eq!(record(&subagent).unwrap().end, None);

    assert_eq!(call(&worker, remove(app.to_str().unwrap())).await["code"], "not_found");
    assert_eq!(call(&worker, remove(&entered)).await, json!({"removed": true}));
    assert!(!std::path::Path::new(&entered).exists());
    assert_eq!(record(&entered).unwrap().end, Some(WorktreeEnd::Removed));
    server.abort();
}
