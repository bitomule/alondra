// implements: delivery-card/agent-actions
//! The buttons a delivering agent offers and what became of each press. Alondra never does what a
//! button says and never reads its words: it asks the agent and keeps one closed state per press.
use crate::checks::{fail, user};
use crate::{Actor, DomainEffect, DomainError, DomainState, InteractionId, InteractionPayload, LifecycleRecord, Lifecycles, Scope, TaskId};
use alondra_core::text::{t, tf, Lang};
use alondra_domain::ActivityView;
use serde::{Deserialize, Serialize};

pub const ACTIONS_MAX: usize = 3;
pub const ID_MAX: usize = 40;
pub const LABEL_MAX: usize = 40;
pub const DOES_MAX: usize = 200;
pub const TEXT_MAX: usize = 300;
/// The outbox message of a notice about an ended press: this and the run's id.
pub const NOTICE_PREFIX: &str = "action-ended:";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentAction {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub does: String,
    /// Required of every agent; absent only in a call that will be refused.
    #[serde(default)]
    pub reaches_others: Option<bool>,
}

impl AgentAction {
    pub fn reaches_others(&self) -> bool {
        self.reaches_others == Some(true)
    }
}

/// The buttons a delivery offers, with the commit it delivers, which Alondra reads.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveryActions {
    pub list: Vec<AgentAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionRunState {
    Requested,
    Running,
    Done,
    Failed,
    Withdrawn,
}

impl ActionRunState {
    pub fn open(self) -> bool {
        matches!(self, Self::Requested | Self::Running)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionOutcome {
    Done,
    Failed,
    NeedsChange,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionRun {
    pub id: String,
    pub delivery: InteractionId,
    pub action: String,
    pub label: String,
    pub state: ActionRunState,
    /// What its agent said when it ended. A failure without it is an agent that never said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The input that carries the press to the agent.
    pub input: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reminded: bool,
    /// How much of the task's journal was read for this run: a turn that ends after it is news.
    #[serde(default)]
    pub seen: usize,
}

/// Where a list leaves its limits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionsProblem {
    pub field: String,
    pub message: String,
}

pub fn check(list: &[AgentAction]) -> std::result::Result<(), ActionsProblem> {
    let problem = |field: String, message: String| Err(ActionsProblem { field, message });
    if list.len() > ACTIONS_MAX {
        return problem("actions".into(), format!("A delivery offers at most {ACTIONS_MAX} buttons"));
    }
    let mut ids = std::collections::BTreeSet::new();
    for (index, action) in list.iter().enumerate() {
        let id = action.id.as_str();
        if id.is_empty() || id.len() > ID_MAX || !id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) {
            return problem(format!("actions[{index}].id"), format!("The id has from 1 to {ID_MAX} letters, digits, - or _"));
        }
        if !ids.insert(id) {
            return problem(format!("actions[{index}].id"), "Each button has its own id".into());
        }
        let label = action.label.trim();
        if label.is_empty() || label.chars().count() > LABEL_MAX || label.contains(['\n', '\r']) {
            return problem(format!("actions[{index}].label"), format!("The label is one line of 1 to {LABEL_MAX} characters"));
        }
        let does = action.does.trim();
        if does.is_empty() || does.chars().count() > DOES_MAX || does.contains(['\n', '\r']) {
            return problem(format!("actions[{index}].does"), format!("What it does is one line of 1 to {DOES_MAX} characters"));
        }
        if action.reaches_others.is_none() {
            return problem(format!("actions[{index}].reaches_others"), "Say whether the button reaches other people: publishing, deploying or a TestFlight beta do".into());
        }
    }
    Ok(())
}

pub fn title(lang: Lang) -> &'static str {
    t!(lang, "What the agent can do for you", "Lo que el agente puede hacer")
}

pub fn busy_reason(label: &str, lang: Lang) -> String {
    tf!(lang, "The agent is busy with “{label}”", "El agente está ocupado con «{label}»", label = label)
}

pub fn unfinished_message(label: &str, lang: Lang) -> String {
    tf!(lang, "“{label}” has not finished. Accepting does not stop it.", "«{label}» no ha terminado. Aceptar no lo para.", label = label)
}

