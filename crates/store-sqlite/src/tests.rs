// implements: finished-checks
use super::*;
pub use crate::testing::{Fixture, agent, execute, seeded};
use crate::testing::envelope;
use std::collections::BTreeSet;
use std::{fs, path::PathBuf};
use alondra_domain_rules::Apply as _;
fn attachment(id: &str) -> AttachmentRef {
    AttachmentRef {
        id: id.into(),
        name: format!("{id}.png"),
        content_digest: "a".repeat(64),
        content_reference: format!("file:///synthetic/{id}.png"),
        bytes: 12,
    }
}
fn user() -> Actor {
    Actor::User {
        user_id: "user-1".into(),
    }
}
#[test]
fn worktrees_root_wait_reason_migrates_without_losing_previous_launch_refusals() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    store.conn.execute_batch("DROP TABLE launch_refusals;").unwrap();
    store.conn.execute_batch(&LAUNCH_REFUSALS.replace(",'worktrees_unavailable'", "")).unwrap();
    store.set_launch_refusal(&"task-1".into(), Some(("disk_low", Some("retained"))), 12).unwrap();
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.launch_refusals().unwrap(), vec![("task-1".into(), "disk_low".into(), Some("retained".into()))]);
    store.set_launch_refusal(&"task-1".into(), Some(("worktrees_unavailable", None)), 13).unwrap();
    drop(store);
    let store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.launch_refusals().unwrap(), vec![("task-1".into(), "worktrees_unavailable".into(), None)]);
}

fn present(store: &mut DomainStore) {
    execute(
        store,
        &agent(),
        "present",
        Command::PresentResult {
            checklist: Vec::new(),
            task_id: "task-1".into(),
            interaction_id: "delivery-1".into(),
            body: "Finished the answer".into(),
            targets: vec![DeliveryTarget::Text {
                text: "The answer".into(),
            }],
            is_final: true,
            nothing_to_review: false,
            attachments: vec![], card: alondra_domain_model::CardSpec::delivery("Review the result", &[], true),
        },
    );
}
fn acceptance(store: &mut DomainStore) -> CommandEnvelope {
    envelope(
        store,
        "accept",
        Command::AcceptDelivery {
            presentation_id: "delivery-1".into(),
            targets: vec![DeliveryTarget::Text {
                text: "The answer".into(),
            }],
        },
    )
}
fn feedback(store: &mut DomainStore) -> CommandEnvelope {
    envelope(
        store,
        "feedback",
        Command::SubmitFeedback { merge_failure: None,
            attachments: vec![],
            presentation_id: "delivery-1".into(),
            targets: vec![DeliveryTarget::Text {
                text: "The answer".into(),
            }],
            body: "Shorter, please".into(),
            instruction: Instruction::Changes,
        },
    )
}

#[test]
fn feedback_targets_roundtrip_and_older_databases_default_to_the_whole_delivery() {
    use alondra_domain_model::{FeedbackTarget, InteractionPayload};
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let pr = alondra_domain_model::hosted_pr_id("github.com", "acme/widgets", 7);
    let head = "1".repeat(40);
    execute(&mut store, &agent(), "register", Command::RegisterPr {
        task_id: "task-1".into(), pr_id: pr.clone(), host: "github.com".into(), repository: "acme/widgets".into(), number: 7,
        head: head.clone(), base: "main".into(), allowed_methods: vec![alondra_domain_model::MergeMethod::Squash], branch: None, worktree: None
    });
    let targets = vec![DeliveryTarget::PullRequest { pr_id: pr.clone(), head: head.clone() }];
    execute(&mut store, &agent(), "present", Command::PresentResult {
        checklist: vec![], task_id: "task-1".into(), interaction_id: "delivery-1".into(), body: "Review the change".into(),
        targets: targets.clone(), is_final: true, nothing_to_review: false, attachments: vec![],
        card: alondra_domain_model::CardSpec::delivery("Review the change", &[], true),
    });
    let command = envelope(&mut store, "feedback", Command::SubmitFeedback { merge_failure: None, attachments: vec![],
        presentation_id: "delivery-1".into(), targets, body: "Explain the change".into(), instruction: Instruction::Question });
    store.execute_authenticated(&user(), &command, None).unwrap();
    let before = store.load().unwrap();
    let mut after = DomainState::clone(&before);
    let target = FeedbackTarget::PullRequest { pr_id: pr, head };
    let InteractionPayload::Delivery { feedback, .. } = &mut after.interactions.get_mut(&"delivery-1".into()).unwrap().payload else { panic!("delivery") };
    feedback[0].target = target.clone();
    let tx = rusqlite::Transaction::new_unchecked(&store.conn, TransactionBehavior::Immediate).unwrap();
    let scope = alondra_store::AuthorityScope::new(epoch_of(&store.conn).unwrap()).unwrap();
    let mut journal = alondra_store::LifecycleTransaction::attach(tx, scope).unwrap();
    repository::save_changes(&store.conn, &mut journal, &before, &after).unwrap();
    journal.commit().unwrap();
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(*store.load().unwrap(), after);
    store.conn.execute_batch("ALTER TABLE delivery_feedback DROP COLUMN target;").unwrap();
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.load().unwrap(), before, "legacy feedback applies to the whole delivery");
    let column: i64 = store.conn.query_row("SELECT count(*) FROM pragma_table_info('delivery_feedback') WHERE name='target'", [], |r| r.get(0)).unwrap();
    assert_eq!(column, 1);
    store.integrity_check().unwrap();
}

/// A database from before Alondra stopped reading `gh pr create`'s output holds a fixture's PR a
/// test run printed, noted as the task's: GitHub cannot read it, and every delivery of the task was
/// turned down while it waited. Opening the database once drops it and keeps the registered PR
/// waiting on its read; the task delivers its real PR, and a note made afterwards outlives restarts.
#[test]
fn a_pr_noted_from_a_commands_output_is_dropped_once_and_the_real_pr_is_delivered() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let pr = alondra_domain_model::hosted_pr_id("github.com", "acme/widgets", 7);
    let head = "1".repeat(40);
    execute(&mut store, &agent(), "register", Command::RegisterPr {
        task_id: "task-1".into(), pr_id: pr.clone(), host: "github.com".into(), repository: "acme/widgets".into(), number: 7,
        head: head.clone(), base: "main".into(), allowed_methods: vec![alondra_domain_model::MergeMethod::Squash], branch: None, worktree: None
    });
    execute(&mut store, &Actor::System, "fixture-pr", Command::NotePrOpened {
        task_id: "task-1".into(), host: "github.com".into(), repository: "acme/app".into(), number: 12,
    });
    execute(&mut store, &Actor::System, "closed", Command::NotePrChanges { task_id: "task-1".into() });
    let noted = |store: &mut DomainStore| store.load().unwrap().tasks[&"task-1".into()].opened_prs.iter()
        .map(|pr| format!("{}#{}", pr.repository, pr.number)).collect::<Vec<_>>();
    assert_eq!(noted(&mut store), ["acme/app#12", "acme/widgets#7"]);
    store.conn.execute_batch("DROP TABLE pr_notes_from_github;").unwrap();
    drop(store);

    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(noted(&mut store), ["acme/widgets#7"], "only the registered PR still waits on GitHub");
    execute(&mut store, &Actor::System, "read", Command::RecordOpenedPr {
        task_id: "task-1".into(), host: "github.com".into(), repository: "acme/widgets".into(), number: 7, head: head.clone(),
        base: "main".into(), state: alondra_domain_model::PrState::Open, merged_head: None, allowed_methods: vec![alondra_domain_model::MergeMethod::Squash],
    });
    execute(&mut store, &agent(), "present", Command::PresentResult {
        checklist: vec![], task_id: "task-1".into(), interaction_id: "delivery-1".into(), body: "Review the change".into(),
        targets: vec![DeliveryTarget::PullRequest { pr_id: pr, head }], is_final: true, nothing_to_review: false, attachments: vec![],
        card: alondra_domain_model::CardSpec::delivery("Review the change", &[], true),
    });
    assert!(store.load().unwrap().tasks[&"task-1".into()].final_presentation.is_some());

    execute(&mut store, &Actor::System, "branch-pr", Command::NotePrOpened {
        task_id: "task-1".into(), host: "github.com".into(), repository: "acme/site".into(), number: 3,
    });
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(noted(&mut store), ["acme/site#3"], "the cleanup runs once");
}

fn count(store: &DomainStore, table: &str) -> i64 {
    store
        .conn
        .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

#[test]
fn reads_share_one_snapshot_until_a_commit_replaces_it() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let first = store.load().unwrap();
    assert!(Arc::ptr_eq(&first, &store.load().unwrap()), "a read without a write copies nothing");
    let committed = execute(
        &mut store,
        &Actor::System,
        "info",
        Command::PublishInformation {
            interaction_id: "info-1".into(),
            scope: Scope::Task { task_id: "task-1".into() },
            recipient: Recipient::User,
            body: "Progress".into(),
            attachments: vec![],
            card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Know, "Read the update"),
        },
    );
    let after = store.load().unwrap();
    assert!(Arc::ptr_eq(&after, &committed.state), "readers get the committed state itself");
    assert_eq!(after.revision, first.revision + 1);
    assert!(!first.interactions.contains_key(&InteractionId::from("info-1")), "an earlier snapshot never changes");
}

#[test]
fn sql_restart_roundtrip_receipts_and_read_has_no_communication() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    execute(
        &mut store,
        &Actor::System,
        "info",
        Command::PublishInformation {
            interaction_id: "info-1".into(),
            scope: Scope::Task {
                task_id: "task-1".into(),
            },
            recipient: Recipient::User,
            body: "Progress".into(),
            attachments: vec![attachment("info-file")], card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Know, "Read the update"),
        },
    );
    let task_before = store.load().unwrap().tasks[&TaskId::from("task-1")].clone();
    execute(
        &mut store,
        &user(),
        "read",
        Command::MarkRead {
            interaction_id: "info-1".into(),
        },
    );
    assert_eq!(
        store.load().unwrap().tasks[&TaskId::from("task-1")],
        task_before
    );
    assert_eq!(count(&store, "domain_messages"), 1);
    assert_eq!(count(&store, "domain_message_user_targets"), 1);
    assert_eq!(count(&store, "domain_outbox"), 1);
    assert_eq!(count(&store, "delivery_attempts"), 0);
    present(&mut store);
    let e = feedback(&mut store);
    let committed = store
        .execute_authenticated(&user(), &e, Some(("phone", "request-x", &[1; 32])))
        .unwrap();
    assert_eq!(count(&store, "domain_messages"), 3);
    assert_eq!(count(&store, "domain_outbox"), 3);
    let audit_count = count(&store, "command_audit");
    let semantic_count = count(&store, "semantic_receipts");
    let transport_count = count(&store, "local_command_results");
    let pending = store.pending_messages().unwrap();
    let expected = store.load().unwrap();
    drop(store);
    let mut restarted = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(restarted.load().unwrap(), expected);
    let recovered = restarted
        .execute_authenticated(&user(), &e, Some(("phone", "request-x", &[1; 32])))
        .unwrap();
    assert!(recovered.replayed);
    assert_eq!(recovered.outcome, committed.outcome);
    assert_eq!(restarted.pending_messages().unwrap(), pending);
    assert_eq!(count(&restarted, "command_audit"), audit_count);
    assert_eq!(count(&restarted, "semantic_receipts"), semantic_count);
    assert_eq!(count(&restarted, "local_command_results"), transport_count);
    assert_eq!(count(&restarted, "domain_messages"), 3);
    let reciphered = restarted
        .execute_authenticated(&user(), &e, Some(("phone", "request-y", &[2; 32])))
        .unwrap();
    assert!(reciphered.replayed);
    assert_eq!(restarted.pending_messages().unwrap(), pending);
    assert_eq!(count(&restarted, "command_audit"), audit_count);
    assert_eq!(count(&restarted, "semantic_receipts"), semantic_count);
    assert_eq!(count(&restarted, "local_command_results"), transport_count + 1);
    assert_eq!(count(&restarted, "domain_messages"), 3);
    assert!(
        matches!(restarted.execute_authenticated(&user(),&e,Some(("phone","request-x",&[3;32]))),Err(StoreError::Domain(e)) if e.code=="idempotency_conflict")
    );
    let mut wrong = e.clone();
    wrong.command = Command::MarkRead {
        interaction_id: "info-1".into(),
    };
    assert!(
        matches!(restarted.execute_authenticated(&user(),&wrong,None),Err(StoreError::Domain(e)) if e.code=="idempotency_conflict")
    );
    restarted.integrity_check().unwrap();
}

#[test]
fn receipt_failure_rolls_back_decision_audit_outbox_and_revision() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    present(&mut store);
    let before = store.load().unwrap();
    let audits = count(&store, "command_audit");
    let receipts = count(&store, "semantic_receipts");
    let transport_receipts = count(&store, "local_command_results");
    let pending = store.pending_messages().unwrap();
    let e = feedback(&mut store);
    store.conn.execute_batch("CREATE TRIGGER fail_receipt BEFORE INSERT ON local_command_results BEGIN SELECT RAISE(ABORT,'injected receipt failure'); END;").unwrap();
    assert!(matches!(
        store.execute_authenticated(&user(), &e, Some(("phone", "op", &[1; 32]))),
        Err(StoreError::Storage(_))
    ));
    assert_eq!(store.load().unwrap(), before);
    assert_eq!(count(&store, "domain_messages"), 1);
    assert_eq!(count(&store, "domain_outbox"), 1);
    assert_eq!(count(&store, "command_audit"), audits);
    assert_eq!(count(&store, "semantic_receipts"), receipts);
    assert_eq!(count(&store, "local_command_results"), transport_receipts);
    assert_eq!(count(&store, "delivery_attempts"), 0);
    assert_eq!(store.pending_messages().unwrap(), pending);
    store
        .conn
        .execute_batch("DROP TRIGGER fail_receipt")
        .unwrap();
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.load().unwrap(), before);
    assert_eq!(store.pending_messages().unwrap(), pending);
    store
        .execute_authenticated(&user(), &e, Some(("phone", "op", &[1; 32])))
        .unwrap();
    assert_eq!(count(&store, "domain_messages"), 2);
    assert_eq!(count(&store, "command_audit"), audits + 1);
    assert_eq!(count(&store, "semantic_receipts"), receipts + 1);
    assert_eq!(count(&store, "local_command_results"), transport_receipts + 1);
}

#[test]
fn replay_returns_the_first_outcome() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let mut e = envelope(
        &mut store,
        "producer-info",
        Command::PublishInformation {
            attachments: vec![],
            interaction_id: "info-1".into(),
            scope: Scope::Task { task_id: "task-1".into() },
            recipient: Recipient::User,
            body: "Progress".into(), card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Know, "Read the update"),
        },
    );
    e.expected_revision = 0;
    let revision = store.load().unwrap().revision;
    let first = store.execute_filling_revision(&Actor::System, &e).unwrap();
    assert!(!first.replayed && first.outcome.changed);
    assert_eq!(first.outcome.revision, revision + 1);
    let replay = store.execute_filling_revision(&Actor::System, &e).unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.outcome, first.outcome);
    assert_eq!(store.load().unwrap().revision, revision + 1);
    let mut user_zero = envelope(
        &mut store,
        "user-zero",
        Command::CreateRequest { request_id: "request-2".into(), body: "More".into(), auto_merge: false, maintenance: false, message: false },
    );
    user_zero.expected_revision = 0;
    assert!(matches!(
        store.execute_authenticated(&user(), &user_zero, None),
        Err(StoreError::Domain(error)) if error.code == "stale_revision"
    ), "only producers get a server-filled revision");
}

#[test]
fn two_connections_compete_by_revision_and_domain_rejection_writes_nothing() {
    let fixture = Fixture::new();
    let mut first = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut first);
    present(&mut first);
    let mut second = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let e = feedback(&mut first);
    let mut competing = e.clone();
    competing.command_id = "other-command".into();
    first.execute_authenticated(&user(), &e, None).unwrap();
    let before = second.load().unwrap();
    let receipts = count(&second, "semantic_receipts");
    assert!(
        matches!(second.execute_authenticated(&Actor::User{user_id:"other-user".into()},&competing,None),Err(StoreError::Domain(e)) if e.code=="stale_revision")
    );
    assert_eq!(second.load().unwrap(), before);
    assert_eq!(count(&second, "semantic_receipts"), receipts);
    assert_eq!(count(&second, "domain_messages"), 2);
    let mut old_epoch = e.clone();
    old_epoch.data_epoch = "retired-epoch".into();
    assert!(
        matches!(second.execute_authenticated(&user(),&old_epoch,None),Err(StoreError::Domain(e)) if e.code=="stale_epoch")
    );
}

#[test]
fn lifetime_pr_sql_constraints_reject_a_repeated_pr_reparent_delete_and_bad_targets() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    execute(
        &mut store,
        &agent(),
        "pr",
        Command::RegisterPr {
            task_id: "task-1".into(),
            pr_id: "pr-1".into(),
            host: "github.com".into(),
            repository: "owner/repository".into(),
            number: 1,
            head: "aaa".into(),
            base: "main".into(),
            allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
        },
    );
    store
        .conn
        .execute(
            "UPDATE pull_requests SET state='closed' WHERE id='pr-1'",
            [],
        )
        .unwrap();
    assert!(
        store
            .conn
            .execute("DELETE FROM pull_requests WHERE id='pr-1'", [])
            .is_err()
    );
    assert!(
        store
            .conn
            .execute(
                "UPDATE pull_requests SET task_id='other-task' WHERE id='pr-1'",
                []
            )
            .is_err()
    );
    assert!(store.conn.execute("INSERT INTO pull_requests(id,task_id,host,repository,number,head,base,state,merged_head,allowed_methods) SELECT 'pr-2',task_id,host,repository,number,head,base,state,merged_head,allowed_methods FROM pull_requests WHERE id='pr-1'",[]).is_err());
    assert!(
        store
            .conn
            .execute(
                "UPDATE tasks SET final_presentation='missing-presentation' WHERE id='task-1'",
                []
            )
            .is_err()
    );
    assert!(
        store
            .conn
            .execute("INSERT INTO interaction_reads VALUES('missing','user')", [])
            .is_err()
    );
    store.integrity_check().unwrap();
}

#[test]
fn claimed_delivery_restart_is_uncertain_until_explicit_reconciliation() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    present(&mut store);
    let e = feedback(&mut store);
    store.execute_authenticated(&user(), &e, None).unwrap();
    let pending = store.pending_messages().unwrap();
    assert_eq!(pending.len(), 2);
    let agent_message = pending.iter().find(|m| m.recipient_kind == "agent").unwrap();
    let claim = store.claim_message(agent_message.id).unwrap().unwrap();
    assert!(store.claim_message(agent_message.id).unwrap().is_none());
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.pending_messages().unwrap().len(), 1);
    let evidence = store.delivery_evidence().unwrap();
    assert_eq!(evidence[0].state, "uncertain");
    assert_eq!(evidence[0].version, 2);
    assert!(
        !store
            .finish_message(
                claim.attempt_id,
                claim.version,
                alondra_core::delivery::State::Handed,
                None
            )
            .unwrap()
    );
    assert!(!store.resolve_uncertain(claim.attempt_id, 1, true).unwrap());
    assert!(store.resolve_uncertain(claim.attempt_id, 2, true).unwrap());
    let retried = store.claim_message(agent_message.id).unwrap().unwrap();
    assert_ne!(claim.attempt_id, retried.attempt_id);
    assert!(
        store
            .finish_message(
                retried.attempt_id,
                retried.version,
                alondra_core::delivery::State::Handed,
                None
            )
            .unwrap()
    );
    assert_eq!(store.pending_messages().unwrap().len(), 1);
    let evidence = store.delivery_evidence().unwrap();
    assert_eq!(evidence.len(), 2);
    assert_eq!(evidence[1].state, "handed");
}

#[test]
fn retrying_an_uncertain_orchestrator_message_past_its_24_hours_is_refused_and_discarding_it_works() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    execute(&mut store, &user(), "old-request", Command::CreateRequest { request_id: "old".into(), body: "Fix the login".into(), auto_merge: false, maintenance: false, message: false });
    let message = store.pending_messages().unwrap().into_iter().find(|message| message.recipient_kind == "orchestrator").unwrap();
    let claim = store.claim_message(message.id).unwrap().unwrap();
    store.set_message_created_at_for_test(message.id, alondra_core::now_millis() - ORCHESTRATOR_MESSAGE_TTL_MS - 3_600_000).unwrap();
    drop(store);
    let mut restarted = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let epoch = restarted.load().unwrap().data_epoch.0.clone();
    let retried = restarted.resolve_uncertain_authenticated(claim.attempt_id, 2, &epoch, true, ("phone-a", "retry", &[17u8; 32]));
    assert!(matches!(&retried, Err(StoreError::Domain(error)) if error.code == "delivery_expired" && error.message.contains("discard it")), "{retried:?}");
    assert_eq!(restarted.delivery_evidence_page(0).unwrap()[0].current_state, "uncertain", "a refused retry changes nothing");
    let discarded = restarted.resolve_uncertain_authenticated(claim.attempt_id, 2, &epoch, false, ("phone-a", "discard", &[19u8; 32])).unwrap();
    assert_eq!(discarded["state"], "discarded");
}

