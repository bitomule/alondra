use super::*;
use alondra_domain_model::*;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};
use alondra_agent_application::{InputMetadata, ObservationNormalizer, ObservedFact};
use alondra_domain::{RuntimeFact, TaskLifecycle, Trigger};
use alondra_core::usage::{Share, UsageReading, WindowKind, WindowReading};
use alondra_foundation::ExecutionStamp;
use alondra_provider_contract::{AdapterError, Capability, McpServerReport, McpSignInReport, OrderedObservation, Placement, PreparedCommand, ProviderBinding, TurnOutcome};
use alondra_store::{
    AdapterState, AuthorityScope, CommandEvidence, Committed, CommittedCommand, CommittedControl, ControlAttempt,
    ControlPermit, DispatchAttempt, DispatchPermit, DispatchReceipt, InputPayload, LifecycleTransaction,
    ObservationAcceptance, OwnerGrant, UnresolvedCommand, UnresolvedControl,
};

pub(super) use alondra_engine_ports::journal::owner::ObservationRefusal;
pub fn admit_through_sdk(runtime: &crate::domain_runtime::DomainRuntime, task: &TaskId, agent: &str) {
    admit_through_sdk_with_host(runtime, task, agent, "fixture-service");
}

pub fn admit_through_sdk_with_host(runtime: &crate::domain_runtime::DomainRuntime, task: &TaskId, agent: &str, host: &str) {
    admit_with(runtime, task, agent, host, ("composite-binding", "fixture-instance"), &[Capability::OfferInput]);
}

/// As `admit_through_sdk`, with a provider that also holds decisions open inside a turn.
pub fn admit_deciding_through_sdk(runtime: &crate::domain_runtime::DomainRuntime, task: &TaskId, agent: &str) {
    admit_with(runtime, task, agent, "fixture-service", ("deciding-binding", "deciding-instance"),
        &[Capability::OfferInput, Capability::Decisions]);
}

/// Keeps what a permission asked inside a turn needs for its answer to reach the provider.
pub fn keep_permission_request(runtime: &crate::domain_runtime::DomainRuntime, task: &TaskId, epoch: u64) {
    let state = runtime.state().unwrap();
    let request = alondra_store::DecisionRequest::new(format!("request-{task}-{epoch}"), Some(format!("tool-{task}-{epoch}")),
        alondra_provider_contract::DecisionKind::Permission, b"{}".to_vec()).unwrap();
    runtime.own(AuthorityScope::new(state.data_epoch.clone()).unwrap(), |owner| {
        owner.with_lifecycle(&mut |journal| {
            let execution = journal.load(task)?.execution().unwrap().clone();
            journal.put_decision_request(&execution, epoch, &request)?;
            Ok(())
        })
    }).unwrap();
}

fn admit_with(runtime: &crate::domain_runtime::DomainRuntime, task: &TaskId, agent: &str, host: &str, (binding, instance): (&str, &str),
    capabilities: &[Capability]) {
    let state = runtime.state().unwrap();
    let admit = CommandEnvelope {
        protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: format!("admit-{task}").into(),
        expected_revision: state.revision,
        command: Command::AdmitExecution { provider: alondra_core::accounts::Provider::Claude,
            task_id: task.clone(), agent_id: agent.into(), conversation: format!("conversation-{task}"), instance: format!("resource-{task}"),
            host: host.into(), model: None, account: None, leaves_limit: None,
        },
    };
    let binding = ProviderBinding::new(binding.into(), host.into(), instance.into(), "fixture-config".into(),
        1, 1, capabilities.iter().copied().collect(), "fixture-credential-reference".into(), 1).unwrap();
    runtime.own(AuthorityScope::new(state.data_epoch.clone()).unwrap(), |owner| {
        owner.stage_command(&Actor::System, &admit, Attached::None)?;
        owner.with_lifecycle(&mut |journal| {
            let pending = journal.load(task)?.pending_inputs()[0].clone();
            journal.give_input_text(task, InputPayload::new(pending, "Fixture input").unwrap())?;
            journal.stage_launch(task, &Placement::RemoteWorkspace("fixture/workspace".into()), &binding)?;
            let execution = journal.load(task)?.execution().unwrap().clone();
            journal.reserve_owner(&execution, 0)?;
            Ok(())
        })
    }).unwrap();
}
