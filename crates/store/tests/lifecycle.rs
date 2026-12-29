use alondra_domain::*;
use alondra_foundation::{InteractionId, Revision, TaskId};
use alondra_provider_contract::{Capability, Placement, ProviderBinding};
use alondra_store::*;
use alondra_store::measure;
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use std::collections::{BTreeMap, BTreeSet};
#[path = "../../test_support.rs"]
mod test_support;

struct Fixture {
    connection: Connection,
    directory: test_support::Directory,
}
// Fixture database owner only; application behavior must use actual guarded core commands.
struct FixtureTransaction<'connection> {
    lifecycle: LifecycleTransaction<'connection>,
    connection: &'connection Connection,
}
impl<'connection> std::ops::Deref for FixtureTransaction<'connection> {
    type Target = LifecycleTransaction<'connection>;
    fn deref(&self) -> &Self::Target {
        &self.lifecycle
    }
}
impl std::ops::DerefMut for FixtureTransaction<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.lifecycle
    }
}
impl FixtureTransaction<'_> {
    fn commit(self) -> alondra_store::Result<Committed> {
        self.lifecycle.commit()
    }
    fn settle_card(
        &mut self,
        task: &TaskId,
        card: &InteractionId,
        settlement: CardSettlement,
    ) -> alondra_store::Result<()> {
        let changed = match settlement {
            CardSettlement::Answer(answer) => self.connection.execute("UPDATE interactions SET answer=?3 WHERE task_id=?1 AND id=?2 AND scope_kind='task' AND answer IS NULL AND withdrawn=0",params![task.0,card.0,answer.0])?,
            CardSettlement::Withdraw => self.connection.execute("UPDATE interactions SET withdrawn=1 WHERE task_id=?1 AND id=?2 AND scope_kind='task' AND answer IS NULL AND withdrawn=0",params![task.0,card.0])?,
        };
        if changed != 1 {
            return Err(Error::InvalidCard);
        }
        Ok(())
    }
}
struct CardAnswer(String);
impl CardAnswer {
    fn from_object(
        value: serde_json::Map<String, serde_json::Value>,
    ) -> alondra_store::Result<Self> {
        let encoded = serde_json::to_string(&value)?;
        if encoded.len() > 4096 {
            return Err(Error::InvalidInput);
        }
        Ok(Self(encoded))
    }
}
enum CardSettlement {
    Answer(CardAnswer),
    Withdraw,
}
fn scope() -> AuthorityScope {
    AuthorityScope::new("epoch".into()).unwrap()
}

fn capture_public_context(tx: &mut LifecycleTransaction<'_>, stamp: &ExecutionStamp, cursor: u64, items: &[TaskContextItem]) {
    tx.accept_observation(stamp, cursor, CommandEvidence::new(format!("public item {cursor}").into_bytes()).unwrap()).unwrap();
    tx.put_normalization_checkpoint(stamp, cursor, (cursor > 1).then_some(cursor - 1), format!("checkpoint {cursor}").into_bytes()).unwrap();
    tx.capture_context(stamp, cursor, items).unwrap();
}

#[test]
fn portable_context_and_checkpoint_roll_back_together_and_replay_once() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let stamp = fixture.launch("task").execution().clone();
    let item = TaskContextItem::text("thread/turn/item", ContextSource::Assistant, "The result needed by the next provider").unwrap();
    {
        let mut tx = fixture.transaction();
        capture_public_context(&mut tx, &stamp, 1, std::slice::from_ref(&item));
    }
    {
        let tx = fixture.transaction();
        assert!(tx.context_page(&"task".into(), None, 10).unwrap().entries.is_empty());
        assert!(tx.normalization_checkpoint(&stamp).unwrap().is_none());
    }
    let mut tx = fixture.transaction();
    capture_public_context(&mut tx, &stamp, 1, std::slice::from_ref(&item));
    tx.commit().unwrap();
    let mut tx = fixture.transaction();
    tx.capture_context(&stamp, 1, std::slice::from_ref(&item)).unwrap();
    let page = tx.context_page(&"task".into(), None, 10).unwrap();
    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.entries[0].item, item);
    tx.commit().unwrap();
}

#[test]
fn portable_context_survives_raw_retention_and_pending_transfer_pins() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let stamp = fixture.launch("task").execution().clone();
    let mut tx = fixture.transaction();
    capture_public_context(&mut tx, &stamp, 1, &[TaskContextItem::text("answer", ContextSource::Assistant, "Keep this result").unwrap()]);
    capture_public_context(&mut tx, &stamp, 2, &[]);
    let reference = tx.context_page(&"task".into(), None, 10).unwrap().entries[0].reference.clone();
    tx.pin_context("move-provider", &reference).unwrap();
    tx.commit().unwrap();
    let mut tx = fixture.transaction();
    assert_eq!(tx.retain_evidence(100).unwrap().0.released, 1);
    assert_eq!(tx.retain_context(&"task".into(), reference.sequence + 1, 100).unwrap(), 0);
    assert_eq!(tx.context_page(&"task".into(), None, 10).unwrap().entries[0].item.content, "Keep this result");
    tx.release_context("move-provider", &"task".into()).unwrap();
    assert_eq!(tx.retain_context(&"task".into(), reference.sequence + 1, 100).unwrap(), 1);
    let page = tx.context_page(&"task".into(), None, 10).unwrap();
    assert!(page.entries.is_empty());
    assert_eq!(page.coverage.omitted_items, 1);
    assert!(page.coverage.reason.is_some());
    tx.commit().unwrap();
}

#[test]
fn portable_context_pages_and_references_are_scoped_to_their_task() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    fixture.create("other");
    let stamp = fixture.launch("task").execution().clone();
    let mut tx = fixture.transaction();
    capture_public_context(&mut tx, &stamp, 1, &[
        TaskContextItem::text("one", ContextSource::Assistant, "First").unwrap(),
        TaskContextItem::text("two", ContextSource::Assistant, "Second").unwrap(),
    ]);
    let first = tx.context_page(&"task".into(), None, 1).unwrap();
    assert!(first.next.is_some());
    let reference = &first.entries[0].reference;
    let second = tx.context_page(&"task".into(), Some(reference), 1).unwrap();
    assert_eq!(second.entries[0].item.content, "Second");
    assert!(second.next.is_none());
    assert!(tx.context_page(&"other".into(), None, 1).unwrap().entries.is_empty());
    assert!(matches!(tx.context_page(&"other".into(), Some(reference), 1), Err(Error::InvalidInput)));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
}

#[test]
fn portable_context_rejects_same_task_forged_cursor_identity() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let stamp = fixture.launch("task").execution().clone();
    let mut tx = fixture.transaction();
    capture_public_context(&mut tx, &stamp, 1, &[TaskContextItem::text("item", ContextSource::Assistant, "Public").unwrap()]);
    let mut reference = tx.context_page(&"task".into(), None, 1).unwrap().entries[0].reference.clone();
    reference.cursor += 1;
    assert!(matches!(tx.context_page(&"task".into(), Some(&reference), 1), Err(Error::InvalidInput)));
}

#[test]
fn empty_provider_results_are_bounded_by_item_count_and_metadata() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let stamp = fixture.launch("task").execution().clone();
    let mut tx = fixture.transaction();
    capture_public_context(&mut tx, &stamp, 1, &[]);
    for index in 0..TASK_CONTEXT_ITEMS + 1 {
        tx.capture_context(&stamp, 1, &[TaskContextItem::tool_result(format!("tool-{index}"), "", None, None).unwrap()]).unwrap();
    }
    let (count, charged): (i64,i64) = tx.connection.query_row("SELECT items,bytes FROM task_context_usage WHERE task_id='task'", [], |row| Ok((row.get(0)?,row.get(1)?))).unwrap();
    assert_eq!(count, TASK_CONTEXT_ITEMS as i64);
    assert!(charged > count * 1024);
    assert_eq!(tx.context_page(&"task".into(), None, 1).unwrap().coverage.omitted_items, 1);
    assert_eq!(tx.connection.query_row("SELECT count(*) FROM task_context_items WHERE task_id='task'", [], |row| row.get::<_,i64>(0)).unwrap(), TASK_CONTEXT_ITEMS as i64);
}

#[test]
fn portable_context_excerpts_keep_utf8_boundaries_and_omission_metadata() {
    let text = "é".repeat(CONTEXT_ITEM_BYTES);
    let assistant = TaskContextItem::text("assistant", ContextSource::Assistant, &text).unwrap();
    assert_eq!(assistant.content.len(), CONTEXT_ITEM_BYTES);
    assert_eq!(assistant.omitted_bytes, CONTEXT_ITEM_BYTES as u64);
    let tool = TaskContextItem::tool_result("tool", &text, Some(42), Some("artifact:output".into())).unwrap();
    assert_eq!(tool.content.len(), TOOL_EXCERPT_BYTES);
    assert_eq!(tool.omitted_bytes, (text.len() - TOOL_EXCERPT_BYTES) as u64);
    assert_eq!(tool.exit_code, Some(42));
    assert_eq!(tool.artifact.as_deref(), Some("artifact:output"));
}
fn id(value: &str) -> InputId {
    InputId::new(value).unwrap()
}
fn payload(value: &str) -> InputPayload {
    InputPayload::new(id(value), format!("Full prompt for {value}")).unwrap()
}
fn test_binding() -> ProviderBinding {
    ProviderBinding::new(
        "fixture-binding".into(),
        "fixture-driver".into(),
        "fixture-provider-instance".into(),
        "fixture-config".into(),
        1,
        1,
        BTreeSet::from([Capability::OfferInput]),
        "fixture-credential".into(),
        1,
    )
    .unwrap()
}
fn local(path: &std::path::Path) -> Placement {
    Placement::LocalDirectory(path.to_str().unwrap().to_owned())
}
fn admit(node: &str, instance: &str) -> Event {
    Event::Admit {
        node: node.into(),
        conversation: ConversationId::new(format!("conversation-{node}")).unwrap(),
        instance: InstanceId::new(instance).unwrap(),
        host: HostId::new("host").unwrap(),
    }
}
impl Fixture {
    fn new() -> Self {
        let directory = test_support::Directory::new();
        std::fs::create_dir_all(&*directory).unwrap();
        let mut connection = Connection::open(directory.join("domain.db")).unwrap();
        connection.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        connection
            .execute_batch(include_str!("../../domain-store-schema/schema.sql"))
            .unwrap();
        connection
            .execute_batch(include_str!(
                "../../domain-store-schema/schedule_launch_transition.sql"
            ))
            .unwrap();
        // The daemon currently creates this additive table outside schema.sql (TASK_WORKTREES).
        connection.execute_batch("CREATE TABLE task_worktrees(task_id TEXT PRIMARY KEY CHECK(length(task_id)>0),dir TEXT NOT NULL CHECK(length(dir)>0),at INTEGER NOT NULL);").unwrap();
        connection.execute_batch("INSERT INTO domain_meta VALUES(1,'epoch',0,0); INSERT INTO requests(id,body,closed) VALUES('request','Work',0); INSERT INTO agents(id,name) VALUES('node','Node'),('second','Second');").unwrap();
        let mut tx = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();
        LifecycleTransaction::install(&mut tx).unwrap();
        tx.commit().unwrap();
        Self {
            connection,
            directory,
        }
    }
    fn add_task(&self, task: &str) {
        self.connection.execute("INSERT INTO tasks(id,request_id,title,state,revision,started,review_prs,archived) VALUES(?1,'request',?1,'not_started',0,0,0,0)", params![task]).unwrap();
        self.connection
            .execute(
                "INSERT INTO task_worktrees VALUES(?1,?2,0)",
                params![task, self.directory.join(task).to_str().unwrap()],
            )
            .unwrap();
    }
    fn transaction(&mut self) -> FixtureTransaction<'_> {
        let transaction =
            Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate).unwrap();
        FixtureTransaction {
            lifecycle: LifecycleTransaction::attach(transaction, scope()).unwrap(),
            connection: &self.connection,
        }
    }
    fn create(&mut self, task: &str) {
        self.add_task(task);
        let mut tx = self.transaction();
        tx.create(&task.into(), payload("initial")).unwrap();
        tx.commit().unwrap();
    }
    fn launch(&mut self, task: &str) -> DispatchPermit {
        let path = self.directory.join(task);
        let mut tx = self.transaction();
        tx.apply(&task.into(), 0, "admit", admit("node", "instance"))
            .unwrap();
        tx.stage_launch(&task.into(), &local(&path), &test_binding())
            .unwrap();
        tx.commit().unwrap().permits.pop().unwrap()
    }
    fn runtime(&mut self, task: &str, fact: RuntimeFact) -> Revision {
        let mut tx = self.transaction();
        let aggregate = tx.load(&task.into()).unwrap();
        let revision = aggregate.revision();
        tx.apply(
            &task.into(),
            revision,
            &format!("fact-{revision}"),
            Event::Runtime {
                stamp: aggregate.execution().unwrap().clone(),
                cursor: aggregate.cursor().unwrap() + 1,
                fact,
            },
        )
        .unwrap();
        tx.commit().unwrap();
        revision + 1
    }
    fn card(&self, task: &str, card: &str) {
        self.connection.execute("INSERT INTO interactions(id,scope_kind,task_id,author_kind,recipient_kind,body,blocking,kind,revision,ordering,options,withdrawn,card) VALUES(?1,'task',?2,'system','user','What should happen?',1,'question',0,0,'[{\"id\":\"answer\",\"label\":\"Answer\"}]',0,'{\"kind\":\"provide\",\"need\":\"Your decision\"}')", params![card, task]).unwrap();
    }
    fn count(&self, table: &str) -> i64 {
        assert!(
            [
                "lifecycle_tasks",
                "lifecycle_events",
                "lifecycle_dispatches",
                "lifecycle_current_execution",
                "provider_execution_owners",
                "lifecycle_controls",
                "provider_control_commands",
                "provider_binding_controls",
                "lifecycle_decision_requests"
            ]
            .contains(&table)
        );
        self.connection
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap()
    }
}

fn corrupt_while_guard_removed(connection: &Connection, trigger: &str, mutate: impl FnOnce()) {
    let original: String = connection
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='trigger' AND name=?1",
            [trigger],
            |row| row.get(0),
        )
        .unwrap();
    connection
        .execute_batch(&format!("DROP TRIGGER {trigger}"))
        .unwrap();
    mutate();
    connection.execute_batch(&original).unwrap();
}

#[test]
fn durable_intent_reopens_with_full_prompt_before_any_dispatch() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let permit = fixture.launch("task");
    drop(permit);
    let path = fixture.directory.join("domain.db");
    fixture.connection = Connection::open(path).unwrap();
    fixture
        .connection
        .execute_batch("PRAGMA foreign_keys=ON")
        .unwrap();
    let mut tx = fixture.transaction();
    tx.recover_prepared(&"task".into()).unwrap();
    let permit = tx.commit().unwrap().permits.pop().unwrap();
    assert_eq!(permit.execution().generation(), 1);
    let mut tx = fixture.transaction();
    tx.claim(permit).unwrap();
    let attempt = tx.commit().unwrap().attempts.pop().unwrap();
    assert_eq!(attempt.input().text(), "Full prompt for initial");
    assert_eq!(attempt.kind(), DispatchKind::Launch);
    assert!(attempt.working_directory().unwrap().ends_with("/task"));
    assert_eq!(attempt.scope(), &scope());
}

#[test]
fn committed_claim_without_receipt_stays_uncertain_and_is_never_reissued() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let permit = fixture.launch("task");
    let mut tx = fixture.transaction();
    tx.claim(permit).unwrap();
    let attempt = tx.commit().unwrap().attempts.pop().unwrap();
    drop(attempt); // A crash may happen before or after the external send.
    let mut tx = fixture.transaction();
    tx.recover_prepared(&"task".into()).unwrap();
    let unresolved = tx.unresolved(&"task".into()).unwrap();
    assert_eq!(unresolved.len(), 1);
    assert_eq!(unresolved[0].input, id("initial"));
    assert!(!unresolved[0].uncertain_receipt);
    assert!(tx.commit().unwrap().permits.is_empty());
}

#[test]
fn handed_receipt_does_not_consume_input_and_uncertain_receipt_never_retries() {
    for receipt in [DispatchReceipt::Handed, DispatchReceipt::Uncertain] {
        let mut fixture = Fixture::new();
        fixture.create("task");
        let permit = fixture.launch("task");
        let mut tx = fixture.transaction();
        tx.claim(permit).unwrap();
        let attempt = tx.commit().unwrap().attempts.pop().unwrap();
        let mut tx = fixture.transaction();
        tx.record_receipt(attempt, receipt).unwrap();
        assert_eq!(
            tx.load(&"task".into()).unwrap().pending_inputs(),
            vec![&id("initial")]
        );
        tx.recover_prepared(&"task".into()).unwrap();
        assert_eq!(
            tx.unresolved(&"task".into()).unwrap().len(),
            usize::from(receipt == DispatchReceipt::Uncertain)
        );
        assert!(tx.commit().unwrap().permits.is_empty());
    }
}

#[test]
fn missing_launch_intent_rolls_back_aggregate_journal_and_binding() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let mut tx = fixture.transaction();
    tx.apply(&"task".into(), 0, "admit", admit("node", "instance"))
        .unwrap();
    assert!(matches!(tx.commit(), Err(Error::MissingIntent)));
    assert_eq!(fixture.count("lifecycle_events"), 0);
    assert_eq!(fixture.count("lifecycle_current_execution"), 0);
    assert_eq!(
        fixture
            .transaction()
            .load(&"task".into())
            .unwrap()
            .revision(),
        0
    );
}

#[test]
fn deferred_commit_failure_emits_no_attempt_and_rolls_back_claim() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let permit = fixture.launch("task");
    let raw = fixture
        .connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .unwrap();
    raw.execute(
        "UPDATE tasks SET final_presentation='missing' WHERE id='task'",
        [],
    )
    .unwrap();
    let mut tx = LifecycleTransaction::attach(raw, scope()).unwrap();
    tx.claim(permit).unwrap();
    assert!(matches!(tx.commit(), Err(Error::Database(_))));
    let mut tx = fixture.transaction();
    tx.recover_prepared(&"task".into()).unwrap();
    assert!(tx.unresolved(&"task".into()).unwrap().is_empty());
    assert_eq!(tx.commit().unwrap().permits.len(), 1);
}

#[test]
fn duplicate_command_uses_exact_receipt_identity_and_rejects_conflicting_payload() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    drop(fixture.launch("task"));
    let mut tx = fixture.transaction();
    assert_eq!(
        tx.apply(&"task".into(), 0, "admit", admit("node", "instance"))
            .unwrap(),
        Applied {
            revision: 1,
            replayed: true
        }
    );
    tx.commit().unwrap();
    let mut tx = fixture.transaction();
    assert!(matches!(
        tx.apply(&"task".into(), 1, "admit", admit("node", "instance")),
        Err(Error::CommandConflict)
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let mut tx = fixture.transaction();
    assert!(matches!(
        tx.apply(&"task".into(), 0, "admit", admit("node", "other")),
        Err(Error::CommandConflict)
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    assert_eq!(fixture.count("lifecycle_events"), 1);
    assert_eq!(fixture.count("lifecycle_dispatches"), 1);
}

#[test]
fn revision_fences_stale_permit_but_recovery_preserves_accepted_input() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let stale = fixture.launch("task");
    fixture.runtime("task", RuntimeFact::ResourceAvailable);
    let mut tx = fixture.transaction();
    assert!(matches!(tx.claim(stale), Err(Error::StalePermit)));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let mut tx = fixture.transaction();
    tx.recover_prepared(&"task".into()).unwrap();
    let fresh = tx.commit().unwrap().permits.pop().unwrap();
    assert_eq!(fresh.revision(), 2);
    let mut tx = fixture.transaction();
    tx.claim(fresh).unwrap();
    assert_eq!(tx.commit().unwrap().attempts.len(), 1);
}

#[test]
fn pause_after_claim_in_same_transaction_cannot_issue_attempt() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let permit = fixture.launch("task");
    fixture.card("task", "pause");
    let mut tx = fixture.transaction();
    tx.claim(permit).unwrap();
    tx.apply(
        &"task".into(),
        1,
        "pause",
        Event::Pause {
            card: "pause".into(),
            owner: Owner::User,
        },
    )
    .unwrap();
    assert!(matches!(tx.commit(), Err(Error::StalePermit)));
    assert_eq!(
        fixture
            .transaction()
            .load(&"task".into())
            .unwrap()
            .revision(),
        1
    );
}

#[test]
fn wrong_domain_epoch_refuses_restore_and_old_permit_claim() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let permit = fixture.launch("task");
    fixture
        .connection
        .execute("UPDATE domain_meta SET data_epoch='new-epoch'", [])
        .unwrap();
    let tx = fixture.connection.transaction().unwrap();
    assert!(matches!(
        LifecycleTransaction::attach(tx, scope()),
        Err(Error::WrongScope)
    ));
    let tx = fixture.connection.transaction().unwrap();
    let tx =
        LifecycleTransaction::attach(tx, AuthorityScope::new("new-epoch".into()).unwrap()).unwrap();
    assert!(matches!(tx.load(&"task".into()), Err(Error::WrongScope)));
    drop(tx);
    let tx = fixture.connection.transaction().unwrap();
    let mut tx =
        LifecycleTransaction::attach(tx, AuthorityScope::new("new-epoch".into()).unwrap()).unwrap();
    assert!(matches!(tx.claim(permit), Err(Error::StalePermit)));
}

#[test]
fn required_cards_use_actual_task_ownership_and_actionability_and_rollback_rejection() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    fixture.create("other");
    fixture.card("other", "wrong-owner");
    fixture.card("task", "answered");
    fixture
        .connection
        .execute(
            "UPDATE interactions SET answer='{}' WHERE id='answered'",
            [],
        )
        .unwrap();
    for card in ["missing", "wrong-owner", "answered"] {
        let mut tx = fixture.transaction();
        assert!(matches!(
            tx.apply(&"task".into(), 0, card, Event::Ask { card: card.into() }),
            Err(Error::InvalidCard)
        ));
        assert!(matches!(tx.commit(), Err(Error::Poisoned)));
        assert_eq!(
            fixture.transaction().load(&"task".into()).unwrap().revision(),
            0
        );
    }
    assert_eq!(fixture.count("lifecycle_events"), 0);
    fixture.card("task", "question");
    let mut tx = fixture.transaction();
    tx.apply(
        &"task".into(),
        0,
        "ask",
        Event::Ask {
            card: "question".into(),
        },
    )
    .unwrap();
    tx.commit().unwrap();
    assert!(
        fixture
            .connection
            .execute(
                "UPDATE interactions SET answer='{}' WHERE id='question'",
                []
            )
            .is_err()
    );
    let mut tx = fixture.transaction();
    tx.put_input(&"task".into(), payload("answer")).unwrap();
    tx.apply(
        &"task".into(),
        1,
        "answer",
        Event::Answer {
            card: "question".into(),
            input: id("answer"),
        },
    )
    .unwrap();
    tx.settle_card(
        &"task".into(),
        &"question".into(),
        CardSettlement::Answer(CardAnswer::from_object(serde_json::Map::new()).unwrap()),
    )
    .unwrap();
    tx.commit().unwrap();
}