#[test]
fn encrypted_resolution_has_a_durable_receipt_and_fences_stale_or_changed_decisions() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    present(&mut store);
    let e = feedback(&mut store);
    store.execute_authenticated(&user(), &e, None).unwrap();
    let agent_message = store.pending_messages().unwrap().into_iter()
        .find(|message| message.recipient_kind == "agent").unwrap();
    let claim = store.claim_message(agent_message.id).unwrap().unwrap();
    drop(store);
    let mut restarted = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let epoch = restarted.load().unwrap().data_epoch.0.clone();
    let page = restarted.delivery_evidence_page(0).unwrap();
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].state, "uncertain");
    assert_eq!(page[0].recipient_kind, "agent");
    assert_eq!(page[0].current_state, "uncertain");
    assert_eq!(page[0].version, 2);
    assert!(restarted.delivery_evidence_page(claim.attempt_id).unwrap().is_empty());
    let digest = [17u8; 32];
    let different = [19u8; 32];
    let first = restarted.resolve_uncertain_authenticated(claim.attempt_id, 2, &epoch, true,
        ("phone-a", "work-a", &digest)).unwrap();
    assert_eq!(first["state"], "retryable");
    assert_eq!(first["version"], 3);
    assert_eq!(first, restarted.resolve_uncertain_authenticated(claim.attempt_id, 2, &epoch,
        true, ("phone-a", "work-a", &digest)).unwrap());
    assert!(matches!(restarted.resolve_uncertain_authenticated(claim.attempt_id, 2, &epoch,
        false, ("phone-a", "work-a", &different)), Err(StoreError::Domain(error))
        if error.code == "idempotency_conflict"));
    assert!(matches!(restarted.resolve_uncertain_authenticated(claim.attempt_id, 2, &epoch,
        false, ("phone-a", "work-b", &different)), Err(StoreError::Domain(error))
        if error.code == "delivery_uncertain"));
    let followup = restarted.claim_message(agent_message.id).unwrap().unwrap();
    drop(restarted);
    let mut restarted = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(restarted.delivery_evidence_page(followup.attempt_id - 1).unwrap()[0].state,
        "uncertain");
    let discarded = restarted.resolve_uncertain_authenticated(followup.attempt_id, 2, &epoch,
        false, ("phone-a", "work-c", &[23u8; 32])).unwrap();
    assert_eq!(discarded["state"], "discarded");
    assert!(restarted.pending_messages().unwrap().iter().all(|m| m.id != agent_message.id));
}

#[test]
fn older_databases_gain_an_empty_absorption_table_without_losing_tasks() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let expected = store.load().unwrap();
    store.conn.execute_batch("DROP TABLE task_absorptions").unwrap();
    drop(store);
    for _ in 0..2 {
        let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
        assert_eq!(store.load().unwrap(), expected);
        assert_eq!(store.conn.query_row("SELECT count(*) FROM task_absorptions", [], |row| row.get::<_, i64>(0)).unwrap(), 0);
    }
}

#[test]
fn older_databases_gain_an_empty_unchecked_worktree_table_without_losing_tasks() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let expected = store.load().unwrap();
    store.conn.execute_batch("DROP TABLE task_unchecked_worktrees").unwrap();
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.load().unwrap(), expected);
    assert!(store.unchecked_worktrees(&"task-1".into()).unwrap().is_empty());
    let origin = serde_json::to_string(&WorktreeOrigin::Subagent).unwrap();
    store.conn.execute("INSERT INTO task_unchecked_worktrees(task_id,path,origin,branch) VALUES('task-1','/Users/ana/wt',?1,NULL)", [&origin]).unwrap();
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.load().unwrap(), expected);
    let unchecked = store.unchecked_worktrees(&"task-1".into()).unwrap();
    assert_eq!(unchecked.iter().map(|noted| (noted.path.as_str(), noted.origin)).collect::<Vec<_>>(), [("/Users/ana/wt", WorktreeOrigin::Subagent)]);
    store.forget_unchecked_worktree(&"task-1".into(), "/Users/ana/wt").unwrap();
    assert_eq!(count(&store, "task_unchecked_worktrees"), 0);
}

#[test]
fn absorbed_tasks_keep_their_receiver_and_pending_request_after_reopening_sqlite() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let manager = Actor::Orchestrator { generation: 0 };
    execute(&mut store, &manager, "receiver-request", Command::CreateRequest {
        request_id: "receiver-request".into(), body: "Complete the shared work".into(),
        auto_merge: false, maintenance: false, message: false,
    });
    execute(&mut store, &manager, "receiver-task", Command::CreateTask {
        task_id: "receiver".into(), request_id: "receiver-request".into(), title: "Shared work".into(),
        priority: Default::default(), plan_items: None, continues: None, agent_id: None,
        review_prs: false, dependencies: BTreeSet::new(), stack: None,
        launch: Some(LaunchPlan::new("node", "/synthetic/project")),
    });
    execute(&mut store, &manager, "absorb", Command::AbsorbTask {
        task_id: "task-1".into(), into_task: "receiver".into(),
    });
    let expected = store.load().unwrap();
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let loaded = store.load().unwrap();
    assert_eq!(loaded.task_absorptions.get(&TaskId::from("task-1")), Some(&TaskId::from("receiver")));
    assert!(!loaded.requests[&RequestId::from("request-1")].closed);
    let outcomes = alondra_domain_model::checks::outcome_tasks(&loaded, &loaded.tasks[&TaskId::from("task-1")]);
    assert_eq!(outcomes.iter().map(|task| task.id.clone()).collect::<Vec<_>>(), vec![TaskId::from("receiver")]);
    assert!(!outcomes[0].over());
    assert_eq!(loaded, expected);
}

#[test]
fn a_reopened_store_keeps_its_rows() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let expected = store.load().unwrap();
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.load().unwrap(), expected);
    assert_eq!(store.conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0)).unwrap(), SCHEMA_VERSION);
    assert!(!fixture.0.read_dir().unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains(".old-")));
}

#[test]
fn an_unsupported_schema_is_refused_without_replacing_the_database() {
    use std::os::unix::fs::MetadataExt;
    for journal in ["wal", "delete"] {
        for other in [1, 7, 8, SCHEMA_VERSION + 1] {
            let fixture = Fixture::new();
            let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
            let command = envelope(&mut store, "old", Command::CreateRequest {
                request_id: "old".into(), body: "Made before".into(),
                auto_merge: false, maintenance: false, message: false,
            });
            store.execute_authenticated(&user(), &command, None).unwrap();
            let expected = store.load().unwrap();
            store.conn.pragma_update(None, "user_version", other).unwrap();
            store.conn.pragma_update(None, "journal_mode", journal).unwrap();
            drop(store);
            let before = fs::metadata(fixture.path()).unwrap();
            let bytes = fs::read(fixture.path()).unwrap();
            let error = match DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules) {
                Ok(_) => panic!("schema {other} must not activate an empty replacement"),
                Err(error) => error,
            };
            assert!(error.to_string().contains("unsupported domain database schema"), "{error:#}");
            let after = fs::metadata(fixture.path()).unwrap();
            assert_eq!((after.dev(), after.ino()), (before.dev(), before.ino()));
            assert_eq!(fs::read(fixture.path()).unwrap(), bytes);
            assert!(!fixture.0.read_dir().unwrap().any(|entry|
                entry.unwrap().file_name().to_string_lossy().contains(".old-")));
            let preserved = Connection::open(fixture.path()).unwrap();
            assert_eq!(preserved.pragma_query_value(None, "user_version", |row|
                row.get::<_, i64>(0)).unwrap(), other);
            assert_eq!(preserved.query_row("SELECT body FROM requests", [], |row|
                row.get::<_, String>(0)).unwrap(), "Made before");
            preserved.pragma_update(None, "user_version", SCHEMA_VERSION).unwrap();
            drop(preserved);
            let mut reopened = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
            assert_eq!(reopened.load().unwrap(), expected);
            let retry = reopened.execute_authenticated(&user(), &command, None).unwrap();
            assert_eq!(retry.state, expected, "the original semantic receipt survives refusal");
        }
    }
}


#[test]
#[ignore = "internal isolated crash fixture"]
fn crash_domain_transaction_fixture() {
    let Some(path) = std::env::var_os("ALONDRA_CRASH_DOMAIN") else { return; };
    let connection = Connection::open(PathBuf::from(path)).unwrap();
    connection.pragma_update(None, "cache_size", 1).unwrap();
    connection.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    connection.execute_batch("BEGIN IMMEDIATE").unwrap();
    if std::env::var_os("ALONDRA_UNCOMMITTED_SCHEMA").is_some() {
        connection.pragma_update(None, "user_version", 99).unwrap();
    }
    connection.execute_batch("UPDATE requests SET body='Uncommitted';
        UPDATE domain_meta SET data_epoch='uncommitted',revision=revision+100;
        DELETE FROM semantic_receipts;
        INSERT INTO requests(id,body,closed) VALUES('uncommitted',hex(zeroblob(524288)),0);").unwrap();
    unsafe { libc::_exit(0); }
}

#[test]
fn crash_recovery_preserves_committed_work_and_receipts_before_schema_admission() {
    use std::os::unix::fs::MetadataExt;
    for journal in ["WAL", "DELETE"] {
        for (committed_schema, uncommitted_schema) in [(SCHEMA_VERSION, false), (99, false), (SCHEMA_VERSION, true)] {
            let fixture = Fixture::new();
            let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
            seeded(&mut store);
            let command = envelope(&mut store, "retained-command", Command::CreateRequest {
                request_id: "retained".into(), body: "Committed work".into(),
                auto_merge: false, maintenance: false, message: false,
            });
            let committed = store.execute_authenticated(&user(), &command, None).unwrap();
            let expected = committed.state;
            let receipt_count: i64 = store.conn.query_row("SELECT count(*) FROM semantic_receipts", [], |r| r.get(0)).unwrap();
            store.conn.pragma_update(None, "user_version", committed_schema).unwrap();
            store.conn.pragma_update(None, "journal_mode", journal).unwrap();
            drop(store);
            let before = fs::metadata(fixture.path()).unwrap();
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child.args(["--ignored", "--exact", "tests::crash_domain_transaction_fixture"])
                .env("ALONDRA_CRASH_DOMAIN", fixture.path()).env("HOME", &fixture.0)
                .env_remove("CLAUDE_HOME").env_remove("CLAUDE_CONFIG_DIR")
                .env_remove("ALONDRA_UNCOMMITTED_SCHEMA");
            if uncommitted_schema { child.env("ALONDRA_UNCOMMITTED_SCHEMA", "1"); }
            let child = child.output().unwrap();
            assert!(child.status.success(), "{}", String::from_utf8_lossy(&child.stderr));
            let sidecar = fixture.path().with_file_name(if journal == "DELETE" { "domain.sqlite-journal" } else { "domain.sqlite-wal" });
            assert!(fs::metadata(&sidecar).unwrap().len() > 0, "crash did not retain its transaction journal");
            let opened = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules);
            if committed_schema == SCHEMA_VERSION {
                let mut recovered = opened.unwrap();
                assert_eq!(recovered.load().unwrap(), expected, "compatible stores must recover automatically");
                drop(recovered);
            } else {
                let error = opened.err().expect("unsupported committed schema activated a store");
                assert!(error.to_string().contains("unsupported domain database schema 99"), "{error:#}");
            }
            let after = fs::metadata(fixture.path()).unwrap();
            assert_eq!((after.dev(), after.ino()), (before.dev(), before.ino()));
            assert!(!fixture.0.read_dir().unwrap().any(|entry| entry.unwrap().file_name().to_string_lossy().contains(".old-")));
            let preserved = Connection::open(fixture.path()).unwrap();
            assert_eq!(preserved.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0)).unwrap(), committed_schema);
            assert_eq!(preserved.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok");
            assert_eq!(preserved.query_row("SELECT body FROM requests WHERE id='retained'", [], |r| r.get::<_, String>(0)).unwrap(), "Committed work");
            assert_eq!(preserved.query_row("SELECT count(*) FROM requests WHERE id='uncommitted'", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
            assert_eq!(preserved.query_row("SELECT count(*) FROM semantic_receipts", [], |r| r.get::<_, i64>(0)).unwrap(), receipt_count);
            preserved.pragma_update(None, "user_version", SCHEMA_VERSION).unwrap();
            drop(preserved);
            let mut recovered = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
            assert_eq!(recovered.load().unwrap(), expected);
            let retry = recovered.execute_authenticated(&user(), &command, None).unwrap();
            assert_eq!(retry.state, expected, "recovery retained the original command receipt");
            assert_eq!(recovered.load().unwrap().revision, expected.revision);
        }
    }
}

#[test]
fn schedule_schema_enforces_run_relations_and_survives_restart() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let before = store.load().unwrap();
    let mut upgraded = store;
    assert_eq!(upgraded.load().unwrap(), before);
    assert_eq!(upgraded.conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0)).unwrap(), SCHEMA_VERSION);
    upgraded.conn.execute_batch("INSERT INTO schedules
        (id,title,text,project,options,disallowed_tools,frequency,hour,minute,weekday,interval,start_at,enabled,next_run,revision,deleted_at)
        VALUES ('schedule-1','Daily work','Do work',NULL,'{}','[]','daily',9,30,7,0,-1,1,2000000,2,NULL);
        INSERT INTO requests(id,body,closed) VALUES ('request-2','Older scheduled work',0);
        INSERT INTO schedule_request_tools(request_id,patterns) VALUES ('request-2','[\"Bash\"]');").unwrap();
    assert!(upgraded.conn.execute("UPDATE schedules SET enabled=0 WHERE id='schedule-1'", []).is_err(),
        "paused schedules cannot retain a due time");
    assert!(upgraded.conn.execute_batch("INSERT INTO schedules SELECT 'bad-weekly',title,text,project,options,disallowed_tools,'weekly',hour,minute,NULL,interval,start_at,enabled,next_run,revision,deleted_at FROM schedules WHERE id='schedule-1'").is_err());
    assert!(upgraded.conn.execute_batch("INSERT INTO schedules SELECT 'bad-once',title,text,project,options,disallowed_tools,'once',hour,minute,weekday,interval,NULL,enabled,next_run,revision,deleted_at FROM schedules WHERE id='schedule-1'").is_err());
    assert!(upgraded.conn.execute_batch("INSERT INTO schedules SELECT 'bad-interval',title,text,project,options,disallowed_tools,'every_hours',hour,minute,weekday,NULL,1000,enabled,next_run,revision,deleted_at FROM schedules WHERE id='schedule-1'").is_err());
    let launch = serde_json::to_string(&ScheduleLaunch {
        intent: ScheduleLaunchIntent {
            name: "scheduled/run-1".into(), cwd: "/synthetic/Projects".into(),
            prompt: "Do work".into(),
            options_json: serde_json::to_string(&alondra_core::options::OptionsFile::default()
                .resolve(None, &Default::default()).unwrap()).unwrap(),
        },
        state: ScheduleLaunchState::Pending, claimed_at: None, finished_at: None,
        session_id: None, agent_id: None, error: None,
    }).unwrap();
    let valid_run = format!(r#"INSERT INTO schedule_runs
        (id,schedule_id,origin,claim_revision,due_at,claimed_at,finished_at,state,request_id,task_id,error,definition_snapshot,launch)
        VALUES ('run-1','schedule-1','due',2,1000,1001,1002,'sent','request-1','task-1',NULL,'{{"title":"Daily work","text":"Do work","project":null,"options":{{}},"disallowed_tools":[]}}','{launch}')"#);
    assert!(upgraded.conn.execute_batch(&valid_run.replace("'request-1'", "'request-2'")).is_err(),
        "Task must belong to the run Request");
    assert!(upgraded.conn.execute_batch(&valid_run.replace("'due',2", "'due',5")).is_err(),
        "a run cannot claim a future Schedule revision");
    assert!(upgraded.conn.execute_batch(&valid_run.replace("\"state\":\"pending\"", "\"state\":\"bogus\"")).is_err(),
        "unknown technical launch states are rejected");
    upgraded.conn.execute_batch(&valid_run).unwrap();
    upgraded.conn.execute("UPDATE schedules SET revision=3 WHERE id='schedule-1'", []).unwrap();
    upgraded.conn.execute_batch(r#"INSERT INTO schedule_runs
        (id,schedule_id,origin,claim_revision,due_at,claimed_at,finished_at,state,request_id,task_id,error,definition_snapshot)
        VALUES ('run-2','schedule-1','manual',3,NULL,2000,NULL,'launching',NULL,NULL,NULL,'{"title":"Daily work","text":"Do work","project":null,"options":{},"disallowed_tools":[]}')"#).unwrap();
    assert!(upgraded.conn.execute_batch(r#"INSERT INTO schedule_runs
        (id,schedule_id,origin,claim_revision,due_at,claimed_at,finished_at,state,request_id,task_id,error,definition_snapshot)
        VALUES ('run-3','schedule-1','manual',4,NULL,2001,NULL,'launching',NULL,NULL,NULL,'{"title":"Daily work","text":"Do work","project":null,"options":{},"disallowed_tools":[]}')"#).is_err(),
        "one schedule cannot have simultaneous claims");
    assert!(upgraded.conn.execute("UPDATE schedule_runs SET error='premature' WHERE id='run-2'", []).is_err());
    upgraded.conn.execute("UPDATE schedule_runs SET state='failed',finished_at=2002,error='launch failed' WHERE id='run-2'", []).unwrap();
    assert!(upgraded.conn.execute("UPDATE schedule_runs SET state='launching',finished_at=NULL,error=NULL WHERE id='run-2'", []).is_err(),
        "a terminal run cannot lose its failure evidence");
    upgraded.conn.execute("UPDATE schedules SET revision=4 WHERE id='schedule-1'", []).unwrap();
    upgraded.conn.execute_batch(r#"INSERT INTO schedule_runs
        (id,schedule_id,origin,claim_revision,due_at,claimed_at,finished_at,state,request_id,task_id,error,definition_snapshot)
        VALUES ('run-3','schedule-1','manual',4,NULL,3000,NULL,'launching',NULL,NULL,NULL,'{"title":"Daily work","text":"Do work","project":null,"options":{},"disallowed_tools":[]}')"#).unwrap();
    assert!(upgraded.conn.execute("DELETE FROM schedules WHERE id='schedule-1'", []).is_err());
    assert!(upgraded.conn.execute("UPDATE schedules SET frequency='weekly' WHERE id='schedule-1'", []).is_err(),
        "an irrelevant legacy weekday may not become an invalid weekly rule");
    assert!(upgraded.conn.execute("UPDATE schedule_runs SET task_id=NULL WHERE id='run-1'", []).is_err());
    assert!(upgraded.conn.execute("UPDATE schedule_request_tools SET patterns='[]' WHERE request_id='request-2'", []).is_err());
    upgraded.conn.execute_batch("INSERT INTO legacy_schedule_receipts(sender,request_id,digest,result)
        VALUES ('phone','schedule-command',X'00','{\"ok\":true}');").unwrap();
    upgraded.integrity_check().unwrap();
    drop(upgraded);
    let mut reopened = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let reloaded = reopened.load().unwrap();
    assert_eq!(reloaded.tasks, before.tasks);
    assert_eq!(reloaded.requests.len(), 2);
    assert!(reloaded.requests.contains_key(&RequestId::from("request-2")));
    assert_eq!(count(&reopened, "schedules"), 1);
    assert_eq!(count(&reopened, "schedule_runs"), 3);
    let (state, reason): (String, String) = reopened.conn.query_row(
        "SELECT state,error FROM schedule_runs WHERE id='run-3'", [],
        |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
    assert_eq!(state, "interrupted");
    assert!(reason.contains("stopped"));
    assert_eq!(count(&reopened, "schedule_request_tools"), 1);
    assert_eq!(count(&reopened, "legacy_schedule_receipts"), 1);
}

#[test]
fn restart_preserves_existing_outbox_and_user_notifications_claim_normally() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    present(&mut store);
    let before = store.load().unwrap();
    let old_message_id = store.pending_messages().unwrap()[0].id;
    let existing_targets = count(&store, "domain_message_user_targets");
    drop(store);
    let mut upgraded = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(upgraded.load().unwrap(), before);
    assert_eq!(upgraded.pending_messages().unwrap()[0].id, old_message_id);
    assert_eq!(count(&upgraded, "domain_message_user_targets"), existing_targets);
    execute(
        &mut upgraded,
        &Actor::System,
        "after-upgrade-info",
        Command::PublishInformation {
            interaction_id: "info-after-upgrade".into(),
            scope: Scope::Task {
                task_id: "task-1".into(),
            },
            recipient: Recipient::User,
            body: "Ready".into(),
            attachments: vec![], card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Know, "Read the update"),
        },
    );
    let user_message = upgraded
        .pending_messages()
        .unwrap()
        .into_iter()
        .find(|message| message.interaction_id.as_deref() == Some("info-after-upgrade"))
        .unwrap();
    assert_eq!(user_message.interaction_id.as_deref(), Some("info-after-upgrade"));
    assert_eq!(user_message.task_id.as_deref(), Some("task-1"));
    assert_eq!(count(&upgraded, "domain_message_user_targets"), existing_targets + 1);
    let claim = upgraded.claim_message(user_message.id).unwrap().unwrap();
    assert_eq!(claim.message.recipient_kind, "user");
    assert!(upgraded
        .finish_message(
            claim.attempt_id,
            claim.version,
            alondra_core::delivery::State::Handed,
            None,
        )
        .unwrap());
    upgraded.integrity_check().unwrap();
}

#[test]
fn a_withdrawn_question_a_retitled_task_and_a_closed_requests_answer_survive_restart() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    execute(&mut store, &agent(), "question", Command::AskQuestion {
        attachments: vec![], interaction_id: "question-1".into(), scope: Scope::Task { task_id: "task-1".into() },
        recipient: Recipient::User, body: "Ship?".into(), blocking: true,
        options: vec![QuestionOption { id: "yes".into(), label: "Yes".into(), description: None }], card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Provide, "Answer the question"),
    });
    execute(&mut store, &agent(), "withdraw", Command::Withdraw { interaction_id: "question-1".into() });
    let orchestrator = Actor::Orchestrator { generation: 0 };
    execute(&mut store, &orchestrator, "retitle", Command::RetitleTask { task_id: "task-1".into(), title: "Editor colours".into() });
    execute(&mut store, &user(), "request-2", Command::CreateRequest { request_id: "request-2".into(), body: "Is main green?".into(), auto_merge: false, maintenance: false, message: false });
    execute(&mut store, &orchestrator, "close-2", Command::CloseRequest { covered_by: vec![], outcome: Some(alondra_domain_model::CloseOutcome::Answered), request_id: "request-2".into(),
        answer: Some("Main is green".into()), withdrawn: false, title: Some("CI status".into()), headline: None, folded_into: None });
    execute(&mut store, &user(), "request-3", Command::CreateRequest { request_id: "request-3".into(), body: "Never mind".into(), auto_merge: false, maintenance: false, message: false });
    execute(&mut store, &user(), "close-3", Command::CloseRequest { covered_by: vec![], outcome: None, request_id: "request-3".into(), answer: None, withdrawn: true, title: None, headline: None, folded_into: None });
    let before = store.load().unwrap();
    drop(store);
    let reopened = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap().load().unwrap();
    assert_eq!(reopened, before);
    assert!(reopened.interactions[&"question-1".into()].withdrawn);
    assert_eq!(reopened.tasks[&"task-1".into()].title, "Editor colours");
    assert_eq!(reopened.requests[&"request-2".into()].answer.as_deref(), Some("Main is green"));
    assert!(reopened.requests[&"request-3".into()].withdrawn);
}

#[test]
fn work_declared_after_the_merge_survives_a_restart_and_leaves_no_row_once_it_ends() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    present(&mut store);
    let accept = acceptance(&mut store);
    store.execute_authenticated(&user(), &accept, None).unwrap();
    let declare = |reason: Option<&str>| Command::DeclarePostMergeWork { task_id: "task-1".into(), reason: reason.map(str::to_owned), waits_for: vec![] };
    execute(&mut store, &agent(), "declare", declare(Some("release.sh publishes 0.2.54")));
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let work = store.load().unwrap().tasks[&"task-1".into()].wrap_up.post_merge_work.clone().unwrap();
    assert_eq!(work.reason, "release.sh publishes 0.2.54");
    assert!(!work.turn_since);
    execute(&mut store, &agent(), "finished", declare(None));
    assert_eq!((count(&store, "task_post_merge_work"), count(&store, "task_post_merge_turns")), (0, 0));
}

// spec: finished-checks/finished-checks/restart-neither-loses-nor-repeats
#[test]
fn what_alondra_read_and_told_of_a_pull_requests_checks_survives_a_restart() {
    use alondra_domain_model::{ChecksNews, ChecksRun, MergeVerdict};
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let head = "1a2b3c4000000000000000000000000000000000";
    execute(&mut store, &agent(), "pr", Command::RegisterPr { task_id: "task-1".into(), pr_id: "pr-7".into(), host: "github.com".into(), repository: "example/repo".into(),
        number: 7, head: head.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
    let failed = ChecksRun::finished(vec!["lint".into()], &MergeVerdict::Unknown);
    let observe = |run: ChecksRun| Command::ObservePrChecks { pr_id: "pr-7".into(), head: head.into(), run };
    execute(&mut store, &Actor::System, "running", observe(ChecksRun::Running));
    execute(&mut store, &Actor::System, "finished", observe(failed.clone()));
    let before = store.load().unwrap().pr_checks.clone();
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let after = store.load().unwrap().pr_checks.clone();
    assert_eq!(after, before);
    let checks = &after[&"pr-7".into()];
    assert_eq!((checks.head.as_str(), &checks.run), (head, &failed));
    assert_ne!(checks.news, ChecksNews::Nothing, "the end of the checks is news until its node hears it");
    assert_eq!(count(&store, "pr_checks"), 1);
}

#[test]
fn a_cancelled_new_session_survives_a_restart_and_leaves_no_row_once_it_is_asked_for_again() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    execute(&mut store, &Actor::System, "asked", Command::RecordFreshSession { task_id: "task-1".into(), cause: alondra_domain_model::FreshSessionCause::ResumedSessionNeverStarted });
    execute(&mut store, &Actor::System, "cancelled", Command::RecordCancelledNewSession { task_id: "task-1".into(), conversation: "conversation-1".into() });
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let cancelled = store.load().unwrap().tasks[&"task-1".into()].cancelled_new_session.clone();
    assert_eq!(cancelled, Some(alondra_domain_model::CancelledNewSession { conversation: "conversation-1".into(), cause: alondra_domain_model::FreshSessionCause::ResumedSessionNeverStarted }));
    assert_eq!(count(&store, "task_cancelled_new_sessions"), 1);
    execute(&mut store, &Actor::System, "asked-again", Command::RecordFreshSession { task_id: "task-1".into(), cause: alondra_domain_model::FreshSessionCause::TranscriptDeleted });
    assert_eq!(count(&store, "task_cancelled_new_sessions"), 0);
}

/// Alondra admits `task-1` on `provider` and stages its launch in the same transaction.
fn admit(store: &mut DomainStore, provider: alondra_core::accounts::Provider) {
    execute(store, &Actor::System, "release", Command::ReleaseTask { task_id: "task-1".into(), reason: "The SDK host takes it".into(), relaunch: alondra_domain_model::Relaunch::ByItself, cwd: None });
    let admit = envelope(store, "admit", Command::AdmitExecution {
        provider, task_id: "task-1".into(), agent_id: "agent-1".into(),
        conversation: "conversation-1".into(), instance: "resource-1".into(), host: "fixture-service".into(),
        model: None, account: None, leaves_limit: None,
    });
    let scope = alondra_store::AuthorityScope::new(admit.data_epoch.clone()).unwrap();
    let binding = alondra_provider_contract::ProviderBinding::new(
        "binding-1".into(), "fixture-service".into(), "fixture-instance".into(), "fixture-config".into(), 1, 1,
        BTreeSet::from([alondra_provider_contract::Capability::OfferInput]), "fixture-credential-reference".into(), 1,
    ).unwrap();
    store.own(scope, |owner| {
        owner.stage_command(&Actor::System, &admit, Attached::None)?;
        let journal = owner.journal();
        let pending = journal.load(&"task-1".into())?.pending_inputs()[0].clone();
        journal.give_input_text(&"task-1".into(), alondra_store::InputPayload::new(pending, "Write the release notes").unwrap())?;
        journal.stage_launch(&"task-1".into(), &alondra_provider_contract::Placement::RemoteWorkspace("fixture/workspace".into()), &binding)?;
        let execution = journal.load(&"task-1".into())?.execution().unwrap().clone();
        Ok(journal.reserve_owner(&execution, 0)?)
    }).unwrap();
}

// spec: codex-cut/codex-cut/wait-survives-a-restart
#[test]
fn the_wait_of_a_turn_codex_cut_and_its_counts_survive_a_restart() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    admit(&mut store, alondra_core::accounts::Provider::Codex);
    let generation = store.load().unwrap().lifecycle_of(&"task-1".into()).unwrap().execution().unwrap().generation();
    let running = |store: &mut DomainStore, turn: &str| {
        let input = store.load().unwrap().lifecycle_of(&"task-1".into()).unwrap().pending_inputs()[0].as_str().into();
        execute(store, &Actor::System, turn, Command::RecordRuntimeFacts { task_id: "task-1".into(), generation, facts: vec![
            alondra_domain_model::RuntimeObservation::TurnStarted { turn: turn.into(), input } ] });
    };
    let cut = |store: &mut DomainStore, turn: &str, cut, at| execute(store, &Actor::System, &format!("cut-{turn}"), Command::RecordNativeCut { task_id: "task-1".into(), generation, turn: turn.into(), cut, at });
    execute(&mut store, &Actor::System, "available", Command::RecordRuntimeFacts { task_id: "task-1".into(), generation, facts: vec![alondra_domain_model::RuntimeObservation::ResourceAvailable] });
    running(&mut store, "turn-1");
    cut(&mut store, "turn-1", alondra_domain_model::NativeCut::Unexplained, 1_000);
    running(&mut store, "turn-2");
    cut(&mut store, "turn-2", alondra_domain_model::NativeCut::Transient { code: "serverOverloaded".into() }, 5_000);
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let state = store.load().unwrap();
    assert_eq!(state.tasks[&"task-1".into()].native_retries, Some(alondra_domain_model::NativeRetries { cuts: vec![1_000], failures: 1, due: Some(7_000) }));
    assert_eq!(state.next_native_retry(), Some(7_000));
    execute(&mut store, &Actor::System, "retried", Command::RetryNativeTurns { now: 7_000 });
    assert_eq!(store.load().unwrap().next_native_retry(), None);
}

#[test]
fn a_requests_auto_merge_choice_survives_restart() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    execute(&mut store, &user(), "auto", Command::CreateRequest { request_id: "auto".into(), body: "Merge alone".into(), auto_merge: true, maintenance: false, message: false });
    execute(&mut store, &user(), "manual", Command::CreateRequest { request_id: "manual".into(), body: "Ask me".into(), auto_merge: false, maintenance: false, message: false });
    drop(store);
    let reopened = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap().load().unwrap();
    assert_eq!((reopened.requests[&"auto".into()].auto_merge, reopened.requests[&"manual".into()].auto_merge), (true, false));
}

