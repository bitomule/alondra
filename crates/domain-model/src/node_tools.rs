// implements: antigravity-nodes
//! Whether the agent of a node started Alondra's own tools. An organisation can keep `agy` from
//! starting the MCP server its session names: a turn that then ends as usual delivered nothing and
//! never will, so its task stops on a card and its account takes no more nodes.
use super::*;
use alondra_core::accounts::{AccountKey, AccountState, Provider};
use serde::{Deserialize, Serialize};

type Result<T> = std::result::Result<T, DomainError>;

pub const TOOLS_BLOCKED_PREFIX: &str = "tools-blocked-";
/// The option of the card that starts the agent again in the same session.
pub const TRY_TOOLS_AGAIN: &str = "try_tools_again";
pub const TRY_TOOLS_AGAIN_LABEL: &str = "Try again";
const TRY_TOOLS_AGAIN_MEANS: &str = "Antigravity starts again in the same session, to see whether it starts the tools";
const TOOLS_BLOCKED_NEED: &str = "This Antigravity account does not let nodes use Alondra's tools";
const TOOLS_BACK_INSTRUCTION: &str = "Alondra's tools were not available in your last turn. Try them again: check where your work stopped and continue your existing task.";

/// Alondra's tools in the host of the execution of `generation`. A task whose host an earlier
/// release started has none, and its turns tell nothing of its tools.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeTools {
    pub generation: u64,
    pub state: ToolsState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolsState {
    /// The host's agent has not said it started them.
    Awaited,
    Started,
    /// The user asked to try again: the next input goes to a new host.
    StartAgain,
}

impl DomainState {
    /// A new host starts for the execution of `generation` of `task`: what the earlier one's agent
    /// said of its tools ended with it.
    pub fn await_tools(&mut self, task: &TaskId, generation: u64) {
        let Some(task) = self.tasks.get_mut(task) else { return };
        task.node_tools = (task.provider == Provider::Antigravity).then_some(NodeTools { generation, state: ToolsState::Awaited });
    }

    fn tools_state(&self, task: &TaskId, generation: u64) -> Option<ToolsState> {
        self.tasks.get(task)?.node_tools.filter(|tools| tools.generation == generation).map(|tools| tools.state)
    }

    /// Whether a notice from Alondra's MCP server says something new of the node of `task`.
    pub fn awaits_tools(&self, task: &TaskId) -> bool {
        self.tasks.get(task).and_then(|task| task.node_tools).is_some_and(|tools| tools.state != ToolsState::Started)
    }

    /// Whether the user asked for a new host to try Alondra's tools again.
    pub fn tools_start_again(&self, task: &TaskId) -> bool {
        self.tasks.get(task).and_then(|task| task.node_tools).is_some_and(|tools| tools.state == ToolsState::StartAgain)
    }

    /// The card that holds `task` because its agent did not start Alondra's tools.
    pub fn tools_blocked_card(&self, task: &TaskId) -> Option<InteractionId> {
        self.lifecycle_of(task).ok()?.cards().into_iter().map(|(card, _)| card)
            .find(|card| self.interactions.get(*card).is_some_and(|card| card.system_card == Some(SystemCard::ToolsBlocked))).cloned()
    }

