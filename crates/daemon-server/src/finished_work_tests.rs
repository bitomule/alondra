use crate::auth::Auth;
use crate::domain_bootstrap::DomainDaemon;
use crate::engine_tests::Kernel as _;
use alondra_core::now_millis;
use alondra_engine_ports::Runtime;
use alondra_engine_ports::finished_work::{Reader, Use};
use alondra_domain_model::{Actor, Command, LaunchPlan};
use alondra_store_sqlite::DomainStore;
use alondra_store_sqlite::testing::execute;
use crate::finished_history::{Card, FinishedHistory, HOUR, START};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::Arc;

const DAY: i64 = 24 * HOUR;

struct Server {
    _home: crate::test_support::Directory,
    base: String,
    http: reqwest::Client,
    domain: Arc<dyn Runtime>,
    server: tokio::task::JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.server.abort();
    }
}

fn assign_two_agents(store: &mut DomainStore) {
    let orchestrator = Actor::Orchestrator { generation: 0 };
    execute(store, &orchestrator, "request", Command::CreateRequest { request_id: "now".into(), body: "Work of today".into(), auto_merge: false, maintenance: false, message: false });
    execute(store, &orchestrator, "title", Command::TitleRequest { request_id: "now".into(), title: "Work of today".into() });
    execute(store, &Actor::System, "agent-idle", Command::RegisterAgent { agent_id: "idle".into(), name: "idle".into(), at: 0 });
    for (agent, project) in [("ana", Some("shop")), ("leo", None)] {
        execute(store, &Actor::System, &format!("agent-{agent}"), Command::RegisterAgent { agent_id: agent.into(), name: agent.into(), at: 0 });
        execute(store, &orchestrator, &format!("task-{agent}"), Command::CreateTask {
            priority: Default::default(), plan_items: None, continues: None, task_id: format!("{agent}-task").as_str().into(), request_id: "now".into(), title: "Work under way".into(),
            agent_id: Some(agent.into()), review_prs: false, dependencies: Default::default(), stack: None,
            launch: Some(LaunchPlan { project: project.map(Into::into), ..LaunchPlan::new(agent, "/tmp") }),
        });
    }
}

impl Server {
    /// A daemon on a history where the agent "ana" works on a task of "shop" and "leo" on one of no
    /// project.
    async fn over(write: impl FnOnce(&FinishedHistory)) -> Self {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir_all(&home).unwrap();
        drop(crate::engine_tests::open(&home).unwrap());
        let database = alondra_engine_ports::journal::active_path(&home);
        assign_two_agents(&mut DomainStore::open(&database, &alondra_domain_rules::Rules).unwrap());
        let history = FinishedHistory::on(&database);
        write(&history);
        drop(history);
        Auth::open(&home).unwrap();
        let state = DomainDaemon::open(&home, &alondra_store_sqlite::Sqlite(&alondra_domain_rules::Rules)).unwrap();
        let domain = state.domain();
        let app = crate::domain_bootstrap::router(state.clone()).layer(axum::middleware::from_fn_with_state(state.auth(), crate::auth::guard));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap() });
        Self { _home: home, base, http: reqwest::Client::new(), domain, server }
    }

    fn agent(&self, agent: &str) -> String {
        self.domain.kernel().bind_agent(agent).unwrap().expose_for_child_environment().to_owned()
    }

    fn orchestrator(&self) -> String {
        self.domain.kernel().bind_orchestrator("execution-1").unwrap().expose_for_child_environment().to_owned()
    }

    async fn post(&self, path: &str, bearer: Option<&str>, body: Value) -> Value {
        let request = self.http.post(format!("{}/finished-work/{path}", self.base)).json(&body);
        let request = match bearer { Some(bearer) => request.bearer_auth(bearer), None => request };
        request.send().await.unwrap().json().await.unwrap()
    }

    async fn search(&self, bearer: &str, words: &str) -> Value {
        self.post("search", Some(bearer), json!({"words": words})).await
    }

    async fn uses(&self, period: &str) -> Value {
        self.http.get(format!("{}/metrics/search?period={period}", self.base)).send().await.unwrap().json().await.unwrap()
    }
}

fn projects(found: &Value) -> Vec<&str> {
    let mut projects: Vec<&str> = found["results"].as_array().unwrap_or_else(|| panic!("{found}")).iter().map(|hit| hit["project"].as_str().unwrap()).collect();
    projects.sort_unstable();
    projects
}

