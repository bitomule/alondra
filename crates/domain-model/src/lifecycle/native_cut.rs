// implements: codex-cut/codex-cut
//! A turn Codex cut by itself, treated by what its typed events say caused it. Its approval
//! reviewer stopping the turn is no reason to try it again: the node hears which actions were
//! refused and goes on another way. A cut nothing explains is sent on in the same thread, telling
//! the node to check what was done before repeating it, at most `CUT_RETRIES` times in
//! `CUT_WINDOW`. A failure that passes by itself (an overloaded server, a dropped connection) goes
//! on after a growing wait, at most `TRANSIENT_RETRIES` times in a row. Past them, the task's card
//! lets the user try once more or move the task to Claude. A cut Alondra or the user asked for is
//! theirs, as any interruption.
use super::*;
use alondra_core::accounts::{AccountState, Provider};

pub const CUT_RETRIES: usize = 2;
pub const CUT_WINDOW: Millis = 10 * 60_000;
pub const TRANSIENT_RETRIES: u8 = 5;
const FIRST_WAIT: Millis = 2_000;
const LONGEST_WAIT: Millis = 30_000;

/// How long the `attempt`th try of a turn a failure that passes ended waits: 2 s, doubling up to 30 s.
pub fn transient_wait(attempt: u8) -> Millis {
    FIRST_WAIT.saturating_mul(1 << attempt.saturating_sub(1).min(4)).min(LONGEST_WAIT)
}

/// Why Codex cut a turn Alondra did not ask it to stop, as its typed events say.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NativeCut {
    /// Interrupted with nothing that says why.
    Unexplained,
    /// Its approval reviewer refused these actions and stopped the turn.
    Reviewer { denied: Vec<String> },
    /// It gave up on a failure that passes, named by `code`.
    Transient { code: String },
}

/// What Alondra did about the turns Codex cut for a task.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeRetries {
    /// When each cut nothing explained was sent on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cuts: Vec<Millis>,
    /// The failures that pass sent on in a row.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub failures: u8,
    /// When the turn the last of them ended goes on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<Millis>,
}

fn is_zero(value: &u8) -> bool {
    *value == 0
}

pub const CUT_AGAIN: &str = "Codex cut your previous turn by itself: the user did not interrupt you. Check what was already done before repeating anything, then carry on with your task.";
pub const FAILED_AGAIN: &str = "Codex's previous turn ended on a failure that passes by itself, such as an overloaded server or a dropped connection, and Alondra sent it on. Check what was already done before repeating anything, then carry on with your task.";
pub const NATIVE_CUT_AGAIN_WHY: &str = "Codex stopped this task's turn by itself 3 times in 10 minutes without saying why, after Alondra sent it on twice.";
pub const NATIVE_KEEPS_FAILING_WHY: &str = "Codex's servers or the connection to them kept failing, after Alondra tried this task's turn again 5 times.";
pub const MOVE_TO_CLAUDE: &str = "move_to_claude";
pub const MOVE_TO_CLAUDE_LABEL: &str = "Move to Claude";
pub const MOVE_TO_CLAUDE_MEANS: &str = "The task goes on with a Claude account, from its record";
pub const MOVED_TO_CLAUDE: &str = "Codex kept cutting your turns, so the user moved your task to Claude. Check what was already done before repeating anything, then carry on with your task.";
pub const CODEX_AGAIN: &str = "codex_again";
pub const CODEX_AGAIN_LABEL: &str = "Carry on";
pub const CODEX_AGAIN_MEANS: &str = "Codex tries the turn once more";

/// What the node is told when Codex's approval reviewer stopped its turn.
pub fn reviewer_stopped(denied: &[String]) -> String {
    let mut text = "Codex's automatic approval reviewer stopped your previous turn after refusing too many actions: the user did not interrupt you.".to_owned();
    if !denied.is_empty() {
        text.push_str(" It refused:");
        for action in denied {
            text.push_str("\n- ");
            text.push_str(action);
        }
        text.push('\n');
    }
    text.push_str(" Do not run those actions again as they are: carry on with your task another way, or ask the user with `ask` when only they can allow one.");
    text
}

