//! When a command reads the whole domain again from disk: only when the domain itself may have
//! changed behind the copy in memory.
use super::*;
use crate::testing::{Fixture, agent, envelope, execute, seeded};
use alondra_engine_ports::journal::StoreError;

fn whole_reads(work: impl FnOnce()) -> u64 {
    let before = FULL_LOADS.with(std::cell::Cell::get);
    work();
    FULL_LOADS.with(std::cell::Cell::get) - before
}

fn title(store: &mut DomainStore, id: &str) {
    execute(store, &Actor::Orchestrator { generation: 0 }, id, Command::RetitleTask { task_id: "task-1".into(), title: id.into() });
}

fn open() -> (Fixture, DomainStore) {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    title(&mut store, "first title");
    (fixture, store)
}

type Note = (&'static str, fn(&mut DomainStore));

const NOTES: &[Note] = &[
    ("what a checkout held at the last look", |store| store.save_edit_notice_checkout("s", "/tmp/checkout", "{}", 1).unwrap()),
    ("a notice of specs", |store| assert_eq!(store.claim_edit_notices("task-1", "s", "", &["refunds".into()], 1).unwrap().len(), 1)),
    ("the notices a session forgot", |store| {
        store.claim_edit_notices("task-1", "s", "a", &["refunds".into()], 1).unwrap();
        store.forget_edit_notices("s", "a").unwrap();
    }),
    ("the API failures of a node", |store| {
        store.set_api_failures(&"agent-1".into(), Some(&alondra_daemon_engine_model::Streak { failures: 1, first_at: 1, last_at: 1, card: None })).unwrap();
        store.set_api_failures(&"agent-1".into(), None).unwrap();
    }),
    ("a permission rule", |store| {
        store.record_allowed_rule(&alondra_daemon_engine_model::AllowedRule {
            id: 0, repo: "/work/project".into(), settings: "/work/settings.json".into(), rule: "Read(*)".into(), added_at: 1, task_id: None,
            interaction_id: "permission".into(), machine: "test-machine".into(), state: alondra_daemon_engine_model::RuleState::Active,
        }).unwrap();
        let rule = store.allowed_rules().unwrap()[0].id;
        store.set_allowed_rule_state(rule, alondra_daemon_engine_model::RuleState::Removed).unwrap();
    }),
    ("a queued start", |store| {
        store.enqueue_launch(&"task-1".into(), &serde_json::json!({}), "reopen", 1).unwrap();
        store.dequeue_launch(&"task-1".into()).unwrap();
    }),
    ("why a task was cancelled", |store| store.set_cancel_reason(&"task-1".into(), "No longer needed").unwrap()),
    ("the branch of a pull request", |store| store.record_pr_branch(&"pr-1".into(), "fix-refunds").unwrap()),
    ("the hold of the orchestrator's messages", |store| {
        store.hold_orchestrator_messages(1).unwrap();
        store.release_orchestrator_messages().unwrap();
    }),
    ("the marks of the retention", |store| {
        store.ended_tasks_compacted().unwrap();
        store.rebuilt().unwrap();
    }),
];

// spec: daemon-memory/whole-reads/the-next-command-after-a-note-beside-the-domain-reads-nothing-again [unit]
#[test]
fn a_command_after_a_note_beside_the_domain_reads_nothing_again() {
    for (name, note) in NOTES {
        let (_fixture, mut store) = open();
        let written = store.conn.total_changes();

        note(&mut store);

        assert!(store.conn.total_changes() > written, "{name}: the note is written");
        assert_eq!(whole_reads(|| title(&mut store, "second title")), 0, "{name}");
        let kept = store.load().unwrap();
        assert_eq!(*kept, crate::testing::load(&store.conn).unwrap(), "{name}: memory holds what the disk does");
    }
}

// spec: daemon-memory/whole-reads/the-next-command-after-an-undone-change-reads-nothing-again [unit]
#[test]
fn a_command_after_an_undone_change_reads_nothing_again() {
    let (_fixture, mut store) = open();
    let command = envelope(&mut store, "undone", Command::AskQuestion {
        interaction_id: "undone".into(), scope: Scope::Task { task_id: "task-1".into() }, recipient: Recipient::User, body: "Which way?".into(),
        attachments: vec![], blocking: false,
        options: vec![QuestionOption { id: "a".into(), label: "The first way".into(), description: None }, QuestionOption { id: "b".into(), label: "The second way".into(), description: None }],
        card: CardSpec::derived(CardKind::Decide, "Choose the way"),
    });
    let written = store.conn.total_changes();
    let scope = alondra_store::AuthorityScope::new(epoch_of(&store.conn).unwrap()).unwrap();

    let undone = store.own(scope, |owner| {
        owner.stage_command(&agent(), &command, Attached::None)?;
        Err::<(), _>(StoreError::Storage(anyhow::anyhow!("the rest of the change failed")))
    });

    assert!(undone.is_err());
    assert!(store.conn.total_changes() > written, "the change was written before it was undone");
    assert_eq!(whole_reads(|| title(&mut store, "second title")), 0);
    let kept = store.load().unwrap();
    assert!(!kept.interactions.contains_key(&"undone".into()));
    assert_eq!(*kept, crate::testing::load(&store.conn).unwrap());
}

// spec: daemon-memory/whole-reads/a-domain-changed-on-disk-by-something-else-is-read-again [unit]
#[test]
fn a_domain_changed_behind_the_store_is_read_again_even_after_a_note() {
    let (_fixture, mut store) = open();
    store.conn.execute("UPDATE tasks SET title='Changed behind' WHERE id='task-1'", []).unwrap();
    store.save_edit_notice_checkout("s", "/tmp/checkout", "{}", 1).unwrap();

    let reads = whole_reads(|| assert_eq!(store.load().unwrap().tasks[&"task-1".into()].title, "Changed behind"));

    assert_eq!(reads, 1);
}

// spec: daemon-memory/whole-reads/a-domain-changed-on-disk-by-something-else-is-read-again [unit]
#[test]
fn a_domain_changed_by_another_connection_is_read_again_even_after_a_note() {
    let (fixture, mut store) = open();
    let other = Connection::open(fixture.path()).unwrap();
    other.execute("UPDATE tasks SET title='Changed behind' WHERE id='task-1'", []).unwrap();
    store.save_edit_notice_checkout("s", "/tmp/checkout", "{}", 1).unwrap();

    let reads = whole_reads(|| assert_eq!(store.load().unwrap().tasks[&"task-1".into()].title, "Changed behind"));

    assert_eq!(reads, 1);
}

// spec: daemon-memory/whole-reads/a-domain-changed-on-disk-by-something-else-is-read-again [unit]
#[test]
fn an_attachment_moved_outside_a_command_is_read_again_even_after_a_note() {
    let (_fixture, mut store) = open();
    let attachment = AttachmentRef { id: "report".into(), name: "report.md".into(), content_digest: "a".repeat(64), content_reference: "/tmp/report.md".into(), bytes: 1 };
    execute(&mut store, &agent(), "question", Command::AskQuestion {
        interaction_id: "question".into(), scope: Scope::Task { task_id: "task-1".into() }, recipient: Recipient::User, body: "Which way?".into(),
        attachments: vec![attachment], blocking: false,
        options: vec![QuestionOption { id: "a".into(), label: "The first way".into(), description: None }, QuestionOption { id: "b".into(), label: "The second way".into(), description: None }],
        card: CardSpec::derived(CardKind::Decide, "Choose the way"),
    });
    store.keep_attachment_at("question", "report", "files/report.md").unwrap();
    store.set_launch_refusal(&"task-1".into(), Some(("disk_low", None)), 1).unwrap();

    let reads = whole_reads(|| {
        assert_eq!(store.load().unwrap().interactions[&"question".into()].attachments[0].content_reference, "files/report.md");
    });

    assert_eq!(reads, 1);
}