pub fn never_reported(lang: Lang) -> &'static str {
    t!(lang, "The agent stopped without saying how it ended. Check it before pressing again.",
        "El agente paró sin decir cómo acabó. Compruébalo antes de volver a pulsar.")
}

/// What the card says beside a button whose run is `run`; nothing for a withdrawn one.
pub fn status(run: &ActionRun, lang: Lang) -> Option<String> {
    let said = |text: &Option<String>| text.clone().unwrap_or_else(|| never_reported(lang).into());
    match run.state {
        ActionRunState::Requested => Some(t!(lang, "Waiting for the agent to start", "Esperando a que el agente empiece").into()),
        ActionRunState::Running => Some(t!(lang, "The agent is doing it", "El agente lo está haciendo").into()),
        ActionRunState::Done => Some(tf!(lang, "Done: {text}", "Hecho: {text}", text = said(&run.text))),
        ActionRunState::Failed => Some(match &run.text {
            Some(text) => tf!(lang, "Failed: {text}", "Ha fallado: {text}", text = text),
            None => never_reported(lang).into(),
        }),
        ActionRunState::Withdrawn => None,
    }
}

/// The title and text of the notice an ended run sends to the phone.
pub fn notice(run: &ActionRun, lang: Lang) -> Option<(String, String)> {
    let title = match run.state {
        ActionRunState::Done => tf!(lang, "Done: {label}", "Hecho: {label}", label = run.label),
        ActionRunState::Failed => tf!(lang, "Failed: {label}", "Ha fallado: {label}", label = run.label),
        ActionRunState::Requested | ActionRunState::Running | ActionRunState::Withdrawn => return None,
    };
    Some((title, run.text.clone().unwrap_or_else(|| never_reported(lang).into())))
}

pub fn request_message(run: &str, action: &AgentAction, commit: Option<&str>) -> String {
    let commit = commit.map_or_else(String::new, |commit| format!(" of commit {commit}"));
    let permission = if action.reaches_others() {
        "The user confirmed that this reaches other people: publish or deploy only what the button says."
    } else {
        "This button does not say it reaches other people: if it would publish or deploy, do not do it and report \"failed\"."
    };
    format!(
        "The user pressed the button «{label}» of your delivery{commit} (run {run}). It says: «{does}». \
         Do it now, on the delivered work. The press allows what the button says and nothing else: never merge, and never install or restart Alondra. \
         {permission} Do not change code for it; when it cannot be done without a change, report \"needs_change\". \
         When it ends, call report_action with run \"{run}\", the outcome \"done\", \"failed\" or \"needs_change\" and a short text for the user, in their language. \
         Your delivery stays open: do not present it again.",
        label = action.label, does = action.does,
    )
}

pub fn reminder_message(run: &ActionRun) -> String {
    format!("You ended your turn without saying how «{}» (run {}) ended. Call report_action for it now, with \"done\", \"failed\" or \"needs_change\". \
             This is the only reminder: without a report it counts as failed.", run.label, run.id)
}

pub fn cut_message(run: &ActionRun) -> String {
    format!("Your session was cut off while you were doing «{}» (run {}). Check what was already done, do not repeat it blindly, and call report_action with how it ended.",
        run.label, run.id)
}

pub fn needs_change_message(run: &ActionRun, reason: &str) -> String {
    format!("«{}» needs a code change before it can be done: {reason}\nMake the change and deliver your result again with present_result.", run.label)
}

type Result<T> = std::result::Result<T, DomainError>;

impl DomainState {
    /// The run of `task` that waits or is being done.
    pub fn open_action_run(&self, task: &TaskId) -> Option<&ActionRun> {
        self.tasks.get(task)?.action_runs.iter().find(|run| run.state.open())
    }

    /// Whether `delivery` still takes a press: the final one of its task, neither accepted, sent
    /// back nor withdrawn.
    pub fn takes_actions(&self, task: &TaskId, delivery: &InteractionId) -> bool {
        let Some(t) = self.tasks.get(task) else { return false };
        t.ending.is_none() && !t.state.terminal() && t.final_presentation.as_ref() == Some(delivery) && !self.delivery_sent_back(task)
            && self.interactions.get(delivery).is_some_and(|i| !i.withdrawn
                && matches!(&i.payload, InteractionPayload::Delivery { is_final: true, acceptance, .. } if !acceptance.as_ref().is_some_and(|a| a.valid)))
    }