fn marmot_tasks(history: &FinishedHistory) {
    for project in ["shop", "blog"] {
        history.request(&format!("{project}-request"), "A request", "Do it", Some(project));
        history.task(&format!("{project}-task"), &format!("{project}-request"), "The marmot", "done", Some(project), START);
    }
}

// spec: finished-work/access/the-orchestrator-searches-every-project [unit]
#[tokio::test]
async fn the_orchestrator_searches_every_project() {
    let server = Server::over(marmot_tasks).await;
    assert_eq!(projects(&server.search(&server.orchestrator(), "marmot").await), ["blog", "shop"]);
}

// spec: finished-work/access/the-orchestrator-can-keep-to-one-project [unit]
#[tokio::test]
async fn the_orchestrator_can_keep_to_one_project() {
    let server = Server::over(marmot_tasks).await;
    let found = server.post("search", Some(&server.orchestrator()), json!({"words": "marmot", "project": "shop"})).await;
    assert_eq!((projects(&found), &found["total"]), (vec!["shop"], &json!(1)));
}

// spec: finished-work/access/an-agent-never-finds-the-work-of-another-project [unit]
#[tokio::test]
async fn an_agent_never_finds_the_work_of_another_project() {
    let server = Server::over(|history| {
        for project in ["shop", "blog"] {
            let (request, task) = (format!("{project}-request"), format!("{project}-task"));
            history.request(&request, "Marmot request", "Do it", Some(project));
            history.task(&task, &request, "Marmot task", "done", Some(project), START);
            history.card_of_task(&task, Card::delivery(&format!("{project}-result"), "Marmot result", ""));
            history.card_of_task(&task, Card::question(&format!("{project}-choice"), "Marmot choice").answered("both", None, "ana"));
        }
    }).await;
    let found = server.search(&server.agent("ana"), "marmot").await;
    assert_eq!((projects(&found), &found["total"]), (vec!["shop"; 4], &json!(4)));
    assert_eq!(server.search(&server.orchestrator(), "marmot").await["total"], 8);
}

// spec: finished-work/access/an-agent-that-names-a-project-is-refused [unit]
#[tokio::test]
async fn an_agent_that_names_a_project_is_refused() {
    let server = Server::over(marmot_tasks).await;
    let refused = server.post("search", Some(&server.agent("ana")), json!({"words": "marmot", "project": "blog"})).await;
    assert_eq!((&refused["code"], &refused["message"]), (&json!("forbidden"), &json!("An agent searches only the project of its task")));
}

// spec: finished-work/access/work-of-another-project-looks-the-same-to-an-agent-as-work-that-does-not-exist [unit]
#[tokio::test]
async fn work_of_another_project_looks_the_same_as_work_that_does_not_exist() {
    let server = Server::over(|history| {
        marmot_tasks(history);
        history.card_of_task("blog-task", Card::delivery("result", "Done", "Text"));
    }).await;
    let ana = server.agent("ana");
    let other = server.post("open", Some(&ana), json!({"reference": "delivery:result"})).await;
    let missing = server.post("open", Some(&ana), json!({"reference": "delivery:missing"})).await;
    assert_eq!(other["code"], "not_found");
    assert_eq!(other, missing);
    assert_eq!(server.post("open", Some(&server.orchestrator()), json!({"reference": "delivery:result"})).await["project"], "blog");
}

// spec: finished-work/access/the-project-of-a-request [unit]
#[tokio::test]
async fn the_project_of_a_request() {
    let cases: [(Option<&str>, &[&str], u64); 4] = [(Some("shop"), &[], 1), (None, &["shop", "shop"], 1), (None, &["shop", "blog"], 0), (None, &[], 0)];
    for (project, tasks, results) in cases {
        let server = Server::over(|history| {
            history.request("asked", "A request", "The marmot", project);
            for (n, project) in tasks.iter().enumerate() {
                history.task(&format!("t{n}"), "asked", "A task", "done", Some(project), START);
            }
        }).await;
        assert_eq!(server.search(&server.agent("ana"), "marmot").await["total"], results, "{project:?} {tasks:?}");
    }
}

