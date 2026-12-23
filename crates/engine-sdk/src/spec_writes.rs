// implements: spec-writes
//! Alondra writes the spec files the user approved into a task's worktree, and only while no agent
//! of the task works: it has no execution, or its execution rests with no turn, no work of its
//! own, no decision it waits on and no input handed to it. Inputs queued for it wait meanwhile, so
//! its next turn starts with the files and the message to commit them. The write and its record
//! are one owner transaction, so nothing reaches the execution in between. A change of role waits
//! for them, so a new implementer always starts from the approved files. A write that fails lets
//! the inputs through: a task never stays stopped waiting for Alondra. A worktree released while the
//! user decided comes back first: the message that the files are written is the only thing that
//! wakes the task.
use crate::domain_store::{Attached, StoreError};
use crate::engine::EngineOf as _;
use alondra_domain::ActivityView;
use alondra_domain_model::*;
use alondra_engine_ports::Runtime;
use alondra_engine_ports::kept_images::HomeImages;
use alondra_engine_ports::spec_worktrees::FileBytes;
use alondra_domain_model::specs::{self, KeptImages, SpecContent};
use alondra_foundation::log;
use alondra_store::AuthorityScope;
use std::collections::BTreeSet;
use std::path::PathBuf;
use crate::locks::Poisonable as _;
use std::sync::{LazyLock, Mutex};

/// The tasks, by Alondra's home, whose last write of approved specs failed: their inputs go
/// through until a write succeeds.
static FAILED: LazyLock<Mutex<BTreeSet<(PathBuf, TaskId)>>> = LazyLock::new(Mutex::default);

fn failed(domain: &dyn Runtime, task: &TaskId) -> bool {
    FAILED.lock_or_recover("the failed spec writes").contains(&(domain.home().to_path_buf(), task.clone()))
}

/// Whether no agent of `task` works now nor is about to: the inputs a change of role owes are the
/// next execution's, never the resting one's, and an input not handed to the agent yet waits.
fn resting(state: &DomainState, task: &Task, handed: bool) -> bool {
    let Ok(lifecycle) = state.lifecycle_of(&task.id) else { return false };
    if lifecycle.execution().is_none() {
        return true;
    }
    lifecycle.turn().is_none()
        && !matches!(lifecycle.activity(), ActivityView::Working | ActivityView::OwnWork)
        && lifecycle.cards().iter().all(|(card, _)| lifecycle.card_callback(card).is_none())
        && (task.stages.handover.is_some() || !handed)
}

/// Whether the inputs of `task` wait for Alondra to write the approved specs it owes the task's
/// worktree: its agent rests between turns, so the write comes first.
pub(crate) fn holds_inputs(domain: &dyn Runtime, task_id: &TaskId) -> bool {
    let Some(port) = domain.ports().spec_worktrees() else { return false };
    let state = domain.state();
    let Some(task) = state.tasks.get(task_id).filter(|task| !task.over() && task.stages.handover.is_none() && !task.specs.due().is_empty()) else { return false };
    let Ok(lifecycle) = state.lifecycle_of(task_id) else { return false };
    lifecycle.execution().is_some() && resting(&state, task, false) && !failed(domain, task_id) && port.own(&state, task_id).is_some()
}

/// The bytes of each file Alondra owes: a mockup's come from the copy it keeps.
fn bytes_of(due: &specs::SpecFiles, images: &dyn KeptImages) -> Result<FileBytes, String> {
    due.iter().map(|(path, content)| {
        let bytes = match content {
            None => None,
            Some(SpecContent::Text(text)) => Some(text.clone().into_bytes()),
            Some(SpecContent::Mockup(image)) => Some(images.read(image).ok_or_else(|| format!("the copy of the mockup {path} is gone from Alondra's files"))?),
        };
        Ok((path.clone(), bytes))
    }).collect()
}

fn envelope(state: &DomainState, id: &str, command: Command) -> CommandEnvelope {
    CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: id.into(), expected_revision: 0, command }
}

/// What the daemon's log says of a write of approved specs that failed.
fn failure_line(task_id: &TaskId, error: &StoreError) -> String {
    let reason = match error {
        StoreError::Domain(error) => error.message.clone(),
        error => format!("{error:?}"),
    };
    format!("the approved specs of {task_id} could not be written: {reason}")
}

/// Makes again the worktree of each resting task that is owed approved specs and whose folder was
/// released while it waited, and writes what each resting task is owed. True when it wrote anything.
pub async fn write_owed(domain: &dyn Runtime) -> bool {
    restore_folders(domain).await;
    write_due(domain)
}

