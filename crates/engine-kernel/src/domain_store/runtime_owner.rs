use super::*;
use alondra_domain_model::*;
use alondra_provider_contract::{Capability, Placement, ProviderBinding};
use alondra_store::{
    AuthorityScope, InputPayload,
};

pub fn admit_through_sdk(runtime: &crate::domain_runtime::DomainRuntime, task: &TaskId, agent: &str) {
    admit_through_sdk_with_host(runtime, task, agent, "fixture-service");
}

pub fn admit_through_sdk_with_host(runtime: &crate::domain_runtime::DomainRuntime, task: &TaskId, agent: &str, host: &str) {
    let state = runtime.state().unwrap();
    let admit = CommandEnvelope {
        protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: format!("admit-{task}").into(),
        expected_revision: state.revision,
        command: Command::AdmitExecution { provider: alondra_core::accounts::Provider::Claude,
            task_id: task.clone(), agent_id: agent.into(), conversation: format!("conversation-{task}"), instance: format!("resource-{task}"),
            host: host.into(), model: None, account: None, leaves_limit: None,
        },
    };
    let binding = ProviderBinding::new("composite-binding".into(), host.into(), "fixture-instance".into(), "fixture-config".into(),
        1, 1, std::collections::BTreeSet::from([Capability::OfferInput]), "fixture-credential-reference".into(), 1).unwrap();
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