#[test]
fn the_merge_method_set_in_settings_survives_restart_and_a_database_without_one_merges_with_squash() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.load().unwrap().merge_method, MergeMethod::Squash);
    execute(&mut store, &user(), "rebase", Command::SetMergeMethod { method: MergeMethod::Rebase });
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.load().unwrap().merge_method, MergeMethod::Rebase);
    execute(&mut store, &user(), "merge", Command::SetMergeMethod { method: MergeMethod::Merge });
    drop(store);
    assert_eq!(DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap().load().unwrap().merge_method, MergeMethod::Merge);
}

#[test]
fn the_branch_update_set_in_settings_survives_restart_and_a_database_without_one_rebases() {
    use alondra_domain_model::BranchUpdate;
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.load().unwrap().branch_update, BranchUpdate::Rebase);
    execute(&mut store, &user(), "merge", Command::SetBranchUpdate { update: BranchUpdate::Merge });
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.load().unwrap().branch_update, BranchUpdate::Merge);
    execute(&mut store, &user(), "rebase", Command::SetBranchUpdate { update: BranchUpdate::Rebase });
    drop(store);
    assert_eq!(DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap().load().unwrap().branch_update, BranchUpdate::Rebase);
}

#[test]
fn restart_preserves_decisions_documents_and_relations() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    execute(
        &mut store,
        &agent(),
        "doc",
        Command::CreateDocument {
            task_id: "task-1".into(),
            document_id: "doc-1".into(),
            title: "Design".into(),
            revision_id: "revision-1".into(),
            content_digest: "a".repeat(64),
            content_reference: "file:///synthetic/design.md".into(),
            role: "design".into(),
        },
    );
    execute(
        &mut store,
        &agent(),
        "question",
        Command::AskQuestion {
            interaction_id: "question-1".into(),
            scope: Scope::Task {
                task_id: "task-1".into(),
            },
            recipient: Recipient::User,
            body: "Which option?".into(),
            blocking: true,
            attachments: vec![attachment("question-file")],
            options: vec![QuestionOption {
                id: "continue".into(),
                label: "Continue".into(),
                description: None,
            }], card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Provide, "Answer the question"),
        },
    );
    execute(
        &mut store,
        &user(),
        "answer",
        Command::AnswerQuestion {
            interaction_id: "question-1".into(),
            option_id: "continue".into(),
            inputs: Default::default(),
            attachments: vec![attachment("answer-file")],
        },
    );
    execute(
        &mut store,
        &agent(),
        "pr",
        Command::RegisterPr {
            task_id: "task-1".into(),
            pr_id: "pr-1".into(),
            host: "github.com".into(),
            repository: "owner/repository".into(),
            number: 1,
            head: "aaa".into(),
            base: "main".into(),
            allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
        },
    );
    execute(
        &mut store,
        &agent(),
        "link-question",
        Command::LinkInteractionSubject {
            interaction_id: "question-1".into(),
            subject: InteractionSubject::PullRequest {
                pr_id: "pr-1".into(),
            },
        },
    );
    execute(
        &mut store,
        &agent(),
        "present",
        Command::PresentResult {
            checklist: Vec::new(),
            task_id: "task-1".into(),
            interaction_id: "delivery-1".into(),
            body: "PR and document".into(),
            attachments: vec![attachment("delivery-file")],
            targets: vec![
                DeliveryTarget::PullRequest {
                    pr_id: "pr-1".into(),
                    head: "aaa".into(),
                },
                DeliveryTarget::DocumentRevision {
                    document_id: "doc-1".into(),
                    revision_id: "revision-1".into(),
                },
            ],
            is_final: true, nothing_to_review: false, card: alondra_domain_model::CardSpec::delivery("Review the result", &[], true),
        },
    );
    execute(
        &mut store,
        &user(),
        "authorize",
        Command::AuthorizeMerge {
            authorization_id: "authorization-1".into(),
            presentation_id: "delivery-1".into(),
            pr_id: "pr-1".into(),
            expected_head: "aaa".into(),
            method: MergeMethod::Squash, despite_pending_message: false,
        },
    );
    execute(
        &mut store,
        &user(),
        "decide-document",
        Command::DecideDocumentReview {
            task_id: "task-1".into(),
            document_id: "doc-1".into(),
            revision_id: "revision-1".into(),
            accepted: true,
        },
    );
    let before = store.load().unwrap();
    assert_eq!(before.document_reviews[0].decisions.len(), 1);
    assert!(matches!(&before.interactions[&InteractionId::from("delivery-1")].payload,
        InteractionPayload::Delivery { acceptance: Some(acceptance), .. } if acceptance.valid));
    assert_eq!(
        before.pull_requests[&PrId::from("pr-1")]
            .review
            .as_ref()
            .unwrap()
            .decisions
            .len(),
        1
    );
    let audits = count(&store, "command_audit");
    let receipts = count(&store, "semantic_receipts");
    let pending = store.pending_messages().unwrap();
    let user_targets = count(&store, "domain_message_user_targets");
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.load().unwrap(), before);
    assert_eq!(store.pending_messages().unwrap(), pending);
    assert_eq!(count(&store, "command_audit"), audits);
    assert_eq!(count(&store, "semantic_receipts"), receipts);
    assert_eq!(count(&store, "domain_message_user_targets"), user_targets);
    store.integrity_check().unwrap();
    assert!(
        store
            .conn
            .execute(
                "UPDATE document_revisions SET content_digest=?1 WHERE id='revision-1'",
                ["b".repeat(64)]
            )
            .is_err()
    );
    assert!(store.conn.execute("UPDATE delivery_targets SET document_id='missing-document' WHERE kind='document_revision'",[]).is_err());
    let state = store.load().unwrap();
    assert_eq!(state, before);
}

#[test]
fn attachments_of_interaction_answer_feedback_and_delivery_survive_restart() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    execute(
        &mut store,
        &agent(),
        "question",
        Command::AskQuestion {
            interaction_id: "question-1".into(),
            scope: Scope::Task {
                task_id: "task-1".into(),
            },
            recipient: Recipient::User,
            body: "What?".into(),
            blocking: true,
            options: vec![QuestionOption {
                id: "yes".into(),
                label: "Yes".into(),
                description: None,
            }],
            attachments: vec![attachment("question-file")], card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Provide, "Answer the question"),
        },
    );
    execute(
        &mut store,
        &user(),
        "answer",
        Command::AnswerQuestion {
            interaction_id: "question-1".into(),
            option_id: "yes".into(),
            inputs: Default::default(),
            attachments: vec![attachment("answer-file")],
        },
    );
    execute(
        &mut store,
        &agent(),
        "present",
        Command::PresentResult {
            checklist: Vec::new(),
            task_id: "task-1".into(),
            interaction_id: "delivery-1".into(),
            body: "Result".into(),
            targets: vec![DeliveryTarget::Text {
                text: "Result".into(),
            }],
            is_final: true,
            nothing_to_review: false,
            attachments: vec![attachment("delivery-file")], card: alondra_domain_model::CardSpec::delivery("Review the result", &[], true),
        },
    );
    execute(
        &mut store,
        &user(),
        "feedback",
        Command::SubmitFeedback { merge_failure: None,
            presentation_id: "delivery-1".into(),
            targets: vec![DeliveryTarget::Text {
                text: "Result".into(),
            }],
            body: "Please revise".into(),
            instruction: Instruction::Changes,
            attachments: vec![attachment("feedback-file")],
        },
    );
    assert_eq!(count(&store, "interaction_attachments"), 4);
    let state = store.load().unwrap();
    drop(store);
    let mut reopened = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(reopened.load().unwrap(), state);
    let q = &state.interactions[&InteractionId::from("question-1")];
    assert_eq!(q.attachments[0].id, "question-file");
    let InteractionPayload::Question {
        answer: Some(a), ..
    } = &q.payload
    else {
        panic!("missing answer")
    };
    assert_eq!(a.attachments[0].id, "answer-file");
    let d = &state.interactions[&InteractionId::from("delivery-1")];
    assert_eq!(d.attachments[0].id, "delivery-file");
    let InteractionPayload::Delivery { feedback, .. } = &d.payload else {
        panic!("missing delivery")
    };
    assert_eq!(feedback[0].attachments[0].id, "feedback-file");
}

#[test]
fn a_second_users_read_is_refused_and_leaves_no_receipt_and_no_delivery() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    execute(
        &mut store,
        &Actor::System,
        "info",
        Command::PublishInformation {
            interaction_id: "info-1".into(),
            scope: Scope::Task {
                task_id: "task-1".into(),
            },
            recipient: Recipient::User,
            body: "Info".into(),
            attachments: vec![], card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Know, "Read the update"),
        },
    );
    execute(
        &mut store,
        &user(),
        "read-1",
        Command::MarkRead {
            interaction_id: "info-1".into(),
        },
    );
    let before = store.load().unwrap();
    let receipts = count(&store, "semantic_receipts");
    let audit = count(&store, "command_audit");
    let e = envelope(
        &mut store,
        "read-2",
        Command::MarkRead {
            interaction_id: "info-1".into(),
        },
    );
    let other = Actor::User {
        user_id: "user-2".into(),
    };
    let Err(StoreError::Domain(refused)) = store.execute_authenticated(&other, &e, None) else { panic!("a second read was accepted") };
    assert_eq!(refused.code, "no_effect", "another user's read of a read card changes nothing");
    assert_eq!(store.load().unwrap(), before);
    assert_eq!(count(&store, "semantic_receipts"), receipts);
    assert_eq!(count(&store, "command_audit"), audit);
    assert_eq!(count(&store, "domain_messages"), 1);
}

