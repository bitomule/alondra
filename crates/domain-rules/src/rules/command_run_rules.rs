//! The commands a node hands Alondra with `run_command`: the limits a call keeps, and the one
//! notice that tells the node how all of them ended.
use super::*;
use alondra_domain_model::command_runs::{self, CommandEnd, CommandRun, CommandStart, CommandToRun, RunCommand};

/// How many runs whose end the node already heard a task keeps, for a call sent again.
const TOLD_RUNS_KEPT: usize = 16;

pub(crate) fn run_commands(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, run: &str, commands: &[CommandToRun]) -> Result<()> {
    let task = domain.assigned(actor, task_id)?;
    domain.not_ending(task_id)?;
    id(run)?;
    if task.command_runs.iter().any(|kept| kept.id == run) {
        return Ok(());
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
            arguments: command.arguments.clone(),
            time_limit_minutes: command.minutes(),
            started: None,
            end: None,
        }).collect(),
        told: false,
    });
    Ok(())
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
