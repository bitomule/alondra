//! Local HTTP producer/read integration over a fresh SQL store. User decisions use
//! the runtime boundary because local HTTP user mutations require user presence.
use super::*;
use crate::domain_runtime::DomainRuntime;
use crate::auth::Auth;
use crate::domain_api::DomainHost as _;
use crate::principal::Principal;
use axum::http::StatusCode;
use std::net::SocketAddr;
use alondra_domain_model::{Actor, Command, CommandEnvelope, DeliveryTarget, InteractionPayload, PrId, PROTOCOL_VERSION, TaskState};
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use p256::ecdsa::{Signature, SigningKey, signature::Signer};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[path = "spec_source_calls_tests.rs"]
mod spec_source_calls;

struct Cleanup(crate::test_support::Directory);
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct ServerGuard(Option<tokio::task::JoinHandle<()>>);
impl Drop for ServerGuard {
    fn drop(&mut self) {
        if let Some(server) = &self.0 {
            server.abort();
        }
    }
}

struct Fixture {
    home: PathBuf,
    base: String,
    server: ServerGuard,
    client: reqwest::Client,
    domain: Arc<DomainRuntime>,
    key: SigningKey,
    auth: Arc<Auth>,
    device_id: String,
    orchestrator: String,
    agent: String,
    next_id: u64,
    pr_view: Arc<crate::client_routes::FakePrView>,
    work: Arc<crate::client_routes::Client>,
    daemon: Arc<DomainDaemon>,
    // Dropped after the runtime, including when an assertion panics.
    _cleanup: Cleanup,
}

impl Fixture {
    async fn start() -> Self {
        Self::start_with_after_auth(|_, _| {}).await
    }

    async fn start_with_after_auth(after_auth: impl Fn(&std::path::Path, &crate::auth::Signed) + Send + Sync + 'static) -> Self {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir(&home).unwrap();
        let store = crate::engine_tests::open(&home).unwrap();
        let epoch = store.state().unwrap().data_epoch.0.clone();
        drop(store);
        let auth = Arc::new(Auth::open(&home).unwrap());
        let key = SigningKey::from_slice(&[13u8; 32]).unwrap();
        let pairing = auth.new_pairing_code();
        let device = auth
            .pair(
                &pairing,
                "vertical-fixture",
                &STANDARD.encode(key.verifying_key().to_sec1_bytes()),
            )
            .unwrap();
        let state = DomainDaemon::open(&home, &alondra_store_sqlite::Sqlite(&alondra_domain_rules::Rules)).unwrap();
        let domain = DomainRuntime::shared(state.domain());
        let pr_view = Arc::new(crate::client_routes::FakePrView::default());
        pr_view.answer(Some(github_at(REGISTERED)));
        state.client().use_pr_view(pr_view.clone());
        let work = state.client();
        let registration = CommandEnvelope {
            protocol_version: PROTOCOL_VERSION,
            data_epoch: epoch.clone().into(),
            command_id: "register-vertical-agent".into(),
            expected_revision: domain.state().unwrap().revision,
            command: Command::RegisterAgent {
                agent_id: "agent-a".into(),
                name: "Fixture agent".into(), at: 0
            },
        };
        domain
            .execute(&Actor::System, &registration, None, || Ok(()))
            .unwrap();
        let orchestrator = domain
            .issue(Principal::Orchestrator {
                generation: 0,
                execution_id: "vertical-fixture".into(),
            })
            .unwrap()
            .expose_for_child_environment()
            .to_owned();
        let agent = domain
            .issue(Principal::Agent {
                session_id: "agent-a".into(),
                task_binding: None,
                provider_agent_id: None,
            })
            .unwrap()
            .expose_for_child_environment()
            .to_owned();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let daemon = state.clone();
        let after_auth = Arc::new(after_auth);
        let hook_home = home.to_path_buf();
        let app = router(state)
            .layer(axum::middleware::from_fn(move |request: axum::extract::Request, next: axum::middleware::Next| {
                let after_auth = after_auth.clone();
                let home = hook_home.clone();
                async move {
                    if let Some(signed) = request.extensions().get::<crate::auth::Signed>() {
                        after_auth(&home, signed);
                    }
                    next.run(request).await
                }
            }))
            .layer(axum::middleware::from_fn_with_state(auth.clone(), crate::auth::guard));
        let server = ServerGuard(Some(tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .unwrap();
        })));
        Self {
            home: home.to_path_buf(),
            base,
            server,
            client: reqwest::Client::new(),
            domain,
            key,
            auth,
            device_id: device.id,
            orchestrator,
            agent,
            next_id: 0,
            pr_view,
            work,
            daemon,
            _cleanup: Cleanup(home),
        }
    }

    fn envelope(&mut self, mut command: Value) -> Value {
        if let Some(command) = command.as_object_mut() {
            alondra_domain_model::derive_wire_card(command);
            if command["kind"] == "present_result" && command["is_final"] == true && command["card"]["summary"].is_null() {
                command["card"]["summary"] = json!(crate::engine_tests::plain_summary("The work is ready"));
            }
        }
        self.next_id += 1;
        let state = self.domain.state().unwrap();
        json!({"protocol_version":PROTOCOL_VERSION,"data_epoch":state.data_epoch,
            "expected_revision":state.revision,
            "command_id":format!("vertical-{}",self.next_id),"command":command})
    }

    /// The task waits in Closing for its node; Alondra records it closed and the task is done.
    fn end_node(&mut self, task: &str) {
        assert_eq!(self.domain.state().unwrap().tasks[&task.into()].state, TaskState::Closing);
        let envelope: CommandEnvelope = serde_json::from_value(self.envelope(json!({"kind":"record_node_end", "task_id":task, "end":"closed"}))).unwrap();
        self.domain.execute(&Actor::System, &envelope, None, || Ok(())).unwrap();
    }

    async fn post(&self, bearer: &str, envelope: &Value) -> (StatusCode, Value) {
        self.post_with(&self.client, bearer, envelope).await.unwrap()
    }

    async fn post_with(&self, client: &reqwest::Client, bearer: &str, envelope: &Value) -> Result<(StatusCode, Value), reqwest::Error> {
        let command = envelope["command"].as_object().unwrap();
        let kind = command["kind"].as_str().unwrap();
        let task = command.get("task_id").and_then(Value::as_str);
        let interaction = command.get("interaction_id").or_else(|| command.get("presentation_id")).and_then(Value::as_str);
        let (method, path) = match kind {
            "create_request" => ("POST", "/requests".to_owned()),
            "create_task" => ("POST", format!("/requests/{}/tasks", command["request_id"].as_str().unwrap())),
            "title_request" => ("POST", format!("/requests/{}/title", command["request_id"].as_str().unwrap())),
            "register_pr" => ("POST", format!("/tasks/{}/pull-requests", task.unwrap())),
            "present_result" => ("POST", format!("/tasks/{}/results", task.unwrap())),
            "complete_task" => ("POST", format!("/tasks/{}/completion", task.unwrap())),
            "ask_question" => ("POST", "/questions".to_owned()),
            "ready_for_validation" => ("POST", format!("/tasks/{}/validation-ready", task.unwrap())),
            "record_validation" => ("POST", format!("/tasks/{}/validations", task.unwrap())),
            "record_validations" => ("POST", format!("/tasks/{}/validations", task.unwrap())),
            "answer_question" => ("POST", format!("/interactions/{}/answers", interaction.unwrap())),
            "accept_delivery" => ("POST", format!("/interactions/{}/acceptance", interaction.unwrap())),
            "create_document" => ("POST", format!("/tasks/{}/documents", task.unwrap())),
            "decide_document_review" => ("PUT", format!("/tasks/{}/documents/{}/review", task.unwrap(), command["document_id"].as_str().unwrap())),
            _ => panic!("vertical test command has no resource route: {kind}"),
        };
        let mut body = serde_json::Map::new();
        for key in ["data_epoch", "command_id", "expected_revision"] {
            body.insert(key.to_owned(), envelope[key].clone());
        }
        for (key, value) in command {
            if key != "kind" && !(key == "request_id" && path != "/requests")
                && !(key == "task_id" && path.starts_with("/tasks/")) {
                body.insert(key.clone(), value.clone());
            }
        }
        if kind == "create_request" && !body.contains_key("auto_merge") { body.insert("auto_merge".into(), json!(false)); }
        let response = client.request(method.parse().unwrap(), format!("{}{}", self.base, path))
            .bearer_auth(bearer).json(&Value::Object(body)).send().await?;
        let status = response.status();
        Ok((status, response.json().await?))
    }

    /// A node's command goes without a revision, as its MCP sends it: the daemon's own read of
    /// GitHub before it may record something first.
    async fn producer(&mut self, orchestrator: bool, command: Value) -> Value {
        let mut envelope = self.envelope(command);
        let bearer = if orchestrator {
            &self.orchestrator
        } else {
            &self.agent
        };
        if !orchestrator {
            envelope["expected_revision"] = json!(0);
        }
        let (status, body) = self.post(bearer, &envelope).await;
        assert_eq!(status, StatusCode::OK, "command={} body={body}", envelope["command"]["kind"]);
        body
    }

    fn user(&mut self, command: Value) {
        let envelope: CommandEnvelope = serde_json::from_value(self.envelope(command)).unwrap();
        for (n, observation) in self.domain.state().unwrap().mergeable_observations(&envelope.command).into_iter().enumerate() {
            let state = self.domain.state().unwrap();
            self.domain.execute(&Actor::System, &CommandEnvelope {
                protocol_version: envelope.protocol_version, data_epoch: state.data_epoch.clone(),
                command_id: format!("{}-merge-verdict-{n}", envelope.command_id).into(), expected_revision: state.revision, command: observation,
            }, None, || Ok(())).unwrap();
        }
        let envelope = CommandEnvelope { expected_revision: self.domain.state().unwrap().revision, ..envelope };
        self.domain
            .execute(
                &Actor::User {
                    user_id: "fixture-user".into(),
                },
                &envelope,
                None,
                || Ok(()),
            )
            .unwrap();
    }

    async fn get_signed(&self, path: &str) -> (StatusCode, Value) {
        let timestamp = alondra_core::now_millis().to_string();
        let message = crate::auth::signed_message("GET", path, &timestamp, b"");
        let signature: Signature = self.key.sign(message.as_bytes());
        let response = self
            .client
            .get(format!("{}{}", self.base, path))
            .header("x-alondra-device", &self.device_id)
            .header("x-alondra-timestamp", timestamp)
            .header(
                "x-alondra-signature",
                STANDARD.encode(signature.to_der().as_bytes()),
            )
            .send()
            .await
            .unwrap();
        let status = response.status();
        (status, response.json().await.unwrap())
    }

    async fn task(&mut self, id: &str, review_prs: bool) {
        self.create_task(id, review_prs).await;
        self.user(json!({"kind":"assign_task", "task_id":id, "agent_id":"agent-a"}));
    }

    async fn create_task(&mut self, id: &str, review_prs: bool) {
        self.producer(
            true,
            json!({"kind":"create_request", "request_id":format!("request-{id}"),
            "body":format!("Work on {id}")}),
        )
        .await;
        let cwd = self.home.to_str().unwrap().to_owned();
        self.producer(true, json!({"kind":"create_task", "task_id":id,
            "request_id":format!("request-{id}"), "title":format!("Task {id}"),
            "agent_id":null, "review_prs":review_prs,
            "dependencies":[], "stack":null, "launch":{"name":format!("app/{id}"), "cwd":cwd, "model":"sonnet", "reason":"clear change", "mission":"Implement the requested change.\nVerify its behavior with the relevant tests."}})).await;
    }

    async fn finish(mut self) {
        let server = self.server.0.take().unwrap();
        server.abort();
        let _ = server.await;
        drop(self.domain);
    }
}

#[tokio::test]
async fn cached_views_still_require_the_current_paired_device_key() {
    let mut fixture = Fixture::start().await;
    let path = "/views/home?protocol=1&client=ios&lang=en";
    assert_eq!(fixture.get_signed(path).await.0, StatusCode::OK);
    assert_eq!(fixture.get_signed(path).await.0, StatusCode::OK);
    let first_device = fixture.device_id.clone();
    let first_key = fixture.key.clone();
    fixture.key = SigningKey::from_slice(&[29u8; 32]).unwrap();
    assert_eq!(fixture.get_signed(path).await.0, StatusCode::UNAUTHORIZED,
        "a warm view does not authorize another key under the same device id");
    let auth = fixture.auth.clone();
    let device = auth.pair(&auth.new_pairing_code(), "replacement-fixture",
        &STANDARD.encode(fixture.key.verifying_key().to_sec1_bytes())).unwrap();
    fixture.device_id = device.id;
    assert_eq!(fixture.get_signed(path).await.0, StatusCode::OK,
        "a newly paired device can read the current view");
    assert!(auth.revoke(&first_device).unwrap());
    fixture.device_id = first_device;
    fixture.key = first_key;
    assert_eq!(fixture.get_signed(path).await.0, StatusCode::UNAUTHORIZED,
        "the old device loses access even while the view is cached");
    fixture.finish().await;
}

#[tokio::test]
async fn cached_views_recheck_durable_approval_after_signature_verification() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    for replace_key in [false, true] {
        let armed = Arc::new(AtomicBool::new(false));
        let fired = Arc::new(AtomicBool::new(false));
        let (change, changed) = (armed.clone(), fired.clone());
        let fixture = Fixture::start_with_after_auth(move |home, signed| {
            if !change.swap(false, SeqCst) { return; }
            let other = Auth::open(home).unwrap();
            if replace_key {
                let mut devices = other.list();
                let device = devices.iter_mut().find(|device| device.id == signed.device_id).unwrap();
                let replacement = SigningKey::from_slice(&[29u8; 32]).unwrap();
                device.public_key = STANDARD.encode(replacement.verifying_key().to_sec1_bytes());
                let temporary = home.join("devices.test-next.json");
                std::fs::write(&temporary, serde_json::to_vec(&devices).unwrap()).unwrap();
                std::fs::rename(temporary, home.join("devices.json")).unwrap();
            } else {
                assert!(other.revoke(&signed.device_id).unwrap());
            }
            changed.store(true, SeqCst);
        }).await;
        assert_eq!(fixture.get_signed("/views/home?protocol=1&client=ios&lang=en").await.0, StatusCode::OK);
        armed.store(true, SeqCst);
        // Equivalent view parameters, distinct signed bytes even with an unchanged test clock.
        let (status, body) = fixture.get_signed("/views/home?client=ios&lang=en&protocol=1").await;
        assert!(fired.load(SeqCst), "the mutation follows successful middleware verification");
        assert_eq!((status, body["code"].as_str()), (StatusCode::FORBIDDEN, Some("forbidden")), "{body}");
        assert!(fixture.auth.list().iter().any(|device| device.id == fixture.device_id
            && device.public_key == STANDARD.encode(fixture.key.verifying_key().to_sec1_bytes())),
            "the handler must use durable approval even while middleware keeps its old preparation");
        fixture.finish().await;
    }
}