#[test]
fn closed_request_reopen_rejection_survives_sql_restart() {
    let fixture = Fixture::new();
    let path = fixture.path();
    let mut store = DomainStore::open(&path, &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    execute(
        &mut store,
        &user(),
        "cancel-task",
        Command::CancelTask {
            task_id: "task-1".into(), reason: None,},
    );
    execute(&mut store, &Actor::System, "node-end", Command::RecordNodeEnd {
        task_id: "task-1".into(), end: NodeEnd::Closed, agent_id: Some("agent-1".into()),
    });
    execute(
        &mut store,
        &user(),
        "close-request",
        Command::CloseRequest { covered_by: vec![], outcome: None, request_id: "request-1".into(), answer: None, withdrawn: false, title: None, headline: None, folded_into: None },
    );
    let before = store.load().unwrap();
    let receipts = count(&store, "semantic_receipts");
    let audit = count(&store, "command_audit");
    let attempt = envelope(
        &mut store,
        "reopen-closed-request",
        Command::ReopenTask {
            task_id: "task-1".into(),
        },
    );
    let result = store.execute_authenticated(&user(), &attempt, None);
    assert!(matches!(result, Err(StoreError::Domain(error)) if error.code == "not_found"));
    assert_eq!(store.load().unwrap(), before);
    assert_eq!(count(&store, "semantic_receipts"), receipts);
    assert_eq!(count(&store, "command_audit"), audit);
    drop(store);
    let mut reopened = DomainStore::open(&path, &alondra_domain_rules::Rules).unwrap();
    assert_eq!(reopened.load().unwrap(), before);
    let result = reopened.execute_authenticated(&user(), &attempt, None);
    assert!(matches!(result, Err(StoreError::Domain(error)) if error.code == "not_found"));
    assert_eq!(reopened.load().unwrap(), before);
}

#[test]
fn a_cleared_request_its_ended_task_takes_back_loads_open_after_a_restart() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let (pr, head) = ("github.com/acme/widgets#7".to_owned(), "a".repeat(40));
    execute(&mut store, &agent(), "register", Command::RegisterPr {
        task_id: "task-1".into(), pr_id: pr.as_str().into(), host: "github.com".into(), repository: "acme/widgets".into(), number: 7,
        head: head.clone(), base: "main".into(), allowed_methods: vec![alondra_domain_model::MergeMethod::Squash], branch: None, worktree: None
    });
    execute(&mut store, &user(), "cancel", Command::CancelTask { task_id: "task-1".into(), reason: None });
    execute(&mut store, &user(), "close", Command::CloseRequest { covered_by: vec![], outcome: None, request_id: "request-1".into(), answer: None, withdrawn: false, title: None, headline: None, folded_into: None });
    let seen = store.load().unwrap().revision;
    execute(&mut store, &user(), "clear", Command::ClearCompleted { seen });
    assert!(store.load().unwrap().requests[&"request-1".into()].cleared);
    execute(&mut store, &Actor::System, "closed-on-github", Command::ObservePrState {
        pr_id: pr.as_str().into(), head: head.clone(), base: "main".into(), state: alondra_domain_model::PrState::Closed, merged_head: None,
    });
    execute(&mut store, &Actor::System, "node-end", Command::RecordNodeEnd { task_id: "task-1".into(), end: NodeEnd::Closed, agent_id: Some("agent-1".into()) });
    execute(&mut store, &Actor::System, "adopt", Command::AdoptOpenPr {
        task_id: "task-1".into(), pr_id: pr.as_str().into(), branch: "feature".into(),
        status: alondra_domain_model::OpenPrStatus {
            state: alondra_domain_model::PrState::Open, head, base: "main".into(),
            mergeable: alondra_domain_model::PrMergeable::Clean, checks: alondra_domain_model::PrChecks::Passed,
        },
    });
    let adopted = store.load().unwrap().requests[&"request-1".into()].clone();
    assert!(!adopted.closed && !adopted.cleared, "{adopted:?}");
    drop(store);
    let reopened = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap().load().unwrap();
    assert_eq!(reopened.requests[&"request-1".into()], adopted);
    assert_eq!(count(&DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap(), "cleared_requests"), 0);
}

fn document_package(store: &mut DomainStore, pr: bool) -> Vec<DeliveryTarget> {
    execute(
        store,
        &agent(),
        "document",
        Command::CreateDocument {
            task_id: "task-1".into(),
            document_id: "doc-1".into(),
            title: "Design".into(),
            revision_id: "revision-1".into(),
            content_digest: "a".repeat(64),
            content_reference: "file:///synthetic/design.md".into(),
            role: "design".into(),
        },
    );
    let mut targets = vec![DeliveryTarget::DocumentRevision {
        document_id: "doc-1".into(),
        revision_id: "revision-1".into(),
    }];
    if pr {
        execute(
            store,
            &agent(),
            "pr",
            Command::RegisterPr {
                task_id: "task-1".into(),
                pr_id: "pr-1".into(),
                host: "github.com".into(),
                repository: "owner/repository".into(),
                number: 1,
                head: "aaa".into(),
                base: "main".into(),
                allowed_methods: vec![MergeMethod::Squash, MergeMethod::Rebase], branch: None, worktree: None
            },
        );
        targets.push(DeliveryTarget::PullRequest {
            pr_id: "pr-1".into(),
            head: "aaa".into(),
        });
    } else {
        targets.push(DeliveryTarget::Text {
            text: "The answer".into(),
        });
    }
    execute(
        store,
        &agent(),
        "present",
        Command::PresentResult {
            checklist: Vec::new(),
            task_id: "task-1".into(),
            interaction_id: "delivery-1".into(),
            body: "Finished the design".into(),
            targets: targets.clone(),
            is_final: true, nothing_to_review: false,
            attachments: vec![], card: alondra_domain_model::CardSpec::delivery("Review the result", &[], true),
        },
    );
    targets
}

#[test]
fn acceptance_from_a_snapshot_older_than_a_rejection_is_stale() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let targets = document_package(&mut store, false);
    let reject = envelope(
        &mut store,
        "reject-on-device-a",
        Command::DecideDocumentReview {
            task_id: "task-1".into(),
            document_id: "doc-1".into(),
            revision_id: "revision-1".into(),
            accepted: false,
        },
    );
    let accept = envelope(
        &mut store,
        "accept-on-device-b",
        Command::AcceptDelivery {
            presentation_id: "delivery-1".into(),
            targets,
        },
    );
    store.execute_authenticated(&user(), &reject, None).unwrap();
    let rejected = store.load().unwrap();
    assert!(matches!(
        store.execute_authenticated(&user(), &accept, None),
        Err(StoreError::Domain(error)) if error.code == "stale_revision"
    ));
    assert_eq!(store.load().unwrap(), rejected);
}

#[test]
fn second_merge_authorization_from_the_same_snapshot_is_stale() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    document_package(&mut store, true);
    execute(&mut store, &Actor::System, "pr-1-identity", Command::ObservePrAddress {
        pr_id: "pr-1".into(), read: alondra_domain_model::PrRead::Address { repository: "acme/widgets".into() }, read_started_at: 1_000,
        verdict: alondra_domain_model::PrAddressVerdict::Confirmed { key: alondra_domain_model::ProviderPrKey("1".into()),
            locator: alondra_domain_model::ProviderLocator("PR_1".into()), current_repository: "acme/widgets".into(), branch: None },
    });
    execute(&mut store, &Actor::System, "pr-1-merge-verdict", Command::ObserveMergeVerdict {
        pr_id: "pr-1".into(), head: "aaa".into(), verdict: alondra_domain_model::MergeVerdict::mergeable(),
    });
    let authorize = |store: &mut DomainStore, id: &str, method| {
        envelope(
            store,
            id,
            Command::AuthorizeMerge {
                authorization_id: id.into(),
                presentation_id: "delivery-1".into(),
                pr_id: "pr-1".into(),
                expected_head: "aaa".into(),
                method, despite_pending_message: false,
            },
        )
    };
    let squash = authorize(&mut store, "squash-on-device-a", MergeMethod::Squash);
    let rebase = authorize(&mut store, "rebase-on-device-b", MergeMethod::Rebase);
    store.execute_authenticated(&user(), &squash, None).unwrap();
    let authorized = store.load().unwrap();
    assert!(matches!(
        store.execute_authenticated(&user(), &rebase, None),
        Err(StoreError::Domain(error)) if error.code == "stale_revision"
    ));
    assert_eq!(store.load().unwrap(), authorized);
    let kept = &authorized.merge_authorizations[&"squash-on-device-a".into()];
    assert!(kept.stands() && kept.method == MergeMethod::Squash);
}

fn store_with_an_accepted_merge(fixture: &Fixture) -> DomainStore {
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    document_package(&mut store, true);
    execute(&mut store, &Actor::System, "pr-1-identity", Command::ObservePrAddress {
        pr_id: "pr-1".into(), read: alondra_domain_model::PrRead::Address { repository: "owner/repository".into() }, read_started_at: 1_000,
        verdict: alondra_domain_model::PrAddressVerdict::Confirmed { key: alondra_domain_model::ProviderPrKey("1".into()),
            locator: alondra_domain_model::ProviderLocator("PR_1".into()), current_repository: "owner/repository".into(), branch: None },
    });
    execute(&mut store, &Actor::System, "pr-1-merge-verdict", Command::ObserveMergeVerdict {
        pr_id: "pr-1".into(), head: "aaa".into(), verdict: alondra_domain_model::MergeVerdict::mergeable(),
    });
    execute(&mut store, &user(), "go", Command::AuthorizeMerge {
        authorization_id: "go".into(), presentation_id: "delivery-1".into(), pr_id: "pr-1".into(), expected_head: "aaa".into(),
        method: MergeMethod::Squash, despite_pending_message: false,
    });
    store
}

// spec: merge-queue/lapsed-merge/a-go-ahead-that-is-taken-away-keeps-why
#[test]
fn why_an_accepted_merge_was_taken_away_is_the_same_after_a_restart() {
    use alondra_domain_model::{MergeFailure, MergeLapse};
    let new_commits = Command::ObservePrState { pr_id: "pr-1".into(), head: "bbb".into(), base: "main".into(), state: PrState::Open, merged_head: None };
    let handed_back = Command::SubmitFeedback { attachments: vec![], presentation_id: "delivery-1".into(),
        targets: vec![DeliveryTarget::PullRequest { pr_id: "pr-1".into(), head: "aaa".into() }], body: "Fix it".into(), instruction: Instruction::Conflicts,
        merge_failure: Some(MergeFailure { number: 1, reason: "its checks failed".into() }) };
    for (command, why) in [(new_commits, MergeLapse::NewCommits), (handed_back, MergeLapse::HandedBack { reason: "its checks failed".into() })] {
        let fixture = Fixture::new();
        let mut store = store_with_an_accepted_merge(&fixture);
        execute(&mut store, &Actor::System, "taken-away", command);
        drop(store);
        let mut reopened = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
        let stored = reopened.load().unwrap();
        let kept = &stored.merge_authorizations[&"go".into()];
        assert_eq!((kept.stands(), kept.lapse()), (false, Some(&why)));
    }
}

// spec: merge-queue/standing-acceptance/a-restart-while-the-pull-request-is-with-its-node-keeps-the-acceptance
// spec: delivery-card/changed-since-accepted/the-notice-stays-until-the-user-decides
#[test]
fn what_the_user_accepted_is_compared_after_a_restart() {
    use alondra_domain_model::{Compared, MergeFailure};
    for head in ["aaa", "bbb"] {
        let fixture = Fixture::new();
        let mut store = store_with_an_accepted_merge(&fixture);
        execute(&mut store, &Actor::System, "handed-back", Command::SubmitFeedback { attachments: vec![], presentation_id: "delivery-1".into(),
            targets: vec![DeliveryTarget::PullRequest { pr_id: "pr-1".into(), head: "aaa".into() }], body: "Fix it".into(), instruction: Instruction::Conflicts,
            merge_failure: Some(MergeFailure { number: 1, reason: "its checks failed".into() }) });
        drop(store);
        let mut reopened = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
        if head != "aaa" {
            execute(&mut reopened, &Actor::System, "new-commits", Command::ObservePrState {
                pr_id: "pr-1".into(), head: head.into(), base: "main".into(), state: PrState::Open, merged_head: None,
            });
        }
        execute(&mut reopened, &agent(), "again", Command::PresentResult {
            checklist: Vec::new(), task_id: "task-1".into(), interaction_id: "delivery-2".into(), body: "Fixed".into(),
            targets: vec![DeliveryTarget::PullRequest { pr_id: "pr-1".into(), head: head.into() }],
            is_final: true, nothing_to_review: false, attachments: vec![],
            card: alondra_domain_model::CardSpec::delivery("Review the result", &[], true),
        });
        let stored = reopened.load().unwrap();
        assert_eq!(stored.merge_authorizations[&"go".into()].stands(), head == "aaa");
        drop(reopened);
        let again = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap().load().unwrap();
        let said = &again.interactions[&"delivery-2".into()].card.since_accepted;
        assert_eq!(said, &stored.interactions[&"delivery-2".into()].card.since_accepted);
        assert_eq!(said.iter().map(|since| &since.compared).collect::<Vec<_>>(), if head == "aaa" { vec![] } else { vec![&Compared::Unreadable] });
    }
}

/// The merge authorizations as they were stored before they had a closed state.
const OLDER_MERGES: &str = "ALTER TABLE merge_authorizations ADD COLUMN valid INTEGER NOT NULL DEFAULT 1 CHECK(valid IN(0,1));
    ALTER TABLE merge_authorizations DROP COLUMN state;
    ALTER TABLE merge_authorizations DROP COLUMN user_wrote_since;";

// spec: merge-queue/Acceptance/take-back
#[test]
fn a_merge_an_older_version_took_away_is_read_as_ended_and_never_comes_back() {
    let fixture = Fixture::new();
    let store = store_with_an_accepted_merge(&fixture);
    store.conn.execute_batch(OLDER_MERGES).unwrap();
    store.conn.execute_batch(r#"ALTER TABLE merge_authorizations ADD COLUMN lapse TEXT CHECK(lapse IS NULL OR json_valid(lapse));
        UPDATE merge_authorizations SET valid=0, lapse='{"kind":"new_commits"}';"#).unwrap();
    drop(store);
    let mut upgraded = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let stored = upgraded.load().unwrap().merge_authorizations[&"go".into()].clone();
    assert_eq!(stored.state, alondra_domain_model::AcceptanceState::Ended {
        lapse: Some(alondra_domain_model::MergeLapse::NewCommits), changed: false });
}

// spec: merge-queue/lapsed-merge/a-go-ahead-that-is-taken-away-keeps-why
// spec: merge-queue/lapsed-merge/a-go-ahead-an-older-version-stored-without-a-reason-has-none
#[test]
fn a_merge_stored_before_its_reason_was_kept_reads_as_having_none_and_keeps_it_from_then_on() {
    let fixture = Fixture::new();
    let store = store_with_an_accepted_merge(&fixture);
    store.conn.execute_batch(OLDER_MERGES).unwrap();
    drop(store);
    let mut upgraded = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let upgraded_merge = upgraded.load().unwrap().merge_authorizations[&"go".into()].clone();
    assert_eq!((upgraded_merge.stands(), upgraded_merge.lapse()), (true, None));

    execute(&mut upgraded, &Actor::System, "new-commits", Command::ObservePrState {
        pr_id: "pr-1".into(), head: "bbb".into(), base: "main".into(), state: PrState::Open, merged_head: None,
    });
    drop(upgraded);

    let mut reopened = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(reopened.load().unwrap().merge_authorizations[&"go".into()].lapse(), Some(&alondra_domain_model::MergeLapse::NewCommits));
}

#[test]
fn a_commit_landing_right_after_ours_is_never_served_from_the_cache() {
    let fixture = Fixture::new();
    let mut first = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut first);
    let mut second = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let foreign = envelope(
        &mut second,
        "foreign-request",
        Command::CreateRequest {
            request_id: "request-2".into(),
            body: "Written by another connection".into(), auto_merge: false, maintenance: false, message: false,
        },
    );
    let mut foreign_writer = Some((second, foreign));
    first.on_commit(move || {
        if let Some((mut second, foreign)) = foreign_writer.take() {
            let mut foreign = foreign;
            foreign.expected_revision += 1;
            second.execute_authenticated(&user(), &foreign, None).unwrap();
        }
    });
    let own = envelope(
        &mut first,
        "own-request",
        Command::CreateRequest {
            request_id: "request-3".into(),
            body: "Written by this connection".into(), auto_merge: false, maintenance: false, message: false,
        },
    );
    first.execute_authenticated(&user(), &own, None).unwrap();
    let served = first.load().unwrap();
    let persisted = DomainStore::open_readonly(&fixture.path(), &alondra_domain_rules::Rules)
        .unwrap()
        .load()
        .unwrap();
    assert!(persisted.requests.contains_key(&"request-2".into()));
    assert_eq!(served, persisted);
}

#[test]
fn a_new_final_reports_the_acceptance_it_superseded_and_feedback_does_not() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    present(&mut store);
    let e = acceptance(&mut store);
    let accepted_at = store
        .execute_authenticated(&user(), &e, None)
        .unwrap()
        .outcome
        .revision;
    let mut represent = envelope(
        &mut store,
        "represent-without-reading",
        Command::PresentResult {
            checklist: Vec::new(),
            task_id: "task-1".into(),
            interaction_id: "delivery-2".into(),
            body: "A different answer".into(),
            targets: vec![DeliveryTarget::Text {
                text: "Another answer".into(),
            }],
            is_final: true,
            nothing_to_review: false,
            attachments: vec![], card: alondra_domain_model::CardSpec::delivery("Review the result", &[], true),
        },
    );
    represent.expected_revision = 0;
    let superseded = SupersededAcceptance {
        task_id: "task-1".into(),
        presentation_id: "delivery-1".into(),
        user_id: "user-1".into(),
        accepted_at,
    };
    let committed = store.execute_filling_revision(&agent(), &represent).unwrap();
    assert_eq!(committed.outcome.superseded_acceptances, vec![superseded]);
    let audited: String = store
        .conn
        .query_row(
            "SELECT r.result FROM command_audit a JOIN semantic_receipts r
               USING(actor,command_id,data_epoch) WHERE a.revision=?1",
            [committed.outcome.revision as i64],
            |row| row.get(0),
        )
        .unwrap();
    assert!(audited.contains("\"superseded_acceptances\""), "{audited}");

    let accept_again = envelope(
        &mut store,
        "accept-new-final",
        Command::AcceptDelivery {
            presentation_id: "delivery-2".into(),
            targets: vec![DeliveryTarget::Text {
                text: "Another answer".into(),
            }],
        },
    );
    store.execute_authenticated(&user(), &accept_again, None).unwrap();
    let feedback = envelope(
        &mut store,
        "user-withdraws",
        Command::SubmitFeedback { merge_failure: None,
            attachments: vec![],
            presentation_id: "delivery-2".into(),
            targets: vec![DeliveryTarget::Text {
                text: "Another answer".into(),
            }],
            body: "Not quite".into(),
            instruction: Instruction::Changes,
        },
    );
    let withdrawn = store.execute_authenticated(&user(), &feedback, None).unwrap();
    assert!(withdrawn.outcome.superseded_acceptances.is_empty());
}

#[test]
fn persisting_a_removed_entry_is_refused_instead_of_leaving_its_row() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let before = store.load().unwrap();
    let mut after = DomainState::clone(&before);
    after.agents.remove(&"agent-1".into());
    after.revision += 1;
    let tx = rusqlite::Transaction::new_unchecked(&store.conn, TransactionBehavior::Immediate).unwrap();
    let scope = alondra_store::AuthorityScope::new(epoch_of(&store.conn).unwrap()).unwrap();
    let mut journal = alondra_store::LifecycleTransaction::attach(tx, scope).unwrap();
    let error = repository::save_changes(&store.conn, &mut journal, &before, &after).unwrap_err();
    assert!(error.to_string().contains("cannot remove agent"), "{error}");
}

