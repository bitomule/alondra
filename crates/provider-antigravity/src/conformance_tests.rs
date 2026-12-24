//! The provider conformance suite, run through Antigravity's real normalizer.
use alondra_provider_host::{HostNormalizer, HostOwner, HostScope, InputRecord, SessionRecord};
use alondra_agent_protocol::{Body, Event, Fence, Frame, Observation, encode};
use alondra_foundation::MessageUuid;
use alondra_provider_conformance::{Host, Native, Provider};
use alondra_provider_contract::{Capability, OrderedObservation};
use alondra_store::OwnerGrant;
use serde_json::Value;
use std::collections::BTreeSet;

/// The conversation every Antigravity transcript of the suite runs in.
const SESSION: &str = "30000000-0000-4000-8000-000000000001";

struct Suite;

fn fence(owner: &OwnerGrant) -> Fence {
    Fence { profile_id: "conformance".into(), account_id: "conformance".into(), data_epoch: owner.epoch().clone(), host_id: owner.host().into() }
}

impl Native for Suite {
    type Normalizer = HostNormalizer<crate::Antigravity>;
    fn provider(&self) -> Provider {
        Provider::Antigravity
    }
    /// The set the `antigravity-acp` binding declares: no background work, compaction or MCP
    fn capabilities(&self) -> BTreeSet<Capability> {
        crate::capabilities()
    }
    fn normalizer(&self, owner: &OwnerGrant, host: Host) -> HostNormalizer<crate::Antigravity> {
        HostNormalizer::new(HostScope {
            session: Some(SessionRecord { session_id: MessageUuid::new(SESSION).expect("a session id"), continued: false }),
            fence: Some(fence(owner)),
            first_cursor: host.first_cursor,
            host_ended: host.ended,
        })
    }
    fn evidence(&self, owner: &OwnerGrant, cursor: u64, observation: &Value) -> Result<Vec<u8>, String> {
        let observation: Observation = serde_json::from_value(observation.clone()).map_err(|error| format!("observation {cursor}: {error}"))?;
        let frame = Frame::new(Body::Event(Event { fence: fence(owner), execution: owner.wire_execution(), cursor, observation }));
        let framed = encode(&frame).map_err(|error| format!("observation {cursor}: {error:?}"))?;
        Ok(framed[4..].to_vec())
    }
    fn input_record(&self, native: &str) -> Result<Vec<u8>, String> {
        let message_id = MessageUuid::new(native).map_err(|error| format!("{native}: {error}"))?;
        serde_json::to_vec(&InputRecord { message_id }).map_err(|error| error.to_string())
    }
    fn ends_host(&self, observation: &OrderedObservation) -> bool {
        crate::native_exited(observation)
    }
}

// spec: antigravity/conformance/simple-turn [unit]
// spec: antigravity/conformance/several-turns [unit]
// spec: antigravity/conformance/input-during-turn-waits-for-the-prompt [unit]
// spec: antigravity/conformance/interrupt [unit]
// spec: antigravity/conformance/process-dies-then-resume [unit]
// spec: antigravity/conformance/decision-survives-restart [unit]
// spec: antigravity/conformance/finished-input-not-taken-again [unit]
// spec: antigravity/conformance/consumed-input-named-by-provider [unit]
// spec: antigravity/conformance/decisions [unit]
// spec: antigravity/conformance/usage-limit-reset-is-a-divergence [unit]
#[test]
fn every_scenario_of_the_suite_holds_for_antigravity() {
    alondra_provider_conformance::run(&Suite).assert_conforms();
}

/// A transcript of one input: a message chunk saying `early` naming the session before it is ready,
/// the session opening, the prompt sent, a `session/update` for each of `updates` (its `params`),
/// and the prompt ending.
fn one_turn(early: &str, updates: &[Value]) -> String {
    let ready = "40000000-0000-4000-8000-000000000001";
    let sdk = |payload: Value| serde_json::json!({"type": "emit_inbound", "frame": {"type": "sdk", "kind": "message", "native": {"turn_id": "alondra:3"}, "payload": payload, "failures": []}});
    let chunk = |params: Value| sdk(serde_json::json!({"jsonrpc": "2.0", "method": "session/update", "params": params}));
    let mut lines = vec![
        serde_json::json!({"type": "transcript_start", "provider": "antigravity", "protocol_version": 1, "sdk_version": "antigravity-acp-1", "model": "model-a", "captured_at": "2026-11-22", "scenario": "updates-of-another-session", "origin": "written"}),
        serde_json::json!({"type": "expect_outbound", "frame": {"input": "input-1", "native": "60000000-0000-4000-8000-000000000001"}}),
        chunk(serde_json::json!({"sessionId": ready, "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": early}}})),
        sdk(serde_json::json!({"method": "alondra/sessionReady", "params": {"sessionId": ready, "logicalConversationId": SESSION, "cwd": "/Users/ana/work", "model": "model-a", "processGeneration": "process-1", "resumed": false, "agyVersion": "1.5.14"}})),
        sdk(serde_json::json!({"method": "alondra/promptSent", "params": {"sessionId": ready, "inputId": "60000000-0000-4000-8000-000000000001", "turnId": "alondra:3"}})),
    ];
    lines.extend(updates.iter().cloned().map(chunk));
    lines.push(sdk(serde_json::json!({"method": "alondra/promptEnded", "params": {"sessionId": ready, "inputId": "60000000-0000-4000-8000-000000000001", "turnId": "alondra:3", "stopReason": "end_turn"}})));
    lines.iter().map(Value::to_string).collect::<Vec<_>>().join("\n")
}

// spec: antigravity/turns/updates-of-another-session-ignored [unit]
#[test]
fn updates_of_another_session_reach_no_fact_of_the_task() {
    let update = |text: &str| serde_json::json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}});
    let ours = alondra_provider_conformance::replay_text(&Suite, &one_turn("Early", &[serde_json::json!({"sessionId": "40000000-0000-4000-8000-000000000001", "update": update("Done.")})])).unwrap();
    assert!(ours.iter().any(|fact| fact == "ModelAnswered"), "the session's own update answers: {ours:?}");
    let others = [
        serde_json::json!({"sessionId": "40000000-0000-4000-8000-000000000002", "update": update("Another session")}),
        serde_json::json!({"sessionId": null, "update": update("No session")}),
        serde_json::json!({"sessionId": 1, "update": update("A number")}),
        serde_json::json!({"update": update("Missing")}),
    ];
    let facts = alondra_provider_conformance::replay_text(&Suite, &one_turn("Early", &others)).unwrap();
    assert_eq!(facts, ["Available", "InputHeld(input-1)", "TurnStarted(T1, input-1)", "TurnEnded(T1, Completed, reusable)", "Reconciled(idle, live=[])"], "no update of another session, nor one before the session is ready, is the task's");
}