// spec: finished-work/access/the-agent-of-a-task-without-a-project-searches-nothing [unit]
#[tokio::test]
async fn the_agent_of_a_task_without_a_project_searches_nothing() {
    let server = Server::over(|history| {
        history.request("asked", "A request", "Do it", None);
        history.task("loose", "asked", "The marmot", "done", None, START);
    }).await;
    let refused = server.search(&server.agent("leo"), "marmot").await;
    assert_eq!((&refused["code"], &refused["message"]), (&json!("no_project"), &json!("Your task belongs to no project, so it has no finished work to search")));
    assert_eq!(server.search(&server.orchestrator(), "marmot").await["total"], 1);
}

// spec: finished-work/access/only-a-current-agent-or-the-orchestrator-can-search [unit]
#[tokio::test]
async fn only_a_current_agent_or_the_orchestrator_can_search() {
    let server = Server::over(marmot_tasks).await;
    let old = server.agent("ana");
    server.agent("ana");
    let without_task = server.agent("idle");
    for bearer in [None, Some("a".repeat(64)), Some(old), Some(without_task)] {
        for (path, body) in [("search", json!({"words": "marmot"})), ("open", json!({"reference": "task:shop-task"}))] {
            assert_eq!(server.post(path, bearer.as_deref(), body).await["code"], "forbidden", "{path} with {bearer:?}");
        }
    }
}

// spec: finished-work/usage/searches-and-openings-are-counted [unit]
#[tokio::test]
async fn searches_and_openings_are_counted() {
    let server = Server::over(marmot_tasks).await;
    let (orchestrator, ana) = (server.orchestrator(), server.agent("ana"));
    server.search(&orchestrator, "marmot").await;
    server.search(&orchestrator, "nothing").await;
    server.search(&ana, "marmot").await;
    for reference in ["task:shop-task", "request:shop-request"] {
        assert_eq!(server.post("open", Some(&ana), json!({"reference": reference})).await["reference"], reference);
    }
    assert_eq!(server.uses("30d").await, json!({"orchestrator": {"searches": 2, "found": 1, "opened": 0}, "agents": {"searches": 1, "found": 1, "opened": 2}}));
}

// spec: finished-work/usage/following-pages-and-refused-calls-do-not-count [unit]
#[tokio::test]
async fn following_pages_and_refused_calls_do_not_count() {
    let server = Server::over(|history| {
        history.request("asked", "A request", "Do it", Some("shop"));
        for n in 0..25 {
            history.task(&format!("t{n}"), "asked", "The marmot", "done", Some("shop"), START + n * HOUR);
        }
        history.card_of_task("t0", Card::delivery("long", "Done", &"text ".repeat(6_000)));
    }).await;
    let ana = server.agent("ana");
    for (path, query, pages) in [("search", json!({"words": "marmot"}), 3), ("open", json!({"reference": "delivery:long"}), 3)] {
        let (mut offset, mut read) = (json!(0), 0);
        while !offset.is_null() {
            let mut query = query.clone();
            query["offset"] = offset;
            offset = server.post(path, Some(&ana), query).await["next"].clone();
            read += 1;
        }
        assert_eq!(read, pages, "{path}");
    }
    assert_eq!(server.search(&ana, "").await["code"], "invalid_input");
    assert_eq!(server.uses("30d").await["agents"], json!({"searches": 1, "found": 1, "opened": 1}));
}

// spec: finished-work/usage/the-count-is-read-from-the-command-line [unit]
#[tokio::test]
async fn the_uses_of_a_period_are_only_those_of_its_days() {
    let server = Server::over(|_| {}).await;
    {
        let mut store = server.domain.store().lock().unwrap();
        for n in 0..12 {
            store.count_finished_work_use(Reader::Orchestrator, Use::Search { found: n < 9 }, now_millis() - 10 * DAY).unwrap();
        }
        for _ in 0..5 {
            store.count_finished_work_use(Reader::Orchestrator, Use::Opening, now_millis() - 10 * DAY).unwrap();
        }
    }
    assert_eq!(server.uses("30d").await["orchestrator"], json!({"searches": 12, "found": 9, "opened": 5}));
    assert_eq!(server.uses("7d").await["orchestrator"], json!({"searches": 0, "found": 0, "opened": 0}));
    assert_eq!(server.uses("1y").await["code"], "invalid_input");
}