#[test]
fn a_request_and_what_the_user_chose_for_its_launch_commit_together_or_not_at_all() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let launch = RequestLaunch {
        project: Some("App".into()),
        options: alondra_core::options::OptionsFile::default().resolve(Some("App"), &Default::default()).unwrap(),
        issue: Some("me/app#3".into()),
        issue_text: Some("Crash on launch".into()),
        attachments: vec![attachment("att-1")],
    };
    let create = |store: &mut DomainStore, id: &str, request: &str, body: &str| {
        let mut e = envelope(store, id, Command::CreateRequest { request_id: request.into(), body: body.into(), auto_merge: false, maintenance: false, message: false });
        e.expected_revision = 0;
        store.execute_launching(&user(), &e, None, &launch)
    };
    assert!(matches!(create(&mut store, "empty", "request-1", "  "), Err(StoreError::Domain(_))), "a refused request records no launch");
    assert!(store.request_launch(&"request-1".into()).unwrap().is_none());
    assert!(store.load().unwrap().requests.is_empty());
    let not_a_request = envelope(&mut store, "other", Command::CloseRequest { covered_by: vec![], outcome: None, request_id: "request-1".into(), answer: None, withdrawn: false, title: None, headline: None, folded_into: None });
    assert!(matches!(store.execute_launching(&user(), &not_a_request, None, &launch), Err(StoreError::Domain(_))), "only a new Request has a launch");

    let first = create(&mut store, "first", "request-1", "Ship it").unwrap();
    assert!(!first.replayed && first.outcome.changed);
    assert_eq!(store.request_launch(&"request-1".into()).unwrap().as_ref(), Some(&launch));
    assert_eq!(store.request_launch_summaries().unwrap()[&"request-1".into()], (Some("App".to_owned()), Some("auto".to_owned())));
    let again = create(&mut store, "first", "request-1", "Ship it").unwrap();
    assert!(again.replayed, "the same command again is the same request");
    execute(&mut store, &user(), "plain", Command::CreateRequest { request_id: "request-2".into(), body: "Plain".into(), auto_merge: false, maintenance: false, message: false });
    assert!(store.request_launch(&"request-2".into()).unwrap().is_none(), "a plain request keeps no launch");

    assert!(store.conn.execute("UPDATE request_launch SET project='Other'", []).is_err(), "what was asked for is immutable");
    assert!(store.conn.execute("DELETE FROM request_launch", []).is_err(), "and retained");
    let expected = store.load().unwrap();
    drop(store);
    let mut reopened = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(reopened.load().unwrap(), expected);
    assert_eq!(reopened.request_launch(&"request-1".into()).unwrap().as_ref(), Some(&launch), "the launch survives a restart");
}

#[test]
fn a_tasks_model_survives_restart_and_a_store_made_before_models_still_opens() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let launched = alondra_domain_model::TaskModel { model: "opus".into(), chosen_by: alondra_domain_model::ModelChooser::Orchestrator };
    execute(&mut store, &user(), "model", Command::AssignTask { task_id: "task-1".into(), agent_id: "agent-1".into(), model: Some(launched.clone()) });
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.load().unwrap().tasks[&"task-1".into()].model, Some(launched));

    store.conn.execute_batch("DROP TABLE task_models").unwrap();
    drop(store);
    let mut before_models = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(before_models.load().unwrap().tasks[&"task-1".into()].model, None, "the old store opens with the task as it was");
    assert_eq!(before_models.conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0)).unwrap(), SCHEMA_VERSION);
    assert!(!fixture.0.read_dir().unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains(".old-")), "nothing was moved aside");
}

#[test]
fn a_task_saved_without_its_model_gets_the_one_its_launches_or_its_sessions_name() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let model = |store: &mut DomainStore| store.load().unwrap().tasks[&"task-1".into()].model.clone()
        .map(|model| (model.model, model.chosen_by));
    store.conn.execute_batch(
        "INSERT INTO model_decisions(task_id,request_id,agent_id,at,kind,model,chosen_by,title) VALUES('task-1','request-1',NULL,1,'launch',NULL,'user','Task');
         INSERT INTO usage_sessions(session_id,model,provider,task_id,role,cost_micros,input,output,cache_read,cache_write,first_at,last_at)
           VALUES('s-1','claude-haiku-4-5','claude','task-1','node',100,1,1,0,0,1,1),('s-1','claude-sonnet-5-5','claude','task-1','node',900,1,1,0,0,1,1);").unwrap();
    assert_eq!(store.fill_task_models().unwrap(), 0, "a running task launched on the default keeps it");
    assert_eq!(model(&mut store), None);

    let stored = |store: &DomainStore| store.conn.query_row("SELECT model,chosen_by FROM task_models WHERE task_id='task-1'", [],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))).ok();
    let running: String = store.conn.query_row("SELECT state FROM tasks WHERE id='task-1'", [], |row| row.get(0)).unwrap();
    store.conn.execute("UPDATE tasks SET state='done' WHERE id='task-1'", []).unwrap();
    assert_eq!(store.fill_task_models().unwrap(), 1);
    assert_eq!(stored(&store), Some(("claude-sonnet-5-5".into(), "user".into())), "an ended task takes the model its sessions spent most on");
    assert_eq!(store.fill_task_models().unwrap(), 0, "a task that has its model keeps it");
    store.conn.execute("UPDATE tasks SET state=?1 WHERE id='task-1'", [running]).unwrap();

    store.conn.execute_batch("DELETE FROM task_models;
        INSERT INTO model_decisions(task_id,request_id,agent_id,at,kind,model,chosen_by,title) VALUES('task-1','request-1',NULL,2,'relaunch','opus','orchestrator','Task');").unwrap();
    assert_eq!(store.fill_task_models().unwrap(), 1);
    drop(store);
    let mut reopened = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(model(&mut reopened), Some(("opus".into(), alondra_domain_model::ModelChooser::Orchestrator)), "the model its last launch chose comes first and survives a restart");
}

#[test]
fn a_tasks_project_survives_restart_and_a_store_made_before_projects_fills_them_in() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    execute(&mut store, &user(), "title", Command::TitleRequest { request_id: "request-1".into(), title: "Work".into() });
    let launch = RequestLaunch {
        project: Some("Kiosk".into()),
        options: alondra_core::options::OptionsFile::default().resolve(Some("Kiosk"), &Default::default()).unwrap(),
        issue: None, issue_text: None, attachments: vec![],
    };
    let mut asked = envelope(&mut store, "asked", Command::CreateRequest { request_id: "request-2".into(), body: "Kiosk work".into(), auto_merge: false, maintenance: false, message: false });
    asked.expected_revision = 0;
    store.execute_launching(&user(), &asked, None, &launch).unwrap();
    let epoch = store.load().unwrap().data_epoch.clone();
    let orchestrator = Actor::Orchestrator { generation: 0 };
    let quill = alondra_daemon_engine_model::LaunchPlan { project: Some("Quill".into()), ..plan() };
    store.execute_filling_revision(&orchestrator, &planned_task("next-1", "request-1", &epoch, quill)).unwrap();
    store.execute_filling_revision(&orchestrator, &planned_task("next-2", "request-2", &epoch, plan())).unwrap();
    store.execute_filling_revision(&orchestrator, &planned_task("next-3", "request-1", &epoch, alondra_daemon_engine_model::LaunchPlan::new("elsewhere", "/tmp"))).unwrap();
    store.conn.execute("INSERT INTO task_worktree_records(task_id,path,origin,branch,discard,end) VALUES('task-1','/synthetic/Lumo/.claude/worktrees/goal','task',NULL,1,NULL)", []).unwrap();
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let projects = |state: &DomainState| state.tasks.values().map(|task| (task.id.0.clone(), task.project.clone())).collect::<Vec<_>>();
    assert_eq!(projects(&store.load().unwrap()), [("next-1".into(), Some("Quill".into())), ("next-2".into(), None), ("next-3".into(), None), ("task-1".into(), None)],
        "the project each task was created with survives a restart");

    store.conn.execute_batch("DROP TABLE task_projects").unwrap();
    drop(store);
    let mut before_projects = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert!(projects(&before_projects.load().unwrap()).iter().all(|(_, project)| project.is_none()), "the old store opens with its tasks as they were");
    assert_eq!(before_projects.fill_task_projects(Path::new("/synthetic")).unwrap(), 3);
    assert_eq!(projects(&before_projects.load().unwrap()), [("next-1".into(), Some("App".into())), ("next-2".into(), Some("Kiosk".into())),
        ("next-3".into(), None), ("task-1".into(), Some("Lumo".into()))],
        "the request's project first, else the folder of its launch plan, else that of its worktree");
    assert_eq!(before_projects.fill_task_projects(Path::new("/synthetic")).unwrap(), 0, "a task that has its project keeps it");
    drop(before_projects);
    let mut reopened = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(reopened.load().unwrap().tasks[&"task-1".into()].project.as_deref(), Some("Lumo"), "what was filled in survives a restart");
}

#[test]
fn a_store_made_before_wrap_ups_launch_plans_and_closings_opens_in_place() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    execute(&mut store, &user(), "cancel", Command::CancelTask { task_id: "task-1".into(), reason: None });
    store.begin_task_closing(&"task-1".into(), 5).unwrap();
    store.conn.execute_batch("DROP TABLE task_wrap_ups; DROP TABLE task_waits; DROP TABLE task_relations; DROP TABLE task_closings; DROP TABLE auto_launches; DROP TABLE task_launch_plans; DROP TABLE inherited_worktrees; DROP TABLE maintenance_requests; DROP TABLE cleared_requests; DROP TABLE request_origins").unwrap();
    drop(store);
    let mut reopened = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    for table in ["task_wrap_ups", "task_waits", "task_relations", "task_closings", "auto_launches", "task_launch_plans", "inherited_worktrees", "maintenance_requests", "cleared_requests", "request_origins"] {
        let count: i64 = reopened.conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap();
        assert_eq!(count, 0, "{table} is created empty");
    }
    assert!(reopened.load().unwrap().tasks[&"task-1".into()].wrap_up.is_default(), "the task decodes with the default wrap-up");
    assert_eq!(reopened.conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0)).unwrap(), SCHEMA_VERSION);
    assert!(!fixture.0.read_dir().unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains(".old-")), "nothing was moved aside");
}

#[test]
fn a_maintenance_message_stays_one_after_a_restart() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    execute(&mut store, &user(), "maintenance", Command::CreateRequest {
        request_id: "request-m".into(), body: "Launch two more".into(), auto_merge: false, maintenance: true, message: false });
    drop(store);
    let state = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap().load().unwrap();
    assert!(state.requests[&"request-m".into()].maintenance);
    assert!(!state.requests[&"request-1".into()].maintenance);
}

#[test]
fn who_raised_a_request_is_kept_after_a_restart() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    execute(&mut store, &Actor::Orchestrator { generation: 0 }, "raised", Command::CreateRequest {
        request_id: "request-o".into(), body: "Measure the SDK usage".into(), auto_merge: false, maintenance: false, message: false });
    execute(&mut store, &user(), "asked", Command::CreateRequest {
        request_id: "request-u".into(), body: "Is main green?".into(), auto_merge: false, maintenance: false, message: false });
    drop(store);
    let state = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap().load().unwrap();
    assert_eq!(state.requests[&"request-o".into()].origin, RequestOrigin::Orchestrator);
    assert_eq!(state.requests[&"request-u".into()].origin, RequestOrigin::User);
}

#[test]
fn a_cleared_request_stays_cleared_after_a_restart() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    for id in ["request-q", "request-open"] {
        execute(&mut store, &user(), id, Command::CreateRequest {
            request_id: id.into(), body: "Is main green?".into(), auto_merge: false, maintenance: false, message: false });
    }
    execute(&mut store, &user(), "answer", Command::CloseRequest { covered_by: vec![], outcome: None,
        request_id: "request-q".into(), answer: None, withdrawn: false, title: None, headline: None, folded_into: None });
    let seen = store.load().unwrap().revision;
    execute(&mut store, &user(), "clear", Command::ClearCompleted { seen });
    drop(store);
    let state = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap().load().unwrap();
    assert!(state.requests[&"request-q".into()].cleared);
    assert!(!state.requests[&"request-open".into()].cleared);
}

#[test]
fn a_message_to_the_orchestrator_stays_one_after_a_restart() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    execute(&mut store, &user(), "message", Command::CreateRequest {
        request_id: "request-q".into(), body: "Is main green?".into(), auto_merge: false, maintenance: false, message: true });
    execute(&mut store, &user(), "maintenance", Command::CreateRequest {
        request_id: "request-m".into(), body: "Launch two more".into(), auto_merge: false, maintenance: true, message: false });
    drop(store);
    let state = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap().load().unwrap();
    assert!(state.requests[&"request-q".into()].message);
    assert!(state.requests[&"request-m".into()].message, "maintenance is a message too");
    assert!(!state.requests[&"request-1".into()].message);
}

#[test]
fn a_card_reply_keeps_its_reference_and_launch_after_a_restart() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    execute(&mut store, &Actor::System, "notice", Command::PublishInformation {
        interaction_id: "weekly-notice".into(), scope: Scope::Task { task_id: "task-1".into() },
        recipient: Recipient::User, body: "The weekly report is ready.".into(), attachments: vec![],
        card: CardSpec::new(CardKind::Know, "Weekly report is ready"),
    });
    let launch = RequestLaunch {
        project: None,
        options: alondra_core::options::OptionsFile::default().resolve(None, &Default::default()).unwrap(),
        issue: None, issue_text: None, attachments: vec![attachment("att-1")],
    };
    let command = |card: &str| serde_json::from_value::<Command>(serde_json::json!({
        "kind": "create_card_reply", "request_id": "follow-up", "interaction_id": card,
        "body": "What did it do?\nI have not seen anything.",
    })).unwrap();
    let bad = envelope(&mut store, "missing-card", command("missing"));
    let before = store.load().unwrap();
    assert!(matches!(store.execute_launching(&user(), &bad, None, &launch), Err(StoreError::Domain(_))));
    assert_eq!(store.load().unwrap(), before);
    assert!(store.request_launch(&"follow-up".into()).unwrap().is_none());

    let asked = envelope(&mut store, "follow-up", command("weekly-notice"));
    let first = store.execute_launching(&user(), &asked, None, &launch).unwrap();
    let request = serde_json::to_value(&first.state.requests[&"follow-up".into()]).unwrap();
    assert_eq!(request["reply_to"], serde_json::json!({
        "interaction_id": "weekly-notice", "title": "Weekly report is ready",
        "scope": {"kind": "task", "task_id": "task-1"},
        "request_id": "request-1", "task_ids": ["task-1"],
    }));
    drop(store);

    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let state = store.load().unwrap();
    assert_eq!(serde_json::to_value(&state.requests[&"follow-up".into()]).unwrap(), request);
    assert_eq!(store.request_launch(&"follow-up".into()).unwrap(), Some(launch.clone()));
    assert!(state.requests[&"follow-up".into()].message);
    assert!(serde_json::to_value(&state.requests[&"request-1".into()]).unwrap()["reply_to"].is_null());
    let repeated = store.execute_launching(&user(), &asked, None, &launch).unwrap();
    assert_eq!(repeated.outcome, first.outcome);
    assert_eq!(store.load().unwrap().requests.len(), 2, "a retried reply is not a second message");
    store.integrity_check().unwrap();
}

#[test]
fn a_database_without_card_replies_opens_with_no_reference_on_old_messages() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    execute(&mut store, &user(), "old-message", Command::CreateRequest {
        request_id: "old-message".into(), body: "A general message".into(),
        auto_merge: false, maintenance: false, message: true,
    });
    store.conn.execute_batch("DROP TABLE IF EXISTS request_card_replies").unwrap();
    drop(store);
    let state = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap().load().unwrap();
    assert!(state.requests[&"old-message".into()].message);
    assert!(serde_json::to_value(&state.requests[&"old-message".into()]).unwrap()["reply_to"].is_null());
}

#[test]
fn a_store_made_before_messages_were_marked_marks_the_ones_the_message_route_made() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let routed = "request-0123456789abcdef0123456789abcdef";
    for (id, maintenance) in [(routed, false), ("request-m", true), ("5f1c2c1e-6d55-4a2e-9a77-0b3c1d7e9f10", false), ("request-0123456789abcdef0123456789abcdeg", false)] {
        execute(&mut store, &user(), id, Command::CreateRequest {
            request_id: id.into(), body: "Text".into(), auto_merge: false, maintenance, message: false });
    }
    store.conn.execute_batch("DROP TABLE message_requests").unwrap();
    drop(store);
    let state = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap().load().unwrap();
    let marked: BTreeSet<&str> = state.requests.values().filter(|r| r.message).map(|r| r.id.0.as_str()).collect();
    assert_eq!(marked, BTreeSet::from([routed, "request-m"]));
}

#[test]
fn task_relations_a_verdict_and_the_split_review_states_survive_a_restart() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    execute(&mut store, &Actor::System, "agent-2", Command::RegisterAgent { agent_id: "agent-2".into(), name: "Reviewer".into(), at: 0 });
    execute(&mut store, &user(), "request-title", Command::TitleRequest { request_id: "request-1".into(), title: "Useful work".into() });
    execute(&mut store, &Actor::Orchestrator { generation: 0 }, "task-2", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: "task-2".into(), request_id: "request-1".into(), title: "Review".into(), agent_id: Some("agent-2".into()),
        review_prs: false, dependencies: BTreeSet::new(), stack: None,
        launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
    });
    execute(&mut store, &user(), "relations", Command::SetRelations {
        task_id: "task-2".into(), delivered_dependencies: BTreeSet::from(["task-1".into()]), blocks: BTreeSet::from(["task-1".into()]),
    });
    present(&mut store);
    assert_eq!(store.load().unwrap().tasks[&"task-1".into()].state, TaskState::AwaitingBlocker);
    let reviewer = Actor::Agent { agent_id: "agent-2".into() };
    execute(&mut store, &reviewer, "start-review", Command::StartTask { task_id: "task-2".into() });
    execute(&mut store, &reviewer, "present-review", Command::PresentResult {
        checklist: Vec::new(),
        task_id: "task-2".into(), interaction_id: "delivery-2".into(), body: "Reviewed".into(),
        targets: vec![DeliveryTarget::Text { text: "The review".into() }], is_final: true, nothing_to_review: false, attachments: vec![],
        card: alondra_domain_model::CardSpec::delivery("Review the result", &[], true),
    });
    execute(&mut store, &reviewer, "changes", Command::RecordVerdict {
        task_id: "task-2".into(), presentation_id: "delivery-2".into(), verdict: Verdict::ChangesRequested { text: "Fix it".into(), serious_findings: Some(1) },
    });
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let state = store.load().unwrap();
    let review = &state.tasks[&"task-2".into()];
    assert_eq!((review.blocks.len(), review.delivered_dependencies.len()), (1, 1));
    assert_eq!(review.verdict, Some(Verdict::ChangesRequested { text: "Fix it".into(), serious_findings: Some(1) }));
    assert_eq!(state.tasks[&"task-1".into()].review_rounds, 1, "the round is counted on the task under review");
    assert_eq!(state.tasks[&"task-1".into()].state, TaskState::Running, "the work went back to its node");

    let pushes = |store: &DomainStore, card: &str| -> i64 {
        store.conn.query_row(
            "SELECT count(*) FROM domain_messages m JOIN domain_message_user_targets t ON t.message_id=m.id WHERE m.interaction_id=?1",
            [card], |r| r.get(0),
        ).unwrap()
    };
    assert_eq!(pushes(&store, "delivery-1"), 0, "no push while a review holds the delivery back");
    execute(&mut store, &agent(), "present-again", Command::PresentResult {
        checklist: Vec::new(),
        task_id: "task-1".into(), interaction_id: "delivery-1b".into(), body: "Fixed".into(),
        targets: vec![DeliveryTarget::Text { text: "The answer".into() }], is_final: true, nothing_to_review: false, attachments: vec![],
        card: alondra_domain_model::CardSpec::delivery("Review the result", &[], true),
    });
    execute(&mut store, &reviewer, "present-review-again", Command::PresentResult {
        checklist: Vec::new(),
        task_id: "task-2".into(), interaction_id: "delivery-2b".into(), body: "Reviewed again".into(),
        targets: vec![DeliveryTarget::Text { text: "The review".into() }], is_final: true, nothing_to_review: false, attachments: vec![],
        card: alondra_domain_model::CardSpec::delivery("Review the result", &[], true),
    });
    execute(&mut store, &reviewer, "approve", Command::RecordVerdict {
        task_id: "task-2".into(), presentation_id: "delivery-2b".into(),
        verdict: Verdict::Approved { summary: "Fine".into(), open_issues: false, serious_findings: 0 },
    });
    assert_eq!(pushes(&store, "delivery-1b"), 1, "one push when the review lets the delivery through");
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.load().unwrap().tasks[&"task-1".into()].state, TaskState::ForYourReview);
    execute(&mut store, &user(), "rename", Command::RetitleTask { task_id: "task-1".into(), title: "Goal, renamed".into() });
    assert_eq!(pushes(&store, "delivery-1b"), 1, "a restart and an unrelated command never repeat it");
    assert_eq!(pushes(&store, "delivery-1"), 0);
}