#[test]
fn duplicate_instance_and_unknown_task_dependency_fail_atomically() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    fixture.create("other");
    drop(fixture.launch("task"));
    let mut tx = fixture.transaction();
    assert!(matches!(
        tx.apply(
            &"other".into(),
            0,
            "admit",
            admit("second-node", "instance")
        ),
        Err(Error::Database(_))
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    assert_eq!(
        fixture.transaction().load(&"other".into()).unwrap().revision(),
        0
    );
    let mut tx = fixture.transaction();
    assert!(matches!(
        tx.apply(
            &"other".into(),
            0,
            "dependency",
            Event::WaitForDependencies {
                dependencies: vec!["missing".into()]
            }
        ),
        Err(Error::Database(_))
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    assert_eq!(
        fixture.transaction().load(&"other".into()).unwrap().revision(),
        0
    );
    assert_eq!(fixture.count("lifecycle_events"), 1);
}

#[test]
fn input_payload_conflict_and_missing_payload_cannot_accept_a_continuation() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    fixture.card("task", "question");
    let mut tx = fixture.transaction();
    assert!(matches!(
        tx.put_input(
            &"task".into(),
            InputPayload::new(id("initial"), "Different bytes").unwrap()
        ),
        Err(Error::InputConflict)
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let mut tx = fixture.transaction();
    tx.apply(
        &"task".into(),
        0,
        "ask",
        Event::Ask {
            card: "question".into(),
        },
    )
    .unwrap();
    tx.commit().unwrap();
    let mut tx = fixture.transaction();
    assert!(matches!(
        tx.apply(
            &"task".into(),
            1,
            "answer",
            Event::Answer {
                card: "question".into(),
                input: id("missing")
            }
        ),
        Err(Error::MissingInput)
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    assert_eq!(
        fixture.transaction().load(&"task".into()).unwrap().revision(),
        1
    );
}

#[test]
fn corrupt_journal_reports_the_stored_revision_event_and_refusal_without_payloads() {
    for (mutation, event, refusal) in [
        ("UPDATE lifecycle_events SET event=(SELECT event FROM lifecycle_events WHERE task_id='task' AND revision=1) WHERE task_id='task' AND revision=2", "Admit", "InvalidState"),
        ("UPDATE lifecycle_events SET event=json_set(event,'$.data.cursor',2,'$.data.fact',json('{\"kind\":\"host_ended\",\"data\":{\"unheard_card\":\"PRIVATE_EVENT_CONTENT\",\"resume\":null}}')) WHERE task_id='task' AND revision=2", "Runtime::HostEnded", "CursorGap"),
    ] {
        let mut fixture = Fixture::new();
        fixture.create("task");
        drop(fixture.launch("task"));
        fixture.runtime("task", RuntimeFact::Notification);
        corrupt_while_guard_removed(&fixture.connection, "lifecycle_event_immutable", || {
            fixture.connection.execute_batch(mutation).unwrap();
        });
        let error = fixture.transaction().load(&"task".into()).unwrap_err();
        let diagnostic = error.to_string();
        for expected in ["task=task", "revision=2", event, refusal] {
            assert!(diagnostic.contains(expected), "missing {expected}: {diagnostic}");
        }
        for private in ["PRIVATE_EVENT_CONTENT", "Full prompt for initial", fixture.directory.to_str().unwrap()] {
            assert!(!diagnostic.contains(private), "{diagnostic}");
            assert!(!format!("{error:?}").contains(private));
        }
        let error = read_journal(&fixture.connection, &scope(), |_| true, |aggregate, _, _| {
            assert_ne!(aggregate.revision(), 1, "a rejected event must not reach the reader");
            Ok::<_, Error>(())
        }).unwrap_err();
        assert_eq!(error.to_string(), diagnostic, "startup and transaction replay agree");
    }
}

#[test]
fn corrupt_journal_reader_failure_does_not_expose_its_error_text() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    drop(fixture.launch("task"));
    let error = read_journal(&fixture.connection, &scope(), |_| true, |aggregate, event, _| {
        assert_eq!(aggregate.revision(), 0, "the reader still receives the preceding aggregate");
        assert!(matches!(event, Event::Admit { .. }));
        Err::<(), Box<dyn std::error::Error>>(std::io::Error::other("PRIVATE_EVENT_CONTENT").into())
    }).unwrap_err();
    assert_eq!(error.to_string(), "CorruptJournal: task=task revision=1 event=Admit check=EventProjection refusal=not-applicable");
    assert!(!format!("{error:?}").contains("PRIVATE_EVENT_CONTENT"));
}

#[test]
fn corrupt_journal_integrity_checks_report_location_without_decoding_private_text() {
    for (mutation, revision, event, check) in [
        ("UPDATE lifecycle_tasks SET revision=3 WHERE task_id='task'", "3", "unavailable", "JournalHead"),
        ("UPDATE lifecycle_events SET revision=4 WHERE task_id='task' AND revision=2", "4", "Runtime::Notification", "RevisionSequence"),
        ("UPDATE lifecycle_events SET event='{}' WHERE task_id='task' AND revision=2", "2", "unavailable", "EventEncoding"),
        ("UPDATE lifecycle_events SET event='{\"kind\":\"PRIVATE_EVENT_CONTENT\"}' WHERE task_id='task' AND revision=2", "2", "unavailable", "EventEncoding"),
        ("UPDATE lifecycle_events SET event=json_set(event,'$.data.stamp.host','PRIVATE_EVENT_CONTENT') WHERE task_id='task' AND revision=2", "2", "Runtime::Notification", "EventDecode"),
        ("INSERT INTO lifecycle_cards VALUES('task','card')", "2", "unavailable", "Cards"),
        ("INSERT INTO lifecycle_dependencies VALUES('task','other')", "2", "unavailable", "Dependencies"),
        ("INSERT INTO lifecycle_delivery VALUES('task','card')", "2", "unavailable", "Delivery"),
        ("DELETE FROM lifecycle_current_execution WHERE task_id='task'", "2", "unavailable", "CurrentExecution"),
    ] {
        let mut fixture = Fixture::new();
        fixture.create("task");
        drop(fixture.launch("task"));
        fixture.runtime("task", RuntimeFact::Notification);
        fixture.add_task("other");
        fixture.card("task", "card");
        corrupt_while_guard_removed(&fixture.connection, "lifecycle_event_immutable", || {
            fixture.connection.execute_batch(mutation).unwrap();
        });
        let error = read_journal(&fixture.connection, &scope(), |_| true, |_, _, _| Ok::<_, Error>(())).unwrap_err();
        let diagnostic = error.to_string();
        for expected in ["task=task", &format!("revision={revision}"), &format!("event={event}"), &format!("check={check}"), "refusal=not-applicable"] {
            assert!(diagnostic.contains(expected), "missing {expected}: {diagnostic}");
        }
        assert!(!diagnostic.contains("PRIVATE_EVENT_CONTENT"), "{diagnostic}");
        assert!(!format!("{error:?}").contains("PRIVATE_EVENT_CONTENT"));
    }
}

#[test]
fn corrupt_journal_cursor_and_execution_projection_fail_closed() {
    for (guard, mutation) in [
        (
            None,
            "UPDATE lifecycle_tasks SET revision=2 WHERE task_id='task'",
        ),
        (
            Some("lifecycle_event_immutable"),
            "UPDATE lifecycle_events SET event=json_set(event,'$.data.instance','forged') WHERE task_id='task'",
        ),
    ] {
        let mut fixture = Fixture::new();
        fixture.create("task");
        drop(fixture.launch("task"));
        if let Some(guard) = guard {
            corrupt_while_guard_removed(&fixture.connection, guard, || {
                fixture.connection.execute_batch(mutation).unwrap();
            });
        } else {
            fixture.connection.execute_batch(mutation).unwrap();
        }
        assert!(matches!(
            fixture.transaction().load(&"task".into()),
            Err(Error::CorruptJournalAt { .. })
        ));
    }
    let mut fixture = Fixture::new();
    fixture.create("task");
    drop(fixture.launch("task"));
    assert!(
        fixture
            .connection
            .execute(
                "UPDATE lifecycle_current_execution SET node_id='second' WHERE task_id='task'",
                []
            )
            .is_err()
    );
}

#[test]
fn launch_requires_exact_owned_worktree_and_no_disabled_fk_connection() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let mut tx = fixture.transaction();
    tx.apply(&"task".into(), 0, "admit", admit("node", "instance"))
        .unwrap();
    assert!(matches!(
        tx.stage_launch(
            &"task".into(),
            &Placement::LocalDirectory("/unowned".into()),
            &test_binding()
        ),
        Err(Error::MissingIntent)
    ));
    drop(tx);
    fixture
        .connection
        .execute_batch("PRAGMA foreign_keys=OFF")
        .unwrap();
    let tx = fixture.connection.transaction().unwrap();
    assert!(matches!(
        LifecycleTransaction::attach(tx, scope()),
        Err(Error::InvalidInput)
    ));
}

#[test]
fn required_delivery_cannot_change_kind_and_replay_checks_semantics() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    drop(fixture.launch("task"));
    fixture.connection.execute("INSERT INTO interactions(id,scope_kind,task_id,author_kind,recipient_kind,body,blocking,kind,revision,ordering,is_final,withdrawn,card) VALUES('delivery','task','task','system','user','Result',0,'delivery',0,0,0,0,'{\"kind\":\"provide\",\"need\":\"Review\"}')", []).unwrap();
    let mut tx = fixture.transaction();
    tx.apply(
        &"task".into(),
        1,
        "present",
        Event::Present {
            delivery: "delivery".into(),
        },
    )
    .unwrap();
    tx.commit().unwrap();
    let mutation =
        "UPDATE interactions SET kind='question',options='[]',is_final=NULL WHERE id='delivery'";
    assert!(fixture.connection.execute(mutation, []).is_err());
    corrupt_while_guard_removed(
        &fixture.connection,
        "lifecycle_required_delivery_retained",
        || {
            fixture.connection.execute(mutation, []).unwrap();
        },
    );
    assert!(matches!(
        fixture.transaction().load(&"task".into()),
        Err(Error::InvalidCard)
    ));
}

#[test]
fn proven_preoffer_rejection_preserves_original_input_and_requires_explicit_recovery() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let permit = fixture.launch("task");
    let mut tx = fixture.transaction();
    tx.claim(permit).unwrap();
    let attempt = tx.commit().unwrap().attempts.pop().unwrap();
    let mut tx = fixture.transaction();
    tx.record_receipt(attempt, DispatchReceipt::Rejected)
        .unwrap();
    tx.commit().unwrap();
    let mut tx = fixture.transaction();
    let aggregate = tx.load(&"task".into()).unwrap();
    assert_eq!(aggregate.pending_inputs(), vec![&id("initial")]);
    assert_eq!(aggregate.resource(), Some(ResourceEvidence::Reserved));
    tx.recover_prepared(&"task".into()).unwrap();
    assert!(tx.commit().unwrap().permits.is_empty());
    // This slice deliberately exposes no unsafe new-generation retry for that input.
}

#[test]
fn generation_replacement_rejects_old_permit_and_preserves_new_input() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let old = fixture.launch("task");
    fixture.runtime("task", RuntimeFact::ResourceAvailable);
    fixture.runtime(
        "task",
        RuntimeFact::TurnStarted {
            turn: TurnId::new("turn").unwrap(),
            trigger: Trigger::Input(id("initial")),
        },
    );
    fixture.card("task", "recovery");
    fixture.runtime(
        "task",
        RuntimeFact::ResourceReleased {
            problem_card: "recovery".into(),
        },
    );
    let path = fixture.directory.join("task");
    let mut tx = fixture.transaction();
    tx.put_input(&"task".into(), payload("continuation"))
        .unwrap();
    tx.apply(
        &"task".into(),
        4,
        "retire",
        Event::RetireReleasedExecution {
            problem_card: "recovery".into(),
            input: id("continuation"),
        },
    )
    .unwrap();
    tx.settle_card(&"task".into(), &"recovery".into(), CardSettlement::Withdraw)
        .unwrap();
    tx.apply(
        &"task".into(),
        5,
        "replacement",
        admit("node", "replacement-instance"),
    )
    .unwrap();
    tx.stage_launch(&"task".into(), &local(&path), &test_binding())
        .unwrap();
    let fresh = tx.commit().unwrap().permits.pop().unwrap();
    assert_eq!(fresh.execution().generation(), 2);
    let mut tx = fixture.transaction();
    assert!(matches!(tx.claim(old), Err(Error::StalePermit)));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let mut tx = fixture.transaction();
    tx.claim(fresh).unwrap();
    let attempt = tx.commit().unwrap().attempts.pop().unwrap();
    assert_eq!(attempt.input().id(), &id("continuation"));
}

#[test]
fn answering_a_required_card_requires_its_settlement_in_the_same_commit() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    fixture.card("task", "question");
    let mut tx = fixture.transaction();
    tx.apply(
        &"task".into(),
        0,
        "ask",
        Event::Ask {
            card: "question".into(),
        },
    )
    .unwrap();
    tx.commit().unwrap();
    let mut tx = fixture.transaction();
    tx.put_input(&"task".into(), payload("answer")).unwrap();
    tx.apply(
        &"task".into(),
        1,
        "answer",
        Event::Answer {
            card: "question".into(),
            input: id("answer"),
        },
    )
    .unwrap();
    assert!(matches!(tx.commit(), Err(Error::InvalidCard)));
    assert_eq!(
        fixture
            .transaction()
            .load(&"task".into())
            .unwrap()
            .cards()
            .len(),
        1
    );
}

#[test]
fn uncertain_dispatch_prevents_retiring_a_binding_even_after_exit_observation() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let permit = fixture.launch("task");
    let mut tx = fixture.transaction();
    tx.claim(permit).unwrap();
    drop(tx.commit().unwrap().attempts.pop().unwrap());
    fixture.runtime("task", RuntimeFact::ResourceAvailable);
    fixture.runtime(
        "task",
        RuntimeFact::TurnStarted {
            turn: TurnId::new("turn").unwrap(),
            trigger: Trigger::Input(id("initial")),
        },
    );
    fixture.card("task", "recovery");
    fixture.runtime(
        "task",
        RuntimeFact::ResourceReleased {
            problem_card: "recovery".into(),
        },
    );
    let mut tx = fixture.transaction();
    tx.put_input(&"task".into(), payload("continuation"))
        .unwrap();
    assert!(matches!(
        tx.apply(
            &"task".into(),
            4,
            "retire",
            Event::RetireReleasedExecution {
                problem_card: "recovery".into(),
                input: id("continuation")
            }
        ),
        Err(Error::UnresolvedDispatch)
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    assert_eq!(
        fixture
            .transaction()
            .load(&"task".into())
            .unwrap()
            .execution()
            .unwrap()
            .generation(),
        1
    );
}

#[test]
fn free_text_question_with_no_buttons_is_still_actionable() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    fixture.card("task", "question");
    fixture
        .connection
        .execute(
            "UPDATE interactions SET options='[]' WHERE id='question'",
            [],
        )
        .unwrap();
    let mut tx = fixture.transaction();
    tx.apply(
        &"task".into(),
        0,
        "ask",
        Event::Ask {
            card: "question".into(),
        },
    )
    .unwrap();
    tx.commit().unwrap();
    assert_eq!(
        fixture
            .transaction()
            .load(&"task".into())
            .unwrap()
            .cards()
            .len(),
        1
    );
    assert!(
        fixture
            .connection
            .execute(
                "UPDATE interactions SET card='{\"kind\":\"provide\"}' WHERE id='question'",
                []
            )
            .is_err()
    );
    assert!(
        fixture
            .connection
            .execute(
                "UPDATE interactions SET options='{}' WHERE id='question'",
                []
            )
            .is_err()
    );
}

#[test]
fn replay_preserves_own_background_work_while_permission_waits_without_a_slot() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    drop(fixture.launch("task"));
    fixture.runtime("task", RuntimeFact::ResourceAvailable);
    fixture.runtime(
        "task",
        RuntimeFact::TurnStarted {
            turn: TurnId::new("turn").unwrap(),
            trigger: Trigger::Input(id("initial")),
        },
    );
    fixture.runtime(
        "task",
        RuntimeFact::WorkStarted {
            turn: TurnId::new("turn").unwrap(),
            work: WorkId::new("child").unwrap(),
        },
    );
    fixture.card("task", "permission");
    fixture.runtime(
        "task",
        RuntimeFact::Ask {
            card: "permission".into(),
            callback: CallbackId::new("callback").unwrap(),
            reason: WaitReason::Permission,
        },
    );
    fixture.runtime(
        "task",
        RuntimeFact::TurnEnded {
            turn: TurnId::new("turn").unwrap(),
            unheard_card: "not-created".into(),
            wake: None,
            awaits: None,
            stalled: false,
        },
    );
    let tx = fixture.transaction();
    let aggregate = tx.load(&"task".into()).unwrap();
    assert!(aggregate.holds_slot(), "work of its own keeps its process and its memory");
    assert_eq!(aggregate.activity(), ActivityView::OwnWork);
    assert_eq!(
        aggregate.cards(),
        vec![(&"permission".into(), WaitReason::Permission)]
    );
}

#[test]
fn accepted_replies_offer_in_inbox_order_even_if_intents_are_staged_backwards() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    drop(fixture.launch("task"));
    fixture.runtime("task", RuntimeFact::ResourceAvailable);
    fixture.runtime(
        "task",
        RuntimeFact::TurnStarted {
            turn: TurnId::new("turn").unwrap(),
            trigger: Trigger::Input(id("initial")),
        },
    );
    fixture.card("task", "question-first");
    fixture.card("task", "question-second");
    let mut tx = fixture.transaction();
    let task = TaskId::from("task");
    tx.apply(
        &task,
        3,
        "ask-first",
        Event::Ask {
            card: "question-first".into(),
        },
    )
    .unwrap();
    tx.apply(
        &task,
        4,
        "ask-second",
        Event::Ask {
            card: "question-second".into(),
        },
    )
    .unwrap();
    for (revision, card, input) in [
        (5, "question-first", "reply-first"),
        (6, "question-second", "reply-second"),
    ] {
        tx.put_input(&task, payload(input)).unwrap();
        tx.apply(
            &task,
            revision,
            input,
            Event::Answer {
                card: card.into(),
                input: id(input),
            },
        )
        .unwrap();
        tx.settle_card(
            &task,
            &card.into(),
            CardSettlement::Answer(CardAnswer::from_object(serde_json::Map::new()).unwrap()),
        )
        .unwrap();
    }
    tx.stage_input(&task, &id("reply-second")).unwrap();
    tx.stage_input(&task, &id("reply-first")).unwrap();
    let mut committed = tx.commit().unwrap();
    assert_eq!(
        committed.permits.len(),
        1,
        "later reply must have no independently usable permit"
    );
    let first = committed.permits.pop().unwrap();
    assert_eq!(first.input(), &id("reply-first"));
    let mut tx = fixture.transaction();
    tx.claim(first).unwrap();
    let first = tx.commit().unwrap().attempts.pop().unwrap();
    assert_eq!(first.input().text(), "Full prompt for reply-first");
    assert_eq!(first.kind(), DispatchKind::Input);
    assert_eq!(first.working_directory(), None);
    let mut tx = fixture.transaction();
    tx.recover_prepared(&task).unwrap();
    assert!(
        tx.commit().unwrap().permits.is_empty(),
        "no second claim before first is proven handed/consumed"
    );
    let mut tx = fixture.transaction();
    tx.record_receipt(first, DispatchReceipt::Handed).unwrap();
    let second = tx.commit().unwrap().permits.pop().unwrap();
    assert_eq!(second.input(), &id("reply-second"));
    let mut tx = fixture.transaction();
    tx.claim(second).unwrap();
    let second = tx.commit().unwrap().attempts.pop().unwrap();
    assert_eq!(second.input().text(), "Full prompt for reply-second");
}

#[test]
fn same_business_input_id_on_two_tasks_cannot_cross_bind_dispatch_payloads() {
    let mut fixture = Fixture::new();
    fixture.add_task("first-task");
    fixture.add_task("second-task");
    let first_path = fixture.directory.join("first-task");
    let second_path = fixture.directory.join("second-task");
    let mut tx = fixture.transaction();
    for (task, node, instance, text, path) in [
        (
            "first-task",
            "node",
            "first-instance",
            "First task prompt",
            first_path.as_path(),
        ),
        (
            "second-task",
            "second",
            "second-instance",
            "Second task prompt",
            second_path.as_path(),
        ),
    ] {
        tx.create(
            &task.into(),
            InputPayload::new(id("shared-business-id"), text).unwrap(),
        )
        .unwrap();
        tx.apply(&task.into(), 0, "admit", admit(node, instance))
            .unwrap();
        tx.stage_launch(&task.into(), &local(path), &test_binding())
            .unwrap();
    }
    let permits = tx.commit().unwrap().permits;
    assert_eq!(permits.len(), 2);
    for permit in permits {
        let task = permit.execution().task().clone();
        let mut tx = fixture.transaction();
        tx.claim(permit).unwrap();
        let attempt = tx.commit().unwrap().attempts.pop().unwrap();
        assert_eq!(attempt.execution().task(), &task);
        assert_eq!(attempt.input().id(), &id("shared-business-id"));
        assert_eq!(
            attempt.input().text(),
            if task.0 == "first-task" {
                "First task prompt"
            } else {
                "Second task prompt"
            }
        );
    }
}

fn rust_whitespace() -> String {
    (0..=u32::from(char::MAX))
        .filter_map(char::from_u32)
        .filter(|character| character.is_whitespace())
        .collect()
}

fn unusable_needs() -> Vec<String> {
    vec![
        "\n".into(),
        "\u{a0}".into(),
        "\u{2003}".into(),
        rust_whitespace(),
        "Do\nthis".into(),
        "x".repeat(91),
        "Do\0this".into(),
    ]
}
fn change_need(fixture: &Fixture, need: &str) -> rusqlite::Result<usize> {
    fixture.connection.execute(
        "UPDATE interactions SET card=json_set(card,'$.need',?1) WHERE id='question'",
        params![need],
    )
}
fn require_question(fixture: &mut Fixture) {
    let mut tx = fixture.transaction();
    tx.apply(
        &"task".into(),
        0,
        "ask",
        Event::Ask {
            card: "question".into(),
        },
    )
    .unwrap();
    tx.commit().unwrap();
}

#[test]
fn unusable_need_cannot_satisfy_a_required_card() {
    for need in unusable_needs() {
        let mut fixture = Fixture::new();
        fixture.create("task");
        fixture.card("task", "question");
        change_need(&fixture, &need).unwrap();
        let mut tx = fixture.transaction();
        assert!(
            matches!(
                tx.apply(
                    &"task".into(),
                    0,
                    "ask",
                    Event::Ask {
                        card: "question".into(),
                    },
                ),
                Err(Error::InvalidCard)
            ),
            "unusable need must not stop an open task: {need:?}"
        );
    }
}

#[test]
fn required_card_need_cannot_be_updated_to_unusable_text() {
    for need in unusable_needs() {
        let mut fixture = Fixture::new();
        fixture.create("task");
        fixture.card("task", "question");
        require_question(&mut fixture);
        assert!(
            change_need(&fixture, &need).is_err(),
            "required card mutation must preserve a usable need: {need:?}"
        );
    }
}

#[test]
fn required_card_metadata_updates_preserve_the_orchestrators_ownership() {
    for owner in [Owner::User, Owner::Orchestrator] {
        for upgrade in [false, true] {
            let mut fixture = Fixture::new();
            fixture.create("task");
            fixture.launch("task");
            fixture.card("task", "required");
            let (recipient, other) = if owner == Owner::Orchestrator { ("orchestrator", "user") } else { ("user", "orchestrator") };
            fixture.connection.execute("UPDATE interactions SET recipient_kind=?1 WHERE id='required'", [recipient]).unwrap();
            let mut tx = fixture.transaction();
            tx.apply(&"task".into(), 1, "pause", Event::Pause { card: "required".into(), owner }).unwrap();
            tx.commit().unwrap();
            let journal = |connection: &Connection| connection.prepare("SELECT json_array(revision,command_id,event) FROM lifecycle_events WHERE task_id='task' ORDER BY revision").unwrap()
                .query_map([], |row| row.get::<_, String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
            let before = journal(&fixture.connection);
            if upgrade {
                fixture.connection.execute_batch("DROP TRIGGER lifecycle_required_card_stays_actionable").unwrap();
                fixture.connection.execute_batch(include_str!("../src/cards_before_orchestrator.sql")).unwrap();
                if owner == Owner::Orchestrator {
                    assert!(fixture.connection.execute("UPDATE interactions SET body=body WHERE id='required'", []).is_err(), "the old guard rejects even an unchanged orchestrator card");
                }
                let mut tx = fixture.connection.transaction().unwrap();
                LifecycleTransaction::upgrade(&mut tx).unwrap();
                tx.commit().unwrap();
                let schema: String = fixture.connection.query_row("SELECT sql FROM sqlite_master WHERE name='lifecycle_required_card_stays_actionable'", [], |row| row.get(0)).unwrap();
                let mut tx = fixture.connection.transaction().unwrap();
                LifecycleTransaction::upgrade(&mut tx).unwrap();
                tx.commit().unwrap();
                assert_eq!(fixture.connection.query_row("SELECT sql FROM sqlite_master WHERE name='lifecycle_required_card_stays_actionable'", [], |row| row.get::<_, String>(0)).unwrap(), schema);
            }
            assert_eq!(fixture.connection.execute("UPDATE interactions SET body='Updated case details',revision=revision+1 WHERE id='required'", []).unwrap(), 1);
            assert_eq!(fixture.transaction().load(&"task".into()).unwrap().card_owner(&"required".into()), Some(owner));
            assert!(fixture.connection.execute("UPDATE interactions SET recipient_kind=?1 WHERE id='required'", [other]).is_err());
            assert!(fixture.connection.execute("UPDATE interactions SET answer='{}' WHERE id='required'", []).is_err());
            assert!(fixture.connection.execute("UPDATE interactions SET withdrawn=1 WHERE id='required'", []).is_err());
            assert_eq!(journal(&fixture.connection), before, "upgrading and updating metadata retain every journal byte");
        }
    }
}

#[test]
fn restore_rechecks_required_card_need_after_guard_corruption() {
    for need in unusable_needs() {
        let mut fixture = Fixture::new();
        fixture.create("task");
        fixture.card("task", "question");
        require_question(&mut fixture);
        corrupt_while_guard_removed(
            &fixture.connection,
            "lifecycle_required_card_stays_actionable",
            || {
                change_need(&fixture, &need).unwrap();
            },
        );
        assert!(
            matches!(
                fixture.transaction().load(&"task".into()),
                Err(Error::InvalidCard)
            ),
            "restore must reject an unusable required need: {need:?}"
        );
    }
}

#[test]
fn trimmed_card_need_accepts_unicode_borders_line_endings_and_ninety_characters() {
    for need in [
        "\nDo this\n".into(),
        "\u{a0}\u{2003}Do this\u{2003}\u{a0}".into(),
        format!("\n\u{a0}{}\u{a0}\n", "x".repeat(90)),
        format!(
            "{}{}{}",
            rust_whitespace(),
            "x".repeat(90),
            rust_whitespace()
        ),
    ] {
        let mut fixture = Fixture::new();
        fixture.create("task");
        fixture.card("task", "question");
        change_need(&fixture, &need).unwrap();
        require_question(&mut fixture);
        assert_eq!(
            fixture
                .transaction()
                .load(&"task".into())
                .unwrap()
                .cards()
                .len(),
            1
        );
        assert_eq!(change_need(&fixture, &need).unwrap(), 1);
    }
}

#[test]
fn invalid_persisted_identity_preserves_the_domain_error_category() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    fixture.connection.execute(
        "INSERT INTO lifecycle_inputs(task_id,input_id,body) VALUES('task','  ','Retained corrupt input')", [],
    ).unwrap();
    fixture
        .connection
        .execute(
            "UPDATE lifecycle_tasks SET initial_input='  ' WHERE task_id='task'",
            [],
        )
        .unwrap();
    assert!(matches!(
        fixture.transaction().load(&"task".into()),
        Err(Error::Domain(Refusal::EmptyIdentity))
    ));
}

