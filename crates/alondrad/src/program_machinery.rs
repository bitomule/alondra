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
use alondra_engine_sdk::sdk_owner::SdkOwners as _;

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
        let read = self.domain.read();
        let state = read.state();
        let nodes = state.tasks.values().filter(|task| !task.over() && task.provider == provider && task.agent_id.is_some())
            .filter(|task| state.lifecycle_of(&task.id).is_ok_and(|lifecycle| lifecycle.turn().is_some() || !lifecycle.running_work().is_empty())
                || self.domain.admission().gave_slot(&task.id))
            .count();
        nodes + usize::from(answering)
    }

    fn close_resting(&self, program: Program) -> bool {
        let provider = provider_of(program);
        let read = self.domain.read();
        let state = read.state();
        let mut open = false;
        for task in state.tasks.values().filter(|task| !task.over() && task.provider == provider) {
            let Some(agent) = &task.agent_id else { continue };
            if self.domain.owns_sdk_host(agent) && state.host_releasable(&task.id) {
                self.domain.ask_to_release_host(agent);
                open = true;
            }
        }
        open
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