#[test]
fn a_tasks_wrap_up_survives_a_restart() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    execute(&mut store, &user(), "cancel", Command::CancelTask { task_id: "task-1".into(), reason: None });
    execute(&mut store, &Actor::System, "end", Command::RecordNodeEnd { task_id: "task-1".into(), end: NodeEnd::KeptByUser, agent_id: None });
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let wrap_up = store.load().unwrap().tasks[&"task-1".into()].wrap_up.clone();
    assert_eq!(wrap_up, WrapUp { asked_at: None, cleaned_at: None, close_cancelled: true, node: Some(NodeEnd::KeptByUser), post_merge_work: None, cleanup_turn: None, work_merged: vec![], left_undone: vec![] });

    execute(&mut store, &user(), "reopen", Command::ReopenTask { task_id: "task-1".into() });
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert!(store.load().unwrap().tasks[&"task-1".into()].wrap_up.is_default(), "a reset is written back, not left stale");
}

#[test]
fn task_closings_keep_their_wait_failures_and_card_across_a_restart() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let mut row = store.begin_task_closing(&"task-1".into(), 100).unwrap();
    assert_eq!((row.since, row.failures), (100, 0));
    row.failures = 2;
    row.last_error = Some("busy".into());
    row.next_attempt = 900;
    row.attempted_cleaned_at = Some(7);
    row.rm_started_at = Some(150);
    row.problem_id = Some("problem-close-task-1-ab".into());
    store.save_task_closing(&row).unwrap();
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.begin_task_closing(&"task-1".into(), 5_000).unwrap(), row, "the wait is not restarted");
    assert_eq!(store.task_closings().unwrap(), vec![row]);
    store.forget_task_closing(&"task-1".into()).unwrap();
    assert_eq!(store.task_closing(&"task-1".into()).unwrap(), None);
}

fn plan() -> alondra_daemon_engine_model::LaunchPlan {
    alondra_daemon_engine_model::LaunchPlan {
        name: "app/next".into(), cwd: "/synthetic/App".into(), mission: None, model: Some("sonnet".into()), effort: None,
        approach: None, reason: Some("clear".into()), role: Some(alondra_domain_model::TaskRole::Implementation), tags: None, project: None, stages: None,
    }
}

fn planned_task(id: &str, request: &str, epoch: &alondra_domain_model::DataEpoch, plan: alondra_daemon_engine_model::LaunchPlan) -> CommandEnvelope {
    CommandEnvelope {
        protocol_version: 2, data_epoch: epoch.clone(), command_id: format!("plan-{id}").into(), expected_revision: 0,
        command: Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: id.into(), request_id: request.into(), title: "Next".into(), agent_id: None,
            review_prs: false, dependencies: Default::default(), stack: None, launch: Some(plan) },
    }
}

#[test]
fn a_launch_plan_is_stored_with_its_task_in_one_transaction() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    execute(&mut store, &user(), "title", Command::TitleRequest { request_id: "request-1".into(), title: "Work".into() });
    let epoch = store.load().unwrap().data_epoch.clone();
    let orchestrator = Actor::Orchestrator { generation: 0 };

    let refused = store.execute_filling_revision(&orchestrator, &planned_task("next-1", "no-such-request", &epoch, plan()));
    assert!(matches!(refused, Err(StoreError::Domain(_))));
    assert_eq!(store.launch_plan(&"next-1".into()).unwrap(), None, "a refused command stores no plan");

    store.execute_filling_revision(&orchestrator, &planned_task("next-1", "request-1", &epoch, plan())).unwrap();
    assert_eq!(store.launch_plan(&"next-1".into()).unwrap(), Some(plan()));
    assert_eq!(store.task_roles().unwrap().get(&TaskId::from("next-1")).map(String::as_str), Some("implementation"));

    let replay = store.execute_filling_revision(&orchestrator, &planned_task("next-1", "request-1", &epoch, plan())).unwrap();
    assert!(replay.replayed);
    let other = alondra_daemon_engine_model::LaunchPlan { name: "app/other".into(), ..plan() };
    assert!(store.execute_filling_revision(&orchestrator, &planned_task("next-1", "request-1", &epoch, other)).is_err(), "the same command with another plan");
    assert_eq!(store.launch_plan(&"next-1".into()).unwrap(), Some(plan()), "a replay does not write the plan again");
    drop(store);
    let reopened = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(reopened.launch_plan(&"next-1".into()).unwrap(), Some(plan()), "the plan survives a restart");
}

#[test]
fn a_failed_start_retry_is_kept_until_it_is_cleared() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let task: TaskId = "task-1".into();
    store.set_start_retry(&task, Some((2, 900))).unwrap();
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.start_retries().unwrap().get(&task), Some(&(2, 900)), "it survives a restart");
    store.set_start_retry(&task, None).unwrap();
    assert!(store.start_retries().unwrap().is_empty());
}

#[test]
fn an_automatic_launch_is_claimed_once_per_task() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let task: TaskId = "task-1".into();
    assert!(store.claim_auto_launch(&task, 1, false).unwrap());
    assert!(!store.claim_auto_launch(&task, 2, false).unwrap(), "taken");
    assert!(!store.claim_auto_launch(&task, 3, true).unwrap(), "a launching row is not retaken");
    store.set_auto_launch(&task, AutoLaunchState::Blocked, Some(AutoLaunchReason::UsageExhausted), Some("later"), 4).unwrap();
    assert!(!store.claim_auto_launch(&task, 5, false).unwrap(), "blocked stays blocked without a retry");
    assert!(store.claim_auto_launch(&task, 6, true).unwrap());
    assert_eq!(store.auto_launch(&task).unwrap().unwrap().state, AutoLaunchState::Launching);
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.auto_launches().unwrap().len(), 1, "the claim survives a restart");
    store.forget_auto_launch(&task).unwrap();
    assert_eq!(store.auto_launch(&task).unwrap(), None);
}

#[test]
fn the_orchestrators_session_survives_a_restart_and_a_new_one_replaces_it() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.load().unwrap().orchestrator_session, None);
    execute(&mut store, &Actor::System, "bind-1", Command::BindOrchestratorSession { session_id: "session-1".into() });
    execute(&mut store, &Actor::System, "bind-2", Command::BindOrchestratorSession { session_id: "session-2".into() });
    drop(store);
    let mut reopened = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(reopened.load().unwrap().orchestrator_session, Some("session-2".into()));
}

fn revision_times_fixture() -> DomainStore {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE command_audit(revision INTEGER PRIMARY KEY,at INTEGER NOT NULL);").unwrap();
    DomainStore::from_connection(conn, &alondra_domain_rules::Rules)
}

#[test]
fn revision_times_batch_preserves_all_keys_and_timestamps_with_two_sql_reads() {
    let mut store = revision_times_fixture();
    let compile_options = store.conn.prepare("PRAGMA compile_options").unwrap()
        .query_map([], |row| row.get::<_, String>(0)).unwrap()
        .collect::<rusqlite::Result<Vec<_>>>().unwrap();
    let variable_limit: usize = compile_options.iter().find_map(|option|
        option.strip_prefix("MAX_VARIABLE_NUMBER=").map(|value| value.parse().unwrap())
    ).expect("bundled SQLite reports its variable limit");
    assert!(variable_limit >= 512, "{variable_limit}");
    let marks = vec!["?"; 512].join(",");
    let count: i64 = store.conn.prepare(&format!("SELECT count(*) FROM command_audit WHERE revision IN ({marks})"))
        .unwrap().query_row(rusqlite::params_from_iter(0..512), |row| row.get(0)).unwrap();
    assert_eq!(count, 0);
    for revision in 1..=669_i64 {
        store.conn.execute("INSERT INTO command_audit VALUES(?1,?2)", params![revision, revision * 17]).unwrap();
    }
    let revisions = (1..=669).rev().collect::<Vec<Revision>>();
    let expected = (1..=669).map(|revision| (revision as Revision, revision * 17)).collect::<std::collections::BTreeMap<_, _>>();
    store.begin_live_read_trace();
    assert_eq!(store.revision_times(&revisions).unwrap(), expected);
    let trace = store.end_live_read_trace();
    assert_eq!(trace.len(), 1);
    assert_eq!(trace[0].rows, 669);
    assert!(!trace[0].failed);
    assert_eq!(trace[0].statement_attempts, 2, "669 revision lookups use two bounded queries");
    store.begin_live_read_trace();
    assert_eq!(store.revision_times(&revisions[..513]).unwrap().len(), 513);
    assert_eq!(store.end_live_read_trace()[0].statement_attempts, 2);
}

#[test]
fn revision_times_batch_preserves_missing_duplicates_wrapping_and_fresh_timestamps() {
    let store = revision_times_fixture();
    store.conn.execute_batch("INSERT INTO command_audit VALUES(2,20),(4,40),(-1,90);").unwrap();
    let requested = [4, 2, 4, 99, Revision::MAX];
    let expected = [(2,20),(4,40),(Revision::MAX,90)].into_iter().collect();
    assert_eq!(store.revision_times(&requested).unwrap(), expected);
    assert!(store.revision_times(&[]).unwrap().is_empty());
    store.conn.execute("UPDATE command_audit SET at=41 WHERE revision=4", []).unwrap();
    assert_eq!(store.revision_times(&requested).unwrap().get(&4), Some(&41));
    store.conn.execute("DELETE FROM command_audit WHERE revision=2", []).unwrap();
    assert!(!store.revision_times(&requested).unwrap().contains_key(&2));
}

#[test]
fn revision_times_batch_preserves_empty_schema_errors_and_invalid_timestamp_errors() {
    let missing = DomainStore::from_connection(Connection::open_in_memory().unwrap(), &alondra_domain_rules::Rules);
    assert!(missing.revision_times(&[]).is_err());
    assert!(missing.revision_times(&[1]).is_err());
    let store = revision_times_fixture();
    store.conn.execute("INSERT INTO command_audit VALUES(1,'invalid')", []).unwrap();
    assert!(store.revision_times(&[1]).is_err());
    assert!(store.revision_times(&[2]).unwrap().is_empty());
    assert!(store.revision_times(&[]).unwrap().is_empty());
    store.conn.execute_batch("DROP TABLE command_audit; CREATE TABLE command_audit(revision INTEGER PRIMARY KEY);").unwrap();
    assert!(store.revision_times(&[]).is_err());
    assert!(store.revision_times(&[1]).is_err());
}
#[test]
fn an_approved_plan_s_checklist_and_the_final_delivery_s_marks_survive_a_restart() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let plan = "# Goal\n\n- [ ] Write the answer\n- [ ] Check it\n";
    let held = |id: &str| Command::HoldHook {
        interaction_id: id.into(), task_id: "task-1".into(), agent_id: "agent-1".into(), hold: Hold::Plan,
        body: plan.into(), options: Hold::Plan.options(),
        card: CardSpec::new(CardKind::Review, "Goal").content(ContentKind::Plan, plan),
    };
    let approve = |id: &str| Command::AnswerQuestion { attachments: vec![], interaction_id: id.into(), option_id: Hold::APPROVE.into(), inputs: Default::default() };
    execute(&mut store, &Actor::System, "plan-1", held("plan-1"));
    execute(&mut store, &user(), "approve-1", approve("plan-1"));
    execute(&mut store, &Actor::System, "plan-2", held("plan-2"));
    execute(&mut store, &user(), "approve-2", approve("plan-2"));
    let evidence = |value: &str| vec![Evidence { kind: EvidenceKind::Command, value: value.into(), detail: Some("passed".into()) }];
    let marks = vec![ChecklistMark { item: "1".into(), evidence: evidence("make answer") }, ChecklistMark { item: "2".into(), evidence: evidence("make check") }];
    let targets = vec![DeliveryTarget::Text { text: "The answer".into() }];
    execute(&mut store, &agent(), "present", Command::PresentResult {
        checklist: marks.clone(), attachments: vec![], task_id: "task-1".into(), interaction_id: "delivery-1".into(),
        body: "Finished the answer".into(), card: CardSpec::delivery("Review the result", &targets, true), targets,
        is_final: true, nothing_to_review: false,
    });
    assert_eq!(count(&store, "task_checklists"), 1, "a later approved plan replaces the task's checklist");
    drop(store);
    let mut restarted = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let state = restarted.load().unwrap();
    assert_eq!(state.checklists[&TaskId::from("task-1")].plan, InteractionId::from("plan-2"));
    assert_eq!(state.checklists[&TaskId::from("task-1")].items.len(), 2);
    assert_eq!(state.checklist_marks[&InteractionId::from("delivery-1")], marks);
}

#[test]
fn an_approved_proposed_plan_its_request_and_the_new_task_s_scope_survive_a_restart() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let plan = "# Index the library\n\n- [ ] Store feature prints\n- [ ] Follow changes\n";
    let targets = vec![DeliveryTarget::Text { text: "Report".into() }];
    let mut card = CardSpec::delivery("Read the report", &targets, true).plan(plan);
    card.kept_at = Some("/home/files/results/task-1/report.md".into());
    execute(&mut store, &agent(), "present", Command::PresentResult {
        checklist: vec![], attachments: vec![], task_id: "task-1".into(), interaction_id: "report".into(),
        body: "Read the report".into(), card, targets: targets.clone(), is_final: true, nothing_to_review: false,
    });
    execute(&mut store, &user(), "implement", Command::DecideProposedPlan { presentation_id: "report".into(), targets, choice: PlanChoice::Implement });
    let message: String = store.conn.query_row("SELECT message FROM domain_messages WHERE recipient_kind='orchestrator' ORDER BY id DESC LIMIT 1", [], |row| row.get(0)).unwrap();
    assert!(message.contains("approved the plan") && message.contains("implement-report") && message.contains("dependencies on task-1"), "{message}");
    let orchestrator = Actor::Orchestrator { generation: 0 };
    execute(&mut store, &orchestrator, "title", Command::TitleRequest { request_id: "implement-report".into(), title: "Index the library".into() });
    execute(&mut store, &orchestrator, "build", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: "build".into(), request_id: "implement-report".into(), title: "Index the library".into(), agent_id: None,
        review_prs: false, dependencies: Default::default(), stack: None, launch: Some(LaunchPlan::new("build", "/tmp/repo")),
    });
    execute(&mut store, &orchestrator, "follow", Command::CreateTask { priority: Default::default(),
        plan_items: Some(PlanItems { from_task: "build".into(), items: vec!["2".into()] }), continues: None,
        task_id: "follow".into(), request_id: "implement-report".into(), title: "Follow changes".into(), agent_id: None,
        review_prs: false, dependencies: ["build".into()].into(), stack: None, launch: Some(LaunchPlan::new("follow", "/tmp/repo")),
    });
    drop(store);
    let mut restarted = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let state = restarted.load().unwrap();
    let ids = |task: &str| state.checklists[&TaskId::from(task)].items.iter().map(|item| item.id.clone()).collect::<Vec<_>>();
    assert_eq!((ids("build"), ids("follow")), (vec!["1".to_owned()], vec!["2".to_owned()]), "a phase's points stay split after a restart");
    assert_eq!(state.request_plans[&RequestId::from("implement-report")], ApprovedPlan { task_id: "task-1".into(), presentation_id: "report".into() });
    assert_eq!(state.requests[&RequestId::from("implement-report")].body, plan);
    assert_eq!(state.checklists[&TaskId::from("build")].plan, InteractionId::from("report"));
    let card = &state.interactions[&InteractionId::from("report")].card;
    assert_eq!((card.plan.as_deref(), card.kept_at.as_deref()), (Some(plan), Some("/home/files/results/task-1/report.md")));
}

/// The journal rules the task columns: a column edited behind it after a commit makes the store
/// refuse to load, naming the task and how it disagrees, and nothing writes the column back.
#[test]
fn a_lifecycle_column_edited_behind_the_journal_is_refused_not_repaired() {
    for (column, edit) in [
        ("node", "UPDATE tasks SET agent_id=NULL WHERE id='task-1'"),
        ("start", "UPDATE tasks SET started=0 WHERE id='task-1'"),
        ("state", "UPDATE tasks SET state='done' WHERE id='task-1'"),
    ] {
        let fixture = Fixture::new();
        let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
        seeded(&mut store);
        execute(&mut store, &agent(), "start", Command::StartTask { task_id: "task-1".into() });
        store.conn.execute(edit, []).unwrap();
        let edited: (Option<String>, i64, String) = store.conn.query_row("SELECT agent_id,started,state FROM tasks WHERE id='task-1'", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
        drop(store);
        let error = match DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules) {
            Ok(mut store) => store.load().map(|_| ()).unwrap_err(),
            Err(error) => error,
        };
        let message = format!("{error:#}");
        assert!(message.contains("the aggregate rules: task task-1"), "{column}: {message}");
        let conn = rusqlite::Connection::open(fixture.path()).unwrap();
        let kept: (Option<String>, i64, String) = conn.query_row("SELECT agent_id,started,state FROM tasks WHERE id='task-1'", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
        assert_eq!(kept, edited, "{column}: the edited column is left as it is, never repaired");
    }
}

/// A command about another task never moves this one: its journal and columns stay as they were.
#[test]
fn a_command_about_another_task_leaves_a_task_as_its_journal_left_it() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    execute(&mut store, &agent(), "start", Command::StartTask { task_id: "task-1".into() });
    let before = store.load().unwrap();
    let events = |store: &DomainStore| -> i64 { store.conn.query_row("SELECT count(*) FROM lifecycle_events WHERE task_id='task-1'", [], |r| r.get(0)).unwrap() };
    let kept = events(&store);
    execute(&mut store, &Actor::System, "last-words", Command::RecordLastWords { agent_id: "agent-1".into(), text: "Still here".into() });
    execute(&mut store, &Actor::System, "listed", Command::ReviewWaits);
    let after = store.load().unwrap();
    assert_eq!(after.tasks[&TaskId::from("task-1")].state, before.tasks[&TaskId::from("task-1")].state);
    assert_eq!(after.tasks[&TaskId::from("task-1")].agent_id, before.tasks[&TaskId::from("task-1")].agent_id);
    assert_eq!(after.tasks[&TaskId::from("task-1")].started, before.tasks[&TaskId::from("task-1")].started);
    assert_eq!(after.lifecycle_journal, before.lifecycle_journal);
    assert_eq!(events(&store), kept);
}

/// A task stored waiting for another before its lifecycle recorded the wait loads as it was kept,
/// and the first command after the daemon starts records the wait: from then on it waits for that
/// task in its lifecycle, not for a slot.
#[test]
fn a_stored_wait_from_before_the_lifecycle_recorded_it_is_recorded_on_the_first_command() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    execute(&mut store, &Actor::Orchestrator { generation: 0 }, "title", Command::TitleRequest { request_id: "request-1".into(), title: "Goal".into() });
    execute(&mut store, &Actor::Orchestrator { generation: 0 }, "waiting", Command::CreateTask { priority: Default::default(),
        task_id: "task-2".into(), request_id: "request-1".into(), title: "After the goal".into(), agent_id: None, review_prs: false,
        dependencies: BTreeSet::from([TaskId::from("task-1")]), stack: None,
        launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")), plan_items: None, continues: None,
    });
    let waiting = TaskId::from("task-2");
    let recorded = store.load().unwrap().lifecycle_journal.read(&waiting).unwrap().clone();
    assert!(matches!(recorded.last(), Some(alondra_domain_model::LifecycleRecord::WaitsForTasks { .. })), "creating the task records its wait: {recorded:?}");
    drop(store);
    let conn = rusqlite::Connection::open(fixture.path()).unwrap();
    let retained: String = conn.query_row("SELECT sql FROM sqlite_master WHERE name='lifecycle_event_retained'", [], |r| r.get(0)).unwrap();
    conn.execute_batch("DROP TRIGGER lifecycle_event_retained;
        DELETE FROM lifecycle_dependencies WHERE task_id='task-2';
        DELETE FROM lifecycle_events WHERE task_id='task-2' AND revision=(SELECT max(revision) FROM lifecycle_events WHERE task_id='task-2');
        UPDATE lifecycle_tasks SET revision=revision-1 WHERE task_id='task-2';").unwrap();
    conn.execute_batch(&retained).unwrap();
    drop(conn);

    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let old = store.load().unwrap();
    assert_eq!(old.tasks[&waiting].state, TaskState::WaitingDependency, "the row kept the wait");
    assert_eq!(old.lifecycle_journal.read(&waiting).unwrap().len() + 1, recorded.len(), "the journal is the one kept before the wait was recorded");
    let owed = |s: &DomainState| s.obligation_of(&waiting).map(|owed| (owed.party, owed.owed));
    assert_eq!(owed(&old), Some((alondra_domain::Party::Capacity(alondra_domain::Capacity::Gate), alondra_domain::Owed::Room(alondra_domain::Capacity::Gate))), "before the first command it reads as a wait for a slot");

    execute(&mut store, &Actor::System, "listed", Command::ReviewWaits);
    let migrated = store.load().unwrap();
    assert_eq!(migrated.lifecycle_journal.read(&waiting).unwrap(), recorded, "the first command records the wait it lacked");
    assert_eq!(owed(&migrated), Some((alondra_domain::Party::Tasks, alondra_domain::Owed::Tasks)));
    let dependencies: Vec<String> = store.conn.prepare("SELECT dependency_id FROM lifecycle_dependencies WHERE task_id='task-2'").unwrap()
        .query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(dependencies, ["task-1"]);
}

