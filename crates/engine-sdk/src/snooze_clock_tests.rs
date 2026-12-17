use super::*;
use alondra_domain_model::{Actor, CardKind, CardSpec, CommandEnvelope, InteractionId, PROTOCOL_VERSION, QuestionOption, Recipient, Scope};
use crate::domain_runtime::DomainRuntime;
use tokio::sync::watch;
use std::sync::atomic::{AtomicI64, Ordering};
use tokio::sync::mpsc;

const SNOOZED_AT: i64 = 1_000;

struct Waiting {
    now: Arc<AtomicI64>,
    wakes: mpsc::UnboundedSender<ClockWake>,
    waits: watch::Receiver<(u32, Option<i64>)>,
}

struct FakeClock {
    now: Arc<AtomicI64>,
    wakes: mpsc::UnboundedReceiver<ClockWake>,
    waits: watch::Sender<(u32, Option<i64>)>,
}

impl Clock for FakeClock {
    fn now(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }

    async fn wait(&mut self, deadline: Option<i64>) -> ClockWake {
        self.waits.send_modify(|(waits, armed)| (*waits, *armed) = (*waits + 1, deadline));
        self.wakes.recv().await.unwrap_or(ClockWake::Closed)
    }
}

impl Waiting {
    fn set_now(&self, now: i64) {
        self.now.store(now, Ordering::SeqCst);
    }

    fn wake(&self, wake: ClockWake) {
        self.wakes.send(wake).unwrap();
    }

    async fn next_wait(&mut self) -> Option<i64> {
        self.waits.changed().await.unwrap();
        self.waits.borrow_and_update().1
    }
}

struct Fixture {
    _root: crate::test_support::Directory,
    domain: Arc<DomainRuntime>,
    waiting: Waiting,
    runner: tokio::task::JoinHandle<()>,
}

