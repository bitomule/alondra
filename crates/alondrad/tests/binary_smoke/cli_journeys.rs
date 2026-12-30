// implements: spec-summaries
//! One v2-only daemon on a temporary HOME. A fake Claude session speaks to it the
//! way a real one does: through the real `alondra mcp-node` binary with the
//! capability the daemon issued it.
use alondra_engine_live::node_reports::ReportsOf as _;
use alondra_engine_ports::Runtime as _;
use alondra_daemon_server::auth;
use alondra_daemon_server::domain_bootstrap::{DomainDaemon, router};
use alondra_engine_kernel::domain_runtime::DomainRuntime;
use alondra_domain_model::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Stdio};
use std::sync::Arc;

fn alondra_binary() -> PathBuf {
    let path = option_env!("CARGO_BIN_EXE_alondra")
        .expect("the alondra binary is a Bazel data dependency of this test");
    std::fs::canonicalize(path).unwrap_or_else(|_| PathBuf::from(path))
}

struct Daemon {
    domain: Arc<DomainRuntime>,
    auth: Arc<auth::Auth>,
    port: u16,
    server: tokio::task::JoinHandle<()>,
}

impl Daemon {
    async fn start(home: &Path) -> Self {
        drop(crate::engine::open(home).unwrap());
        let state = alondrad::open_daemon(home, &alondra_store_sqlite::Sqlite(&alondra_domain_rules::Rules)).unwrap();
        let domain = DomainRuntime::shared(state.domain());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let auth = state.auth();
        let state_auth = auth.clone();
        let app = router(state).layer(axum::middleware::from_fn_with_state(auth, auth::guard));
        let server = tokio::spawn(async move {
            axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
        });
        let auth = state_auth;
        Self { domain, auth, port, server }
    }

    async fn stop(self) {
        self.server.abort();
        let _ = self.server.await;
        drop(self.domain);
    }

    fn execute(&self, actor: Actor, id: &str, command: Command) -> CommandOutcome {
        let state = self.domain.state().unwrap();
        self.domain.execute(&actor, &CommandEnvelope {
            protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(),
            command_id: id.into(), expected_revision: state.revision, command,
        }, None, || Ok(())).unwrap()
    }
}

/// The fake session's MCP side: the real entrypoint, started as Claude Code
/// would start it, with the environment the launcher handed the session.
fn mcp(home: &Path, port: u16, credential: (&str, &str), calls: Vec<(&str, Value)>) -> Vec<Value> {
    let mut child = Process::new(alondra_binary())
        .arg("mcp-node")
        .env("ALONDRA_HOME", home)
        .env("ALONDRA_PORT", port.to_string())
        .env("ALONDRA_DOMAIN_PROTOCOL", "2")
        .env_remove("ALONDRA_DOMAIN_CAPABILITY")
        .env(credential.0, credential.1)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().unwrap();
    let stdin = child.stdin.as_mut().unwrap();
    writeln!(stdin, "{}", json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18"}})).unwrap();
    for (index, (tool, arguments)) in calls.iter().enumerate() {
        writeln!(stdin, "{}", json!({"jsonrpc":"2.0","id":index + 1,"method":"tools/call",
            "params":{"name":tool,"arguments":arguments}})).unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let replies: Vec<Value> = output.stdout.split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice(line).unwrap()).collect();
    assert_eq!(replies.len(), calls.len() + 1, "{replies:?}");
    replies[1..].to_vec()
}

fn tool_text(reply: &Value) -> (bool, String) {
    let result = &reply["result"];
    (result["isError"] == true, result["content"][0]["text"].as_str().unwrap_or_default().to_owned())
}

const SESSION: &str = "ab1234cd-0000-4000-8000-000000000000";

/// A node working on a task of its own: the node, the task and the bearer the daemon issued it,
/// which the node's MCP server presents.
fn node_and_bearer(daemon: &Daemon, title: &str) -> (String, TaskId) {
    daemon.execute(Actor::Orchestrator { generation: 0 }, "request", Command::CreateRequest {
        request_id: "r-1".into(), body: title.into(), auto_merge: false, maintenance: false, message: false,
    });
    daemon.execute(Actor::Orchestrator { generation: 0 }, "task", Command::CreateTask { priority: Default::default(),
        plan_items: None, continues: None, task_id: "t-1".into(), request_id: "r-1".into(), title: title.into(), agent_id: None,
        review_prs: false, dependencies: Default::default(), stack: None, launch: Some(LaunchPlan::new("node", "/work")),
    });
    daemon.domain.reports().loaded_in(SESSION);
    daemon.execute(Actor::System, "register", Command::RegisterAgent { agent_id: SESSION.into(), name: "scheduled/run-1".into(), at: 0 });
    daemon.execute(Actor::User { user_id: "u".into() }, "assign", Command::AssignTask { task_id: "t-1".into(), agent_id: SESSION.into(), model: None });
    let capability = daemon.domain.bind_agent(SESSION).unwrap();
    (capability.expose_for_child_environment().to_owned(), TaskId::from("t-1"))
}

fn user_language() -> &'static str {
    match alondra_core::user_language::current() {
        alondra_view_model::Lang::Es => "es",
        alondra_view_model::Lang::En => "en",
    }
}