/// The retention lets go of the texts of an ended task's inputs. The state the store keeps after
/// it, which the next owner transaction starts from, is the one a reload reads: without them.
#[test]
fn the_texts_the_retention_lets_go_of_leave_the_state_the_store_keeps() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    admit(&mut store, alondra_core::accounts::Provider::Claude);
    execute(&mut store, &Actor::System, "tell", Command::TellNode {
        task_id: "task-1".into(), text: "Add the changelog too".into(), from_user: false, answers: None,
    });
    execute(&mut store, &user(), "cancel", Command::CancelTask { task_id: "task-1".into(), reason: None });
    execute(&mut store, &Actor::System, "end", Command::RecordNodeEnd {
        task_id: "task-1".into(), end: NodeEnd::Closed, agent_id: Some("agent-1".into()),
    });
    let told_text = |state: &DomainState| -> Vec<bool> {
        state.lifecycle_journal.read(&TaskId::from("task-1")).unwrap().iter()
            .filter_map(|record| match record { LifecycleRecord::Told { text, .. } => Some(text.is_some()), _ => None })
            .collect()
    };
    assert_eq!(store.load().unwrap().tasks[&TaskId::from("task-1")].state, TaskState::Cancelled);
    assert_eq!(told_text(&store.load().unwrap()), [true], "the node is told what it goes on with");

    assert!(store.retain_evidence(16).unwrap().texts_released > 0);
    let kept = store.load().unwrap();
    assert_eq!(told_text(&kept), [false], "the journal lets go of the text the store let go of");
    let mut reloaded = repository::load(&store.conn).unwrap();
    reloaded.mcp = kept.mcp.clone();
    assert!(reloaded == *kept, "the state the store keeps is the one a reload reads");
    let words = envelope(&mut store, "last-words", Command::RecordLastWords { agent_id: "agent-1".into(), text: "Done".into() });
    let scope = alondra_store::AuthorityScope::new(kept.data_epoch.clone()).unwrap();
    store.own(scope, |owner| owner.stage_command(&Actor::System, &words, Attached::None).map(drop))
        .expect("an owner transaction starts from that state");
}

/// The lifecycle journal survives a restart as it was written, append-only, and a store whose
/// task columns were edited behind the journal refuses to load instead of repairing them.
#[test]
fn the_lifecycle_journal_is_persisted_append_only_and_read_back_on_restart() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    execute(&mut store, &agent(), "start", Command::StartTask { task_id: "task-1".into() });
    execute(&mut store, &user(), "cancel", Command::CancelTask { task_id: "task-1".into(), reason: None });
    let state = store.load().unwrap();
    let task = &state.tasks[&TaskId::from("task-1")];
    assert_eq!((task.state, task.ending), (TaskState::Closing, Some(alondra_domain_model::TaskEnding::Cancelling)));
    assert_eq!(count(&store, "lifecycle_events") + 1, state.lifecycle_journal.records(&TaskId::from("task-1")) as i64, "every record after the plan is one event of the store");
    let expected = store.load().unwrap();
    drop(store);

    let mut restarted = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(restarted.load().unwrap(), expected, "the journal and the ending it yields come back");
    execute(&mut restarted, &Actor::System, "end", Command::RecordNodeEnd {
        task_id: "task-1".into(), end: NodeEnd::Closed, agent_id: Some("agent-1".into()),
    });
    let state = restarted.load().unwrap();
    assert_eq!(state.tasks[&TaskId::from("task-1")].state, TaskState::Cancelled);
    let kept = count(&restarted, "lifecycle_events");
    assert_eq!(kept + 1, state.lifecycle_journal.records(&TaskId::from("task-1")) as i64);
    restarted.conn.execute("UPDATE tasks SET state='running', running_reason='working' WHERE id='task-1'", []).unwrap();
    drop(restarted);

    let error = match DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules) {
        Ok(mut store) => store.load().map(|_| ()).unwrap_err(),
        Err(error) => error,
    };
    assert!(format!("{error:#}").contains("the aggregate rules"), "{error:#}");
}

/// An event of the journal moved out of its place by hand after a commit makes the store refuse
/// to load: the journal is not repaired from the task's columns either.
#[test]
fn a_journal_event_edited_behind_the_store_is_refused() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    execute(&mut store, &agent(), "start", Command::StartTask { task_id: "task-1".into() });
    let trigger: String = store.conn.query_row("SELECT sql FROM sqlite_master WHERE name='lifecycle_event_immutable'", [], |r| r.get(0)).unwrap();
    store.conn.execute_batch("DROP TRIGGER lifecycle_event_immutable").unwrap();
    let changed = store.conn.execute("UPDATE lifecycle_events SET revision=revision+5 WHERE task_id='task-1' AND revision=(SELECT max(revision) FROM lifecycle_events WHERE task_id='task-1')", []).unwrap();
    assert_eq!(changed, 1, "the last event is moved out of its place");
    store.conn.execute_batch(&trigger).unwrap();
    drop(store);
    let error = match DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules) {
        Ok(mut store) => store.load().map(|_| ()).unwrap_err(),
        Err(error) => error,
    };
    assert!(format!("{error:#}").contains("CorruptJournal"), "{error:#}");
}


/// Only the store writes the journal: no SQL of the daemon inserts, changes or deletes its rows.
#[test]
fn no_daemon_code_writes_the_journal_tables_but_the_store() {
    for (name, source) in [
        ("domain_store.rs", include_str!("lib.rs")),
        ("repository.rs", include_str!("repository.rs")),
        ("command.rs", include_str!("command.rs")),
        ("owner.rs", include_str!("owner.rs")),
        ("lifecycle_migration.rs", include_str!("lifecycle_migration.rs")),
    ] {
        for write in ["INSERT INTO lifecycle_", "INSERT OR IGNORE INTO lifecycle_", "UPDATE lifecycle_", "DELETE FROM lifecycle_", "REPLACE INTO lifecycle_"] {
            assert!(!source.contains(write), "{name} writes the journal: {write}");
        }
    }
}

#[test]
fn a_read_transaction_reads_one_commit_while_the_writer_writes_beside_it() {
    let fixture = Fixture::new();
    let mut writer = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut writer);
    let reader: alondra_foundation::runtime_mutex::RuntimeMutex<Box<dyn alondra_engine_ports::journal::Journal>> = alondra_foundation::runtime_mutex::RuntimeMutex::new(Box::new(DomainStore::open_readonly(&fixture.path(), &alondra_domain_rules::Rules).unwrap()));
    let before = writer.request_times().unwrap();
    let (mark, newest) = alondra_engine_ports::journal::ReadTransaction::begin(reader.lock().unwrap()).read_mark().unwrap();
    {
        let read = alondra_engine_ports::journal::ReadTransaction::begin(reader.lock().unwrap());
        assert_eq!(read.request_times().unwrap(), before);
        writer.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        writer.set_start_retry(&"task-1".into(), Some((1, 2))).unwrap();
        assert!(read.start_retries().unwrap().is_empty(), "a write not committed yet is never read");
        writer.conn.execute_batch("COMMIT").unwrap();
        let during = envelope(&mut writer, "during-read", Command::CreateRequest {
            request_id: "during".into(), body: "Committed while a view reads".into(), auto_merge: false, maintenance: false, message: false,
        });
        writer.execute_authenticated(&user(), &during, None).unwrap();
        assert_eq!(read.request_times().unwrap(), before, "a commit after the read began is not mixed into it");
        assert!(read.start_retries().unwrap().is_empty());
        assert_eq!(read.read_mark().unwrap(), (mark, newest));
    }
    let read = alondra_engine_ports::journal::ReadTransaction::begin(reader.lock().unwrap());
    assert!(read.request_times().unwrap().contains_key(&"during".into()));
    assert!(read.start_retries().unwrap().contains_key(&"task-1".into()));
    let (after, latest) = read.read_mark().unwrap();
    assert!(after != mark && latest > newest, "the next read sees both commits and its mark moved");
}

#[test]
fn read_changes_follow_commits_not_setters_or_rolled_back_writes() {
    let fixture = Fixture::new();
    let mut writer = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut writer);
    let reader = std::sync::Mutex::new(DomainStore::open_readonly(&fixture.path(), &alondra_domain_rules::Rules).unwrap());
    let task = TaskId::from("task-1");
    let before = ReadTransaction::begin(reader.lock().unwrap()).read_cursor().unwrap();
    writer.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
    writer.set_start_retry(&task, Some((1, 20))).unwrap();
    {
        let read = ReadTransaction::begin(reader.lock().unwrap());
        assert_eq!(read.changes_since(&before).changed, ReadChange::Unchanged);
        assert!(read.start_retries().unwrap().is_empty());
    }
    writer.conn.execute_batch("ROLLBACK").unwrap();
    {
        let read = ReadTransaction::begin(reader.lock().unwrap());
        assert_eq!(read.changes_since(&before).changed, ReadChange::Unchanged);
        assert!(read.start_retries().unwrap().is_empty());
    }
    {
        let read = ReadTransaction::begin(reader.lock().unwrap());
        assert_eq!(read.read_cursor().unwrap(), before);
        writer.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        writer.set_start_retry(&task, Some((2, 30))).unwrap();
        writer.conn.execute_batch("COMMIT").unwrap();
        assert_eq!(read.changes_since(&before).changed, ReadChange::Unchanged,
            "a pinned reader describes its original committed snapshot");
        assert!(read.start_retries().unwrap().is_empty());
    }
    let read = ReadTransaction::begin(reader.lock().unwrap());
    let delta = read.changes_since(&before);
    assert_eq!(delta.changed, ReadChange::Reset, "the next transaction observes the unknown commit");
    assert_eq!(read.start_retries().unwrap().get(&task), Some(&(2, 30)));
    assert_eq!(read.changes_since(&delta.through.unwrap()).changed, ReadChange::Unchanged);
}

#[test]
fn read_changes_reset_for_auxiliary_setters_and_unannotated_external_sql() {
    let fixture = Fixture::new();
    let mut writer = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut writer);
    let reader = std::sync::Mutex::new(DomainStore::open_readonly(&fixture.path(), &alondra_domain_rules::Rules).unwrap());
    let mut cursor = ReadTransaction::begin(reader.lock().unwrap()).read_cursor().unwrap();
    let mut reset = || {
        let read = ReadTransaction::begin(reader.lock().unwrap());
        let delta = read.changes_since(&cursor);
        assert_eq!(delta.changed, ReadChange::Reset);
        cursor = delta.through.unwrap();
    };
    writer.set_launch_refusal(&"task-1".into(), Some(("launch_failed", None)), 10).unwrap();
    reset();
    writer.set_cancel_reason(&"task-1".into(), "No longer needed").unwrap();
    reset();
    writer.record_allowed_rule(&alondra_daemon_engine_model::AllowedRule {
        id: 0, repo: "/work/project".into(), settings: "/work/settings.json".into(),
        rule: "Read(*)".into(), added_at: 11, task_id: None,
        interaction_id: "permission".into(), machine: "test-machine".into(),
        state: alondra_daemon_engine_model::RuleState::Active,
    }).unwrap();
    reset();
    let rule = writer.allowed_rules().unwrap()[0].id;
    writer.set_allowed_rule_state(rule, alondra_daemon_engine_model::RuleState::Removed).unwrap();
    reset();
    let external = Connection::open(fixture.path()).unwrap();
    external.execute("INSERT INTO start_retries(task_id,attempts,retry_at) VALUES(?1,?2,?3)", params!["task-1", 3, 40]).unwrap();
    reset();
    assert_eq!(ReadTransaction::begin(reader.lock().unwrap()).start_retries().unwrap().get(&"task-1".into()), Some(&(3, 40)));
}

#[test]
fn read_changes_cannot_reuse_a_cursor_from_another_reader_or_a_reopened_connection() {
    let fixture = Fixture::new();
    let mut writer = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut writer);
    let first = std::sync::Mutex::new(DomainStore::open_readonly(&fixture.path(), &alondra_domain_rules::Rules).unwrap());
    let before = ReadTransaction::begin(first.lock().unwrap()).read_cursor().unwrap();
    let other = std::sync::Mutex::new(DomainStore::open_readonly(&fixture.path(), &alondra_domain_rules::Rules).unwrap());
    let read = ReadTransaction::begin(other.lock().unwrap());
    assert_eq!(read.changes_since(&before).changed, ReadChange::Reset);
    drop(read);
    drop(first);
    let reopened = std::sync::Mutex::new(DomainStore::open_readonly(&fixture.path(), &alondra_domain_rules::Rules).unwrap());
    assert_eq!(ReadTransaction::begin(reopened.lock().unwrap()).changes_since(&before).changed, ReadChange::Reset);
}

#[test]
fn read_change_errors_fail_closed_and_invalidate_older_boundaries_after_recovery() {
    let fixture = Fixture::new();
    let mut writer = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut writer);
    let reader = std::sync::Mutex::new(DomainStore::open_readonly(&fixture.path(), &alondra_domain_rules::Rules).unwrap());
    let before;
    let original_mark;
    {
        let read = ReadTransaction::begin(reader.lock().unwrap());
        before = read.read_cursor().unwrap();
        original_mark = read.read_mark().unwrap();
        read.conn.execute_batch("COMMIT").unwrap();
        let delta = read.changes_since(&before);
        assert_eq!(delta.changed, ReadChange::Reset);
        assert!(delta.through.is_none(), "a missing read transaction has no usable boundary");
    }
    {
        let read = ReadTransaction::begin(reader.lock().unwrap());
        assert_eq!(read.read_mark().unwrap(), original_mark, "the database itself did not change");
        assert_eq!(read.changes_since(&before).changed, ReadChange::Reset, "an error invalidates the old identity");
    }
    let writer = std::sync::Mutex::new(writer);
    let read = ReadTransaction::begin(writer.lock().unwrap());
    let delta = read.changes_since(&before);
    assert_eq!(delta.changed, ReadChange::Reset);
    assert!(delta.through.is_none(), "a writable connection cannot certify a committed reader boundary");
}

#[test]
fn launched_tasks_answers_for_every_task_in_one_statement() {
    use crate::model_metrics::{Decision, DecisionKind};
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    for kind in [DecisionKind::Send, DecisionKind::Relaunch] {
        store.record_model_decision(&Decision { task_id: "task-1".into(), request_id: "request-1".into(), agent_id: None,
            at: 1, kind, model: None, effort: None, approach: None, chosen_by: alondra_domain_model::ModelChooser::Orchestrator,
            reason: None, title: "task-1".into(), provider: None, tags: None }).unwrap();
    }
    let asked: Vec<TaskId> = ["task-1", "never"].map(TaskId::from).into();
    let launched = store.launched_tasks(&asked).unwrap();
    assert_eq!(launched, ["task-1"].map(TaskId::from).into());
    for task in &asked {
        assert_eq!(launched.contains(task), store.task_was_launched(task).unwrap(), "{task:?}");
    }
    assert!(store.launched_tasks(&[]).unwrap().is_empty());
}

#[test]
fn the_slot_of_a_task_is_stored_and_a_store_of_before_opens_with_none() {
    let fixture = Fixture::new();
    let path = fixture.path();
    let open = || DomainStore::open(&path, &alondra_domain_rules::Rules).unwrap();
    let mut store = open();
    seeded(&mut store);
    store.conn.execute("UPDATE tasks SET slot_since=3 WHERE id='task-1'", []).unwrap();
    drop(store);

    let mut store = open();
    assert_eq!(store.load().unwrap().tasks[&TaskId::from("task-1")].slot_since, Some(3));
    store.conn.execute_batch("ALTER TABLE tasks DROP COLUMN slot_since;").unwrap();
    drop(store);

    assert_eq!(open().load().unwrap().tasks[&TaskId::from("task-1")].slot_since, None);
}

#[test]
fn snooze_survives_reopening_an_old_store_and_clears_its_sql_column_on_return() {
    let fixture = Fixture::new();
    let path = fixture.path();
    let mut store = DomainStore::open(&path, &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    present(&mut store);
    store.conn.execute_batch("ALTER TABLE interactions DROP COLUMN snoozed_until; ALTER TABLE interactions DROP COLUMN resurfaced_at_revision;").unwrap();
    drop(store);

    let mut store = DomainStore::open(&path, &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.load().unwrap().interactions[&InteractionId::from("delivery-1")].snoozed_until, None);
    execute(&mut store, &user(), "snooze", Command::SnoozeCard { interaction_id: "delivery-1".into(), until: 200, now: 100 });
    drop(store);
    let mut store = DomainStore::open(&path, &alondra_domain_rules::Rules).unwrap();
    let state = store.load().unwrap();
    let index = ReadIndex::build(&state);
    assert!(index.waiting().is_empty());
    assert_eq!(index.snoozed()[0].until, 200);
    assert!(index.task(&"task-1".into()).unwrap().waits_for_user);

    let commit = execute(&mut store, &Actor::System, "return", Command::ResurfaceDueCards { now: 200 });
    let returned = commit.state.interactions[&InteractionId::from("delivery-1")].resurfaced_at_revision;
    assert!(returned.is_some());
    let (until, revision): (Option<i64>, Option<i64>) = store.conn.query_row(
        "SELECT snoozed_until,resurfaced_at_revision FROM interactions WHERE id='delivery-1'", [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
    assert_eq!(until, None);
    assert_eq!(revision, returned.map(|revision| revision as i64));
    assert_eq!(store.conn.query_row("SELECT count(*) FROM domain_message_user_targets targets JOIN domain_messages messages ON messages.id=targets.message_id WHERE messages.revision=?1 AND messages.interaction_id='delivery-1'", [commit.state.revision as i64], |row| row.get::<_, i64>(0)).unwrap(), 1);
    drop(store);
    let mut store = DomainStore::open(&path, &alondra_domain_rules::Rules).unwrap();
    let state = store.load().unwrap();
    assert_eq!(state.interactions[&InteractionId::from("delivery-1")].snoozed_until, None);
    assert_eq!(state.interactions[&InteractionId::from("delivery-1")].resurfaced_at_revision, returned);
    assert_eq!(ReadIndex::build(&state).waiting()[0].id, "interaction:delivery-1");
}

#[test]
fn a_database_from_before_typed_cards_gets_them_once_from_what_alondra_wrote() {
    use alondra_domain_model::{CardKind, CardSpec, MergeFailure, QuestionOption, Recipient, Scope, SystemCard};
    let fixture = Fixture::new();
    let text = || vec![DeliveryTarget::Text { text: "The answer".into() }];
    let options = || vec![
        QuestionOption { id: "resume".into(), label: "Resume now".into(), description: Some("Work goes on".into()) },
        QuestionOption { id: "stay".into(), label: "Stay paused".into(), description: Some("Work waits".into()) },
    ];
    let ask = |id: &str, scope: Scope, card: CardSpec| Command::AskQuestion {
        attachments: vec![], interaction_id: id.into(), scope, recipient: Recipient::User, body: "Resume?".into(),
        blocking: false, options: options(), card,
    };
    let resume = SystemCard::PaceResume { day: "2026-11-02".into() };
    {
        let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
        seeded(&mut store);
        present(&mut store);
        let body = alondra_domain_model::merge_failed_text(7, "https://github.com/o/r/pull/7", "main", "review required");
        execute(&mut store, &Actor::System, "hand-back", Command::SubmitFeedback {
            merge_failure: Some(MergeFailure { number: 7, reason: "review required".into() }),
            attachments: vec![], presentation_id: "delivery-1".into(), targets: text(), body, instruction: Instruction::Conflicts,
        });
        let pace = CardSpec { system: Some(resume.clone()), ..CardSpec::new(CardKind::Decide, "Resume Claude work now?").why("You paused it until tomorrow.") };
        execute(&mut store, &Actor::System, "pace", ask("pace-resume-2026-11-02", Scope::Orchestrator { request_id: None }, pace));
        execute(&mut store, &agent(), "ask", ask("which-database", Scope::Task { task_id: "task-1".into() },
            CardSpec::new(CardKind::Decide, "Choose the database").why("The cache needs one.")));
        store.conn.execute_batch("ALTER TABLE interactions DROP COLUMN system_card; ALTER TABLE delivery_feedback DROP COLUMN merge_failure;").unwrap();
    }
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let state = store.load().unwrap();
    assert_eq!(state.interactions[&"pace-resume-2026-11-02".into()].system_card, Some(resume.clone()), "Alondra's card gets its kind");
    assert_eq!(state.interactions[&"which-database".into()].system_card, None, "a node's card is never one of Alondra's");
    let alondra_domain_model::InteractionPayload::Delivery { feedback, .. } = &state.interactions[&"delivery-1".into()].payload else { panic!("a delivery") };
    assert_eq!(feedback.last().unwrap().merge_failure, Some(MergeFailure { number: 7, reason: "review required".into() }), "the hand-back says which merge failed");
    store.conn.execute("UPDATE interactions SET system_card=NULL WHERE id='pace-resume-2026-11-02'", []).unwrap();
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.load().unwrap().interactions[&"pace-resume-2026-11-02".into()].system_card, None, "the upgrade runs once");
}

#[test]
fn a_continuation_and_the_worktree_it_was_handed_survive_a_restart() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let orchestrator = Actor::Orchestrator { generation: 0 };
    let root = crate::test_support::Directory::new();
    let worktree = alondra_engine_doubles::worktrees::testing::task_worktree(&root, "t");
    let worktree = worktree.to_str().unwrap();
    execute(&mut store, &user(), "request", Command::CreateRequest { request_id: "r".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false });
    execute(&mut store, &orchestrator, "title", Command::TitleRequest { request_id: "r".into(), title: "Work".into() });
    let create = |id: &str, continues: Option<&str>| Command::CreateTask { priority: Default::default(),
        task_id: id.into(), request_id: "r".into(), title: id.into(), agent_id: None, review_prs: false, dependencies: Default::default(),
        stack: None, launch: Some(LaunchPlan::new("node", worktree)), plan_items: None, continues: continues.map(TaskId::from),
    };
    execute(&mut store, &orchestrator, "t", create("t", None));
    execute(&mut store, &Actor::System, "worktree", Command::RecordTaskWorktree {
        task_id: "t".into(), path: worktree.into(), origin: WorktreeOrigin::Task, branch: Some("worktree-t".into()),
    });
    execute(&mut store, &orchestrator, "t-claude", create("t-claude", Some("t")));
    execute(&mut store, &user(), "cancel", Command::CancelTask { task_id: "t".into(), reason: None });
    execute(&mut store, &Actor::System, "handed", Command::ReleaseTaskWorktree { task_id: "t".into(), path: worktree.into(), end: WorktreeEnd::HandedOver });
    drop(store);
    let mut restarted = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let state = restarted.load().unwrap();
    assert_eq!(state.tasks[&TaskId::from("t-claude")].continues, Some("t".into()));
    assert_eq!(state.tasks[&TaskId::from("t")].worktrees[worktree].end, Some(WorktreeEnd::HandedOver));
    assert_eq!(state.tasks[&TaskId::from("t-claude")].worktrees[worktree].origin, WorktreeOrigin::Inherited);
}

#[test]
fn an_ended_task_whose_worktree_was_hidden_while_it_closed_loads_valid_once_the_folder_is_gone() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let root = crate::test_support::Directory::new();
    let worktree = alondra_engine_doubles::worktrees::testing::task_worktree(&root, "goal");
    execute(&mut store, &Actor::System, "worktree", Command::RecordTaskWorktree {
        task_id: "task-1".into(), path: worktree.to_str().unwrap().into(), origin: WorktreeOrigin::Task, branch: Some("worktree-goal".into()),
    });
    std::fs::remove_dir_all(&worktree).unwrap();
    std::fs::create_dir(&worktree).unwrap();
    drop(store);

    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    execute(&mut store, &user(), "cancel", Command::CancelTask { task_id: "task-1".into(), reason: None });
    execute(&mut store, &Actor::System, "node-end", Command::RecordNodeEnd { task_id: "task-1".into(), end: NodeEnd::Closed, agent_id: Some("agent-1".into()) });
    assert!(store.load().unwrap().tasks[&"task-1".into()].state.terminal());
    std::fs::remove_dir(&worktree).unwrap();
    drop(store);

    let state = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap().load().unwrap();
    state.validate().unwrap();
    assert_eq!(state.tasks[&"task-1".into()].worktrees[worktree.to_str().unwrap()].end, Some(WorktreeEnd::Removed));
}

