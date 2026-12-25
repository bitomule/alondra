//! One owner transaction on the real domain database: guarded domain commands, provider
//! observations and the lifecycle journal commit together, and the runtime publishes the
//! committed state before it acknowledges. Lifecycle fixtures are not native SDK observations.
use alondra_store_sqlite::AsSqlite as _;
use crate::domain_store::*;
use alondra_domain_model::*;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};
use alondra_agent_application::{InputMetadata, ObservationNormalizer, ObservedFact};
use alondra_domain::{RuntimeFact, TaskLifecycle, Trigger};
use alondra_core::usage::{Share, UsageReading, WindowKind, WindowReading};
use alondra_provider_contract::{McpServerReport, McpSignInReport, OrderedObservation, PreparedCommand, ProviderBinding, TurnOutcome};
use alondra_store::{
    AdapterState, AuthorityScope, CommandEvidence, Committed, CommittedCommand, CommittedControl, ControlAttempt,
    ControlPermit, DispatchAttempt, DispatchPermit, DispatchReceipt, LifecycleTransaction,
    ObservationAcceptance, OwnerGrant, UnresolvedCommand, UnresolvedControl,
};
use alondra_engine_ports::journal::owner::ObservationRefusal;
use crate::domain_runtime::DomainRuntime;
use alondra_store_sqlite::testing::{Fixture, seeded};
use alondra_store_sqlite::DomainStore;
use alondra_agent_application::{Normalization, ObservationMetadata};
use alondra_foundation::{ContinuationId, ExecutionStamp, InputId, TurnId, WorkId};
use alondra_store::InputPayload;
use alondra_provider_contract::{AdapterError, Capability, Observation, Placement};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::os::unix::fs::OpenOptionsExt;
use std::sync::mpsc;

pub(crate) use crate::domain_store::admit_through_sdk;
use super::owner_fixtures::*;
const CATALOG: &str = include_str!("../../../../fixtures/domain-v2/acceptance.json");
fn retitle(title: &str) -> Command {
    Command::RetitleTask {
        task_id: task(),
        title: title.into(),
    }
}
fn schedule() -> Command {
    let catalog: serde_json::Value = serde_json::from_str(CATALOG).unwrap();
    Command::CreateSchedule {
        schedule: serde_json::from_value(catalog["schedule_base"].clone()).unwrap(),
    }
}
fn launch(journal: &mut LifecycleTransaction<'_>) -> alondra_store::Result<ExecutionStamp> {
    launch_with(journal, &binding())
}