fn plain_summary(line: &str) -> Value {
    json!({"headline": line, "why": line, "language": user_language(), "blocks": [{"kind": "text", "text": line}]})
}

fn tool_args(epoch: &str, id: &str, expected_revision: u64, command: Value) -> Value {
    let mut command = command.as_object().unwrap().clone();
    command.remove("kind");
    if let Some(need) = command.get("need").cloned() { command.entry("title").or_insert(need); }
    if command.contains_key("need") || command.contains_key("questions") { command.entry("language").or_insert(json!(user_language())); }
    let mut args = json!({"data_epoch":epoch,"command_id":id,"expected_revision":expected_revision}).as_object().unwrap().clone();
    args.extend(command);
    Value::Object(args)
}

/// What Claude runs for the user: the real CLI, inside a Claude Code session.
fn alondra_as_claude(home: &Path, port: u16, lang: &str, args: &[&str]) -> std::process::Output {
    Process::new(alondra_binary())
        .args(args)
        .env("ALONDRA_HOME", home)
        .env("ALONDRA_PORT", port.to_string())
        .env("ALONDRA_LANG", lang)
        .env("CLAUDECODE", "1")
        .env_remove("ALONDRA_ORCHESTRATOR_EXECUTION")
        .env_remove("ALONDRA_SESSION_ID")
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .output().unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_claude_sends_the_orchestrator_is_maintenance_and_its_answer_is_no_card() {
    let scratch_directory = crate::test_support::Directory::new();
    let root = scratch_directory.parent().unwrap().join(format!("alondra-claude-send-{}", alondra_foundation::random_hex(8)));
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let daemon = Daemon::start(&home).await;
    const SESSION: &str = "6f1c2b9e-1111-4a2b-9c3d-0123456789ab";
    daemon.domain.bind_orchestrator_session("an-earlier-session").unwrap();
    daemon.domain.bind_orchestrator_session(SESSION).unwrap();
    let cases = [
        ("orchestrator", "es", false, "Sube t-cards a prioridad Alta"),
        ("orchestrator", "en", false, "Lanza dos nodos más"),
        ("orchestrator", "es", true, "¿Cuántos nodos quedan?"),
    ];
    for (name, lang, reply, text) in cases {
        let mut args = vec!["send", name, text];
        if reply { args.push("--reply"); }
        let sent = alondra_as_claude(&home, daemon.port, lang, &args);
        assert!(sent.status.success(), "{name}: {}", String::from_utf8_lossy(&sent.stderr));
        let state = daemon.domain.state().unwrap();
        let request = state.requests.values().find(|r| r.body.ends_with(text))
            .unwrap_or_else(|| panic!("{name}: no request ({})", String::from_utf8_lossy(&sent.stdout)));
        assert!(request.body.contains("From Claude, for "), "{}", request.body);
        assert_eq!(request.maintenance, !reply, "{name} ({lang}, reply {reply}): only a message to the orchestrator that asks no reply is maintenance");
        assert!(request.message, "{name} ({lang}, reply {reply}): it is a message, so the Tasks list leaves it out until it makes tasks");
        if reply { continue; }
        let id = request.id.clone();
        daemon.execute(Actor::Orchestrator { generation: state.orchestrator_generation }, &format!("close-{name}-{lang}"), Command::CloseRequest { covered_by: vec![], outcome: Some(alondra_domain_model::CloseOutcome::Answered),
            request_id: id.clone(), answer: Some("Hecho".into()), withdrawn: false, title: None, headline: None, folded_into: None });
        let state = daemon.domain.state().unwrap();
        assert!(state.requests[&id].closed);
        assert!(!state.interactions.values().any(|i| i.scope == Scope::Orchestrator { request_id: Some(id.clone()) }),
            "{name}: the answer to maintenance is no card for the user");
    }
    let requests = daemon.domain.state().unwrap().requests.len();
    for name in ["orquestador", "Orquestador", "Orchestrator", "orquestadr", "an-earlier-session", SESSION, "0123456789ab"] {
        let refused = alondra_as_claude(&home, daemon.port, "es", &["send", name, "Para el nodo de release"]);
        assert!(!refused.status.success(), "{name}: only a task id or orchestrator is sent to");
        assert!(String::from_utf8_lossy(&refused.stderr).contains(&format!("No hay ninguna tarea {name}; para el orquestador usa orchestrator")),
            "{}", String::from_utf8_lossy(&refused.stderr));
    }
    assert_eq!(daemon.domain.state().unwrap().requests.len(), requests, "nothing reached the orchestrator");
    assert!(!alondra_as_claude(&home, daemon.port, "es", &["close", "orchestrator"]).status.success(), "there is no close");
    daemon.stop().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// The phone or Mac app: a paired device that signs each request, as the apps do.
struct App {
    base: String,
    key: p256::ecdsa::SigningKey,
    device: String,
    http: reqwest::Client,
}

impl App {
    fn pair(daemon: &Daemon) -> Self {
        use base64::Engine;
        let key = p256::ecdsa::SigningKey::from_slice(&[9u8; 32]).unwrap();
        let code = daemon.auth.new_pairing_code();
        let device = daemon.auth.pair(&code, "Test iPhone",
            &base64::engine::general_purpose::STANDARD.encode(key.verifying_key().to_sec1_bytes())).unwrap();
        Self { base: format!("http://127.0.0.1:{}", daemon.port), key, device: device.id, http: reqwest::Client::new() }
    }

    async fn send(&self, method: &str, path: &str, body: Option<Value>) -> Value {
        use base64::Engine;
        use p256::ecdsa::signature::Signer;
        static NEXT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
        let bytes = body.as_ref().map(|body| serde_json::to_vec(body).unwrap()).unwrap_or_default();
        let timestamp = alondra_core::now_millis() + NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let signature: p256::ecdsa::Signature = self.key.sign(auth::signed_message(method, path, &timestamp.to_string(), &bytes).as_bytes());
        let request = if method == "POST" { self.http.post(format!("{}{path}", self.base)) } else { self.http.get(format!("{}{path}", self.base)) }
            .header("x-alondra-device", &self.device)
            .header("x-alondra-timestamp", timestamp.to_string())
            .header("x-alondra-signature", base64::engine::general_purpose::STANDARD.encode(signature.to_der().as_bytes()));
        let request = if body.is_some() { request.header("content-type", "application/json").body(bytes) } else { request };
        request.send().await.unwrap().json().await.unwrap()
    }

    /// The card's "Request changes" action, as the app reads it from the card's view.
    async fn changes_action(&self, card: &str) -> (String, String) {
        let view = self.send("GET", &format!("/views/card%3A{card}?protocol={}&client=ios&lang=es",
            alondra_view_model::VIEWS_PROTOCOL), None).await;
        let actions = view.to_string();
        let id = view["sections"].as_array().into_iter().flatten()
            .flat_map(|section| section["items"].as_array().into_iter().flatten())
            .flat_map(|item| item["actions"].as_array().into_iter().flatten().chain(item.get("reply").filter(|reply| reply.is_object())))
            .filter_map(|action| action["id"].as_str())
            .find(|id| id.starts_with("changes:"))
            .unwrap_or_else(|| panic!("no request-changes action on card {card}: {actions}"))
            .to_owned();
        (id, view["data_epoch"].as_str().unwrap().to_owned())
    }

    /// Sends block comments with "Request changes", as the iOS and Mac apps do.
    async fn request_changes(&self, card: &str, comments: Value) -> Value {
        let action = self.changes_action(card).await;
        self.send_changes(action, comments).await
    }

    /// Sends the comments with an action read earlier: the card may have changed since.
    async fn send_changes(&self, (action_id, data_epoch): (String, String), comments: Value) -> Value {
        self.send("POST", "/actions", Some(json!({
            "protocol": alondra_view_model::VIEWS_PROTOCOL, "command_id": uuid_v4(), "data_epoch": data_epoch,
            "client": "ios", "lang": "es", "action_id": action_id, "input": {"comments": comments},
        }))).await
    }
}

fn uuid_v4() -> String {
    let hex = alondra_foundation::random_hex(16);
    format!("{}-{}-4{}-8{}-{}", &hex[0..8], &hex[8..12], &hex[13..16], &hex[17..20], &hex[20..32])
}

fn document(home: &Path, name: &str, text: &str) -> (String, String) {
    use sha2::Digest;
    std::fs::create_dir_all(home.join("files")).unwrap();
    std::fs::write(home.join("files").join(name), text).unwrap();
    let digest = sha2::Sha256::digest(text.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect();
    (digest, format!("files/{name}"))
}

/// A node with a task and its bearer, without a model.
async fn node_with_a_task(daemon: &Daemon, home: &Path) -> (String, TaskId, String) {
    let (capability, task) = node_and_bearer(daemon, "Write the design");
    (capability, task, daemon.domain.state().unwrap().data_epoch.0.clone())
}

fn node_calls(home: &Path, daemon: &Daemon, capability: &str, calls: Vec<(&str, Value)>) {
    for (index, reply) in mcp(home, daemon.port, ("ALONDRA_DOMAIN_CAPABILITY", capability), calls).iter().enumerate() {
        let (failed, text) = tool_text(reply);
        assert!(!failed, "call {index}: {text}");
    }
}

/// The next message Alondra wrote for the node, as the node reads it.
async fn told(daemon: &Daemon, home: &Path, seen: &mut BTreeSet<i64>) -> String {
    for _ in 0..500 {
        let pending = daemon.domain.store().lock().unwrap().pending_messages().unwrap();
        let next = pending.into_iter()
            .filter(|message| message.recipient_kind == "agent" && message.agent_id.as_deref() == Some(SESSION) && !seen.contains(&message.id))
            .min_by_key(|message| message.id);
        if let Some(message) = next {
            seen.insert(message.id);
            return alondra_daemon_engine::domain_transport::render(home, &daemon.domain.state().unwrap(), &message);
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("the node was never told");
}

fn applied_done(reply: &Value) {
    assert_eq!(reply["result"]["kind"], "done", "{reply}");
}

const COMMENTS: &str = r#"[
    {"anchor": "paragraph:1:0", "text": "Split this step in two", "quote": "Migrate the store in one go"},
    {"anchor": "paragraph:2:0", "text": "Keep the old endpoint a release longer", "quote": "Remove the old endpoint"}
]"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn comments_sent_on_a_document_review_reach_the_node_even_when_it_moves_on_to_a_newer_revision() {
    let scratch_directory = crate::test_support::Directory::new();
    let root = scratch_directory.parent().unwrap().join(format!("alondra-review-{}", alondra_foundation::random_hex(8)));
    let home = root.join("home");
    std::fs::create_dir_all(root.join("projects")).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(alondra_core::options::path_in(&home),
        format!("projects_root = {:?}\n", root.join("projects").to_str().unwrap())).unwrap();
    let daemon = Daemon::start(&home).await;
    let (capability, task, epoch) = node_with_a_task(&daemon, &home).await;
    let app = App::pair(&daemon);
    let comments: Value = serde_json::from_str(COMMENTS).unwrap();
    let mut seen = BTreeSet::new();
    let scope = json!({"kind": "task", "task_id": task.0});
    let ask = |id: &str, revision: &str, replaces: Option<&str>| {
        let mut question = json!({"kind": "ask_question", "interaction_id": id, "scope": scope, "recipient": {"kind": "user"},
            "need": "Review the migration design", "why": "The migration waits for it", "blocking": true,
            "options": [{"id": "approve", "label": "Approve"}, {"id": "drop", "label": "Drop it"}]});
        if let Some(replaces) = replaces { question["replaces"] = json!(replaces); }
        vec![
            ("ask", tool_args(&epoch, id, 0, question)),
            ("link_interaction_subject", tool_args(&epoch, &format!("link-{id}"), 0, json!({"kind": "link_interaction_subject",
                "interaction_id": id, "subject": {"kind": "document_review", "document_id": "design", "revision_id": revision}}))),
        ]
    };

    // The node writes a document and asks for its review; the app sends two block comments.
    let (digest, reference) = document(&home, "design-1.md", "# Design\n\nMigrate the store in one go\n\nRemove the old endpoint\n");
    let mut calls = vec![("create_document", tool_args(&epoch, "doc-1", 0, json!({"kind": "create_document", "task_id": task.0,
        "document_id": "design", "title": "Migration design", "revision_id": "design-r1", "content_digest": digest,
        "content_reference": reference, "role": "design"})))];
    calls.extend(ask("review-1", "design-r1", None));
    node_calls(&home, &daemon, &capability, calls);
    let reply = app.request_changes("review-1", comments.clone()).await;
    applied_done(&reply);
    let said = told(&daemon, &home, &mut seen).await;
    assert!(said.contains("Split this step in two") && said.contains("Migrate the store in one go")
        && said.contains("Keep the old endpoint a release longer"), "{said}");

    // The node publishes a second revision while the user still comments the first one.
    let (digest, reference) = document(&home, "design-2.md", "# Design\n\nMigrate the store in two steps\n");
    let mut calls = vec![("revise_document", tool_args(&epoch, "doc-2", 0, json!({"kind": "revise_document", "task_id": task.0,
        "document_id": "design", "revision_id": "design-r2", "content_digest": digest, "content_reference": reference})))];
    calls.extend(ask("review-2", "design-r1", None));
    node_calls(&home, &daemon, &capability, calls);
    let reply = app.request_changes("review-2", comments.clone()).await;
    applied_done(&reply);
    let said = told(&daemon, &home, &mut seen).await;
    assert!(said.contains("Split this step in two") && said.contains("Keep the old endpoint a release longer"), "{said}");

    // The node asks again about the newer revision, replacing the card the user had open.
    calls = ask("review-3", "design-r1", None);
    node_calls(&home, &daemon, &capability, calls);
    let open = app.changes_action("review-3").await;
    node_calls(&home, &daemon, &capability, ask("review-4", "design-r2", Some("review-3")));
    let reply = app.send_changes(open.clone(), comments.clone()).await;
    assert_eq!(reply["result"]["kind"], "changed", "{reply}");
    assert_eq!(reply["result"]["title"], "«Migration design» tiene una versión nueva", "{reply}");
    assert_eq!(reply["result"]["body"], "Mientras comentabas, el nodo pidió revisar la versión 2; tú leías la 1. Tus comentarios siguen sin enviar.");
    let resend = reply["result"]["next"]["id"].as_str().expect("it offers to send them to the new version").to_owned();
    assert!(resend.starts_with("changes:review-4@"), "{resend}");
    applied_done(&app.send_changes((resend, open.1), comments.clone()).await);
    let said = told(&daemon, &home, &mut seen).await;
    assert!(said.contains("Split this step in two") && said.contains("Keep the old endpoint a release longer"), "{said}");

    // A result that delivers the document: the node presents revision 2 again while the user comments.
    node_calls(&home, &daemon, &capability, vec![("present_result", tool_args(&epoch, "result-1", 0, json!({"kind": "present_result",
        "task_id": task.0, "interaction_id": "result-1", "need": "Review the migration design", "body": "The design", "summary": plain_summary("The store migrates in two steps"), "own_decisions": [],
        "targets": [{"kind": "document_revision", "document_id": "design", "revision_id": "design-r2"}], "is_final": true})))]);
    let open_result = app.changes_action("result-1").await;
    let (digest, reference) = document(&home, "design-3.md", "# Design\n\nMigrate the store in three steps\n");
    node_calls(&home, &daemon, &capability, vec![
        ("revise_document", tool_args(&epoch, "doc-3", 0, json!({"kind": "revise_document", "task_id": task.0,
            "document_id": "design", "revision_id": "design-r3", "content_digest": digest, "content_reference": reference}))),
        ("present_result", tool_args(&epoch, "result-2", 0, json!({"kind": "present_result",
        "task_id": task.0, "interaction_id": "result-2", "need": "Review the migration design", "body": "The design", "summary": plain_summary("The store migrates in two steps"), "own_decisions": [],
        "targets": [{"kind": "document_revision", "document_id": "design", "revision_id": "design-r3"}], "is_final": true})))]);
    let handed_back = told(&daemon, &home, &mut seen).await;
    assert!(handed_back.contains("The document “Migration design” has a newer revision than the one your final delivery carries"), "{handed_back}");
    applied_done(&app.send_changes(open_result, comments.clone()).await);
    let said = told(&daemon, &home, &mut seen).await;
    assert!(said.contains("These comments are on version 2 of “Migration design”, which the user was reading; you have since presented version 3.")
        && said.contains("Split this step in two") && said.contains("Keep the old endpoint a release longer"), "{said}");
    daemon.stop().await;
    std::fs::remove_dir_all(root).unwrap();
}

impl App {
    async fn view(&self, key: &str) -> Value {
        self.send("GET", &format!("/views/{}?protocol={}&client=ios&lang=es", key.replace(':', "%3A"),
            alondra_view_model::VIEWS_PROTOCOL), None).await
    }

    /// The cards waiting for the user, in the order the phone shows them.
    async fn queue(&self) -> Vec<String> {
        let home = self.view("home").await;
        home["sections"].as_array().into_iter().flatten().find(|section| section["id"] == "queue")
            .and_then(|section| section["card_ids"].as_array()).into_iter().flatten()
            .map(|id| id.as_str().unwrap().to_owned()).collect()
    }

    /// Every action a card's own screen offers: its buttons, the ones under "More" and its reply.
    async fn card_actions(&self, card: &str) -> Vec<Value> {
        let view = self.view(&format!("card:{card}")).await;
        assert_eq!(view["key"], format!("card:{card}"), "the card's screen loads under its own key: {view}");
        view["sections"].as_array().into_iter().flatten()
            .flat_map(|section| section["items"].as_array().into_iter().flatten())
            .flat_map(|item| item["actions"].as_array().into_iter().flatten().chain(item["more"].as_array().into_iter().flatten())
                .chain(item.get("reply").filter(|reply| reply.is_object())))
            .cloned().collect()
    }

    async fn action(&self, card: &str, prefix: &str) -> Value {
        let actions = self.card_actions(card).await;
        actions.iter().find(|action| action["id"].as_str().is_some_and(|id| id.starts_with(prefix))).cloned()
            .unwrap_or_else(|| panic!("card {card} offers no {prefix} action: {actions:?}"))
    }

    async fn perform(&self, action: &Value, option: Option<&str>, text: Option<&str>) -> Value {
        let epoch = self.view("home").await["data_epoch"].as_str().unwrap().to_owned();
        self.send("POST", "/actions", Some(json!({
            "protocol": alondra_view_model::VIEWS_PROTOCOL, "command_id": uuid_v4(), "data_epoch": epoch,
            "client": "ios", "lang": "es", "action_id": action["id"], "option_id": option, "input": {"text": text},
        }))).await
    }

    /// Acts on a card from its own screen and checks what the server promised with
    /// `resolves_card`: a card it said would leave is gone from the queue and from the next
    /// changes the phone asks for, and stays gone; one it said would stay is still there.
    async fn settle(&self, card: &str, prefix: &str, option: Option<&str>, text: Option<&str>, leaves: bool) {
        let action = self.action(card, prefix).await;
        assert_eq!(action["resolves_card"], json!(leaves), "{card}: {prefix} says whether it takes its card out: {action}");
        let before = self.view("home").await;
        assert!(self.queue().await.contains(&card.to_owned()), "{card} waits before the action");
        let reply = self.perform(&action, option, text).await;
        assert_eq!(reply["outcome"], "applied", "{card}: {reply}");
        let changes = self.send("GET", &format!("/changes?protocol={}&client=ios&lang=es&wait=0&cursor={}&views=home%40{}",
            alondra_view_model::VIEWS_PROTOCOL, before["cursor"].as_str().unwrap(), before["version"].as_str().unwrap()), None).await;
        if leaves {
            assert!(changes["stale"].as_array().unwrap().contains(&json!("home")), "the phone's next poll says home changed: {changes}");
        }
        for _ in 0..3 {
            assert_eq!(!self.queue().await.contains(&card.to_owned()), leaves,
                "{card} after {prefix}: the queue {} it", if leaves { "no longer lists" } else { "still lists" });
        }
    }
}

/// Every kind of card the phone answers leaves its queue when the server said it would, and only
/// then: an option, a text, a reply on a question, a question of a group and a delivery. Each card
/// of a group opens on its own screen.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_card_kind_leaves_the_queue_when_its_action_says_so_and_never_returns() {
    let scratch_directory = crate::test_support::Directory::new();
    let root = scratch_directory.parent().unwrap().join(format!("alondra-cards-{}", alondra_foundation::random_hex(8)));
    let home = root.join("home");
    std::fs::create_dir_all(root.join("projects")).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(alondra_core::options::path_in(&home),
        format!("projects_root = {:?}\n", root.join("projects").to_str().unwrap())).unwrap();
    let daemon = Daemon::start(&home).await;
    let (capability, task, epoch) = node_with_a_task(&daemon, &home).await;
    let app = App::pair(&daemon);
    let scope = json!({"kind": "task", "task_id": task.0});
    let choice = |id: &str| json!({"id": id, "label": id, "description": format!("Go with {id}")});
    let ask = |id: &str, need: &str| ("ask", tool_args(&epoch, id, 0, json!({"interaction_id": id, "scope": scope,
        "recipient": {"kind": "user"}, "need": need, "why": "The release waits for it.", "blocking": false,
        "options": [choice("stable"), choice("beta")]})));
    node_calls(&home, &daemon, &capability, vec![
        ask("option", "Pick the release channel"),
        ask("reply", "Name the new settings screen"),
        ("request_input", json!({"data_epoch": epoch, "command_id": "text", "expected_revision": 0, "interaction_id": "text",
            "scope": scope, "recipient": {"kind": "user"}, "title": "Release note", "need": "Write the release note", "why": "The release notes need it.",
            "kind": "text", "blocking": false, "language": user_language()})),
        ("ask", tool_args(&epoch, "group", 0, json!({"interaction_id": "group", "scope": scope, "recipient": {"kind": "user"},
            "why": "", "blocking": false, "questions": (1..=4).map(|n| json!({"title": format!("Launch decision {n}"), "question": format!("Launch question {n}?"),
                "why": "The launch plan needs it.", "options": [choice("a"), choice("b")]})).collect::<Vec<_>>()}))),
    ]);
    let queue = app.queue().await;
    let group: Vec<String> = queue.iter().filter(|id| id.starts_with("group")).cloned().collect();
    assert_eq!(group.len(), 4, "four questions asked together are four cards: {queue:?}");
    for card in &group {
        assert!(!app.card_actions(card).await.is_empty(), "{card} opens on its own screen with its answers");
    }

    app.settle("option", "ans:", Some("stable"), None, true).await;
    app.settle("text", "ans:", None, Some("Faster sync and a new settings screen"), true).await;
    app.settle("reply", "reply:", None, Some("Call it Preferences"), true).await;
    app.settle(&group[2], "reply:", None, Some("Alice signs it"), true).await;
    for (card, option) in [(&group[0], "a"), (&group[1], "b"), (&group[3], "a")] {
        app.settle(card, "ans:", Some(option), None, true).await;
    }

    node_calls(&home, &daemon, &capability, vec![("present_result", tool_args(&epoch, "delivery", 0, json!({
        "task_id": task.0, "interaction_id": "delivery", "need": "Review the migration report", "body": "The store moved in one go.", "summary": plain_summary("The store moved in one go"), "own_decisions": [],
        "targets": [{"kind": "text", "text": "The store moved in one go."}], "is_final": true})))]);
    app.settle("delivery", "accept:", None, None, true).await;
    assert!(app.queue().await.is_empty(), "nothing is left waiting");
    daemon.stop().await;
    std::fs::remove_dir_all(root).unwrap();
}