#[test]
fn a_continuation_inherits_the_approved_checklist_and_existing_worktree_after_restart() {
    let root = crate::test_support::Directory::new();
    let worktree = alondra_engine_doubles::worktrees::testing::task_worktree(&root, "original");
    let (fixture, mut store, command, checklist) = crate::testing::continuation_fixture(&worktree, &alondra_domain_rules::Rules);
    let commit = store.execute_authenticated(&Actor::Orchestrator { generation: 0 }, &command, None).unwrap();
    assert_eq!(store.load().unwrap(), commit.state);
    let path = commit.state.tasks[&TaskId::from("continued")].worktrees.keys().next().unwrap().clone();
    drop(store);
    let mut reopened = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let state = reopened.load().unwrap();
    assert_eq!(state.checklists.get(&TaskId::from("continued")), Some(&checklist));
    assert!(!state.checklists.contains_key(&TaskId::from("task-1")));
    let inherited = &state.tasks[&TaskId::from("continued")].worktrees[&path];
    assert_eq!(inherited.origin, WorktreeOrigin::Inherited);
    assert_eq!(inherited.branch.as_deref(), Some("worktree-original"));
    assert_eq!(inherited.end, None);
    reopened.integrity_check().unwrap();
}


#[test]
fn a_checklist_cannot_disappear_without_one_new_matching_continuation() {
    for invalid in ["missing", "changed", "existing", "other-request", "duplicate"] {
        let root = crate::test_support::Directory::new();
        let worktree = alondra_engine_doubles::worktrees::testing::task_worktree(&root, "original");
        let (_fixture, mut store, command, _) = crate::testing::continuation_fixture(&worktree, &alondra_domain_rules::Rules);
        let before = store.load().unwrap();
        let mut after = DomainState::clone(&before);
        after.execute(&Actor::Orchestrator { generation: 0 }, &command).unwrap();
        let mut baseline = DomainState::clone(&before);
        match invalid {
            "missing" => { after.checklists.remove(&TaskId::from("continued")); }
            "changed" => { after.checklists.get_mut(&TaskId::from("continued")).unwrap().items.clear(); }
            "existing" => { baseline.tasks.insert("continued".into(), after.tasks[&TaskId::from("continued")].clone()); }
            "other-request" => { after.tasks.get_mut(&TaskId::from("continued")).unwrap().request_id = "another-request".into(); }
            "duplicate" => {
                let mut duplicate = after.tasks[&TaskId::from("continued")].clone();
                duplicate.id = "duplicate".into();
                after.tasks.insert(duplicate.id.clone(), duplicate);
            }
            _ => unreachable!(),
        }
        let tx = rusqlite::Transaction::new_unchecked(&store.conn, TransactionBehavior::Immediate).unwrap();
        let scope = alondra_store::AuthorityScope::new(epoch_of(&store.conn).unwrap()).unwrap();
        let mut journal = alondra_store::LifecycleTransaction::attach(tx, scope).unwrap();
        assert!(repository::save_changes(&store.conn, &mut journal, &baseline, &after).is_err(), "{invalid}");
        drop(journal);
        assert_eq!(store.load().unwrap(), before);
    }
}

#[test]
fn worktree_records_of_earlier_releases_keep_their_rows_and_take_every_end() {
    keep_their_rows_and_take("'removed','kept_by_user','users_own'", "handed_over");
    keep_their_rows_and_take("'removed','kept_by_user','users_own','handed_over','released_while_idle'", "left_locked");
}

fn keep_their_rows_and_take(ends: &str, new: &str) {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    store.conn.execute_batch(&format!("DROP TABLE task_worktree_records; CREATE TABLE task_worktree_records(\
 task_id TEXT NOT NULL REFERENCES tasks(id),\
 path TEXT NOT NULL CHECK(substr(path,1,1)='/'),\
 origin TEXT NOT NULL CHECK(origin IN('task','inherited','subagent','entered')),\
 branch TEXT,\
 discard INTEGER NOT NULL CHECK(discard IN(0,1)),\
 end TEXT CHECK(end IS NULL OR end IN({ends})),\
 PRIMARY KEY(task_id,path));\
 INSERT INTO task_worktree_records(task_id,path,origin,branch,discard,end) VALUES('task-1','/synthetic/app/.claude/worktrees/one','task','worktree-one',0,'removed');")).unwrap();
    assert!(store.conn.execute("UPDATE task_worktree_records SET end=?1", [new]).is_err(), "the old table refuses {new}");
    drop(store);
    let store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let row: (String, String, Option<String>, i64, Option<String>) = store.conn.query_row(
        "SELECT task_id,path,branch,discard,end FROM task_worktree_records", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).unwrap();
    assert_eq!(row, ("task-1".into(), "/synthetic/app/.claude/worktrees/one".into(), Some("worktree-one".into()), 0, Some("removed".into())));
    store.conn.execute("UPDATE task_worktree_records SET end=?1", [new]).unwrap();
    drop(store);
    let state = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap().load().unwrap();
    let end = state.tasks[&TaskId::from("task-1")].worktrees["/synthetic/app/.claude/worktrees/one"].end;
    assert_eq!(end.map(|end| serde_json::to_value(end).unwrap()), Some(new.into()));
}

#[test]
fn a_folded_request_the_batch_base_and_each_tasks_creation_survive_a_restart() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    execute(&mut store, &Actor::System, "bind", Command::BindOrchestratorSession { session_id: "session-1".into() });
    seeded(&mut store);
    execute(&mut store, &Actor::Orchestrator { generation: 0 }, "covered", Command::CreateRequest {
        request_id: "request-2".into(), body: "The same work, said again".into(), auto_merge: false, maintenance: false, message: false,
    });
    execute(&mut store, &Actor::Orchestrator { generation: 0 }, "fold", Command::CloseRequest { covered_by: vec![], outcome: Some(alondra_domain_model::CloseOutcome::Folded),
        request_id: "request-2".into(), answer: Some("Task task-1 carries it".into()), withdrawn: false, title: None, headline: None,
        folded_into: Some("task-1".into()),
    });
    let before = store.load().unwrap();
    drop(store);
    let reopened = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap().load().unwrap();
    assert_eq!(reopened.requests[&"request-2".into()].folded_into, Some("task-1".into()));
    assert_eq!(reopened.orchestrator_batch_base, before.orchestrator_batch_base);
    assert!(reopened.orchestrator_batch_base.is_some());
    let task = &reopened.tasks[&"task-1".into()];
    assert!(task.created_revision > reopened.orchestrator_batch_base.unwrap(), "{}", task.created_revision);
}

#[test]
fn reply_windows_roundtrip_and_legacy_rows_keep_the_last_reply_only() {
    use alondra_domain_model::{FeedbackTarget, InboxSubject, InteractionId, InteractionPayload, ReadIndex};
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let prs = [
        alondra_domain_model::hosted_pr_id("github.com", "acme/widgets", 7),
        alondra_domain_model::hosted_pr_id("github.com", "acme/widgets", 8),
    ];
    let heads = ["1".repeat(40), "2".repeat(40)];
    for (index, (pr, head)) in prs.iter().zip(&heads).enumerate() {
        execute(&mut store, &agent(), &format!("register-{index}"), Command::RegisterPr {
            task_id: "task-1".into(), pr_id: pr.clone(), host: "github.com".into(), repository: "acme/widgets".into(),
            number: 7 + index as u64, head: head.clone(), base: "main".into(),
            allowed_methods: vec![alondra_domain_model::MergeMethod::Squash], branch: None, worktree: None
        });
    }
    execute(&mut store, &agent(), "present", Command::PresentResult {
        checklist: vec![], task_id: "task-1".into(), interaction_id: "delivery-1".into(), body: "Review both changes".into(),
        targets: prs.iter().zip(&heads).map(|(pr, head)| DeliveryTarget::PullRequest { pr_id: pr.clone(), head: head.clone() }).collect(),
        is_final: true, nothing_to_review: false, attachments: vec![],
        card: alondra_domain_model::CardSpec::delivery("Review both changes", &[], true),
    });
    for (index, (pr, head)) in prs.iter().zip(&heads).enumerate() {
        execute(&mut store, &user(), &format!("reply-{index}"), Command::SubmitFeedback {
            presentation_id: "delivery-1".into(), targets: vec![DeliveryTarget::PullRequest { pr_id: pr.clone(), head: head.clone() }],
            body: format!("Explain change {index}"), attachments: vec![], instruction: Instruction::Reply, merge_failure: None,
        });
    }
    let with_window = store.load().unwrap();
    let InteractionPayload::Delivery { feedback, .. } = &with_window.interactions[&InteractionId::from("delivery-1")].payload else { panic!("delivery") };
    let start = feedback[0].at_revision;
    assert_eq!(feedback.len(), 2);
    assert!(feedback.iter().all(|feedback| feedback.reply_window_start == Some(start)), "both replies belong to the same persisted window");
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.load().unwrap(), with_window, "the current window survives a restart");
    let reopened = store.load().unwrap();
    let p = &reopened.interactions[&InteractionId::from("delivery-1")];
    for (pr, head) in prs.iter().zip(&heads) {
        let target = FeedbackTarget::PullRequest { pr_id: pr.clone(), head: head.clone() };
        assert_eq!(reopened.handed_back_for(p, &target), Some(Instruction::Reply));
        assert!(reopened.pending_reply(p, &target));
    }
    assert!(ReadIndex::build(&reopened).cards().is_empty(), "both scoped replies remain with the node after reopening");
    store.conn.execute_batch("ALTER TABLE delivery_feedback DROP COLUMN reply_window_start;").unwrap();
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let mut legacy = DomainState::clone(&with_window);
    let InteractionPayload::Delivery { feedback, .. } = &mut legacy.interactions.get_mut(&"delivery-1".into()).unwrap().payload else { panic!("delivery") };
    for feedback in feedback { feedback.reply_window_start = None; }
    assert_eq!(*store.load().unwrap(), legacy, "the added legacy column defaults to NULL and None");
    let column: String = store.conn.query_row(
        "SELECT type FROM pragma_table_info('delivery_feedback') WHERE name='reply_window_start'",
        [], |row| row.get(0),
    ).unwrap();
    assert_eq!(column, "INTEGER");
    let p = &legacy.interactions[&InteractionId::from("delivery-1")];
    assert_eq!(legacy.handed_back_for(p, &FeedbackTarget::PullRequest { pr_id: prs[0].clone(), head: heads[0].clone() }), None);
    assert_eq!(legacy.handed_back_for(p, &FeedbackTarget::PullRequest { pr_id: prs[1].clone(), head: heads[1].clone() }), Some(Instruction::Reply));
    let index = ReadIndex::build(&legacy);
    assert_eq!(index.cards().into_iter().map(|card| match &card.subject {
        InboxSubject::Interaction { pr_id: Some(pr_id), .. } => pr_id.clone(),
        _ => panic!("a scoped PR card"),
    }).collect::<Vec<_>>(), vec![prs[0].clone()], "legacy None keeps only the last global reply in hand");
    for window in [Some(start), None] {
        let before = store.load().unwrap();
        let mut after = DomainState::clone(&before);
        let InteractionPayload::Delivery { feedback, .. } = &mut after.interactions.get_mut(&"delivery-1".into()).unwrap().payload else { panic!("delivery") };
        for feedback in feedback { feedback.reply_window_start = window; }
        let tx = rusqlite::Transaction::new_unchecked(&store.conn, TransactionBehavior::Immediate).unwrap();
        let scope = alondra_store::AuthorityScope::new(epoch_of(&store.conn).unwrap()).unwrap();
        let mut journal = alondra_store::LifecycleTransaction::attach(tx, scope).unwrap();
        repository::save_changes(&store.conn, &mut journal, &before, &after).unwrap();
        journal.commit().unwrap();
        drop(store);
        store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
        assert_eq!(*store.load().unwrap(), after, "saving {window:?} updates or clears the stored window");
    }
    store.integrity_check().unwrap();
}

/// Pages SQLite had to read from the file since the connection opened.
fn pages_read(store: &DomainStore) -> i64 {
    let (mut current, mut highest) = (0, 0);
    let status = unsafe { rusqlite::ffi::sqlite3_db_status(store.conn.handle(), rusqlite::ffi::SQLITE_DBSTATUS_CACHE_MISS, &mut current, &mut highest, 0) };
    assert_eq!(status, rusqlite::ffi::SQLITE_OK);
    i64::from(current)
}

#[test]
fn adding_a_column_reads_only_the_table_it_changed() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    store.conn.execute_batch(
        "CREATE TABLE unrelated_history(id INTEGER PRIMARY KEY, task_id TEXT REFERENCES tasks(id), body BLOB NOT NULL);
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<4000)
         INSERT INTO unrelated_history(body) SELECT randomblob(1000) FROM n;
         ALTER TABLE merge_authorizations DROP COLUMN despite_pending_message;",
    ).unwrap();
    let unrelated_pages: i64 = store.conn.query_row("SELECT count(*) FROM dbstat WHERE name='unrelated_history'", [], |r| r.get(0)).unwrap();
    drop(store);
    let reopened = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let column: i64 = reopened.conn.query_row("SELECT count(*) FROM pragma_table_info('merge_authorizations') WHERE name='despite_pending_message'", [], |r| r.get(0)).unwrap();
    assert_eq!(column, 1);
    let read = pages_read(&reopened);
    assert!(read < unrelated_pages / 4, "opening read {read} pages for one added column; the untouched table alone has {unrelated_pages}");
}

#[test]
fn a_migrated_table_with_a_broken_reference_is_refused_when_it_opens() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    store.conn.execute_batch(
        "PRAGMA foreign_keys=OFF;
         ALTER TABLE merge_authorizations DROP COLUMN despite_pending_message;
         INSERT INTO merge_authorizations(id,task_id,pr_id,presentation_id,head,method,user_id,state,attempt,claimed_by,at_revision)
         VALUES('orphan','no-task','no-pr','no-card','head','squash','user','{\"state\":\"stands\"}','unclaimed',NULL,1);",
    ).unwrap();
    drop(store);
    let refused = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).err().expect("a dangling merge authorization is refused");
    assert!(format!("{refused:#}").contains("foreign key check of merge_authorizations"), "{refused:#}");
}

#[test]
fn a_tasks_stages_survive_a_reopen_and_a_task_stored_without_them_reads_as_a_single_execution() {
    use alondra_core::model_selection::{ModelProfile, TaskSelection};
    use alondra_domain_model::{ExecutionRole, TaskStages};
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    execute(&mut store, &Actor::Orchestrator { generation: 0 }, "title", Command::TitleRequest { request_id: "request-1".into(), title: "Useful work".into() });
    execute(&mut store, &Actor::Orchestrator { generation: 0 }, "task-2", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: "task-2".into(), request_id: "request-1".into(), title: "Staged".into(), agent_id: None, review_prs: true,
        dependencies: BTreeSet::new(), stack: None, launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")) });
    let selections = TaskStages::role_selections(&TaskSelection::automatic(ModelProfile::Implementation));
    execute(&mut store, &Actor::System, "stages", Command::RecordTaskStages { task_id: "task-2".into(), staged: true, reason: "It is large".into(), selections: selections.clone() });
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let state = store.load().unwrap();
    let stages = &state.tasks[&TaskId::from("task-2")].stages;
    assert_eq!((stages.staged, stages.reason.as_deref(), &stages.selections), (true, Some("It is large"), &selections));
    assert_eq!(stages.next_role(), Some(ExecutionRole::Author));
    assert!(state.tasks[&TaskId::from("task-1")].stages.is_default(), "a task with no row of stages ran as before");
}

#[test]
fn a_tasks_validation_survives_a_reopen_and_a_task_stored_without_it_was_never_validated() {
    use alondra_domain_model::{DeliveredSpec, DeliveredValidation};
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    seeded(&mut store);
    let delivered = DeliveredValidation { delivery: "result-1".into(), head: "a".repeat(40),
        specs: vec![DeliveredSpec { id: "billing.partial".into(), path: "specs/billing/partial.feature".into(), title: "Partial refunds".into(), scenarios: vec![], source: None, base: None, parts: Default::default(), base_parts: Default::default(), decisions: Default::default() }],
        suites: vec![], outside: vec!["README.md".into()], ignored: 0, sections: vec![], probata: None, };
    execute(&mut store, &Actor::System, "delivered", Command::RecordDeliveredValidation { task_id: "task-1".into(), validation: delivered.clone() });
    drop(store);
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let state = store.load().unwrap();
    assert_eq!(state.tasks[&TaskId::from("task-1")].validation.delivered, [delivered]);
    assert!(state.tasks.values().filter(|task| task.id.0 != "task-1").all(|task| task.validation.is_default()), "a task without a row was never validated");
}