impl Fixture {
    async fn start(snoozed: &[(&str, i64)], now: i64) -> Self {
        let root = crate::test_support::Directory::new();
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let domain = Arc::new(crate::model_fixture::open(&home).unwrap());
        step(&domain, Actor::System, Command::RegisterAgent { agent_id: "agent-a".into(), name: "A".into(), at: 0 });
        step(&domain, Actor::User { user_id: "u".into() }, Command::CreateRequest {
            request_id: "request".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false });
        step(&domain, Actor::Orchestrator { generation: 0 }, Command::CreateTask {
            priority: Default::default(), plan_items: None, continues: None, task_id: "task-a".into(), request_id: "request".into(), title: "Task".into(),
            agent_id: Some("agent-a".into()), review_prs: false, dependencies: Default::default(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")) });
        ask(&domain, "open");
        for (card, _) in snoozed {
            ask(&domain, card);
        }
        for (card, until) in snoozed {
            snooze(&domain, card, *until);
        }
        let now = Arc::new(AtomicI64::new(now));
        let (wakes, wake_receiver) = mpsc::unbounded_channel();
        let (waits, wait_receiver) = watch::channel((0, None));
        let clock = FakeClock { now: Arc::clone(&now), wakes: wake_receiver, waits };
        let runner = tokio::spawn(run_with(domain.clone(), clock));
        let waiting = Waiting { now, wakes, waits: wait_receiver };
        Self { _root: root, domain, waiting, runner }
    }

    fn card(&self, id: &str) -> alondra_domain_model::Interaction {
        self.domain.state().unwrap().interactions[&InteractionId::from(id)].clone()
    }

    fn user_notices(&self, id: &str) -> usize {
        self.domain.store().lock().unwrap().pending_messages().unwrap().into_iter()
            .filter(|message| message.interaction_id.as_deref() == Some(id) && message.recipient_kind == "user")
            .count()
    }

    async fn finish(self) {
        drop(self.waiting);
        self.runner.await.unwrap();
        drop(self.domain);
    }
}

fn step(domain: &DomainRuntime, actor: Actor, command: Command) {
    let state = domain.state().unwrap();
    domain.execute(&actor, &CommandEnvelope {
        protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(),
        command_id: format!("step-{}", alondra_foundation::random_hex(8)).into(), expected_revision: state.revision, command,
    }, None, || Ok(())).unwrap();
}

fn ask(domain: &DomainRuntime, id: &str) {
    step(domain, Actor::Agent { agent_id: "agent-a".into() }, Command::AskQuestion {
        attachments: vec![], interaction_id: id.into(), scope: Scope::Task { task_id: "task-a".into() },
        recipient: Recipient::User, body: "Choose".into(), blocking: false,
        options: vec![QuestionOption { id: "yes".into(), label: "Yes".into(), description: None }],
        card: CardSpec::derived(CardKind::Provide, "Answer the question"),
    });
}

fn snooze(domain: &DomainRuntime, id: &str, until: i64) {
    step(domain, Actor::User { user_id: "u".into() }, Command::SnoozeCard { interaction_id: id.into(), until, now: SNOOZED_AT });
}

#[tokio::test]
async fn the_cards_already_due_when_the_daemon_starts_come_back_once_and_the_rest_wait_for_their_hour() {
    let mut fixture = Fixture::start(&[("early", 2_000), ("late", 9_000), ("later", 12_000)], 10_000).await;
    assert_eq!(fixture.waiting.next_wait().await, Some(12_000), "the one that is still ahead sets the timer");
    assert_eq!(fixture.card("early").snoozed_until, None);
    assert_eq!(fixture.card("late").snoozed_until, None);
    assert_eq!(fixture.card("later").snoozed_until, Some(12_000));
    assert_eq!(fixture.user_notices("early"), 2, "the question and its return");
    assert_eq!(fixture.user_notices("late"), 2);
    assert_eq!(fixture.user_notices("later"), 1);
    fixture.finish().await;
}

#[tokio::test]
async fn the_timer_follows_the_nearest_hour_and_each_card_returns_when_its_hour_comes() {
    let mut fixture = Fixture::start(&[("first", 5_000), ("second", 8_000)], 2_000).await;
    assert_eq!(fixture.waiting.next_wait().await, Some(5_000));
    fixture.waiting.set_now(5_000);
    fixture.waiting.wake(ClockWake::Deadline);
    assert_eq!(fixture.waiting.next_wait().await, Some(8_000), "the timer moves on to the next hour");
    assert_eq!(fixture.card("first").snoozed_until, None);
    assert_eq!(fixture.card("second").snoozed_until, Some(8_000));
    fixture.waiting.set_now(8_000);
    fixture.waiting.wake(ClockWake::Deadline);
    assert_eq!(fixture.waiting.next_wait().await, None, "nothing is left to wake for");
    assert_eq!(fixture.card("second").snoozed_until, None);
    assert_eq!(fixture.user_notices("first"), 2);
    assert_eq!(fixture.user_notices("second"), 2);
    fixture.finish().await;
}

#[tokio::test]
async fn a_card_snoozed_while_the_clock_sleeps_moves_the_timer_to_its_hour() {
    let mut fixture = Fixture::start(&[("far", 20_000)], 2_000).await;
    assert_eq!(fixture.waiting.next_wait().await, Some(20_000));
    snooze(&fixture.domain, "open", 6_000);
    assert_eq!(fixture.waiting.next_wait().await, Some(6_000), "a committed snooze re-arms the timer");
    fixture.finish().await;
}

#[tokio::test]
async fn a_card_the_user_returns_by_hand_never_sounds_again_when_its_old_timer_fires() {
    let mut fixture = Fixture::start(&[("card", 5_000), ("other", 9_000)], 2_000).await;
    assert_eq!(fixture.waiting.next_wait().await, Some(5_000));
    step(&fixture.domain, Actor::User { user_id: "u".into() }, Command::UnsnoozeCard { interaction_id: "card".into() });
    assert_eq!(fixture.waiting.next_wait().await, Some(9_000), "the hour of the card that came back is gone");
    assert_eq!(fixture.user_notices("card"), 2);
    fixture.waiting.set_now(5_000);
    fixture.waiting.wake(ClockWake::Deadline);
    assert_eq!(fixture.waiting.next_wait().await, Some(9_000));
    assert_eq!(fixture.user_notices("card"), 2, "the hour passing tells the user nothing more");
    fixture.finish().await;
}

#[tokio::test]
async fn a_cancelled_task_drops_the_hour_of_its_snoozed_card_and_nothing_sounds() {
    let mut fixture = Fixture::start(&[("card", 5_000)], 2_000).await;
    assert_eq!(fixture.waiting.next_wait().await, Some(5_000));
    step(&fixture.domain, Actor::User { user_id: "u".into() }, Command::CancelTask { task_id: "task-a".into(), reason: None });
    assert_eq!(fixture.waiting.next_wait().await, None);
    fixture.waiting.set_now(5_000);
    fixture.waiting.wake(ClockWake::Deadline);
    assert_eq!(fixture.waiting.next_wait().await, None);
    assert!(fixture.card("card").withdrawn);
    assert_eq!(fixture.user_notices("card"), 1, "only the question itself: the return never told anyone");
    fixture.finish().await;
}

#[tokio::test]
async fn a_clock_set_forward_returns_what_is_now_due_and_a_new_time_zone_moves_no_hour() {
    let mut fixture = Fixture::start(&[("card", 50_000), ("other", 90_000)], 2_000).await;
    assert_eq!(fixture.waiting.next_wait().await, Some(50_000));
    fixture.waiting.wake(ClockWake::Changed(ClockChange::TimeZone));
    assert_eq!(fixture.waiting.next_wait().await, Some(50_000), "a time zone change keeps the absolute instant");
    assert_eq!(fixture.card("card").snoozed_until, Some(50_000));
    fixture.waiting.set_now(60_000);
    fixture.waiting.wake(ClockWake::Changed(ClockChange::SystemClock));
    assert_eq!(fixture.waiting.next_wait().await, Some(90_000));
    assert_eq!(fixture.card("card").snoozed_until, None);
    assert_eq!(fixture.user_notices("card"), 2);
    fixture.waiting.set_now(1_000);
    fixture.waiting.wake(ClockWake::Changed(ClockChange::SystemClock));
    assert_eq!(fixture.waiting.next_wait().await, Some(90_000), "a clock set back brings nothing back and moves no hour");
    assert_eq!(fixture.card("other").snoozed_until, Some(90_000));
    fixture.finish().await;
}