#[test]
fn caught_conflicting_binding_cannot_commit_orphan_identity_or_conversation() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    drop(fixture.launch("task"));
    let alternate = ProviderBinding::new(
        "alternate-binding".into(),
        "alternate-driver".into(),
        "alternate-instance".into(),
        "alternate-config".into(),
        1,
        1,
        BTreeSet::from([Capability::OfferInput]),
        "alternate-credential".into(),
        1,
    )
    .unwrap();
    let mut tx = fixture.transaction();
    assert!(matches!(
        tx.bind_provider(&"task".into(), &alternate),
        Err(Error::BindingConflict)
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let database = fixture.directory.join("domain.db");
    drop(fixture.connection);
    let reopened = Connection::open(database).unwrap();
    for table in [
        "provider_bindings",
        "provider_active_bindings",
        "provider_conversations",
    ] {
        let count: i64 = reopened
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(
            count, 1,
            "caught conflict cannot leave an orphan row in {table}"
        );
    }
    let binding: String = reopened
        .query_row(
            "SELECT binding_id FROM lifecycle_execution_bindings WHERE task_id='task'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(binding, test_binding().id());
    let body: String = reopened
        .query_row(
            "SELECT body FROM lifecycle_inputs WHERE task_id='task' AND input_id='initial'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(body, payload("initial").text());
}

#[test]
fn caught_observation_head_failure_does_not_commit_receipt_without_cursor() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    drop(fixture.launch("task"));
    fixture.connection.execute_batch("CREATE TRIGGER fail_observation_head BEFORE INSERT ON provider_observation_heads BEGIN SELECT RAISE(ABORT, 'fixture head write rejected'); END;").unwrap();
    let mut tx = fixture.transaction();
    let stamp = tx
        .load(&"task".into())
        .unwrap()
        .execution()
        .unwrap()
        .clone();
    let error = tx
        .accept_observation(
            &stamp,
            1,
            CommandEvidence::new(b"actual technical evidence".to_vec()).unwrap(),
        )
        .unwrap_err();
    assert!(
        matches!(&error, Error::Database(rusqlite::Error::SqliteFailure(_, Some(message))) if message == "fixture head write rejected")
    );
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let database = fixture.directory.join("domain.db");
    drop(fixture.connection);
    let reopened = Connection::open(database).unwrap();
    let receipts: i64 = reopened
        .query_row("SELECT count(*) FROM provider_observations", [], |row| {
            row.get(0)
        })
        .unwrap();
    let heads: i64 = reopened
        .query_row(
            "SELECT count(*) FROM provider_observation_heads",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        receipts, 0,
        "failed cursor write must roll back its receipt even when the caller catches the error"
    );
    assert_eq!(heads, 0);
    let revision: i64 = reopened
        .query_row(
            "SELECT revision FROM lifecycle_tasks WHERE task_id='task'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(revision, 1);
}

#[test]
fn owner_grants_are_postcommit_strict_cas_and_old_grants_never_reconnect() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let permit = fixture.launch("task");
    let stamp = permit.execution().clone();
    let mut tx = fixture.transaction();
    tx.reserve_owner(&stamp, 0).unwrap();
    assert!(matches!(
        tx.reserve_owner(&stamp, 0),
        Err(Error::StaleOwner)
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    assert_eq!(fixture.count("provider_execution_owners"), 0);
    let mut tx = fixture.transaction();
    tx.reserve_owner(&stamp, 0).unwrap();
    let first = tx.commit().unwrap().owners.pop().unwrap();
    assert_eq!(first.generation(), 1);
    assert_eq!(first.execution(), &stamp);
    assert_eq!(first.binding(), &test_binding());
    let mut tx = fixture.transaction();
    tx.fence_owner(&first).unwrap();
    assert!(matches!(
        tx.reserve_owner(&stamp, 0),
        Err(Error::StaleOwner)
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let mut tx = fixture.transaction();
    tx.fence_owner(&first).unwrap();
    tx.reserve_owner(&stamp, 1).unwrap();
    let second = tx.commit().unwrap().owners.pop().unwrap();
    assert_eq!(second.generation(), 2);
    let tx = fixture.transaction();
    assert!(matches!(tx.fence_owner(&first), Err(Error::StaleOwner)));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let tx = fixture.transaction();
    tx.fence_owner(&second).unwrap();
    tx.commit().unwrap();
}

#[test]
fn ownership_after_revocation_allows_control_but_never_new_work() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let permit = fixture.launch("task");
    let stamp = permit.execution().clone();
    let mut tx = fixture.transaction();
    tx.reserve_owner(&stamp, 0).unwrap();
    tx.revoke_provider(&test_binding()).unwrap();
    let mut committed = tx.commit().unwrap();
    let grant = committed.owners.pop().unwrap();
    assert_eq!(
        grant.generation(),
        1,
        "control authority remains available for observation and drain"
    );
    assert!(committed.permits.is_empty());
    let mut tx = fixture.transaction();
    tx.fence_owner(&grant).unwrap();
    assert!(matches!(tx.claim(permit), Err(Error::BindingRevoked)));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let pending = fixture
        .transaction()
        .load(&"task".into())
        .unwrap()
        .pending_inputs()
        .len();
    assert_eq!(
        pending, 1,
        "revocation cannot invent consumption of the original input"
    );
}

#[test]
fn failed_actual_sql_commit_rolls_back_owner_without_emitting_grant() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let stamp = fixture.launch("task").execution().clone();
    let raw = fixture
        .connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .unwrap();
    raw.execute(
        "UPDATE tasks SET final_presentation='missing' WHERE id='task'",
        [],
    )
    .unwrap();
    let mut tx = LifecycleTransaction::attach(raw, scope()).unwrap();
    tx.reserve_owner(&stamp, 0).unwrap();
    assert!(matches!(tx.commit(), Err(Error::Database(_))));
    let count: i64 = fixture
        .connection
        .query_row(
            "SELECT count(*) FROM provider_execution_owners",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
    let mut tx = fixture.transaction();
    tx.reserve_owner(&stamp, 0).unwrap();
    assert_eq!(tx.commit().unwrap().owners.pop().unwrap().generation(), 1);
}

#[test]
fn missing_execution_binding_after_reopen_never_selects_another_provider() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let stamp = fixture.launch("task").execution().clone();
    corrupt_while_guard_removed(&fixture.connection, "execution_binding_retained", || {
        fixture
            .connection
            .execute(
                "DELETE FROM lifecycle_execution_bindings WHERE task_id='task'",
                [],
            )
            .unwrap();
    });
    let database = fixture.directory.join("domain.db");
    drop(fixture.connection);
    let mut reopened = Connection::open(database).unwrap();
    reopened.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    let tx = LifecycleTransaction::attach(reopened.transaction().unwrap(), scope()).unwrap();
    assert!(matches!(
        tx.execution_binding(&stamp),
        Err(Error::MissingBinding)
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let mut tx = LifecycleTransaction::attach(reopened.transaction().unwrap(), scope()).unwrap();
    assert!(matches!(
        tx.reserve_owner(&stamp, 0),
        Err(Error::MissingBinding)
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let retained: i64 = reopened
        .query_row("SELECT count(*) FROM provider_bindings", [], |row| {
            row.get(0)
        })
        .unwrap();
    let inputs: i64 = reopened
        .query_row(
            "SELECT count(*) FROM lifecycle_inputs WHERE task_id='task'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let owners: i64 = reopened
        .query_row(
            "SELECT count(*) FROM provider_execution_owners",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(retained, 1);
    assert_eq!(inputs, 1);
    assert_eq!(owners, 0);
}

#[test]
fn normalization_checkpoint_cursor_identity_capacity_and_digest_fail_closed() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let stamp = fixture.launch("task").execution().clone();
    let mut tx = fixture.transaction();
    assert!(tx.normalization_checkpoint(&stamp).unwrap().is_none());
    assert!(matches!(
        tx.put_normalization_checkpoint(&stamp, 1, None, b"no raw evidence".to_vec()),
        Err(Error::CheckpointConflict)
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let mut tx = fixture.transaction();
    tx.accept_observation(
        &stamp,
        1,
        CommandEvidence::new(b"native evidence one".to_vec()).unwrap(),
    )
    .unwrap();
    tx.put_normalization_checkpoint(&stamp, 1, None, b"causal pending input map".to_vec())
        .unwrap();
    tx.commit().unwrap();
    let mut tx = fixture.transaction();
    tx.put_normalization_checkpoint(&stamp, 1, None, b"causal pending input map".to_vec())
        .unwrap();
    tx.commit().unwrap();
    let mut tx = fixture.transaction();
    assert!(matches!(
        tx.put_normalization_checkpoint(&stamp, 1, Some(1), b"different snapshot".to_vec()),
        Err(Error::CheckpointConflict)
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let mut tx = fixture.transaction();
    assert!(matches!(
        tx.put_normalization_checkpoint(&stamp, 0, Some(1), b"old cursor".to_vec()),
        Err(Error::MetadataCapacity)
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let mut tx = fixture.transaction();
    assert!(matches!(
        tx.put_normalization_checkpoint(&stamp, 2, Some(1), vec![0; 65537]),
        Err(Error::MetadataCapacity)
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let database = fixture.directory.join("domain.db");
    drop(fixture.connection);
    let mut reopened = Connection::open(database).unwrap();
    reopened.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    let tx = LifecycleTransaction::attach(reopened.transaction().unwrap(), scope()).unwrap();
    let snapshot = tx.normalization_checkpoint(&stamp).unwrap().unwrap();
    assert_eq!(snapshot.cursor(), 1);
    assert_eq!(snapshot.bytes(), b"causal pending input map");
    tx.commit().unwrap();
    corrupt_while_guard_removed(&reopened, "normalization_checkpoint_monotonic", || {
        reopened
            .execute(
                "UPDATE provider_normalization_checkpoints SET digest=zeroblob(32)",
                [],
            )
            .unwrap();
    });
    let tx = LifecycleTransaction::attach(reopened.transaction().unwrap(), scope()).unwrap();
    assert!(matches!(
        tx.normalization_checkpoint(&stamp),
        Err(Error::CorruptJournal)
    ));
}

#[test]
fn caught_checkpoint_cas_rejection_cannot_change_durable_snapshot() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let stamp = fixture.launch("task").execution().clone();
    let mut tx = fixture.transaction();
    tx.accept_observation(
        &stamp,
        1,
        CommandEvidence::new(b"evidence one".to_vec()).unwrap(),
    )
    .unwrap();
    tx.put_normalization_checkpoint(&stamp, 1, None, b"snapshot one".to_vec())
        .unwrap();
    tx.accept_observation(
        &stamp,
        2,
        CommandEvidence::new(b"evidence two".to_vec()).unwrap(),
    )
    .unwrap();
    tx.put_normalization_checkpoint(&stamp, 2, Some(1), b"snapshot two".to_vec())
        .unwrap();
    tx.commit().unwrap();
    let mut tx = fixture.transaction();
    tx.accept_observation(
        &stamp,
        3,
        CommandEvidence::new(b"valid new raw head".to_vec()).unwrap(),
    )
    .unwrap();
    tx.commit().unwrap();
    let mut tx = fixture.transaction();
    assert!(matches!(
        tx.put_normalization_checkpoint(&stamp, 3, Some(1), b"stale writer".to_vec()),
        Err(Error::CheckpointConflict)
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let database = fixture.directory.join("domain.db");
    drop(fixture.connection);
    let mut reopened = Connection::open(database).unwrap();
    reopened.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    let tx = LifecycleTransaction::attach(reopened.transaction().unwrap(), scope()).unwrap();
    let snapshot = tx.normalization_checkpoint(&stamp).unwrap().unwrap();
    assert_eq!(snapshot.cursor(), 2);
    assert_eq!(snapshot.bytes(), b"snapshot two");
}

#[test]
fn historical_input_bindings_remain_immutable_and_do_not_limit_scoped_state_loading() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let stamp = fixture.launch("task").execution().clone();
    let mut tx = fixture.transaction();
    tx.put_adapter_conversation(
        &stamp,
        AdapterInputMetadata::new(b"native session reference".to_vec()).unwrap(),
    )
    .unwrap();
    tx.put_adapter_input(
        &stamp,
        &id("initial"),
        AdapterInputMetadata::new(b"immutable initial native key".to_vec()).unwrap(),
    )
    .unwrap();
    tx.reserve_owner(&stamp, 0).unwrap();
    let grant = tx.commit().unwrap().owners.pop().unwrap();
    let mut tx = fixture.transaction();
    assert!(matches!(
        tx.put_adapter_input(
            &stamp,
            &id("initial"),
            AdapterInputMetadata::new(b"replacement UUID forbidden".to_vec()).unwrap()
        ),
        Err(Error::InputConflict)
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let mut tx = fixture.transaction();
    assert!(matches!(
        tx.put_adapter_conversation(
            &stamp,
            AdapterInputMetadata::new(b"regenerated session forbidden".to_vec()).unwrap()
        ),
        Err(Error::InputConflict)
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let mut tx = fixture.transaction();
    for index in 1..256 {
        let input = format!("extra-{index}");
        tx.put_input(&"task".into(), payload(&input)).unwrap();
        tx.put_adapter_input(
            &stamp,
            &id(&input),
            AdapterInputMetadata::new(format!("native-{index}").into_bytes()).unwrap(),
        )
        .unwrap();
    }
    assert_eq!(
        tx.adapter_state(&grant).unwrap().conversation(),
        b"native session reference"
    );
    tx.put_input(&"task".into(), payload("overflow")).unwrap();
    tx.put_adapter_input(
        &stamp,
        &id("overflow"),
        AdapterInputMetadata::new(b"retained overflow key".to_vec()).unwrap(),
    )
    .unwrap();
    assert_eq!(
        tx.adapter_state(&grant).unwrap().conversation(),
        b"native session reference"
    );
    let historical = tx
        .lookup_adapter_inputs(
            &stamp,
            &[b"native-1".to_vec(), b"retained overflow key".to_vec()],
        )
        .unwrap();
    assert_eq!(historical[0].input(), &id("extra-1"));
    assert_eq!(historical[1].input(), &id("overflow"));
    tx.commit().unwrap();
    let tx = fixture.transaction();
    assert!(matches!(
        tx.lookup_adapter_inputs(&stamp, &vec![b"native-1".to_vec(); 65]),
        Err(Error::MetadataCapacity)
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let count: i64 = fixture
        .connection
        .query_row("SELECT count(*) FROM provider_input_metadata", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(
        count, 257,
        "historical identities are retained, not evicted to fit a startup cache"
    );
    let tx = fixture.transaction();
    assert_eq!(
        tx.adapter_input(&stamp, &id("initial")).unwrap().unwrap().bytes(),
        b"immutable initial native key"
    );
    assert_eq!(
        tx.adapter_conversation(&stamp).unwrap().unwrap().bytes(),
        b"native session reference"
    );
    assert_eq!(
        tx.adapter_state(&grant).unwrap().conversation(),
        b"native session reference"
    );
}


fn owned_claim(fixture: &mut Fixture) -> (DispatchAttempt, OwnerGrant) {
    fixture.create("task");
    let permit = fixture.launch("task");
    let stamp = permit.execution().clone();
    let mut tx = fixture.transaction();
    tx.reserve_owner(&stamp, 0).unwrap();
    let owner = tx.commit().unwrap().owners.pop().unwrap();
    let mut tx = fixture.transaction();
    tx.claim(permit).unwrap();
    let attempt = tx.commit().unwrap().attempts.pop().unwrap();
    (attempt, owner)
}

/// A claim whose command bytes are recorded and committed but whose receipt a crash lost: the
/// dispatch stays `claimed` with its exact bytes in `provider_commands`.
fn crashed_claim(fixture: &mut Fixture, bytes: &[u8]) -> OwnerGrant {
    let (attempt, owner) = owned_claim(fixture);
    let mut tx = fixture.transaction();
    tx.record_owned_command(attempt, owner.generation(), CommandEvidence::new(bytes.to_vec()).unwrap())
        .unwrap();
    tx.commit().unwrap();
    owner
}

fn uncertain_receipt(fixture: &mut Fixture) -> (OwnerGrant, ReceiptCandidate) {
    let owner = crashed_claim(fixture, b"the exact framed command");
    let intent = fixture.transaction().unresolved_commands(&"task".into()).unwrap()[0].intent_id;
    let mut tx = fixture.transaction();
    tx.resolve_dispatch(owner.execution(), intent, owner.generation(), DispatchReceipt::Uncertain).unwrap();
    tx.commit().unwrap();
    let mut candidates = fixture.transaction().receipt_candidates(&"task".into()).unwrap();
    assert_eq!(candidates.len(), 1);
    (owner, candidates.remove(0))
}

fn receipt_proof(candidate: &ReceiptCandidate, receipt: alondra_provider_contract::Handoff, witness: &[u8]) -> alondra_provider_contract::HandoffProof {
    alondra_provider_contract::HandoffProof::new(candidate.command.clone(), receipt, witness.to_vec()).unwrap()
}

#[test]
fn an_archived_receipt_supplements_uncertainty_without_consuming_the_input_and_survives_reopen() {
    let mut fixture = Fixture::new();
    let (owner, candidate) = uncertain_receipt(&mut fixture);
    let proof = receipt_proof(&candidate, alondra_provider_contract::Handoff::Offered, b"verified archived receipt");
    let pending = fixture.transaction().load(&"task".into()).unwrap().pending_inputs().into_iter().cloned().collect::<Vec<_>>();
    {
        let mut tx = fixture.transaction();
        assert!(tx.record_handoff_proof(&owner, candidate.intent_id, &proof).unwrap());
    }
    assert_eq!(fixture.connection.query_row("SELECT count(*) FROM provider_receipt_proofs", [], |row| row.get::<_, i64>(0)).unwrap(), 0,
        "a crash before commit retains only the original uncertainty");
    let mut tx = fixture.transaction();
    assert!(tx.record_handoff_proof(&owner, candidate.intent_id, &proof).unwrap());
    assert!(!tx.record_handoff_proof(&owner, candidate.intent_id, &proof).unwrap(), "replayed evidence is idempotent");
    tx.commit().unwrap();
    let reopened = Connection::open(fixture.directory.join("domain.db")).unwrap();
    reopened.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    let tx = LifecycleTransaction::attach(Transaction::new_unchecked(&reopened, TransactionBehavior::Immediate).unwrap(), scope()).unwrap();
    assert!(tx.receipt_candidates(&"task".into()).unwrap().is_empty());
    assert!(tx.unresolved(&"task".into()).unwrap().is_empty());
    assert_eq!(tx.pending_handoffs(&"task".into()).unwrap()[0].1, "handed");
    assert_eq!(tx.load(&"task".into()).unwrap().pending_inputs().into_iter().cloned().collect::<Vec<_>>(), pending,
        "Offered is not consumption or an answer");
    tx.commit().unwrap();
    assert_eq!(reopened.query_row("SELECT status FROM lifecycle_dispatches WHERE id=?1", [candidate.intent_id], |row| row.get::<_, String>(0)).unwrap(), "uncertain",
        "the original dispatch evidence never changes");
    assert!(reopened.execute("UPDATE provider_receipt_proofs SET outcome='rejected'", []).is_err());
    assert!(reopened.execute("DELETE FROM provider_receipt_proofs", []).is_err());
}

#[test]
fn conflicting_archived_receipts_are_retained_and_leave_the_input_uncertain() {
    let mut fixture = Fixture::new();
    let (owner, candidate) = uncertain_receipt(&mut fixture);
    let offered = receipt_proof(&candidate, alondra_provider_contract::Handoff::Offered, b"complete receipt bytes");
    let rejected = receipt_proof(&candidate, alondra_provider_contract::Handoff::RefusedBeforeOffer, b"complete receipt bytes");
    let mut tx = fixture.transaction();
    tx.record_handoff_proof(&owner, candidate.intent_id, &offered).unwrap();
    tx.record_handoff_proof(&owner, candidate.intent_id, &rejected).unwrap();
    tx.commit().unwrap();
    let tx = fixture.transaction();
    assert_eq!(tx.receipt_candidates(&"task".into()).unwrap().len(), 1);
    assert_eq!(tx.unresolved(&"task".into()).unwrap().len(), 1);
    assert_eq!(tx.pending_handoffs(&"task".into()).unwrap()[0].1, "uncertain");
    assert_eq!(tx.load(&"task".into()).unwrap().pending_inputs(), [&candidate.input]);
    tx.commit().unwrap();
    assert_eq!(fixture.connection.query_row("SELECT count(*) FROM provider_receipt_proofs", [], |row| row.get::<_, i64>(0)).unwrap(), 2);
}

#[test]
fn a_verified_archived_receipt_releases_the_later_input_in_fifo_order_without_resending_or_consuming_the_first() {
    let mut fixture = Fixture::new();
    let (owner, candidate) = uncertain_receipt(&mut fixture);
    fixture.runtime("task", RuntimeFact::ResourceAvailable);
    let mut tx = fixture.transaction();
    let task = TaskId::from("task");
    tx.put_input(&task, payload("later")).unwrap();
    let revision = tx.load(&task).unwrap().revision();
    tx.apply(&task, revision, "later", Event::Tell { input: id("later"), answers: None }).unwrap();
    tx.stage_input(&task, &id("later")).unwrap();
    assert!(tx.commit().unwrap().permits.is_empty(), "historical uncertainty holds the later input");
    let proof = receipt_proof(&candidate, alondra_provider_contract::Handoff::Offered, b"verified offered receipt");
    let mut tx = fixture.transaction();
    tx.record_handoff_proof(&owner, candidate.intent_id, &proof).unwrap();
    let mut committed = tx.commit().unwrap();
    assert_eq!(committed.permits.len(), 1, "the explicit receipt releases exactly the next input");
    let next = committed.permits.pop().unwrap();
    assert_eq!(next.input(), &id("later"));
    let mut tx = fixture.transaction();
    assert_eq!(tx.load(&task).unwrap().pending_inputs(), [&candidate.input, &id("later")],
        "a handoff receipt is neither consumption nor a response");
    tx.claim(next).unwrap();
    let claimed = tx.commit().unwrap().attempts.pop().unwrap();
    assert_eq!(claimed.input().id(), &id("later"));
    assert_eq!(claimed.input().text(), "Full prompt for later");
    assert_eq!(fixture.connection.query_row("SELECT status FROM lifecycle_dispatches WHERE id=?1", [candidate.intent_id], |row| row.get::<_, String>(0)).unwrap(), "uncertain");
}

#[test]
fn incomplete_or_uncertain_receipt_proofs_cannot_be_constructed() {
    use alondra_provider_contract::{Handoff, HandoffProof};
    assert!(HandoffProof::new(b"command".to_vec(), Handoff::Uncertain, b"evidence".to_vec()).is_err());
    assert!(HandoffProof::new(vec![], Handoff::Offered, b"evidence".to_vec()).is_err());
    assert!(HandoffProof::new(b"command".to_vec(), Handoff::Offered, vec![]).is_err());
    assert!(HandoffProof::new(b"command".to_vec(), Handoff::Offered, vec![0; 1_048_577]).is_err());
}

#[test]
fn an_archived_receipt_requires_the_current_owner_and_exact_recorded_command() {
    for stale in [true, false] {
        let mut fixture = Fixture::new();
        let (owner, candidate) = uncertain_receipt(&mut fixture);
        let proof = if stale {
            let mut tx = fixture.transaction();
            tx.reserve_owner(owner.execution(), owner.generation()).unwrap();
            tx.commit().unwrap();
            receipt_proof(&candidate, alondra_provider_contract::Handoff::Offered, b"verified receipt")
        } else {
            alondra_provider_contract::HandoffProof::new(b"a different command".to_vec(), alondra_provider_contract::Handoff::Offered, b"verified receipt".to_vec()).unwrap()
        };
        let mut tx = fixture.transaction();
        let error = tx.record_handoff_proof(&owner, candidate.intent_id, &proof).unwrap_err();
        assert!(if stale { matches!(error, Error::StaleOwner) } else { matches!(error, Error::CommandConflict) });
        assert!(matches!(tx.commit(), Err(Error::Poisoned)));
        assert_eq!(fixture.connection.query_row("SELECT count(*) FROM provider_receipt_proofs", [], |row| row.get::<_, i64>(0)).unwrap(), 0);
        assert_eq!(fixture.transaction().unresolved(&"task".into()).unwrap().len(), 1);
    }
}

#[test]
fn a_prepared_input_without_command_bytes_is_not_an_archived_receipt_candidate() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let permit = fixture.launch("task");
    let mut tx = fixture.transaction();
    tx.reserve_owner(permit.execution(), 0).unwrap();
    let owner = tx.commit().unwrap().owners.pop().unwrap();
    assert!(fixture.transaction().receipt_candidates(&"task".into()).unwrap().is_empty());
    let intent = fixture.connection.query_row("SELECT id FROM lifecycle_dispatches", [], |row| row.get::<_, i64>(0)).unwrap();
    let proof = alondra_provider_contract::HandoffProof::new(b"unrecorded command".to_vec(), alondra_provider_contract::Handoff::Offered, b"unrelated receipt".to_vec()).unwrap();
    let mut tx = fixture.transaction();
    assert!(matches!(tx.record_handoff_proof(&owner, intent, &proof), Err(Error::MissingCommand)));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    assert_eq!(fixture.connection.query_row("SELECT status FROM lifecycle_dispatches", [], |row| row.get::<_, String>(0)).unwrap(), "prepared");
}

#[test]
fn a_journal_without_receipt_proofs_upgrades_without_inventing_a_receipt() {
    let mut fixture = Fixture::new();
    let (_owner, candidate) = uncertain_receipt(&mut fixture);
    fixture.connection.execute_batch("DROP VIEW lifecycle_dispatch_certainty; DROP TABLE provider_receipt_proofs;").unwrap();
    let mut sql = Transaction::new_unchecked(&fixture.connection, TransactionBehavior::Immediate).unwrap();
    LifecycleTransaction::upgrade(&mut sql).unwrap();
    sql.commit().unwrap();
    let tx = fixture.transaction();
    assert_eq!(tx.receipt_candidates(&"task".into()).unwrap()[0].command, candidate.command);
    assert_eq!(tx.pending_handoffs(&"task".into()).unwrap()[0].1, "uncertain");
    tx.commit().unwrap();
    fixture.connection.execute_batch("DROP VIEW lifecycle_dispatch_certainty;").unwrap();
    let mut sql = Transaction::new_unchecked(&fixture.connection, TransactionBehavior::Immediate).unwrap();
    assert!(matches!(LifecycleTransaction::upgrade(&mut sql), Err(Error::UnsupportedJournalFormat)),
        "a partially changed proof schema is refused");
    drop(sql);
    assert!(!fixture.connection.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='lifecycle_dispatch_certainty')", [], |row| row.get::<_, bool>(0)).unwrap());
}

#[test]
fn an_adopting_owner_reserves_the_generation_over_the_current_one() {
    let mut fixture = Fixture::new();
    let owner = crashed_claim(&mut fixture, b"framed command");
    let stamp = owner.execution().clone();
    let tx = fixture.transaction();
    assert_eq!(tx.owner_generation(&stamp).unwrap(), 1, "the launch owned it as generation 1");
    drop(tx);
    let mut tx = fixture.transaction();
    tx.reserve_owner(&stamp, 1).unwrap();
    let adopted = tx.commit().unwrap().owners.pop().unwrap();
    assert_eq!(adopted.generation(), 2, "adoption reserves the next generation");
    assert_eq!(fixture.transaction().owner_generation(&stamp).unwrap(), 2);
}

#[test]
fn unresolved_commands_return_claimed_sends_with_their_exact_bytes() {
    let mut fixture = Fixture::new();
    let _owner = crashed_claim(&mut fixture, b"the exact framed launch command");
    let tx = fixture.transaction();
    let unresolved = tx.unresolved_commands(&"task".into()).unwrap();
    assert_eq!(unresolved.len(), 1, "one claimed send waits to be reconciled");
    assert_eq!(unresolved[0].input, id("initial"));
    assert_eq!(unresolved[0].command, b"the exact framed launch command");
}

#[test]
fn resolve_dispatch_moves_a_claimed_send_only_under_the_current_owner_and_never_reoffers() {
    let mut fixture = Fixture::new();
    let owner = crashed_claim(&mut fixture, b"framed command");
    let stamp = owner.execution().clone();
    let intent = fixture.transaction().unresolved_commands(&"task".into()).unwrap()[0].intent_id;

    // Adopt as generation 2: the launch's generation 1 is now stale and cannot resolve the send.
    let mut tx = fixture.transaction();
    tx.reserve_owner(&stamp, 1).unwrap();
    let adopted = tx.commit().unwrap().owners.pop().unwrap();
    let mut tx = fixture.transaction();
    assert!(matches!(tx.resolve_dispatch(&stamp, intent, 1, DispatchReceipt::Handed), Err(Error::StaleOwner)));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));

    // Under the adopting generation, resolve as handed: the dispatch is handed, the input stays
    // pending (no invented consumption) and no new permit is offered for it.
    let mut tx = fixture.transaction();
    tx.resolve_dispatch(&stamp, intent, adopted.generation(), DispatchReceipt::Handed).unwrap();
    let committed = tx.commit().unwrap();
    assert!(committed.permits.is_empty(), "a handed send is never offered again");
    let tx = fixture.transaction();
    assert_eq!(tx.load(&"task".into()).unwrap().pending_inputs(), vec![&id("initial")], "a handed send does not consume its input");
    assert!(tx.unresolved_commands(&"task".into()).unwrap().is_empty(), "the claimed send is resolved");
    drop(tx);

    // Resolving it again finds nothing claimed.
    let mut tx = fixture.transaction();
    assert!(matches!(tx.resolve_dispatch(&stamp, intent, adopted.generation(), DispatchReceipt::Handed), Err(Error::StalePermit)));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
}

#[test]
fn an_uncertain_resolution_leaves_the_send_terminal_and_the_input_pending() {
    let mut fixture = Fixture::new();
    let owner = crashed_claim(&mut fixture, b"framed command");
    let stamp = owner.execution().clone();
    let intent = fixture.transaction().unresolved_commands(&"task".into()).unwrap()[0].intent_id;
    let mut tx = fixture.transaction();
    tx.reserve_owner(&stamp, 1).unwrap();
    let adopted = tx.commit().unwrap().owners.pop().unwrap();
    let mut tx = fixture.transaction();
    tx.resolve_dispatch(&stamp, intent, adopted.generation(), DispatchReceipt::Uncertain).unwrap();
    tx.commit().unwrap();
    let tx = fixture.transaction();
    assert!(tx.unresolved_commands(&"task".into()).unwrap().is_empty(), "an uncertain send is no longer claimed");
    assert_eq!(tx.unresolved(&"task".into()).unwrap().iter().filter(|d| d.uncertain_receipt).count(), 1, "it stays uncertain for the recovery card");
    assert_eq!(tx.load(&"task".into()).unwrap().pending_inputs(), vec![&id("initial")], "an uncertain send never invents consumption");
}

#[test]
fn command_commit_value_preserves_exact_claim_and_bytes_only_after_real_commit() {
    let mut fixture = Fixture::new();
    let (attempt, owner) = owned_claim(&mut fixture);
    let independent = Connection::open(fixture.directory.join("domain.db")).unwrap();
    let mut tx = fixture.transaction();
    tx.record_owned_command(
        attempt,
        owner.generation(),
        CommandEvidence::new(b"exact framed command".to_vec()).unwrap(),
    )
    .unwrap();
    let visible: i64 = independent
        .query_row("SELECT count(*) FROM provider_commands", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(visible, 0, "the independent reader cannot see staged bytes");
    let mut committed = tx.commit().unwrap();
    assert_eq!(committed.commands.len(), 1);
    let command = committed.commands.pop().unwrap();
    assert_eq!(command.bytes(), b"exact framed command");
    assert_eq!(command.attempt().input().text(), payload("initial").text());
    assert_eq!(command.attempt().execution(), owner.execution());
    assert_eq!(command.owner_generation(), owner.generation());
    let visible: i64 = independent
        .query_row("SELECT count(*) FROM provider_commands", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(
        visible, 1,
        "committed bytes are visible before the value can be submitted"
    );
    let mut tx = fixture.transaction();
    tx.fence_committed_command(&command).unwrap();
    tx.record_committed_receipt(command, DispatchReceipt::Handed)
        .unwrap();
    tx.commit().unwrap();
    let tx = fixture.transaction();
    assert_eq!(
        tx.load(&"task".into()).unwrap().pending_inputs(),
        vec![&id("initial")],
        "a technical receipt does not consume input"
    );
}
#[test]
fn deferred_command_commit_failure_releases_no_value_and_rolls_back_bytes() {
    let mut fixture = Fixture::new();
    let (attempt, owner) = owned_claim(&mut fixture);
    let raw =
        Transaction::new_unchecked(&fixture.connection, TransactionBehavior::Immediate).unwrap();
    raw.execute(
        "UPDATE tasks SET final_presentation='missing' WHERE id='task'",
        [],
    )
    .unwrap();
    let mut tx = LifecycleTransaction::attach(raw, scope()).unwrap();
    tx.record_owned_command(
        attempt,
        owner.generation(),
        CommandEvidence::new(b"retained intent".to_vec()).unwrap(),
    )
    .unwrap();
    assert!(
        matches!(tx.commit(), Err(Error::Database(_))),
        "a deferred FK refusal must not release a command value"
    );
    let count: i64 = fixture
        .connection
        .query_row("SELECT count(*) FROM provider_commands", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count, 0);
    let tx = fixture.transaction();
    assert_eq!(
        tx.unresolved(&"task".into()).unwrap().len(),
        1,
        "the earlier committed claim stays uncertain, never reissued"
    );
}
#[test]
fn observation_commit_value_requires_exact_raw_and_normalization_checkpoint() {
    let mut fixture = Fixture::new();
    let (_attempt, owner) = owned_claim(&mut fixture);
    let mut tx = fixture.transaction();
    tx.accept_owned_observation(
        owner.execution(),
        owner.generation(),
        1,
        CommandEvidence::new(b"observed raw".to_vec()).unwrap(),
    )
    .unwrap();
    assert!(matches!(tx.commit(), Err(Error::CheckpointConflict)));
    let count: i64 = fixture
        .connection
        .query_row("SELECT count(*) FROM provider_observations", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(
        count, 0,
        "missing causal checkpoint rolls back the raw cursor too"
    );
    let mut tx = fixture.transaction();
    tx.accept_owned_observation(
        owner.execution(),
        owner.generation(),
        1,
        CommandEvidence::new(b"observed raw".to_vec()).unwrap(),
    )
    .unwrap();
    tx.put_normalization_checkpoint(owner.execution(), 1, None, b"causal checkpoint".to_vec())
        .unwrap();
    tx.settle_observation(owner.execution(), 1, 0).unwrap();
    let mut committed = tx.commit().unwrap();
    assert_eq!(committed.observations.len(), 1);
    let value = committed.observations.pop().unwrap();
    assert!(value.matches_evidence(b"observed raw"));
    assert!(!value.matches_evidence(b"substituted raw"));
    assert_eq!(value.scope(), &scope());
    assert_eq!(value.execution(), owner.execution());
    assert_eq!(value.binding(), owner.binding());
    assert_eq!(value.owner_generation(), owner.generation());
    assert_eq!(value.cursor(), 1);
    let mut tx = fixture.transaction();
    assert_eq!(
        tx.accept_owned_observation(
            owner.execution(),
            owner.generation(),
            1,
            CommandEvidence::new(b"observed raw".to_vec()).unwrap()
        )
        .unwrap(),
        ObservationAcceptance::Duplicate
    );
    assert_eq!(
        tx.commit().unwrap().observations.len(),
        1,
        "a durable exact replay can yield only SQL acknowledgement evidence"
    );
}
#[test]
fn caught_stale_owner_admission_cannot_emit_observation_commit_value() {
    let mut fixture = Fixture::new();
    let (_attempt, owner) = owned_claim(&mut fixture);
    let mut tx = fixture.transaction();
    assert!(matches!(
        tx.accept_owned_observation(
            owner.execution(),
            owner.generation() + 1,
            1,
            CommandEvidence::new(b"raw".to_vec()).unwrap()
        ),
        Err(Error::StaleOwner)
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let count: i64 = fixture
        .connection
        .query_row("SELECT count(*) FROM provider_observations", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count, 0);
}
#[test]
fn command_commit_rechecks_revoked_binding_before_releasing_value() {
    let mut fixture = Fixture::new();
    let (attempt, owner) = owned_claim(&mut fixture);
    let mut tx = fixture.transaction();
    tx.record_owned_command(
        attempt,
        owner.generation(),
        CommandEvidence::new(b"command".to_vec()).unwrap(),
    )
    .unwrap();
    tx.revoke_provider(owner.binding()).unwrap();
    assert!(matches!(tx.commit(), Err(Error::BindingRevoked)));
    let count: i64 = fixture
        .connection
        .query_row("SELECT count(*) FROM provider_commands", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn owned_observation_commit_can_finish_cancel_drain_without_reopening_admission() {
    for stale_owner in [false, true] {
        let mut fixture = Fixture::new();
        fixture.create("task");
        let permit = fixture.launch("task");
        let stamp = permit.execution().clone();
        drop(permit);
        let mut tx = fixture.transaction();
        tx.reserve_owner(&stamp, 0).unwrap();
        let owner = tx.commit().unwrap().owners.pop().unwrap();
        fixture.runtime("task", RuntimeFact::ResourceAvailable);
        fixture.runtime(
            "task",
            RuntimeFact::TurnStarted {
                turn: TurnId::new("turn").unwrap(),
                trigger: Trigger::Input(id("initial")),
            },
        );
        let cleanup = OperationId::new("cleanup").unwrap();
        let mut tx = fixture.transaction();
        let revision = tx.load(&"task".into()).unwrap().revision();
        tx.apply(
            &"task".into(),
            revision,
            "cancel",
            Event::Finish {
                intent: FinishIntent::Cancel,
                cleanup: cleanup.clone(),
                post_merge: None,
            },
        )
        .unwrap();
        tx.apply(
            &"task".into(),
            revision + 1,
            "cleanup-ended",
            Event::DrainObserved {
                obligation: DrainObligation::Cleanup(cleanup),
            },
        )
        .unwrap();
        let before_retirement_revision = revision + 2;
        let aggregate = tx.load(&"task".into()).unwrap();
        let remaining = DrainObligation::Execution(stamp.instance().clone());
        assert_eq!(aggregate.phase(), TaskPhase::Finishing);
        assert_eq!(aggregate.drain().collect::<Vec<_>>(), vec![&remaining]);
        tx.commit().unwrap();
        let mut tx = fixture.transaction();
        assert!(tx.unresolved(&"task".into()).unwrap().is_empty());
        assert!(tx.load(&"task".into()).unwrap().pending_inputs().is_empty());
        tx.accept_owned_observation(
            &stamp,
            owner.generation(),
            1,
            CommandEvidence::new(b"retirement observation".to_vec()).unwrap(),
        )
        .unwrap();
        tx.put_normalization_checkpoint(&stamp, 1, None, b"normalized retirement".to_vec())
            .unwrap();
        tx.settle_observation(&stamp, 1, 0).unwrap();
        tx.apply(
            &"task".into(),
            before_retirement_revision,
            "execution-drained",
            Event::DrainObserved {
                obligation: DrainObligation::Execution(stamp.instance().clone()),
            },
        )
        .unwrap();
        if stale_owner {
            let changed = tx.connection.execute(
                "UPDATE provider_execution_owners SET owner_generation=owner_generation+1 WHERE task_id=?1 AND generation=?2 AND binding_id=?3 AND owner_generation=?4",
                params![stamp.task().0, i64::try_from(stamp.generation()).unwrap(), owner.binding().id(), i64::try_from(owner.generation()).unwrap()],
            ).unwrap();
            assert_eq!(
                changed, 1,
                "the current durable owner fence really advances"
            );
        }
        let result = tx.commit();
        let observation = if stale_owner {
            assert!(
                matches!(result, Err(Error::StaleOwner)),
                "retirement must not bypass the current durable owner generation"
            );
            None
        } else {
            assert!(
                result.is_ok(),
                "accepted raw/checkpoint must commit with final cancellation drain: {result:?}"
            );
            let mut committed = result.unwrap();
            assert_eq!(committed.observations.len(), 1);
            assert!(committed.commands.is_empty());
            assert!(committed.attempts.is_empty());
            assert!(committed.permits.is_empty());
            Some(committed.observations.pop().unwrap())
        };
        let database = fixture.directory.join("domain.db");
        drop(fixture.connection);
        let reopened = Connection::open(database).unwrap();
        reopened.execute_batch("PRAGMA foreign_keys=ON").unwrap();
        let rows: i64 = reopened
            .query_row("SELECT count(*) FROM provider_observations", [], |row| {
                row.get(0)
            })
            .unwrap();
        let checkpoints: i64 = reopened
            .query_row(
                "SELECT count(*) FROM provider_normalization_checkpoints",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let durable_owner: i64 = reopened
            .query_row(
                "SELECT owner_generation FROM provider_execution_owners WHERE task_id='task'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            durable_owner,
            i64::try_from(owner.generation()).unwrap(),
            "failed owner CAS is rolled back too"
        );
        let raw = Transaction::new_unchecked(&reopened, TransactionBehavior::Immediate).unwrap();
        let tx = LifecycleTransaction::attach(raw, scope()).unwrap();
        let aggregate = tx.load(&"task".into()).unwrap();
        if stale_owner {
            assert_eq!(rows, 0);
            assert_eq!(checkpoints, 0);
            assert_eq!(aggregate.execution(), Some(&stamp));
            assert_eq!(aggregate.revision(), before_retirement_revision);
            tx.fence_owner(&owner).unwrap();
            assert!(tx.normalization_checkpoint(&stamp).unwrap().is_none());
            assert_eq!(aggregate.phase(), TaskPhase::Finishing);
            assert!(tx.commit().unwrap().observations.is_empty());
        } else {
            assert_eq!(rows, 1);
            assert_eq!(checkpoints, 1);
            assert!(aggregate.execution().is_none());
            assert_eq!(aggregate.phase(), TaskPhase::Cancelled);
            assert!(aggregate.drain().next().is_none());
            let value = observation.unwrap();
            assert_eq!(value.scope(), &scope());
            assert_eq!(value.execution(), &stamp);
            assert_eq!(value.binding(), owner.binding());
            assert_eq!(value.owner_generation(), owner.generation());
            assert_eq!(value.cursor(), 1);
            assert!(value.matches_evidence(b"retirement observation"));
            assert!(!value.matches_evidence(b"different bytes"));
            assert!(tx.commit().unwrap().observations.is_empty());
            let raw =
                Transaction::new_unchecked(&reopened, TransactionBehavior::Immediate).unwrap();
            let mut tx = LifecycleTransaction::attach(raw, scope()).unwrap();
            assert!(
                matches!(
                    tx.accept_owned_observation(
                        &stamp,
                        owner.generation(),
                        2,
                        CommandEvidence::new(b"new late evidence".to_vec()).unwrap()
                    ),
                    Err(Error::StalePermit)
                ),
                "new observation admission still requires the current execution"
            );
            assert!(matches!(tx.commit(), Err(Error::Poisoned)));
            let raw =
                Transaction::new_unchecked(&reopened, TransactionBehavior::Immediate).unwrap();
            let tx = LifecycleTransaction::attach(raw, scope()).unwrap();
            assert!(
                matches!(tx.normalization_checkpoint(&stamp), Err(Error::StalePermit)),
                "the public metadata read does not become a historical admission API"
            );
            assert!(matches!(tx.commit(), Err(Error::Poisoned)));
            let raw =
                Transaction::new_unchecked(&reopened, TransactionBehavior::Immediate).unwrap();
            let mut tx = LifecycleTransaction::attach(raw, scope()).unwrap();
            assert!(
                matches!(
                    tx.put_normalization_checkpoint(
                        &stamp,
                        1,
                        Some(1),
                        b"normalized retirement".to_vec()
                    ),
                    Err(Error::StalePermit)
                ),
                "a later transaction has no pending owned observation for a historical checkpoint"
            );
            assert!(matches!(tx.commit(), Err(Error::Poisoned)));
        }
        drop(reopened);
    }
}

#[test]
fn owned_observation_commit_can_retire_released_execution_with_card_settlement() {
    for stale_owner in [false, true] {
        let mut fixture = Fixture::new();
        fixture.create("task");
        let permit = fixture.launch("task");
        let stamp = permit.execution().clone();
        drop(permit);
        let mut tx = fixture.transaction();
        tx.reserve_owner(&stamp, 0).unwrap();
        let owner = tx.commit().unwrap().owners.pop().unwrap();
        fixture.runtime("task", RuntimeFact::ResourceAvailable);
        fixture.runtime(
            "task",
            RuntimeFact::TurnStarted {
                turn: TurnId::new("turn").unwrap(),
                trigger: Trigger::Input(id("initial")),
            },
        );
        fixture.card("task", "recovery");
        fixture.runtime(
            "task",
            RuntimeFact::ResourceReleased {
                problem_card: "recovery".into(),
            },
        );
        let before_retirement_revision = fixture
            .transaction()
            .load(&"task".into())
            .unwrap()
            .revision();
        let retire = |tx: &mut FixtureTransaction<'_>| {
            assert!(tx.unresolved(&"task".into()).unwrap().is_empty());
            assert!(tx.load(&"task".into()).unwrap().pending_inputs().is_empty());
            tx.accept_owned_observation(
                &stamp,
                owner.generation(),
                1,
                CommandEvidence::new(b"retirement observation".to_vec()).unwrap(),
            )
            .unwrap();
            tx.put_input(&"task".into(), payload("continuation"))
                .unwrap();
            tx.apply(
                &"task".into(),
                before_retirement_revision,
                "retire-released",
                Event::RetireReleasedExecution {
                    problem_card: "recovery".into(),
                    input: id("continuation"),
                },
            )
            .unwrap();
            tx.settle_card(&"task".into(), &"recovery".into(), CardSettlement::Withdraw)
                .unwrap();
        };
        let mut tx = fixture.transaction();
        retire(&mut tx);
        assert!(
            matches!(
                tx.put_normalization_checkpoint(&stamp, 2, None, b"wrong cursor".to_vec()),
                Err(Error::StalePermit)
            ),
            "retirement cannot authorize a checkpoint for an unaccepted cursor"
        );
        assert!(
            matches!(
                tx.put_normalization_checkpoint(&stamp, 1, None, b"normalized retirement".to_vec()),
                Err(Error::Poisoned)
            ),
            "the accepted cursor's own StalePermit fallback cannot clear a caught StalePermit"
        );
        assert!(matches!(tx.commit(), Err(Error::Poisoned)));
        let mut tx = fixture.transaction();
        retire(&mut tx);
        let checkpoint =
            tx.put_normalization_checkpoint(&stamp, 1, None, b"normalized retirement".to_vec());
        assert!(
            checkpoint.is_ok(),
            "same-transaction accepted raw must permit checkpoint after retirement: {checkpoint:?}"
        );
        tx.settle_observation(&stamp, 1, 0).unwrap();
        if stale_owner {
            let changed = tx.connection.execute(
                "UPDATE provider_execution_owners SET owner_generation=owner_generation+1 WHERE task_id=?1 AND generation=?2 AND binding_id=?3 AND owner_generation=?4",
                params![stamp.task().0, i64::try_from(stamp.generation()).unwrap(), owner.binding().id(), i64::try_from(owner.generation()).unwrap()],
            ).unwrap();
            assert_eq!(
                changed, 1,
                "the current durable owner fence really advances"
            );
        }
        let result = tx.commit();
        let observation = if stale_owner {
            assert!(
                matches!(result, Err(Error::StaleOwner)),
                "retirement must not bypass the current durable owner generation"
            );
            None
        } else {
            assert!(
                result.is_ok(),
                "accepted raw/checkpoint must commit with released execution retirement and card settlement: {result:?}"
            );
            let mut committed = result.unwrap();
            assert_eq!(committed.observations.len(), 1);
            assert!(committed.commands.is_empty());
            assert!(committed.attempts.is_empty());
            assert!(committed.permits.is_empty());
            Some(committed.observations.pop().unwrap())
        };
        let database = fixture.directory.join("domain.db");
        drop(fixture.connection);
        let reopened = Connection::open(database).unwrap();
        reopened.execute_batch("PRAGMA foreign_keys=ON").unwrap();
        let rows: i64 = reopened
            .query_row("SELECT count(*) FROM provider_observations", [], |row| {
                row.get(0)
            })
            .unwrap();
        let checkpoints: i64 = reopened
            .query_row(
                "SELECT count(*) FROM provider_normalization_checkpoints",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let durable_owner: i64 = reopened
            .query_row(
                "SELECT owner_generation FROM provider_execution_owners WHERE task_id='task'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            durable_owner,
            i64::try_from(owner.generation()).unwrap(),
            "failed owner CAS is rolled back too"
        );
        let raw = Transaction::new_unchecked(&reopened, TransactionBehavior::Immediate).unwrap();
        let tx = LifecycleTransaction::attach(raw, scope()).unwrap();
        let aggregate = tx.load(&"task".into()).unwrap();
        if stale_owner {
            assert_eq!(rows, 0);
            assert_eq!(checkpoints, 0);
            assert_eq!(aggregate.execution(), Some(&stamp));
            assert_eq!(aggregate.revision(), before_retirement_revision);
            tx.fence_owner(&owner).unwrap();
            assert!(tx.normalization_checkpoint(&stamp).unwrap().is_none());
            assert_eq!(aggregate.resource(), Some(ResourceEvidence::Released));
            let withdrawn: i64 = reopened
                .query_row(
                    "SELECT withdrawn FROM interactions WHERE id='recovery'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(
                withdrawn, 0,
                "owner failure rolls back recovery card settlement"
            );
            assert_eq!(aggregate.cards().len(), 1);
            assert!(tx.commit().unwrap().observations.is_empty());
        } else {
            assert_eq!(rows, 1);
            assert_eq!(checkpoints, 1);
            assert!(aggregate.execution().is_none());
            assert_eq!(aggregate.pending_inputs(), vec![&id("continuation")]);
            assert!(aggregate.cards().is_empty());
            let withdrawn: i64 = reopened
                .query_row(
                    "SELECT withdrawn FROM interactions WHERE id='recovery'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(
                withdrawn, 1,
                "the exact recovery card settles in the same commit"
            );
            let value = observation.unwrap();
            assert_eq!(value.scope(), &scope());
            assert_eq!(value.execution(), &stamp);
            assert_eq!(value.binding(), owner.binding());
            assert_eq!(value.owner_generation(), owner.generation());
            assert_eq!(value.cursor(), 1);
            assert!(value.matches_evidence(b"retirement observation"));
            assert!(!value.matches_evidence(b"different bytes"));
            assert!(tx.commit().unwrap().observations.is_empty());
            let raw =
                Transaction::new_unchecked(&reopened, TransactionBehavior::Immediate).unwrap();
            let mut tx = LifecycleTransaction::attach(raw, scope()).unwrap();
            assert!(
                matches!(
                    tx.accept_owned_observation(
                        &stamp,
                        owner.generation(),
                        2,
                        CommandEvidence::new(b"new late evidence".to_vec()).unwrap()
                    ),
                    Err(Error::StalePermit)
                ),
                "new observation admission still requires the current execution"
            );
            assert!(matches!(tx.commit(), Err(Error::Poisoned)));
            let raw =
                Transaction::new_unchecked(&reopened, TransactionBehavior::Immediate).unwrap();
            let tx = LifecycleTransaction::attach(raw, scope()).unwrap();
            assert!(
                matches!(tx.normalization_checkpoint(&stamp), Err(Error::StalePermit)),
                "the public metadata read does not become a historical admission API"
            );
            assert!(matches!(tx.commit(), Err(Error::Poisoned)));
            let raw =
                Transaction::new_unchecked(&reopened, TransactionBehavior::Immediate).unwrap();
            let mut tx = LifecycleTransaction::attach(raw, scope()).unwrap();
            assert!(
                matches!(
                    tx.put_normalization_checkpoint(
                        &stamp,
                        1,
                        Some(1),
                        b"normalized retirement".to_vec()
                    ),
                    Err(Error::StalePermit)
                ),
                "a later transaction has no pending owned observation for a historical checkpoint"
            );
            assert!(matches!(tx.commit(), Err(Error::Poisoned)));
        }
        drop(reopened);
    }
}

#[test]
fn caught_error_after_valid_writes_poisons_commit_and_leaves_no_row() {
    let mut fixture = Fixture::new();
    fixture.add_task("task");
    let mut tx = fixture.transaction();
    tx.create(&"task".into(), payload("initial")).unwrap();
    tx.apply(&"task".into(), 0, "admit", admit("node", "instance"))
        .unwrap();
    assert!(matches!(
        tx.apply(&"task".into(), 0, "admit-again", admit("node", "other")),
        Err(Error::Domain(_))
    ));
    assert!(
        matches!(tx.load(&"task".into()), Err(Error::Poisoned)),
        "every later operation reports the earlier failure"
    );
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let independent = Connection::open(fixture.directory.join("domain.db")).unwrap();
    for table in ["lifecycle_tasks", "lifecycle_inputs", "lifecycle_events"] {
        let rows: i64 = independent
            .query_row(
                &format!("SELECT count(*) FROM {table} WHERE task_id='task'"),
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(rows, 0, "{table} keeps no row of the poisoned transaction");
    }
}

#[test]
fn caught_error_after_a_valid_write_that_touches_no_task_poisons_commit() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let stamp = fixture.launch("task").execution().clone();
    let mut tx = fixture.transaction();
    tx.put_adapter_conversation(
        &stamp,
        AdapterInputMetadata::new(b"native session reference".to_vec()).unwrap(),
    )
    .unwrap();
    assert!(matches!(
        tx.lookup_adapter_inputs(&stamp, &vec![b"native".to_vec(); 65]),
        Err(Error::MetadataCapacity)
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let independent = Connection::open(fixture.directory.join("domain.db")).unwrap();
    let rows: i64 = independent
        .query_row("SELECT count(*) FROM provider_conversation_metadata", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(rows, 0, "the valid metadata write of the poisoned transaction is not visible");
}

#[test]
fn missing_adapter_metadata_is_a_normal_absence_that_still_commits() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let stamp = fixture.launch("task").execution().clone();
    let mut tx = fixture.transaction();
    assert!(tx.adapter_input(&stamp, &id("initial")).unwrap().is_none());
    assert!(tx.adapter_conversation(&stamp).unwrap().is_none());
    tx.put_adapter_input(
        &stamp,
        &id("initial"),
        AdapterInputMetadata::new(b"first native key".to_vec()).unwrap(),
    )
    .unwrap();
    tx.commit().unwrap();
    assert_eq!(
        fixture
            .transaction()
            .adapter_input(&stamp, &id("initial"))
            .unwrap()
            .unwrap()
            .bytes(),
        b"first native key"
    );
}


#[test]
fn poisoned_journal_rolls_back_even_when_the_caller_asked_to_commit_on_drop() {
    let mut fixture = Fixture::new();
    fixture.add_task("task");
    let mut raw = fixture
        .connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .unwrap();
    raw.set_drop_behavior(rusqlite::DropBehavior::Commit);
    let mut tx = LifecycleTransaction::attach(raw, scope()).unwrap();
    tx.create(&"task".into(), payload("initial")).unwrap();
    assert!(matches!(
        tx.put_input(
            &"task".into(),
            InputPayload::new(id("initial"), "Different bytes").unwrap()
        ),
        Err(Error::InputConflict)
    ));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let independent = Connection::open(fixture.directory.join("domain.db")).unwrap();
    let rows: i64 = independent
        .query_row("SELECT count(*) FROM lifecycle_tasks", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 0, "the caller's commit-on-drop cannot persist a poisoned journal");
}

fn claude_bg(task: &str) -> Event {
    Event::Admit {
        node: "node".into(),
        conversation: ConversationId::new("node").unwrap(),
        instance: InstanceId::new(format!("{}:{task}:1", alondra_domain::CLAUDE_BG_HOST)).unwrap(),
        host: HostId::new(alondra_domain::CLAUDE_BG_HOST).unwrap(),
    }
}

/// A task of the `claude --bg` backend keeps its journal in the store without any SDK
/// dispatch: it commits with no launch intent or binding, and nothing can dispatch to it.
#[test]
fn a_claude_bg_execution_commits_without_intents_and_nothing_dispatches_to_it() {
    let mut fixture = Fixture::new();
    fixture.add_task("task");
    let path = fixture.directory.join("task");
    let mut tx = fixture.transaction();
    tx.create_without_text(&"task".into(), id("initial")).unwrap();
    tx.apply(&"task".into(), 0, "admit", claude_bg("task")).unwrap();
    let committed = tx.commit().unwrap();
    assert!(committed.permits.is_empty(), "no SDK offer for a claude --bg execution");
    let backend: String = fixture.connection.query_row("SELECT backend FROM lifecycle_executions WHERE task_id='task'", [], |r| r.get(0)).unwrap();
    assert_eq!(backend, "claude_bg");
    let mut tx = fixture.transaction();
    assert!(matches!(tx.stage_launch(&"task".into(), &local(&path), &test_binding()), Err(Error::NotDispatchable)));
    drop(tx);
    let mut tx = fixture.transaction();
    assert!(matches!(tx.bind_provider(&"task".into(), &test_binding()), Err(Error::NotDispatchable)));
    drop(tx);
    let refused = fixture.connection.execute("INSERT INTO lifecycle_dispatches(task_id,generation,input_id,kind,placement_kind,placement,status) VALUES('task',1,'initial','launch','local','/x','prepared')", []);
    assert!(refused.is_err(), "SQL refuses a dispatch to a claude --bg execution too");
}

/// An input the domain named without text gets the text an SDK execution is sent once, only
/// while it is pending for that execution; the SDK can never be offered one without it.
#[test]
fn an_input_without_text_is_given_its_text_once_before_any_sdk_dispatch() {
    let mut fixture = Fixture::new();
    fixture.add_task("task");
    let path = fixture.directory.join("task");
    let mut tx = fixture.transaction();
    tx.create_without_text(&"task".into(), id("initial")).unwrap();
    tx.apply(&"task".into(), 0, "admit", admit("node", "instance")).unwrap();
    assert!(matches!(tx.stage_launch(&"task".into(), &local(&path), &test_binding()), Err(Error::Database(_))));
    drop(tx);
    let mut tx = fixture.transaction();
    tx.create_without_text(&"task".into(), id("initial")).unwrap();
    tx.apply(&"task".into(), 0, "admit", admit("node", "instance")).unwrap();
    tx.give_input_text(&"task".into(), payload("initial")).unwrap();
    tx.give_input_text(&"task".into(), payload("initial")).unwrap();
    assert!(matches!(
        tx.give_input_text(&"task".into(), InputPayload::new(id("initial"), "Another text").unwrap()),
        Err(Error::InputConflict)
    ));
    drop(tx);
    let mut tx = fixture.transaction();
    tx.create_without_text(&"task".into(), id("initial")).unwrap();
    tx.apply(&"task".into(), 0, "admit", admit("node", "instance")).unwrap();
    tx.give_input_text(&"task".into(), payload("initial")).unwrap();
    tx.stage_launch(&"task".into(), &local(&path), &test_binding()).unwrap();
    let committed = tx.commit().unwrap();
    assert_eq!(committed.permits.len(), 1, "with its text the input is offered");
    assert!(fixture.connection.execute("UPDATE lifecycle_inputs SET body='Changed' WHERE task_id='task'", []).is_err(), "a text is never changed");
}

fn read_events(connection: &Connection) -> BTreeMap<TaskId, alondra_store::JournalTask<Event>> {
    alondra_store::read_journal(connection, &scope(), |_| true, |_, event, _| Ok::<_, alondra_store::Error>(event.clone())).unwrap()
}

fn pages_missed(connection: &Connection) -> i32 {
    let (mut current, mut peak) = (0, 0);
    let status = unsafe {
        rusqlite::ffi::sqlite3_db_status(connection.handle(), rusqlite::ffi::SQLITE_DBSTATUS_CACHE_MISS, &mut current, &mut peak, 1)
    };
    assert_eq!(status, rusqlite::ffi::SQLITE_OK);
    current
}

/// Tasks that run side by side store their events on the same pages. Rebuilding the domain reads
/// those pages once, in the order they are stored, rather than once per task through its index.
#[test]
fn the_journal_of_interleaved_tasks_is_read_in_one_pass_over_its_pages() {
    const TASKS: usize = 24;
    const ROUNDS: usize = 100;
    let mut fixture = Fixture::new();
    let tasks: Vec<TaskId> = (0..TASKS).map(|n| TaskId::from(format!("task-{n}").as_str())).collect();
    for (n, task) in tasks.iter().enumerate() {
        fixture.create(&task.0);
        let path = fixture.directory.join(&task.0);
        let mut tx = fixture.transaction();
        tx.apply(task, 0, "admit", admit("node", &format!("instance-{n}"))).unwrap();
        tx.stage_launch(task, &local(&path), &test_binding()).unwrap();
        tx.commit().unwrap();
    }
    for round in 0..ROUNDS {
        let mut tx = fixture.transaction();
        for task in &tasks {
            tell(&mut tx, task, &format!("{}-told-{round}", task.0));
        }
        tx.commit().unwrap();
    }
    let pages: i32 = fixture.connection.query_row("PRAGMA page_count", [], |row| row.get(0)).unwrap();
    fixture.connection.execute_batch("PRAGMA cache_size=32").unwrap();
    pages_missed(&fixture.connection);
    let journal = read_events(&fixture.connection);
    let missed = pages_missed(&fixture.connection);
    assert_eq!(journal.len(), TASKS);
    assert!(journal.values().all(|task| task.entries.len() == ROUNDS + 1 && task.texts.len() == ROUNDS + 1));
    eprintln!("reading {TASKS} interleaved journals of {ROUNDS} tells missed {missed} pages of a {pages}-page database");
    assert!(missed < pages, "reading the journal missed {missed} pages of a {pages}-page database: each task walked the whole table");
}

/// What the daemon reads: every task's journal, with its events in order.
#[test]
fn the_journal_reads_every_task_with_its_events() {
    let mut fixture = Fixture::new();
    fixture.add_task("task");
    let _path = fixture.directory.join("task");
    let mut tx = fixture.transaction();
    tx.create_without_text(&"task".into(), id("initial")).unwrap();
    tx.apply(&"task".into(), 0, "admit", claude_bg("task")).unwrap();
    tx.commit().unwrap();
    let journal = read_events(&fixture.connection);
    assert_eq!(journal.len(), 1);
    let task = &journal[&"task".into()];
    assert_eq!(task.initial, id("initial"));
    assert_eq!(task.entries, vec![claude_bg("task")]);
    assert!(task.texts.is_empty(), "the claude --bg input has no text");
}

/// A launch whose host ended after taking it: its send is uncertain and its input pending.
fn uncertain_launch(fixture: &mut Fixture) -> ExecutionStamp {
    let owner = crashed_claim(fixture, b"framed command");
    let stamp = owner.execution().clone();
    let intent = fixture.transaction().unresolved_commands(&"task".into()).unwrap()[0].intent_id;
    let mut tx = fixture.transaction();
    tx.reserve_owner(&stamp, 1).unwrap();
    let adopted = tx.commit().unwrap().owners.pop().unwrap();
    let mut tx = fixture.transaction();
    tx.resolve_dispatch(&stamp, intent, adopted.generation(), DispatchReceipt::Uncertain).unwrap();
    tx.commit().unwrap();
    stamp
}

fn cancel_with_unresolved_send(fixture: &mut Fixture, stamp: &ExecutionStamp) -> (Revision, Event) {
    let mut tx = fixture.transaction();
    tell(&mut tx, &"task".into(), "waiting");
    let revision = tx.load(&"task".into()).unwrap().revision();
    tx.apply(&"task".into(), revision, "cancel", Event::Finish {
        intent: FinishIntent::Cancel, cleanup: op("cleanup"), post_merge: None,
    }).unwrap();
    tx.apply(&"task".into(), revision + 1, "cleanup-ended", Event::DrainObserved {
        obligation: DrainObligation::Cleanup(op("cleanup")),
    }).unwrap();
    tx.commit().unwrap();
    (revision + 2, Event::DrainObserved { obligation: DrainObligation::Execution(stamp.instance().clone()) })
}

#[test]
fn cancellation_preserves_uncertainty_and_reopens_without_an_old_dispatch_blocking() {
    let mut fixture = Fixture::new();
    let stamp = uncertain_launch(&mut fixture);
    let (revision, ended) = cancel_with_unresolved_send(&mut fixture, &stamp);
    // Losing this transaction before commit leaves exactly the same ending to retry.
    {
        let mut tx = fixture.transaction();
        tx.apply(&"task".into(), revision, "execution-ended", ended.clone()).unwrap();
    }
    fixture.connection = Connection::open(fixture.directory.join("domain.db")).unwrap();
    fixture.connection.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    for replay in [false, true] {
        let mut tx = fixture.transaction();
        assert_eq!(tx.apply(&"task".into(), revision, "execution-ended", ended.clone()).unwrap().replayed, replay);
        assert_eq!(tx.load(&"task".into()).unwrap().phase(), TaskPhase::Cancelled);
        let unresolved = tx.unresolved(&"task".into()).unwrap();
        assert_eq!(unresolved.len(), 1);
        assert!(unresolved[0].uncertain_receipt);
        let committed = tx.commit().unwrap();
        assert!(committed.permits.is_empty());
    }
    fixture.connection = Connection::open(fixture.directory.join("domain.db")).unwrap();
    fixture.connection.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    let directory = fixture.directory.join("task");
    let mut tx = fixture.transaction();
    tx.put_input(&"task".into(), payload("reopened")).unwrap();
    let revision = tx.load(&"task".into()).unwrap().revision();
    tx.apply(&"task".into(), revision, "reopen", Event::Reopen { input: id("reopened") }).unwrap();
    tx.apply(&"task".into(), revision + 1, "admit-again", admit("node", "next-instance")).unwrap();
    tx.stage_launch(&"task".into(), &local(&directory), &test_binding()).unwrap();
    let permit = tx.commit().unwrap().permits.pop().unwrap();
    assert_eq!(permit.execution().generation(), 2);
    let mut tx = fixture.transaction();
    tx.claim(permit).unwrap();
    let attempt = tx.commit().unwrap().attempts.pop().unwrap();
    let mut tx = fixture.transaction();
    tx.record_receipt(attempt, DispatchReceipt::Uncertain).unwrap();
    assert_eq!(tx.unresolved(&"task".into()).unwrap().len(), 2, "both generations remain auditable");
    tx.commit().unwrap();
    fixture.runtime("task", RuntimeFact::ResourceAvailable);
    fixture.runtime("task", RuntimeFact::TurnStarted { turn: TurnId::new("next-turn").unwrap(), trigger: Trigger::Input(id("reopened")) });
    fixture.card("task", "recovery");
    fixture.runtime("task", RuntimeFact::ResourceReleased { problem_card: "recovery".into() });
    let mut tx = fixture.transaction();
    tx.put_input(&"task".into(), payload("continuation")).unwrap();
    let revision = tx.load(&"task".into()).unwrap().revision();
    assert!(matches!(tx.apply(&"task".into(), revision, "retire", Event::RetireReleasedExecution {
        problem_card: "recovery".into(), input: id("continuation"),
    }), Err(Error::UnresolvedDispatch)), "new uncertainty still blocks replacing its execution");
}

#[test]
fn cancellation_does_not_bypass_an_unreceipted_claim() {
    let mut fixture = Fixture::new();
    let owner = crashed_claim(&mut fixture, b"command still claimed");
    let (revision, ended) = cancel_with_unresolved_send(&mut fixture, owner.execution());
    let mut tx = fixture.transaction();
    assert!(matches!(tx.apply(&"task".into(), revision, "execution-ended", ended), Err(Error::UnresolvedDispatch)));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
}

#[test]
fn cancellation_does_not_bypass_a_claimed_control() {
    let mut fixture = Fixture::new();
    let stamp = running_sdk(&mut fixture, &control_binding(every_control()));
    let permit = request(&mut fixture, "status", Control::ReadMcpStatus).unwrap().control_permits.pop().unwrap();
    let mut tx = fixture.transaction();
    assert!(tx.claim_control(permit).unwrap());
    tx.commit().unwrap();
    let (revision, ended) = cancel_with_unresolved_send(&mut fixture, &stamp);
    let mut tx = fixture.transaction();
    assert!(matches!(tx.apply(&"task".into(), revision, "execution-ended", ended), Err(Error::UnresolvedDispatch)));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    assert_eq!(control_status(&fixture, "status"), "claimed");
    assert_eq!(fixture.transaction().load(&"task".into()).unwrap().cancelled_through_generation(), 0);
}

#[test]
fn completing_a_task_does_not_hide_an_uncertain_dispatch() {
    let mut fixture = Fixture::new();
    let stamp = uncertain_launch(&mut fixture);
    fixture.runtime("task", RuntimeFact::ResourceAvailable);
    fixture.runtime("task", RuntimeFact::TurnStarted { turn: TurnId::new("turn").unwrap(), trigger: Trigger::Input(id("initial")) });
    fixture.connection.execute("INSERT INTO interactions(id,scope_kind,task_id,author_kind,recipient_kind,body,blocking,kind,revision,ordering,is_final,withdrawn,card) VALUES('delivery','task','task','system','user','Result',0,'delivery',0,0,0,0,'{\"kind\":\"provide\",\"need\":\"Review\"}')", []).unwrap();
    let mut tx = fixture.transaction();
    let mut revision = tx.load(&"task".into()).unwrap().revision();
    for (command, event) in [
        ("present", Event::Present { delivery: "delivery".into() }),
        ("accept", Event::Accept { delivery: "delivery".into(), merge: None }),
        ("finish", Event::Finish { intent: FinishIntent::Complete, cleanup: op("cleanup"), post_merge: None }),
        ("cleaned", Event::DrainObserved { obligation: DrainObligation::Cleanup(op("cleanup")) }),
    ] {
        tx.apply(&"task".into(), revision, command, event).unwrap();
        revision += 1;
    }
    assert!(matches!(tx.apply(&"task".into(), revision, "ended", Event::DrainObserved {
        obligation: DrainObligation::Execution(stamp.instance().clone()),
    }), Err(Error::UnresolvedDispatch)));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
}

#[test]
fn optional_native_metadata_absence_keeps_real_errors_strict() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let stamp = fixture.launch("task").execution().clone();
    let tx = fixture.transaction();
    assert!(tx.find_adapter_inputs(&stamp, &[b"native-command".to_vec()]).unwrap().is_none());
    tx.commit().unwrap();
    let tx = fixture.transaction();
    assert!(matches!(tx.lookup_adapter_inputs(&stamp, &[b"native-command".to_vec()]), Err(Error::MissingAdapterInput)));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let tx = fixture.transaction();
    assert!(matches!(tx.find_adapter_inputs(&stamp, &vec![b"key".to_vec(); 65]), Err(Error::MetadataCapacity)));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
    let tx = fixture.transaction();
    tx.connection.execute_batch("DROP TABLE provider_input_metadata").unwrap();
    assert!(matches!(tx.find_adapter_inputs(&stamp, &[b"key".to_vec()]), Err(Error::Database(_))));
    assert!(matches!(tx.commit(), Err(Error::Poisoned)));
}

#[test]
fn retention_keeps_the_command_and_input_of_a_cancelled_uncertain_dispatch() {
    let mut fixture = Fixture::new();
    let stamp = uncertain_launch(&mut fixture);
    let (revision, ended) = cancel_with_unresolved_send(&mut fixture, &stamp);
    let mut tx = fixture.transaction();
    tx.apply(&"task".into(), revision, "execution-ended", ended).unwrap();
    tx.commit().unwrap();
    fixture.connection.execute("UPDATE tasks SET state='cancelled' WHERE id='task'", []).unwrap();
    let retained = retain(&mut fixture);
    assert_eq!((retained.commands_removed, retained.texts_released), (0, 1),
        "the uncertain command and text remain; only the never-claimed input releases its text");
    assert_eq!(fixture.connection.query_row("SELECT bytes FROM provider_commands", [], |r| r.get::<_, Vec<u8>>(0)).unwrap(), b"framed command");
    assert_eq!(fixture.connection.query_row("SELECT body FROM lifecycle_inputs WHERE input_id='initial'", [], |r| r.get::<_, String>(0)).unwrap(), "Full prompt for initial");
    assert_eq!(retain(&mut fixture), EvidenceRetention::default());
}
fn decide(fixture: &mut Fixture, command: &str, event: Event) -> Committed {
    let mut tx = fixture.transaction();
    let revision = tx.load(&"task".into()).unwrap().revision();
    tx.apply(&"task".into(), revision, command, event).unwrap();
    tx.commit().unwrap()
}

#[test]
fn a_doubtful_send_holds_every_later_send_until_the_user_sends_the_same_text_again() {
    let mut fixture = Fixture::new();
    uncertain_launch(&mut fixture);
    fixture.card("task", "doubt");
    let committed = decide(&mut fixture, "doubt", Event::DoubtHandoff { card: "doubt".into(), input: id("initial") });
    assert!(committed.permits.is_empty(), "nothing goes while the user decides");
    let mut tx = fixture.transaction();
    let revision = tx.load(&"task".into()).unwrap().revision();
    tx.put_input(&"task".into(), InputPayload::new(id("again"), "Fixture prompt").unwrap()).unwrap();
    tx.apply(&"task".into(), revision, "settle", Event::SettleHandoff { card: "doubt".into(), resend: Some(id("again")), unheard_card: "unheard".into() }).unwrap();
    tx.settle_card(&"task".into(), &"doubt".into(), CardSettlement::Answer(CardAnswer(r#"{"option_id":"resend"}"#.into()))).unwrap();
    tx.stage_input(&"task".into(), &id("again")).unwrap();
    let mut committed = tx.commit().unwrap();
    assert_eq!(committed.permits.iter().map(|permit| permit.input().clone()).collect::<Vec<_>>(), [id("again")],
        "the message sent again starts the session the ended host never reported");
    assert!(fixture.transaction().unresolved(&"task".into()).unwrap().is_empty(), "the uncertain send no longer holds the task");
    fixture.transaction().claim(committed.permits.pop().unwrap()).expect("it is claimed before the session opens");
}

/// A launch whose host ended with it in doubt, before its session opened: sent again by itself, the
/// resend is what opens the session, so it goes though the session is not open yet.
#[test]
fn a_doubtful_launch_sent_again_opens_the_session_that_never_opened() {
    let mut fixture = Fixture::new();
    uncertain_launch(&mut fixture);
    let mut tx = fixture.transaction();
    assert_eq!(tx.load(&"task".into()).unwrap().resource(), Some(ResourceEvidence::Reserved));
    let revision = tx.load(&"task".into()).unwrap().revision();
    tx.put_input(&"task".into(), InputPayload::new(id("again"), "Fixture prompt").unwrap()).unwrap();
    tx.apply(&"task".into(), revision, "resend", Event::ResendDoubtful { input: id("initial"), resend: id("again") }).unwrap();
    tx.stage_input(&"task".into(), &id("again")).unwrap();
    let permit = tx.commit().unwrap().permits.pop().expect("the resend is issued");
    assert_eq!(permit.input(), &id("again"));
    let mut tx = fixture.transaction();
    tx.claim(permit).expect("the resend is claimed before the session opens");
}

#[test]
fn only_a_handed_or_uncertain_send_can_be_doubted_and_only_the_users_word_releases_it() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    fixture.launch("task");
    let mut tx = fixture.transaction();
    let revision = tx.load(&"task".into()).unwrap().revision();
    assert!(matches!(
        tx.apply(&"task".into(), revision, "doubt", Event::DoubtHandoff { card: "doubt".into(), input: id("initial") }),
        Err(Error::InvalidInput)
    ), "a send that never left is not in doubt");
    drop(tx);

    let mut fixture = Fixture::new();
    uncertain_launch(&mut fixture);
    fixture.card("task", "doubt");
    decide(&mut fixture, "doubt", Event::DoubtHandoff { card: "doubt".into(), input: id("initial") });
    assert_eq!(fixture.transaction().unresolved(&"task".into()).unwrap().len(), 1, "a doubt alone settles nothing");
    let mut tx = fixture.transaction();
    let revision = tx.load(&"task".into()).unwrap().revision();
    tx.apply(&"task".into(), revision, "cancel", Event::Finish { intent: FinishIntent::Cancel, cleanup: OperationId::new("cleanup").unwrap(), post_merge: None }).unwrap();
    tx.settle_card(&"task".into(), &"doubt".into(), CardSettlement::Withdraw).unwrap();
    tx.commit().unwrap();
    assert!(fixture.transaction().unresolved(&"task".into()).unwrap().is_empty(), "cancelling is the user's word on it");
}

// A later reply never overtakes one whose handoff is in doubt: while the user decides about the
// first, the second gets no permit; once the first is taken as received, the second goes.
#[test]
fn a_later_reply_waits_behind_a_doubtful_one_until_the_user_settles_it() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    drop(fixture.launch("task"));
    fixture.runtime("task", RuntimeFact::ResourceAvailable);
    fixture.runtime("task", RuntimeFact::TurnStarted { turn: TurnId::new("turn").unwrap(), trigger: Trigger::Input(id("initial")) });
    for card in ["question-first", "question-second", "doubt"] {
        fixture.card("task", card);
    }
    let task = TaskId::from("task");
    let mut tx = fixture.transaction();
    tx.apply(&task, 3, "ask-first", Event::Ask { card: "question-first".into() }).unwrap();
    tx.apply(&task, 4, "ask-second", Event::Ask { card: "question-second".into() }).unwrap();
    for (revision, card, input) in [(5, "question-first", "reply-first"), (6, "question-second", "reply-second")] {
        tx.put_input(&task, payload(input)).unwrap();
        tx.apply(&task, revision, input, Event::Answer { card: card.into(), input: id(input) }).unwrap();
        tx.settle_card(&task, &card.into(), CardSettlement::Answer(CardAnswer::from_object(serde_json::Map::new()).unwrap())).unwrap();
    }
    tx.stage_input(&task, &id("reply-first")).unwrap();
    tx.stage_input(&task, &id("reply-second")).unwrap();
    let first = tx.commit().unwrap().permits.pop().unwrap();
    let mut tx = fixture.transaction();
    tx.claim(first).unwrap();
    let first = tx.commit().unwrap().attempts.pop().unwrap();
    let mut tx = fixture.transaction();
    tx.record_receipt(first, DispatchReceipt::Handed).unwrap();
    tx.apply(&task, 7, "doubt", Event::DoubtHandoff { card: "doubt".into(), input: id("reply-first") }).unwrap();
    assert!(tx.commit().unwrap().permits.is_empty(), "the second reply waits while the first is in doubt");
    let mut tx = fixture.transaction();
    tx.apply(&task, 8, "settle", Event::SettleHandoff { card: "doubt".into(), resend: None, unheard_card: "unheard".into() }).unwrap();
    tx.settle_card(&task, &"doubt".into(), CardSettlement::Answer(CardAnswer::from_object(serde_json::Map::new()).unwrap())).unwrap();
    let permits = tx.commit().unwrap().permits;
    assert_eq!(permits.iter().map(|permit| permit.input().clone()).collect::<Vec<_>>(), [id("reply-second")]);
}

#[test]
fn a_transaction_replays_each_task_once_and_reads_its_own_applies() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let path = fixture.directory.join("task");
    let before = measure::counts();
    let mut tx = fixture.transaction();
    let held = tx.load(&"task".into()).unwrap();
    tx.apply(&"task".into(), 0, "admit", admit("node", "instance"))
        .unwrap();
    assert_eq!(held.revision(), 0, "an aggregate read before the apply stays as it was read");
    drop(held);
    let admitted = tx.load(&"task".into()).unwrap();
    assert_eq!(
        (admitted.revision(), admitted.execution().is_some()),
        (1, true),
        "a read after the apply sees the apply"
    );
    drop(admitted);
    tx.stage_launch(&"task".into(), &local(&path), &test_binding())
        .unwrap();
    tx.commit().unwrap();
    assert_eq!(
        (measure::counts() - before).aggregate_loads,
        2,
        "one replay before the apply, one for the apply that found the aggregate still held, none for the reads and the commit after it"
    );

    let before = measure::counts();
    let mut tx = fixture.transaction();
    assert_eq!(tx.load(&"task".into()).unwrap().revision(), 1, "the next transaction reads what the last one committed");
    let launched = tx.load(&"task".into()).unwrap();
    let (stamp, cursor) = (launched.execution().unwrap().clone(), launched.cursor().unwrap() + 1);
    drop(launched);
    tx.apply(
        &"task".into(),
        1,
        "fact-1",
        Event::Runtime { stamp, cursor, fact: RuntimeFact::ResourceAvailable },
    )
    .unwrap();
    assert_eq!(tx.load(&"task".into()).unwrap().revision(), 2);
    drop(tx);
    assert_eq!(
        measure::Counts { input_checks: 0, schema_verifications: 0, schema_queries: 0, ..measure::counts() - before },
        measure::Counts { transactions: 1, aggregate_loads: 1, event_decodes: 1, ..Default::default() },
        "a transaction replays the journal of the task it touches once"
    );

    let tx = fixture.transaction();
    assert_eq!(
        tx.load(&"task".into()).unwrap().revision(),
        1,
        "an apply rolled back with its transaction is not read by the next one"
    );
}

#[test]
fn a_replay_looks_up_each_stored_input_once_however_long_it_stays_pending() {
    const TOLD: usize = 400;
    let mut fixture = Fixture::new();
    fixture.create("task");
    fixture.launch("task");
    let task: TaskId = "task".into();
    let mut tx = fixture.transaction();
    for told in 0..TOLD {
        let input = format!("told-{told}");
        tx.put_input(&task, payload(&input)).unwrap();
        let revision = tx.load(&task).unwrap().revision();
        tx.apply(&task, revision, &input, Event::Tell { input: id(&input), answers: None }).unwrap();
        tx.stage_input(&task, &id(&input)).unwrap();
    }
    tx.commit().unwrap();
    let stored = u64::try_from(TOLD + 1).unwrap();

    let before = measure::counts();
    let journal = read_events(&fixture.connection);
    let read = measure::counts() - before;
    assert_eq!(journal[&task].entries.len(), TOLD + 1);
    assert!(
        read.input_checks <= stored,
        "reading the journal at startup looked up {} inputs for {stored} stored ones",
        read.input_checks
    );

    let before = measure::counts();
    let tx = fixture.transaction();
    assert_eq!(tx.load(&task).unwrap().pending_inputs().len(), TOLD + 1);
    drop(tx);
    let replayed = measure::counts() - before;
    assert!(
        replayed.input_checks <= stored,
        "replaying the task looked up {} inputs for {stored} stored ones",
        replayed.input_checks
    );
}

#[test]
fn a_transaction_looks_up_each_input_once_however_many_writes_it_makes_on_the_task() {
    const TOLD: usize = 400;
    let mut fixture = Fixture::new();
    fixture.create("task");
    fixture.launch("task");
    let task: TaskId = "task".into();
    let before = measure::counts();
    let mut tx = fixture.transaction();
    for told in 0..TOLD {
        let input = format!("told-{told}");
        tx.put_input(&task, payload(&input)).unwrap();
        let revision = tx.load(&task).unwrap().revision();
        tx.apply(&task, revision, &input, Event::Tell { input: id(&input), answers: None }).unwrap();
        tx.stage_input(&task, &id(&input)).unwrap();
    }
    tx.commit().unwrap();
    let written = measure::counts() - before;
    let stored = u64::try_from(TOLD + 1).unwrap();
    assert!(
        written.input_checks <= stored,
        "writing {TOLD} tells in one transaction looked up {} inputs for {stored} stored ones",
        written.input_checks
    );

    let tx = fixture.transaction();
    tx.load(&task).unwrap();
    let loaded = measure::counts();
    for _ in 0..3 {
        assert_eq!(tx.load(&task).unwrap().pending_inputs().len(), TOLD + 1);
    }
    assert_eq!(
        (measure::counts() - loaded).input_checks,
        0,
        "reading a task this transaction already replayed looks up none of its inputs again"
    );
}

fn tamper_after_a_read(
    through_inspect: bool,
    tamper: impl FnOnce(&Connection),
) -> Result<std::sync::Arc<TaskLifecycle>> {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let path = fixture.directory.join("task");
    let mut tx = fixture.transaction();
    tx.apply(&"task".into(), 0, "admit", admit("node", "instance"))
        .unwrap();
    tx.stage_launch(&"task".into(), &local(&path), &test_binding())
        .unwrap();
    tx.commit().unwrap();
    let tx = fixture.transaction();
    assert_eq!(tx.load(&"task".into()).unwrap().pending_inputs(), vec![&id("initial")]);
    let connection = tx.connection;
    if through_inspect {
        tx.inspect(|| {
            tamper(connection);
            Ok::<_, Error>(())
        })
        .unwrap();
    } else {
        tamper(connection);
    }
    tx.load(&"task".into())
}

fn rewrite_the_first_event(connection: &Connection) {
    corrupt_while_guard_removed(connection, "lifecycle_event_immutable", || {
        connection
            .execute("UPDATE lifecycle_events SET event='{}' WHERE task_id='task' AND revision=1", [])
            .unwrap();
    });
}

fn rewrite_the_initial_input(connection: &Connection) {
    connection
        .execute_batch(
            "INSERT INTO lifecycle_inputs(task_id,input_id,body) VALUES('task','other','Another prompt');
             UPDATE lifecycle_tasks SET initial_input='other' WHERE task_id='task';",
        )
        .unwrap();
}

#[test]
fn an_event_rewritten_on_the_same_connection_is_replayed_and_refused() {
    assert!(
        tamper_after_a_read(false, rewrite_the_first_event).is_err(),
        "a journal the store did not write must not be read from an aggregate replayed before it"
    );
}

#[test]
fn a_journal_row_rewritten_without_a_schema_change_is_replayed() {
    let reread = tamper_after_a_read(false, rewrite_the_initial_input).unwrap();
    assert_eq!(
        reread.pending_inputs(),
        vec![&id("other")],
        "a journal write the store did not make must not leave an aggregate replayed before it"
    );
}

#[test]
fn a_journal_row_rewritten_inside_inspect_is_replayed() {
    let reread = tamper_after_a_read(true, rewrite_the_initial_input).unwrap();
    assert_eq!(
        reread.pending_inputs(),
        vec![&id("other")],
        "application work inside inspect must not leave an aggregate replayed before it"
    );
}

fn control_binding(capabilities: impl IntoIterator<Item = Capability>) -> ProviderBinding {
    ProviderBinding::new(
        "control-binding".into(),
        "fixture-driver".into(),
        "control-instance".into(),
        "fixture-config".into(),
        1,
        1,
        capabilities.into_iter().chain([Capability::OfferInput]).collect(),
        "fixture-credential".into(),
        1,
    )
    .unwrap()
}
fn every_control() -> [Capability; 5] {
    [Capability::Interrupt, Capability::SetModel, Capability::SetPermissionMode, Capability::McpStatus, Capability::Compact]
}
fn op(value: &str) -> OperationId {
    OperationId::new(value).unwrap()
}
/// An SDK task whose execution runs its root turn `root` under `binding`.
fn running_sdk(fixture: &mut Fixture, binding: &ProviderBinding) -> ExecutionStamp {
    fixture.create("task");
    let path = fixture.directory.join("task");
    let mut tx = fixture.transaction();
    tx.apply(&"task".into(), 0, "admit", admit("node", "instance")).unwrap();
    tx.stage_launch(&"task".into(), &local(&path), binding).unwrap();
    tx.commit().unwrap();
    fixture.runtime("task", RuntimeFact::ResourceAvailable);
    fixture.runtime("task", RuntimeFact::TurnStarted { turn: TurnId::new("root").unwrap(), trigger: Trigger::Input(id("initial")) });
    fixture.transaction().load(&"task".into()).unwrap().execution().unwrap().clone()
}
fn request(fixture: &mut Fixture, control: &str, kind: Control) -> alondra_store::Result<Committed> {
    let mut tx = fixture.transaction();
    let revision = tx.load(&"task".into())?.revision();
    tx.apply(&"task".into(), revision, &format!("control-{revision}"), Event::RequestControl { control: op(control), kind: kind.clone() })?;
    tx.stage_control(&"task".into(), &op(control), &kind)?;
    tx.commit()
}
fn control_status(fixture: &Fixture, control: &str) -> String {
    fixture.connection.query_row("SELECT status FROM lifecycle_controls WHERE control_id=?1", [control], |row| row.get(0)).unwrap()
}
fn owner(fixture: &mut Fixture, stamp: &ExecutionStamp) -> OwnerGrant {
    let mut tx = fixture.transaction();
    tx.reserve_owner(stamp, 0).unwrap();
    tx.commit().unwrap().owners.pop().unwrap()
}

/// The causal test of the controls: an operation the execution's binding does not permit is
/// refused with no effect at all, not even the domain's record of the request.
#[test]
fn a_control_the_binding_does_not_permit_is_refused_and_writes_nothing() {
    let mut fixture = Fixture::new();
    running_sdk(&mut fixture, &control_binding([]));
    let before = (fixture.count("lifecycle_events"), fixture.count("lifecycle_controls"), fixture.transaction().load(&"task".into()).unwrap().revision());
    for (control, kind) in [
        ("interrupt", Control::Interrupt { turn: Some(TurnId::new("root").unwrap()) }),
        ("model", Control::SetModel { model: "claude-opus".into() }),
        ("mode", Control::SetPermissionMode { mode: PermissionMode::Plan }),
        ("mcp", Control::ReadMcpStatus),
    ] {
        let mut tx = fixture.transaction();
        let revision = tx.load(&"task".into()).unwrap().revision();
        tx.apply(&"task".into(), revision, control, Event::RequestControl { control: op(control), kind: kind.clone() }).unwrap();
        assert!(matches!(tx.stage_control(&"task".into(), &op(control), &kind), Err(Error::UnsupportedCapability)), "{kind:?}");
        assert!(matches!(tx.commit(), Err(Error::Poisoned)));
        assert_eq!((fixture.count("lifecycle_events"), fixture.count("lifecycle_controls"), fixture.transaction().load(&"task".into()).unwrap().revision()), before, "{kind:?} left a trace");
    }
}

#[test]
fn a_control_is_permitted_claimed_recorded_and_receipted_once() {
    let mut fixture = Fixture::new();
    let binding = control_binding(every_control());
    let stamp = running_sdk(&mut fixture, &binding);
    let grant = owner(&mut fixture, &stamp);
    let kind = Control::SetModel { model: "claude-opus".into() };
    let mut committed = request(&mut fixture, "model", kind.clone()).unwrap();
    assert_eq!(committed.control_permits.len(), 1);
    let permit = committed.control_permits.pop().unwrap();
    assert_eq!((permit.control(), permit.execution()), (&op("model"), &stamp));
    assert_eq!(control_status(&fixture, "model"), "prepared");
    let mut tx = fixture.transaction();
    assert!(tx.claim_control(permit).unwrap());
    let mut committed = tx.commit().unwrap();
    assert!(committed.control_permits.is_empty(), "a claimed control is not offered again");
    let attempt = committed.control_attempts.pop().unwrap();
    assert_eq!((attempt.operation(), attempt.binding()), (&ControlOperation::Control(kind), &binding));
    assert_eq!(attempt.command_id(), format!("lifecycle-control-{}", attempt.id()).into());
    let mut tx = fixture.transaction();
    tx.record_owned_control(attempt, grant.generation(), CommandEvidence::new(b"set model".to_vec()).unwrap()).unwrap();
    let control = tx.commit().unwrap().control_commands.pop().unwrap();
    assert_eq!((control.bytes(), control.owner_generation()), (&b"set model"[..], grant.generation()));
    assert_eq!(fixture.count("provider_control_commands"), 1);
    let mut tx = fixture.transaction();
    tx.record_control_receipt(control, DispatchReceipt::Handed).unwrap();
    tx.commit().unwrap();
    assert_eq!(control_status(&fixture, "model"), "handed");
    let tx = fixture.transaction();
    assert_eq!(tx.load(&"task".into()).unwrap().turn(), Some(&TurnId::new("root").unwrap()), "a control changes nothing of the execution");
}

#[test]
fn the_same_control_is_staged_once_and_other_content_under_its_id_conflicts() {
    let mut fixture = Fixture::new();
    running_sdk(&mut fixture, &control_binding(every_control()));
    let kind = Control::SetPermissionMode { mode: PermissionMode::DontAsk };
    request(&mut fixture, "mode", kind.clone()).unwrap();
    let mut tx = fixture.transaction();
    tx.stage_control(&"task".into(), &op("mode"), &kind).unwrap();
    assert_eq!(tx.commit().unwrap().control_permits.len(), 1, "the prepared control is offered again, once");
    assert_eq!(fixture.count("lifecycle_controls"), 1);
    assert!(matches!(request(&mut fixture, "mode", Control::SetPermissionMode { mode: PermissionMode::Plan }), Err(Error::CommandConflict)));
    let mut tx = fixture.transaction();
    assert!(matches!(tx.stage_control(&"task".into(), &op("never-decided"), &Control::ReadMcpStatus), Err(Error::MissingIntent)), "only what the domain recorded is staged");
    drop(tx);
    assert_eq!(fixture.count("lifecycle_controls"), 1);
}

#[test]
fn adoption_rejects_claimed_controls_without_bytes_and_retains_recorded_ones() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let path = fixture.directory.join("task");
    let mut tx = fixture.transaction();
    tx.apply(&"task".into(), 0, "admit", admit("node", "instance")).unwrap();
    tx.stage_launch(&"task".into(), &local(&path), &control_binding(every_control())).unwrap();
    let permit = tx.commit().unwrap().permits.pop().unwrap();
    let stamp = permit.execution().clone();
    let grant = owner(&mut fixture, &stamp);
    let mut tx = fixture.transaction();
    tx.claim(permit).unwrap();
    let attempt = tx.commit().unwrap().attempts.pop().unwrap();
    let mut tx = fixture.transaction();
    tx.record_owned_command(attempt, grant.generation(), CommandEvidence::new(b"original input".to_vec()).unwrap()).unwrap();
    let command = tx.commit().unwrap().commands.pop().unwrap();
    let mut tx = fixture.transaction();
    tx.record_committed_receipt(command, DispatchReceipt::Uncertain).unwrap();
    tx.commit().unwrap();
    fixture.card("task", "doubt");
    decide(&mut fixture, "doubt", Event::DoubtHandoff { card: "doubt".into(), input: id("initial") });
    let mut tx = fixture.transaction();
    let revision = tx.load(&"task".into()).unwrap().revision();
    tx.put_input(&"task".into(), InputPayload::new(id("again"), payload("initial").text()).unwrap()).unwrap();
    tx.apply(&"task".into(), revision, "settle", Event::SettleHandoff { card: "doubt".into(), resend: Some(id("again")), unheard_card: "unheard".into() }).unwrap();
    tx.settle_card(&"task".into(), &"doubt".into(), CardSettlement::Answer(CardAnswer(r#"{"option_id":"resend"}"#.into()))).unwrap();
    tx.stage_input(&"task".into(), &id("again")).unwrap();
    tx.commit().unwrap();
    fixture.runtime("task", RuntimeFact::ResourceAvailable);
    assert!(fixture.transaction().load(&"task".into()).unwrap().turn().is_none(), "the resend has not started a turn, so its interrupts carry no turn id");
    // The real journal had two claimed interrupts with no provider_control_commands row.
    // A third claim with bytes must still be reconciled against the host, never discarded.
    let mut abandoned = vec![];
    for name in ["interrupt-400", "interrupt-453", "recorded"] {
        let permit = request(&mut fixture, name, Control::Interrupt { turn: None }).unwrap().control_permits
            .into_iter().find(|permit| permit.control() == &op(name)).unwrap();
        let mut tx = fixture.transaction();
        assert!(tx.claim_control(permit).unwrap());
        let attempt = tx.commit().unwrap().control_attempts.pop().unwrap();
        if name == "recorded" {
            let mut tx = fixture.transaction();
            tx.record_owned_control(attempt, grant.generation(), CommandEvidence::new(b"exact interrupt".to_vec()).unwrap()).unwrap();
            tx.commit().unwrap();
        } else {
            abandoned.push(attempt);
        }
    }
    fixture.runtime("task", RuntimeFact::HostEnded { unheard_card: "host-ended".into(), resume: None, stalled: false, by_alondra: false });
    assert!(fixture.transaction().unresolved(&"task".into()).unwrap().is_empty(), "the uncertain input was already settled, as in the real journal");
    let mut tx = fixture.transaction();
    tx.reserve_owner(&stamp, grant.generation()).unwrap();
    let controls = tx.unresolved_controls(&"task".into()).unwrap();
    let unrecorded = tx.unrecorded_controls(&"task".into()).unwrap();
    assert_eq!(unrecorded.len(), 2);
    assert_eq!(controls.len(), 1);
    let recorded = controls[0].id;
    let adopted = tx.commit().unwrap().owners.pop().unwrap();
    assert_eq!(control_status(&fixture, "interrupt-400"), "claimed", "ownership alone cannot discard a live host's request");
    assert_eq!(control_status(&fixture, "interrupt-453"), "claimed");
    {
        let mut tx = fixture.transaction();
        for id in &unrecorded {
            tx.resolve_control(&stamp, *id, adopted.generation(), DispatchReceipt::Rejected).unwrap();
        }
        // Failed retirement must preserve the claims for the next reconciliation.
    }
    assert_eq!(control_status(&fixture, "interrupt-400"), "claimed");
    let mut tx = fixture.transaction();
    for id in unrecorded {
        tx.resolve_control(&stamp, id, adopted.generation(), DispatchReceipt::Rejected).unwrap();
    }
    tx.commit().unwrap();
    assert_eq!(control_status(&fixture, "interrupt-400"), "rejected");
    assert_eq!(control_status(&fixture, "interrupt-453"), "rejected");
    assert_eq!(control_status(&fixture, "recorded"), "claimed");
    for attempt in abandoned {
        let mut tx = fixture.transaction();
        assert!(matches!(tx.record_owned_control(attempt, grant.generation(), CommandEvidence::new(b"late".to_vec()).unwrap()), Err(Error::StalePermit)));
    }
    let mut tx = fixture.transaction();
    tx.resolve_control(&stamp, recorded, adopted.generation(), DispatchReceipt::Rejected).unwrap();
    tx.commit().unwrap();
    let mut tx = fixture.transaction();
    let revision = tx.load(&"task".into()).unwrap().revision();
    tx.apply(&"task".into(), revision, "finish", Event::Finish { intent: FinishIntent::Cancel, cleanup: op("cleanup"), post_merge: None }).unwrap();
    tx.apply(&"task".into(), revision + 1, "cleanup-ended", Event::DrainObserved { obligation: DrainObligation::Cleanup(op("cleanup")) }).unwrap();
    let end = Event::DrainObserved { obligation: DrainObligation::Execution(stamp.instance().clone()) };
    tx.apply(&"task".into(), revision + 2, "execution-ended", end.clone()).unwrap();
    tx.commit().unwrap();
    assert_eq!(fixture.transaction().load(&"task".into()).unwrap().phase(), TaskPhase::Cancelled);
    let mut tx = fixture.transaction();
    assert!(tx.apply(&"task".into(), revision + 2, "execution-ended", end).unwrap().replayed);
    tx.commit().unwrap();
    let count: i64 = fixture.connection.query_row("SELECT count(*) FROM lifecycle_events WHERE task_id='task' AND command_id='execution-ended'", [], |row| row.get(0)).unwrap();
    assert_eq!(count, 1, "the affected execution ends exactly once");
}

#[test]
fn a_new_execution_revokes_prepared_controls_and_waits_for_claimed_ones() {
    let mut fixture = Fixture::new();
    let stamp = running_sdk(&mut fixture, &control_binding(every_control()));
    let permit = request(&mut fixture, "mcp", Control::ReadMcpStatus).unwrap().control_permits.pop().unwrap();
    let release = |fixture: &mut Fixture| {
        let mut tx = fixture.transaction();
        let revision = tx.load(&"task".into())?.revision();
        tx.put_input(&"task".into(), payload("requeue"))?;
        tx.apply(&"task".into(), revision, "release", Event::ExecutionReleased { input: id("requeue") })?;
        tx.commit()
    };
    let interrupt = request(&mut fixture, "interrupt", Control::Interrupt { turn: Some(TurnId::new("root").unwrap()) }).unwrap();
    let mut tx = fixture.transaction();
    let interrupt = interrupt.control_permits.into_iter().find(|permit| permit.control() == &op("interrupt")).unwrap();
    assert!(tx.claim_control(interrupt).unwrap());
    tx.commit().unwrap();
    assert!(matches!(release(&mut fixture), Err(Error::UnresolvedDispatch)), "a claimed control is resolved before the execution changes");
    let attempt_id: i64 = fixture.connection.query_row("SELECT id FROM lifecycle_controls WHERE control_id='interrupt'", [], |row| row.get(0)).unwrap();
    let grant = owner(&mut fixture, &stamp);
    let mut tx = fixture.transaction();
    tx.resolve_control(&stamp, attempt_id, grant.generation(), DispatchReceipt::Rejected).unwrap();
    tx.commit().unwrap();
    release(&mut fixture).unwrap();
    assert_eq!(control_status(&fixture, "mcp"), "revoked");
    let mut tx = fixture.transaction();
    assert!(matches!(tx.claim_control(permit), Err(Error::StalePermit)));
}

#[test]
fn an_interrupt_whose_turn_ended_is_revoked_instead_of_claimed() {
    let mut fixture = Fixture::new();
    running_sdk(&mut fixture, &control_binding(every_control()));
    let permit = request(&mut fixture, "interrupt", Control::Interrupt { turn: Some(TurnId::new("root").unwrap()) }).unwrap().control_permits.pop().unwrap();
    fixture.card("task", "unheard");
    fixture.runtime("task", RuntimeFact::TurnEnded { turn: TurnId::new("root").unwrap(), unheard_card: "unheard".into(), wake: None, awaits: None, stalled: false });
    let mut tx = fixture.transaction();
    assert!(!tx.claim_control(permit).unwrap(), "nothing runs to interrupt");
    let committed = tx.commit().unwrap();
    assert!(committed.control_attempts.is_empty() && committed.control_permits.is_empty());
    assert_eq!(control_status(&fixture, "interrupt"), "revoked");
}

// The wait for background work to wake Claude is interrupted without a turn, and that interrupt
// still reaches the host: before, the store revoked it as if nothing ran.
#[test]
fn an_interrupt_of_the_wait_for_background_work_is_claimed() {
    let mut fixture = Fixture::new();
    running_sdk(&mut fixture, &control_binding(every_control()));
    fixture.runtime("task", RuntimeFact::WorkStarted { turn: TurnId::new("root").unwrap(), work: WorkId::new("child").unwrap() });
    fixture.card("task", "unheard");
    fixture.runtime("task", RuntimeFact::TurnEnded { turn: TurnId::new("root").unwrap(), unheard_card: "unheard".into(), wake: None, awaits: None, stalled: false });
    fixture.runtime("task", RuntimeFact::WorkEnded { work: WorkId::new("child").unwrap(), continuation: ContinuationId::new("wake").unwrap() });
    assert_eq!(fixture.transaction().load(&"task".into()).unwrap().activity(), ActivityView::Continuation);
    let permit = request(&mut fixture, "interrupt", Control::Interrupt { turn: None }).unwrap().control_permits.pop().unwrap();
    let mut tx = fixture.transaction();
    assert!(tx.claim_control(permit).unwrap(), "the interrupt goes to the host");
    assert_eq!(tx.commit().unwrap().control_attempts.len(), 1);
}

#[test]
fn an_adopting_owner_reconciles_a_recorded_control_under_its_own_generation() {
    let mut fixture = Fixture::new();
    let stamp = running_sdk(&mut fixture, &control_binding(every_control()));
    let grant = owner(&mut fixture, &stamp);
    let permit = request(&mut fixture, "mode", Control::SetPermissionMode { mode: PermissionMode::Default }).unwrap().control_permits.pop().unwrap();
    let mut tx = fixture.transaction();
    tx.claim_control(permit).unwrap();
    let attempt = tx.commit().unwrap().control_attempts.pop().unwrap();
    let mut tx = fixture.transaction();
    tx.record_owned_control(attempt, grant.generation(), CommandEvidence::new(b"framed control".to_vec()).unwrap()).unwrap();
    tx.commit().unwrap();
    let unresolved = fixture.transaction().unresolved_controls(&"task".into()).unwrap();
    assert_eq!(unresolved.len(), 1);
    assert_eq!(unresolved[0].command, b"framed control");
    let mut tx = fixture.transaction();
    tx.reserve_owner(&stamp, grant.generation()).unwrap();
    let adopted = tx.commit().unwrap().owners.pop().unwrap();
    let mut tx = fixture.transaction();
    assert!(matches!(tx.resolve_control(&stamp, unresolved[0].id, grant.generation(), DispatchReceipt::Handed), Err(Error::StaleOwner)));
    drop(tx);
    let mut tx = fixture.transaction();
    tx.resolve_control(&stamp, unresolved[0].id, adopted.generation(), DispatchReceipt::Handed).unwrap();
    tx.commit().unwrap();
    assert!(fixture.transaction().unresolved_controls(&"task".into()).unwrap().is_empty());
    assert_eq!(control_status(&fixture, "mode"), "handed");
    let mut tx = fixture.transaction();
    assert!(matches!(tx.resolve_control(&stamp, unresolved[0].id, adopted.generation(), DispatchReceipt::Handed), Err(Error::StalePermit)));
}

#[test]
fn compaction_is_an_input_staged_only_when_the_binding_can_compact() {
    for (binding, permitted) in [(control_binding([Capability::Interrupt]), false), (control_binding(every_control()), true)] {
        let mut fixture = Fixture::new();
        running_sdk(&mut fixture, &binding);
        fixture.card("task", "unheard");
        fixture.runtime("task", RuntimeFact::TurnEnded { turn: TurnId::new("root").unwrap(), unheard_card: "unheard".into(), wake: None, awaits: None, stalled: false });
        let before = (fixture.count("lifecycle_events"), fixture.count("lifecycle_dispatches"));
        let mut tx = fixture.transaction();
        let revision = tx.load(&"task".into()).unwrap().revision();
        tx.put_input(&"task".into(), InputPayload::new(id("compact"), "/compact").unwrap()).unwrap();
        tx.apply(&"task".into(), revision, "compact", Event::Compact { input: id("compact") }).unwrap();
        if !permitted {
            assert!(matches!(tx.stage_compaction(&"task".into(), &id("compact")), Err(Error::UnsupportedCapability)));
            assert!(matches!(tx.commit(), Err(Error::Poisoned)));
            assert_eq!((fixture.count("lifecycle_events"), fixture.count("lifecycle_dispatches")), before);
            continue;
        }
        tx.stage_compaction(&"task".into(), &id("compact")).unwrap();
        let committed = tx.commit().unwrap();
        assert_eq!(committed.permits.iter().map(|permit| permit.input()).collect::<Vec<_>>(), vec![&id("compact")]);
        let tx = fixture.transaction();
        assert_eq!(tx.load(&"task".into()).unwrap().cards(), vec![(&InteractionId::from("unheard"), WaitReason::Unheard)], "the card stays");
    }
}

#[test]
fn new_capabilities_survive_registration_and_old_bindings_need_no_extra_row() {
    let mut fixture = Fixture::new();
    let binding = control_binding(every_control().into_iter().chain([Capability::Decisions, Capability::BackgroundWork]));
    let stamp = running_sdk(&mut fixture, &binding);
    assert_eq!(fixture.transaction().execution_binding(&stamp).unwrap(), binding);
    assert_eq!(fixture.count("provider_binding_controls"), 1);
    let mut fixture = Fixture::new();
    let stamp = running_sdk(&mut fixture, &control_binding([Capability::Interrupt]));
    assert_eq!(fixture.transaction().execution_binding(&stamp).unwrap(), control_binding([Capability::Interrupt]));
    assert_eq!(fixture.count("provider_binding_controls"), 0);
}

#[test]
fn control_evidence_only_moves_forward_and_is_never_deleted() {
    let mut fixture = Fixture::new();
    let stamp = running_sdk(&mut fixture, &control_binding(every_control()));
    let grant = owner(&mut fixture, &stamp);
    let permit = request(&mut fixture, "mcp", Control::ReadMcpStatus).unwrap().control_permits.pop().unwrap();
    let mut tx = fixture.transaction();
    tx.claim_control(permit).unwrap();
    let attempt = tx.commit().unwrap().control_attempts.pop().unwrap();
    let mut tx = fixture.transaction();
    tx.record_owned_control(attempt, grant.generation(), CommandEvidence::new(b"status".to_vec()).unwrap()).unwrap();
    tx.commit().unwrap();
    let c = &fixture.connection;
    for refused in [
        "UPDATE lifecycle_controls SET status='prepared',claimed_revision=NULL",
        "UPDATE lifecycle_controls SET status='revoked',claimed_revision=NULL",
        "UPDATE lifecycle_controls SET kind='interrupt'",
        "UPDATE lifecycle_controls SET control_id='other'",
        "DELETE FROM lifecycle_controls",
        "UPDATE provider_control_commands SET bytes=x'00'",
        "DELETE FROM provider_control_commands",
        "UPDATE provider_binding_controls SET capabilities=1",
        "DELETE FROM provider_binding_controls",
        "INSERT INTO lifecycle_controls(task_id,generation,control_id,kind,argument,status) VALUES('task',1,'mode','set_permission_mode','bypass_permissions','prepared')",
        "INSERT INTO lifecycle_controls(task_id,generation,control_id,kind,argument,status) VALUES('task',1,'mode','set_permission_mode',NULL,'prepared')",
        "INSERT INTO lifecycle_controls(task_id,generation,control_id,kind,argument,status) VALUES('task',1,'status','mcp_status','x','prepared')",
        "INSERT INTO lifecycle_controls(task_id,generation,control_id,kind,argument,status) VALUES('task',1,'model','set_model',NULL,'prepared')",
        "INSERT INTO lifecycle_controls(task_id,generation,control_id,kind,argument,status,claimed_revision) VALUES('task',1,'claimed','mcp_status',NULL,'prepared',3)",
    ] {
        assert!(c.execute(refused, []).is_err(), "{refused}");
    }
    c.execute("UPDATE lifecycle_controls SET status='uncertain'", []).unwrap();
    assert!(c.execute("UPDATE lifecycle_controls SET status='handed'", []).is_err(), "a receipt is final");
}

#[test]
fn a_claude_bg_execution_is_never_controlled() {
    let mut fixture = Fixture::new();
    fixture.add_task("task");
    let mut tx = fixture.transaction();
    tx.create_without_text(&"task".into(), id("initial")).unwrap();
    tx.apply(&"task".into(), 0, "admit", claude_bg("task")).unwrap();
    tx.commit().unwrap();
    fixture.runtime("task", RuntimeFact::ResourceAvailable);
    fixture.runtime("task", RuntimeFact::TurnStarted { turn: TurnId::new("root").unwrap(), trigger: Trigger::Input(id("initial")) });
    assert!(matches!(request(&mut fixture, "mcp", Control::ReadMcpStatus), Err(Error::NotDispatchable)));
    assert_eq!(fixture.count("lifecycle_controls"), 0);
    assert!(fixture.connection.execute("INSERT INTO lifecycle_controls(task_id,generation,control_id,kind,argument,status) VALUES('task',1,'mcp','mcp_status',NULL,'prepared')", []).is_err());
}

fn decisions() -> impl Iterator<Item = Capability> {
    every_control().into_iter().chain([Capability::Decisions])
}
fn bash_request(epoch: u64) -> DecisionRequest {
    DecisionRequest::new(format!("request-{epoch}"), Some(format!("toolu-{epoch}")), DecisionKind::Permission,
        format!(r#"{{"tool":"Bash","input":{{"command":"make test-{epoch}"}}}}"#).into_bytes()).unwrap()
}
/// Claude asks at `epoch`: the request is kept and its card is required, as the owner does it.
fn ask_decision(fixture: &mut Fixture, stamp: &ExecutionStamp, epoch: u64) -> InteractionId {
    let card = InteractionId(format!("decision-task-{}-{epoch}", stamp.generation()));
    fixture.card("task", &card.0);
    let mut tx = fixture.transaction();
    tx.put_decision_request(stamp, epoch, &bash_request(epoch)).unwrap();
    tx.commit().unwrap();
    fixture.runtime("task", RuntimeFact::Ask { card: card.clone(), callback: decision_callback(stamp.generation(), epoch), reason: WaitReason::Permission });
    card
}
/// The user decides `card` and the response is staged in the same commit.
fn decide_card(fixture: &mut Fixture, card: &InteractionId, epoch: u64, decision: Decision) -> alondra_store::Result<Committed> {
    let mut tx = fixture.transaction();
    let task: TaskId = "task".into();
    let revision = tx.load(&task)?.revision();
    tx.apply(&task, revision, &format!("decide-{revision}"), Event::Decide { card: card.clone(), decision: decision.clone() })?;
    tx.settle_card(&task, card, CardSettlement::Answer(CardAnswer::from_object(serde_json::Map::new()).unwrap()))?;
    tx.stage_response(&task, epoch, &decision)?;
    tx.commit()
}

#[test]
fn a_decision_request_is_kept_once_and_another_at_its_epoch_conflicts() {
    let mut fixture = Fixture::new();
    let stamp = running_sdk(&mut fixture, &control_binding(decisions()));
    let mut tx = fixture.transaction();
    tx.put_decision_request(&stamp, 3, &bash_request(3)).unwrap();
    tx.put_decision_request(&stamp, 3, &bash_request(3)).unwrap();
    tx.commit().unwrap();
    assert_eq!(fixture.count("lifecycle_decision_requests"), 1);
    let mut tx = fixture.transaction();
    assert!(matches!(tx.put_decision_request(&stamp, 3, &bash_request(4)), Err(Error::ObservationConflict)));
    drop(tx);
    for (tool_use, kind) in [(None, DecisionKind::Permission), (Some("toolu".to_owned()), DecisionKind::Elicitation)] {
        assert!(matches!(DecisionRequest::new("request".into(), tool_use, kind, b"{}".to_vec()), Err(Error::InvalidInput)), "{kind:?}");
    }
    assert!(matches!(DecisionRequest::new("request".into(), None, DecisionKind::Elicitation, vec![]), Err(Error::InvalidInput)));
    assert!(DecisionRequest::new("request".into(), None, DecisionKind::Elicitation, b"{}".to_vec()).is_ok());
}

#[test]
fn a_decided_response_is_staged_claimed_and_carries_its_request() {
    let mut fixture = Fixture::new();
    let binding = control_binding(decisions());
    let stamp = running_sdk(&mut fixture, &binding);
    let grant = owner(&mut fixture, &stamp);
    let card = ask_decision(&mut fixture, &stamp, 7);
    let decision = Decision::Deny { message: "The user denied it".into() };
    let mut committed = decide_card(&mut fixture, &card, 7, decision.clone()).unwrap();
    let permit = committed.control_permits.pop().unwrap();
    assert_eq!(permit.control().as_str(), decision_callback(stamp.generation(), 7).as_str());
    let mut tx = fixture.transaction();
    assert!(tx.claim_control(permit).unwrap());
    let attempt = tx.commit().unwrap().control_attempts.pop().unwrap();
    let ControlOperation::Respond(response) = attempt.operation() else { panic!("a response: {:?}", attempt.operation()) };
    assert_eq!((response.epoch(), response.request(), response.decision()), (7, &bash_request(7), &decision));
    let mut tx = fixture.transaction();
    tx.record_owned_control(attempt, grant.generation(), CommandEvidence::new(b"respond".to_vec()).unwrap()).unwrap();
    let control = tx.commit().unwrap().control_commands.pop().unwrap();
    let mut tx = fixture.transaction();
    tx.record_control_receipt(control, DispatchReceipt::Handed).unwrap();
    tx.commit().unwrap();
    assert_eq!(control_status(&fixture, decision_callback(stamp.generation(), 7).as_str()), "handed");
}

#[test]
fn a_policy_decision_is_staged_like_the_users() {
    let mut fixture = Fixture::new();
    let stamp = running_sdk(&mut fixture, &control_binding(decisions()));
    let mut tx = fixture.transaction();
    tx.put_decision_request(&stamp, 4, &bash_request(4)).unwrap();
    tx.commit().unwrap();
    let decision = Decision::Allow;
    let callback = decision_callback(stamp.generation(), 4);
    let mut tx = fixture.transaction();
    let aggregate = tx.load(&"task".into()).unwrap();
    let event = Event::Runtime { stamp: stamp.clone(), cursor: aggregate.cursor().unwrap() + 1, fact: RuntimeFact::AnsweredByPolicy { callback, decision: decision.clone() } };
    tx.apply(&"task".into(), aggregate.revision(), "policy", event).unwrap();
    tx.stage_response(&"task".into(), 4, &decision).unwrap();
    assert_eq!(tx.commit().unwrap().control_permits.len(), 1);
}

/// The causal test of a response's capability: a binding without decisions refuses it before
/// anything is written, the domain's decision included.
#[test]
fn a_response_the_binding_does_not_permit_is_refused_and_writes_nothing() {
    let mut fixture = Fixture::new();
    let stamp = running_sdk(&mut fixture, &control_binding(every_control()));
    let card = ask_decision(&mut fixture, &stamp, 2);
    let before = (fixture.count("lifecycle_events"), fixture.count("lifecycle_controls"));
    assert!(matches!(decide_card(&mut fixture, &card, 2, Decision::Allow), Err(Error::UnsupportedCapability)));
    assert_eq!((fixture.count("lifecycle_events"), fixture.count("lifecycle_controls")), before);
}

/// Only the decision the journal holds, for the request its callback asked at that epoch, is
/// staged: another decision, a stale epoch or a callback nobody decided write nothing.
#[test]
fn a_response_needs_the_decision_the_journal_holds_at_its_epoch() {
    let mut fixture = Fixture::new();
    let stamp = running_sdk(&mut fixture, &control_binding(decisions()));
    let first = ask_decision(&mut fixture, &stamp, 5);
    let _second = ask_decision(&mut fixture, &stamp, 6);
    let task: TaskId = "task".into();
    for (epoch, staged) in [(5, Decision::Deny { message: "No".into() }), (6, Decision::Allow), (4, Decision::Allow)] {
        let mut tx = fixture.transaction();
        let revision = tx.load(&task).unwrap().revision();
        tx.apply(&task, revision, "decide", Event::Decide { card: first.clone(), decision: Decision::Allow }).unwrap();
        assert!(matches!(tx.stage_response(&task, epoch, &staged), Err(Error::MissingIntent)), "epoch {epoch}: {staged:?}");
        drop(tx);
    }
    assert_eq!(fixture.count("lifecycle_controls"), 0);
    decide_card(&mut fixture, &first, 5, Decision::Allow).unwrap();
    let mut tx = fixture.transaction();
    tx.stage_response(&task, 5, &Decision::Allow).unwrap();
    assert!(matches!(tx.stage_response(&task, 5, &Decision::Deny { message: "No".into() }), Err(Error::MissingIntent)));
    drop(tx);
    assert_eq!(fixture.count("lifecycle_controls"), 1);
}

/// A response is sent only while its callback still waits for it: once the request was aborted
/// (an interrupt) or settled, the prepared response is revoked and claims nothing.
#[test]
fn a_response_whose_callback_is_over_is_revoked_instead_of_claimed() {
    for over in ["aborted", "settled"] {
        let mut fixture = Fixture::new();
        let stamp = running_sdk(&mut fixture, &control_binding(decisions()));
        let card = ask_decision(&mut fixture, &stamp, 8);
        let permit = decide_card(&mut fixture, &card, 8, Decision::Allow).unwrap().control_permits.pop().unwrap();
        let callback = decision_callback(stamp.generation(), 8);
        match over {
            "aborted" => fixture.runtime("task", RuntimeFact::CallbackAborted { callback, unheard_card: "unused".into() }),
            _ => fixture.runtime("task", RuntimeFact::CallbackSettled { callback, continuation: decision_continuation(stamp.generation(), 8) }),
        };
        let mut tx = fixture.transaction();
        assert!(!tx.claim_control(permit).unwrap(), "{over}: nothing waits for the response");
        let committed = tx.commit().unwrap();
        assert!(committed.control_attempts.is_empty(), "{over}");
        assert_eq!(control_status(&fixture, decision_callback(stamp.generation(), 8).as_str()), "revoked", "{over}");
    }
}

#[test]
fn decision_evidence_is_immutable_and_a_response_names_its_request() {
    let mut fixture = Fixture::new();
    let stamp = running_sdk(&mut fixture, &control_binding(decisions()));
    let card = ask_decision(&mut fixture, &stamp, 9);
    decide_card(&mut fixture, &card, 9, Decision::Allow).unwrap();
    let c = &fixture.connection;
    for refused in [
        "UPDATE lifecycle_decision_requests SET payload=x'00'",
        "DELETE FROM lifecycle_decision_requests",
        "UPDATE lifecycle_controls SET epoch=10",
        "UPDATE lifecycle_controls SET argument='{\"kind\":\"deny\",\"data\":{\"message\":\"No\"}}'",
        "INSERT INTO lifecycle_controls(task_id,generation,control_id,kind,argument,status) VALUES('task',1,'respond','respond','{}','prepared')",
        "INSERT INTO lifecycle_controls(task_id,generation,control_id,kind,argument,epoch,status) VALUES('task',1,'mode','set_permission_mode','plan',9,'prepared')",
        "INSERT INTO lifecycle_controls(task_id,generation,control_id,kind,argument,epoch,status) VALUES('task',1,'other','respond','not json',9,'prepared')",
        "INSERT INTO lifecycle_controls(task_id,generation,control_id,kind,argument,epoch,status) VALUES('task',1,'other','respond','{}',99,'prepared')",
        "INSERT INTO lifecycle_decision_requests(task_id,generation,epoch,request_id,tool_use_id,kind,payload) VALUES('task',1,20,'r','toolu','elicitation',x'7b7d')",
        "INSERT INTO lifecycle_decision_requests(task_id,generation,epoch,request_id,tool_use_id,kind,payload) VALUES('task',1,21,'r',NULL,'permission',x'7b7d')",
        "INSERT INTO lifecycle_decision_requests(task_id,generation,epoch,request_id,tool_use_id,kind,payload) VALUES('task',1,22,'r','toolu','approval',x'7b7d')",
    ] {
        assert!(c.execute(refused, []).is_err(), "{refused}");
    }
}

#[test]
fn a_claude_bg_execution_asks_for_no_decision() {
    let mut fixture = Fixture::new();
    fixture.add_task("task");
    let mut tx = fixture.transaction();
    tx.create_without_text(&"task".into(), id("initial")).unwrap();
    tx.apply(&"task".into(), 0, "admit", claude_bg("task")).unwrap();
    tx.commit().unwrap();
    let stamp = fixture.transaction().load(&"task".into()).unwrap().execution().unwrap().clone();
    let mut tx = fixture.transaction();
    assert!(matches!(tx.put_decision_request(&stamp, 1, &bash_request(1)), Err(Error::NotDispatchable)));
    drop(tx);
    assert!(fixture.connection.execute("INSERT INTO lifecycle_decision_requests(task_id,generation,epoch,request_id,tool_use_id,kind,payload) VALUES('task',1,1,'r','toolu','permission',x'7b7d')", []).is_err());
}

/// Puts back the narrower checks the two control tables had in `previous`, with every row they
/// hold, as a journal installed by an earlier release still has them.
fn narrow_to(fixture: &mut Fixture, previous: &str) {
    let tx = fixture.connection.transaction().unwrap();
    for name in ["provider_binding_controls", "lifecycle_controls"] {
        let start = previous.find(&format!("CREATE TABLE IF NOT EXISTS {name}(")).unwrap();
        let definition = &previous[start..start + previous[start..].find("\n);").unwrap() + 3];
        tx.execute_batch(&format!(
            "PRAGMA defer_foreign_keys=ON; CREATE TEMP TABLE kept AS SELECT * FROM main.{name}; DROP TABLE main.{name}; {definition} INSERT INTO main.{name} SELECT * FROM temp.kept; DROP TABLE temp.kept;"
        )).unwrap();
    }
    tx.execute_batch(include_str!("../src/controls.sql")).unwrap();
    tx.commit().unwrap();
}
fn controls_rows(fixture: &Fixture) -> Vec<String> {
    let mut rows = vec![];
    for sql in ["SELECT json_array(id,task_id,generation,control_id,kind,argument,epoch,status,claimed_revision) FROM lifecycle_controls ORDER BY id",
        "SELECT json_array(binding_id,capabilities) FROM provider_binding_controls ORDER BY binding_id"] {
        let mut statement = fixture.connection.prepare(sql).unwrap();
        rows.extend(statement.query_map([], |row| row.get::<_, String>(0)).unwrap().map(|row| row.unwrap()));
    }
    rows
}

#[test]
fn a_journal_from_before_the_mcp_controls_keeps_every_control_and_takes_the_new_ones() {
    let mut fixture = Fixture::new();
    running_sdk(&mut fixture, &control_binding(every_control()));
    request(&mut fixture, "mcp", Control::ReadMcpStatus).unwrap();
    narrow_to(&mut fixture, include_str!("../src/controls_before_mcp.sql"));
    let raw = |kind: &str| format!("INSERT INTO lifecycle_controls(task_id,generation,control_id,kind,argument,status) VALUES('task',1,'raw-{kind}','{kind}','linear','prepared')");
    assert!(fixture.connection.execute(&raw("mcp_sign_in"), []).is_err(), "the narrower check refuses an MCP sign-in");
    let before = controls_rows(&fixture);
    assert_eq!(before.len(), 2, "{before:?}");
    let tx = fixture.connection.transaction().unwrap();
    assert!(matches!(LifecycleTransaction::attach(tx, AuthorityScope::new("epoch".into()).unwrap()), Err(Error::UnsupportedJournalFormat)), "an old journal opens only once upgraded");
    let mut tx = fixture.connection.transaction().unwrap();
    LifecycleTransaction::upgrade(&mut tx).unwrap();
    tx.commit().unwrap();
    assert_eq!(controls_rows(&fixture), before, "every row is kept");
    fixture.transaction().commit().unwrap();
    assert!(fixture.connection.execute("DELETE FROM lifecycle_controls", []).is_err(), "the retained-evidence trigger is back");
    for kind in ["mcp_sign_in", "mcp_reconnect"] {
        fixture.connection.execute(&raw(kind), []).unwrap();
    }
    let mut tx = fixture.connection.transaction().unwrap();
    LifecycleTransaction::upgrade(&mut tx).unwrap();
    tx.commit().unwrap();
    assert_eq!(controls_rows(&fixture).len(), 4, "upgrading again changes nothing");
}

#[test]
fn a_journal_from_before_force_stop_keeps_every_control_and_takes_force_stops() {
    let mut fixture = Fixture::new();
    running_sdk(&mut fixture, &control_binding(every_control()));
    request(&mut fixture, "mcp", Control::ReadMcpStatus).unwrap();
    narrow_to(&mut fixture, include_str!("../src/controls_before_force_stop.sql"));
    let force_stop = |id: &str| format!("INSERT INTO lifecycle_controls(task_id,generation,control_id,kind,argument,status) VALUES('task',1,'{id}','force_stop','turn-1','prepared')");
    assert!(fixture.connection.execute(&force_stop("raw-before"), []).is_err(), "the narrower check refuses a force stop");
    let before = controls_rows(&fixture);
    let mut tx = fixture.connection.transaction().unwrap();
    LifecycleTransaction::upgrade(&mut tx).unwrap();
    tx.commit().unwrap();
    assert_eq!(controls_rows(&fixture), before, "every row is kept");
    fixture.transaction().commit().unwrap();
    fixture.connection.execute(&force_stop("raw-after"), []).unwrap();
    assert!(fixture.connection.execute("INSERT INTO lifecycle_controls(task_id,generation,control_id,kind,status) VALUES('task',1,'raw-turnless','force_stop','prepared')", []).is_err(),
        "a force stop always names its turn");
}

#[test]
fn a_journal_from_before_clearing_mcp_sign_ins_keeps_every_control_and_takes_the_sign_outs() {
    let mut fixture = Fixture::new();
    running_sdk(&mut fixture, &control_binding(every_control()));
    request(&mut fixture, "mcp", Control::ReadMcpStatus).unwrap();
    narrow_to(&mut fixture, include_str!("../src/controls_before_clear_auth.sql"));
    let sign_out = |id: &str| format!("INSERT INTO lifecycle_controls(task_id,generation,control_id,kind,argument,status) VALUES('task',1,'{id}','mcp_clear_auth','linear','prepared')");
    assert!(fixture.connection.execute(&sign_out("raw-before"), []).is_err(), "the narrower check refuses a sign-out");
    let before = controls_rows(&fixture);
    let mut tx = fixture.connection.transaction().unwrap();
    LifecycleTransaction::upgrade(&mut tx).unwrap();
    tx.commit().unwrap();
    assert_eq!(controls_rows(&fixture), before, "every row is kept");
    fixture.transaction().commit().unwrap();
    fixture.connection.execute(&sign_out("raw-after"), []).unwrap();
    assert!(fixture.connection.execute("INSERT INTO lifecycle_controls(task_id,generation,control_id,kind,status) VALUES('task',1,'raw-serverless','mcp_clear_auth','prepared')", []).is_err(),
        "a sign-out always names its server");
}

#[test]
fn a_journal_from_before_session_capabilities_keeps_its_bindings_and_takes_ones_that_declare_them() {
    let mut fixture = Fixture::new();
    running_sdk(&mut fixture, &control_binding(every_control()));
    let previous = include_str!("../src/controls_before_session_capabilities.sql");
    let tx = fixture.connection.transaction().unwrap();
    tx.execute_batch(&format!(
        "PRAGMA defer_foreign_keys=ON; CREATE TEMP TABLE kept AS SELECT * FROM main.provider_binding_controls; DROP TABLE main.provider_binding_controls; {previous} INSERT INTO main.provider_binding_controls SELECT * FROM temp.kept; DROP TABLE temp.kept;"
    )).unwrap();
    tx.execute_batch(include_str!("../src/controls.sql")).unwrap();
    tx.commit().unwrap();
    let before = controls_rows(&fixture);
    let mut tx = fixture.connection.transaction().unwrap();
    LifecycleTransaction::upgrade(&mut tx).unwrap();
    tx.commit().unwrap();
    assert_eq!(controls_rows(&fixture), before, "every row is kept");
    let held: String = fixture.connection.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name='provider_binding_controls'", [], |row| row.get(0)).unwrap();
    assert!(held.contains("BETWEEN 1 AND 4095"), "{held}");
    let mut declaring = Fixture::new();
    running_sdk(&mut declaring, &control_binding([Capability::ResumeOnOtherAccount, Capability::WakesAfterBackgroundWork, Capability::PlanSupersession]));
    let stored: i64 = declaring.connection.query_row("SELECT capabilities FROM provider_binding_controls WHERE binding_id='control-binding'", [], |row| row.get(0)).unwrap();
    assert_eq!(stored, 0b1110_0000_0000, "the three session capabilities take the bits after the controls");
}

#[test]
fn a_binding_with_every_control_signs_in_and_reconnects_its_mcp_servers() {
    for (name, kind) in [("reconnect", Control::ReconnectMcp { server: "linear".into() }), ("sign-in", Control::StartMcpSignIn { server: "linear".into() }),
        ("sign-out", Control::ClearMcpSignIn { server: "linear".into() })] {
        let mut fixture = Fixture::new();
        let mut capabilities = every_control().to_vec();
        capabilities.extend([Capability::Decisions, Capability::McpReconnect, Capability::McpSignIn, Capability::McpClearAuth]);
        let binding = control_binding(capabilities);
        running_sdk(&mut fixture, &binding);
        let permit = request(&mut fixture, name, kind.clone()).unwrap().control_permits.pop().unwrap();
        let mut tx = fixture.transaction();
        assert!(tx.claim_control(permit).unwrap());
        tx.commit().unwrap();
        assert_eq!(control_status(&fixture, name), "claimed");
        let stored: (String, String) = fixture.connection.query_row("SELECT kind,argument FROM lifecycle_controls WHERE control_id=?1", [name], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
        assert_eq!(stored.1, "linear", "{kind:?}");
        let mut narrow = Fixture::new();
        running_sdk(&mut narrow, &control_binding(every_control()));
        let mut tx = narrow.transaction();
        let revision = tx.load(&"task".into()).unwrap().revision();
        tx.apply(&"task".into(), revision, name, Event::RequestControl { control: op(name), kind: kind.clone() }).unwrap();
        assert!(matches!(tx.stage_control(&"task".into(), &op(name), &kind), Err(Error::UnsupportedCapability)), "a binding from before the MCP controls is never asked for them");
    }
}

fn observe(fixture: &mut Fixture, grant: &OwnerGrant, cursor: u64, evidence: &[u8]) {
    let mut tx = fixture.transaction();
    tx.accept_owned_observation(grant.execution(), grant.generation(), cursor, CommandEvidence::new(evidence.to_vec()).unwrap()).unwrap();
    tx.put_normalization_checkpoint(grant.execution(), cursor, (cursor > 1).then(|| cursor - 1), b"checkpoint".to_vec()).unwrap();
    tx.settle_observation(grant.execution(), cursor, 0).unwrap();
    tx.commit().unwrap();
}
fn observed(cursor: u64) -> Vec<u8> {
    let mut bytes = format!("observation {cursor} ").into_bytes();
    bytes.resize(16 * 1024, b'x');
    bytes
}
/// Rows of `provider_observations` and the bytes they hold.
fn held(fixture: &Fixture) -> (i64, i64) {
    fixture.connection.query_row("SELECT count(*),coalesce(sum(length(bytes)),0) FROM provider_observations", [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap()
}

#[test]
fn normalized_observations_keep_only_their_digest_and_copies_are_still_told_apart() {
    let mut fixture = Fixture::new();
    let stamp = running_sdk(&mut fixture, &control_binding(every_control()));
    let grant = owner(&mut fixture, &stamp);
    for cursor in 1..=400 {
        observe(&mut fixture, &grant, cursor, &observed(cursor));
    }
    assert_eq!(held(&fixture), (400, 16 * 1024 + 399), "only the checkpoint's observation keeps its bytes");
    let tx = fixture.transaction();
    assert_eq!(tx.normalization_checkpoint(&stamp).unwrap().unwrap().cursor(), 400);
    drop(tx);
    for cursor in [7, 399, 400] {
        let mut tx = fixture.transaction();
        let again = tx.accept_owned_observation(&stamp, grant.generation(), cursor, CommandEvidence::new(observed(cursor)).unwrap()).unwrap();
        assert_eq!(again, ObservationAcceptance::Duplicate, "cursor {cursor}");
        assert_eq!(tx.commit().unwrap().observations.len(), 1);
        let mut tx = fixture.transaction();
        let other = tx.accept_owned_observation(&stamp, grant.generation(), cursor, CommandEvidence::new(observed(cursor + 1)).unwrap());
        assert!(matches!(other, Err(Error::ObservationConflict)), "cursor {cursor}: {other:?}");
    }
    assert_eq!(held(&fixture), (400, 16 * 1024 + 399));
}

#[test]
fn the_journal_refuses_to_release_evidence_not_normalized_or_to_drop_evidence_still_held() {
    let mut fixture = Fixture::new();
    let stamp = running_sdk(&mut fixture, &control_binding(every_control()));
    let grant = owner(&mut fixture, &stamp);
    for cursor in 1..=3 {
        observe(&mut fixture, &grant, cursor, &observed(cursor));
    }
    for refused in [
        "UPDATE provider_observations SET bytes=X'00' WHERE cursor=3",
        "UPDATE provider_observations SET digest=zeroblob(32) WHERE cursor=1",
        "UPDATE provider_observations SET bytes=X'01' WHERE cursor=1",
        "DELETE FROM provider_observations WHERE cursor=3",
    ] {
        assert!(fixture.connection.execute(refused, []).is_err(), "{refused}");
    }
    assert_eq!(held(&fixture), (3, 16 * 1024 + 2));
}

#[test]
fn retention_releases_old_evidence_in_bounded_passes_and_drops_it_once_the_execution_ends() {
    let mut fixture = Fixture::new();
    let stamp = running_sdk(&mut fixture, &control_binding(every_control()));
    owner(&mut fixture, &stamp);
    let binding: String = fixture.connection.query_row("SELECT binding_id FROM lifecycle_execution_bindings WHERE task_id='task'", [], |row| row.get(0)).unwrap();
    for cursor in 1..=40u64 {
        let bytes = observed(cursor);
        let sum: Vec<u8> = { use sha2::Digest; sha2::Sha256::digest(&bytes).to_vec() };
        fixture.connection.execute("INSERT INTO provider_observations(task_id,generation,binding_id,cursor,digest,bytes) VALUES('task',?1,?2,?3,?4,?5)", params![stamp.generation() as i64, binding, cursor as i64, sum, bytes]).unwrap();
    }
    fixture.connection.execute("INSERT INTO provider_observation_heads(task_id,generation,cursor) VALUES('task',?1,40)", params![stamp.generation() as i64]).unwrap();
    fixture.connection.execute("INSERT INTO provider_normalization_checkpoints(task_id,generation,binding_id,cursor,digest,bytes) VALUES('task',?1,?2,40,?3,X'01')", params![stamp.generation() as i64, binding, { use sha2::Digest; sha2::Sha256::digest([1u8]).to_vec() }]).unwrap();
    assert_eq!(held(&fixture), (40, 40 * 16 * 1024), "a journal from before the retention holds every observation");
    assert!(fixture.connection.execute("DELETE FROM provider_observations WHERE cursor=1", []).is_err(), "an observation that holds its bytes is never dropped");
    let mut passes = vec![];
    loop {
        let mut tx = fixture.transaction();
        let (pass, _) = tx.retain_evidence(16).unwrap();
        tx.commit().unwrap();
        passes.push(pass);
        if pass.released < 16 {
            break;
        }
    }
    assert_eq!(passes.iter().map(|pass| pass.released).collect::<Vec<_>>(), [16, 16, 7]);
    assert!(passes.iter().all(|pass| pass.removed == 0), "the current execution keeps its digests: {passes:?}");
    assert_eq!(held(&fixture), (40, 16 * 1024 + 39));
    let mut tx = fixture.transaction();
    let revision = tx.load(&"task".into()).unwrap().revision();
    tx.put_input(&"task".into(), payload("requeue")).unwrap();
    tx.apply(&"task".into(), revision, "release", Event::ExecutionReleased { input: id("requeue") }).unwrap();
    tx.commit().unwrap();
    let mut removed = vec![];
    for _ in 0..4 {
        let mut tx = fixture.transaction();
        removed.push(tx.retain_evidence(16).unwrap().0);
        tx.commit().unwrap();
    }
    assert_eq!(removed.iter().map(|pass| pass.removed).collect::<Vec<_>>(), [16, 16, 7, 0]);
    assert_eq!(held(&fixture), (1, 16 * 1024), "an ended execution keeps only its checkpoint's observation");
    let kept: i64 = fixture.connection.query_row("SELECT cursor FROM provider_observations", [], |row| row.get(0)).unwrap();
    assert_eq!(kept, 40);
}

fn commands(fixture: &Fixture) -> i64 {
    fixture.connection.query_row("SELECT count(*) FROM provider_commands", [], |row| row.get(0)).unwrap()
}
fn retain(fixture: &mut Fixture) -> EvidenceRetention {
    retain_naming(fixture).0
}
fn retain_naming(fixture: &mut Fixture) -> (EvidenceRetention, alondra_store::ReleasedTexts) {
    let mut tx = fixture.transaction();
    let pass = tx.retain_evidence(16).unwrap();
    tx.commit().unwrap();
    pass
}

#[test]
fn a_provider_command_is_removed_only_once_its_execution_is_no_longer_current() {
    let mut fixture = Fixture::new();
    let owner = crashed_claim(&mut fixture, b"framed command");
    let stamp = owner.execution().clone();
    assert_eq!(retain(&mut fixture).commands_removed, 0, "a claimed send keeps the bytes it may send again");
    assert!(fixture.connection.execute("DELETE FROM provider_commands", []).is_err());
    let intent = fixture.transaction().unresolved_commands(&"task".into()).unwrap()[0].intent_id;
    let mut tx = fixture.transaction();
    tx.resolve_dispatch(&stamp, intent, owner.generation(), DispatchReceipt::Handed).unwrap();
    tx.commit().unwrap();
    assert_eq!(retain(&mut fixture).commands_removed, 0, "the current execution keeps its commands");
    assert!(fixture.connection.execute("DELETE FROM provider_commands", []).is_err());
    let mut tx = fixture.transaction();
    let revision = tx.load(&"task".into()).unwrap().revision();
    tx.put_input(&"task".into(), payload("requeue")).unwrap();
    tx.apply(&"task".into(), revision, "release", Event::ExecutionReleased { input: id("requeue") }).unwrap();
    tx.commit().unwrap();
    assert_eq!(commands(&fixture), 1);
    assert_eq!(retain(&mut fixture).commands_removed, 1);
    assert_eq!(commands(&fixture), 0);
    assert_eq!(retain(&mut fixture).commands_removed, 0);
}

fn texts(fixture: &Fixture) -> (i64, i64) {
    fixture.connection.query_row("SELECT count(*),count(body) FROM lifecycle_inputs WHERE task_id='task'", [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap()
}

#[test]
fn an_input_lets_go_of_its_text_only_once_its_task_is_done_or_cancelled() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let mut tx = fixture.transaction();
    tx.put_input(&"task".into(), payload("told")).unwrap();
    tx.commit().unwrap();
    assert_eq!(texts(&fixture), (2, 2));
    assert_eq!(retain(&mut fixture).texts_released, 0, "a task that runs keeps the texts it may still send");
    assert!(fixture.connection.execute("UPDATE lifecycle_inputs SET body=NULL", []).is_err());
    for state in ["done", "cancelled"] {
        fixture.connection.execute("UPDATE tasks SET state=?1 WHERE id='task'", [state]).unwrap();
        assert!(fixture.connection.execute("UPDATE lifecycle_inputs SET body='other' WHERE input_id='told'", []).is_err(), "a text is never rewritten");
    }
    let (retained, named) = retain_naming(&mut fixture);
    assert_eq!(retained.texts_released, 2);
    assert_eq!(named, alondra_store::ReleasedTexts::from([("task".into(), [id("initial"), id("told")].into())]),
        "the pass names the texts it let go of, which the domain's journals let go of too");
    assert_eq!(texts(&fixture), (2, 0), "the inputs stay, without their text");
    assert_eq!(retain(&mut fixture).texts_released, 0);
    let tx = fixture.transaction();
    tx.load(&"task".into()).expect("the journal still reads without the texts");
}

/// 30 November: a node whose host was lost again and again for a day had 37,000 inputs and as
/// many dispatches. The pass that lets go of the texts of ended tasks looked, for each input of
/// every task, through the dispatches of its task before it asked whether the task had ended: a
/// minute per pass, under the domain's writer, and seven passes stopped every answer for seven
/// minutes. A pass reads an open task's inputs a bounded number of times, whatever its dispatches.
#[test]
fn a_retention_pass_does_not_walk_an_open_tasks_dispatches_for_each_of_its_inputs() {
    const INPUTS: usize = 600;
    let mut fixture = Fixture::new();
    fixture.create("task");
    fixture.launch("task");
    for n in 0..INPUTS {
        fixture.connection.execute("INSERT INTO lifecycle_inputs(task_id,input_id,body) VALUES('task',?1,'Carry on')", [format!("told-{n}")]).unwrap();
        fixture.connection.execute(
            "INSERT INTO lifecycle_dispatches(task_id,generation,input_id,kind,status,claimed_revision) VALUES('task',1,?1,'input','handed',1)",
            [format!("told-{n}")],
        ).unwrap();
    }
    let steps = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let counted = steps.clone();
    fixture.connection.progress_handler(1_000, Some(move || {
        counted.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        false
    })).unwrap();
    let retained = retain(&mut fixture);
    fixture.connection.progress_handler(1_000, None::<fn() -> bool>).unwrap();
    assert_eq!(retained.texts_released, 0, "an open task keeps its texts");
    let steps = steps.load(std::sync::atomic::Ordering::Relaxed) * 1_000;
    assert!(steps < 200 * INPUTS as u64, "{steps} steps of the database for {INPUTS} inputs of an open task");
}

fn cached<'connection>(connection: &'connection Connection, cache: &'connection AggregateCache) -> LifecycleTransaction<'connection> {
    let transaction = Transaction::new_unchecked(connection, TransactionBehavior::Immediate).unwrap();
    LifecycleTransaction::attach_cached(transaction, scope(), cache).unwrap()
}

#[test]
fn observation_backlog_verifies_schema_once_per_connection() {
    let mut fixture = Fixture::new();
    fixture.create("task");
    let stamp = fixture.launch("task").execution().clone();
    fixture.connection.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;").unwrap();
    let cache = AggregateCache::default();
    let before = measure::counts();
    let started = std::time::Instant::now();
    for cursor in 1..=600 {
        let mut tx = cached(&fixture.connection, &cache);
        capture_public_context(&mut tx, &stamp, cursor, &[]);
        tx.commit().unwrap();
    }
    let work = measure::counts() - before;
    eprintln!("backlog=600 elapsed={:?} work={work:?}", started.elapsed());
    assert_eq!(work.transactions, 600, "every observation keeps its own durable transaction");
    assert_eq!(work.schema_verifications, 1, "an unchanged schema is verified once on this connection");
    let tx = cached(&fixture.connection, &cache);
    assert_eq!(tx.normalization_checkpoint(&stamp).unwrap().unwrap().cursor(), 600);
    assert_eq!(fixture.connection.query_row("SELECT count(*) FROM provider_observations", [], |row| row.get::<_, i64>(0)).unwrap(), 600);
    tx.commit().unwrap();
}

#[test]
fn cached_schema_still_checks_marker_foreign_keys_and_changed_guards() {
    let fixture = Fixture::new();
    let cache = AggregateCache::default();
    cached(&fixture.connection, &cache).commit().unwrap();
    fixture.connection.execute("UPDATE lifecycle_journal_format SET format='unknown'", []).unwrap();
    let tx = Transaction::new_unchecked(&fixture.connection, TransactionBehavior::Immediate).unwrap();
    assert!(matches!(LifecycleTransaction::attach_cached(tx, scope(), &cache), Err(Error::UnsupportedJournalFormat)));
    fixture.connection.execute("UPDATE lifecycle_journal_format SET format='alondra-task-resources-v1'", []).unwrap();
    fixture.connection.execute_batch("PRAGMA foreign_keys=OFF").unwrap();
    let tx = Transaction::new_unchecked(&fixture.connection, TransactionBehavior::Immediate).unwrap();
    assert!(LifecycleTransaction::attach_cached(tx, scope(), &cache).is_err());
    fixture.connection.execute_batch("PRAGMA foreign_keys=ON; DROP TRIGGER lifecycle_event_immutable").unwrap();
    let tx = Transaction::new_unchecked(&fixture.connection, TransactionBehavior::Immediate).unwrap();
    assert!(matches!(LifecycleTransaction::attach_cached(tx, scope(), &cache), Err(Error::UnsupportedJournalFormat)));
}

#[test]
fn rolled_back_schema_verification_cannot_bless_a_reused_cookie() {
    let fixture = Fixture::new();
    let cache = AggregateCache::default();
    cached(&fixture.connection, &cache).commit().unwrap();
    let tx = Transaction::new_unchecked(&fixture.connection, TransactionBehavior::Immediate).unwrap();
    tx.execute_batch("CREATE TABLE harmless(value INTEGER)").unwrap();
    let rolled_back_cookie: i64 = tx.query_row("PRAGMA schema_version", [], |r| r.get(0)).unwrap();
    drop(LifecycleTransaction::attach_cached(tx, scope(), &cache).unwrap());
    fixture.connection.execute_batch("DROP TRIGGER lifecycle_event_immutable").unwrap();
    assert_eq!(fixture.connection.query_row("PRAGMA schema_version", [], |r| r.get::<_, i64>(0)).unwrap(), rolled_back_cookie);
    let tx = Transaction::new_unchecked(&fixture.connection, TransactionBehavior::Immediate).unwrap();
    assert!(matches!(LifecycleTransaction::attach_cached(tx, scope(), &cache), Err(Error::UnsupportedJournalFormat)));
}

#[test]
fn a_new_connection_and_a_committed_schema_change_require_full_verification() {
    let fixture = Fixture::new();
    let cache = AggregateCache::default();
    cached(&fixture.connection, &cache).commit().unwrap();
    fixture.connection.execute_batch("CREATE TABLE unrelated(value INTEGER)").unwrap();
    let before = measure::counts();
    cached(&fixture.connection, &cache).commit().unwrap();
    assert_eq!((measure::counts() - before).schema_verifications, 1);
    let reopened = Connection::open(fixture.directory.join("domain.db")).unwrap();
    reopened.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    let new_cache = AggregateCache::default();
    let before = measure::counts();
    cached(&reopened, &new_cache).commit().unwrap();
    assert_eq!((measure::counts() - before).schema_verifications, 1);
}

/// Persistence-only lower bound for batching; the host still needs each commit before its ACK.
#[test]
#[ignore = "explicit comparison of durable catch-up strategies"]
fn observation_backlog_strategy_comparison() {
    for total in [600_u64, 6000] {
        for (strategy, chunk) in [("per-event", 1), ("laboratory-batch", 64)] {
            let mut fixture = Fixture::new();
            fixture.create("task");
            let stamp = fixture.launch("task").execution().clone();
            let expected = replayed(&fixture.connection, &"task".into());
            fixture.connection.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL").unwrap();
            let cache = AggregateCache::default();
            let before = measure::counts();
            let started = std::time::Instant::now();
            let mut cursor = 1;
            while cursor <= total {
                let sql = Transaction::new_unchecked(&fixture.connection, TransactionBehavior::Immediate).unwrap();
                let mut tx = LifecycleTransaction::attach_cached(sql, scope(), &cache).unwrap();
                for next in cursor..(cursor + chunk).min(total + 1) {
                    capture_public_context(&mut tx, &stamp, next, &[]);
                }
                tx.commit().unwrap();
                cursor += chunk;
            }
            let elapsed = started.elapsed();
            let work = measure::counts() - before;
            eprintln!("strategy={strategy} backlog={total} elapsed={elapsed:?} work={work:?}");
            assert_eq!(work.transactions, total.div_ceil(chunk));
            let tx = cached(&fixture.connection, &cache);
            let checkpoint = tx.normalization_checkpoint(&stamp).unwrap().unwrap();
            assert_eq!(checkpoint.cursor(), total);
            assert_eq!(checkpoint.bytes(), format!("checkpoint {total}").as_bytes());
            assert_eq!(*tx.load(&"task".into()).unwrap(), *expected);
            drop(tx);
            let cursors = fixture.connection.prepare("SELECT cursor FROM provider_observations ORDER BY cursor").unwrap()
                .query_map([], |row| row.get::<_, i64>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
            assert_eq!(cursors, (1..=i64::try_from(total).unwrap()).collect::<Vec<_>>());
        }
    }
}

fn tell(tx: &mut LifecycleTransaction<'_>, task: &TaskId, input: &str) {
    tx.put_input(task, payload(input)).unwrap();
    let revision = tx.load(task).unwrap().revision();
    tx.apply(task, revision, input, Event::Tell { input: id(input), answers: None }).unwrap();
    tx.stage_input(task, &id(input)).unwrap();
}

/// A task whose journal holds `told` tells more than its launch.
fn told(told: usize) -> (Fixture, TaskId) {
    let mut fixture = Fixture::new();
    fixture.create("task");
    fixture.launch("task");
    let task: TaskId = "task".into();
    let mut tx = fixture.transaction();
    for n in 0..told {
        tell(&mut tx, &task, &format!("told-{n}"));
    }
    tx.commit().unwrap();
    (fixture, task)
}

/// What a transaction without the cache replays from the committed rows.
fn replayed(connection: &Connection, task: &TaskId) -> std::sync::Arc<TaskLifecycle> {
    let transaction = Transaction::new_unchecked(connection, TransactionBehavior::Deferred).unwrap();
    LifecycleTransaction::attach(transaction, scope()).unwrap().load(task).unwrap()
}

#[test]
fn a_transaction_on_a_cached_connection_replays_none_of_the_events_already_committed() {
    const TOLD: usize = 300;
    let (fixture, task) = told(TOLD);
    let cache = AggregateCache::default();
    let mut tx = cached(&fixture.connection, &cache);
    tell(&mut tx, &task, "warm");
    tx.commit().unwrap();

    let before = measure::counts();
    let mut tx = cached(&fixture.connection, &cache);
    tell(&mut tx, &task, "next");
    tx.commit().unwrap();
    let next = measure::counts() - before;
    assert_eq!(
        (next.aggregate_loads, next.event_decodes),
        (0, 0),
        "a tell on a task with {TOLD} committed tells replays none of them"
    );
    assert_eq!(*seen(&fixture.connection, &cache, &task), *replayed(&fixture.connection, &task));
}

#[test]
fn a_tell_neither_counts_the_history_nor_looks_up_the_pending_inputs_again() {
    const TOLD: usize = 300;
    let (fixture, task) = told(TOLD);
    let cache = AggregateCache::default();
    let mut tx = cached(&fixture.connection, &cache);
    tell(&mut tx, &task, "warm");
    tx.commit().unwrap();

    let before = measure::counts();
    for n in 0..5 {
        let mut tx = cached(&fixture.connection, &cache);
        tell(&mut tx, &task, &format!("next-{n}"));
        tx.commit().unwrap();
    }
    let next = measure::counts() - before;
    assert_eq!((next.history_counts, next.input_checks), (0, 0), "nothing else wrote since the last tell");
    assert_eq!(*seen(&fixture.connection, &cache, &task), *replayed(&fixture.connection, &task));
}

#[test]
fn an_event_gone_from_the_middle_of_the_history_refuses_the_cached_aggregate() {
    let (fixture, task) = told(20);
    let cache = AggregateCache::default();
    seen(&fixture.connection, &cache, &task);
    fixture.connection.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false).unwrap();
    fixture.connection.execute("DELETE FROM lifecycle_events WHERE task_id=?1 AND revision=5", [task.0.as_str()]).unwrap();
    fixture.connection.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, true).unwrap();

    let tx = cached(&fixture.connection, &cache);
    assert!(tx.load(&task).is_err(), "a history that lost an event is not read from the cache");
}

#[test]
fn a_pending_input_gone_from_the_store_refuses_the_cached_aggregate() {
    let (fixture, task) = told(20);
    let cache = AggregateCache::default();
    let aggregate = seen(&fixture.connection, &cache, &task);
    assert!(aggregate.pending_inputs().len() > 2, "the task keeps several inputs pending");
    let gone = aggregate.pending_inputs()[1].as_str().to_owned();
    fixture.connection.execute_batch("PRAGMA foreign_keys=OFF;").unwrap();
    fixture.connection.execute("DELETE FROM lifecycle_inputs WHERE task_id=?1 AND input_id=?2", [task.0.as_str(), gone.as_str()]).unwrap();
    fixture.connection.execute_batch("PRAGMA foreign_keys=ON;").unwrap();

    let tx = cached(&fixture.connection, &cache);
    assert!(tx.load(&task).is_err(), "an aggregate whose pending input {gone} is gone from the store is not read from the cache");
}

/// The aggregate a transaction on the cached connection reads, without committing anything.
fn seen(connection: &Connection, cache: &AggregateCache, task: &TaskId) -> std::sync::Arc<TaskLifecycle> {
    let tx = cached(connection, cache);
    let aggregate = tx.load(task).unwrap();
    tx.commit().unwrap();
    aggregate
}

#[test]
fn a_commit_on_another_connection_is_read_instead_of_the_cached_aggregate() {
    let (fixture, task) = told(20);
    let cache = AggregateCache::default();
    let before = seen(&fixture.connection, &cache, &task).revision();

    let mut other = Connection::open(fixture.directory.join("domain.db")).unwrap();
    other.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    let transaction = other.transaction_with_behavior(TransactionBehavior::Immediate).unwrap();
    let mut tx = LifecycleTransaction::attach(transaction, scope()).unwrap();
    tell(&mut tx, &task, "elsewhere");
    tx.commit().unwrap();

    let after = seen(&fixture.connection, &cache, &task);
    assert_eq!(after.revision(), before + 1, "the tell another connection committed is read");
    assert_eq!(*after, *replayed(&fixture.connection, &task));

    let mut tx = LifecycleTransaction::attach(other.transaction().unwrap(), scope()).unwrap();
    tx.put_input(&task, payload("spare")).unwrap();
    tx.commit().unwrap();
    other.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false).unwrap();
    other
        .execute("UPDATE lifecycle_events SET event=replace(event,'\"elsewhere\"','\"spare\"') WHERE task_id='task' AND revision=?1", [i64::try_from(after.revision()).unwrap()])
        .unwrap();
    let rewritten = seen(&fixture.connection, &cache, &task);
    assert_eq!(rewritten.revision(), after.revision());
    assert!(
        rewritten.is_pending(&id("spare")) && !rewritten.is_pending(&id("elsewhere")),
        "an event another connection rewrote at the same revision is read, not the cached aggregate"
    );
}

#[test]
fn a_rolled_back_apply_never_reaches_the_cache_and_what_it_did_not_touch_stays() {
    let (mut fixture, task) = told(20);
    fixture.create("other");
    let other: TaskId = "other".into();
    let mut tx = fixture.transaction();
    tx.put_input(&task, payload("rolled-back")).unwrap();
    tx.put_input(&task, payload("committed-instead")).unwrap();
    tx.commit().unwrap();
    let cache = AggregateCache::default();
    let tx = cached(&fixture.connection, &cache);
    let committed = tx.load(&task).unwrap().revision();
    tx.load(&other).unwrap();
    tx.commit().unwrap();

    let mut tx = cached(&fixture.connection, &cache);
    tell(&mut tx, &task, "rolled-back");
    drop(tx);
    let mut tx = fixture.transaction();
    tell(&mut tx, &task, "committed-instead");
    tx.commit().unwrap();

    let before = measure::counts();
    let tx = cached(&fixture.connection, &cache);
    let after = tx.load(&task).unwrap();
    tx.load(&other).unwrap();
    tx.commit().unwrap();
    assert_eq!(
        (measure::counts() - before).aggregate_loads,
        1,
        "the task the rolled-back transaction applied to is replayed; the one it never touched stays cached"
    );
    assert_eq!(after.revision(), committed + 1);
    assert!(
        after.is_pending(&id("committed-instead")) && !after.is_pending(&id("rolled-back")),
        "the tell committed at the revision a rolled-back tell had taken is read, not the rolled-back one"
    );
    assert_eq!(*after, *replayed(&fixture.connection, &task));
}

#[test]
fn a_journal_write_on_the_same_connection_between_transactions_is_read() {
    let (mut fixture, task) = told(20);
    let cache = AggregateCache::default();
    let before = seen(&fixture.connection, &cache, &task).revision();
    let mut tx = fixture.transaction();
    tell(&mut tx, &task, "uncached");
    tx.commit().unwrap();
    let after = seen(&fixture.connection, &cache, &task);
    assert_eq!(after.revision(), before + 1);
    assert_eq!(*after, *replayed(&fixture.connection, &task));
}

#[test]
fn a_schema_change_forgets_the_cache_even_when_the_revision_stays() {
    let (mut fixture, task) = told(20);
    let mut tx = fixture.transaction();
    tx.put_input(&task, payload("spare")).unwrap();
    tx.commit().unwrap();
    let cache = AggregateCache::default();
    let cached_aggregate = seen(&fixture.connection, &cache, &task);
    assert!(cached_aggregate.is_pending(&id("told-19")));
    corrupt_while_guard_removed(&fixture.connection, "lifecycle_event_immutable", || {
        fixture
            .connection
            .execute(
                "UPDATE lifecycle_events SET event=replace(event,'\"told-19\"','\"spare\"') WHERE task_id='task' AND revision=?1",
                [i64::try_from(cached_aggregate.revision()).unwrap()],
            )
            .unwrap();
    });
    let after = seen(&fixture.connection, &cache, &task);
    assert_eq!(after.revision(), cached_aggregate.revision());
    assert!(after.is_pending(&id("spare")) && !after.is_pending(&id("told-19")), "the rewritten event is read, not the cached one");
    assert_eq!(*after, *replayed(&fixture.connection, &task));
}


#[test]
fn first_context_schema_install_marks_legacy_history_incomplete_once_but_new_tasks_are_complete() {
    let mut fixture = Fixture::new();
    fixture.create("legacy");
    let stamp = fixture.launch("legacy").execution().clone();
    {
        let mut tx = fixture.transaction();
        for cursor in 1..=2 {
            tx.accept_observation(&stamp,cursor,CommandEvidence::new(format!("old observation {cursor}").into_bytes()).unwrap()).unwrap();
            tx.put_normalization_checkpoint(&stamp,cursor,(cursor>1).then_some(cursor-1),format!("old checkpoint {cursor}").into_bytes()).unwrap();
        }
        tx.retain_evidence(100).unwrap();
        tx.commit().unwrap();
    }
    let bytes: Vec<u8> = fixture.connection.query_row("SELECT bytes FROM provider_observations WHERE task_id='legacy' AND cursor=1",[],|row|row.get(0)).unwrap();
    assert_eq!(bytes,vec![0],"the normalized legacy history has already released raw evidence");
    fixture.connection.execute_batch("DROP TABLE task_context_pins; DROP TABLE task_context_usage; DROP TABLE task_context_gaps; DROP TABLE task_context_items;").unwrap();
    {
        let mut sql=fixture.connection.transaction_with_behavior(TransactionBehavior::Immediate).unwrap();
        LifecycleTransaction::install(&mut sql).unwrap(); sql.commit().unwrap();
    }
    let mut tx=fixture.transaction();
    capture_public_context(&mut tx,&stamp,3,&[TaskContextItem::text("new-answer",ContextSource::Assistant,"New content does not prove older history is complete").unwrap()]);
    let page=tx.context_page(&"legacy".into(),None,10).unwrap();
    assert_eq!(page.entries.len(),1); assert_eq!(page.coverage.omitted_items,1);
    assert!(page.coverage.reason.as_deref().is_some_and(|reason|reason.contains("not verified")));
    let budget=HandoffBudget {destination_context_tokens:None,reserved_tokens:0};
    assert!(matches!(prepare_context_handoff("Original request","Continue",&page.entries,&page.coverage,None,budget),Err(HandoffError::IncompleteHistory(_))));
    tx.commit().unwrap();
    {
        let mut sql=fixture.connection.transaction_with_behavior(TransactionBehavior::Immediate).unwrap();
        LifecycleTransaction::install(&mut sql).unwrap(); sql.commit().unwrap();
    }
    assert_eq!(fixture.transaction().context_page(&"legacy".into(),None,10).unwrap().coverage.omitted_items,1,"reopening never increments or erases the migration gap");
    let mut fresh_fixture=Fixture::new(); fresh_fixture.create("fresh"); let fresh=fresh_fixture.launch("fresh").execution().clone();
    let mut tx=fresh_fixture.transaction(); capture_public_context(&mut tx,&fresh,1,&[TaskContextItem::text("fresh-answer",ContextSource::Assistant,"A complete newly captured conversation").unwrap()]);
    let page=tx.context_page(&"fresh".into(),None,10).unwrap(); assert_eq!(page.coverage.omitted_items,0);
    assert!(prepare_context_handoff("Original request","Continue",&page.entries,&page.coverage,None,HandoffBudget {destination_context_tokens:None,reserved_tokens:0}).is_ok());
    tx.commit().unwrap();
    let mut sql=fresh_fixture.connection.transaction_with_behavior(TransactionBehavior::Immediate).unwrap();
    LifecycleTransaction::install(&mut sql).unwrap(); sql.commit().unwrap();
    assert_eq!(fresh_fixture.transaction().context_page(&"fresh".into(),None,10).unwrap().coverage.omitted_items,0,"an existing capture schema never adds a legacy gap on reopen");
}
