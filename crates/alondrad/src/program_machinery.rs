//! What the program updates ask of the engine: the turns of a program under way, its resting
//! sessions and what follows a change.
// implements: program-updates
use std::sync::{Arc, Weak};

use alondra_engine_ports::gate::GateOf;
use alondra_core::program_updates::{Program, provider_of};
use alondra_daemon_server::client_routes::Client;
use alondra_daemon_server::program_updates::Machinery;
use alondra_engine_admission::AdmissionOf as _;
use alondra_engine_orchestrator::domain_orchestrator;
use alondra_engine_orchestrator::engine::OrchestratorOf as _;
use alondra_engine_ports::Runtime;
use alondra_engine_sdk::program_sessions::{close_resting_nodes, node_turns_under_way};

pub(crate) struct Engine {
    pub domain: Arc<dyn Runtime>,
    pub client: Weak<Client>,
}

impl Machinery for Engine {
    fn turns_under_way(&self, program: Program) -> usize {
        let provider = provider_of(program);
        let answering = !self.domain.orchestrator().runs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
            && domain_orchestrator::load(self.domain.home())
                .is_ok_and(|runtime| runtime.conversation.is_some_and(|conversation| conversation.provider == provider));
        let nodes = node_turns_under_way(&*self.domain, provider, &|task| self.domain.admission().gave_slot(task));
        nodes + usize::from(answering)
    }

    fn close_resting(&self, program: Program) -> bool {
        close_resting_nodes(&*self.domain, provider_of(program))
    }

    fn changed(&self) {
        self.domain.gate().poke();
        if let Some(client) = self.client.upgrade() {
            client.programs_changed();
        }
    }

    fn updated(&self, _: Program) {
        let domain = self.domain.clone();
        alondra_core::clock::spawn_blocking_unwatched(move || alondra_daemon_engine::accounts::check_now(&*domain, domain.home()));
    }
}

#[cfg(test)]
#[path = "program_machinery_tests.rs"]
mod tests;