impl DomainState {
    /// The root turn `turn` of the task's SDK execution of `generation` ended at `at`, cut by
    /// Codex for `cut`.
    #[allow(clippy::too_many_arguments)]
    pub fn record_native_cut(&mut self, task: &TaskId, generation: u64, turn: &str, cut: &NativeCut, at: Millis, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
        self.sdk_execution(task, generation, lifecycles)?;
        if self.turn_end_recorded(task, turn) || self.interactions.contains_key(&turn_ended_card_id(task, generation, turn)) || self.interactions.contains_key(&stalled_card_id(task, generation, turn)) {
            return Err(DomainError::new("conflict", format!("The end of turn {turn} of task {task} is already recorded")));
        }
        let asked = self.lifecycle_journal.get(task).is_some_and(|journal| interrupted(journal, turn));
        if asked && !matches!(cut, NativeCut::Transient { .. }) {
            return self.finish_observed_turn(task, generation, turn, Some(TurnEnd::Interrupted), None, false, None, true, effects, lifecycles);
        }
        let mut retries = self.tasks[task].native_retries.clone().unwrap_or_default();
        retries.due = None;
        let claude = self.claude_takes(task);
        let (end, tell) = match cut {
            NativeCut::Reviewer { denied } => (None, Some(reviewer_stopped(denied))),
            NativeCut::Unexplained => {
                retries.cuts.retain(|cut| at.saturating_sub(*cut) < CUT_WINDOW);
                if retries.cuts.len() < CUT_RETRIES {
                    retries.cuts.push(at);
                    (None, Some(CUT_AGAIN.to_owned()))
                } else {
                    (Some(TurnEnd::NativeCutAgain { claude }), None)
                }
            }
            NativeCut::Transient { .. } if retries.failures < TRANSIENT_RETRIES => {
                retries.failures += 1;
                retries.due = Some(at.saturating_add(transient_wait(retries.failures)));
                (None, None)
            }
            NativeCut::Transient { .. } => (Some(TurnEnd::NativeKeepsFailing { claude }), None),
        };
        self.set_native_retries(task, retries);
        if end.is_some() {
            return self.finish_observed_turn(task, generation, turn, end, None, false, None, true, effects, lifecycles);
        }
        self.finish_observed_turn(task, generation, turn, Some(TurnEnd::Interrupted), None, false, None, true, effects, lifecycles)?;
        if let Some(text) = tell {
            self.tell_after_cut(task, text, lifecycles)?;
        }
        Ok(())
    }

    /// A turn of the task went through: the failures that pass no longer count as in a row.
    pub(crate) fn native_turn_went_through(&mut self, task: &TaskId) {
        if let Some(mut retries) = self.tasks.get(task).and_then(|task| task.native_retries.clone()) {
            retries.failures = 0;
            retries.due = None;
            self.set_native_retries(task, retries);
        }
    }

    /// The tasks whose wait after a failure that passes is over at `now` go on.
    pub fn retry_due_native_turns(&mut self, now: Millis, lifecycles: &mut Lifecycles) -> Result<()> {
        let due: Vec<TaskId> = self.tasks.values()
            .filter(|task| task.native_retries.as_ref().and_then(|retries| retries.due).is_some_and(|due| due <= now))
            .map(|task| task.id.clone())
            .collect();
        for task in due {
            let mut retries = self.tasks[&task].native_retries.clone().unwrap_or_default();
            retries.due = None;
            self.set_native_retries(&task, retries);
            if !self.tasks[&task].state.terminal() {
                self.tell_after_cut(&task, FAILED_AGAIN.to_owned(), lifecycles)?;
            }
        }
        Ok(())
    }

    /// When the next wait after a failure that passes is over.
    pub fn next_native_retry(&self) -> Option<Millis> {
        self.tasks.values().filter_map(|task| task.native_retries.as_ref()?.due).min()
    }

    /// Whether the task waits out a failure that passes before its turn goes on by itself.
    pub fn retries_native_turn(&self, task: &TaskId) -> bool {
        self.tasks.get(task).and_then(|task| task.native_retries.as_ref()).is_some_and(|retries| retries.due.is_some())
    }

    fn tell_after_cut(&mut self, task: &TaskId, text: String, lifecycles: &mut Lifecycles) -> Result<()> {
        if self.lifecycle(lifecycles, task)?.awaits() != Some(&Await::Instruction) {
            return Ok(());
        }
        let input = self.next_input(task);
        self.decide(lifecycles, task, LifecycleRecord::Told { input, text: Some(text), answers: None })
    }

    fn set_native_retries(&mut self, task: &TaskId, retries: NativeRetries) {
        if let Some(task) = self.tasks.get_mut(task) {
            task.native_retries = (retries != NativeRetries::default()).then_some(retries);
        }
    }

    /// Whether a Claude account can take the task over.
    fn claude_takes(&self, task: &TaskId) -> bool {
        self.tasks.get(task).is_some_and(|task| task.pending_selection.is_none())
            && self.accounts.iter().any(|account| account.provider == Provider::Claude && account.state == AccountState::SignedIn)
    }
}

impl NativeCut {
    /// The code a turn the cut ended is recorded with where only a code fits.
    pub fn code(&self) -> String {
        match self {
            Self::Unexplained | Self::Reviewer { .. } => "interrupted".into(),
            Self::Transient { code } => code.clone(),
        }
    }
}
