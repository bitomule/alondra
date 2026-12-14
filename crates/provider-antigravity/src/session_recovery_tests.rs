//! What an Antigravity host that ends before its session opens leaves for the decision of session
//! recovery: the code agy refused the resume with, else how agy's process ended.
use super::resume_refusal;
use super::tests::{observed, reported};
use alondra_agent_protocol::Observation;
use alondra_engine_ports::agent_workers::{AgentProvider as _, StartupCause};
use serde_json::json;

// spec: session-recovery.never-starts/startup-cause-recorded
#[test]
fn agy_refusing_the_resume_with_32603_is_recorded_as_the_provider_error_32603() {
    let refused = observed(json!({"method": "alondra/resumeRefused", "params": {"code": -32603}}));
    assert_eq!(resume_refusal(&refused), Some(StartupCause::ProviderError { code: -32603 }));
    assert_eq!(crate::agent::Antigravity.startup_cause(&refused), Some(StartupCause::ProviderError { code: -32603 }), "the provider gives the owner that cause");
    assert_eq!(resume_refusal(&observed(json!({"method": "alondra/sessionReady", "params": {}}))), None, "only a refused resume is a startup cause");
}

// spec: session-recovery.lost-conversation/agy-present-conversation-retries-as-before
// The host reports agy's exit with the status 1 and no reason (agent-host/antigravity-session.test.mjs).
// The owner reads that report through the provider into the cause a Claude host that ends with the
// exit status 1 and no reason leaves, `StartupCause::ExitStatus { code: 1 }` with no provider
// cause, and decides on that cause alone, whatever the provider.
#[test]
fn an_agy_that_exits_with_the_status_1_and_no_reason_leaves_the_cause_a_claude_host_leaves() {
    let exited = reported(Observation::ProcessExited { exit_code: Some(1), signal: None });
    let cause = crate::agent::Antigravity.native_exit(&exited);
    assert_eq!(cause, Some(StartupCause::ExitStatus { code: 1 }));
    assert!(cause.unwrap().without_provider_cause(), "agy gave no reason");
    assert_eq!(crate::agent::Antigravity.startup_cause(&exited), None, "an exit is no refused resume");
}