    /// A turn of `task` ended as usual: when its agent never started Alondra's tools, the task
    /// holds on a card and its account takes no more nodes. Whether it holds.
    pub(crate) fn hold_on_blocked_tools(&mut self, task: &TaskId, generation: u64, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<bool> {
        if self.tools_state(task, generation) != Some(ToolsState::Awaited)
            || self.lifecycle(lifecycles, task)?.cards().into_iter().any(|(_, reason)| reason == alondra_domain::WaitReason::Pause) {
            return Ok(false);
        }
        let revision = self.revision + 1;
        let id = InteractionId(format!("{TOOLS_BLOCKED_PREFIX}{task}-{revision}"));
        let paused = LifecycleRecord::Paused { card: id.clone(), owner: Some(PauseOwner::User) };
        let mut probe = self.lifecycle_of(task)?;
        if self.judge(task, &mut probe, &paused).is_err() {
            return Ok(false);
        }
        let key = self.task_account_key(task);
        self.block_tools_of(&key);
        let account = self.accounts.iter().find(|account| account.provider == key.provider && account.id == key.account).map_or_else(String::new, |account| account.name.clone());
        let card = tools_blocked_card(id.clone(), task, &account, &self.other_accounts(task), revision);
        self.insert_system_card(card)?;
        effects.push(DomainEffect::NotifyUser { task_id: Some(task.clone()), interaction_id: id });
        self.decide(lifecycles, task, paused)?;
        Ok(true)
    }

    fn block_tools_of(&mut self, key: &AccountKey) {
        let Some(status) = self.accounts.iter_mut().find(|status| status.provider == key.provider && status.id == key.account) else { return };
        if !matches!(status.state, AccountState::SignedIn | AccountState::Unchecked) { return; }
        if let Some(antigravity) = status.antigravity.as_mut() {
            antigravity.tools_blocked = true;
            status.state = AccountState::PolicyRefused;
        }
    }

    /// The account of `key` started Alondra's tools for a node: it takes nodes again.
    fn give_back(&mut self, key: &AccountKey) {
        let Some(status) = self.accounts.iter_mut().find(|status| status.provider == key.provider && status.id == key.account) else { return };
        let Some(antigravity) = status.antigravity.as_mut().filter(|antigravity| antigravity.tools_blocked) else { return };
        antigravity.tools_blocked = false;
        if status.state == AccountState::PolicyRefused {
            status.state = if antigravity.key_refused { AccountState::SignedOut } else { AccountState::SignedIn };
        }
    }

    /// Alondra's MCP server told the daemon that the agent of the execution of `generation` started
    /// it: the account takes nodes again, and a task its absence held goes on.
    pub fn record_tools_started(&mut self, task: &TaskId, generation: u64, lifecycles: &mut Lifecycles) -> Result<()> {
        self.sdk_execution(task, generation, lifecycles)?;
        if self.tools_state(task, generation).is_none() {
            return Ok(());
        }
        self.tasks.get_mut(task).expect("read above").node_tools = Some(NodeTools { generation, state: ToolsState::Started });
        let key = self.task_account_key(task);
        self.give_back(&key);
        let Some(card) = self.tools_blocked_card(task) else { return Ok(()) };
        self.retire(&card);
        let record = LifecycleRecord::Resumed { card, input: self.next_input(task), text: Some(TOOLS_BACK_INSTRUCTION.into()) };
        self.decide(lifecycles, task, record)
    }

    /// The user pressed «Try again» on `card`: the task goes on in the same session with a new
    /// host, and its account waits for that host's agent to start the tools.
    pub(crate) fn try_tools_again(&mut self, task: &TaskId, card: &InteractionId, written: Option<&str>, lifecycles: &mut Lifecycles) -> Result<()> {
        let generation = self.lifecycle(lifecycles, task)?.generation();
        self.tasks.get_mut(task).ok_or_else(|| DomainError::new("not_found", "Task missing"))?.node_tools = Some(NodeTools { generation, state: ToolsState::StartAgain });
        let mut text = TOOLS_BACK_INSTRUCTION.to_owned();
        if let Some(written) = written.map(str::trim).filter(|written| !written.is_empty()) {
            text.push_str("\n\n");
            text.push_str(written);
        }
        let record = LifecycleRecord::Resumed { card: card.clone(), input: self.next_input(task), text: Some(text) };
        self.decide(lifecycles, task, record)
    }
}

fn tools_blocked_card(id: InteractionId, task: &TaskId, account: &str, moves: &[(AccountKey, String)], revision: u64) -> Interaction {
    let why = format!("On “{account}”, Antigravity ended a turn without starting them, so this task cannot deliver. Allow local MCP servers in your organization's settings, then try again.");
    let mut card = CardSpec::new(CardKind::Problem, TOOLS_BLOCKED_NEED).why(&why);
    card.recommended = Some(TRY_TOOLS_AGAIN.into());
    let again = QuestionOption { id: TRY_TOOLS_AGAIN.into(), label: TRY_TOOLS_AGAIN_LABEL.into(), description: Some(TRY_TOOLS_AGAIN_MEANS.into()) };
    let options = std::iter::once(again).chain(moves.iter().map(|(key, name)| crate::lifecycle::move_option(key, name))).collect();
    Interaction {
        attachments: vec![],
        id,
        scope: Scope::Task { task_id: task.clone() },
        author: Author::System,
        recipient: Recipient::User,
        body: TOOLS_BLOCKED_NEED.into(),
        blocking: true,
        subject: None,
        payload: InteractionPayload::Question { options, answer: None },
        revision,
        order: revision,
        withdrawn: false,
        card,
        clarification: None, snoozed_until: None, resurfaced_at_revision: None, system_card: Some(SystemCard::ToolsBlocked), shortened: false,
    }
}
