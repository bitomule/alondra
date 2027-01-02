//! The screens and the actions of a phone while the Mac does its own work.
use super::operation_result_tests::Fixture;
use super::*;
use crate::engine_tests::Kernel as _;
use crate::views::actions::tests::{apply_seed_command, checked_on_github, presented_pr};
use alondra_domain_model::{
    Actor, CardKind, CardSpec, Command, CommandEnvelope, DeliveryTarget, InteractionPayload, LaunchPlan, MergeBlocker, MergeMethod,
    MergeVerdict, QuestionOption, Recipient, Scope,
};
use alondra_view_model::action_id::{ActionId, Verb};

const PATIENCE: Duration = Duration::from_secs(60);

fn node() -> Actor {
    Actor::Agent { agent_id: "node".into() }
}

fn ask(card: &str) -> Command {
    Command::AskQuestion {
        attachments: vec![], interaction_id: card.into(), scope: Scope::Task { task_id: "asking".into() },
        recipient: Recipient::User, body: "Choose".into(), blocking: false,
        options: ["yes", "no"].map(|id| QuestionOption { id: id.into(), label: id.into(), description: None }).into(),
        card: CardSpec::new(CardKind::Decide, "Pick the parser").why("The tests need one."),
    }
}

impl Fixture {
    /// A task of a node with `cards` waiting for the user.
    fn asking(cards: &[&str]) -> Self {
        let f = Self::new();
        f.seed_cards(cards);
        f
    }

    fn seed_cards(&self, cards: &[&str]) {
        let domain = &*self.domain;
        apply_seed_command(domain, Actor::System, "node", Command::RegisterAgent { agent_id: "node".into(), name: "Node".into(), at: 0 });
        apply_seed_command(domain, Actor::User { user_id: "user".into() }, "asked-work", Command::CreateRequest {
            request_id: "asked-work".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false });
        apply_seed_command(domain, Actor::Orchestrator { generation: 0 }, "asking", Command::CreateTask {
            priority: Default::default(), plan_items: None, continues: None, task_id: "asking".into(),
            request_id: "asked-work".into(), title: "Asking".into(), agent_id: Some("node".into()), review_prs: false,
            dependencies: Default::default(), stack: None, launch: Some(LaunchPlan::new("node", "/tmp")) });
        for card in cards { apply_seed_command(domain, node(), card, ask(card)); }
    }

    fn press(&self, id: &str, action: &ActionId, option: &str) -> Envelope {
        let last = id.bytes().fold(0u64, |sum, byte| sum * 31 % 1_000_000_007 + u64::from(byte));
        self.work(id, "POST", "/actions", Some(json!({"protocol":1, "command_id":format!("5f0c2d9e-8d0b-4c71-9b0e-{last:012x}"),
            "data_epoch":self.domain.state().data_epoch, "client":"ios", "lang":"en", "action_id":action.to_string(),
            "option_id":option, "input":{}})))
    }

    fn answer(&self, id: &str, card: &str, option: &str) -> Envelope {
        self.press(id, &ActionId::new(Verb::Ans, card, self.domain.state().revision, None).unwrap(), option)
    }

    fn answered(&self, card: &str) -> Option<String> {
        match &self.domain.state().interactions[&card.into()].payload {
            InteractionPayload::Question { answer, .. } => answer.as_ref().map(|answer| answer.option_id.clone()),
            other => panic!("{card} is no question: {other:?}"),
        }
    }