#[test]
fn the_token_counters_a_normalizer_reads_from_codex_are_measured_whatever_drives_the_binding() {
    let (fixture, store, execution) = running();
    let runtime = runtime(&fixture, store);
    let observe = |cursor, message: Value| {
        let state = runtime.state().unwrap();
        runtime.own(scope_of(&state), |owner| owner.stage_observation(&binding(), 1, &batch(&execution, cursor), &Normalizer::Codex(message), no_home(), false)).unwrap();
    };
    let totals = |input: u64, output: u64| json!({"method": "thread/tokenUsage/updated", "params": {"threadId": "thread", "turnId": "turn",
        "tokenUsage": {"total": {"inputTokens": input, "outputTokens": output, "cachedInputTokens": 0, "cacheWriteInputTokens": 0}}}});
    observe(1, json!({"method": "alondra/inputAccepted", "params": {"threadId": "thread", "turnId": "turn", "model": "gpt-fixture"}}));
    observe(2, totals(100, 10));
    observe(3, totals(160, 25));
    let measured: Vec<(String, i64, i64)> = Connection::open(fixture.path()).unwrap()
        .prepare("SELECT model,input,output FROM usage_sessions WHERE task_id=?1 AND provider='codex'").unwrap()
        .query_map([TASK], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap().map(Result::unwrap).collect();
    assert_eq!(measured, [("codex/gpt-fixture".to_owned(), 60, 15)], "the first totals are the baseline, the next their increment");
}

#[test]
fn a_reported_wait_without_a_pid_lasts_until_the_turn_ends() {
    use std::sync::Arc;
    use crate::sdk_backend::SdkBackend;
    let (fixture, mut store, execution) = running();
    let input = pending_input(&mut store);
    let runtime = Arc::new(runtime(&fixture, store));
    let root = fixture.0.join("hosts");
    runtime.enable_sdk(SdkBackend {
        provider: alondra_core::accounts::Provider::Claude, origin: None,
        node: "/fixture/node".into(), node_sha256: String::new(),
        host: "/fixture/host".into(), host_sha256: String::new(),
        native: "/fixture/claude".into(), native_sha256: String::new(),
        host_environment: BTreeMap::new(), native_environment: BTreeMap::new(),
        confinement: None, state_root: root.clone(), io_timeout_seconds: 30, installed_native: false, release: crate::sdk_backend::this_release(),
    });
    let observe = |cursor, facts| {
        let state = runtime.state().unwrap();
        runtime.own(scope_of(&state), |owner| owner.stage_observation(&binding(), 1, &batch(&execution, cursor), &Normalizer::Facts(facts), no_home(), false)).unwrap();
    };
    let turn = TurnId::new("reported-turn").unwrap();
    observe(1, vec![Observation::Available, Observation::TurnStarted { input, turn: turn.clone() }]);
    let path = root.join(execution.instance().as_str()).join("wait.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, br#"{"what":"the server","since_ms":1794324000000}"#).unwrap();
    assert!(alondra_engine_ports::live_view::read_wait_file(&path).is_some());
    observe(2, vec![Observation::ModelAnswered]);
    assert!(alondra_engine_ports::live_view::read_wait_file(&path).is_some(), "another fact does not expire a report without a PID");
    observe(3, vec![Observation::TurnEnded { turn, outcome: alondra_provider_contract::TurnOutcome::Completed, disposition: alondra_provider_contract::TurnDisposition::Reusable }]);
    assert!(!path.exists(), "the committed TurnEnded deletes the report before publishing");
}

#[test]
fn a_late_plan_observation_after_approval_commits_without_reopening_the_card() {
    use alondra_provider_contract::DecisionKind;
    let binding = binding_with(BTreeSet::from([Capability::OfferInput, Capability::Decisions]));
    let (fixture, store, execution) = running_with(&binding);
    let runtime = runtime(&fixture, store);
    let state = runtime.state().unwrap();
    runtime.execute_fixture(&Actor::User { user_id: "fixture-user".into() }, envelope(&state, "answer-fixture-question", answer())).unwrap();
    let input = runtime.read().state().lifecycle_of(&task()).unwrap().pending_inputs()[0].clone();
    let request = Observation::Asked {
        request: "native-plan".into(), epoch: 1, kind: DecisionKind::Plan, tool_use: Some("plan-item".into()),
        payload: serde_json::to_vec(&serde_json::json!({"tool":"plan","input":{"plan":"- [ ] Implement the change\n- [ ] Verify the change"}})).unwrap(),
        response: alondra_provider_contract::DecisionResponse::Live,
    };
    let observe = |cursor, facts| {
        let state = runtime.state().unwrap();
        runtime.own(scope_of(&state), |owner| {
            let acceptance = owner.stage_observation(&binding, 1, &batch(&execution, cursor), &Normalizer::Facts(facts), no_home(), false)?;
            assert!(owner.unrecorded().is_empty(), "reconciliation leaves no lifecycle failure");
            Ok(acceptance)
        }).unwrap()
    };
    observe(1, vec![Observation::Available, Observation::TurnStarted { input, turn: TurnId::new("plan-turn").unwrap() }, request.clone()]);
    let card = alondra_domain_model::decision_card_id(&task(), execution.generation(), 1);
    let state = runtime.state().unwrap();
    assert!(state.interactions.contains_key(&card), "the native plan is presented: {:?}", state.lifecycle_journal[&task()]);
    runtime.execute_fixture(&Actor::User { user_id: "fixture-user".into() }, envelope(&state, "approve-native-plan", Command::AnswerQuestion {
        interaction_id: card.clone(), option_id: Hold::APPROVE.into(), inputs: BTreeMap::new(), attachments: vec![],
    })).unwrap();
    let before = runtime.state().unwrap();
    runtime.take_acknowledgements();
    let (acceptance, _) = observe(2, vec![request.clone()]);
    assert_eq!(acceptance, ObservationAcceptance::Accepted);
    assert_eq!(runtime.take_acknowledgements().iter().map(|committed| committed.observations.len()).sum::<usize>(), 1, "the late observation is acknowledged after publication");
    let after = runtime.state().unwrap();
    assert_eq!(after.interactions, before.interactions);
    assert_eq!(after.checklists, before.checklists);
    assert_eq!(after.lifecycle_journal, before.lifecycle_journal);
    observe(3, vec![Observation::DecisionSettled { epoch: 1, answered: true, continued: true }]);
    let settled = runtime.state().unwrap();
    observe(4, vec![request.clone()]);
    assert_eq!(runtime.read().state().lifecycle_journal, settled.lifecycle_journal, "an ended decision is never asked again");
    observe(5, vec![Observation::DecisionSettled { epoch: 1, answered: true, continued: true }, Observation::DecisionSettled { epoch: 1, answered: false, continued: false }]);
    assert_eq!(runtime.read().state().lifecycle_journal, settled.lifecycle_journal, "duplicate or contradictory ends cannot change a settled decision");
    let mut changed_request = request;
    let Observation::Asked { payload, .. } = &mut changed_request else { unreachable!() };
    *payload = serde_json::to_vec(&serde_json::json!({"tool":"plan","input":{"plan":"- [ ] A different plan cannot reuse this identity"}})).unwrap();
    let before = counts(&observer(&fixture));
    let state = runtime.state().unwrap();
    assert!(runtime.own(scope_of(&state), |owner| owner.stage_observation(&binding, 1, &batch(&execution, 6), &Normalizer::Facts(vec![changed_request]), no_home(), false)).is_err());
    assert_eq!(counts(&observer(&fixture)), before, "a changed request rolls back evidence and checkpoint");
    assert_eq!(observer(&fixture).query_row("SELECT count(*) FROM lifecycle_decision_requests WHERE task_id=?1", [TASK], |row| row.get::<_, i64>(0)).unwrap(), 1);
}
#[test]
fn a_native_plan_repeated_at_a_new_epoch_reuses_its_exact_approved_decision() {
    use alondra_provider_contract::DecisionKind;
    let binding = binding_with(BTreeSet::from([Capability::OfferInput, Capability::Decisions]));
    let (fixture, store, execution) = running_with(&binding);
    let runtime = runtime(&fixture, store);
    let state = runtime.state().unwrap();
    runtime.execute_fixture(&Actor::User { user_id: "fixture-user".into() }, envelope(&state, "answer-fixture-question", answer())).unwrap();
    let input = runtime.read().state().lifecycle_of(&task()).unwrap().pending_inputs()[0].clone();
    let requested = |epoch| Observation::Asked {
        request: "same-native-plan".into(), epoch, kind: DecisionKind::Plan, tool_use: Some("same-native-item".into()),
        payload: serde_json::to_vec(&serde_json::json!({"tool":"plan","input":{"plan":"- [ ] Implement the change\n- [ ] Verify the change"}})).unwrap(),
        response: alondra_provider_contract::DecisionResponse::Live,
    };
    let observe = |cursor, facts| {
        let state = runtime.state().unwrap();
        runtime.own(scope_of(&state), |owner| {
            let acceptance = owner.stage_observation(&binding, 1, &batch(&execution, cursor), &Normalizer::Facts(facts), no_home(), false)?;
            assert!(owner.unrecorded().is_empty());
            Ok(acceptance)
        }).unwrap()
    };
    observe(1, vec![Observation::Available, Observation::TurnStarted { input, turn: TurnId::new("plan-turn").unwrap() }, requested(1)]);
    let original = alondra_domain_model::decision_card_id(&task(), execution.generation(), 1);
    let state = runtime.state().unwrap();
    runtime.execute_fixture(&Actor::User { user_id: "fixture-user".into() }, envelope(&state, "approve-original-plan", Command::AnswerQuestion {
        interaction_id: original.clone(), option_id: Hold::APPROVE.into(), inputs: BTreeMap::new(), attachments: vec![],
    })).unwrap();
    let approved = runtime.state().unwrap();
    runtime.take_acknowledgements();
    observe(2, vec![requested(2)]);
    let replayed = runtime.state().unwrap();
    assert_eq!(replayed.interactions, approved.interactions, "a new transport epoch cannot present the same native plan again");
    assert_eq!(replayed.checklists, approved.checklists);
    assert!(!replayed.interactions.contains_key(&alondra_domain_model::decision_card_id(&task(), execution.generation(), 2)));
    assert!(replayed.lifecycle_journal[&task()].iter().any(|record| matches!(record,
        LifecycleRecord::DecidedByPolicy { epoch: 2, decision: DecisionRecord::Allow })));
    assert_eq!(runtime.take_acknowledgements().iter().map(|committed| committed.observations.len()).sum::<usize>(), 1);
    let database = observer(&fixture);
    let responses: Vec<String> = database.prepare("SELECT argument FROM lifecycle_controls WHERE task_id=?1 AND kind='respond' AND epoch IN(1,2) ORDER BY epoch").unwrap()
        .query_map([TASK], |row| row.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
    assert_eq!(responses.len(), 2);
    assert_eq!(responses[0], responses[1], "the second callback receives the exact recorded decision");
    observe(3, vec![Observation::DecisionSettled { epoch: 1, answered: true, continued: true }, Observation::DecisionSettled { epoch: 2, answered: true, continued: true }]);
    observe(4, vec![requested(4)]);
    assert_eq!(runtime.read().state().interactions, approved.interactions, "settling the original callback does not erase its approved native identity");
    assert_eq!(runtime.read().state().checklists, approved.checklists);
    assert_eq!(database.query_row("SELECT argument FROM lifecycle_controls WHERE task_id=?1 AND epoch=4", [TASK], |row| row.get::<_, String>(0)).unwrap(), responses[0]);
    for damage in 0..3 {
        let mut changed = requested(5);
        let Observation::Asked { tool_use, kind, payload, .. } = &mut changed else { unreachable!() };
        match damage {
            0 => *payload = serde_json::to_vec(&serde_json::json!({"tool":"plan","input":{"plan":"- [ ] This changed plan requires a new identity"}})).unwrap(),
            1 => *tool_use = Some("different-native-item".into()),
            _ => *kind = DecisionKind::Permission,
        }
        runtime.take_acknowledgements();
        let before = counts(&database);
        let requests_before: i64 = database.query_row("SELECT count(*) FROM lifecycle_decision_requests WHERE task_id=?1", [TASK], |row| row.get(0)).unwrap();
        let state = runtime.state().unwrap();
        assert!(runtime.own(scope_of(&state), |owner| owner.stage_observation(&binding, 1, &batch(&execution, 5), &Normalizer::Facts(vec![changed]), no_home(), false)).is_err());
        assert_eq!(counts(&database), before, "conflicting native plan identity rolls back evidence, request and checkpoint");
        assert_eq!(database.query_row("SELECT count(*) FROM lifecycle_decision_requests WHERE task_id=?1", [TASK], |row| row.get::<_, i64>(0)).unwrap(), requests_before);
        assert!(runtime.take_acknowledgements().is_empty(), "rejected evidence is never acknowledged");
        assert_eq!(runtime.read().state().interactions, approved.interactions);
    }
}
fn poisoned(result: std::result::Result<impl std::fmt::Debug, StoreError>) {
    match result {
        Err(StoreError::Storage(error)) => assert!(
            matches!(error.downcast_ref::<alondra_store::Error>(), Some(alondra_store::Error::Poisoned)),
            "expected Poisoned, got {error:?}"
        ),
        other => panic!("expected Poisoned, got {other:?}"),
    }
}

// Case 1: atomicity seen from another connection, and readers agree before the acknowledgement.

// Case 2: a step error the caller catches poisons the owner: nothing commits, publishes or is acknowledged.
#[test]
fn a_caught_step_error_poisons_the_owner_and_nothing_commits_publishes_or_is_acknowledged() {
    for swallowed_by_normalizer in [false, true] {
        let (fixture, store, execution) = running();
        let runtime = runtime(&fixture, store);
        let observer = observer(&fixture);
        let before = counts(&observer);
        let read_before = runtime.read();
        let state = Arc::clone(read_before.state());
        let mut changes = runtime.subscribe();
        let result = runtime.own(scope_of(&state), |owner| {
            if swallowed_by_normalizer {
                let swallowed = owner.stage_observation(&binding(), 1, &batch(&execution, 1), &Normalizer::SwallowsMetadataError, no_home(), false);
                assert!(swallowed.is_err(), "a swallowed metadata error is not accepted");
            } else {
                owner.stage_observation(&binding(), 1, &batch(&execution, 1), &Normalizer::Available, no_home(), false)?;
                owner.stage_command(&agent(), &envelope(&state, "owner-ask", ask("owner-card")), Attached::None)?;
                let refused = owner.stage_command(&agent(), &envelope(&state, "agent-answer", answer()), Attached::None);
                assert!(refused.is_err(), "only the card's recipient answers it");
            }
            let later = owner.stage_command(&agent(), &envelope(&state, "owner-later", ask("later-card")), Attached::None);
            assert!(later.is_err(), "every later step refuses once one failed");
            Ok(())
        });
        poisoned(result);
        assert_eq!(counts(&observer), before, "nothing of the poisoned transaction is committed");
        assert!(Arc::ptr_eq(runtime.read().state(), read_before.state()), "nothing is published");
        assert!(!changes.has_changed().unwrap(), "nothing is notified");
        assert!(runtime.take_acknowledgements().is_empty(), "nothing is acknowledged");
    }
}

// Case 2, positive controls: the first observation has no checkpoint yet (Ok(None)) and commits;
// an exact command replay returns the stored outcome and still commits.
#[test]
fn a_first_observation_and_an_exact_command_replay_still_commit() {
    let (fixture, store, execution) = running();
    let runtime = runtime(&fixture, store);
    let observer = observer(&fixture);
    let state = Arc::clone(runtime.read().state());
    let command = envelope(&state, "owner-ask", ask("owner-card"));
    let (_, first) = runtime
        .own(scope_of(&state), |owner| {
            owner.stage_observation(&binding(), 1, &batch(&execution, 1), &Normalizer::Available, no_home(), false)?;
            owner.stage_command(&agent(), &command, Attached::None).map(|_| ())
        })
        .unwrap();
    let committed = counts(&observer);
    let (_, replay) = runtime
        .own(scope_of(&state), |owner| owner.stage_command(&agent(), &command, Attached::None).map(|_| ()))
        .unwrap();
    let first = first.last().unwrap();
    assert!(!first.replayed && replay[0].replayed);
    assert_eq!(replay[0].outcome, first.outcome);
    assert_eq!(counts(&observer), committed, "a replay writes no second card, receipt or message");
    assert_eq!(runtime.take_acknowledgements().len(), 2);
}

// Case 3: a commit that fails at COMMIT leaves no seal, no publication and an intact cache.

// Case 4: a released resource is a lost transport the lifecycle cannot apply: the observation
// commits, the lifecycle records it as such, and nothing retires the execution behind its back.
#[test]
fn a_released_resource_is_recorded_as_a_lost_transport_and_the_execution_stays() {
    let (fixture, store, execution) = running();
    let runtime = runtime(&fixture, store);
    let state = Arc::clone(runtime.read().state());
    let running = state.lifecycle_of(&task()).unwrap().execution().cloned();
    runtime
        .own(scope_of(&state), |owner| owner.stage_observation(&binding(), 1, &batch(&execution, 1), &Normalizer::Released, no_home(), false).map(|_| ()))
        .unwrap();
    let after = runtime.read().state().clone();
    assert!(after.lifecycle_journal[&task()].iter().any(|record| matches!(record,
        LifecycleRecord::EvidenceUnapplied { evidence: UnappliedEvidence::Transport })));
    assert_eq!(after.lifecycle_of(&task()).unwrap().execution().cloned(), running, "the execution is not retired");
    assert_eq!(runtime.take_acknowledgements().iter().map(|committed| committed.observations.len()).sum::<usize>(), 1);
}

// Case 5: the commit precedes publication; the acknowledgement waits for publication while the
// writer lock keeps every other writer out.

// Case 5: a crash between the commit and publication acknowledges nothing; after a restart the
// exact replay publishes the committed outcome once and acknowledges it.

// Accumulator 1: a genuine change followed by a no-op keeps the change and its notification.
#[test]
fn a_later_no_op_keeps_the_earlier_change_and_its_notification() {
    let (fixture, store) = installed();
    let runtime = runtime(&fixture, store);
    let observer = observer(&fixture);
    let before = counts(&observer);
    let state = Arc::clone(runtime.read().state());
    let mut changes = runtime.subscribe();
    let (_, outcomes) = runtime
        .own(scope_of(&state), |owner| {
            owner.stage_command(&orchestrator(), &envelope(&state, "rename", retitle("Renamed")), Attached::None)?;
            owner.stage_command(&Actor::System, &envelope(&state, "nothing-due", Command::ResurfaceDueCards { now: 0 }), Attached::None)?;
            Ok(())
        })
        .unwrap();
    assert!(outcomes[0].outcome.changed && !outcomes[1].outcome.changed);
    assert_eq!(outcomes[1].outcome.revision, outcomes[0].outcome.revision, "the no-op advances no revision");
    let published = runtime.read();
    assert_eq!(published.state().tasks[&task()].title, "Renamed");
    assert_eq!(published.state().revision, outcomes[0].outcome.revision);
    assert!(changes.has_changed().unwrap(), "change notification lost: a later no-op cleared it");
    assert_eq!(*changes.borrow_and_update(), outcomes[0].outcome.revision);
    assert_eq!(counts(&observer)[5], before[5] + 2, "each command keeps its own receipt");
}

// Accumulator 2: a schedule change followed by a no-op and its own exact replay.
#[test]
fn a_schedule_change_keeps_its_notification_through_a_no_op_and_a_replay() {
    let (fixture, store) = installed();
    let runtime = runtime(&fixture, store);
    let observer = observer(&fixture);
    let before = counts(&observer);
    let state = Arc::clone(runtime.read().state());
    let mut schedules = runtime.subscribe_schedules();
    let create = envelope(&state, "schedule", schedule());
    let (_, outcomes) = runtime
        .own(scope_of(&state), |owner| {
            owner.stage_command(&Actor::System, &create, Attached::None)?;
            owner.stage_command(&Actor::System, &envelope(&state, "nothing-due", Command::ResurfaceDueCards { now: 0 }), Attached::None)?;
            owner.stage_command(&Actor::System, &create, Attached::None)?;
            Ok(())
        })
        .unwrap();
    assert_eq!(outcomes.iter().map(|o| o.replayed).collect::<Vec<_>>(), [false, false, true]);
    assert!(outcomes[0].outcome.changed && !outcomes[1].outcome.changed);
    assert_eq!(outcomes[2].outcome, outcomes[0].outcome, "the replay returns the stored outcome");
    assert!(schedules.has_changed().unwrap(), "schedule notification lost: a later no-op or replay cleared it");
    assert_eq!(*schedules.borrow_and_update(), outcomes[0].outcome.revision);
    let after = counts(&observer);
    assert_eq!(after[5], before[5] + 2, "the replay writes no second receipt");
    assert_eq!(after[6], before[6] + i64::try_from(outcomes[0].outcome.effects.len()).unwrap(), "the replay queues no effect again");
    assert_eq!(runtime.read().state().schedule.schedules.len(), state.schedule.schedules.len() + 1);
}

// Accumulator 3: two changes and a replay of the first: the final state holds both, and each
// command keeps its own ordered outcome.
#[test]
fn two_changes_and_a_replay_keep_both_changes_and_each_outcome() {
    let (fixture, store) = installed();
    let runtime = runtime(&fixture, store);
    let observer = observer(&fixture);
    let before = counts(&observer);
    let state = Arc::clone(runtime.read().state());
    let first = envelope(&state, "first", retitle("First"));
    let (_, outcomes) = runtime
        .own(scope_of(&state), |owner| {
            owner.stage_command(&orchestrator(), &first, Attached::None)?;
            owner.stage_command(&agent(), &envelope(&state, "second", ask("second-card")), Attached::None)?;
            owner.stage_command(&orchestrator(), &first, Attached::None)?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        outcomes.iter().map(|o| (o.command_id.0.as_str(), o.replayed)).collect::<Vec<_>>(),
        [("first", false), ("second", false), ("first", true)]
    );
    assert!(outcomes[0].outcome.revision < outcomes[1].outcome.revision);
    assert_eq!(outcomes[2].outcome, outcomes[0].outcome);
    let published = runtime.read();
    assert_eq!(published.state().tasks[&task()].title, "First");
    assert!(published.state().interactions.contains_key(&InteractionId::from("second-card")));
    assert_eq!(published.state().revision, outcomes[1].outcome.revision, "the final state is the latest change");
    let after = counts(&observer);
    assert_eq!(after[5], before[5] + 2);
    assert_eq!(after[6], before[6] + i64::try_from(outcomes[1].outcome.effects.len()).unwrap(), "the replay dispatches nothing again");
}

// Accumulator 4: a later failure after two good commands rolls all of them back, caught or not.
#[test]
fn a_late_failure_after_good_commands_rolls_back_every_command() {
    for caught in [false, true] {
        let (fixture, store) = installed();
        let runtime = runtime(&fixture, store);
        let observer = observer(&fixture);
        let before = counts(&observer);
        let read_before = runtime.read();
        let state = Arc::clone(read_before.state());
        let mut changes = runtime.subscribe();
        let result = runtime.own(scope_of(&state), |owner| {
            owner.stage_command(&orchestrator(), &envelope(&state, "first", retitle("First")), Attached::None)?;
            owner.stage_command(&agent(), &envelope(&state, "second", ask("second-card")), Attached::None)?;
            let refused = owner.stage_command(&agent(), &envelope(&state, "agent-answer", answer()), Attached::None);
            if caught {
                assert!(refused.is_err());
                Ok(())
            } else {
                refused.map(|_| ())
            }
        });
        if caught {
            poisoned(result);
        } else {
            assert!(matches!(result, Err(StoreError::Domain(_))), "{result:?}");
        }
        assert_eq!(counts(&observer), before, "no receipt, message or card of the earlier commands remains");
        assert!(Arc::ptr_eq(runtime.read().state(), read_before.state()));
        assert!(!changes.has_changed().unwrap());
        assert!(runtime.take_acknowledgements().is_empty());
    }
}

// A document's content is verified and stored outside the SQL transaction, so the owner refuses it.
#[test]
fn a_document_command_is_refused_and_poisons_the_owner() {
    let (fixture, store) = installed();
    let runtime = runtime(&fixture, store);
    let observer = observer(&fixture);
    let before = counts(&observer);
    let state = Arc::clone(runtime.read().state());
    let document = Command::CreateDocument {
        task_id: task(),
        document_id: "document".into(),
        title: "Plan".into(),
        revision_id: "revision".into(),
        content_digest: "0".repeat(64),
        content_reference: "missing.md".into(),
        role: "plan".into(),
    };
    let result = runtime.own(scope_of(&state), |owner| {
        owner.stage_command(&orchestrator(), &envelope(&state, "rename", retitle("Renamed")), Attached::None)?;
        let refused = owner.stage_command(&agent(), &envelope(&state, "document", document), Attached::None);
        assert!(
            matches!(&refused, Err(StoreError::Domain(error)) if error.code == "invalid_input"),
            "a document command never stages through the owner: {refused:?}"
        );
        Ok(())
    });
    poisoned(result);
    assert_eq!(counts(&observer), before);
}

// The cache an owner commit leaves is exactly what a reload of the database reads.
#[test]
fn the_cache_after_an_owner_commit_is_what_a_reload_reads() {
    let (fixture, store, execution) = running();
    let runtime = runtime(&fixture, store);
    let state = Arc::clone(runtime.read().state());
    runtime
        .own(scope_of(&state), |owner| {
            owner.stage_observation(&binding(), 1, &batch(&execution, 1), &Normalizer::Available, no_home(), false)?;
            owner.stage_command(&agent(), &envelope(&state, "owner-ask", ask("owner-card")), Attached::None)?;
            owner.stage_command(&Actor::System, &envelope(&state, "nothing-due", Command::ResurfaceDueCards { now: 0 }), Attached::None)?;
            Ok(())
        })
        .unwrap();
    let store = runtime.store.lock().unwrap();
    let (cached_state, total_changes) = store.sqlite().cached_state().unwrap();
    assert!(Arc::ptr_eq(cached_state, runtime.read().state()), "the cache holds the published state");
    assert_eq!(total_changes, store.sqlite().conn.total_changes(), "the cache is current for this connection");
    assert_eq!(alondra_store_sqlite::testing::load(&store.sqlite().conn).unwrap(), **cached_state, "a reload reads the cached state");
}

// Every observation of a working node goes through here: reading the whole domain for each of its
// commands held the writer lock for seconds, and every action of the user waited behind it.
#[test]
fn an_observation_and_its_commands_never_read_the_whole_domain() {
    let (fixture, store, execution) = running();
    let runtime = runtime(&fixture, store);
    let state = Arc::clone(runtime.read().state());
    let before = alondra_store_sqlite::FULL_LOADS.with(std::cell::Cell::get);
    runtime
        .own(scope_of(&state), |owner| {
            owner.stage_observation(&binding(), 1, &batch(&execution, 1), &Normalizer::Available, no_home(), false)?;
            owner.stage_command(&agent(), &envelope(&state, "owner-ask", ask("owner-card")), Attached::None)?;
            owner.stage_command(&Actor::System, &envelope(&state, "nothing-due", Command::ResurfaceDueCards { now: 0 }), Attached::None)?;
            Ok(())
        })
        .unwrap();
    assert_eq!(alondra_store_sqlite::FULL_LOADS.with(std::cell::Cell::get), before);
}

// An accepted observation whose facts the domain never recorded cannot commit: dropping its
// pending observation leaves nothing to acknowledge.
#[test]
fn an_observation_whose_facts_the_domain_did_not_record_cannot_commit() {
    let (fixture, store, execution) = running();
    let runtime = runtime(&fixture, store);
    let observer = observer(&fixture);
    let before = counts(&observer);
    let state = Arc::clone(runtime.read().state());
    let unrecorded = runtime.own(scope_of(&state), |owner| {
        owner.with_lifecycle(&mut |journal| {
            let pending = alondra_agent_application::stage_observation(journal, &binding(), 1, &batch(&execution, 1), &Normalizer::Available)
                .map_err(|error| StoreError::Storage(anyhow::anyhow!("{error:?}")))?;
            assert_eq!(pending.facts().len(), 1, "the observation was normalized to one fact");
            drop(pending);
            Ok(())
        })
    });
    match unrecorded {
        Err(StoreError::Storage(error)) => assert!(
            matches!(error.downcast_ref::<alondra_store::Error>(), Some(alondra_store::Error::UnsettledObservation)),
            "{error:?}"
        ),
        other => panic!("expected UnsettledObservation, got {other:?}"),
    }
    assert_eq!(counts(&observer), before);
    assert!(runtime.take_acknowledgements().is_empty());
}
/// The card the end of turn "turn-1" of the running execution would ask with; its `claude --bg`
/// node was released, so the SDK's execution is the second.
fn turn_ended_card() -> InteractionId {
    turn_ended_card_of("turn-1")
}
fn turn_ended_card_of(turn: &str) -> InteractionId {
    InteractionId::from(format!("{TURN_ENDED_PREFIX}{TASK}-2-{turn}").as_str())
}

// 3d: a new task's turn ends with nothing that explains its next step, and so does the turn the
// wake opens. The raw observation, its facts, the case for the orchestrator, the journal and the
// checkpoint commit together; readers see the case before the acknowledgement; the same
// observation again adds nothing, and no card asks the user.
#[test]
fn a_turn_end_commits_its_one_card_with_the_raw_observation_and_is_acknowledged_after_publication() {
    let (fixture, mut store, execution) = running();
    let normalizer = woken(&mut store, &execution);
    let runtime = runtime(&fixture, store);
    let observer = observer(&fixture);
    let state = Arc::clone(runtime.read().state());
    let card_id = stall_case_of("turn-2");
    let (acceptance, outcomes) = runtime
        .own(scope_of(&state), |owner| owner.stage_observation(&binding(), 1, &batch(&execution, WOKEN_CURSOR), &normalizer, no_home(), false))
        .unwrap();
    assert_eq!(acceptance, ObservationAcceptance::Accepted);
    assert_eq!(outcomes.len(), 2, "the technical facts and the end of the turn");
    let published = runtime.read();
    assert!(published.state().interactions.contains_key(&card_id), "readers see the case");
    assert_eq!(published.state().tasks[&task()].final_presentation, None, "a native result is not a delivery");
    assert_eq!(card(&observer, card_id.0.as_str()), Some((None, false)), "the case committed with the observation");
    let acknowledged = runtime.take_acknowledgements();
    assert_eq!(acknowledged.len(), 1);
    assert!(acknowledged[0].observations[0].matches_evidence(format!("raw observation {WOKEN_CURSOR}").as_bytes()));
    let committed = counts(&observer);

    let (again, replayed) = runtime
        .own(scope_of(&state), |owner| owner.stage_observation(&binding(), 1, &batch(&execution, WOKEN_CURSOR), &normalizer, no_home(), false))
        .unwrap();
    assert_eq!(again, ObservationAcceptance::Duplicate);
    assert!(replayed.is_empty(), "a duplicate records nothing");
    assert_eq!(counts(&observer), committed, "no second card, fact or row");
    let count = |pattern: &str| observer.query_row("SELECT count(*) FROM interactions WHERE id LIKE ?1", [pattern], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!((count("stalled-%"), count("turn-ended-%")), (1, 0), "one case, and no card for the user");
}

// 3d: a turn that ends behind work of its own asks nothing, and the work keeps its slot.
#[test]
fn a_turn_end_behind_work_of_its_own_commits_no_card_and_frees_the_slot() {
    let (fixture, mut store, execution) = running();
    let input = pending_input(&mut store);
    let runtime = runtime(&fixture, store);
    let state = Arc::clone(runtime.read().state());
    runtime
        .own(scope_of(&state), |owner| owner.stage_observation(&binding(), 1, &batch(&execution, 1), &Normalizer::Turn { input, work: true }, no_home(), false))
        .unwrap();
    assert!(!runtime.read().state().interactions.contains_key(&turn_ended_card()));
    drop(runtime);
    let mut reopened = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let scope = scope_of(&reopened.load().unwrap());
    let (holds, _) = reopened.own(scope, |owner| Ok(owner.journal().load(&task())?.holds_slot())).unwrap();
    assert!(holds, "work of its own keeps its process and its memory");
}

// 3d: the card cannot be created after the raw observation was accepted: nothing of the
// observation, its facts, the journal or the checkpoint commits, and nothing is acknowledged.
#[test]
fn a_turn_end_whose_card_cannot_be_made_lets_nothing_escape() {
    let (fixture, mut store, execution) = running();
    let input = pending_input(&mut store);
    let state = store.load().unwrap();
    store.execute_filling_revision(&Actor::System, &envelope(&state, "taken-card-id", ask(turn_ended_card().0.as_str()))).unwrap();
    let runtime = runtime(&fixture, store);
    let observer = observer(&fixture);
    let before = counts(&observer);
    let state = Arc::clone(runtime.read().state());
    let failed = runtime.own(scope_of(&state), |owner| {
        owner.stage_observation(&binding(), 1, &batch(&execution, 1), &Normalizer::Turn { input, work: false }, no_home(), false)
    });
    assert!(failed.is_err(), "the turn end is refused");
    assert_eq!(counts(&observer), before);
    assert!(runtime.take_acknowledgements().is_empty());
    assert_eq!(runtime.read().state().revision, state.revision);
}

// 3d and 4: the orchestrator settles the case: the lifecycle lets the case go before it is settled,
// in one commit with the dispatch of what the task is told, on the normal command path.

/// Opt-in, for trying the card in the real TUI: `ALONDRA_TURN_END_DB` names the domain database
/// of a stopped sandbox daemon. A test task gets an SDK execution whose turn ended with nothing
/// that explains its next step, through the real owner path.
#[test]
#[ignore = "opt-in: needs ALONDRA_TURN_END_DB, the database of a stopped sandbox daemon"]
fn a_sandbox_task_whose_sdk_turn_ended_without_a_next_step() {
    let path = PathBuf::from(std::env::var("ALONDRA_TURN_END_DB").expect("ALONDRA_TURN_END_DB names a sandbox database"));
    assert!(!path.components().any(|part| part.as_os_str() == ".alondra"), "never the user's own database");
    let mut store = DomainStore::open(&path, &alondra_domain_rules::Rules).unwrap();
    let state = store.load().unwrap();
    let id = |name: &str| format!("{name}-{}", state.revision);
    let task: TaskId = id("sdk-turn").as_str().into();
    let request: RequestId = id("sdk-turn-request").as_str().into();
    let node: AgentId = id("sdk-node").as_str().into();
    let run = |store: &mut DomainStore, actor: &Actor, name: &str, command: Command| {
        let state = store.load().unwrap();
        store.execute_filling_revision(actor, &envelope(&state, &id(name), command)).unwrap();
    };
    run(&mut store, &Actor::System, "register", Command::RegisterAgent { agent_id: node.clone(), name: "SDK node".into(), at: 0 });
    run(&mut store, &orchestrator(), "request", Command::CreateRequest { request_id: request.clone(), body: "Try the turn-end card".into(), auto_merge: false, maintenance: false, message: false });
    run(&mut store, &orchestrator(), "title", Command::TitleRequest { request_id: request.clone(), title: "Turn-end card".into() });
    run(&mut store, &orchestrator(), "task", Command::CreateTask { priority: Default::default(),
        plan_items: None, continues: None, task_id: task.clone(), request_id: request, title: "Write the release notes".into(), agent_id: None,
        review_prs: false, dependencies: BTreeSet::new(), stack: None, launch: Some(LaunchPlan::new("node", "/tmp")),
    });
    let state = store.load().unwrap();
    let admit = Command::AdmitExecution { provider: alondra_core::accounts::Provider::Claude, task_id: task.clone(), agent_id: node, conversation: id("conversation"), instance: id("instance"), host: "fixture-service".into(), model: None, account: None, leaves_limit: None };
    let (execution, _) = store
        .own(scope_of(&state), |owner| {
            owner.stage_command(&Actor::System, &envelope(&state, &id("admit"), admit), Attached::None)?;
            let journal = owner.journal();
            let pending = journal.load(&task)?.pending_inputs()[0].clone();
            journal.give_input_text(&task, InputPayload::new(pending, "Write the release notes").unwrap())?;
            journal.stage_launch(&task, &Placement::RemoteWorkspace("sandbox/workspace".into()), &binding())?;
            let execution = journal.load(&task)?.execution().unwrap().clone();
            journal.reserve_owner(&execution, 0)?;
            Ok(execution)
        })
        .unwrap();
    let state = store.load().unwrap();
    let input = InputId::new(state.lifecycle_journal[&task].iter().find_map(|record| match record {
        LifecycleRecord::Planned { input } => Some(input.clone()),
        _ => None,
    }).unwrap()).unwrap();
    let observation = OrderedObservation { owner_generation: 1, execution, cursor: 1, evidence: b"sandbox observation".to_vec() };
    store.own(scope_of(&state), |owner| owner.stage_observation(&binding(), 1, &observation, &Normalizer::Turn { input, work: false }, no_home(), false)).unwrap();
}

fn mcp_report(status: &str) -> Observation {
    Observation::McpServers { servers: vec![alondra_provider_contract::McpServerReport {
        name: "linear".into(), status: status.into(), error: None, source: Some("user".into()),
        transport: Some("http".into()), url: Some("https://mcp.linear.app/mcp".into()), traits: alondra_foundation::McpTraits { scope: alondra_foundation::McpScope::User, origin: alondra_foundation::McpOrigin::UserSettings, connect: alondra_foundation::McpConnect::SignIn, reconnect: true, sign_out: true, remove: true },
    }] }
}
/// Every byte under `root`, for whether something was ever written there.
fn written_anywhere(root: &std::path::Path, needle: &[u8]) -> Vec<PathBuf> {
    let mut found = vec![];
    for entry in std::fs::read_dir(root).unwrap().map(Result::unwrap) {
        let path = entry.path();
        if path.is_dir() {
            found.extend(written_anywhere(&path, needle));
        } else if std::fs::read(&path).unwrap().windows(needle.len()).any(|window| window == needle) {
            found.push(path);
        }
    }
    found
}

// How a node's MCP servers are and the sign-in its Claude opened are facts of its observations; a
// report init repeats changes nothing, and a failed MCP call reads the status only where the
// binding can. The browser's return reaches Claude's listener once, and its code is kept nowhere.
#[test]
fn a_node_s_mcp_servers_and_sign_in_are_recorded_and_its_return_reaches_only_claude_s_listener() {
    use crate::mcp_sign_in::{SignInError, complete};
    use alondra_provider_contract::McpSignInReport;
    use std::io::{BufRead, BufReader, Write};
    const CODE: &str = "one-time-code-7f3a9c";
    let (fixture, store, execution) = running();
    let runtime = runtime(&fixture, store);
    let observe = |cursor: u64, facts: Vec<Observation>| {
        let state = Arc::clone(runtime.read().state());
        runtime.own(scope_of(&state), |owner| owner.stage_observation(&binding(), 1, &batch(&execution, cursor), &Normalizer::Facts(facts), no_home(), false)).unwrap();
    };
    let agent = AgentId::from("agent-1");
    observe(1, vec![Observation::Available, mcp_report("needs-auth")]);
    assert_eq!(runtime.read().state().mcp[&agent].servers[0].status, McpStatus::NeedsAuth);
    let revision = runtime.read().state().revision;
    observe(2, vec![mcp_report("needs-auth")]);
    assert_eq!(runtime.read().state().revision, revision, "init repeats the servers as each prompt starts: nothing changes");
    observe(3, vec![Observation::McpToolFailed]);
    let controls: i64 = Connection::open(fixture.path()).unwrap().query_row("SELECT count(*) FROM lifecycle_controls", [], |row| row.get(0)).unwrap();
    assert_eq!(controls, 0, "a binding without MCP status reads none, and the observation still commits");

    let port = 49_200;
    observe(4, vec![Observation::McpSignIn { server: "linear".into(), sign_in: McpSignInReport::Browser {
        url: "https://linear.app/oauth/authorize?state=s1".into(), callback_port: Some(port), state: Some("s1".into()),
    } }]);
    let back = |state: &str| format!("http://localhost:{port}/callback?code={CODE}&state={state}");
    assert!(matches!(complete(&runtime, &task(), "linear", &back("another")), Err(SignInError::Refused(_))), "another sign-in's return");
    assert!(matches!(complete(&runtime, &task(), "linear", &format!("http://localhost:{}/callback?code={CODE}&state=s1", port + 1)), Err(SignInError::Refused(_))), "another listener");
    assert_eq!(complete(&runtime, &task(), "linear", "https://evil.example.com/callback?code=c&state=s1"), Err(SignInError::NotAReturn));
    let listeners = alondra_engine_doubles::sign_in_returns::of(runtime.ports());
    listeners.answer(Ok(400));
    assert!(matches!(complete(&runtime, &task(), "linear", &back("s1")), Err(SignInError::Undelivered(_))), "Claude refused the code");
    listeners.answer(Ok(200));
    complete(&runtime, &task(), "linear", &back("s1")).unwrap();
    assert_eq!(listeners.handed().last(), Some(&(port, format!("/callback?code={CODE}&state=s1"))));
    assert!(runtime.read().state().mcp[&agent].sign_ins.is_empty(), "the sign-in is no longer open");
    assert!(matches!(complete(&runtime, &task(), "linear", &back("s1")), Err(SignInError::Refused(_))), "a return is taken once");
    drop(runtime);
    assert_eq!(written_anywhere(&fixture.0, CODE.as_bytes()), Vec::<PathBuf>::new(), "the one-time code is written nowhere");
}

#[test]
fn a_failed_mcp_call_reads_the_status_where_the_binding_can() {
    let mcp = binding_with(BTreeSet::from([Capability::OfferInput, Capability::McpStatus]));
    let (fixture, store, execution) = running_with(&mcp);
    let runtime = runtime(&fixture, store);
    let observe = |cursor: u64, facts: Vec<Observation>| {
        let state = Arc::clone(runtime.read().state());
        runtime.own(scope_of(&state), |owner| owner.stage_observation(&mcp, 1, &batch(&execution, cursor), &Normalizer::Facts(facts), no_home(), false)).unwrap();
    };
    let reads = || {
        runtime.read().state().lifecycle_journal[&task()].iter().filter(|record| matches!(record,
            LifecycleRecord::ControlRequested { operation, .. } if format!("{operation:?}").starts_with("ReadMcpStatus"))).count()
    };
    observe(1, vec![Observation::Available, mcp_report("needs-auth")]);
    assert_eq!(reads(), 0);
    observe(2, vec![Observation::McpToolFailed]);
    assert_eq!(reads(), 1, "the failed call asks the host for the servers' status");
}

#[test]
fn the_retention_gives_the_disk_back_what_normalized_observations_held() {
    let (fixture, store, execution) = running();
    let runtime = runtime(&fixture, store);
    for cursor in 1..=60 {
        let state = Arc::clone(runtime.read().state());
        let mut observed = batch(&execution, cursor);
        observed.evidence.resize(32 * 1024, b'x');
        runtime.own(scope_of(&state), |owner| owner.stage_observation(&binding(), 1, &observed, &Normalizer::Facts(vec![]), no_home(), false)).unwrap();
    }
    let held: i64 = observer(&fixture).query_row("SELECT sum(length(bytes)) FROM provider_observations", [], |row| row.get(0)).unwrap();
    assert_eq!(held, 32 * 1024 + 59, "only the checkpoint's observation keeps its bytes");
    let pages = |name: &str| observer(&fixture).pragma_query_value(None, name, |row| row.get::<_, i64>(0)).unwrap();
    let before = pages("page_count");
    assert!(pages("freelist_count") > 0);
    assert_eq!(runtime.retain(alondra_core::now_millis()).unwrap().evidence, alondra_store::EvidenceRetention::default());
    assert_eq!(pages("auto_vacuum"), 2, "the store vacuums incrementally from now on");
    assert_eq!(pages("freelist_count"), 0);
    assert!(pages("page_count") < before, "{} pages, {before} before", pages("page_count"));
    runtime.retain(alondra_core::now_millis()).unwrap();
    assert_eq!(pages("auto_vacuum"), 2);
}

// A task that waits for an MCP server goes on once its own node reports it connected, after the
// user signed in through the card's routes away from the Mac: Connect opens one sign-in and
// hands every device the same page while Claude still waits for it, and where the browser came
// back to reaches Claude's listener in memory. Neither that address nor its one-time code is
// kept anywhere under Alondra's HOME.
#[test]
fn a_task_waiting_for_an_mcp_server_goes_on_after_the_sign_in_and_its_return_is_kept_nowhere() {
    a_returned_sign_in_has_the_node_connect_the_server_again(false);
}

// Handing the sign-in back ends it in the state at once. A watcher that never saw it open, because
// its task started late, still has the node connect the server again.
#[test]
fn a_sign_in_returned_before_the_watcher_saw_it_open_still_has_the_node_connect_the_server_again() {
    a_returned_sign_in_has_the_node_connect_the_server_again(true);
}

fn a_returned_sign_in_has_the_node_connect_the_server_again(watcher_starts_after_the_return: bool) {
    use crate::mcp_waits::{Opened, connect, give_back, reconnect};
    use alondra_provider_contract::McpSignInReport;
    use std::io::{BufRead, BufReader, Write};
    const CODE: &str = "one-time-code-5be1d4";
    let mcp = binding_with(BTreeSet::from([Capability::OfferInput, Capability::McpStatus, Capability::McpReconnect, Capability::McpSignIn]));
    let (fixture, store, execution) = running_with(&mcp);
    let runtime = Arc::new(runtime(&fixture, store));
    let cursor = std::sync::atomic::AtomicU64::new(0);
    let observe = |facts: Vec<Observation>| {
        let state = Arc::clone(runtime.read().state());
        let at = cursor.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        runtime.own(scope_of(&state), |owner| owner.stage_observation(&mcp, 1, &batch(&execution, at), &Normalizer::Facts(facts), no_home(), false)).unwrap();
    };
    let controls = |kind: &str| -> usize {
        runtime.read().state().lifecycle_journal[&task()].iter().filter(|record| matches!(record,
            LifecycleRecord::ControlRequested { operation, .. } if format!("{operation:?}").starts_with(kind))).count()
    };
    observe(vec![Observation::Available, mcp_report("needs-auth")]);
    let state = runtime.read().state().clone();
    let wait = CommandEnvelope { expected_revision: state.revision, ..envelope(&state, "wait-linear", Command::WaitForMcp { task_id: task(), server: "linear".into(), failing: None }) };
    runtime.execute(&agent(), &wait, None, || Ok(())).unwrap();
    let card = crate::mcp_waits::Target::Card(runtime.read().state().mcp_waiting()[0].card.clone());
    let tokio = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();

    let port = 49_201;
    let opening = tokio.spawn({
        let (runtime, card) = (runtime.clone(), card.clone());
        async move { connect(&*runtime, &card).await }
    });
    while controls("StartMcpSignIn") == 0 {
        assert!(!opening.is_finished(), "Connect asked for no sign-in: {:?}", tokio.block_on(opening));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    observe(vec![Observation::McpSignIn { server: "linear".into(), sign_in: McpSignInReport::Browser {
        url: "https://linear.app/oauth/authorize?state=s1".into(), callback_port: Some(port), state: Some("s1".into()),
    } }]);
    let page = Opened::Browser { server: "linear".into(), url: "https://linear.app/oauth/authorize?state=s1".into(), port: Some(port) };
    assert_eq!(tokio.block_on(opening).unwrap(), Ok(page.clone()));
    assert_eq!(tokio.block_on(connect(&*runtime, &card)), Ok(page), "another device gets the same page while Claude waits for it");
    assert_eq!(controls("StartMcpSignIn"), 1, "one sign-in for every device");

    let address = format!("http://localhost:{port}/callback?code={CODE}&state=s1");
    let refused = tokio.block_on(give_back(runtime.clone(), &card, "https://evil.example.com/callback?code=c&state=s1".into()));
    assert_eq!(refused.unwrap_err().code, "invalid_input");
    let watcher = || tokio.spawn(crate::mcp_waits::run(runtime.clone()));
    let early = (!watcher_starts_after_the_return).then(watcher);
    let mut changes = runtime.subscribe();
    tokio.block_on(give_back(runtime.clone(), &card, address.clone())).unwrap();
    assert_eq!(alondra_engine_doubles::sign_in_returns::of(runtime.ports()).handed(), [(port, format!("/callback?code={CODE}&state=s1"))]);
    let watching = early.unwrap_or_else(watcher);
    // Claude connects the server only after it answered the browser: the node must connect it again.
    tokio.block_on(async {
        while controls("ReconnectMcp") == 0 {
            changes.changed().await.unwrap();
        }
    });
    watching.abort();
    assert_eq!(runtime.read().state().mcp_waiting().len(), 1, "a return is no fact that the server connected");
    observe(vec![mcp_report("connected")]);
    assert!(runtime.read().state().mcp_waiting().is_empty(), "its own node reported it connected");
    assert!(matches!(runtime.read().state().lifecycle_journal[&task()].last(),
        Some(LifecycleRecord::Resumed { text: Some(text), .. }) if text.starts_with("linear is connected")));
    assert_eq!(reconnect(&*runtime, &card).unwrap_err().code, "conflict", "nothing waits any more");
    drop(tokio);
    drop(runtime);
    for kept in [CODE, address.as_str(), "callback?code"] {
        assert_eq!(written_anywhere(&fixture.0, kept.as_bytes()), Vec::<PathBuf>::new(), "{kept} is written nowhere");
    }
}

// 24 Dec: Connect woke a node that rested, and the first press did nothing. The node's host had to
// start and its Claude resume before it could open the sign-in, which took longer than Connect
// waited, so Connect failed while Claude went on to open it for nobody. Connect now says Claude is
// still opening it, and the next Connect waits for that same sign-in instead of asking again.
// spec: mcp-sign-in/connect-while-opening/still-opening-answer [unit]
#[test]
fn connect_waits_for_the_sign_in_claude_is_still_opening_and_asks_for_no_other() {
    use crate::mcp_waits::{Opened, connect};
    use alondra_provider_contract::McpSignInReport;
    let mcp = binding_with(BTreeSet::from([Capability::OfferInput, Capability::McpStatus, Capability::McpReconnect, Capability::McpSignIn]));
    let (fixture, store, execution) = running_with(&mcp);
    let runtime = Arc::new(runtime(&fixture, store));
    let cursor = std::sync::atomic::AtomicU64::new(0);
    let observe = |facts: Vec<Observation>| {
        let state = Arc::clone(runtime.read().state());
        let at = cursor.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        runtime.own(scope_of(&state), |owner| owner.stage_observation(&mcp, 1, &batch(&execution, at), &Normalizer::Facts(facts), no_home(), false)).unwrap();
    };
    let controls = |kind: &str| -> usize {
        runtime.read().state().lifecycle_journal[&task()].iter().filter(|record| matches!(record,
            LifecycleRecord::ControlRequested { operation, .. } if format!("{operation:?}").starts_with(kind))).count()
    };
    observe(vec![Observation::Available, mcp_report("needs-auth")]);
    let state = runtime.read().state().clone();
    let wait = CommandEnvelope { expected_revision: state.revision, ..envelope(&state, "wait-linear", Command::WaitForMcp { task_id: task(), server: "linear".into(), failing: None }) };
    runtime.execute(&agent(), &wait, None, || Ok(())).unwrap();
    let card = crate::mcp_waits::Target::Card(runtime.read().state().mcp_waiting()[0].card.clone());
    let tokio = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();

    assert_eq!(tokio.block_on(connect(&*runtime, &card)), Ok(Opened::Opening { server: "linear".into() }), "Claude has not answered yet");
    assert_eq!(controls("StartMcpSignIn"), 1);
    let again = tokio.spawn({
        let (runtime, card) = (runtime.clone(), card.clone());
        async move { connect(&*runtime, &card).await }
    });
    std::thread::sleep(std::time::Duration::from_millis(200));
    let port = 49_202;
    observe(vec![Observation::McpSignIn { server: "linear".into(), sign_in: McpSignInReport::Browser {
        url: "https://linear.app/oauth/authorize?state=s1".into(), callback_port: Some(port), state: Some("s1".into()),
    } }]);
    let page = Opened::Browser { server: "linear".into(), url: "https://linear.app/oauth/authorize?state=s1".into(), port: Some(port) };
    assert_eq!(tokio.block_on(again).unwrap(), Ok(page.clone()), "the next Connect gets the page Claude opened");
    assert_eq!(controls("StartMcpSignIn"), 1, "Claude was asked to open one sign-in");
    assert_eq!(tokio.block_on(connect(&*runtime, &card)), Ok(page), "and every Connect after gets the same page while Claude listens");
    assert_eq!(controls("StartMcpSignIn"), 1);
}

// The MCP servers screen acts on a server no task waits for: Connect opens its sign-in on the
// node that uses it, and Sign out has Claude forget its sign-in to it. A server only Alondra's
// screen names, by an opaque target, is the one the node reported.
#[test]
fn the_servers_screen_signs_in_to_and_out_of_a_server_no_task_waits_for() {
    use crate::mcp_waits::{Opened, Target, connect, reconnect, sign_out};
    use alondra_domain_model::McpServerKey;
    use alondra_provider_contract::McpSignInReport;
    let mcp = binding_with(BTreeSet::from([Capability::OfferInput, Capability::McpStatus, Capability::McpReconnect, Capability::McpSignIn,
        Capability::McpClearAuth]));
    let (fixture, store, execution) = running_with(&mcp);
    let runtime = Arc::new(runtime(&fixture, store));
    let cursor = std::sync::atomic::AtomicU64::new(0);
    let observe = |facts: Vec<Observation>| {
        let state = Arc::clone(runtime.read().state());
        let at = cursor.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        runtime.own(scope_of(&state), |owner| owner.stage_observation(&mcp, 1, &batch(&execution, at), &Normalizer::Facts(facts), no_home(), false)).unwrap();
    };
    let controls = |kind: &str| -> usize {
        runtime.read().state().lifecycle_journal[&task()].iter().filter(|record| matches!(record,
            LifecycleRecord::ControlRequested { operation, .. } if format!("{operation:?}").starts_with(kind))).count()
    };
    let tokio = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let unknown = Target::of("mcp-server-0000000000000000").unwrap();
    assert_eq!(tokio.block_on(connect(&*runtime, &unknown)).unwrap_err().code, "not_found", "a server no node reported");
    observe(vec![Observation::Available, mcp_report("needs-auth")]);
    assert!(runtime.read().state().mcp_waiting().is_empty(), "no task waits for it");
    let server = Target::of(&runtime.read().state().mcp_nodes()[0].servers.iter().map(McpServerKey::of).next().unwrap().target()).unwrap();
    assert_eq!(sign_out(&*runtime, &server).unwrap_err().code, "conflict", "no sign-in to forget while it needs one");

    let opening = tokio.spawn({
        let (runtime, server) = (runtime.clone(), server.clone());
        async move { connect(&*runtime, &server).await }
    });
    while controls("StartMcpSignIn") == 0 {
        assert!(!opening.is_finished(), "Connect asked for no sign-in: {:?}", tokio.block_on(opening));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    observe(vec![Observation::McpSignIn { server: "linear".into(), sign_in: McpSignInReport::Browser {
        url: "https://linear.app/oauth/authorize?state=s1".into(), callback_port: None, state: None,
    } }]);
    assert_eq!(tokio.block_on(opening).unwrap(), Ok(Opened::Browser { server: "linear".into(), url: "https://linear.app/oauth/authorize?state=s1".into(), port: None }));
    observe(vec![mcp_report("connected")]);
    assert_eq!(tokio.block_on(connect(&*runtime, &server)), Ok(Opened::Connected { server: "linear".into() }), "nothing to open once it is connected");
    assert_eq!(reconnect(&*runtime, &server), Ok(1));

    assert_eq!(sign_out(&*runtime, &server), Ok("linear".into()));
    assert!(matches!(runtime.read().state().lifecycle_journal[&task()].last(),
        Some(LifecycleRecord::ControlRequested { operation: alondra_domain_model::ControlRecord::ClearMcpSignIn { server }, .. }) if server == "linear"));
}

fn connector_report(status: &str) -> Observation {
    use alondra_foundation::{McpConnect, McpOrigin, McpScope, McpTraits};
    Observation::McpServers { servers: vec![alondra_provider_contract::McpServerReport {
        name: "claude.ai Gmail".into(), status: status.into(), error: None, source: Some("claudeai".into()),
        transport: Some("claudeai-proxy".into()), url: None,
        traits: McpTraits { scope: McpScope::User, origin: McpOrigin::Connector, connect: McpConnect::Connector, reconnect: true, sign_out: false, remove: false },
    }] }
}

// 17 Dec: a node waited for a claude.ai connector, the daemon restarted, and Connect and Reconnect
// on its card did nothing. What the daemon read of the node's servers lives only in memory, so
// Connect asked the resting node for them and gave up long before a Claude started anew to
// answer, and Reconnect refused a server it had no report of. A connector is signed in to on
// claude.ai: Connect gives that page whenever no running node can give its own at once, and
// Reconnect has a node the daemon heard nothing from say how its servers are.
#[test]
fn a_connector_s_card_signs_in_on_claude_ai_and_reconnects_after_a_restart() {
    use crate::mcp_waits::{Opened, Target, connect, reconnect};
    use alondra_provider_contract::McpSignInReport;
    let mcp = binding_with(BTreeSet::from([Capability::OfferInput, Capability::McpStatus, Capability::McpReconnect, Capability::McpSignIn]));
    let (fixture, store, execution) = running_with(&mcp);
    let mut runtime = runtime(&fixture, store);
    let cursor = std::sync::atomic::AtomicU64::new(0);
    let observe = |runtime: &DomainRuntime, facts: Vec<Observation>| {
        let state = Arc::clone(runtime.read().state());
        let at = cursor.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        runtime.own(scope_of(&state), |owner| owner.stage_observation(&mcp, 1, &batch(&execution, at), &Normalizer::Facts(facts), no_home(), false)).unwrap();
    };
    let controls = |runtime: &DomainRuntime, kind: &str| -> usize {
        runtime.read().state().lifecycle_journal[&task()].iter().filter(|record| matches!(record,
            LifecycleRecord::ControlRequested { operation, .. } if format!("{operation:?}").starts_with(kind))).count()
    };
    let page = Opened::Browser { server: "claude.ai Gmail".into(), url: alondra_provider_claude::CONNECTORS_PAGE.into(), port: None };
    observe(&runtime, vec![Observation::Available, connector_report("needs-auth")]);
    let state = runtime.read().state().clone();
    let wait = CommandEnvelope { expected_revision: state.revision, ..envelope(&state, "wait-gmail", Command::WaitForMcp { task_id: task(), server: "claude.ai Gmail".into(), failing: None }) };
    runtime.execute(&agent(), &wait, None, || Ok(())).unwrap();
    let card = Target::Card(runtime.read().state().mcp_waiting()[0].card.clone());
    let tokio = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();

    let shared = Arc::new(runtime);
    let opening = tokio.spawn({
        let (runtime, card) = (shared.clone(), card.clone());
        async move { connect(&*runtime, &card).await }
    });
    while controls(&shared, "StartMcpSignIn") == 0 {
        assert!(!opening.is_finished(), "Connect asked the running node for no sign-in: {:?}", tokio.block_on(opening));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    observe(&shared, vec![Observation::McpSignIn { server: "claude.ai Gmail".into(), sign_in: McpSignInReport::Refused { error: "Server not found: claude.ai Gmail".into() } }]);
    assert_eq!(tokio.block_on(opening).unwrap(), Ok(page.clone()), "a Claude that cannot sign in to it leaves claude.ai's page");
    runtime = Arc::try_unwrap(shared).unwrap_or_else(|_| panic!("Connect let go of the runtime"));

    let runtime = runtime_reopened(&fixture, runtime);
    assert!(runtime.read().state().mcp.is_empty(), "what the node reported did not outlive the restart");
    let asked = |runtime: &DomainRuntime| controls(runtime, "StartMcpSignIn") + controls(runtime, "ReadMcpStatus");
    let before = asked(&runtime);
    assert_eq!(tokio.block_on(connect(&runtime, &card)), Ok(page), "the card kept that its server is a connector");
    assert_eq!(asked(&runtime), before, "Connect waits for no node to answer");
    assert_eq!(reconnect(&runtime, &card), Ok(1));
    assert_eq!(controls(&runtime, "ReadMcpStatus"), 1, "the node says how its servers are");
    observe(&runtime, vec![connector_report("connected")]);
    assert!(runtime.read().state().mcp_waiting().is_empty(), "its own node reported it connected");
    assert!(matches!(runtime.read().state().lifecycle_journal[&task()].last(),
        Some(LifecycleRecord::Resumed { text: Some(text), .. }) if text.starts_with("claude.ai Gmail is connected")));
}

fn linear_and_connector(linear: &str, connector: &str) -> Observation {
    let (Observation::McpServers { servers: mut first }, Observation::McpServers { servers: second }) = (mcp_report(linear), connector_report(connector)) else { unreachable!() };
    first.extend(second);
    Observation::McpServers { servers: first }
}

// 24 Dec: a node waited for "claude.ai Sentry" and was told its Claude had no such server. Claude
// lists its servers as its session starts, a few seconds before the claude.ai connectors connect,
// and the daemon had not heard of them since. Alondra now asks the node's Claude once before it
// judges the wait.
// spec: mcp-sign-in/server-names/connector-listed-late [unit]
#[test]
fn a_connector_claude_listed_after_the_node_started_is_found_by_asking_claude_again() {
    use crate::mcp_waits::learn;
    let mcp = binding_with(BTreeSet::from([Capability::OfferInput, Capability::McpStatus, Capability::McpReconnect, Capability::McpSignIn]));
    let (fixture, store, execution) = running_with(&mcp);
    let runtime = Arc::new(runtime(&fixture, store));
    let cursor = std::sync::atomic::AtomicU64::new(0);
    let observe = |facts: Vec<Observation>| {
        let state = Arc::clone(runtime.read().state());
        let at = cursor.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        runtime.own(scope_of(&state), |owner| owner.stage_observation(&mcp, 1, &batch(&execution, at), &Normalizer::Facts(facts), no_home(), false)).unwrap();
    };
    let controls = |kind: &str| -> usize {
        runtime.read().state().lifecycle_journal[&task()].iter().filter(|record| matches!(record,
            LifecycleRecord::ControlRequested { operation, .. } if format!("{operation:?}").starts_with(kind))).count()
    };
    observe(vec![Observation::Available, mcp_report("needs-auth")]);
    let tokio = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let learning = tokio.spawn({
        let runtime = runtime.clone();
        async move { learn(&*runtime, &task(), "claude.ai Gmail").await }
    });
    while controls("ReadMcpStatus") == 0 {
        assert!(!learning.is_finished(), "Alondra asked Claude for nothing");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    observe(vec![linear_and_connector("needs-auth", "needs-auth")]);
    tokio.block_on(learning).unwrap();
    assert_eq!(controls("ReadMcpStatus"), 1, "Claude was asked once");
    let state = runtime.read().state().clone();
    let wait = CommandEnvelope { expected_revision: state.revision, ..envelope(&state, "wait-gmail", Command::WaitForMcp { task_id: task(), server: "claude.ai Gmail".into(), failing: None }) };
    runtime.execute(&agent(), &wait, None, || Ok(())).unwrap();
    assert_eq!(runtime.read().state().mcp_waiting()[0].server.name, "claude.ai Gmail");
    tokio.block_on(learn(&*runtime, &task(), "claude.ai Gmail"));
    assert_eq!(controls("ReadMcpStatus"), 1, "a server Claude already reported needs no question");
}

// spec: mcp-sign-in/server-names/read-waits-bounded [unit]
// spec: mcp-sign-in/server-names/unknown-server-lists-what-claude-has [unit]
#[test]
fn asking_claude_again_for_a_server_it_does_not_have_waits_a_bounded_time_and_asks_once() {
    use crate::mcp_waits::{LEARN, learn};
    let mcp = binding_with(BTreeSet::from([Capability::OfferInput, Capability::McpStatus, Capability::McpReconnect, Capability::McpSignIn]));
    let (fixture, store, execution) = running_with(&mcp);
    let runtime = Arc::new(runtime(&fixture, store));
    let state = Arc::clone(runtime.read().state());
    runtime.own(scope_of(&state), |owner| owner.stage_observation(&mcp, 1, &batch(&execution, 1),
        &Normalizer::Facts(vec![Observation::Available, mcp_report("needs-auth")]), no_home(), false)).unwrap();
    let tokio = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let started = std::time::Instant::now();
    tokio.block_on(learn(&*runtime, &task(), "claude.ai Tracker"));
    assert!(LEARN < std::time::Duration::from_secs(10), "{LEARN:?}");
    assert!(started.elapsed() < std::time::Duration::from_secs(10), "{:?}", started.elapsed());
    let asked = runtime.read().state().lifecycle_journal[&task()].iter().filter(|record| matches!(record,
        LifecycleRecord::ControlRequested { operation: alondra_domain_model::ControlRecord::ReadMcpStatus, .. })).count();
    assert_eq!(asked, 1);
    let state = runtime.read().state().clone();
    let wait = CommandEnvelope { expected_revision: state.revision, ..envelope(&state, "wait-tracker", Command::WaitForMcp { task_id: task(), server: "claude.ai Tracker".into(), failing: None }) };
    let refused = runtime.execute(&agent(), &wait, None, || Ok(())).unwrap_err();
    assert!(format!("{refused:?}").contains("Claude has no MCP server named claude.ai Tracker. Its servers: linear."), "{refused:?}");
}

// spec: mcp-sign-in/failing-calls/connect-signs-in-anew [unit]
#[test]
fn connect_on_a_server_whose_calls_fail_signs_out_of_it_and_opens_a_new_sign_in() {
    use crate::mcp_waits::{Opened, Target, connect};
    use alondra_provider_contract::McpSignInReport;
    let mcp = binding_with(BTreeSet::from([Capability::OfferInput, Capability::McpStatus, Capability::McpReconnect, Capability::McpSignIn, Capability::McpClearAuth]));
    let (fixture, store, execution) = running_with(&mcp);
    let runtime = Arc::new(runtime(&fixture, store));
    let cursor = std::sync::atomic::AtomicU64::new(0);
    let observe = |facts: Vec<Observation>| {
        let state = Arc::clone(runtime.read().state());
        let at = cursor.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        runtime.own(scope_of(&state), |owner| owner.stage_observation(&mcp, 1, &batch(&execution, at), &Normalizer::Facts(facts), no_home(), false)).unwrap();
    };
    let controls = |kind: &str| -> usize {
        runtime.read().state().lifecycle_journal[&task()].iter().filter(|record| matches!(record,
            LifecycleRecord::ControlRequested { operation, .. } if format!("{operation:?}").starts_with(kind))).count()
    };
    observe(vec![Observation::Available, mcp_report("connected")]);
    let state = runtime.read().state().clone();
    let wait = CommandEnvelope { expected_revision: state.revision, ..envelope(&state, "wait-linear",
        Command::WaitForMcp { task_id: task(), server: "linear".into(), failing: Some("403: this member is disabled".into()) }) };
    runtime.execute(&agent(), &wait, None, || Ok(())).unwrap();
    let card = Target::Card(runtime.read().state().mcp_waiting()[0].card.clone());
    let tokio = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let opening = tokio.spawn({
        let (runtime, card) = (runtime.clone(), card.clone());
        async move { connect(&*runtime, &card).await }
    });
    while controls("ClearMcpSignIn") == 0 {
        assert!(!opening.is_finished(), "Connect cleared no sign-in: {:?}", tokio.block_on(opening));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(controls("StartMcpSignIn"), 0, "no sign-in while Claude keeps the old one");
    observe(vec![mcp_report("needs-auth")]);
    while controls("StartMcpSignIn") == 0 {
        assert!(!opening.is_finished(), "Connect opened no sign-in: {:?}", tokio.block_on(opening));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    observe(vec![Observation::McpSignIn { server: "linear".into(), sign_in: McpSignInReport::Browser {
        url: "https://linear.app/oauth/authorize?state=s2".into(), callback_port: None, state: None,
    } }]);
    assert_eq!(tokio.block_on(opening).unwrap(), Ok(Opened::Browser { server: "linear".into(), url: "https://linear.app/oauth/authorize?state=s2".into(), port: None }));
    assert_eq!(controls("ClearMcpSignIn"), 1);
    observe(vec![mcp_report("connected")]);
    assert!(runtime.read().state().mcp_waiting().is_empty(), "the new sign-in connected it");
}

// spec: mcp-sign-in/failing-calls/connect-connector-opens-claude-ai [unit]
// spec: mcp-sign-in/failing-calls/reconnect-ends-failing-wait [unit]
#[test]
fn a_failing_connector_is_changed_on_claude_ai_and_reconnect_has_its_tasks_try_again() {
    use crate::mcp_waits::{Opened, Target, connect, reconnect};
    let mcp = binding_with(BTreeSet::from([Capability::OfferInput, Capability::McpStatus, Capability::McpReconnect, Capability::McpSignIn, Capability::McpClearAuth]));
    let (fixture, store, execution) = running_with(&mcp);
    let runtime = Arc::new(runtime(&fixture, store));
    let cursor = std::sync::atomic::AtomicU64::new(0);
    let observe = |facts: Vec<Observation>| {
        let state = Arc::clone(runtime.read().state());
        let at = cursor.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        runtime.own(scope_of(&state), |owner| owner.stage_observation(&mcp, 1, &batch(&execution, at), &Normalizer::Facts(facts), no_home(), false)).unwrap();
    };
    let controls = |kind: &str| -> usize {
        runtime.read().state().lifecycle_journal[&task()].iter().filter(|record| matches!(record,
            LifecycleRecord::ControlRequested { operation, .. } if format!("{operation:?}").starts_with(kind))).count()
    };
    observe(vec![Observation::Available, connector_report("connected")]);
    let state = runtime.read().state().clone();
    let wait = CommandEnvelope { expected_revision: state.revision, ..envelope(&state, "wait-gmail",
        Command::WaitForMcp { task_id: task(), server: "claude.ai Gmail".into(), failing: Some("403: this member is disabled".into()) }) };
    runtime.execute(&agent(), &wait, None, || Ok(())).unwrap();
    let card = Target::Card(runtime.read().state().mcp_waiting()[0].card.clone());
    let tokio = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let page = Opened::Browser { server: "claude.ai Gmail".into(), url: alondra_provider_claude::CONNECTORS_PAGE.into(), port: None };
    assert_eq!(tokio.block_on(connect(&*runtime, &card)), Ok(page));
    assert_eq!(controls("ClearMcpSignIn") + controls("StartMcpSignIn"), 0, "Claude keeps its connection");
    assert_eq!(reconnect(&*runtime, &card), Ok(1));
    assert_eq!(controls("ReconnectMcp"), 1);
    observe(vec![connector_report("connected")]);
    assert!(runtime.read().state().mcp_waiting().is_empty());
    assert!(matches!(runtime.read().state().lifecycle_journal[&task()].last(),
        Some(LifecycleRecord::Resumed { text: Some(text), .. }) if text == "claude.ai Gmail was connected again: try your call again. If it still fails, wait for it again with the error."));
}

// 21 Oct, in the sandbox: a node said it waits for Linear and was told its Claude had no such
// server. A write outside the domain had made the store load the state again from its rows, which
// never hold what the nodes reported of their MCP servers. A reload keeps it.
#[test]
fn what_a_node_reported_of_its_mcp_servers_outlives_a_reload_of_the_state_from_its_rows() {
    let (_fixture, mut store, execution) = running();
    let state = store.load().unwrap();
    store.own(scope_of(&state), |owner| owner.stage_observation(&binding(), 1, &batch(&execution, 1),
        &Normalizer::Facts(vec![Observation::Available, mcp_report("needs-auth")]), no_home(), false)).unwrap();
    let before = store.load().unwrap();
    assert_eq!(before.mcp[&AgentId::from("agent-1")].servers[0].name, "linear");
    store.conn.execute("UPDATE domain_meta SET revision = revision WHERE singleton = 1", []).unwrap();
    let after = store.load().unwrap();
    assert!(!Arc::ptr_eq(&before, &after), "the store loaded the state again from its rows");
    assert_eq!(after.mcp, before.mcp, "the reload kept what the node reported");
}

// What Claude says of its usage during a turn belongs to the account of the binding that ran the
// turn; the same reading again soon after changes nothing.
#[test]
fn a_usage_observation_is_recorded_for_the_account_of_the_binding_that_produced_it() {
    use alondra_core::usage::{Share, WindowKind};
    use alondra_provider_contract::{UsageReport, UsageWindow, UsageWindowKind};
    let native_binding=ProviderBinding::new("composite-binding".into(),"claude-agent-sdk".into(),"fixture-instance".into(),"fixture-config".into(),1,1,
        BTreeSet::from([Capability::OfferInput]),"fixture-credential-reference".into(),1).unwrap();
    let (fixture, store, execution) = running_with(&native_binding);
    let runtime = runtime(&fixture, store);
    let state=runtime.read();
    runtime.execute_as_system(envelope(state.state(),"native-account",Command::RecordAccounts {accounts:vec![alondra_core::accounts::AccountStatus { antigravity: None,
        provider:alondra_core::accounts::Provider::Claude,id:alondra_core::accounts::AccountId::parse("fixture-credential-reference").unwrap(),name:"Native account".into(),state:alondra_core::accounts::AccountState::SignedIn,native_identity: None, email:None,plan:None,billing:Default::default(),sign_ins: 0, profile: None,
    }],reserve:alondra_core::usage::default_reserve()})).unwrap();
    drop(state);
    let observe = |cursor: u64, facts: Vec<Observation>| {
        let state = Arc::clone(runtime.read().state());
        runtime.own(scope_of(&state), |owner| owner.stage_observation(&native_binding, 1, &batch(&execution, cursor), &Normalizer::Facts(facts), no_home(), false)).unwrap();
    };
    let week = |used: u16, exhausted: bool| Observation::Usage(UsageReport {
        windows: vec![UsageWindow { kind: UsageWindowKind::Weekly, used, resets_at: Some(4_102_444_800_000), exhausted }], plan: None,
    });
    observe(1, vec![Observation::Available, week(5_300, false)]);
    let usage = runtime.read().state().account_usage.clone();
    assert_eq!(usage.iter().map(|u| u.account.as_str()).collect::<Vec<_>>(), ["fixture-credential-reference"], "the binding's credential names the account");
    assert_eq!(usage[0].window(&WindowKind::Weekly).map(|w| w.reading.used), Some(Share::of(0.53)));
    let revision = runtime.read().state().revision;
    observe(2, vec![week(5_300, false)]);
    assert_eq!(runtime.read().state().revision, revision, "the same reading again changes nothing");
    observe(3, vec![week(10_000, true), Observation::Usage(UsageReport { windows: vec![], plan: Some("max".into()) })]);
    let usage = runtime.read().state().account_usage[0].clone();
    assert!(usage.window(&WindowKind::Weekly).unwrap().reading.exhausted, "the week ran out");
    assert_eq!(usage.day_start.map(|start| start.weekly), Some(Share::of(0.53)), "today still starts from its first reading");
    assert_eq!(usage.plan.as_deref(), Some("max"));
}

#[test]
fn a_previous_native_credentials_generation_cannot_change_the_new_accounts_auth_or_quota(){
    use alondra_core::accounts::{AccountId,AccountState,AccountStatus,Provider};
    use alondra_core::usage::WindowKind;
    use alondra_provider_contract::{ApiFailure,TurnOutcome,UsageReport,UsageWindow,UsageWindowKind};
    let native=ProviderBinding::new("composite-binding".into(),"claude-agent-sdk".into(),"fixture-instance".into(),"fixture-config".into(),1,1,BTreeSet::from([Capability::OfferInput]),"default".into(),1).unwrap();
    let (fixture,store,execution)=running_with(&native);let runtime=runtime(&fixture,store);
    let publish=|email:&str,signed_in:bool,id:&str|{
        let state=runtime.read();let account=AccountStatus{ antigravity: None,provider:Provider::Claude,id:AccountId::default_account(),name:"Native default".into(),state:if signed_in{AccountState::SignedIn}else{AccountState::SignedOut},native_identity: None, email:Some(email.into()),plan:None,billing:Default::default(),sign_ins: 0, profile: None};
        runtime.execute_as_system(envelope(state.state(),id,Command::RecordAccounts{accounts:vec![account],reserve:alondra_core::usage::default_reserve()})).unwrap();
    };
    publish("first@example.test",true,"source-native-account");
    let input=runtime.read().state().lifecycle_of(&task()).unwrap().pending_inputs()[0].clone();let turn=TurnId::new("native-first-turn").unwrap();
    let observe=|cursor:u64,facts:Vec<Observation>|{let state=Arc::clone(runtime.read().state());runtime.own(scope_of(&state),|owner|owner.stage_observation(&native,1,&batch(&execution,cursor),&Normalizer::Facts(facts),no_home(),false)).unwrap();};
    observe(1,vec![Observation::Available,Observation::TurnStarted{input,turn:turn.clone()}]);
    publish("first@example.test",false,"source-native-logout");publish("replacement@example.test",true,"replacement-native-login");publish("replacement@example.test",false,"replacement-native-logout");
    assert!(crate::accounts::generation_provider(runtime.read().state(),&alondra_core::accounts::AccountKey::new(Provider::Claude,AccountId::default_account()))>native.credential_generation());
    observe(2,vec![Observation::ModelAnswered,Observation::Usage(UsageReport{windows:vec![UsageWindow{kind:UsageWindowKind::Weekly,used:10_000,resets_at:None,exhausted:true}],plan:None}),Observation::TurnEnded{turn,outcome:TurnOutcome::ApiFailed(ApiFailure {error:"authentication_failed".into(),status:Some(401),resets_at:None, ..Default::default() }), disposition: alondra_provider_contract::TurnDisposition::Reusable }]);
    let state=runtime.read();assert_eq!(state.state().accounts[0].email.as_deref(),Some("replacement@example.test"));assert_eq!(state.state().accounts[0].state,AccountState::SignedOut);
    assert!(!state.state().account_usage.iter().any(|usage|usage.provider==Provider::Claude && usage.account.is_default() && usage.window(&WindowKind::Weekly).is_some_and(|window|window.reading.exhausted)));
    assert!(state.state().lifecycle_of(&task()).unwrap().turn().is_none(),"the previous task turn still commits");
    assert_eq!(state.state().lifecycle_of(&task()).unwrap().cursor(),Some(3),"Available, TurnStarted and TurnEnded remain three distinct lifecycle facts");
    let normalized:i64=runtime.store.lock().unwrap().sqlite().conn.query_row("SELECT cursor FROM provider_normalization_checkpoints WHERE task_id=?1 AND generation=?2",rusqlite::params![TASK,i64::try_from(execution.generation()).unwrap()],|row|row.get(0)).unwrap();
    assert_eq!(normalized,2,"the two raw observations still have their exact committed normalization checkpoint");
}

#[test]
fn a_codex_turn_the_usage_limit_ended_holds_its_task_even_when_its_account_is_not_confirmed(){
    use alondra_domain_model::ProviderHold;
    use alondra_provider_contract::{ApiFailure,TurnOutcome};
    let native=ProviderBinding::new("composite-binding".into(),"codex-app-server".into(),"fixture-instance".into(),"fixture-config".into(),1,1,BTreeSet::from([Capability::OfferInput]),"default".into(),1).unwrap();
    let (fixture,store,execution)=running_with(&native);let runtime=runtime(&fixture,store);
    let input=runtime.read().state().lifecycle_of(&task()).unwrap().pending_inputs()[0].clone();let turn=TurnId::new("codex-limit-turn").unwrap();
    let observe=|cursor:u64,facts:Vec<Observation>|{let state=Arc::clone(runtime.read().state());runtime.own(scope_of(&state),|owner|owner.stage_observation(&native,1,&batch(&execution,cursor),&Normalizer::Facts(facts),no_home(),false)).unwrap();};
    observe(1,vec![Observation::Available,Observation::TurnStarted{input,turn:turn.clone()}]);
    observe(2,vec![Observation::TurnEnded{turn,outcome:TurnOutcome::ApiFailed(ApiFailure {error:"rate_limit".into(),status:Some(429),resets_at:Some(4_102_444_800), ..Default::default() }), disposition: alondra_provider_contract::TurnDisposition::Reusable }]);
    let state=runtime.read();
    assert!(state.state().claude_held().iter().any(|held|held.task==task() && held.hold==ProviderHold::Usage),"the limit holds the task until the provider's reset");
}

/// Whether the Antigravity account `default`, of `access`, still takes new nodes at `now` after
/// one of its turns ended because the quota ran out until 2100-01-01.
fn antigravity_takes_nodes_after_a_used_up_quota(access:alondra_core::antigravity_account::Access,now:alondra_core::Millis)->bool{
    use alondra_core::accounts::{AccountId,AccountState,AccountStatus,AntigravityStatus,Provider};
    use alondra_provider_contract::{ApiFailure,TurnOutcome};
    let native=ProviderBinding::new("composite-binding".into(),"antigravity-acp".into(),"fixture-instance".into(),"fixture-config".into(),1,1,BTreeSet::from([Capability::OfferInput]),"default".into(),1).unwrap();
    let (fixture,store,execution)=running_with(&native);let runtime=runtime(&fixture,store);
    let account=AccountStatus{antigravity:Some(AntigravityStatus{access,project:None,location:None,key_set:true,unavailable:None,key_refused:false,tools_blocked:false}),provider:Provider::Antigravity,id:AccountId::default_account(),name:"Antigravity".into(),state:AccountState::SignedIn,native_identity:None,email:None,plan:None,billing:access.default_billing(),sign_ins:0,profile:None};
    let state=runtime.read();
    runtime.execute_as_system(envelope(state.state(),"antigravity-account",Command::RecordAccounts{accounts:vec![account],reserve:alondra_core::usage::default_reserve()})).unwrap();
    drop(state);
    let input=runtime.read().state().lifecycle_of(&task()).unwrap().pending_inputs()[0].clone();let turn=TurnId::new("antigravity-quota-turn").unwrap();
    let observe=|cursor:u64,facts:Vec<Observation>|{let state=Arc::clone(runtime.read().state());runtime.own(scope_of(&state),|owner|owner.stage_observation(&native,1,&batch(&execution,cursor),&Normalizer::Facts(facts),no_home(),false)).unwrap();};
    observe(1,vec![Observation::Available,Observation::TurnStarted{input,turn:turn.clone()}]);
    observe(2,vec![Observation::TurnEnded{turn,outcome:TurnOutcome::ApiFailed(ApiFailure {error:"rate_limit".into(),status:Some(429),resets_at:Some(4_102_444_800), ..Default::default() }), disposition: alondra_provider_contract::TurnDisposition::Reusable }]);
    let state=runtime.read();
    !state.state().account_usage.iter().any(|usage|usage.provider==Provider::Antigravity && usage.account.is_default() && usage.plan_exhausted(now))
}

// spec: antigravity/quota/billed-per-use-is-never-held [unit]
#[test]
fn an_antigravity_account_billed_per_use_is_never_held_for_a_used_up_quota(){
    use alondra_core::antigravity_account::Access;
    let now=alondra_core::now_millis();
    assert!(antigravity_takes_nodes_after_a_used_up_quota(Access::ApiKey,now),"an api_key account takes new nodes");
    assert!(antigravity_takes_nodes_after_a_used_up_quota(Access::CloudProject,now),"a cloud_project account takes new nodes");
    assert!(!antigravity_takes_nodes_after_a_used_up_quota(Access::Enterprise,now),"a Gemini Enterprise account is held until the reset");
}

#[test]
fn a_live_native_cell_continuation_is_one_durable_input_without_retiring_own_work() {
    let (fixture,mut store,execution)=running();let input=pending_input(&mut store);let runtime=runtime(&fixture,store);let work=WorkId::new("owned-code-cell").unwrap();let turn=TurnId::new("cell-origin").unwrap();
    let observe=|cursor,facts|{let state=runtime.state().unwrap();runtime.own(scope_of(&state),|owner|owner.stage_observation(&binding(),1,&batch(&execution,cursor),&Normalizer::Facts(facts),no_home(),false)).unwrap().0};
    observe(1,vec![Observation::Available,Observation::TurnStarted{input,turn:turn.clone()},Observation::WorkStarted{turn:turn.clone(),work:work.clone()}]);
    observe(2,vec![Observation::TurnEnded{turn,outcome:alondra_provider_contract::TurnOutcome::Completed, disposition: alondra_provider_contract::TurnDisposition::Reusable }]);
    let state=runtime.state().unwrap();runtime.execute_as_system(envelope(&state,"already-queued",Command::TellNode{task_id:task(),text:"Preserve this existing input".into(), from_user: false, answers: None})).unwrap();
    let before=runtime.state().unwrap();let pending=before.lifecycle_of(&task()).unwrap().pending_inputs().iter().map(|input|input.as_str().to_owned()).collect::<Vec<_>>();
    let before_runtime_cursor=before.lifecycle_of(&task()).unwrap().cursor();
    let before_told=before.lifecycle_journal[&task()].iter().filter(|record|matches!(record,alondra_domain_model::LifecycleRecord::Told{..})).count();
    let continuation=Observation::ContinuationRequested{work:work.clone(),activation:"process/root/origin/exec".into(),text:"Use functions.wait for the existing cell".into()};
    assert_eq!(observe(3,vec![continuation.clone()]),ObservationAcceptance::Accepted);
    let state=runtime.state().unwrap();let after=state.lifecycle_of(&task()).unwrap().pending_inputs().iter().map(|input|input.as_str().to_owned()).collect::<Vec<_>>();assert_eq!(&after[..pending.len()],pending.as_slice());assert_eq!(after.len(),pending.len()+1);
    assert_eq!(state.lifecycle_of(&task()).unwrap().cursor(),before_runtime_cursor,"Tell queues a real input and domain event; it is not a new native runtime fact");
    assert_eq!(state.lifecycle_journal[&task()].iter().filter(|record|matches!(record,alondra_domain_model::LifecycleRecord::Told{..})).count(),before_told+1,"the zero cursor delta cannot skip the actual durable Tell");
    assert!(!state.lifecycle_journal[&task()].iter().any(|record|matches!(record,alondra_domain_model::LifecycleRecord::WorkEnded{work:ended,..} if ended==work.as_str())));
    let before=counts(&observer(&fixture));assert_eq!(observe(3,vec![continuation]),ObservationAcceptance::Duplicate);assert_eq!(counts(&observer(&fixture)),before);
    let told:i64=observer(&fixture).query_row("SELECT count(*) FROM command_audit WHERE command_id LIKE 'native-work-followup-%'",[],|row|row.get(0)).unwrap();assert_eq!(told,1);
    let state=runtime.state().unwrap();let before=counts(&observer(&fixture));let error=runtime.own(scope_of(&state),|owner|owner.stage_observation(&binding(),1,&batch(&execution,4),&Normalizer::Facts(vec![Observation::ContinuationRequested{work:WorkId::new("unknown-cell").unwrap(),activation:"unknown".into(),text:"Do not invent a follow-up".into()}]),no_home(),false));assert!(error.is_err());assert_eq!(counts(&observer(&fixture)),before,"an unowned cell cannot advance raw evidence/checkpoint or queue input");
    let state=runtime.state().unwrap();let accepted=runtime.own(scope_of(&state),|owner|owner.stage_observation(&binding(),1,&batch(&execution,4),&Normalizer::Facts(vec![Observation::ContinuationRequested{work:WorkId::new("unknown-cell").unwrap(),activation:"unknown".into(),text:"Do not invent a follow-up".into()}]),no_home(),true)).unwrap().0;assert_eq!(accepted,ObservationAcceptance::Accepted,"a late continuation is acknowledged with no input after explicit domain refusal");
    let before_terminal=runtime.state().unwrap().lifecycle_of(&task()).unwrap().cursor().unwrap();
    observe(5,vec![Observation::WorkEnded{work:work.clone(),continuation:alondra_foundation::ContinuationId::new("finished-cell").unwrap()}]);
    assert_eq!(runtime.state().unwrap().lifecycle_of(&task()).unwrap().cursor(),Some(before_terminal+1),"positive native terminal evidence still advances the exact native cursor");
    let late=Normalizer::Facts(vec![Observation::ContinuationRequested{work,activation:"late-original-cell".into(),text:"The finished cell needs no follow-up".into()}]);
    let state=runtime.state().unwrap();let before=counts(&observer(&fixture));assert!(runtime.own(scope_of(&state),|owner|owner.stage_observation(&binding(),1,&batch(&execution,6),&late,no_home(),false)).is_err());assert_eq!(counts(&observer(&fixture)),before);
    let state=runtime.state().unwrap();assert_eq!(runtime.own(scope_of(&state),|owner|owner.stage_observation(&binding(),1,&batch(&execution,6),&late,no_home(),true)).unwrap().0,ObservationAcceptance::Accepted);
    drop(runtime);let reopened=crate::wiring::open_at(&fixture.0,&fixture.path()).unwrap();let state=reopened.state().unwrap();let remaining=state.lifecycle_of(&task()).unwrap().pending_inputs().iter().map(|input|input.as_str().to_owned()).collect::<Vec<_>>();assert_eq!(remaining,after,"the real durable input queue survives restart without a second store");
}

/// Production, 2026-11-07 (t-main-red-accounts-email-lowercase, observation 139): the end of a
/// turn that read a notification still waiting. The domain consumes that notification as the
/// turn ends, a fact the observation did not name: the observation commits, its owner goes on, and
/// the task's cursor moves past both.
#[test]
fn a_turn_end_that_consumes_a_notification_it_read_commits() {
    let (_fixture, runtime, execution, turn) = resumed_with_a_notification_waiting();
    let before = cursor_of(&runtime);
    let state = Arc::clone(runtime.read().state());
    let end = Normalizer::Facts(vec![Observation::TurnEnded { turn, outcome: alondra_provider_contract::TurnOutcome::Completed, disposition: alondra_provider_contract::TurnDisposition::Reusable }]);
    let (acceptance, _) = runtime
        .own(scope_of(&state), |owner| owner.stage_observation(&binding(), 1, &batch(&execution, 5), &end, no_home(), false))
        .expect("the end of the turn commits");
    assert_eq!(acceptance, ObservationAcceptance::Accepted);
    assert_eq!(cursor_of(&runtime), before + 2, "the end of the turn and the notification it read");
    let records = runtime.read().state().lifecycle_journal.get(&task()).cloned().unwrap_or_default();
    assert!(
        records.iter().any(|record| matches!(record, alondra_domain_model::LifecycleRecord::WorkContinued { continuation } if continuation == "claude-notification:b")),
        "the notification the turn read is consumed: {records:?}"
    );
}





/// Which failures discard an observation is decided on their type.
#[test]
fn only_the_observation_s_own_failures_discard_it() {
    use crate::domain_store::{AdapterRefusal, DiscardReason};
    use alondra_agent_application::Error;
    let refused = |error: Error| DiscardReason::of(&ObservationRefusal::Provider(error).into());
    let stored = |error: alondra_store::Error| DiscardReason::of(&StoreError::from(error));
    assert_eq!(stored(alondra_store::Error::UnsettledObservation), Some(DiscardReason::Unsettled));
    assert_eq!(refused(Error::Adapter(AdapterError::UnknownInput)), Some(DiscardReason::AdapterRefused(AdapterRefusal::UnknownInput)));
    assert_eq!(refused(Error::Adapter(AdapterError::Storage("MissingAdapterInput".into()))), Some(DiscardReason::AdapterRefused(AdapterRefusal::Storage)));
    assert_eq!(refused(Error::ObservationCapacity), Some(DiscardReason::Capacity));
    assert_eq!(refused(Error::RequiresDomainCommand), Some(DiscardReason::Unrecordable));
    assert_eq!(DiscardReason::of(&ObservationRefusal::Unrecordable("a fact".into()).into()), Some(DiscardReason::Unrecordable));
    assert_eq!(DiscardReason::of(&DomainError::new("conflict", "refused").into()), Some(DiscardReason::DomainRefused));
    for kept in [alondra_store::Error::StaleOwner, alondra_store::Error::StalePermit, alondra_store::Error::ObservationConflict, alondra_store::Error::CheckpointConflict, alondra_store::Error::CorruptJournal] {
        assert_eq!(stored(kept), None);
    }
    assert_eq!(refused(Error::Adapter(AdapterError::Disconnected)), None);
    assert_eq!(refused(Error::BindingMismatch), None);
    assert_eq!(DiscardReason::of(&StoreError::Storage(anyhow::anyhow!("the disk is full"))), None);
}


/// 2026-11-10: the domain refused an input the provider consumed when another waited at the head
/// of the queue, and the daemon left the fact out of the journal. Every fact of the execution is
/// recorded now.
#[test]
fn an_observation_with_a_fact_the_old_rules_refused_leaves_nothing_unrecorded() {
    let (fixture, store, execution) = running();
    let runtime = runtime(&fixture, store);
    let state = runtime.state().unwrap();
    runtime.execute_fixture(&Actor::User { user_id: "fixture-user".into() }, envelope(&state, "answer-fixture-question", answer())).unwrap();
    let input = runtime.read().state().lifecycle_of(&task()).unwrap().pending_inputs()[0].clone();
    let observe = |cursor, facts| {
        let state = runtime.state().unwrap();
        runtime.own(scope_of(&state), |owner| {
            owner.stage_observation(&binding(), 1, &batch(&execution, cursor), &Normalizer::Facts(facts), no_home(), false)?;
            assert!(owner.unrecorded().is_empty(), "every fact is recorded: {:?}", owner.unrecorded());
            Ok(())
        }).unwrap()
    };
    observe(1, vec![Observation::Available, Observation::TurnStarted { input: input.clone(), turn: TurnId::new("turn-1").unwrap() }]);
    observe(2, vec![Observation::Input { input: input.clone(), stage: alondra_provider_contract::InputStage::Started }]);
    let state = runtime.state().unwrap();
    assert!(
        matches!(state.lifecycle_journal[&task()].last(), Some(LifecycleRecord::InputConsumed { input: consumed }) if consumed == input.as_str()),
        "the consumed input is in the journal: {:?}", state.lifecycle_journal[&task()]
    );
}

fn observe_facts(runtime: &DomainRuntime, execution: &ExecutionStamp, cursor: u64, facts: Vec<Observation>) {
    let state = Arc::clone(runtime.read().state());
    runtime.own(scope_of(&state), |owner| {
        owner.stage_observation(&binding(), 1, &batch(execution, cursor), &Normalizer::Facts(facts), no_home(), true)?;
        assert!(owner.unrecorded().is_empty(), "the domain records all of it");
        Ok(())
    }).unwrap();
}

// The session went idle by Claude Code's own account while the task's record still ran a turn and
// its foreground work, whose end Alondra never read: the turn ends there, without a result, and so
// does the work.
#[test]
fn an_idle_session_ends_the_turn_and_the_work_the_task_still_reads_as_running() {
    let (fixture, store, execution) = running();
    let runtime = runtime(&fixture, store);
    let input = runtime.read().state().lifecycle_of(&task()).unwrap().pending_inputs()[0].clone();
    let turn = TurnId::new("claude-message:hung").unwrap();
    observe_facts(&runtime, &execution, 1, vec![Observation::Available, Observation::TurnStarted { input, turn: turn.clone() },
        Observation::WorkStarted { turn, work: WorkId::new("claude-task:foreground").unwrap() }]);
    assert_eq!(runtime.read().state().lifecycle_of(&task()).unwrap().activity(), alondra_domain::ActivityView::Working);
    observe_facts(&runtime, &execution, 2, vec![Observation::Reconciled { idle: true, live: BTreeSet::new() }]);
    let state = runtime.state().unwrap();
    let lifecycle = state.lifecycle_of(&task()).unwrap();
    assert!(!matches!(lifecycle.activity(), alondra_domain::ActivityView::Working | alondra_domain::ActivityView::OwnWork),
        "an idle session runs nothing: {:?}", state.lifecycle_journal[&task()]);
    assert!(lifecycle.running_work().is_empty());
    assert!(state.lifecycle_journal[&task()].iter().any(|record| matches!(record, LifecycleRecord::TurnEnded { turn, .. } if turn == "claude-message:hung")));
}

// The background work Claude Code still lists keeps the task's own work running; the one its list
// no longer names stops counting, and only its notification is left to take up.
#[test]
fn work_the_live_list_no_longer_names_stops_counting_as_the_task_s_own() {
    let (fixture, store, execution) = running();
    let runtime = runtime(&fixture, store);
    let input = runtime.read().state().lifecycle_of(&task()).unwrap().pending_inputs()[0].clone();
    let turn = TurnId::new("claude-message:first").unwrap();
    let (kept, lost) = (WorkId::new("claude-task:dev-server").unwrap(), WorkId::new("claude-task:build").unwrap());
    observe_facts(&runtime, &execution, 1, vec![Observation::Available, Observation::TurnStarted { input, turn: turn.clone() },
        Observation::WorkStarted { turn: turn.clone(), work: kept.clone() }, Observation::WorkStarted { turn: turn.clone(), work: lost.clone() },
        Observation::TurnEnded { turn, outcome: alondra_provider_contract::TurnOutcome::Completed, disposition: alondra_provider_contract::TurnDisposition::Reusable }]);
    assert_eq!(runtime.read().state().lifecycle_of(&task()).unwrap().activity(), alondra_domain::ActivityView::OwnWork);
    observe_facts(&runtime, &execution, 2, vec![Observation::Reconciled { idle: false, live: BTreeSet::from([kept.clone()]) }]);
    let state = runtime.state().unwrap();
    assert_eq!(state.lifecycle_of(&task()).unwrap().running_work(), vec![&kept]);
    observe_facts(&runtime, &execution, 3, vec![Observation::Reconciled { idle: false, live: BTreeSet::new() }]);
    let state = runtime.state().unwrap();
    let lifecycle = state.lifecycle_of(&task()).unwrap();
    assert_eq!(lifecycle.activity(), alondra_domain::ActivityView::Continuation, "«En segundo plano» ends as the empty list arrives");
    assert!(lifecycle.running_work().is_empty());
}

// A list during a turn says nothing of the turn's foreground work, which it never names.
#[test]
fn a_list_during_a_turn_leaves_the_turn_and_its_work_alone() {
    let (fixture, store, execution) = running();
    let runtime = runtime(&fixture, store);
    let input = runtime.read().state().lifecycle_of(&task()).unwrap().pending_inputs()[0].clone();
    let turn = TurnId::new("claude-message:first").unwrap();
    let foreground = WorkId::new("claude-task:foreground").unwrap();
    observe_facts(&runtime, &execution, 1, vec![Observation::Available, Observation::TurnStarted { input, turn: turn.clone() },
        Observation::WorkStarted { turn, work: foreground.clone() }]);
    observe_facts(&runtime, &execution, 2, vec![Observation::Reconciled { idle: false, live: BTreeSet::new() }]);
    let state = runtime.state().unwrap();
    let lifecycle = state.lifecycle_of(&task()).unwrap();
    assert_eq!(lifecycle.activity(), alondra_domain::ActivityView::Working);
    assert_eq!(lifecycle.running_work(), vec![&foreground]);
}
