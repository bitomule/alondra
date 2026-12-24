// implements: session-recovery
//! The worker of a provider's host as the engine's port `AgentWorker` sees it: the same for every
//! provider, whose `AgentProvider` only adds what is its own.
use crate::adapter::{Found as HostFound, HostWorker};
use crate::provider::NativeProvider;
use alondra_agent_application::{InputMetadata, ObservationNormalizer};
use alondra_engine_ports::agent_host::{EndedHost, HostStop};
use alondra_engine_ports::agent_workers::{AgentWorker, EndedJournal, Found, NativeLiveness, Retained, RetainedEvent};
use alondra_foundation::clock::Bell;
use alondra_provider_contract::{AdapterError, Handoff, HandoffProof, OrderedObservation, PreparedCommand, ProviderBinding};
use alondra_store::{AdapterState, CommittedCommand, CommittedControl, CommittedObservation, ControlAttempt, DispatchAttempt, OwnerGrant};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

impl<P: NativeProvider> AgentWorker for HostWorker<P> {
    fn state_directory(&self) -> &std::path::Path { HostWorker::state_directory(self) }
    fn binding(&self) -> &ProviderBinding { HostWorker::binding(self) }
    fn owner_generation(&self) -> Result<u64, AdapterError> { HostWorker::owner_generation(self) }
    fn install_owner(&mut self, grant: OwnerGrant, state: AdapterState) -> Result<(), AdapterError> { HostWorker::install_owner(self, grant, state) }
    fn adopt_owner(&mut self, grant: OwnerGrant, state: AdapterState) -> Result<(), AdapterError> { HostWorker::adopt_owner(self, grant, state) }
    fn find_host(&mut self, grant: &OwnerGrant, state: &AdapterState) -> Result<Found, AdapterError> {
        Ok(match HostWorker::find_host(self, grant, state)? {
            HostFound::Live => Found::Live,
            HostFound::Ended(journal) => Found::Ended(Box::new(journal)),
        })
    }
    fn take_ended(&mut self) -> Option<EndedHost> { HostWorker::take_ended(self) }
    fn relaunch(&mut self, grant: OwnerGrant, state: AdapterState, base: u64, resume: bool, opens_on_control: bool, environment: BTreeMap<String, String>) -> Result<(), AdapterError> {
        HostWorker::relaunch(self, grant, state, base, resume, opens_on_control, environment)
    }
    fn reconcile(&mut self, command: &[u8]) -> Result<Handoff, AdapterError> { HostWorker::reconcile(self, command) }
    fn archived_handoffs(&self, grant: &OwnerGrant, state: &AdapterState, commands: &[&[u8]]) -> Result<Vec<HandoffProof>, AdapterError> { HostWorker::archived_handoffs(self, grant, state, commands) }
    fn ended_handoffs(&self, grant: &OwnerGrant, state: &AdapterState, commands: &[&[u8]]) -> Result<Vec<HandoffProof>, AdapterError> { HostWorker::ended_handoffs(self, grant, state, commands) }
    fn stage_input(&mut self, metadata: InputMetadata<'_, '_>) -> Result<(), AdapterError> { HostWorker::stage_input(self, metadata) }
    fn prepare(&mut self, attempt: &DispatchAttempt, metadata: InputMetadata<'_, '_>) -> Result<PreparedCommand, AdapterError> { HostWorker::prepare(self, attempt, metadata) }
    fn submit(&mut self, command: &CommittedCommand) -> Result<Handoff, AdapterError> { HostWorker::submit(self, command) }
    fn stopper(&self) -> Option<HostStop> { HostWorker::stopper(self) }
    fn retired_host(&mut self) -> Option<PathBuf> { HostWorker::retired_host(self) }
    fn host_group(&self) -> Option<i32> { HostWorker::host_group(self) }
    fn runs_another_release(&self) -> bool { HostWorker::runs_another_release(self) }
    fn host_exited(&mut self) -> bool { HostWorker::host_exited(self) }
    fn host_exit(&self) -> Option<alondra_engine_ports::agent_workers::HostExit> { HostWorker::host_exit(self) }
    fn prepare_control(&mut self, attempt: &ControlAttempt) -> Result<PreparedCommand, AdapterError> { HostWorker::prepare_control(self, attempt) }
    fn submit_control(&mut self, command: &CommittedControl) -> Result<Handoff, AdapterError> { HostWorker::submit_control(self, command) }
    fn stop(&mut self) -> Result<(), AdapterError> { HostWorker::stop(self) }
    fn poll(&mut self) -> Result<Option<OrderedObservation>, AdapterError> { HostWorker::poll(self) }
    fn readable(&self, timeout: Duration) -> Result<bool, AdapterError> { HostWorker::readable(self, timeout) }
    fn readable_unless_rung(&self, timeout: Duration, bell: &Bell) -> Result<bool, AdapterError> { HostWorker::readable_unless_rung(self, timeout, bell) }
    fn normalizer(&self) -> &dyn ObservationNormalizer { HostWorker::normalizer(self) }
    fn acknowledge(&mut self, observation: &CommittedObservation) -> Result<(), AdapterError> { HostWorker::acknowledge(self, observation) }
    fn continue_session(&mut self, session: &str) -> Result<(), AdapterError> { HostWorker::continue_session(self, session) }
    fn hand_over(&mut self, context: String) { HostWorker::hand_over(self, context) }
    fn discard_prepared(&mut self) { HostWorker::discard_prepared(self) }
    fn supports_plan_supersession(&self) -> bool { HostWorker::supports_plan_supersession(self) }
    fn request_state(&mut self, request: &str) -> Result<bool, AdapterError> { HostWorker::request_state(self, request) }
    fn watches_native(&self) -> bool { P::HOST.watches_native_child }
    fn native_liveness(&mut self) -> Result<Option<NativeLiveness>, AdapterError> {
        if !P::HOST.watches_native_child {
            return Ok(None);
        }
        HostWorker::native_liveness(self).map(Some)
    }
}

impl EndedJournal for crate::EndedJournal {
    fn events(&self) -> Vec<RetainedEvent> { crate::EndedJournal::events(self).to_vec() }
    fn retained(&self, command: &[u8]) -> Result<Retained, AdapterError> { crate::EndedJournal::retained(self, command) }
    fn last_cursor(&self) -> u64 { crate::EndedJournal::last_cursor(self) }
}
