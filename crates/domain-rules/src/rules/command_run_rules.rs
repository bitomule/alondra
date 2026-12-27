//! The commands a node hands Alondra with `run_command`: the limits a call keeps, and the one
//! notice that tells the node how all of them ended.
use super::*;
use super::stage_rules::role_allows;
use alondra_domain_model::RoleTool;
use alondra_domain_model::command_runs::{self, CommandEnd, CommandRun, CommandStart, CommandToRun, RunCommand};

/// How many runs whose end the node already heard a task keeps, for a call sent again.
const TOLD_RUNS_KEPT: usize = 16;

pub(crate) fn run_commands(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, run: &str, commands: &[CommandToRun]) -> Result<()> {
    start(domain, actor, task_id, run, commands, None)
}

/// How long a run of the suites may take: it waits for the build queue.
const SPEC_RUN_MINUTES: u32 = 240;

pub(crate) fn run_specs(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, run: &str, component: Option<&str>, worktree: Option<&str>) -> Result<()> {
    domain.assigned(actor, task_id)?;
    role_allows(domain, actor, task_id, RoleTool::SpecRun)?;
    let folder = match worktree {
        Some(named) => Some(domain.task(task_id)?.held_worktree(named).map_or_else(|| refuse("unknown_worktree", "worktree", &format!(
            "{named} is not a worktree of this task: leave worktree out for the task's own, or name one registered for it with register_pr. Nothing was started")), Ok)?),
        None => None,
    };
    if component.is_some_and(|component| component.starts_with('-') || component.trim().is_empty()) {
        return refuse("invalid_input", "component", "component is the id of a component of the specs");
    }
    let arguments = ["alondra", "spec", "run"].into_iter().chain(component).map(str::to_owned).collect();
    start(domain, actor, task_id, run, &[CommandToRun { arguments, time_limit_minutes: Some(SPEC_RUN_MINUTES) }], folder.as_deref())
}

fn start(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, run: &str, commands: &[CommandToRun], folder: Option<&str>) -> Result<()> {
    let task = domain.assigned(actor, task_id)?;
    domain.not_ending(task_id)?;
    id(run)?;
    if let Some(kept) = task.command_runs.iter().find(|kept| kept.id == run) {
        return reused_run(kept, commands, folder);
    }
    let running = task.command_runs.iter().map(CommandRun::running).sum();
    if let Some((field, fix)) = command_runs::refusal(commands, running) {
        return refuse("invalid_input", field, fix);
    }
    let task = domain.tasks.get_mut(task_id).expect("assigned found it");
    let told = task.command_runs.iter().filter(|kept| kept.told).count();
    let mut dropped = told.saturating_sub(TOLD_RUNS_KEPT - 1);
    task.command_runs.retain(|kept| {
        let drop = kept.told && dropped > 0;
        dropped -= usize::from(drop);
        !drop
    });
    task.command_runs.push(CommandRun {
        id: run.into(),
        commands: commands.iter().map(|command| RunCommand {
            folder: folder.map(str::to_owned),
            arguments: command.arguments.clone(),
            time_limit_minutes: command.minutes(),
            started: None,
            end: None,
        }).collect(),
        told: false,
    });
    Ok(())
}

/// A call sent again with an id the task already used: the same commands still waiting for their
/// end are a retry of the call in flight; anything else starts nothing, and says so.
fn reused_run(kept: &CommandRun, commands: &[CommandToRun], folder: Option<&str>) -> Result<()> {
    let same = kept.commands.len() == commands.len()
        && kept.commands.iter().zip(commands).all(|(old, new)| old.arguments == new.arguments && old.folder.as_deref() == folder && old.time_limit_minutes == new.minutes());
    if same && !kept.told {
        return Ok(());
    }
    let run = &kept.id;
    let message = if same {
        format!("call {run} already ran these commands and its node was told how they ended; nothing was started and no one will wake you. \
            {} Send the commands again under a new interaction_id to run them again.", command_runs::outcome_message([kept]))
    } else {
        format!("call {run} was already used by this task for other commands; nothing was started and no one will wake you. \
            Send these commands under a new interaction_id.")
    };
    refuse("interaction_id_reused", "interaction_id", &message)
}

pub(crate) fn record_started(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, run: &str, index: usize, boot: &str, at_ms: i64) -> Result<()> {
    system(actor)?;
    id(boot)?;
    let command = command_mut(domain, task_id, run, index)?;
    if command.started.is_none() && command.end.is_none() {
        command.started = Some(CommandStart { boot: boot.into(), at_ms });
    }
    Ok(())
}

/// Records how a command ended. Once none of the task's commands runs, its node is told how every
/// one it has not heard of ended, in one message; the node of a task that ends hears nothing.
pub(crate) fn record_ended(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, run: &str, index: usize, end: &CommandEnd,
    effects: &mut Vec<DomainEffect>) -> Result<()> {
    system(actor)?;
    let command = command_mut(domain, task_id, run, index)?;
    if command.end.is_some() {
        return Ok(());
    }
    command.end = Some(end.clone());
    let task = domain.task(task_id)?;
    if task.state.terminal() || task.ending.is_some() || task.command_runs.iter().any(|kept| kept.running() > 0) {
        return Ok(());
    }
    let untold: Vec<&CommandRun> = task.command_runs.iter().filter(|kept| !kept.told).collect();
    if untold.is_empty() {
        return Ok(());
    }
    notify(domain, task_id, None, &command_runs::outcome_message(untold), effects)?;
    for kept in &mut domain.tasks.get_mut(task_id).expect("found above").command_runs {
        kept.told = true;
    }
    Ok(())
}

fn command_mut<'a>(domain: &'a mut DomainState, task_id: &TaskId, run: &str, index: usize) -> Result<&'a mut RunCommand> {
    domain.task(task_id)?;
    domain.tasks.get_mut(task_id).expect("found above").command_runs.iter_mut()
        .find(|kept| kept.id == run)
        .and_then(|kept| kept.commands.get_mut(index))
        .map_or_else(|| refuse("not_found", "run", &format!("task {task_id} has no command {index} in run {run}")), Ok)
}
