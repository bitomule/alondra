use super::*;
use alondra_domain_model::DomainState;
use alondra_engine_ports::clashes::ClashNotices;
use alondra_engine_ports::edit_notices::{Answer, Asked, DetailQuery, DetailRefused, EditNotices, NoticeEvent, NoticeLog, Session};
use alondra_engine_ports::clashes::Clashed;
use std::sync::Barrier;

/// Answers `text` once the other reading has started too, so one that waited for the other hangs.
struct Says {
    both: Arc<Barrier>,
    text: Option<&'static str>,
}

impl Says {
    fn answer(&self) -> Answer {
        self.both.wait();
        Answer { notice: self.text.map(str::to_owned), problem: None }
    }
}

impl EditNotices for Says {
    fn notice(&self, _: &Session, _: Asked, _: Arc<dyn NoticeLog>) -> Answer {
        self.answer()
    }

    fn detail(&self, _: &std::path::Path, _: &[PathBuf], _: &DetailQuery) -> Result<serde_json::Value, DetailRefused> {
        Ok(Value::Null)
    }
}

impl ClashNotices for Says {
    fn notice(&self, _: Arc<DomainState>, _: &Session, _: Asked, _: Arc<dyn NoticeLog>) -> Answer {
        self.answer()
    }
}

async fn told(rules: Option<&'static str>) -> Value {
    let mut fixture = Fixture::start().await;
    fixture.task("clashing", false).await;
    let both = Arc::new(Barrier::new(2));
    let domain = fixture.daemon.domain();
    domain.ports().provide::<dyn EditNotices>(Arc::new(Says { both: both.clone(), text: rules }));
    domain.ports().provide::<dyn ClashNotices>(Arc::new(Says { both, text: Some("CLASH") }));
    let (bearer, cwd) = (fixture.agent.clone(), fixture.home.clone());
    let asked = Asked { event: NoticeEvent::Ran, agent: None, cwd, later: false };
    let answer = alondra_core::clock::spawn_blocking(move || crate::edit_notices::told(domain, &bearer, asked)).await.unwrap().unwrap();
    fixture.finish().await;
    answer
}

// spec: clash-notice/notice/the-rules-of-the-part-and-a-clash-arrive-together
#[tokio::test]
async fn the_rules_go_first_and_then_the_clash() {
    assert_eq!(told(Some("RULES")).await, json!({"notice": "RULES\n\nCLASH"}));
}

// spec: clash-notice/never-holds/a-slow-reading-of-the-specs-does-not-hold-the-clash
#[tokio::test]
async fn a_reading_of_the_specs_with_nothing_to_say_does_not_hold_the_clash() {
    assert_eq!(told(None).await, json!({"notice": "CLASH"}));
}

/// Git's place: `src/refunds.rs` clashes between the two tasks. What is told and recorded goes
/// through the daemon's own log.
struct Git;

impl ClashNotices for Git {
    fn notice(&self, _: Arc<DomainState>, session: &Session, asked: Asked, log: Arc<dyn NoticeLog>) -> Answer {
        let other = if session.task == "first" { "second" } else { "first" };
        let clash = Clashed { task: other.to_owned(), file: "src/refunds.rs".to_owned() };
        let claimed = log.claim_clashes(session, asked.agent.as_deref().unwrap_or_default(), &[clash]).unwrap();
        Answer { notice: claimed.first().map(|clash| format!("{} clashes in {}", clash.task, clash.file)), problem: None }
    }
}

// spec: clash-notice/tasks/each-of-the-two-agents-is-told-once-and-nothing-else-happens
#[tokio::test]
async fn each_of_two_tasks_is_told_once_through_the_service_and_nothing_else_happens() {
    let mut fixture = Fixture::start().await;
    fixture.task("first", false).await;
    let register: CommandEnvelope = serde_json::from_value(fixture.envelope(json!({"kind":"register_agent", "agent_id":"agent-b", "name":"Agent B", "at":0}))).unwrap();
    fixture.domain.execute(&Actor::System, &register, None, || Ok(())).unwrap();
    fixture.create_task("second", false).await;
    fixture.user(json!({"kind":"assign_task", "task_id":"second", "agent_id":"agent-b"}));
    let second = fixture.domain.issue(Principal::Agent { session_id: "agent-b".into(), task_binding: None, provider_agent_id: None })
        .unwrap().expose_for_child_environment().to_owned();
    fixture.daemon.domain().ports().provide::<dyn ClashNotices>(Arc::new(Git));
    let before = fixture.domain.state().unwrap();

    let mut told = Vec::new();
    for bearer in [second.clone(), fixture.agent.clone(), second.clone(), fixture.agent.clone(), second, fixture.agent.clone()] {
        let response = fixture.client.post(format!("{}/agents/edit-notice", fixture.base)).bearer_auth(bearer)
            .json(&json!({"event":"ran", "cwd":fixture.home})).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        told.push(response.json::<Value>().await.unwrap()["notice"].clone());
    }

    assert_eq!(told, [json!("first clashes in src/refunds.rs"), json!("second clashes in src/refunds.rs"), Value::Null, Value::Null, Value::Null, Value::Null]);
    let after = fixture.domain.state().unwrap();
    assert_eq!((after.interactions.len(), after.revision), (before.interactions.len(), before.revision), "no card, no wait and no change of any task");
    fixture.finish().await;
}
