//! A runtime that is not the kernel's: it hands every call to the runtime it wraps. A test runs a
//! piece of the engine on it to show the piece needs only the `Runtime` context, never the
//! runtime's own type.
// implements: model-catalog/estimated-cost
use alondra_domain_model::*;
use alondra_engine_ports::journal::OwnerJournal;
use alondra_engine_ports::journal::owner::StagedOutcome;
use alondra_engine_ports::journal::{Journal, ReadTransaction, RequestLaunch, StoreError, TransportIdentity};
use alondra_engine_ports::{Registry, Runtime};
use alondra_foundation::runtime_mutex::RuntimeMutex;
use alondra_store::{AuthorityScope, Committed, ContextPage, ContextRef};
use alondra_foundation::principal::{Capability, Principal};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

pub struct Forwarded(pub Arc<dyn Runtime>);

impl Runtime for Forwarded {
    fn ports(&self) -> &Registry {
        self.0.ports()
    }
    fn extensions(&self) -> &alondra_engine_ports::extensions::Extensions {
        self.0.extensions()
    }
    fn home(&self) -> &Path {
        self.0.home()
    }
    fn state(&self) -> Arc<DomainState> {
        self.0.state()
    }
    fn read(&self) -> Arc<ReadSnapshot> {
        self.0.read()
    }
    fn live_read(&self) -> ReadTransaction<'_> {
        self.0.live_read()
    }
    fn mark_read(&self) -> ReadTransaction<'_> {
        self.0.mark_read()
    }
    fn own_read(&self) -> ReadTransaction<'_> {
        self.0.own_read()
    }
    fn store(&self) -> &RuntimeMutex<Box<dyn Journal>> {
        self.0.store()
    }
    fn subscribe(&self) -> watch::Receiver<Revision> {
        self.0.subscribe()
    }
    fn subscribe_snapshots(&self) -> watch::Receiver<u64> {
        self.0.subscribe_snapshots()
    }
    fn subscribe_schedules(&self) -> watch::Receiver<Revision> {
        self.0.subscribe_schedules()
    }
    fn wake_subscribers(&self) {
        self.0.wake_subscribers();
    }
    fn execute_as_system(&self, envelope: CommandEnvelope) -> Result<CommandOutcome, StoreError> {
        self.0.execute_as_system(envelope)
    }
    fn execute_authorized(&self, actor: &Actor, envelope: &CommandEnvelope, transport: Option<TransportIdentity<'_>>, launch: Option<&RequestLaunch>, authorize: &mut dyn FnMut() -> Result<(), StoreError>) -> Result<CommandOutcome, StoreError> {
        self.0.execute_authorized(actor, envelope, transport, launch, authorize)
    }
    fn own_with(&self, scope: AuthorityScope, stage: &mut dyn FnMut(&mut dyn OwnerJournal) -> Result<(), StoreError>) -> Result<Vec<StagedOutcome>, StoreError> {
        self.0.own_with(scope, stage)
    }
    fn own_projected_with(&self, scope: AuthorityScope, stage: &mut dyn FnMut(&mut dyn OwnerJournal) -> Result<(), StoreError>, project: &mut dyn FnMut(&mut dyn Journal) -> Result<(), anyhow::Error>) -> Result<Vec<StagedOutcome>, StoreError> {
        self.0.own_projected_with(scope, stage, project)
    }
    fn take_seals(&self, task: &TaskId, node: &AgentId) -> Committed {
        self.0.take_seals(task, node)
    }
    fn wait_for_seals(&self, task: &TaskId, node: &AgentId, timeout: Duration, stopped: &dyn Fn() -> bool) -> Committed {
        self.0.wait_for_seals(task, node, timeout, stopped)
    }
    fn pause_for_seals(&self, timeout: Duration, stopped: &dyn Fn() -> bool) {
        self.0.pause_for_seals(timeout, stopped);
    }
    fn forget_sealed_observations(&self, task: &TaskId) {
        self.0.forget_sealed_observations(task);
    }
    fn system_command(&self, envelope: CommandEnvelope) -> Result<CommandOutcome, DomainError> {
        self.0.system_command(envelope)
    }
    fn wake_seals(&self) {
        self.0.wake_seals();
    }
    fn ring_on_seals(&self, task: &TaskId, node: &AgentId, bell: &std::sync::Arc<alondra_core::clock::Bell>) {
        self.0.ring_on_seals(task, node, bell);
    }
    fn launch_plan(&self, task: &TaskId) -> Option<LaunchPlan> {
        self.0.launch_plan(task)
    }
    fn bind_agent(&self, session_id: &str) -> Result<Capability, StoreError> {
        self.0.bind_agent(session_id)
    }
    fn revoke_agent(&self, session: &str) -> Result<(), StoreError> {
        self.0.revoke_agent(session)
    }
    fn admit_change(&self, bearer: &str, what: &str) -> Result<Principal, StoreError> {
        self.0.admit_change(bearer, what)
    }
    fn resolve_bearer(&self, bearer: &str) -> Result<Principal, StoreError> {
        self.0.resolve_bearer(bearer)
    }
    fn agent_capability(&self, session: &str) -> Option<[u8; 32]> {
        self.0.agent_capability(session)
    }
    fn revoke_capability(&self, digest: &[u8; 32]) -> Result<(), StoreError> {
        self.0.revoke_capability(digest)
    }
    fn transport_receipt(&self, identity: TransportIdentity<'_>, authorize: &mut dyn FnMut() -> Result<(), StoreError>) -> Result<Option<CommandOutcome>, StoreError> {
        self.0.transport_receipt(identity, authorize)
    }
    fn before_acknowledge(&self) {
        self.0.before_acknowledge();
    }
    fn read_current_task_context(&self, bearer: &str, task: &TaskId, after: Option<&ContextRef>, limit: usize) -> Result<ContextPage, DomainError> {
        self.0.read_current_task_context(bearer, task, after, limit)
    }
    fn work(&self, lane: alondra_engine_ports::domain_api::Lane) -> &alondra_foundation::blocking_work::BlockingWork {
        self.0.work(lane)
    }
    fn request_plan_mode(&self, bearer: &str, task: &TaskId, operation: &str) -> Result<CommandOutcome, StoreError> {
        self.0.request_plan_mode(bearer, task, operation)
    }
    fn read_batch_outcomes(&self, bearer: &str, run: Option<&str>, list_runs: bool, after: &str, limit: usize) -> Result<serde_json::Value, DomainError> {
        self.0.read_batch_outcomes(bearer, run, list_runs, after, limit)
    }
    fn metrics_inputs(&self, now: alondra_core::Millis) -> anyhow::Result<alondra_core::metrics::report::MetricsInputs> {
        self.0.metrics_inputs(now)
    }
    fn metrics_shown(&self, now: alondra_core::Millis) -> anyhow::Result<alondra_core::metrics::report::MetricsInputs> {
        self.0.metrics_shown(now)
    }
    fn fix_estimates(&self) -> anyhow::Result<usize> {
        self.0.fix_estimates()
    }
    fn execute_bearer_answered(
        &self,
        bearer: &str,
        envelope: &CommandEnvelope,
        check: Box<dyn FnOnce(&DomainState) -> Result<(), DomainError> + '_>,
    ) -> Result<(CommandOutcome, bool), StoreError> {
        self.0.execute_bearer_answered(bearer, envelope, check)
    }
    fn stored_reads(&self) -> Arc<alondra_engine_ports::stored_files::StoredReads> {
        self.0.stored_reads()
    }
    fn publish_batch_report(&self, run: &str, cursor: u64, evidence: &[u8], report: &alondra_engine_ports::journal::batch::BatchReport) -> Result<(), StoreError> {
        self.0.publish_batch_report(run, cursor, evidence, report)
    }
    fn bind_orchestrator(&self, execution_id: &str) -> Result<Capability, StoreError> {
        self.0.bind_orchestrator(execution_id)
    }
    fn bind_orchestrator_session(&self, session: &str) -> Result<(), StoreError> {
        self.0.bind_orchestrator_session(session)
    }
    fn end_execution(&self, execution: &str) -> Vec<String> {
        self.0.end_execution(execution)
    }
    fn announce_request_tasks(&self) -> anyhow::Result<()> {
        self.0.announce_request_tasks()
    }
    fn orchestrator_rests(&self) -> &std::sync::atomic::AtomicU64 {
        self.0.orchestrator_rests()
    }
    fn note_orchestrator_progress(&self) {
        self.0.note_orchestrator_progress()
    }
    fn orchestrator_progress(&self) -> u64 {
        self.0.orchestrator_progress()
    }
    fn execute_tool_operation(self: Arc<Self>, bearer: String, identity: Option<String>, kind: &'static str, request: serde_json::Value, work: alondra_engine_ports::domain_api::ToolWork) -> alondra_engine_ports::domain_api::ToolWork {
        self.0.clone().execute_tool_operation(bearer, identity, kind, request, work)
    }
    fn drain_batch_operations<'a>(&'a self, run: &'a str) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), StoreError>> + Send + 'a>> {
        self.0.drain_batch_operations(run)
    }
}