    /// Who presses and the task whose agent is asked. Only the open delivery takes a press, one at
    /// a time.
    pub fn press_action_guard(&self, actor: &Actor, delivery: &InteractionId, action: &str) -> Result<(TaskId, AgentAction, Option<String>)> {
        user(actor)?;
        let gone = || fail("delivery_not_open", "This delivery no longer takes actions: it was accepted, sent back or replaced");
        let Some(i) = self.interactions.get(delivery) else { return gone() };
        let Scope::Task { task_id } = &i.scope else { return gone() };
        if !self.takes_actions(task_id, delivery) {
            return gone();
        }
        let Some(offered) = &i.card.actions else { return fail("not_found", "This delivery offers no such button") };
        let Some(found) = offered.list.iter().find(|a| a.id == action) else { return fail("not_found", "This delivery offers no such button") };
        if let Some(run) = self.open_action_run(task_id) {
            return fail("action_running", &busy_reason(&run.label, Lang::En));
        }
        Ok((task_id.clone(), found.clone(), offered.commit.clone()))
    }

    fn action_run_gone(&self, task: &TaskId, run: &ActionRun) -> bool {
        let Some(t) = self.tasks.get(task) else { return true };
        t.cancelled() || t.state.terminal() || t.final_presentation.as_ref() != Some(&run.delivery) || self.delivery_sent_back(task)
    }

    fn journal_len(&self, task: &TaskId) -> usize {
        self.lifecycle_journal.get(task).map_or(0, |journal| journal.iter().count())
    }

    /// Moves every open run by what its task did: the agent takes it, the delivery leaves, or a
    /// turn ended without saying how it went.
    pub fn advance_action_runs(&mut self, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
        let open: Vec<(TaskId, String)> = self.tasks.values()
            .filter_map(|task| task.action_runs.iter().find(|run| run.state.open()).map(|run| (task.id.clone(), run.id.clone())))
            .collect();
        for (task, id) in open {
            self.advance_action_run(&task, &id, effects, lifecycles)?;
        }
        Ok(())
    }

    pub fn advance_action_run(&mut self, task: &TaskId, id: &str, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
        let Some(run) = self.tasks.get(task).and_then(|t| t.action_runs.iter().find(|run| run.id == id && run.state.open())).cloned() else { return Ok(()) };
        if self.action_run_gone(task, &run) {
            self.set_action_run(task, id, |run| run.state = ActionRunState::Withdrawn);
            return Ok(());
        }
        let len = self.journal_len(task);
        if run.state == ActionRunState::Requested {
            if self.took_up(task, &run.input) {
                self.set_action_run(task, id, |run| {
                    run.state = ActionRunState::Running;
                    run.seen = len;
                });
            }
            return Ok(());
        }
        let ended = self.lifecycle_journal.get(task).is_some_and(|journal| journal.iter().skip(run.seen)
            .any(|record| matches!(record, LifecycleRecord::TurnEnded { .. })));
        if !ended || self.turn_await(task).is_some() {
            return Ok(());
        }
        let lifecycle = self.lifecycle(lifecycles, task)?;
        if lifecycle.awaits().is_some() || !lifecycle.pending_inputs().is_empty() || lifecycle.activity() != ActivityView::Resting {
            return Ok(());
        }
        if run.reminded {
            self.set_action_run(task, id, |run| run.state = ActionRunState::Failed);
            effects.push(DomainEffect::NotifyAction { task_id: task.clone(), interaction_id: run.delivery, run: run.id });
            return Ok(());
        }
        self.tell_task(task, reminder_message(&run), lifecycles)?;
        let len = self.journal_len(task);
        self.set_action_run(task, id, |run| {
            run.reminded = true;
            run.seen = len;
        });
        Ok(())
    }

    pub fn set_action_run(&mut self, task: &TaskId, id: &str, change: impl FnOnce(&mut ActionRun)) {
        if let Some(run) = self.tasks.get_mut(task).and_then(|task| task.action_runs.iter_mut().find(|run| run.id == id)) {
            change(run);
        }
    }
}
