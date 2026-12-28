// implements: validation-verdicts/person-judgment
//! Alondra writes the judgments the user gave to Probata's ledger: when the answer arrives, and,
//! for those that did not get there, when the task's node next asks for validation or delivers.
use crate::locks::Poisonable as _;
use alondra_domain_model::{Command, CommandEnvelope, InteractionId, TaskId};
use alondra_engine_ports::spec_worktrees::PersonJudgment;
use alondra_engine_ports::Runtime;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

/// One write at a time: two would share the same ledger.
static WRITING: Mutex<()> = Mutex::new(());

fn owed(domain: &dyn Runtime) -> Vec<(TaskId, InteractionId)> {
    domain.state().tasks.values()
        .flat_map(|task| task.validation.owed_judgments().map(|asked| (task.id.clone(), asked.card.clone())))
        .collect()
}

/// Writes the judgments `task` is owed that `wanted` keeps. With `tell`, the node hears why one of
/// them did not reach the ledger.
pub(crate) fn write(domain: &dyn Runtime, task: &TaskId, tell: bool, wanted: impl Fn(&InteractionId) -> bool) {
    let _writing = WRITING.lock_or_recover("the ledger writer");
    let Some(port) = domain.ports().spec_worktrees() else { return };
    let state = domain.state();
    let Some(found) = state.tasks.get(task) else { return };
    for asked in found.validation.owed_judgments().filter(|asked| wanted(&asked.card)) {
        let Some(owed) = &asked.owed else { continue };
        let Some(root) = crate::validation_checks::judged_root(&*port, &state, found, asked) else { return };
        let judgment = PersonJudgment { subject: asked.subject.clone(), inputs: asked.inputs.clone(), met: owed.met, reasoning: owed.reasoning.clone() };
        match port.probata_judge_person(&root, &judgment) {
            Ok(()) => record(domain, task, &asked.card, None),
            Err(why) => {
                log!("{}: the judgment of {} did not reach the ledger: {why}", task.0, asked.subject);
                if tell {
                    record(domain, task, &asked.card, Some(why));
                }
            }
        }
    }
}

fn record(domain: &dyn Runtime, task: &TaskId, card: &InteractionId, unwritten: Option<String>) {
    let state = domain.state();
    let envelope = CommandEnvelope {
        protocol_version: alondra_domain_model::PROTOCOL_VERSION,
        data_epoch: state.data_epoch.clone(),
        command_id: format!("judgment-ledger-{}-{}", card.0, state.revision).into(),
        expected_revision: state.revision,
        command: Command::RecordJudgmentLedger { task_id: task.clone(), card: card.clone(), unwritten },
    };
    if let Err(error) = domain.execute_as_system(envelope) {
        log!("{}: what happened to the judgment of card {} could not be kept: {error}", task.0, card.0);
    }
}

/// Writes each judgment as the user's answer arrives. Those already owed when Alondra starts wait
/// for their node to ask again.
pub async fn write_answered(domain: Arc<dyn Runtime>) {
    let mut changed = domain.subscribe();
    let mut tried: BTreeSet<(TaskId, InteractionId)> = owed(&*domain).into_iter().collect();
    loop {
        let fresh: Vec<_> = owed(&*domain).into_iter().filter(|one| !tried.contains(one)).collect();
        if !fresh.is_empty() {
            tried.extend(fresh.iter().cloned());
            let writing = domain.clone();
            let pass = alondra_core::clock::spawn_blocking_unwatched(move || {
                for (task, card) in fresh {
                    write(&*writing, &task, true, |owed| *owed == card);
                }
            });
            if let Err(error) = pass.await {
                log!("writing the user's judgments to the ledger stopped: {error}");
            }
        }
        if changed.changed().await.is_err() {
            return;
        }
    }
}
