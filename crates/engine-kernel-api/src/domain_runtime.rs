//! What the engine's pieces ask of any runtime beyond `Runtime`: the journal's records, the
//! observers of its commits and the seals of what it committed.
use crate::locks::Poisonable as _;
use alondra_engine_ports::worktrees::Unregistrable;
use alondra_domain_model::*;
use alondra_engine_ports::journal::StoreError;
use anyhow::Result;
use std::path::Path;

pub use alondra_daemon_engine_model::retention::Retained;
pub use alondra_engine_ports::extensions::{Extension, Slot};

pub mod observers;
pub mod seals;

pub use observers::{Carried, CommitObserver};

/// Where a node's files may be read from besides Alondra's folder: the worktrees of the tasks.
pub fn worktree_roots(state: &DomainState) -> Vec<std::path::PathBuf> {
    state.tasks.values().flat_map(|task| task.worktrees.keys()).map(std::path::PathBuf::from).collect()
}

/// What the engine records through any runtime's journal, and the system commands it carries out
/// against the state it reads now.
pub trait RuntimeRecords {
    /// The worktree the task's node works in, kept for its next launch and recorded as the
    /// task's own, which it ends only once that worktree is gone.
    fn set_task_worktree(&self, task: &TaskId, dir: &str) -> Result<()>;
    /// Carries out `command` as the system, against the state it reads now.
    fn execute_system_command(&self, command: Command) -> Result<(), StoreError>;
    fn record_spend(&self, spent: &crate::domain_store::metrics_fold::Spent<'_>) -> Result<()>;
    fn prs_without_size(&self, now: alondra_core::Millis, limit: usize) -> Result<Vec<(String, String)>>;
    fn record_pr_lines(&self, task_id: &str, lines: i64) -> Result<()>;
    fn registrable_worktree(&self, path: &Path) -> std::result::Result<(), Unregistrable>;
    fn task_worktree(&self, task: &TaskId) -> Result<Option<String>>;
    fn schedule_request_tools(&self, request_id: &RequestId) -> Result<Option<Vec<String>>>;
    fn inherited_worktree(&self, agent: &str) -> Result<Option<String>>;
    fn set_inherited_worktree(&self, agent: &str, dir: &str, from_agent: &str) -> Result<()>;
    fn forget_inherited_worktree(&self, agent: &str) -> Result<()>;
    fn record_model_decision(&self, decision: &crate::domain_store::model_metrics::Decision) -> Result<()>;
    /// What the user chose when asking for the Request, if it was asked for with choices.
    fn request_launch(&self, request_id: &RequestId) -> Result<Option<crate::domain_store::RequestLaunch>>;
    /// The plan `task` starts with, or why the journal could not say.
    fn stored_launch_plan(&self, task: &TaskId) -> Result<Option<LaunchPlan>>;
    fn was_schedule_launch_failed(&self, request_id: &RequestId) -> Result<bool>;
    fn record_session_start(&self, started: &alondra_engine_ports::journal::metrics::SessionStarted<'_>) -> Result<()>;
    /// Gives every card whose attachments still sit in a worktree its own copy of them. A file
    /// that is gone or no longer matches its digest stays as it was; the names come back.
    fn keep_attachments(&self) -> Result<(usize, Vec<String>)>;
    /// The operations of a run whose result nobody knows, as `kind:state(code)`, for the log.
    fn unconfirmed_operations(&self, run: &str) -> Vec<String>;
    /// Whether every effect `admitted` asked of the run is confirmed.
    fn confirmed_batch_effects(&self, run: &str, admitted: &[String]) -> std::result::Result<bool, StoreError>;
}

impl<R: alondra_engine_ports::Runtime + ?Sized> RuntimeRecords for R {
    fn set_task_worktree(&self, task: &TaskId, dir: &str) -> Result<()> {
        self.store().lock_or_exit("the domain store").set_task_worktree(task, dir, alondra_core::now_millis())?;
        let command = Command::RecordTaskWorktree { task_id: task.clone(), path: dir.to_owned(), origin: WorktreeOrigin::Task, branch: None };
        self.execute_system_command(command).map_err(|error| anyhow::anyhow!("{error}"))
    }

    fn execute_system_command(&self, command: Command) -> Result<(), StoreError> {
        let state = alondra_engine_ports::Runtime::state(self);
        let envelope = CommandEnvelope {
            protocol_version: PROTOCOL_VERSION,
            data_epoch: state.data_epoch.clone(),
            command_id: format!("github-{}", alondra_foundation::random_hex(16)).into(),
            expected_revision: state.revision,
            command,
        };
        self.execute_as_system(envelope).map(drop)
    }

    fn record_spend(&self, spent: &crate::domain_store::metrics_fold::Spent<'_>) -> Result<()> {
        self.store().lock_or_exit("the domain store").record_spend(spent)
    }

    fn prs_without_size(&self, now: alondra_core::Millis, limit: usize) -> Result<Vec<(String, String)>> {
        self.store().lock_or_exit("the domain store").prs_without_size(now, limit)
    }

    fn record_pr_lines(&self, task_id: &str, lines: i64) -> Result<()> {
        self.store().lock_or_exit("the domain store").record_pr_lines(task_id, lines)
    }

    fn registrable_worktree(&self, path: &Path) -> std::result::Result<(), Unregistrable> {
        let rules = self.store().lock_or_exit("the domain store").protected().clone();
        rules.registrable(path)
    }

    fn task_worktree(&self, task: &TaskId) -> Result<Option<String>> {
        self.store().lock_or_exit("the domain store").task_worktree(task)
    }

    fn schedule_request_tools(&self, request_id: &RequestId) -> Result<Option<Vec<String>>> {
        self.store().lock_or_exit("the domain store").schedule_request_tools(request_id)
    }

    fn inherited_worktree(&self, agent: &str) -> Result<Option<String>> {
        self.store().lock_or_exit("the domain store").inherited_worktree(agent)
    }

    fn set_inherited_worktree(&self, agent: &str, dir: &str, from_agent: &str) -> Result<()> {
        self.store().lock_or_exit("the domain store").set_inherited_worktree(agent, dir, from_agent, alondra_core::now_millis())
    }

    fn forget_inherited_worktree(&self, agent: &str) -> Result<()> {
        self.store().lock_or_exit("the domain store").forget_inherited_worktree(agent)
    }

    fn record_model_decision(&self, decision: &crate::domain_store::model_metrics::Decision) -> Result<()> {
        self.store().lock_or_exit("the domain store").record_model_decision(decision)
    }

    fn request_launch(&self, request_id: &RequestId) -> Result<Option<crate::domain_store::RequestLaunch>> {
        self.store().lock_or_exit("the domain store").request_launch(request_id)
    }

    fn stored_launch_plan(&self, task: &TaskId) -> Result<Option<LaunchPlan>> {
        self.store().lock_or_exit("the domain store").launch_plan(task)
    }

    fn was_schedule_launch_failed(&self, request_id: &RequestId) -> Result<bool> {
        self.store().lock_or_exit("the domain store").was_schedule_launch_failed(request_id)
    }

    fn record_session_start(&self, started: &alondra_engine_ports::journal::metrics::SessionStarted<'_>) -> Result<()> {
        self.store().lock_or_exit("the domain store").record_session_start(started)
    }

    fn keep_attachments(&self) -> Result<(usize, Vec<String>)> {
        let mut store = self.store().lock_or_exit("the domain store");
        let roots = worktree_roots(&*store.load()?);
        let (mut kept, mut lost) = (0, vec![]);
        for (interaction, id, name, digest, reference) in store.attachments_kept_elsewhere()? {
            match crate::domain_content::keep_attachment(self.home(), &reference, &digest, &roots) {
                Ok(copy) => {
                    store.keep_attachment_at(&interaction, &id, &copy)?;
                    kept += 1;
                }
                Err(_) => lost.push(format!("{interaction}: {name}")),
            }
        }
        Ok((kept, lost))
    }

    fn unconfirmed_operations(&self, run: &str) -> Vec<String> {
        let operations = self.store().lock_or_exit("the domain store").tool_operations(run).unwrap_or_default();
        operations.iter().filter(|row| crate::domain_store::batch_effects::is_unconfirmed(row)).map(|row| {
            let code = row.4.as_deref().and_then(|error| serde_json::from_str::<DomainError>(error).ok()).map_or(String::new(), |error| format!("({})", error.code));
            format!("{}:{}{code}",row.1,row.2)
        }).collect()
    }

    fn confirmed_batch_effects(&self, run: &str, admitted: &[String]) -> std::result::Result<bool,StoreError> {
        let store = self.store().lock_or_exit("the domain store");
        let operations = store.tool_operations(run)?;
        if operations.iter().any(crate::domain_store::batch_effects::is_unconfirmed) { return Ok(false); }
        let mut confirmed = std::collections::BTreeMap::<String,usize>::new();
        for effect in store.batch_effects(run)? { if effect.changed { *confirmed.entry(effect.kind).or_default() += 1; } }
        for (_,kind,_,_,_) in operations { *confirmed.entry(kind).or_default() += 1; }
        let mut required = std::collections::BTreeMap::<&str,usize>::new();
        for kind in admitted { *required.entry(kind.as_str()).or_default() += 1; }
        Ok(required.into_iter().all(|(kind,count)| confirmed.get(kind).copied().unwrap_or(0) >= count))
    }
}