impl Fixture {
    fn runtime(&self) -> Arc<dyn alondra_engine_ports::Runtime> {
        self.domain.clone()
    }

    /// A task whose node runs its turn number `n`, so it holds a slot.
    async fn working_task(&mut self, id: &str, n: usize) {
        self.create_task(id, false).await;
        let agent = format!("agent-{id}");
        crate::transport_fixtures::command(&self.runtime(), Actor::System, &format!("register-{id}"),
            Command::RegisterAgent { agent_id: agent.as_str().into(), name: agent.clone(), at: 0 });
        crate::transport_fixtures::admitted_sdk_execution(&self.runtime(), id, &agent, n);
    }

    /// A task whose node asked the user something and ended its turn, so it holds no slot.
    async fn asking_task(&mut self, id: &str, n: usize) {
        self.working_task(id, n).await;
        let question: CommandEnvelope = serde_json::from_value(self.envelope(json!({"kind":"ask_question", "interaction_id":format!("question-{id}"),
            "scope":{"kind":"task", "task_id":id}, "recipient":{"kind":"user"}, "body":"Which answer?", "blocking":true,
            "options":[{"id":"yes", "label":"Yes"}]}))).unwrap();
        crate::transport_fixtures::command(&self.runtime(), Actor::Agent { agent_id: format!("agent-{id}").as_str().into() }, &format!("ask-{id}"), question.command);
        crate::transport_fixtures::command(&self.runtime(), Actor::System, &format!("end-{id}"),
            Command::RecordTurnBoundary { task_id: id.into(), generation: 1, turn: format!("turn-{n}"), failure: None, failed: None });
    }
}

// spec: task-screens/waiting-group/live-activity [unit]
#[tokio::test]
async fn the_live_activity_sends_the_iphone_the_three_counts_of_the_header() {
    let mut fixture = Fixture::start().await;
    for n in 0..2 { fixture.asking_task(&format!("ask-{n}"), n).await; }
    for n in 2..5 { fixture.working_task(&format!("work-{n}"), n).await; }
    for n in 0..4 { fixture.create_task(&format!("queue-{n}"), false).await; }
    let counts = crate::activity_push::current(&*fixture.domain, &fixture.work).await;
    let sent = crate::activity_push::payload(counts, "Mac mini", 1, 2);
    assert_eq!((&sent["needs_you"], &sent["working"], &sent["queued"]), (&json!(2), &json!(3), &json!(4)), "{sent}");
    assert!(sent.get("paused").is_none() && sent.get("other_waiting").is_none(), "{sent}");
    fixture.finish().await;
}

#[tokio::test]
async fn http_producer_answer_and_document_are_persisted() {
    let mut fixture = Fixture::start().await;
    fixture.task("answer-task", false).await;
    fixture
        .producer(
            false,
            json!({"kind":"ask_question", "interaction_id":"question-1",
        "scope":{"kind":"task", "task_id":"answer-task"}, "recipient":{"kind":"user"},
        "body":"Which answer?", "blocking":true,
        "options":[{"id":"yes", "label":"Yes"}]}),
        )
        .await;
    assert!(fixture.domain.state().unwrap().interactions.contains_key(&"question-1".into()));
    fixture.user(
        json!({"kind":"answer_question", "interaction_id":"question-1",
        "option_id":"yes", "inputs":{}}),
    );
    let answered_state = fixture.domain.state().unwrap();
    let answered = &answered_state.interactions[&"question-1".into()];
    assert_eq!(serde_json::to_value(&answered.payload).unwrap()["answer"]["option_id"], "yes");
    let text = json!({"kind":"text", "text":"The requested answer"});
    fixture
        .producer(
            false,
            json!({"kind":"present_result", "task_id":"answer-task",
        "interaction_id":"answer-delivery", "body":"The requested answer",
        "targets":[text.clone()], "is_final":true}),
        )
        .await;
    fixture.user(
        json!({"kind":"accept_delivery", "presentation_id":"answer-delivery",
        "targets":[text]}),
    );
    fixture.end_node("answer-task");
    assert_eq!(
        fixture.domain.state().unwrap().tasks[&"answer-task".into()].state,
        TaskState::Done
    );

    fixture.task("doc-task", false).await;
    let source = fixture.home.join("files/source");
    std::fs::create_dir_all(source.parent().unwrap()).unwrap();
    let content = b"A synthetic design document";
    std::fs::write(&source, content).unwrap();
    let digest: String = Sha256::digest(content)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    fixture
        .producer(
            false,
            json!({"kind":"create_document", "task_id":"doc-task",
        "document_id":"doc-1", "title":"Design", "revision_id":"doc-v1",
        "content_digest":digest, "content_reference":"files/source", "role":"result"}),
        )
        .await;
    let (status, chunk) = fixture
        .get_signed("/document-revisions/doc-v1/content?offset=0")
        .await;
    assert_eq!(status, StatusCode::OK, "{chunk}");
    assert_eq!(chunk["revision_id"], "doc-v1");
    assert_eq!(chunk["content_digest"], digest);
    assert_eq!(
        URL_SAFE_NO_PAD
            .decode(chunk["data"].as_str().unwrap())
            .unwrap(),
        content
    );
    let document = json!({"kind":"document_revision", "document_id":"doc-1",
        "revision_id":"doc-v1"});
    fixture
        .producer(
            false,
            json!({"kind":"present_result", "task_id":"doc-task",
        "interaction_id":"doc-delivery", "body":"Document ready",
        "targets":[document], "is_final":true}),
        )
        .await;
    fixture.user(
        json!({"kind":"decide_document_review", "task_id":"doc-task",
        "document_id":"doc-1", "revision_id":"doc-v1", "accepted":true}),
    );
    fixture.end_node("doc-task");
    assert_eq!(fixture.domain.state().unwrap().tasks[&"doc-task".into()].state, TaskState::Done);
    let reopened = crate::engine_tests::open(&fixture.home).unwrap();
    let persisted = reopened.state().unwrap();
    assert_eq!(
        persisted.tasks[&"answer-task".into()].state,
        TaskState::Done
    );
    assert_eq!(persisted.tasks[&"doc-task".into()].state, TaskState::Done);
    assert!(persisted.document_revisions.contains_key(&"doc-v1".into()));
    drop(reopened);
    fixture.finish().await;
}

#[tokio::test]
async fn http_pr_flow_replays_same_receipt_and_rejects_old_epoch() {
    let mut fixture = Fixture::start().await;
    fixture.task("pr-task", true).await;
    let envelope = fixture.envelope(json!({"kind":"register_pr", "task_id":"pr-task",
        "pr_id":"pr-1", "host":"github.com", "repository":"example/project",
        "number":7, "head":"0123456789abcdef0123456789abcdef01234567", "base":"main",
        "allowed_methods":["squash"]}));
    let (status, first) = fixture.post(&fixture.agent, &envelope).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let revision = first["revision"].clone();
    let (status, mut replay) = fixture.post(&fixture.agent, &envelope).await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert_eq!(replay["replayed"], json!(true), "the same command is answered as already recorded: {replay}");
    assert!(first.get("replayed").is_none(), "{first}");
    replay.as_object_mut().unwrap().remove("replayed");
    assert_eq!(replay, first, "with the outcome and effect it had the first time");
    assert_eq!(
        fixture.domain.state().unwrap().revision,
        revision.as_u64().unwrap()
    );
    let mut stale = fixture.envelope(json!({"kind":"present_result", "task_id":"pr-task",
        "interaction_id":"pr-delivery", "body":"Code ready", "is_final":true,
        "targets":[{"kind":"pull_request", "pr_id":"pr-1", "head":"0123456789abcdef0123456789abcdef01234567"}]}));
    stale["data_epoch"] = json!("old-epoch");
    let (status, rejected) = fixture.post(&fixture.agent, &stale).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{rejected}");
    assert_eq!(rejected["code"], "forbidden");
    let refused = fixture.domain.state().unwrap();
    assert!(refused.pull_requests[&"github.com/example/project#7".into()].identity.is_verified(),
        "the read of GitHub before the refusal confirmed which pull request it is");
    assert_eq!(refused.revision, revision.as_u64().unwrap() + 1, "and the refused delivery recorded nothing");
    fixture
        .producer(
            false,
            json!({"kind":"present_result", "task_id":"pr-task",
        "interaction_id":"pr-delivery", "body":"Code ready", "is_final":true,
        "targets":[{"kind":"pull_request", "pr_id":"pr-1", "head":"0123456789abcdef0123456789abcdef01234567"}]}),
        )
        .await;
    let state = fixture.domain.state().unwrap();
    assert_eq!(state.pull_requests.len(), 1);
    assert_eq!(state.pull_requests[&"github.com/example/project#7".into()].task_id.0, "pr-task");
    assert_eq!(state.pull_requests[&"github.com/example/project#7".into()].head, "0123456789abcdef0123456789abcdef01234567");
    assert!(state.interactions.contains_key(&"pr-delivery".into()));
    assert_ne!(
        fixture.domain.state().unwrap().tasks[&"pr-task".into()].state,
        TaskState::Done
    );
    let reopened = crate::engine_tests::open(&fixture.home).unwrap();
    let persisted = reopened.state().unwrap();
    assert_eq!(persisted.pull_requests[&"github.com/example/project#7".into()].task_id.0, "pr-task");
    assert!(persisted.interactions.contains_key(&"pr-delivery".into()));
    drop(reopened);
    fixture.finish().await;
}

fn user_pushes(domain: &DomainRuntime) -> Vec<Option<String>> {
    domain.store.lock().unwrap().pending_messages().unwrap().into_iter()
        .filter(|message| message.recipient_kind == "user")
        .map(|message| message.interaction_id)
        .collect()
}

#[tokio::test]
async fn http_presenting_a_conflicting_pr_is_refused_before_any_card_or_push() {
    let mut fixture = Fixture::start().await;
    fixture.task("pr-task", true).await;
    fixture.producer(false, json!({"kind":"register_pr", "task_id":"pr-task",
        "pr_id":"pr-1", "host":"github.com", "repository":"example/project",
        "number":7, "head":"0123456789abcdef0123456789abcdef01234567", "base":"main", "allowed_methods":["squash"]})).await;
    let pushes_before = user_pushes(&fixture.domain);
    fixture.pr_view.answer(Some(json!({"state":"OPEN", "headRefOid":"0123456789abcdef0123456789abcdef01234567", "baseRefName":"main",
        "mergeable":"CONFLICTING", "mergeStateStatus":"DIRTY"})));
    let present = json!({"kind":"present_result", "task_id":"pr-task",
        "interaction_id":"pr-delivery", "body":"Code ready", "is_final":true,
        "targets":[{"kind":"pull_request", "pr_id":"pr-1", "head":"0123456789abcdef0123456789abcdef01234567"}]});
    let envelope = fixture.envelope(present.clone());
    let (status, refused) = fixture.post(&fixture.agent, &envelope).await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    assert_eq!(refused["code"], "pr_conflicts");
    for words in ["git push --force-with-lease", "allowed even if your harness lists `--force` or `-f` as denied", "do not open a card", "git merge -s ours"] {
        assert!(refused["message"].as_str().unwrap().contains(words), "{words}: {refused}");
    }
    assert!(!fixture.domain.state().unwrap().interactions.contains_key(&"pr-delivery".into()), "no card");
    assert_eq!(user_pushes(&fixture.domain), pushes_before, "no push");

    fixture.pr_view.answer(Some(json!({"state":"OPEN", "headRefOid":"0123456789abcdef0123456789abcdef01234567", "baseRefName":"main",
        "mergeable":"MERGEABLE", "mergeStateStatus":"CLEAN"})));
    fixture.producer(false, present).await;
    let state = fixture.domain.state().unwrap();
    assert!(state.interactions.contains_key(&"pr-delivery".into()));
    assert!(user_pushes(&fixture.domain).contains(&Some("pr-delivery".into())), "the push follows the card");
    fixture.finish().await;
}

const PUSHED: &str = "1111111111111111111111111111111111111111";
const ELSEWHERE: &str = "2222222222222222222222222222222222222222";
const REGISTERED: &str = "0123456789abcdef0123456789abcdef01234567";

impl Fixture {
    async fn registered_pr(&mut self) {
        self.task("pr-task", true).await;
        self.producer(false, json!({"kind":"register_pr", "task_id":"pr-task",
            "pr_id":"pr-1", "host":"github.com", "repository":"example/project",
            "number":7, "head":REGISTERED, "base":"main", "allowed_methods":["squash"]})).await;
    }

    fn pr_id(&self) -> PrId {
        self.domain.state().unwrap().tasks[&"pr-task".into()].pr_id.clone().unwrap()
    }

    /// Sends a presentation as the MCP server does, with no revision of its own: Alondra checks it
    /// against the state it commits on.
    async fn present_as_mcp(&mut self, target: Value) -> (StatusCode, Value) {
        let mut envelope = self.envelope(present_pr(target));
        envelope["expected_revision"] = json!(0);
        self.post(&self.agent, &envelope).await
    }

    fn presented_head(&self) -> String {
        let state = self.domain.state().unwrap();
        let InteractionPayload::Delivery { targets, .. } = &state.interactions[&"pr-delivery".into()].payload else { panic!("a delivery") };
        let [DeliveryTarget::PullRequest { head, .. }] = targets.as_slice() else { panic!("one PR target: {targets:?}") };
        head.clone()
    }
}

fn present_pr(target: Value) -> Value {
    json!({"kind":"present_result", "task_id":"pr-task", "interaction_id":"pr-delivery",
        "body":"Code ready", "is_final":true, "targets":[target]})
}

