// implements: task-flow
//! Where the engine is put together: the domain runtime of `engine-kernel` opens with how the card
//! of a decision a node's SDK host asks for is built, with every subsystem that hears of its
//! commits, in the order they hear of each one, and with the ports the engine's crates ask each
//! other through. The kernel itself knows none of them.
use alondra_engine_kernel::domain_runtime::{CommitObserver, DomainRuntime};
use alondra_engine_ports::journal::JournalFiles;
use anyhow::Result;
use std::path::Path;

pub fn open(home: &Path, files: &dyn JournalFiles) -> Result<DomainRuntime> {
    open_at(home, &alondra_engine_ports::journal::active_path(home), files)
}

pub fn open_at(home: &Path, database: &Path, files: &dyn JournalFiles) -> Result<DomainRuntime> {
    let runtime = DomainRuntime::open_observed(home, database, files, Some(alondra_daemon_engine::wiring::held_cards()), observers())?;
    wire_engine(runtime.ports());
    crate::wire_providers(runtime.ports());
    Ok(runtime)
}

/// Gives the registry every port's implementation the engine's pieces provide, the parts of
/// `DomainApi` the server asks among them. The hosts of agents, GitHub and the screens are the
/// root's seams.
pub fn wire_engine(registry: &alondra_engine_ports::Registry) {
    alondra_daemon_engine::wiring::wire(registry);
    alondra_engine_sdk::wiring::wire(registry);
    alondra_engine_admission::wire(registry);
    alondra_engine_orchestrator::wire(registry);
    alondra_engine_github::wire(registry);
    alondra_engine_mcp::wire(registry);
    alondra_engine_worktrees::wire(registry);
    alondra_engine_live::wire(registry);
}

/// Every subsystem that hears of the runtime's commits, in the order they hear of each one. The
/// engine's tests open it with their copy, `engine-sdk/src/engine_assembly.rs`.
pub fn observers() -> Vec<Box<dyn CommitObserver>> {
    vec![
        Box::new(alondra_daemon_engine::gate::PauseResume),
        Box::new(alondra_engine_live::sdk_live::EndedWaits),
        Box::new(alondra_engine_sdk::task_closer::Unattended),
        Box::new(alondra_daemon_engine::allow_always::ChosenAlways),
        Box::new(alondra_engine_sdk::sdk_owner::Retakes),
    ]
}