    /// A second task with its own pull request to merge, beside the one of `presented_pr`.
    fn seed_second_pr(&self, head: &str) {
        let domain = &*self.domain;
        let agent = Actor::Agent { agent_id: "agent-b".into() };
        apply_seed_command(domain, Actor::System, "agent-b", Command::RegisterAgent { agent_id: "agent-b".into(), name: "Agent B".into(), at: 0 });
        apply_seed_command(domain, Actor::Orchestrator { generation: 0 }, "title", Command::TitleRequest { request_id: "request".into(), title: "Work".into() });
        apply_seed_command(domain, Actor::Orchestrator { generation: 0 }, "second", Command::CreateTask {
            priority: Default::default(), plan_items: None, continues: None, task_id: "second".into(),
            request_id: "request".into(), title: "Second".into(), agent_id: Some("agent-b".into()), review_prs: false,
            dependencies: Default::default(), stack: None, launch: Some(LaunchPlan::new("node", "/tmp")) });
        apply_seed_command(domain, agent.clone(), "register-second", Command::RegisterPr {
            task_id: "second".into(), pr_id: "pr-2".into(), host: "github.com".into(), repository: "me/app".into(),
            number: 8, head: head.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
        apply_seed_command(domain, agent, "present-second", Command::PresentResult {
            checklist: Vec::new(), attachments: vec![], task_id: "second".into(), interaction_id: "result-2".into(), body: "Ready".into(),
            targets: vec![DeliveryTarget::PullRequest { pr_id: "pr-2".into(), head: head.into() }],
            is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the second result", &[], true) });
        checked_on_github(domain);
    }

    async fn screen(&self, id: &str, key: &str) -> Value {
        let path = format!("/views/{key}?protocol=1&client=ios&lang=en");
        let read = self.direct(self.work(id, "GET", &path, None));
        self.opened(&tokio::time::timeout(PATIENCE, read).await.unwrap_or_else(|_| panic!("{key} waits for other work")))
    }

    async fn screens_answer(&self, work: &str) {
        for key in ["home", "tasks", "card:card-1", "machine", "accounts", "model_prices", "programs", "mcp_servers", "metrics"] {
            let screen = self.screen(&format!("{}-meanwhile", key.replace(':', "-")), key).await;
            assert_eq!(screen["status"], 200, "{key} while {work}: {screen}");
        }
    }
}

// spec: app-serving/screens/a-screen-is-answered-while-other-work-goes-on
#[tokio::test]
async fn a_screen_is_answered_while_the_mac_s_own_work_reads_the_database() {
    let f = Fixture::asking(&["card-1"]);
    let _reading = f.domain.own_read();
    f.screens_answer("the Mac's own work reads").await;
}

// spec: app-serving/screens/a-screen-is-answered-while-other-work-goes-on
#[tokio::test]
async fn a_screen_is_answered_while_the_mac_s_own_work_writes_to_the_database() {
    let f = Fixture::asking(&["card-1"]);
    let _writing = f.domain.store().lock().unwrap();
    f.screens_answer("the Mac's own work writes").await;
    let history = f.direct(f.work("history", "GET", "/tasks/asking/history", None));
    let history = f.opened(&tokio::time::timeout(PATIENCE, history).await.expect("the history waits for the write"));
    assert_eq!(history["status"], 200, "{history}");
}

// spec: app-serving/screens/a-screen-is-answered-while-other-work-goes-on
#[tokio::test]
async fn a_screen_is_answered_while_as_many_nodes_as_are_answered_at_a_time_read() {
    let f = Fixture::asking(&["card-1"]);
    let nodes = f.domain.kernel().read_work.clone();
    let mut releases = Vec::new();
    for _ in 0..nodes.available() {
        let (release, held) = std::sync::mpsc::channel::<()>();
        let (started, reading) = tokio::sync::oneshot::channel();
        let nodes = nodes.clone();
        tokio::spawn(async move { nodes.run(move || { started.send(()).unwrap(); let _ = held.recv(); }).await });
        reading.await.unwrap();
        releases.push(release);
    }
    assert_eq!(nodes.available(), 0);
    f.screens_answer("the nodes read").await;
}

// spec: app-serving/screens/screens-asked-for-at-once-do-not-wait-for-each-other
#[tokio::test]
async fn a_screen_is_answered_while_three_others_are_being_read() {
    let f = Fixture::asking(&["card-1"]);
    let mut releases = Vec::new();
    for _ in 0..3 {
        let (release, held) = std::sync::mpsc::channel::<()>();
        let (started, reading) = tokio::sync::oneshot::channel();
        let (domain, turns) = (f.domain.clone(), f.domain.kernel().screen_work.clone());
        tokio::spawn(async move {
            turns.run(move || {
                let _read = domain.live_read();
                started.send(()).unwrap();
                let _ = held.recv();
            }).await
        });
        reading.await.unwrap();
        releases.push(release);
    }
    let home = f.screen("home-meanwhile", "home").await;
    assert_eq!(home["status"], 200, "{home}");
}

// spec: app-serving/screens/the-threads-that-answer-the-apps-go-before-the-builds
#[tokio::test]
async fn a_screen_is_read_and_drawn_on_threads_that_go_before_the_builds() {
    use alondra_foundation::thread_priority::{Priority, current};
    use alondra_store_sqlite::AsSqlite as _;
    let f = Fixture::asking(&["card-1"]);
    let (read, turns) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(Vec::new())));
    f.domain.kernel().reads.lock().unwrap().sqlite_mut().on_live_read({ let read = read.clone(); move |_| read.lock().unwrap().push(current()) });
    f.domain.kernel().screen_work.on_start({ let turns = turns.clone(); move || turns.lock().unwrap().push(current()) });
    assert_eq!(f.screen("home", "home").await["status"], 200);
    for (work, threads, least) in [("reading the database", read.lock().unwrap(), 1), ("the turns to read and to draw", turns.lock().unwrap(), 2)] {
        assert!(threads.len() >= least, "{work}: {threads:?}");
        assert!(threads.iter().all(|priority| *priority == Priority::UserInitiated), "{work}: {threads:?}");
    }
}

// spec: app-serving/screens/a-screen-shows-what-was-last-stored-when-it-was-asked-for
#[tokio::test]
async fn a_card_answered_from_the_phone_is_gone_from_the_home_it_asks_for_next() {
    let f = Fixture::asking(&["card-1", "card-2"]);
    let lists = |home: &Value, card: &str| home["body"].to_string().contains(card);
    let before = f.screen("home-before", "home").await;
    assert!(lists(&before, "card-1") && lists(&before, "card-2"), "{before}");
    let answered = f.opened(&f.direct(f.answer("answer", "card-1", "yes")).await);
    assert_eq!(answered["body"]["outcome"], "applied", "{answered}");
    let after = f.screen("home-after", "home").await;
    assert!(!lists(&after, "card-1") && lists(&after, "card-2"), "{after}");
}

// spec: app-serving/actions/an-answer-goes-before-the-changes-of-the-nodes-that-wait
#[tokio::test]
async fn an_answer_is_stored_right_after_the_change_being_stored_and_before_the_nodes_that_waited() {
    let f = Fixture::asking(&["card-1"]);
    let (waits, mut waiting) = tokio::sync::mpsc::unbounded_channel();
    f.domain.store().on_wait(move || { let _ = waits.send(()); });
    let before = f.domain.state().revision;
    let answer = f.answer("answer", "card-1", "yes");
    let being_stored = f.domain.store().lock().unwrap();
    let mut nodes = Vec::new();
    for index in 0..20 {
        let domain = f.domain.clone();
        nodes.push(std::thread::spawn(move || {
            let id = format!("node-card-{index}");
            let change = CommandEnvelope { protocol_version: 2, data_epoch: domain.state().data_epoch.clone(),
                command_id: id.as_str().into(), expected_revision: 0, command: ask(&id) };
            domain.kernel().execute_fixture(&node(), change).unwrap().revision
        }));
        waiting.recv().await.unwrap();
    }
    let mut answering = std::pin::pin!(f.direct(answer));
    tokio::select! {
        _ = &mut answering => panic!("the answer did not wait for the change being stored"),
        _ = waiting.recv() => {}
    }
    drop(being_stored);
    let answered = f.opened(&answering.await);
    assert_eq!(answered["body"]["outcome"], "applied", "{answered}");
    let stored: Vec<_> = nodes.into_iter().map(|node| node.join().unwrap()).collect();
    assert_eq!(stored, (2..=21).map(|place| before + place).collect::<Vec<_>>(), "the answer is the first and the nodes keep their order");
    assert_eq!(f.answered("card-1").as_deref(), Some("yes"));
}

// spec: app-serving/actions/an-answer-does-not-wait-for-a-merge-that-is-still-going-on
#[tokio::test]
async fn an_answer_is_stored_while_the_merges_pressed_before_it_wait_for_github() {
    const HEAD: &str = "0123456789abcdef";
    let f = Fixture::new();
    presented_pr(&*f.domain);
    f.seed_second_pr(HEAD);
    f.seed_cards(&["card-1"]);
    for pr in ["pr", "pr-2"] {
        apply_seed_command(&*f.domain, Actor::System, &format!("blocked-{pr}"), Command::ObserveMergeVerdict {
            pr_id: pr.into(), head: HEAD.into(), verdict: MergeVerdict::Blocked { blockers: vec![MergeBlocker::ReviewRequired] } });
    }
    let github = Arc::new(crate::domain_merges::FakeGithub::new());
    f.service.routes.as_ref().unwrap().use_pr_merger(github.clone());
    let mut merging = Vec::new();
    for (id, card) in [("merge-1", "result"), ("merge-2", "result-2")] {
        let (asked, asking) = tokio::sync::oneshot::channel();
        let (release, held) = std::sync::mpsc::channel::<()>();
        *github.on_verdict.lock().unwrap() = Some(Box::new(move || { asked.send(()).unwrap(); let _ = held.recv(); }));
        let merge = ActionId::new(Verb::Merge, card, f.domain.state().revision, Some(format!("01234567-{card}"))).unwrap();
        let mut merge = Box::pin(f.direct(f.press(id, &merge, "squash")));
        tokio::select! {
            bytes = &mut merge => panic!("{id} ended before GitHub answered: {}", f.opened(&bytes)),
            asked = asking => asked.unwrap(),
        }
        merging.push((merge, release));
    }
    let answered = tokio::time::timeout(PATIENCE, f.direct(f.answer("answer", "card-1", "no"))).await;
    let answered = f.opened(&answered.expect("the answer waits for the merges"));
    assert_eq!(answered["body"]["outcome"], "applied", "{answered}");
    assert_eq!(f.answered("card-1").as_deref(), Some("no"));
    assert!(f.domain.state().merge_authorizations.is_empty(), "the merges are still going on");
    for (merge, release) in merging {
        release.send(()).unwrap();
        let merged = f.opened(&merge.await);
        assert_eq!(merged["body"]["outcome"], "applied", "{merged}");
    }
}

// spec: app-serving/actions/two-actions-on-the-same-card-are-done-in-the-order-they-arrived
#[tokio::test]
async fn the_second_action_on_a_card_begins_after_the_first_ends() {
    let mut f = Fixture::asking(&["card-1", "card-2"]);
    let (first, second, other) = (f.answer("first", "card-1", "yes"), f.answer("second", "card-1", "no"), f.answer("other", "card-2", "no"));
    let begun = Arc::new(Mutex::new(Vec::new()));
    let (reached, release) = (Arc::new(tokio::sync::Notify::new()), Arc::new(tokio::sync::Notify::new()));
    f.service.journal.before_write = Some(Arc::new({
        let (begun, reached, release) = (begun.clone(), reached.clone(), release.clone());
        move |stage, id| {
            let (reached, release) = (reached.clone(), release.clone());
            begun.lock().unwrap().push((stage, id.to_owned()));
            let held = stage == ReceiptWrite::ExecutingLocal && id == "first";
            Box::pin(async move { if held { reached.notify_one(); release.notified().await; } })
        }
    }));
    let mut first = std::pin::pin!(f.direct(first));
    tokio::select! { _ = &mut first => panic!("the first action was not held"), _ = reached.notified() => {} }
    let mut second = std::pin::pin!(f.direct(second));
    let done = tokio::select! {
        biased;
        _ = &mut second => panic!("the second action ended before the first"),
        done = f.direct(other) => f.opened(&done),
    };
    assert_eq!(done["body"]["outcome"], "applied", "an action on another card goes on: {done}");
    assert!(begun.lock().unwrap().iter().all(|(_, id)| id != "second"), "{begun:?}");
    release.notify_one();
    assert_eq!(f.opened(&first.await)["body"]["outcome"], "applied");
    assert_eq!(f.opened(&second.await)["body"]["outcome"], "no_longer_available");
    assert_eq!(f.answered("card-1").as_deref(), Some("yes"));
}

// spec: app-serving/actions/taking-an-action-reads-no-action-taken-before
#[tokio::test]
async fn taking_an_action_does_not_walk_the_requests_answered_before() {
    const BEFORE: usize = 20_000;
    let mut f = Fixture::asking(&["card-1"]);
    let generation = f.generation().await;
    f.service.journal.db().unwrap().execute(
        "WITH RECURSIVE old(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM old WHERE n<?1)
         INSERT INTO service_receipts(sender,request_id,digest,state,response,execution_mode)
         SELECT CASE n%2 WHEN 0 THEN 'phone-1' ELSE 'phone-'||n END,'old-'||n,zeroblob(32),
             CASE n%2 WHEN 0 THEN 'retired' ELSE 'completed' END,CASE n%2 WHEN 0 THEN NULL ELSE zeroblob(64) END,'legacy' FROM old",
        params![2 * BEFORE as i64]).unwrap();
    let statements = Arc::new(Mutex::new(Vec::new()));
    f.service.journal.statements = Some(statements.clone());
    let (id, action) = f.operation(generation, 1, "4");
    let taken = f.opened(&f.direct(action).await);
    assert_eq!(taken["body"]["outcome"], "applied", "{taken}");
    let mut statements = std::mem::take(&mut *statements.lock().unwrap());
    assert_eq!(f.receipt(&id).as_deref(), Some("completed"));
    statements.sort();
    let steps: usize = statements.iter().map(|(steps, _)| steps).sum();
    assert!((1..BEFORE).contains(&steps), "SQLite ran {steps} instructions over {BEFORE} requests answered before, most in {:?}", statements.last());
}

// spec: app-serving/actions/a-request-that-finds-no-room-is-told-the-mac-is-busy-and-is-done-once
#[tokio::test]
async fn an_answer_that_finds_no_room_is_told_busy_and_sent_again_is_done_once() {
    let f = Fixture::asking(&["card-1"]);
    let answer = f.answer("answer", "card-1", "yes");
    let before = f.domain.state().revision;
    let room = f.service.journal.receipt_admissions.clone();
    let handled = room.clone().try_acquire_many_owned(MAX_JOURNAL_RECEIPTS as u32).unwrap();
    let refused = f.refused(answer.clone()).await;
    assert_eq!((&refused["status"], &refused["body"]["error"]), (&json!(503), &json!("busy")), "{refused}");
    assert_eq!((f.receipt("answer"), f.domain.state().revision), (None, before), "nothing of it is stored");
    drop(handled);
    for _ in 0..2 {
        let answered = f.opened(&f.direct(answer.clone()).await);
        assert_eq!(answered["body"]["outcome"], "applied", "{answered}");
        assert_eq!(f.domain.state().revision, before + 1, "it is done once");
    }
}

#[tokio::test]
async fn an_answer_already_applied_is_never_told_busy_when_its_receipt_cannot_be_written() {
    let f = Fixture::asking(&["card-1"]);
    let (waits, mut waiting) = tokio::sync::mpsc::unbounded_channel();
    f.domain.store().on_wait(move || { let _ = waits.send(()); });
    let answer = f.answer("answer", "card-1", "yes");
    let before = f.domain.state().revision;
    let being_stored = f.domain.store().lock().unwrap();
    let mut answering = std::pin::pin!(f.direct(answer.clone()));
    tokio::select! {
        _ = &mut answering => panic!("the answer did not wait for the change being stored"),
        _ = waiting.recv() => {}
    }
    let unwritable = ReadOnly::new(f.service.journal.path.clone());
    drop(being_stored);
    let answered = f.opened(&answering.await);
    assert_eq!(answered["body"]["outcome"], "applied", "{answered}");
    assert_ne!(f.receipt("answer").as_deref(), Some("completed"), "its answer was not kept");
    drop(unwritable);
    let again = f.opened(&f.direct(answer).await);
    assert_eq!((&again["status"], &again["body"]["message"]), (&json!(200), &json!("You already answered this.")), "{again}");
    assert_eq!(f.domain.state().revision, before + 1, "it is done once");
}

// spec: app-serving/actions/status-400-is-only-for-a-request-that-is-wrong
#[tokio::test]
async fn only_a_wrong_request_is_answered_400() {
    let f = Fixture::asking(&["card-1"]);
    let wrong = f.sealed("wrong", b"\"not a request\"");
    let full = f.service.journal.receipt_admissions.clone();
    let path = f.service.journal.path.clone();
    let cases: [(&str, Envelope, Box<dyn Fn() -> Box<dyn std::any::Any>>, u16, &str); 3] = [
        ("the content is not a request", wrong, Box::new(|| Box::new(())), 400, "rejected"),
        ("there is no room", f.answer("no-room", "card-1", "yes"),
            Box::new(move || Box::new(full.clone().try_acquire_many_owned(MAX_JOURNAL_RECEIPTS as u32).unwrap())), 503, "busy"),
        ("the list cannot be written", f.answer("unwritable", "card-1", "yes"),
            Box::new(move || Box::new(ReadOnly::new(path.clone()))), 503, "busy"),
    ];
    for (cause, request, during, status, code) in cases {
        let _during = during();
        let refused = f.refused(request).await;
        assert_eq!((&refused["status"], &refused["body"]["error"]), (&json!(status), &json!(code)), "{cause}: {refused}");
    }
    assert_eq!(f.answered("card-1"), None);
}

/// A file nobody can write until dropped.
struct ReadOnly(PathBuf);

impl ReadOnly {
    fn new(path: PathBuf) -> Self {
        Self::mode(&path, 0o400);
        Self(path)
    }

    fn mode(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }
}

impl Drop for ReadOnly {
    /// SQLite gives the files it opens beside a database the permissions the database has then.
    fn drop(&mut self) {
        for beside in ["", "-wal", "-shm"] {
            let path = PathBuf::from(format!("{}{beside}", self.0.display()));
            if path.exists() { Self::mode(&path, 0o600); }
        }
    }
}

impl Fixture {
    async fn refused(&self, envelope: Envelope) -> Value {
        match self.service.handle_direct(envelope).await {
            Err(DirectRefusal::Sealed { bytes, .. }) => self.opened(&bytes),
            Err(other) => panic!("the refusal is not sealed: {other:?}"),
            Ok((bytes, _)) => panic!("the request was taken: {}", self.opened(&bytes)),
        }
    }
}
