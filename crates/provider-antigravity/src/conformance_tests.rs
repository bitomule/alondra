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

// spec: antigravity/conformance/simple-turn
// spec: antigravity/conformance/several-turns
// spec: antigravity/conformance/input-during-turn-waits-for-the-prompt
// spec: antigravity/conformance/interrupt
// spec: antigravity/conformance/process-dies-then-resume
// spec: antigravity/conformance/decision-survives-restart
// spec: antigravity/conformance/finished-input-not-taken-again
// spec: antigravity/conformance/consumed-input-named-by-provider
// spec: antigravity/conformance/decisions
// spec: antigravity/conformance/usage-limit-reset-is-a-divergence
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

// spec: antigravity-turns/turns/updates-of-another-session-ignored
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

/// Recordings of a real agy 1.6.1, played through what the host reports, with synthetic paths, ids
/// and texts.
pub(crate) const RECORDINGS: &[(&str, &str)] = &[
    ("agy-mcp-tool-and-bypass-command", include_str!("../recordings/agy-mcp-tool-and-bypass-command.jsonl")),
    ("agy-edit-outside-denied", include_str!("../recordings/agy-edit-outside-denied.jsonl")),
    ("agy-update-steps", include_str!("../recordings/agy-update-steps.jsonl")),
    ("agy-turn-the-quota-cut", include_str!("../recordings/agy-turn-the-quota-cut.jsonl")),
];

// spec: antigravity/conformance/real-agy-recordings
#[test]
fn recordings_of_a_real_agy_are_read_without_a_failure() {
    let mut kinds = std::collections::BTreeSet::new();
    for (name, text) in RECORDINGS {
        let ready = text.lines().find(|line| line.contains("alondra/sessionReady")).unwrap();
        assert!(ready.contains(r#""agyVersion":"1.6.1""#), "{name} names the agy it was recorded from");
        for line in text.lines() {
            let value: Value = serde_json::from_str(line).unwrap();
            if let Some(kind) = value.pointer("/frame/payload/params/update/sessionUpdate").and_then(Value::as_str) {
                kinds.insert(kind.to_owned());
            }
        }
        let facts = alondra_provider_conformance::replay_text(&Suite, text).unwrap_or_else(|error| panic!("{name}: {error}"));
        let ended: Vec<_> = facts.iter().filter(|fact| fact.starts_with("TurnEnded")).collect();
        assert!(!ended.is_empty(), "{name}: {facts:?}");
        for (at, fact) in ended.iter().enumerate() {
            let quota = *name == "agy-turn-the-quota-cut" && at == ended.len() - 1;
            let expected = if quota { "ApiFailed(rate_limit, status=429, resets=1797853888)" } else { "Completed" };
            assert!(fact.contains(expected), "{name}: turn {at} ends {fact}, not {expected}: {facts:?}");
        }
        let opened = facts.iter().filter(|fact| fact.starts_with("TurnStarted") || fact.starts_with("TurnUnprompted")).count();
        assert_eq!(opened, ended.len(), "{name}: the session's own updates open no turn: {facts:?}");
    }
    for kind in ["agent_thought_chunk", "agent_message_chunk", "tool_call", "tool_call_update", "usage_update", "session_info_update", "current_mode_update", "config_option_update", "available_commands_update"] {
        assert!(kinds.contains(kind), "the recordings hold {kind}");
    }
}

// spec: antigravity/conformance/divergence-that-stopped-fails
#[test]
fn a_known_divergence_of_antigravity_that_no_longer_happens_fails_the_suite() {
    use alondra_provider_conformance::{Verdict, catalogue::{DIVERGENCES, SCENARIOS}, judge};
    let known = DIVERGENCES.iter().find(|known| known.provider == Provider::Antigravity).expect("Antigravity has a known divergence");
    let scenario = SCENARIOS.iter().find(|scenario| scenario.name == known.scenario).expect("it is one of a scenario of the suite");
    let said = |facts: &[&str]| judge(scenario, Ok(facts.iter().map(|fact| (*fact).to_owned()).collect()), Some(known));
    assert_eq!(said(known.actual), Verdict::KnownDivergence(known.cause));
    let Verdict::Failed(reason) = said(scenario.expected) else { panic!("a divergence that stopped must fail") };
    assert!(reason.contains(known.cause) && reason.contains("remove its entry"), "{reason}");
}

// spec: antigravity/conformance/declares-what-acp-offers
#[test]
fn the_binding_declares_exactly_what_acp_offers() {
    use alondra_engine_ports::agent_workers::AgentProvider as _;
    let offered = BTreeSet::from([
        Capability::OfferInput, Capability::Interrupt, Capability::ForceStop, Capability::SetModel, Capability::SetPermissionMode,
        Capability::Decisions, Capability::ResumeAfterRestart, Capability::PlanSupersession,
    ]);
    assert_eq!(crate::Antigravity.capabilities(), offered);
}
