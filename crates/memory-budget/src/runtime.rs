//! The daemon's domain opened on a HOME, and commands committed to it as its callers commit them.
use crate::home::Home;
use alondra_domain_model::{Actor, Command, CommandEnvelope, CommandOutcome, PROTOCOL_VERSION};
use alondra_engine_kernel::domain_runtime::DomainRuntime;
use alondra_engine_ports::journal::StoreError;
use alondra_store_sqlite::Sqlite;

pub fn open(home: &Home) -> DomainRuntime {
    DomainRuntime::open_observed(home.path(), &home.database(), &Sqlite(&alondra_domain_rules::Rules), None, vec![]).unwrap()
}

pub fn user() -> Actor {
    Actor::User { user_id: "user-1".into() }
}

pub fn agent() -> Actor {
    Actor::Agent { agent_id: "agent-1".into() }
}

pub fn run(runtime: &DomainRuntime, actor: &Actor, id: &str, command: Command) -> Result<CommandOutcome, StoreError> {
    let data_epoch = runtime.state().unwrap().data_epoch.clone();
    runtime.execute_fixture(actor, CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch, command_id: id.into(), expected_revision: 0, command })
}