fn github_at(head: &str) -> Value {
    json!({"state":"OPEN", "headRefOid":head, "baseRefName":"main", "mergeable":"MERGEABLE", "mergeStateStatus":"CLEAN"})
}

/// GitHub as the PR watcher sees it: while the presentation waits on GitHub, the watcher records
/// the commit the node just pushed.
struct WatcherRecordsPush(Arc<DomainRuntime>, PrId);

impl crate::client_routes::PrView for WatcherRecordsPush {
    fn view<'a>(&'a self, _: &'a str) -> crate::client_routes::Viewed<'a> {
        if self.0.state().unwrap().pull_requests[&self.1].head != PUSHED {
            crate::domain_github::execute_system(&*self.0, Command::ObservePrState {
                pr_id: self.1.clone(), head: PUSHED.into(), base: "main".into(),
                state: alondra_domain_model::PrState::Open, merged_head: None,
            }).unwrap();
        }
        Box::pin(async { Some(github_at(PUSHED)) })
    }
}

#[tokio::test]
async fn http_a_pr_presented_without_a_head_while_the_watcher_records_a_push_shows_the_pushed_commit() {
    let mut fixture = Fixture::start().await;
    fixture.registered_pr().await;
    fixture.work.use_pr_view(Arc::new(WatcherRecordsPush(fixture.domain.clone(), fixture.pr_id())));
    let (status, body) = fixture.present_as_mcp(json!({"kind":"pull_request", "pr_id":"pr-1"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(fixture.presented_head(), PUSHED);
    fixture.finish().await;
}

#[tokio::test]
async fn http_a_head_pushed_before_alondra_saw_it_is_presented_once_github_reports_it() {
    let mut fixture = Fixture::start().await;
    fixture.registered_pr().await;
    fixture.pr_view.answer(Some(github_at(PUSHED)));
    let (status, body) = fixture.present_as_mcp(json!({"kind":"pull_request", "pr_id":"pr-1", "head":PUSHED})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(fixture.presented_head(), PUSHED);
    assert_eq!(fixture.domain.state().unwrap().pull_requests[&fixture.pr_id()].head, PUSHED);
    fixture.finish().await;
}

#[tokio::test]
async fn http_a_head_the_pr_is_not_at_on_github_is_refused_naming_the_commit_github_reports() {
    let mut fixture = Fixture::start().await;
    fixture.registered_pr().await;
    fixture.pr_view.answer(Some(github_at(ELSEWHERE)));
    let (status, refused) = fixture.present_as_mcp(json!({"kind":"pull_request", "pr_id":"pr-1", "head":PUSHED})).await;
    assert_ne!(status, StatusCode::OK, "{refused}");
    assert_eq!(refused["code"], "pr_mismatch");
    assert!(refused["message"].as_str().unwrap().contains(&format!("PR #7 is at {ELSEWHERE}, not {PUSHED}")), "{refused}");
    assert!(!fixture.domain.state().unwrap().interactions.contains_key(&"pr-delivery".into()), "no card");
    fixture.finish().await;
}

#[tokio::test]
async fn http_presenting_a_pr_github_cannot_report_creates_no_card_or_push() {
    let mut fixture = Fixture::start().await;
    fixture.task("pr-task", true).await;
    fixture.producer(false, json!({"kind":"register_pr", "task_id":"pr-task",
        "pr_id":"pr-1", "host":"github.com", "repository":"example/project",
        "number":7, "head":"0123456789abcdef0123456789abcdef01234567", "base":"main", "allowed_methods":["squash"]})).await;
    fixture.pr_view.answer(None);
    let pushes_before = user_pushes(&fixture.domain);
    let envelope = fixture.envelope(json!({"kind":"present_result", "task_id":"pr-task",
        "interaction_id":"pr-delivery", "body":"Code ready", "is_final":true,
        "targets":[{"kind":"pull_request", "pr_id":"pr-1", "head":"0123456789abcdef0123456789abcdef01234567"}]}));
    let (status, refused) = fixture.post(&fixture.agent, &envelope).await;
    assert_eq!((status, refused["code"].as_str()), (StatusCode::CONFLICT, Some("github_unreachable")), "{refused}");
    assert!(!fixture.domain.state().unwrap().interactions.contains_key(&"pr-delivery".into()));
    assert_eq!(user_pushes(&fixture.domain), pushes_before);
    fixture.finish().await;
}

// spec: github-reads/no-card/delivery-refused-names-the-reset [unit]
#[tokio::test]
async fn http_a_delivery_githubs_limit_holds_back_is_refused_naming_when_github_reads_again() {
    let mut fixture = Fixture::start().await;
    fixture.registered_pr().await;
    let limit = alondra_engine_ports::github_limit::RateLimit {
        resumes: Some(alondra_core::clock::now_millis() + 107_000),
        ..alondra_engine_ports::github_limit::RateLimit::primary("API rate limit already exceeded for user ID 1.")
    };
    let until = limit.resumes_utc().unwrap();
    fixture.pr_view.answer(None);
    fixture.pr_view.limit(limit);
    let pushes_before = user_pushes(&fixture.domain);
    let cards_before = fixture.domain.state().unwrap().interactions.len();
    let (status, refused) = fixture.present_as_mcp(json!({"kind":"pull_request"})).await;
    assert_eq!((status, refused["code"].as_str()), (StatusCode::CONFLICT, Some("github_unreachable")), "{refused}");
    let message = refused["message"].as_str().unwrap();
    assert!(message.contains("GitHub's rate limit") && message.contains(&until), "{message}");
    assert!(!message.contains("did not report"), "{message}");
    assert_eq!(fixture.domain.state().unwrap().interactions.len(), cards_before, "no card");
    assert_eq!(user_pushes(&fixture.domain), pushes_before);
    fixture.finish().await;
}

// spec: github-reads/delivery-wait/held-delivery-waits [unit]
// spec: github-reads/delivery-wait/woken-once-on-the-first-good-read [unit]
// spec: github-reads/delivery-wait/delivery-ends-the-wait [unit]
#[tokio::test]
async fn http_a_delivery_githubs_limit_holds_back_waits_for_github_and_presented_again_is_read_anew() {
    use crate::client_routes::PrView as _;
    let mut fixture = Fixture::start().await;
    fixture.registered_pr().await;
    fixture.pr_view.answer(Some(github_at(REGISTERED)));
    let answer = fixture.pr_view.view("https://github.com/example/project/pull/7").await.unwrap();
    let known = alondra_engine_ports::github::pr_facts(&answer).unwrap().identity.unwrap();
    crate::domain_github::execute_system(&*fixture.domain, Command::ObservePrAddress {
        pr_id: fixture.pr_id(), read: alondra_domain_model::PrRead::Address { repository: "example/project".into() }, read_started_at: 1,
        verdict: alondra_domain_model::PrAddressVerdict::Confirmed { key: known.key, locator: known.locator, current_repository: known.repository, branch: None },
    }).unwrap();
    fixture.pr_view.answer(None);
    fixture.pr_view.limit(alondra_engine_ports::github_limit::RateLimit {
        resumes: Some(alondra_core::clock::now_millis() + 107_000),
        ..alondra_engine_ports::github_limit::RateLimit::primary("API rate limit already exceeded for user ID 1.")
    });
    let (_, refused) = fixture.present_as_mcp(json!({"kind":"pull_request"})).await;
    assert_eq!(refused["code"], "github_unreachable", "{refused}");
    let message = refused["message"].as_str().unwrap();
    assert!(message.contains("end your turn, and Alondra tells you when GitHub answers"), "{message}");
    let waits = |fixture: &Fixture| fixture.domain.state().unwrap().tasks[&"pr-task".into()].github_wait.clone().map(|wait| wait.delivery.0);
    assert_eq!(waits(&fixture).as_deref(), Some("pr-delivery"));

    fixture.pr_view.answer(Some(github_at(PUSHED)));
    let (status, body) = fixture.present_as_mcp(json!({"kind":"pull_request"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(fixture.presented_head(), PUSHED, "its pull request was read from GitHub anew");
    assert_eq!(waits(&fixture), None);
    fixture.finish().await;
}

// spec: github-reads/delivery-wait/held-delivery-waits [unit]
#[tokio::test]
async fn http_a_delivery_whose_public_review_githubs_limit_holds_back_waits_for_github() {
    let mut fixture = Fixture::start().await;
    fixture.registered_pr().await;
    std::fs::write(fixture.home.join("config.toml"), "private_names = [\"Orchard\"]\n").unwrap();
    let (_, unread) = fixture.present_as_mcp(json!({"kind":"pull_request"})).await;
    assert_eq!(unread["code"], "public_content_review_unavailable", "{unread}");
    assert_eq!(fixture.domain.state().unwrap().tasks[&"pr-task".into()].github_wait, None, "no limit held it back");

    fixture.pr_view.limit(alondra_engine_ports::github_limit::RateLimit {
        resumes: Some(alondra_core::clock::now_millis() + 107_000),
        ..alondra_engine_ports::github_limit::RateLimit::primary("API rate limit already exceeded for user ID 1.")
    });
    let (_, held) = fixture.present_as_mcp(json!({"kind":"pull_request"})).await;
    assert_eq!(held["code"], "github_unreachable", "{held}");
    assert!(held["message"].as_str().unwrap().contains("end your turn"), "{held}");
    assert!(fixture.domain.state().unwrap().tasks[&"pr-task".into()].github_wait.is_some());
    fixture.finish().await;
}

// spec: github-reads/delivery-wait/other-failures-do-not-wait [unit]
#[tokio::test]
async fn http_a_delivery_refused_for_another_failure_of_github_does_not_wait_for_it() {
    let mut fixture = Fixture::start().await;
    fixture.registered_pr().await;
    fixture.pr_view.answer(None);
    let (status, refused) = fixture.present_as_mcp(json!({"kind":"pull_request"})).await;
    assert_eq!((status, refused["code"].as_str()), (StatusCode::CONFLICT, Some("github_unreachable")), "{refused}");
    assert_eq!(fixture.domain.state().unwrap().tasks[&"pr-task".into()].github_wait, None);
    fixture.finish().await;
}

#[tokio::test]
async fn http_a_pr_closed_just_before_delivery_is_refused_without_a_card_or_push() {
    let mut fixture = Fixture::start().await;
    fixture.registered_pr().await;
    let mut closed = github_at(REGISTERED);
    closed["state"] = json!("CLOSED");
    fixture.pr_view.answer(Some(closed));
    let pushes_before = user_pushes(&fixture.domain);
    let (status, refused) = fixture.present_as_mcp(json!({"kind":"pull_request"})).await;
    assert_eq!((status, refused["code"].as_str()), (StatusCode::CONFLICT, Some("pr_not_open")), "{refused}");
    assert_eq!(refused["contract"]["rule"], "pr_not_open");
    assert_eq!(fixture.domain.state().unwrap().pull_requests[&fixture.pr_id()].state, alondra_domain_model::PrState::Closed);
    assert!(!fixture.domain.state().unwrap().interactions.contains_key(&"pr-delivery".into()));
    assert_eq!(user_pushes(&fixture.domain), pushes_before);
    fixture.finish().await;
}

#[tokio::test]
async fn http_an_accepted_pr_is_merged_by_alondra_and_a_node_can_neither_claim_nor_complete() {
    use crate::domain_merges::{Checks, FakeGithub, Merger};
    use alondra_domain_model::MergeAttemptState;
    use std::time::Duration;
    let mut fixture = Fixture::start().await;
    fixture.task("merge-task", true).await;
    let head = "0123456789abcdef0123456789abcdef01234567";
    fixture.producer(false, json!({"kind":"register_pr", "task_id":"merge-task", "pr_id":"pr-7",
        "host":"github.com", "repository":"example/project", "number":7, "head":head, "base":"main",
        "allowed_methods":["squash"]})).await;
    fixture.producer(false, json!({"kind":"present_result", "task_id":"merge-task",
        "interaction_id":"delivery-7", "body":"Code ready", "is_final":true,
        "targets":[{"kind":"pull_request", "pr_id":"pr-7", "head":head}]})).await;
    let claim = fixture.client.post(format!("{}/merge-authorizations/claim", fixture.base)).bearer_auth(&fixture.agent)
        .json(&json!({"remote_head":head, "remote_base":"main", "base_verified":true})).send().await.unwrap();
    assert!(claim.status().is_client_error(), "nodes have no merge claim any more: {}", claim.status());
    let completion = fixture.envelope(json!({"kind":"complete_task", "task_id":"merge-task", "presentation_id":"delivery-7"}));
    let (status, body) = fixture.post(&fixture.agent, &completion).await;
    assert_eq!((status, body["code"].as_str()), (StatusCode::FORBIDDEN, Some("forbidden")), "{body}");
    fixture.user(json!({"kind":"accept_delivery", "presentation_id":"delivery-7",
        "targets":[{"kind":"pull_request", "pr_id":"github.com/example/project#7", "head":head}]}));
    let github = FakeGithub::new();
    github.open(7, head, Checks::Passed);
    Merger::with(Duration::ZERO, Duration::from_secs(60)).merge_due(&*fixture.domain, &github).await.unwrap();
    assert_eq!(github.merged.lock().unwrap().len(), 1);
    let state = fixture.domain.state().unwrap();
    assert_eq!(state.merge_authorizations.values().next().unwrap().attempt, MergeAttemptState::Confirmed);
    assert_eq!(state.pull_requests[&"github.com/example/project#7".into()].merged_head.as_deref(), Some(head));
    fixture.end_node("merge-task");
    assert_eq!(fixture.domain.state().unwrap().tasks[&"merge-task".into()].state, TaskState::Done);
    fixture.finish().await;
}

#[tokio::test]
async fn http_the_orchestrator_creates_every_task_with_its_plan() {
    let mut fixture = Fixture::start().await;
    let epoch = fixture.domain.state().unwrap().data_epoch.clone();
    let register = CommandEnvelope {
        protocol_version: PROTOCOL_VERSION, data_epoch: epoch, command_id: "register-b".into(),
        expected_revision: fixture.domain.state().unwrap().revision,
        command: Command::RegisterAgent { agent_id: "agent-b".into(), name: "Fresh node".into(), at: 0 },
    };
    fixture.domain.execute(&Actor::System, &register, None, || Ok(())).unwrap();
    fixture.producer(true, json!({"kind":"create_request", "request_id":"request-plan", "body":"Work in two steps"})).await;
    fixture.producer(true, json!({"kind":"title_request", "request_id":"request-plan", "title":"Two steps"})).await;
    let task = |id: &str, agent: Value, dependencies: Value, launch: Value| {
        let mut command = json!({"kind":"create_task", "task_id":id, "request_id":"request-plan", "title":id,
            "agent_id":agent, "review_prs":false, "dependencies":dependencies, "stack":null});
        if !launch.is_null() { command["launch"] = launch; }
        command
    };
    let cwd = fixture.home.to_str().unwrap().to_owned();
    let plan = |name: &str| json!({"name": name, "cwd": cwd, "model": "sonnet", "reason": "clear change", "mission": "Implement the requested change.\nVerify its behavior with the relevant tests."});
    let envelope = fixture.envelope(task("first", json!("agent-b"), json!([]), Value::Null));
    let orchestrator = fixture.orchestrator.clone();
    let (status, body) = fixture.post(&orchestrator, &envelope).await;
    assert_eq!((status, body["code"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("launch_plan_required")), "{body}");
    assert!(fixture.domain.state().unwrap().tasks.get(&"first".into()).is_none(), "even a task for a fresh node needs its plan");
    fixture.producer(true, task("first", json!("agent-b"), json!([]), plan("app/first"))).await;

    let envelope = fixture.envelope(task("second", json!("agent-b"), json!([]), plan("app/second")));
    let (status, body) = fixture.post(&orchestrator, &envelope).await;
    assert_eq!((status, body["code"].as_str()), (StatusCode::CONFLICT, Some("agent_busy")), "{body}");

    let envelope = fixture.envelope(task("later", Value::Null, json!(["first"]), Value::Null));
    let (status, body) = fixture.post(&orchestrator, &envelope).await;
    assert_eq!((status, body["code"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("launch_plan_required")), "{body}");
    assert!(fixture.domain.state().unwrap().tasks.get(&"later".into()).is_none(), "nothing was created");

    fixture.producer(true, task("later", Value::Null, json!(["first"]), plan("app/later"))).await;
    let stored = fixture.domain.launch_plan(&"later".into()).unwrap().unwrap();
    assert_eq!((stored.name.as_str(), stored.model.as_deref()), ("app/later", Some("sonnet")));
}

#[tokio::test]
async fn http_a_repository_with_capitals_registers_one_lowercase_pr_whichever_spelling_comes() {
    let mut fixture = Fixture::start().await;
    let head = "0123456789abcdef0123456789abcdef01234567";
    fixture.task("parcel-task", false).await;
    let register = |repository: &str| json!({"kind":"register_pr", "task_id":"parcel-task", "pr_id":"pr-65",
        "host":"github.com", "repository":repository, "number":65, "head":head, "base":"main", "allowed_methods":["squash"]});
    fixture.producer(false, register("acmecorp-private/Parcel")).await;
    let again = fixture.envelope(register("acmecorp-private/parcel"));
    let (status, refused) = fixture.post(&fixture.agent, &again).await;
    assert_eq!((status, refused["code"].as_str()), (StatusCode::CONFLICT, Some("no_effect")), "the other spelling is the PR already registered: {refused}");

    let state = fixture.domain.state().unwrap();
    let parcel = PrId::from("github.com/acmecorp-private/parcel#65");
    assert_eq!(state.pull_requests.keys().collect::<Vec<_>>(), vec![&parcel]);
    assert_eq!(state.pull_requests[&parcel].repository, "acmecorp-private/parcel");
    assert_eq!(state.tasks[&"parcel-task".into()].pr_id.as_ref(), Some(&parcel));
    fixture.finish().await;
}

#[tokio::test]
async fn http_a_pr_number_another_repository_already_used_is_registered_and_presented_as_its_own() {
    let mut fixture = Fixture::start().await;
    let head = "0123456789abcdef0123456789abcdef01234567";
    fixture.task("lumo-task", false).await;
    let skills: CommandEnvelope = serde_json::from_value(fixture.envelope(json!({"kind":"register_agent",
        "agent_id":"agent-b", "name":"Skills agent", "at":0}))).unwrap();
    fixture.domain.execute(&Actor::System, &skills, None, || Ok(())).unwrap();
    fixture.producer(true, json!({"kind":"create_request", "request_id":"request-skills", "body":"Work on skills"})).await;
    let cwd = fixture.home.to_str().unwrap().to_owned();
    fixture.producer(true, json!({"kind":"create_task", "task_id":"skills-task", "request_id":"request-skills",
        "title":"Task skills", "agent_id":null, "review_prs":false, "dependencies":[], "stack":null,
        "launch":{"name":"app/skills", "cwd":cwd, "model":"sonnet", "reason":"clear change", "mission":"Implement the requested change.\nVerify its behavior with the relevant tests."}})).await;
    fixture.user(json!({"kind":"assign_task", "task_id":"skills-task", "agent_id":"agent-b"}));
    let legacy: CommandEnvelope = serde_json::from_value(fixture.envelope(json!({"kind":"register_pr",
        "task_id":"skills-task", "pr_id":"pr-163", "host":"github.com", "repository":"acme/skills",
        "number":163, "head":head, "base":"main", "allowed_methods":["squash"]}))).unwrap();
    fixture.domain.execute(&Actor::Agent { agent_id: "agent-b".into() }, &legacy, None, || Ok(())).unwrap();

    fixture.producer(false, json!({"kind":"register_pr", "task_id":"lumo-task", "pr_id":"pr-163",
        "host":"github.com", "repository":"acme/lumo", "number":163, "head":head, "base":"main",
        "allowed_methods":["squash"]})).await;
    fixture.producer(false, json!({"kind":"present_result", "task_id":"lumo-task",
        "interaction_id":"lumo-delivery", "body":"Code ready", "is_final":true,
        "targets":[{"kind":"pull_request", "pr_id":"pr-163"}]})).await;

    let state = fixture.domain.state().unwrap();
    let lumo = PrId::from("github.com/acme/lumo#163");
    assert_eq!(state.pull_requests[&lumo].task_id.0, "lumo-task");
    assert_eq!(state.pull_requests[&PrId::from("pr-163")].repository, "acme/skills");
    assert_eq!(state.tasks[&"lumo-task".into()].pr_id.as_ref(), Some(&lumo));
    let InteractionPayload::Delivery { targets, .. } = &state.interactions[&"lumo-delivery".into()].payload else {
        panic!("the result is a delivery");
    };
    assert_eq!(targets, &vec![DeliveryTarget::PullRequest { pr_id: lumo, head: head.into() }],
        "the node's pr-163 is its own Lumo PR, not skills' #163");
    fixture.finish().await;
}

/// How long `git status` takes in a slow worktree, and how long the node waits for Alondra's
/// answer: git is slower than the node waits, as in a large monorepo.
const SLOW_STATUS_SECONDS: u32 = 2;
const NODE_WAITS: std::time::Duration = std::time::Duration::from_millis(600);
/// How long a node keeps sending the same delivery: the delivery's own GitHub reads can take
/// several seconds on a busy machine.
const SENDS_FOR: std::time::Duration = std::time::Duration::from_secs(90);

impl Fixture {
    /// The task's worktree, recorded as its own, whose checks take SLOW_STATUS_SECONDS.
    fn slow_worktree(&mut self, task: &str) -> PathBuf {
        let dir = alondra_engine_doubles::worktrees::testing::task_worktree(&self.home.join("repositories"), task);
        alondra_engine_doubles::worktrees::slow(&dir, std::time::Duration::from_secs(SLOW_STATUS_SECONDS.into()));
        let envelope: CommandEnvelope = serde_json::from_value(self.envelope(json!({"kind":"record_task_worktree",
            "task_id":task, "path":dir.to_str().unwrap(), "origin":"task", "branch":format!("worktree-{task}")}))).unwrap();
        self.domain.execute(&Actor::System, &envelope, None, || Ok(())).unwrap();
        dir
    }

    /// Sends `envelope` as a node does: it waits NODE_WAITS for the answer and, without one or
    /// told to send it again, sends the same call again a moment later, for SENDS_FOR at most.
    /// What each call heard.
    async fn send_until_answered(&self, envelope: &Value) -> Vec<String> {
        let node = reqwest::Client::builder().timeout(NODE_WAITS).build().unwrap();
        let mut heard = vec![];
        let started = std::time::Instant::now();
        while started.elapsed() < SENDS_FOR {
            match self.post_with(&node, &self.agent, envelope).await {
                Ok((StatusCode::OK, _)) => {
                    heard.push("stored".to_owned());
                    return heard;
                }
                Ok((status, body)) => heard.push(format!("{status} {}", body["code"].as_str().unwrap_or_default())),
                Err(error) if error.is_timeout() => heard.push("no answer".to_owned()),
                Err(error) => panic!("the call failed: {error}"),
            }
            tokio::time::sleep(NODE_WAITS).await;
        }
        heard
    }
}

#[tokio::test]
async fn http_a_final_delivery_slower_than_the_node_waits_is_stored_when_sent_again_with_the_same_id() {
    let mut fixture = Fixture::start().await;
    fixture.answering_within(ANSWER_WITHIN);
    let envelope = fixture.slow_delivery().await;

    let heard = fixture.send_until_answered(&envelope).await;

    assert_eq!(heard.last().map(String::as_str), Some("stored"), "what the node heard: {heard:?}");
    assert!(heard[..heard.len() - 1].iter().all(|answer| ["409 Conflict delivery_review_pending", "no answer"].contains(&answer.as_str())),
        "until then it heard that Alondra was still checking, or nothing on a busy machine: {heard:?}");
    assert_eq!(fixture.deliveries("pr-task"), 1);
    fixture.finish().await;
}

fn report(id: &str) -> Value {
    json!({"kind":"present_result", "task_id":"pr-task", "interaction_id":id, "body":"Detail of the work", "is_final":true, "targets":[{"kind":"text", "text":"Done"}]})
}

/// A node whose MCP declares it is of `version`.
fn node_of(version: &'static str) -> reqwest::Client {
    let headers = [("x-alondra-client-version".parse().unwrap(), version.parse().unwrap())].into_iter().collect();
    reqwest::Client::builder().default_headers(headers).build().unwrap()
}

// spec: spec-summaries/result/required [unit]
#[tokio::test]
async fn http_a_final_result_without_a_summary_goes_back_to_its_agent() {
    for work in ["a report", "an open pull request", "a report that proposes a plan", "the corrected result of a card the user asked about"] {
        let mut fixture = Fixture::start().await;
        let command = if work == "an open pull request" {
            fixture.registered_pr().await;
            present_pr(json!({"kind":"pull_request", "pr_id":"pr-1", "head":REGISTERED}))
        } else {
            fixture.task("pr-task", false).await;
            report("pr-delivery")
        };
        let mut envelope = fixture.envelope(command);
        if work == "a report that proposes a plan" {
            envelope["command"]["card"]["plan"] = json!("- [ ] Build it");
        }
        if work == "the corrected result of a card the user asked about" {
            fixture.producer(false, json!({"kind":"ask_question", "interaction_id":"asked", "scope":{"kind":"task", "task_id":"pr-task"},
                "recipient":{"kind":"user"}, "body":"Which answer?", "blocking":false, "options":[{"id":"yes", "label":"Yes"}, {"id":"no", "label":"No"}]})).await;
            fixture.user(json!({"kind":"request_clarification", "interaction_id":"asked", "reason":"unclear", "text":null}));
            envelope["command"]["card"]["replaces"] = json!("asked");
        }
        envelope["expected_revision"] = json!(0);
        let summary = envelope["command"]["card"].as_object_mut().unwrap().remove("summary").expect("the fixture writes one");
        let before = fixture.domain.state().unwrap().tasks[&"pr-task".into()].state;

        let (status, refusal) = fixture.post(&fixture.agent, &envelope).await;

        assert!(status.is_client_error(), "{work}: {status} {refusal}");
        assert_eq!((refusal["code"].as_str(), refusal["subject"].as_str()), (Some("summary_required"), Some("summary")), "{work}: {refusal}");
        let message = refusal["message"].as_str().unwrap();
        assert!(["headline", "why", "one to six blocks"].iter().all(|part| message.contains(part)), "{message}");
        let state = fixture.domain.state().unwrap();
        assert!(!state.interactions.contains_key(&"pr-delivery".into()), "{work}");
        assert_eq!(state.tasks[&"pr-task".into()].state, before, "{work}");

        envelope["command"]["card"]["summary"] = summary;
        let (status, body) = fixture.post(&fixture.agent, &envelope).await;
        assert_eq!(status, StatusCode::OK, "{work}, with its summary: {body}");
        fixture.finish().await;
    }
}

// spec: spec-summaries/result/not-needed [unit]
#[tokio::test]
async fn http_what_reaches_no_review_card_needs_no_summary() {
    for (is_final, nothing_to_review) in [(false, false), (true, true)] {
        let mut fixture = Fixture::start().await;
        fixture.task("pr-task", false).await;
        let mut envelope = fixture.envelope(report("pr-delivery"));
        envelope["command"]["is_final"] = json!(is_final);
        envelope["command"]["nothing_to_review"] = json!(nothing_to_review);
        envelope["command"]["card"]["kind"] = json!(if is_final { "review" } else { "know" });
        envelope["command"]["card"].as_object_mut().unwrap().remove("summary");
        envelope["expected_revision"] = json!(0);
        let (status, body) = fixture.post(&fixture.agent, &envelope).await;
        assert_eq!(status, StatusCode::OK, "final {is_final}: {body}");
        fixture.finish().await;
    }
}

// spec: spec-summaries/result/older-session [unit]
#[tokio::test]
async fn http_an_agent_whose_tools_are_older_than_alondra_can_still_deliver() {
    let mut fixture = Fixture::start().await;
    fixture.task("pr-task", false).await;
    let mut envelope = fixture.envelope(report("pr-delivery"));
    envelope["command"]["card"].as_object_mut().unwrap().remove("summary");
    envelope["expected_revision"] = json!(0);
    let (_, refusal) = fixture.post_with(&node_of(env!("CARGO_PKG_VERSION")), &fixture.agent, &envelope).await.unwrap();
    assert_eq!(refusal["code"], "summary_required", "{refusal}");
    let (status, body) = fixture.post_with(&node_of("0.0.1"), &fixture.agent, &envelope).await.unwrap();
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(fixture.domain.state().unwrap().interactions[&"pr-delivery".into()].body, "Detail of the work");
    fixture.finish().await;
}

// spec: spec-summaries/result/image-kept [unit]
#[tokio::test]
async fn http_alondra_keeps_the_image_of_a_results_summary() {
    let mut fixture = Fixture::start().await;
    fixture.task("pr-task", false).await;
    let worktree = alondra_engine_doubles::worktrees::testing::task_worktree(&fixture.home.join("repositories"), "pr-task");
    let recorded: CommandEnvelope = serde_json::from_value(fixture.envelope(json!({"kind":"record_task_worktree",
        "task_id":"pr-task", "path":worktree.to_str().unwrap(), "origin":"task", "branch":"worktree-pr-task"}))).unwrap();
    fixture.domain.execute(&Actor::System, &recorded, None, || Ok(())).unwrap();
    let shot = worktree.join("shots/after.png");
    std::fs::create_dir_all(shot.parent().unwrap()).unwrap();
    std::fs::write(shot.with_file_name(".gitignore"), "*\n").unwrap();
    std::fs::write(&shot, b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x01\x2c\0\0\0\xc8\x08\x06\0\0\0").unwrap();
    let mut envelope = fixture.envelope(report("pr-delivery"));
    envelope["command"]["card"]["summary"]["blocks"] = json!([{"kind":"image", "source":"shots/after.png", "alt":"The search after"}]);
    envelope["expected_revision"] = json!(0);
    let (status, body) = fixture.post(&fixture.agent, &envelope).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    std::fs::remove_file(&shot).unwrap();

    let state = fixture.domain.state().unwrap();
    let summary = state.interactions[&"pr-delivery".into()].card.summary.clone().unwrap();
    let alondra_domain_model::spec_summary::SummaryBlock::Image { image: Some(copy), .. } = &summary.blocks[0] else { panic!("{summary:?}") };
    assert!(summary.opening(summary.language).contains(&format!("![The search after]({})", copy.route())));
    use alondra_domain_model::specs::KeptImages as _;
    assert!(alondra_engine_ports::kept_images::HomeImages::new(&fixture.home).read(copy).is_some(), "the copy outlives the file");
    fixture.finish().await;
}

/// What the daemon answers a delivery within in these tests: far below NODE_WAITS.
const ANSWER_WITHIN: std::time::Duration = std::time::Duration::from_millis(100);

impl Fixture {
    fn answering_within(&self, budget: std::time::Duration) {
        let limits = self.daemon.delivery_reviews().limits();
        self.daemon.delivery_reviews().limit(crate::delivery_review::Limits { answer_within: budget, ..limits });
    }

    /// The final delivery of task `pr-task`'s PR, as the MCP server sends it, from a worktree
    /// where git is slower than the node waits.
    async fn slow_delivery(&mut self) -> Value {
        self.registered_pr().await;
        self.slow_worktree("pr-task");
        let mut envelope = self.envelope(present_pr(json!({"kind":"pull_request", "pr_id":"pr-1", "head":REGISTERED})));
        envelope["expected_revision"] = json!(0);
        envelope
    }

    fn deliveries(&self, task: &str) -> usize {
        self.domain.state().unwrap().interactions.values()
            .filter(|interaction| matches!(&interaction.scope, alondra_domain_model::Scope::Task { task_id } if *task_id == task.into())
                && matches!(interaction.payload, InteractionPayload::Delivery { .. }))
            .count()
    }
}

#[tokio::test]
async fn http_a_final_delivery_whose_call_is_cut_halfway_is_still_stored() {
    let mut fixture = Fixture::start().await;
    let envelope = fixture.slow_delivery().await;
    let impatient = reqwest::Client::builder().timeout(ANSWER_WITHIN).build().unwrap();

    let cut = fixture.post_with(&impatient, &fixture.agent, &envelope).await;

    assert!(cut.as_ref().is_err_and(reqwest::Error::is_timeout), "the node stopped waiting: {cut:?}");
    tokio::time::timeout(std::time::Duration::from_secs(60), async {
        while fixture.deliveries("pr-task") == 0 {
            tokio::time::sleep(ANSWER_WITHIN).await;
        }
    }).await.expect("the delivery is stored without the node sending it again");
    fixture.finish().await;
}

#[tokio::test]
async fn http_a_final_delivery_sent_again_with_the_same_id_after_it_was_stored_makes_no_second_card() {
    let mut fixture = Fixture::start().await;
    fixture.answering_within(ANSWER_WITHIN);
    let envelope = fixture.slow_delivery().await;
    assert_eq!(fixture.send_until_answered(&envelope).await.last().map(String::as_str), Some("stored"));
    let revision = fixture.domain.state().unwrap().revision;

    let (status, body) = fixture.post(&fixture.agent, &envelope).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(fixture.deliveries("pr-task"), 1);
    assert_eq!(fixture.domain.state().unwrap().revision, revision, "sending it again changed nothing");
    fixture.finish().await;
}

#[tokio::test]
async fn http_a_stored_final_delivery_sent_again_is_answered_without_a_new_check_however_busy_the_machine_is() {
    let mut fixture = Fixture::start().await;
    fixture.answering_within(ANSWER_WITHIN);
    let envelope = fixture.slow_delivery().await;
    assert_eq!(fixture.send_until_answered(&envelope).await.last().map(String::as_str), Some("stored"));
    let revision = fixture.domain.state().unwrap().revision;
    fixture.answering_within(std::time::Duration::ZERO);

    let (status, body) = fixture.post(&fixture.agent, &envelope).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["replayed"], json!(true), "{body}");
    assert_eq!(fixture.deliveries("pr-task"), 1);
    assert_eq!(fixture.domain.state().unwrap().revision, revision);
    fixture.finish().await;
}

#[tokio::test]
async fn http_a_final_delivery_whose_git_never_finishes_is_refused_saying_so() {
    let mut fixture = Fixture::start().await;
    let limits = fixture.daemon.delivery_reviews().limits();
    fixture.daemon.delivery_reviews().limit(crate::delivery_review::Limits { git_within: ANSWER_WITHIN, ..limits });
    let envelope = fixture.slow_delivery().await;

    let (status, body) = fixture.post(&fixture.agent, &envelope).await;

    assert_eq!((status, body["code"].as_str()), (StatusCode::CONFLICT, Some("worktree_check_timed_out")), "{body}");
    assert_eq!(fixture.deliveries("pr-task"), 0);
    fixture.finish().await;
}

#[tokio::test]
async fn http_a_final_delivery_with_thousands_of_checklist_lines_and_a_huge_pr_is_stored_within_the_budget() {
    let mut fixture = Fixture::start().await;
    fixture.registered_pr().await;
    let description: String = (1..=20_000).map(|line| format!("Line {line} of the PR description.\n")).collect();
    fixture.pr_view.answer(Some(json!({"state":"OPEN", "headRefOid":REGISTERED, "baseRefName":"main",
        "mergeable":"MERGEABLE", "mergeStateStatus":"CLEAN", "body":description,
        "files":(1..=3_000).map(|file| json!({"path":format!("Sources/File{file}.swift"), "additions":40, "deletions":2})).collect::<Vec<_>>()})));
    let body: String = (1..=5_000).map(|point| format!("- [x] Point {point}: done, test `point_{point}` passes\n")).collect();
    let mut envelope = fixture.envelope(json!({"kind":"present_result", "task_id":"pr-task", "interaction_id":"pr-delivery",
        "body":body, "is_final":true, "targets":[{"kind":"pull_request", "pr_id":"pr-1", "head":REGISTERED}]}));
    envelope["expected_revision"] = json!(0);
    let node = reqwest::Client::builder().timeout(std::time::Duration::from_secs(30)).build().unwrap();

    let (status, answer) = fixture.post_with(&node, &fixture.agent, &envelope).await.expect("answered before the node stops waiting");

    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(fixture.deliveries("pr-task"), 1);
    fixture.finish().await;
}

#[path = "delivery_reads_tests.rs"]
mod delivery_reads;

mod validation_calls {
    use super::*;
    use alondra_domain_model::specs::{self, Files, SpecFile, SpecFiles, SpecLevel};
    use alondra_domain_model::{CardKind, CardSpec, ContentKind, Hold, InteractionId, TaskId, ValidationKind};
    use alondra_domain_model::{Instruction, MergeBlocker, MergeMethod, MergeVerdict, ProviderPrKey, PullRequest};
    use alondra_engine_doubles::github::Offline;
    use alondra_engine_ports::branch_refresh::{BranchRefresher, Planned, Refresh};
    use alondra_engine_ports::github::{Pending, PrMerger, Status};
    use alondra_engine_ports::spec_worktrees::{FileBytes, SpecSource, SpecWorktrees};
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Condvar, Mutex};

    const SETTINGS: &str = "format = 1\n\n[specs]\nenabled = true\n";
    const BOUNDARY: &str = "id = \"billing\"\nowns = [\"crates/billing/**\"]\n\n[[suite]]\nid = \"unit\"\nrun = [\"true\"]\ntests = [\"crates/billing/tests/*.rs\"]\n";
    const FEATURE: &str = "@spec:billing.partial\nFeature: Partial refunds\n\n  @id:part\n  Scenario: Part of an order\n    Given a paid order of 30 EUR\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n\n  @id:alone @boundary:dependencies\n  Scenario: Billing uses no other component\n    Given the billing crate\n    When its dependencies are listed\n    Then none is another component\n";
    const TESTS: &str = "// spec: billing.partial/part\n#[test]\nfn part() { assert_eq!(refund(30, 10), 10); }\n\n// spec: billing.partial/alone\n#[test]\nfn alone() { assert!(dependencies().is_empty()); }\n";
    const TASK: &str = "vt";
    const BASE: &str = "0000000000000000000000000000000000000000";
    const HEAD: &str = "1111111111111111111111111111111111111111";
    const WAITS: std::time::Duration = std::time::Duration::from_secs(60);
    const MCP_GIVES_UP_AFTER: std::time::Duration = std::time::Duration::from_secs(30);

    #[derive(Clone)]
    struct Tree(BTreeMap<String, Vec<u8>>);
    impl Files for Tree {
        fn paths(&self) -> Vec<String> { self.0.keys().cloned().collect() }
        fn read(&self, path: &str) -> Option<Vec<u8>> { self.0.get(path).cloned() }
    }
    fn tree(code: &str) -> Tree {
        Tree([("alondra.toml", SETTINGS), ("specs/billing/boundary.toml", BOUNDARY), ("specs/billing/partial.feature", FEATURE),
            ("crates/billing/tests/refunds.rs", TESTS), ("crates/billing/src/lib.rs", code)]
            .into_iter().map(|(path, text)| (path.to_owned(), text.as_bytes().to_vec())).collect())
    }

    /// The task's repository in git: its base and the commit it validates, with git held up while
    /// `slow` is set, the number of times each commit's files were read, and how many times each
    /// call that is never kept between calls was asked.
    #[derive(Default)]
    struct SlowGit {
        slow: (Mutex<bool>, Condvar),
        reads: Mutex<BTreeMap<String, usize>>,
        asked: Mutex<BTreeMap<&'static str, usize>>,
        /// Whether the task has a second worktree, on the branch `printer`.
        second: Mutex<bool>,
    }
    impl SlowGit {
        fn hold(&self, slow: bool) {
            *self.slow.0.lock().unwrap() = slow;
            self.slow.1.notify_all();
        }
        fn git(&self) {
            let held = self.slow.0.lock().unwrap();
            drop(self.slow.1.wait_while(held, |slow| *slow).unwrap());
        }
        fn reads(&self, commit: &str) -> usize {
            self.reads.lock().unwrap().get(commit).copied().unwrap_or(0)
        }
        fn ask(&self, call: &'static str) {
            *self.asked.lock().unwrap().entry(call).or_default() += 1;
            self.git();
        }
        /// Each ready_for_validation asks once for uncommitted work and each record once for the
        /// commit its worktree is at, before git lets them go on, so this counts the calls that ran
        /// their own work.
        fn asked(&self, call: &str) -> usize {
            self.asked.lock().unwrap().get(call).copied().unwrap_or(0)
        }
    }
    /// Lets git go on when the test ends, failed or not, so no read is left waiting.
    struct Released(Arc<SlowGit>);
    impl Drop for Released {
        fn drop(&mut self) {
            self.0.hold(false);
        }
    }

    impl SpecWorktrees for SlowGit {
        fn own(&self, _: &alondra_domain_model::DomainState, _: &TaskId) -> Option<PathBuf> { Some(PathBuf::from("/worktree")) }
        fn repository(&self, _: &alondra_domain_model::DomainState, _: &TaskId) -> Option<PathBuf> { Some(PathBuf::from("/worktree")) }
        fn all(&self, _: &alondra_domain_model::DomainState, _: &TaskId) -> Vec<PathBuf> {
            let second = self.second.lock().unwrap().then(|| PathBuf::from("/second"));
            std::iter::once(PathBuf::from("/worktree")).chain(second).collect()
        }
        fn checked_out_branch(&self, root: &Path) -> Option<String> { Some(if root == Path::new("/second") { "printer" } else { "parser" }.into()) }
        fn head(&self, root: &Path) -> Result<SpecSource, String> { self.commit(root, HEAD) }
        fn base(&self, root: &Path) -> Result<SpecSource, String> { self.commit(root, BASE) }
        fn head_commit(&self, _: &Path) -> Result<String, String> { self.ask("head_commit"); Ok(HEAD.into()) }
        fn commit(&self, _: &Path, commit: &str) -> Result<SpecSource, String> {
            self.git();
            *self.reads.lock().unwrap().entry(commit.to_owned()).or_default() += 1;
            if commit != HEAD { return Ok(Box::new(tree("pub fn refund() {}\n"))); }
            let mut head = tree("pub fn refund(paid: u32, part: u32) -> u32 { part.min(paid) }\n");
            let entry = specs::engine::load(&head).unwrap().suite_passed("billing", "unit").unwrap();
            head.0.insert(entry.path, entry.bytes);
            Ok(Box::new(head))
        }
        fn base_commit(&self, _: &Path, _: &str) -> Result<String, String> { self.ask("base_commit"); Ok(BASE.into()) }
        fn merge_base(&self, _: &Path, _: &str, _: &str) -> Result<String, String> { self.ask("merge_base"); Ok(BASE.into()) }
        fn changed(&self, _: &Path, _: &str, _: &str) -> Result<Vec<String>, String> { self.git(); Ok(vec!["crates/billing/src/lib.rs".into()]) }
        fn uncommitted(&self, _: &Path) -> Result<Vec<String>, String> { self.ask("uncommitted"); Ok(vec![]) }
        fn settings(&self, _: &Path) -> Result<Option<Vec<u8>>, String> { Ok(Some(SETTINGS.as_bytes().to_vec())) }
        fn file(&self, _: &Path, path: &str, _: usize) -> Result<Vec<u8>, String> { Err(format!("{path} is not read here")) }
        fn write(&self, _: &Path, _: &FileBytes) -> Result<BTreeMap<String, String>, String> { Ok(BTreeMap::new()) }
    }

    impl Fixture {
        fn run_as(&mut self, actor: Actor, command: Command) {
            self.next_id += 1;
            let state = self.domain.state().unwrap();
            let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(),
                command_id: format!("vertical-{}", self.next_id).into(), expected_revision: state.revision, command };
            let kind = serde_json::to_value(&envelope.command).unwrap()["kind"].clone();
            self.domain.execute(&actor, &envelope, None, || Ok(())).unwrap_or_else(|error| panic!("{kind}: {error:?}"));
        }

        /// Task `vt` without stages, at work on agent-a, whose plan and specs the user approved,
        /// in a repository whose git is `git`.
        async fn approved(&mut self, git: Arc<SlowGit>) {
            self.domain.ports().provide::<dyn SpecWorktrees>(git);
            self.producer(true, json!({"kind":"create_request", "request_id":"request-vt", "body":"Refund part of an order"})).await;
            let cwd = self.home.to_str().unwrap().to_owned();
            self.producer(true, json!({"kind":"create_task", "task_id":TASK, "request_id":"request-vt", "title":"Refund part of an order",
                "agent_id":"agent-a", "review_prs":false, "dependencies":[], "stack":null,
                "launch":{"name":"app/vt", "cwd":cwd, "model":"sonnet", "reason":"clear change", "mission":"Implement the requested change.\nVerify its behavior with the relevant tests."}})).await;
            self.run_as(Actor::System, Command::RecordTaskStages { task_id: TASK.into(), staged: false, reason: "Simple work".into(), selections: BTreeMap::new() });
            let (path, text) = ("specs/billing/partial.feature", FEATURE.replace("receives 10 EUR", "receives exactly 10 EUR"));
            let changes: SpecFiles = [(path.to_owned(), Some(text.as_str().into()))].into_iter().collect();
            let check = specs::check(&tree("pub fn refund() {}\n"), &changes, &specs::NoImages);
            self.run_as(Actor::Agent { agent_id: "agent-a".into() }, Command::ProposeSpecs { task_id: TASK.into(), level: SpecLevel::Light,
                files: vec![SpecFile::of(path.into(), Some(text.as_str().into()))], check, summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) });
            let body = "- [ ] Refund part of an order (billing.partial/part)\n";
            let card = CardSpec::new(CardKind::Review, "Review the plan").content(ContentKind::Plan, body);
            self.run_as(Actor::System, Command::HoldHook { interaction_id: "vt-plan".into(), task_id: TASK.into(), agent_id: "agent-a".into(), hold: Hold::Plan,
                body: body.into(), options: Hold::Plan.options_offering(false), card });
            self.run_as(Actor::User { user_id: "fixture-user".into() }, Command::AnswerQuestion { attachments: vec![],
                interaction_id: "vt-plan".into(), option_id: Hold::APPROVE.into(), inputs: Default::default() });
            let due = self.domain.state().unwrap().tasks[&TaskId::from(TASK)].specs.due();
            self.run_as(Actor::System, Command::RecordSpecsWritten { task_id: TASK.into(),
                written: due.iter().map(|(path, text)| (path.clone(), specs::fingerprint(text.as_ref()))).collect() });
        }

        /// `approved`, with its round of validation open on HEAD.
        async fn validating(&mut self, git: Arc<SlowGit>) {
            self.approved(git).await;
            let ready = self.ready();
            let (status, body) = self.post(&self.agent, &ready).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(self.rounds(), [(HEAD.to_owned(), true)]);
        }

        /// Holds git up and shortens the answer to the node's wait, so a call that waits on git is
        /// answered still under way. Setting up the round runs under Alondra's own wait: a short
        /// one is spent before a busy machine finishes the first read.
        fn hold_git(&self, git: &SlowGit) {
            self.answering_within(ANSWER_WITHIN);
            git.hold(true);
        }

        fn ready(&mut self) -> Value {
            let mut envelope = self.envelope(json!({"kind":"ready_for_validation", "task_id":TASK}));
            envelope["expected_revision"] = json!(0);
            envelope
        }

        /// What the MCP server sends for a record: a new command id on every send.
        fn record(&mut self, subject: &str, check: &str) -> Value {
            let mut envelope = self.envelope(json!({"kind":"record_validation", "task_id":TASK, "subject":subject, "check":check, "verdict":"met",
                "reasoning":"The test checks the refunded amount", "nearest_wrong":"Refunding the whole order"}));
            envelope["expected_revision"] = json!(0);
            envelope
        }

        /// What the MCP server sends for a list of results: one record per item the round owes,
        /// each as the validator would record it.
        fn record_batch(&mut self, results: Vec<Value>) -> Value {
            let mut envelope = self.envelope(json!({"kind":"record_validations", "task_id":TASK, "results":results}));
            envelope["expected_revision"] = json!(0);
            envelope
        }

        /// A result for every validation of the round, the judged one unmet.
        fn owed_results(&self) -> Vec<Value> {
            let state = self.domain.state().unwrap();
            state.tasks[&TaskId::from(TASK)].validation.current().unwrap().items.iter().map(|item| {
                let verdict = if item.kind == ValidationKind::Judged { "unmet" } else { "met" };
                let mut result = json!({"subject":item.subject, "check":item.kind.as_str(), "verdict":verdict});
                if item.kind.judgment() { result["reasoning"] = json!("The test checks the refunded amount"); }
                if item.kind == ValidationKind::Adequate { result["nearest_wrong"] = json!("Refunding the whole order"); }
                if item.kind == ValidationKind::Suite { result["output"] = json!("test result: ok. 12 passed"); }
                result
            }).collect()
        }

        fn all_records(&self) -> Vec<alondra_domain_model::ValidationRecord> {
            self.domain.state().unwrap().tasks[&TaskId::from(TASK)].validation.records.clone()
        }

        fn records(&self, subject: &str, kind: ValidationKind) -> Vec<alondra_domain_model::ValidationRecord> {
            let state = self.domain.state().unwrap();
            state.tasks[&TaskId::from(TASK)].validation.records.iter().filter(|record| record.subject == subject && record.kind == kind).cloned().collect()
        }

        fn rounds(&self) -> Vec<(String, bool)> {
            let state = self.domain.state().unwrap();
            state.tasks[&TaskId::from(TASK)].validation.rounds.iter()
                .map(|round| (round.head.clone(), round.state == alondra_domain_model::RoundState::Validating)).collect()
        }

        /// Sends `envelope` as the node's MCP server does, which gives up after the 30 seconds the
        /// spec names. Git is held for the whole call, so an answer at all shows Alondra did not
        /// wait on it; the bound only ends a call that did, and a busy machine cannot spend it.
        async fn send(&self, envelope: &Value) -> (StatusCode, Value) {
            let node = reqwest::Client::builder().timeout(MCP_GIVES_UP_AFTER).build().unwrap();
            self.post_with(&node, &self.agent, envelope).await.unwrap_or_else(|error| panic!("no answer while git was held: {error}"))
        }

        async fn until(&self, what: &str, done: impl Fn(&Self) -> bool) {
            tokio::time::timeout(WAITS, async {
                while !done(self) {
                    tokio::time::sleep(ANSWER_WITHIN).await;
                }
            }).await.unwrap_or_else(|_| panic!("{what}"));
        }
    }

    /// Lets git go on once the call sent with it has had time to join the work under way; it gets
    /// the same outcome when it joins after the work ended.
    async fn release(git: &SlowGit) {
        tokio::time::sleep(ANSWER_WITHIN).await;
        git.hold(false);
    }

    fn code(answer: &(StatusCode, Value)) -> (StatusCode, &str) {
        (answer.0, answer.1["code"].as_str().unwrap_or_default())
    }

    /// GitHub reports that the pull request conflicts, and only once git is reading its commit.
    struct ConflictsOnceCommitsAreRead(Arc<SlowGit>, Mutex<Option<bool>>);

    impl PrMerger for ConflictsOnceCommitsAreRead {
        fn verdict<'a>(&'a self, _: &'a PullRequest) -> Pending<'a, MergeVerdict> {
            Box::pin(async move {
                let reading = tokio::time::timeout(WAITS, async {
                    while self.0.asked("merge_base") == 0 {
                        tokio::time::sleep(ANSWER_WITHIN).await;
                    }
                }).await.is_ok();
                *self.1.lock().unwrap() = Some(reading);
                Ok(MergeVerdict::Blocked { blockers: vec![MergeBlocker::Conflicts] })
            })
        }
        fn default_branch<'a>(&'a self, _: &'a PullRequest) -> Pending<'a, String> { Box::pin(async { Ok("main".to_owned()) }) }
        fn status<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, Status> { Offline.status(pr) }
        fn retarget<'a>(&'a self, pr: &'a PullRequest, key: &'a ProviderPrKey, base: &'a str) -> Pending<'a, ()> { Offline.retarget(pr, key, base) }
        fn merge<'a>(&'a self, pr: &'a PullRequest, key: &'a ProviderPrKey, head: &'a str, method: MergeMethod) -> Pending<'a, ()> { Offline.merge(pr, key, head, method) }
        fn merge_bypassing<'a>(&'a self, pr: &'a PullRequest, key: &'a ProviderPrKey, head: &'a str, method: MergeMethod) -> Pending<'a, ()> { Offline.merge_bypassing(pr, key, head, method) }
        fn in_queue<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, bool> { Offline.in_queue(pr) }
        fn is_draft<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, bool> { Offline.is_draft(pr) }
        fn ready<'a>(&'a self, pr: &'a PullRequest, key: &'a ProviderPrKey) -> Pending<'a, ()> { Offline.ready(pr, key) }
        fn required_checks<'a>(&'a self, pr: &'a PullRequest, base: &'a str) -> Pending<'a, Vec<String>> { Offline.required_checks(pr, base) }
        fn bypassable_checks<'a>(&'a self, pr: &'a PullRequest, base: &'a str) -> Pending<'a, Vec<String>> { Offline.bypassable_checks(pr, base) }
        fn can_merge<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, bool> { Offline.can_merge(pr) }
    }

    // spec: github-reads/delivery-reads/commits-read-alongside [unit]
    #[tokio::test]
    async fn http_the_commits_of_a_delivery_are_read_while_github_is_asked_whether_it_merges() {
        let mut fixture = Fixture::start().await;
        let git = Arc::new(SlowGit::default());
        fixture.registered_pr().await;
        fixture.domain.ports().provide::<dyn SpecWorktrees>(git.clone());
        fixture.pr_view.answer(Some(json!({"state":"OPEN", "headRefOid":REGISTERED, "baseRefName":"main", "baseRefOid":BASE,
            "mergeable":"MERGEABLE", "mergeStateStatus":"CLEAN"})));
        let github = Arc::new(ConflictsOnceCommitsAreRead(git, Mutex::default()));
        fixture.work.use_pr_merger(github.clone());

        let (status, refused) = fixture.present_as_mcp(json!({"kind":"pull_request", "pr_id":"pr-1"})).await;

        assert_eq!(*github.1.lock().unwrap(), Some(true), "git was reading the commit before GitHub said whether it merges");
        assert_eq!((status, refused["code"].as_str()), (StatusCode::CONFLICT, Some("pr_conflicts")), "{refused}");
        assert!(fixture.domain.state().unwrap().tasks[&"pr-task".into()].validation.readings.is_empty(), "nothing of the commit is recorded");
        fixture.finish().await;
    }

    /// GitHub says that the pull request conflicts and that the default branch is `main`.
    struct Conflicting;

    impl PrMerger for Conflicting {
        fn verdict<'a>(&'a self, _: &'a PullRequest) -> Pending<'a, MergeVerdict> { Box::pin(async { Ok(MergeVerdict::Blocked { blockers: vec![MergeBlocker::Conflicts] }) }) }
        fn default_branch<'a>(&'a self, _: &'a PullRequest) -> Pending<'a, String> { Box::pin(async { Ok("main".to_owned()) }) }
        fn status<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, Status> { Offline.status(pr) }
        fn retarget<'a>(&'a self, pr: &'a PullRequest, key: &'a ProviderPrKey, base: &'a str) -> Pending<'a, ()> { Offline.retarget(pr, key, base) }
        fn merge<'a>(&'a self, pr: &'a PullRequest, key: &'a ProviderPrKey, head: &'a str, method: MergeMethod) -> Pending<'a, ()> { Offline.merge(pr, key, head, method) }
        fn merge_bypassing<'a>(&'a self, pr: &'a PullRequest, key: &'a ProviderPrKey, head: &'a str, method: MergeMethod) -> Pending<'a, ()> { Offline.merge_bypassing(pr, key, head, method) }
        fn in_queue<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, bool> { Offline.in_queue(pr) }
        fn is_draft<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, bool> { Offline.is_draft(pr) }
        fn ready<'a>(&'a self, pr: &'a PullRequest, key: &'a ProviderPrKey) -> Pending<'a, ()> { Offline.ready(pr, key) }
        fn required_checks<'a>(&'a self, pr: &'a PullRequest, base: &'a str) -> Pending<'a, Vec<String>> { Offline.required_checks(pr, base) }
        fn bypassable_checks<'a>(&'a self, pr: &'a PullRequest, base: &'a str) -> Pending<'a, Vec<String>> { Offline.bypassable_checks(pr, base) }
        fn can_merge<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, bool> { Offline.can_merge(pr) }
    }

    fn only_derived() -> Planned {
        Planned::Ready(Refresh { new_head: HEAD.into(), base_tip: BASE.into(), taken: vec!["specs/ledger/billing/suites/unit.toml".into()] })
    }

    impl Fixture {
        /// The task registered pull request 7 into `base`.
        async fn targeting(&mut self, base: &str) {
            self.task("pr-task", true).await;
            self.register(base).await;
        }

        async fn register(&mut self, base: &str) {
            self.producer(false, json!({"kind":"register_pr", "task_id":"pr-task", "pr_id":"pr-1", "host":"github.com", "repository":"example/project",
                "number":7, "head":REGISTERED, "base":base, "allowed_methods":["squash"]})).await;
        }

        fn github_says(&self, base: &str, mergeable: &str, state: &str) {
            self.pr_view.answer(Some(json!({"state":"OPEN", "headRefOid":REGISTERED, "headRefName":"work-7", "baseRefName":base, "baseRefOid":BASE,
                "mergeable":mergeable, "mergeStateStatus":state})));
        }

        fn run_json(&self, actor: Actor, id: &str, mut command: Value) {
            alondra_domain_model::derive_wire_card(command.as_object_mut().unwrap());
            let state = self.domain.state().unwrap();
            self.domain.execute(&actor, &CommandEnvelope {
                protocol_version: 2, data_epoch: state.data_epoch.clone(), command_id: id.into(), expected_revision: state.revision,
                command: serde_json::from_value(command).unwrap(),
            }, None, || Ok(())).unwrap();
        }

        /// Another task, of another agent, delivers pull request 8 into `main`.
        async fn other_task_delivers(&mut self) {
            self.create_task("other-task", true).await;
            let other = || Actor::Agent { agent_id: "agent-b".into() };
            self.run_json(Actor::System, "agent-b", json!({"kind":"register_agent", "agent_id":"agent-b", "name":"Agent B", "at":0}));
            self.run_json(Actor::User { user_id: "fixture-user".into() }, "assign-b", json!({"kind":"assign_task", "task_id":"other-task", "agent_id":"agent-b"}));
            self.run_json(other(), "register-b", json!({"kind":"register_pr", "task_id":"other-task", "pr_id":"pr-2", "host":"github.com", "repository":"example/project",
                "number":8, "head":REGISTERED, "base":"main", "allowed_methods":["squash"]}));
            self.run_json(other(), "present-b", json!({"kind":"present_result", "task_id":"other-task", "interaction_id":"other-delivery",
                "body":"Code ready", "is_final":true, "targets":[{"kind":"pull_request", "pr_id":"pr-2", "head":REGISTERED}]}));
        }

        /// The task registered pull request 7 into `main`, stacked on the one of another task, still open.
        async fn stacked_on_one_still_open(&mut self) {
            self.other_task_delivers().await;
            self.run_json(Actor::Agent { agent_id: "agent-b".into() }, "ready-b", json!({"kind":"publish_stack_readiness", "task_id":"other-task",
                "presentation_id":"other-delivery", "pr_id":"pr-2", "head":REGISTERED, "ready":true}));
            let cwd = self.home.to_str().unwrap().to_owned();
            self.producer(true, json!({"kind":"create_request", "request_id":"request-pr-task", "body":"Work on pr-task"})).await;
            self.producer(true, json!({"kind":"create_task", "task_id":"pr-task", "request_id":"request-pr-task", "title":"Task pr-task",
                "agent_id":null, "review_prs":true, "dependencies":[],
                "stack":{"upstream_task":"other-task", "presentation_id":"other-delivery", "pr_id":"pr-2", "head":REGISTERED},
                "launch":{"name":"app/pr-task", "cwd":cwd, "model":"sonnet", "reason":"clear change", "mission":"Implement the requested change.\nVerify its behavior with the relevant tests."}})).await;
            self.user(json!({"kind":"assign_task", "task_id":"pr-task", "agent_id":"agent-a"}));
            self.register("main").await;
        }

        /// The task registered pull request 7 at `place`: into that branch, or stacked on an open one.
        async fn placed(&mut self, place: &str) -> &'static str {
            match place {
                STACKED => {
                    self.stacked_on_one_still_open().await;
                    "main"
                }
                "release" => {
                    self.targeting("release").await;
                    "release"
                }
                _ => {
                    self.targeting("main").await;
                    "main"
                }
            }
        }

        fn left_as_pushed(&self, git: &alondra_engine_doubles::branch_refresh::ScriptedRefresher) -> bool {
            git.publications().is_empty() && self.domain.state().unwrap().branch_refreshes.is_empty()
        }

        /// GitHub says the pull request conflicts with `base`, and git that only derived files do.
        fn conflicts_in_derived_files(&self, base: &str) -> Arc<alondra_engine_doubles::branch_refresh::ScriptedRefresher> {
            self.conflicts(base, vec![only_derived(); 8])
        }

        /// GitHub says every pull request conflicts with `base`, and git answers each of `plans`.
        fn conflicts(&self, base: &str, plans: Vec<Planned>) -> Arc<alondra_engine_doubles::branch_refresh::ScriptedRefresher> {
            let git = Arc::new(alondra_engine_doubles::branch_refresh::ScriptedRefresher::default());
            plans.into_iter().for_each(|planned| git.plans(planned));
            self.domain.ports().provide::<dyn SpecWorktrees>(Arc::new(SlowGit::default()));
            self.domain.ports().provide::<dyn BranchRefresher>(git.clone());
            self.work.use_pr_merger(Arc::new(Conflicting));
            self.github_says(base, "CONFLICTING", "DIRTY");
            git
        }

        fn conflicts_handed_back(&self, delivery: &str) -> usize {
            let state = self.domain.state().unwrap();
            let InteractionPayload::Delivery { feedback, .. } = &state.interactions[&delivery.into()].payload else { panic!("a delivery") };
            feedback.iter().filter(|feedback| feedback.instruction == Instruction::Conflicts).count()
        }
    }

    const STACKED: &str = "stacked on one still open";

    // spec: branch-update/delivered-pr/conflict-merging-would-not-resolve-is-the-nodes [unit]
    // spec: branch-update/presented-pr/conflict-merging-would-not-resolve-refused [unit]
    #[tokio::test]
    async fn http_a_conflict_that_merging_would_not_resolve_refuses_the_presentation() {
        for (place, code) in [("release", "pr_conflicts"), (STACKED, "pr_conflicts"), ("main", "validation_required")] {
            let mut fixture = Fixture::start().await;
            let base = fixture.placed(place).await;
            let git = fixture.conflicts_in_derived_files(base);

            let (status, answer) = fixture.present_as_mcp(json!({"kind":"pull_request", "pr_id":"pr-1"})).await;

            assert_eq!((status, answer["code"].as_str()), (StatusCode::CONFLICT, Some(code)), "{place}: {answer}");
            assert!(fixture.left_as_pushed(&git), "{place}");
            fixture.finish().await;
        }
    }

    // spec: branch-update/delivered-pr/conflict-merging-would-not-resolve-is-the-nodes [unit]
    #[tokio::test]
    async fn a_conflict_that_merging_would_not_resolve_takes_the_delivery_back_to_its_node() {
        for (place, handed_back) in [("release", 1), (STACKED, 1), ("main", 0)] {
            let mut fixture = Fixture::start().await;
            let base = fixture.placed(place).await;
            fixture.github_says(base, "MERGEABLE", "CLEAN");
            fixture.producer(false, present_pr(json!({"kind":"pull_request", "pr_id":"pr-1", "head":REGISTERED}))).await;
            let git = fixture.conflicts_in_derived_files(base);

            let state = fixture.work.domain.state();
            fixture.work.details.refresh(&state, &*fixture.pr_view).await;
            fixture.work.hand_back_what_merging_leaves().await;

            assert_eq!(fixture.conflicts_handed_back("pr-delivery"), handed_back, "{place}");
            assert!(fixture.left_as_pushed(&git), "{place}");
            fixture.finish().await;
        }
    }

    // spec: branch-update/delivered-pr/derived-conflict-can-be-accepted [unit]
    #[tokio::test]
    async fn a_delivery_that_goes_back_for_its_conflict_takes_back_no_other_whose_conflict_merging_resolves() {
        let mut fixture = Fixture::start().await;
        fixture.targeting("main").await;
        fixture.github_says("main", "MERGEABLE", "CLEAN");
        fixture.producer(false, present_pr(json!({"kind":"pull_request", "pr_id":"pr-1", "head":REGISTERED}))).await;
        fixture.other_task_delivers().await;
        let code = || Planned::NotDerived { conflicted: vec!["src/lib.rs".into()] };
        fixture.conflicts("main", vec![code(), code(), only_derived()]);
        fixture.work.details.refresh(&fixture.work.domain.state(), &*fixture.pr_view).await;

        let gate = crate::push_gate::check(&fixture.work.domain.read(), Some(&fixture.work), Some("pr-delivery"), std::time::Duration::ZERO).await;

        assert_eq!(gate, crate::push_gate::Gate::Drop("pr_conflicts"));
        assert_eq!((fixture.conflicts_handed_back("pr-delivery"), fixture.conflicts_handed_back("other-delivery")), (1, 0));
        fixture.finish().await;
    }

    // spec: node-calls/validation-calls/slow-record-answers-pending [unit]
    #[tokio::test]
    async fn a_record_that_waits_on_git_is_answered_still_under_way_within_the_wait() {
        assert_eq!(crate::delivery_review::Limits::default().answer_within, std::time::Duration::from_secs(20), "Alondra answers within 20 seconds");
        let mut fixture = Fixture::start().await;
        let git = Arc::new(SlowGit::default());
        let _released = Released(git.clone());
        fixture.validating(git.clone()).await;
        fixture.hold_git(&git);
        let record = fixture.record("billing/unit", "suite");

        let answer = fixture.send(&record).await;

        assert_eq!(code(&answer), (StatusCode::CONFLICT, "validation_pending"), "{}", answer.1);
        let said = answer.1["message"].as_str().unwrap();
        assert!(said.starts_with("Nothing is recorded yet") && said.contains("Send the same call again") && said.contains("joins the reading under way"), "{said}");
        assert!(fixture.records("billing/unit", ValidationKind::Suite).is_empty());
        git.hold(false);
        fixture.finish().await;
    }

    // spec: node-calls/validation-calls/cut-record-is-recorded-once [unit]
    // spec: node-calls/validation-calls/cut-record-is-recorded-once-2 [unit]
    #[tokio::test]
    async fn a_record_whose_call_was_cut_is_recorded_once_and_sending_it_again_answers_its_outcome() {
        let mut fixture = Fixture::start().await;
        let git = Arc::new(SlowGit::default());
        let _released = Released(git.clone());
        fixture.validating(git.clone()).await;
        fixture.answering_within(WAITS);
        git.hold(true);
        let first = fixture.record("billing/unit", "suite");

        tokio::select! {
            answer = fixture.post(&fixture.agent, &first) => panic!("git is held, so nothing answers yet: {answer:?}"),
            () = fixture.until("Alondra waits on git for the record", |fixture| fixture.daemon.delivery_reviews().listening() == 1) => {}
        }
        fixture.until("Alondra stopped waiting for the node that gave up", |fixture| fixture.daemon.delivery_reviews().listening() == 0).await;
        git.hold(false);
        fixture.until("the cut record is stored", |fixture| !fixture.records("billing/unit", ValidationKind::Suite).is_empty()).await;

        let [recorded] = fixture.records("billing/unit", ValidationKind::Suite).try_into().unwrap();
        let head = specs::engine::load(&*git.commit(Path::new("/worktree"), HEAD).unwrap()).unwrap();
        let read = head.fingerprint("billing/unit", ValidationKind::Suite.engine().unwrap()).unwrap();
        assert_eq!((recorded.verdict, recorded.inputs.as_str()), (alondra_domain_model::ValidationVerdict::Met, read.as_str()), "met, at the fingerprint Alondra read of HEAD");
        let revision = fixture.domain.state().unwrap().revision;
        let again = fixture.record("billing/unit", "suite");
        assert_ne!(again["command_id"], first["command_id"]);

        let answer = fixture.post(&fixture.agent, &again).await;

        assert_eq!(answer.0, StatusCode::OK, "{}", answer.1);
        assert_eq!(fixture.domain.state().unwrap().revision, revision, "the second send got the first one's outcome and stored nothing");
        assert_eq!(fixture.records("billing/unit", ValidationKind::Suite).len(), 1);
        fixture.finish().await;
    }

    // spec: node-calls/validation-calls/resend-joins-the-reading [unit]
    #[tokio::test]
    async fn a_record_sent_again_while_it_waits_on_git_joins_it() {
        let mut fixture = Fixture::start().await;
        let git = Arc::new(SlowGit::default());
        let _released = Released(git.clone());
        fixture.validating(git.clone()).await;
        let (reads, bases) = (git.reads(HEAD), git.asked("head_commit"));
        fixture.hold_git(&git);
        let first = fixture.record("billing/unit", "suite");
        assert_eq!(code(&fixture.send(&first).await), (StatusCode::CONFLICT, "validation_pending"));
        let again = fixture.record("billing/unit", "suite");
        fixture.answering_within(WAITS);

        let (second, ()) = tokio::join!(fixture.post(&fixture.agent, &again), release(&git));

        assert_eq!(second.0, StatusCode::OK, "{}", second.1);
        assert_eq!(fixture.records("billing/unit", ValidationKind::Suite).len(), 1);
        assert_eq!(git.reads(HEAD), reads, "the round's commit was read once, before either send");
        assert_eq!(git.asked("head_commit"), bases + 1, "one record ran for both sends");
        fixture.finish().await;
    }

    // spec: node-calls/validation-calls/another-record-runs-on-its-own [unit]
    #[tokio::test]
    async fn a_different_record_never_takes_the_outcome_of_another() {
        let mut fixture = Fixture::start().await;
        let git = Arc::new(SlowGit::default());
        let _released = Released(git.clone());
        fixture.validating(git.clone()).await;
        fixture.hold_git(&git);
        let unit = fixture.record("billing/unit", "suite");
        let part = fixture.record("billing.partial/part", "adequate");

        assert_eq!(code(&fixture.send(&unit).await), (StatusCode::CONFLICT, "validation_pending"));
        assert_eq!(code(&fixture.send(&part).await), (StatusCode::CONFLICT, "validation_pending"));
        git.hold(false);

        fixture.until("both records are stored", |fixture| fixture.records("billing/unit", ValidationKind::Suite).len() == 1
            && fixture.records("billing.partial/part", ValidationKind::Adequate).len() == 1).await;
        fixture.finish().await;
    }

    // spec: node-calls/validation-calls/ready-sent-again-joins [unit]
    #[tokio::test]
    async fn asking_for_validation_again_while_the_first_call_waits_on_git_joins_it() {
        let mut fixture = Fixture::start().await;
        let git = Arc::new(SlowGit::default());
        let _released = Released(git.clone());
        fixture.approved(git.clone()).await;
        let checks = git.asked("uncommitted");
        fixture.hold_git(&git);
        let first = fixture.ready();
        assert_eq!(code(&fixture.send(&first).await), (StatusCode::CONFLICT, "validation_pending"));
        let again = fixture.ready();
        fixture.answering_within(WAITS);

        let ((status, body), ()) = tokio::join!(fixture.post(&fixture.agent, &again), release(&git));

        assert_eq!(status, StatusCode::OK, "the second call gets the first one's outcome, not validation_open: {body}");
        assert_eq!(fixture.rounds(), [(HEAD.to_owned(), true)], "one round, open on HEAD");
        assert_eq!(git.asked("uncommitted"), checks + 1, "one ready_for_validation ran for both calls");
        fixture.finish().await;
    }

    // spec: node-calls/validation-calls/own-round-answer [unit]
    #[tokio::test]
    async fn the_agent_that_validates_its_own_round_is_told_to_validate_it_and_not_to_end_its_turn() {
        let mut fixture = Fixture::start().await;
        let git = Arc::new(SlowGit::default());
        let _released = Released(git.clone());
        fixture.approved(git.clone()).await;
        let ready = fixture.ready();

        let (status, body) = fixture.post(&fixture.agent, &ready).await;

        assert_eq!(status, StatusCode::OK, "{body}");
        let notice = body["notice"].as_str().unwrap_or_else(|| panic!("the answer carries what to do next: {body}"));
        assert!(notice.contains("is yours") && notice.contains("validate your own work") && notice.contains("no other agent takes it over"), "{notice}");
        assert!(notice.contains("Run and judge each check") && notice.contains("record each with record_validation") && notice.contains("deliver with present_result"), "{notice}");
        assert!(notice.contains("do not end your turn"), "{notice}");
        assert!(!notice.to_lowercase().replace("do not end your turn", "").contains("end your turn"), "{notice}");
        fixture.finish().await;
    }

    // spec: task-flow/round-of-a-pull-request/a-result-is-read-and-written-from-the-worktree-of-its-round [unit]
    #[tokio::test]
    async fn an_agent_is_told_the_worktree_of_the_pull_request_it_validates() {
        let mut fixture = Fixture::start().await;
        let git = Arc::new(SlowGit::default());
        let _released = Released(git.clone());
        fixture.approved(git.clone()).await;
        *git.second.lock().unwrap() = true;
        fixture.run_as(Actor::Agent { agent_id: "agent-a".into() }, Command::RegisterPr { task_id: TASK.into(), pr_id: "github.com/owner/app#6".into(), host: "github.com".into(), repository: "owner/app".into(),
            number: 6, head: HEAD.into(), base: "parser".into(), allowed_methods: vec![alondra_domain_model::MergeMethod::Squash], branch: Some("printer".into()), worktree: None });
        let mut ready = fixture.ready();
        ready["command"]["pull_request"] = json!("owner/app#6");

        let (status, opened) = fixture.post(&fixture.agent, &ready).await;
        assert_eq!(status, StatusCode::OK, "{opened}");
        let judged = fixture.record("billing.partial/part", "adequate");
        let (status, recorded) = fixture.post(&fixture.agent, &judged).await;

        assert_eq!(status, StatusCode::OK, "{recorded}");
        assert!(opened["notice"].as_str().is_some_and(|notice| notice.contains("in /second")), "{opened}");
        assert_eq!(recorded["worktree"], "/second", "{recorded}");
        fixture.finish().await;
    }

    // spec: node-calls/validation-calls/reading-holds-back-no-other-call [unit]
    #[tokio::test]
    async fn records_waiting_on_git_do_not_hold_back_another_call() {
        let mut fixture = Fixture::start().await;
        let git = Arc::new(SlowGit::default());
        let _released = Released(git.clone());
        fixture.validating(git.clone()).await;
        fixture.hold_git(&git);
        let unit = fixture.record("billing/unit", "suite");
        let part = fixture.record("billing.partial/part", "adequate");
        assert_eq!(code(&fixture.send(&unit).await), (StatusCode::CONFLICT, "validation_pending"));
        assert_eq!(code(&fixture.send(&part).await), (StatusCode::CONFLICT, "validation_pending"));
        let mut ask = fixture.envelope(json!({"kind":"ask_question", "interaction_id":"vt-question", "scope":{"kind":"task","task_id":TASK},
            "recipient":{"kind":"user"}, "body":"Round refunds down or up?", "blocking":false,
            "options":[{"id":"down","label":"Round down"},{"id":"up","label":"Round up"}]}));
        ask["expected_revision"] = json!(0);

        let asked = tokio::time::timeout(WAITS, fixture.post(&fixture.agent, &ask)).await.expect("the question is not held back by the readings");

        assert_eq!(asked.0, StatusCode::OK, "{}", asked.1);
        assert!(fixture.domain.state().unwrap().interactions.contains_key(&InteractionId::from("vt-question")));
        assert!(fixture.records("billing/unit", ValidationKind::Suite).is_empty() && fixture.records("billing.partial/part", ValidationKind::Adequate).is_empty(),
            "both records still wait on git");
        git.hold(false);
        fixture.finish().await;
    }

    // spec: node-calls/validation-batch/batch-records-every-item [unit]
    #[tokio::test]
    async fn a_list_of_results_is_recorded_in_one_call_each_with_its_own_verdict() {
        let mut fixture = Fixture::start().await;
        let git = Arc::new(SlowGit::default());
        let _released = Released(git.clone());
        fixture.validating(git.clone()).await;
        let mut results = fixture.owed_results();
        results.push(json!({"subject":"billing/unit", "check":"suite", "verdict":"met", "output":"test result: ok. 12 passed"}));
        assert!(results.iter().any(|result| result["check"] == "adequate"), "the round owes an adequacy: {results:?}");
        let batch = fixture.record_batch(results.clone());

        let (status, body) = fixture.post(&fixture.agent, &batch).await;

        assert_eq!(status, StatusCode::OK, "{body}");
        let records = fixture.all_records();
        assert_eq!(records.len(), results.len());
        for result in &results {
            let kept = records.iter().find(|record| record.subject == result["subject"].as_str().unwrap() && record.kind.as_str() == result["check"].as_str().unwrap()).expect("every item is recorded");
            assert_eq!(kept.verdict.as_str(), result["verdict"].as_str().unwrap(), "{result}");
            assert_eq!(kept.reasoning.as_deref(), result["reasoning"].as_str(), "{result}");
            assert_eq!(kept.nearest_wrong.as_deref(), result["nearest_wrong"].as_str(), "{result}");
        }
        let states: Vec<_> = fixture.domain.state().unwrap().tasks[&TaskId::from(TASK)].validation.current().unwrap().items.iter().map(|item| item.state).collect();
        assert!(states.iter().all(|state| *state != alondra_domain_model::ValidationState::Running), "every item of the round has its verdict: {states:?}");
        fixture.finish().await;
    }

    // spec: node-calls/validation-batch/one-wrong-item-refuses-the-batch [unit]
    #[tokio::test]
    async fn one_wrong_item_refuses_the_whole_list_and_every_wrong_item_is_named() {
        let mut fixture = Fixture::start().await;
        let git = Arc::new(SlowGit::default());
        let _released = Released(git.clone());
        fixture.validating(git.clone()).await;
        let revision = fixture.domain.state().unwrap().revision;
        let batch = fixture.record_batch(vec![
            json!({"subject":"billing/unit", "check":"suite", "verdict":"met", "output":"test result: ok. 12 passed"}),
            json!({"subject":"billing.partial/part", "check":"adequate", "verdict":"met", "reasoning":"The test checks the refunded amount"}),
            json!({"subject":"billing.nothing/here", "check":"judged", "verdict":"met", "reasoning":"It holds"}),
        ]);

        let (status, body) = fixture.post(&fixture.agent, &batch).await;

        assert_ne!(status, StatusCode::OK, "{body}");
        assert_eq!(body["code"], json!("invalid_batch"), "{body}");
        let said = body["message"].as_str().unwrap();
        assert!(said.contains("item 2 billing.partial/part") && said.contains("field nearest_wrong"), "{said}");
        assert!(said.contains("item 3 billing.nothing/here") && said.contains("code unknown_subject"), "{said}");
        assert!(!said.contains("item 1"), "the right item is not named: {said}");
        assert!(fixture.all_records().is_empty(), "nothing of the list was recorded");
        assert_eq!(fixture.domain.state().unwrap().revision, revision);
        fixture.finish().await;
    }

    // spec: node-calls/validation-batch/one-reading-per-batch [unit]
    #[tokio::test]
    async fn the_commit_is_read_once_for_a_whole_list() {
        let mut fixture = Fixture::start().await;
        let git = Arc::new(SlowGit::default());
        let _released = Released(git.clone());
        fixture.validating(git.clone()).await;
        let (reads, bases) = (git.reads(HEAD), git.asked("head_commit"));
        let results = fixture.owed_results();
        let batch = fixture.record_batch(results.clone());

        let (status, body) = fixture.post(&fixture.agent, &batch).await;

        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(fixture.all_records().len(), results.len());
        assert_eq!(git.reads(HEAD), reads, "the files of the round's commit were not read again");
        assert_eq!(git.asked("head_commit"), bases + 1, "one reading of the commit served every result of the list");
        fixture.finish().await;
    }

    // spec: node-calls/validation-batch/list-limits [unit]
    #[tokio::test]
    async fn a_list_outside_its_limits_is_refused_whole() {
        let mut fixture = Fixture::start().await;
        let git = Arc::new(SlowGit::default());
        let _released = Released(git.clone());
        fixture.validating(git.clone()).await;
        let revision = fixture.domain.state().unwrap().revision;
        let unit = json!({"subject":"billing/unit", "check":"suite", "verdict":"met"});
        let cases = [
            (vec![], "results holds 1 to 100 items"),
            (vec![unit.clone(); 101], "results holds 1 to 100 items"),
            (vec![unit.clone(), unit.clone()], "item 2 repeats item 1: billing/unit (suite)"),
        ];
        for (results, message) in cases {
            let batch = fixture.record_batch(results);

            let (status, body) = fixture.post(&fixture.agent, &batch).await;

            assert_ne!(status, StatusCode::OK, "{body}");
            assert_eq!((body["code"].as_str(), body["subject"].as_str()), (Some("invalid_input"), Some("results")), "{body}");
            assert!(body["message"].as_str().unwrap().contains(message), "{body}");
        }
        assert!(fixture.all_records().is_empty());
        assert_eq!(fixture.domain.state().unwrap().revision, revision);
        fixture.finish().await;
    }

    // spec: node-calls/validation-batch/single-form-still-records [unit]
    #[tokio::test]
    async fn a_single_record_with_its_fields_at_the_top_level_is_recorded_as_before() {
        let mut fixture = Fixture::start().await;
        let git = Arc::new(SlowGit::default());
        let _released = Released(git.clone());
        fixture.validating(git.clone()).await;
        let single = fixture.record("billing/unit", "suite");

        let (status, body) = fixture.post(&fixture.agent, &single).await;

        assert_eq!(status, StatusCode::OK, "{body}");
        let [kept] = fixture.all_records().try_into().unwrap();
        assert_eq!((kept.subject.as_str(), kept.kind, kept.verdict), ("billing/unit", ValidationKind::Suite, alondra_domain_model::ValidationVerdict::Met));
        fixture.finish().await;
    }

    // spec: node-calls/validation-batch/cut-batch-is-recorded-once [unit]
    #[tokio::test]
    async fn a_list_whose_call_was_cut_is_recorded_once_when_it_is_sent_again() {
        let mut fixture = Fixture::start().await;
        let git = Arc::new(SlowGit::default());
        let _released = Released(git.clone());
        fixture.validating(git.clone()).await;
        let bases = git.asked("head_commit");
        fixture.hold_git(&git);
        let results = fixture.owed_results();
        let first = fixture.record_batch(results.clone());
        assert_eq!(code(&fixture.send(&first).await), (StatusCode::CONFLICT, "validation_pending"));
        let again = fixture.record_batch(results.clone());
        assert_ne!(again["command_id"], first["command_id"]);
        fixture.answering_within(WAITS);

        let (second, ()) = tokio::join!(fixture.post(&fixture.agent, &again), release(&git));

        assert_eq!(second.0, StatusCode::OK, "{}", second.1);
        let records = fixture.all_records();
        assert_eq!(records.len(), results.len(), "one record of each, none twice");
        assert_eq!(git.asked("head_commit"), bases + 1, "one list ran for both sends");
        fixture.finish().await;
    }
}

// spec: push-alerts/grouping/same-card-replaces [unit]
// spec: push-alerts/grouping/own-id-per-card-mac-phone [unit]
#[test]
fn a_cards_collapse_id_is_stable_and_belongs_to_one_daemon_and_phone() {
    let (first, second) = (URL_SAFE_NO_PAD.encode([1u8; 32]), URL_SAFE_NO_PAD.encode([2u8; 32]));
    let daemon = SigningKey::from_slice(&[3u8; 32]).unwrap();
    let restarted = SigningKey::from_slice(&[3u8; 32]).unwrap();
    let other = SigningKey::from_slice(&[4u8; 32]).unwrap();
    let card = "t-push-group-retract-result-1";
    let id = crate::service::collapse_id(&daemon, &first, card);
    assert_eq!(id, crate::service::collapse_id(&restarted, &first, card), "the same card replaces its notification");
    assert_ne!(id, crate::service::collapse_id(&daemon, &first, "t-push-group-retract-result-2"));
    assert_ne!(id, crate::service::collapse_id(&daemon, &second, card), "each phone has its own ids");
    assert_ne!(id, crate::service::collapse_id(&other, &first, card), "the phone and the card alone do not give the id");
    assert!(id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')));
}