async fn restore_folders(domain: &dyn Runtime) {
    let Some(port) = domain.ports().spec_worktrees() else { return };
    let state = domain.state();
    let released: Vec<TaskId> = state.tasks.values()
        .filter(|task| !task.over() && !task.specs.due().is_empty() && resting(&state, task, false))
        .filter(|task| task.worktrees.values().any(|worktree| worktree.end == Some(WorktreeEnd::ReleasedWhileIdle)) && port.own(&state, &task.id).is_none())
        .map(|task| task.id.clone()).collect();
    drop(state);
    for task in released {
        if let Err(error) = domain.engine().restore_idle_worktrees(&task).await
            && FAILED.lock_or_recover("the failed spec writes").insert((domain.home().to_path_buf(), task.clone())) {
            log!("the worktree of {task} could not be made again to write its approved specs: {error:#}");
        }
    }
}

/// Writes what each resting task is owed and records it. True when it wrote anything.
fn write_due(domain: &dyn Runtime) -> bool {
    let Some(port) = domain.ports().spec_worktrees() else { return false };
    let owed: Vec<TaskId> = domain.state().tasks.values().filter(|task| !task.over() && !task.specs.due().is_empty()).map(|task| task.id.clone()).collect();
    let mut wrote = false;
    for task_id in owed {
        let Ok(scope) = AuthorityScope::new(domain.state().data_epoch.clone()) else { return wrote };
        let written = domain.own(scope, |owner| {
            let state = owner.domain_state().clone();
            let handed = state.lifecycle_of(&task_id).is_ok_and(|lifecycle| lifecycle.execution().is_some() && !lifecycle.pending_inputs().is_empty())
                && !owner.source_inputs_unoffered(&task_id)?;
            let Some(task) = state.tasks.get(&task_id).filter(|task| resting(&state, task, handed)) else { return Ok(None) };
            let due = task.specs.due();
            let Some(root) = port.own(&state, &task_id).filter(|_| !due.is_empty()) else { return Ok(None) };
            let unwritten = |error: String| StoreError::Domain(DomainError::new("specs_unwritten", error));
            let bytes = bytes_of(&due, &HomeImages::new(domain.home())).map_err(unwritten)?;
            let written = port.write(&root, &bytes).map_err(unwritten)?;
            let id = format!("specs-written-{}-{}", task_id, state.revision);
            owner.stage_command(&Actor::System, &envelope(&state, &id, Command::RecordSpecsWritten { task_id: task_id.clone(), written }), Attached::None)?;
            Ok(Some(due.into_keys().collect::<Vec<_>>()))
        });
        let key = (domain.home().to_path_buf(), task_id.clone());
        match written {
            Ok((Some(paths), _)) => {
                log!("{task_id} has its approved specs in its worktree: {}", paths.join(", "));
                FAILED.lock_or_recover("the failed spec writes").remove(&key);
                wrote = true;
            }
            Ok((None, _)) => {}
            Err(error) => {
                log!("{}", failure_line(&task_id, &error));
                FAILED.lock_or_recover("the failed spec writes").insert(key);
            }
        }
    }
    wrote
}

/// Records, for each task whose plan waits for the user or that has specs, whether the settings of
/// its worktree can be read: a plan is not approved, nor a delivery taken, while they cannot.
pub fn note_settings(domain: &dyn Runtime) {
    let Some(port) = domain.ports().spec_worktrees() else { return };
    let state = domain.state();
    for task in state.tasks.values().filter(|task| !task.over()) {
        let concerned = state.open_plan_card(&task.id).is_some() || task.specs.draft.is_some() || task.specs.approved.is_some();
        let Some(root) = port.own(&state, &task.id).filter(|_| concerned) else { continue };
        let problem = match port.settings(&root) {
            Ok(bytes) => specs::settings_problem(bytes.as_deref()),
            Err(error) => Some(SpecProblem::new("unreadable_file", specs::SETTINGS_PATH, 0, error)),
        };
        if problem == task.specs.settings {
            continue;
        }
        let id = format!("spec-settings-{}-{}", task.id, state.revision);
        if let Err(error) = domain.execute_as_system(envelope(&state, &id, Command::RecordSpecSettings { task_id: task.id.clone(), problem })) {
            log!("what the settings of {} say could not be recorded: {error:?}", task.id);
        }
    }
}

#[cfg(test)]
#[cfg(feature = "whole-engine")]
#[path = "spec_writes_tests.rs"]
mod tests;
