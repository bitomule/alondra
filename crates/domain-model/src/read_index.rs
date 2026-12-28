// implements: task-flow
// implements: session-recovery/refused-launch
//! What every screen reads of the domain, decided once for each committed revision: who holds
//! what back, what each task asks of the user and what its node does, and Waiting for You in its
//! order with the buttons of every card in it. Built with the same rules the state answers on
//! demand, so a screen reading the index and one asking the state never disagree.
use super::*;
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

mod node_changes;
pub use node_changes::{LiveNodeReading, NodeChangeCursor, NodeChanges, NodeHistory, RETAINED_NODE_IDS};

/// What a task shows, from the domain alone: the client's language and the live data of its node
/// (what it is doing, a pause the machine imposed) are the screen's to add.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskReading {
    pub attention: Attention,
    pub activity: Option<TaskActivity>,
    /// What it is doing, or who it waits on, as its lifecycle says; `None` before it starts and
    /// once it ended.
    pub live: Option<alondra_domain::LiveState>,
    /// Why it reads as running, as the task stores it; present only while its state is `Running`.
    pub running: Option<RunningReason>,
    pub handed_back: Option<Instruction>,
    pub merge_failure: Option<(u64, String)>,
    /// The open tasks that hold it back, by id.
    pub open_blockers: Vec<TaskId>,
    /// The open tasks it still waits for.
    pub open_dependencies: Vec<TaskId>,
    /// Its cards waiting for the user, including snoozed ones, in queue order.
    pub waiting: Vec<InteractionId>,
    /// It waits for an answer, an action or a review: a card only to be read never holds it.
    pub waits_for_user: bool,
    /// All it waits for is the review of its delivery.
    pub waits_for_review: bool,
    /// The one state it shows.
    pub situation: Situation,
    /// It uses a slot of the gate, which counts it as working.
    pub uses_slot: bool,
    /// The card its lifecycle waits on the user for that the inbox does not list.
    pub unlisted: Option<InteractionId>,
    /// The open card handing a refused launch plan to the orchestrator.
    pub plan_refusal: Option<InteractionId>,
    /// The cancelled dependency the orchestrator still needs to re-plan around.
    pub replanned_for: Option<TaskId>,
}

/// What a node shows, from the domain alone.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeReading {
    pub phase: NodePhase,
    /// Its tasks that are not archived, by id.
    pub tasks: Vec<TaskId>,
    /// Every task it ever had, archived ones too, by id.
    pub all_tasks: Vec<TaskId>,
    /// The task it works for: its latest open one, or else its latest.
    pub task: Option<TaskId>,
    /// It merges a PR Alondra authorized and that is still open.
    pub merging: bool,
    /// The cards it wrote that wait for the user, including snoozed ones, in queue order.
    pub waiting: Vec<InteractionId>,
    /// What it said it still does after its task's PR merged.
    pub post_merge_work: Option<String>,
    /// Its task's execution runs through the Agent SDK: no terminal to attach to, and what it
    /// is told reaches it through its cards.
    pub through_sdk: bool,
    /// Its SDK execution is connected and an interrupt has something to stop: a turn, work of its
    /// own, a wait for that work to wake it, or input Claude was handed and has not taken.
    pub sdk_interruptible: bool,
    /// How far stopping the turn its connected SDK execution runs went: once Claude accepted the
    /// interrupt, stopping it ends Claude's process; once that was asked, nothing more stops it.
    pub sdk_turn_stop: Option<alondra_domain::TurnStop>,
}

/// What the status header counts and the phone's Live Activity shows: the cards in Waiting for You, and the open
/// tasks by the one group each is in, which add up to every open task.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActivityCounts {
    pub inbox: u32,
    pub needs_you: u32,
    pub working: u32,
    pub queued: u32,
}

impl ActivityCounts {
    pub fn any(&self) -> bool {
        self.inbox > 0 || self.tasks() > 0
    }

    pub fn tasks(&self) -> u32 {
        self.needs_you + self.working + self.queued
    }

    fn of_tasks<'a>(inbox: u32, readings: impl Iterator<Item = &'a TaskReading>) -> Self {
        let mut counts = Self { inbox, ..Self::default() };
        for tally in readings.filter_map(TaskReading::tally) {
            *match tally {
                Tally::Inbox => &mut counts.needs_you,
                Tally::Working => &mut counts.working,
                Tally::Queued => &mut counts.queued,
            } += 1;
        }
        counts
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SnoozedCard {
    pub card: InboxItem,
    pub until: i64,
}

/// One card the user sees for a waiting one: itself, by its place among them, or what it is for
/// one of its PRs.
#[derive(Clone, Debug, PartialEq, Eq)]
enum ShownCard {
    Whole(usize),
    OfPr(Box<InboxItem>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReadIndex {
    data_epoch: DataEpoch,
    revision: Revision,
    tasks_by_request: PersistentMap<RequestId, Vec<TaskId>>,
    request_projects: PersistentMap<RequestId, String>,
    cards_by_task: PersistentMap<TaskId, Vec<InteractionId>>,
    cards_by_node: PersistentMap<AgentId, Vec<InteractionId>>,
    /// Every card that names the PR, whether the PR is tracked or not.
    cards_by_pr: PersistentMap<PrId, Vec<InteractionId>>,
    untracked_prs: PersistentMap<PrId, ()>,
    cards_by_document_revision: PersistentMap<DocumentRevisionId, Vec<InteractionId>>,
    blocked_by: HashMap<InteractionId, Vec<InteractionId>>,
    /// The open cards in front of each delivery, without the upstream delivery of its stack.
    cards_before: HashMap<InteractionId, Vec<InteractionId>>,
    blocks: HashMap<InteractionId, Vec<InteractionId>>,
    reviewers: PersistentMap<TaskId, Vec<TaskId>>,
    dependents: PersistentMap<TaskId, Vec<TaskId>>,
    prs_by_task: PersistentMap<TaskId, Vec<PrId>>,
    tasks_by_node: PersistentMap<AgentId, Vec<TaskId>>,
    groups: PersistentMap<String, Vec<InteractionId>>,
    schedule: Arc<ScheduleReading>,
    tasks: PersistentMap<TaskId, Arc<TaskReading>>,
    /// The tasks whose reading says something: every open one, and each ended one that a card, a
    /// refused plan or another task still holds. The counts and the slots are read from these.
    speaking: PersistentMap<TaskId, ()>,
    nodes: PersistentMap<AgentId, Arc<NodeReading>>,
    live_nodes: PersistentMap<AgentId, Arc<LiveNodeReading>>,
    acting: Vec<(TaskId, CardRef)>,
    queue: Vec<InteractionId>,
    queue_at: HashMap<InteractionId, usize>,
    waiting: Vec<InboxItem>,
    cards: Vec<ShownCard>,
    cards_at: HashMap<InteractionId, std::ops::Range<usize>>,
    snoozed: Vec<SnoozedCard>,
    snoozed_at: HashMap<InteractionId, usize>,
    asks_outside_tasks: bool,
    requests_asking: BTreeSet<RequestId>,
    waiting_at: HashMap<InteractionId, usize>,
    counts: InboxCounts,
    activity: ActivityCounts,
    slots: BTreeSet<AgentId>,
    mcp_waiting: Vec<McpWaiting>,
    mcp_nodes: Vec<McpNodeReading>,
    accounts: Vec<alondra_core::accounts::AccountStatus>,
    account_reserve: alondra_core::usage::Share,
    account_policy: alondra_core::accounts::Policy,
    account_moves: bool,
    merge_method: super::MergeMethod,
    branch_update: super::BranchUpdate,
    account_usage: Vec<alondra_core::usage::AccountUsage>,
    account_nodes: Vec<(alondra_core::accounts::AccountKey, usize)>,
    account_logins: Vec<super::AccountLogin>,
    account_order: Vec<alondra_core::accounts::AccountKey>,
    account_config_version: String,
    model_catalogs: Vec<alondra_core::model_selection::AccountModelCatalog>,
    model_profiles: alondra_core::model_selection::ModelProfiles,
    model_profiles_version: String,
    task_selections: PersistentMap<TaskId, alondra_core::model_selection::TaskSelection>,
    pending_selections: PersistentMap<TaskId, alondra_core::model_selection::PendingTaskSelection>,
}

impl ReadIndex {
    pub fn build(state: &DomainState) -> Self {
        Builder::new(state, None).build()
    }
    /// The index of `state`, built on the one of the revision before it: only what differs between
    /// the two states is worked out again.
    pub fn build_after(state: &DomainState, earlier: &DomainState, before: &ReadIndex) -> Self {
        Builder::new(state, (state.data_epoch == earlier.data_epoch).then_some((earlier, before))).build()
    }
    fn inherit(&mut self, earlier: &ReadIndex) {
        self.tasks_by_request = earlier.tasks_by_request.clone();
        self.request_projects = earlier.request_projects.clone();
        self.cards_by_task = earlier.cards_by_task.clone();
        self.cards_by_node = earlier.cards_by_node.clone();
        self.cards_by_pr = earlier.cards_by_pr.clone();
        self.untracked_prs = earlier.untracked_prs.clone();
        self.cards_by_document_revision = earlier.cards_by_document_revision.clone();
        self.groups = earlier.groups.clone();
        self.reviewers = earlier.reviewers.clone();
        self.dependents = earlier.dependents.clone();
        self.prs_by_task = earlier.prs_by_task.clone();
        self.tasks_by_node = earlier.tasks_by_node.clone();
        self.task_selections = earlier.task_selections.clone();
        self.pending_selections = earlier.pending_selections.clone();
        self.tasks = earlier.tasks.clone();
        self.speaking = earlier.speaking.clone();
        self.nodes = earlier.nodes.clone();
        self.live_nodes = earlier.live_nodes.clone();
    }
    pub fn data_epoch(&self) -> &DataEpoch {
        &self.data_epoch
    }
    pub fn revision(&self) -> Revision {
        self.revision
    }
    /// Whether it was built from this state's revision.
    pub fn describes(&self, state: &DomainState) -> bool {
        self.data_epoch == state.data_epoch && self.revision == state.revision
    }
    pub fn tasks_of_request(&self, request: &RequestId) -> &[TaskId] {
        self.tasks_by_request.get(request).map_or(&[], Vec::as_slice)
    }
    /// The project a request's work belongs to: that of its first task that has one.
    pub fn request_project(&self, request: &RequestId) -> Option<&str> {
        self.request_projects.get(request).map(String::as_str)
    }
    /// The task a node works for.
    pub fn task_of_node(&self, node: &AgentId) -> Option<&TaskId> {
        self.nodes.get(node)?.task.as_ref()
    }
    /// Every card of a task, by id.
    pub fn cards_of_task(&self, task: &TaskId) -> &[InteractionId] {
        self.cards_by_task.get(task).map_or(&[], Vec::as_slice)
    }
    /// Every card a node wrote, by id.
    pub fn cards_of_node(&self, node: &AgentId) -> &[InteractionId] {
        self.cards_by_node.get(node).map_or(&[], Vec::as_slice)
    }
    /// Every card that delivers or is about a PR, by id.
    pub fn cards_of_pr(&self, pr: &PrId) -> &[InteractionId] {
        if self.untracked_prs.contains_key(pr) { return &[] }
        self.cards_by_pr.get(pr).map_or(&[], Vec::as_slice)
    }
    /// Every card that delivers or reviews a document revision, by id.
    pub fn cards_of_document_revision(&self, revision: &DocumentRevisionId) -> &[InteractionId] {
        self.cards_by_document_revision.get(revision).map_or(&[], Vec::as_slice)
    }
    /// What holds a delivery back: the open cards in front of it, oldest first, then the delivery
    /// of the PR it is stacked on while that one still waits.
    pub fn blocked_by(&self, delivery: &InteractionId) -> &[InteractionId] {
        self.blocked_by.get(delivery).map_or(&[], Vec::as_slice)
    }
    /// The deliveries an open card holds back.
    pub fn blocks(&self, card: &InteractionId) -> &[InteractionId] {
        self.blocks.get(card).map_or(&[], Vec::as_slice)
    }
    /// Each task whose lifecycle waits on the user for a card the inbox does not list, with that card.
    pub fn unlisted_waits(&self) -> impl Iterator<Item = (&TaskId, &InteractionId)> {
        self.speaking_tasks().filter_map(|(task, read)| read.unlisted.as_ref().map(|card| (task, card)))
    }
    fn speaking_tasks(&self) -> impl Iterator<Item = (&TaskId, &TaskReading)> {
        self.speaking.keys().filter_map(|task| Some((task, self.task(task)?)))
    }
    fn read_task(&mut self, task: &TaskId, reading: Arc<TaskReading>) {
        match (reading.says_something(), self.speaking.contains_key(task)) {
            (true, false) => self.speaking.set(task.clone(), ()),
            (false, true) => self.speaking.unset(task),
            _ => {}
        }
        self.tasks.set(task.clone(), reading);
    }
    pub fn task(&self, task: &TaskId) -> Option<&TaskReading> {
        self.tasks.get(task).map(|reading| &**reading)
    }
    /// Puts `task` in `live`, as its lifecycle would, so a screen test reaches every state.
    #[doc(hidden)]
    pub fn put_live(&mut self, task: &TaskId, live: alondra_domain::LiveState) {
        let mut reading = self.task(task).expect("an indexed task").clone();
        reading.situation = Situation::of_live(&live);
        reading.uses_slot = matches!(reading.situation, Situation::Working(_));
        reading.activity = Some(TaskActivity::Live(live.clone()));
        reading.live = Some(live);
        self.read_task(task, Arc::new(reading));
        self.activity = ActivityCounts::of_tasks(self.cards.len() as u32, self.speaking_tasks().map(|(_, reading)| reading));
    }
    pub fn node(&self, node: &AgentId) -> Option<&NodeReading> {
        self.nodes.get(node).map(|reading| &**reading)
    }
    /// The domain inputs of a live node row, independent of reports, hooks and files.
    pub fn live_node(&self, node: &AgentId) -> Option<&LiveNodeReading> {
        self.live_nodes.get(node).map(|reading| &**reading)
    }
    /// The card the user can act on for each task that has one, by task.
    pub fn acting(&self) -> &[(TaskId, CardRef)] {
        &self.acting
    }
    /// Every card of the user's inbox, in the order Waiting for You lists them.
    pub fn queue(&self) -> &[InteractionId] {
        &self.queue
    }
    /// Waiting for You: the cards that wait for the user, in order, each with its buttons.
    pub fn waiting(&self) -> &[InboxItem] {
        &self.waiting
    }
    /// Waiting for You as the user sees it: a delivery of several PRs is one card per open PR
    /// (`DomainState::pr_cards`).
    pub fn cards(&self) -> Vec<&InboxItem> {
        self.shown(&self.cards)
    }
    /// The cards one waiting card of the queue is shown as.
    pub fn cards_of(&self, card: &InteractionId) -> Vec<&InboxItem> {
        self.cards_at.get(card).map_or(vec![], |range| self.shown(&self.cards[range.clone()]))
    }
    fn shown<'a>(&'a self, cards: &'a [ShownCard]) -> Vec<&'a InboxItem> {
        cards.iter().map(|card| match card {
            ShownCard::Whole(at) => &self.waiting[*at],
            ShownCard::OfPr(item) => item,
        }).collect()
    }
    pub fn snoozed(&self) -> &[SnoozedCard] {
        &self.snoozed
    }
    pub fn snoozed_card(&self, card: &InteractionId) -> Option<&SnoozedCard> {
        self.snoozed.get(*self.snoozed_at.get(card)?)
    }
    pub fn next_snoozed_until(&self) -> Option<i64> {
        self.snoozed.iter().map(|entry| entry.until).min()
    }
    pub fn waiting_card(&self, card: &InteractionId) -> Option<&InboxItem> {
        self.waiting.get(*self.waiting_at.get(card)?)
    }
    pub fn counts(&self) -> &InboxCounts {
        &self.counts
    }
    pub fn activity(&self) -> ActivityCounts {
        self.activity
    }
    /// The nodes that take a slot: the one count the gate, Tasks and the header share, read from
    /// the same situation every screen shows.
    pub fn slots(&self) -> &BTreeSet<AgentId> {
        &self.slots
    }
    pub fn holds_slot(&self, node: &AgentId) -> bool {
        self.slots.contains(node)
    }
    /// Where a card stands in the queue Waiting for You is drawn from, if it is in it.
    pub fn queue_position(&self, card: &InteractionId) -> Option<usize> {
        self.queue_at.get(card).copied()
    }
    /// A card with its buttons as the inbox lists it: the one in Waiting for You, or else decided
    /// now from what the index holds, by the same rules.
    pub fn item<'a>(&'a self, state: &DomainState, card: &Interaction) -> Cow<'a, InboxItem> {
        if let Some(item) = self.waiting_card(&card.id) {
            return Cow::Borrowed(item);
        }
        let pending = !self.queue_at.contains_key(&card.id) && state.inbox_pending(card, |t| {
            self.task(&t.id).map_or_else(|| state.attention(t), |read| read.attention.clone())
        });
        Cow::Owned(state.item_given(card, pending, self.blocked_by(&card.id).to_vec(), self.blocks(&card.id).to_vec(), self))
    }
    /// Every card of the inbox, in queue order, each with its buttons.
    pub fn queued<'a>(&'a self, state: &'a DomainState) -> impl Iterator<Item = Cow<'a, InboxItem>> + 'a {
        self.queue.iter().filter_map(|id| state.interactions.get(id)).map(move |card| self.item(state, card))
    }
    /// A task's cancel, reopen and archive buttons, by the guards the commands run.
    pub fn task_actions(&self, state: &DomainState, task: &TaskId) -> Option<Vec<AvailableAction>> {
        state.task_actions_given(task, self)
    }
    pub fn grant_actions(&self, state: &DomainState, task: &TaskId) -> Vec<(InteractionId, AvailableAction)> {
        state.grant_actions_given(task, self)
    }
    /// A card that waits for the user's answer belongs to no task: the orchestrator asks it.
    pub fn asks_outside_tasks(&self) -> bool {
        self.asks_outside_tasks
    }
    /// Whether a card about the request itself, snoozed or not, still waits for the user.
    pub fn asks_about(&self, request: &RequestId) -> bool {
        self.requests_asking.contains(request)
    }
    /// The tasks that review `task`, open or not, by id.
    pub fn reviewers(&self, task: &TaskId) -> &[TaskId] {
        self.reviewers.get(task).map_or(&[], Vec::as_slice)
    }
    /// The tasks that depend on `task`, by id.
    pub fn dependents(&self, task: &TaskId) -> &[TaskId] {
        self.dependents.get(task).map_or(&[], Vec::as_slice)
    }
    /// The PRs a task registered, by id.
    pub fn prs_of_task(&self, task: &TaskId) -> &[PrId] {
        self.prs_by_task.get(task).map_or(&[], Vec::as_slice)
    }
    /// `DomainState::group_members`: the questions asked together with `card`, in their order.
    pub fn group_members<'a>(&self, state: &'a DomainState, card: &'a Interaction) -> Vec<&'a Interaction> {
        let Some(group) = &card.card.group else { return vec![card] };
        self.groups.get(&group.id).into_iter().flatten()
            .filter_map(|id| state.interactions.get(id))
            .filter(|other| other.author == card.author)
            .collect()
    }
    /// `DomainState::group_complete`, from the index.
    pub fn group_complete(&self, state: &DomainState, card: &Interaction) -> bool {
        self.group_members(state, card).iter().all(|member| !member.withdrawn && DomainState::answered_question(member))
    }
    /// The open tasks that wait for an MCP server, oldest card first.
    pub fn mcp_waiting(&self) -> &[McpWaiting] {
        &self.mcp_waiting
    }
    /// The tasks that wait for `server`, oldest card first.
    pub fn mcp_waiting_for<'a>(&'a self, server: &'a McpServerKey) -> impl Iterator<Item = &'a McpWaiting> + 'a {
        self.mcp_waiting.iter().filter(move |waiting| waiting.server == *server)
    }
    /// The MCP servers each open task's node reported, by task.
    pub fn mcp_nodes(&self) -> &[McpNodeReading] {
        &self.mcp_nodes
    }
    /// What a task waits for, when it waits for an MCP server.
    pub fn mcp_wait_of_task(&self, task: &TaskId) -> Option<&McpWaiting> {
        self.mcp_waiting.iter().find(|waiting| waiting.task == *task)
    }
    /// How this Mac merges PRs, when their repository allows it.
    pub fn merge_method(&self) -> super::MergeMethod {
        self.merge_method
    }
    /// How nodes bring their PR's base into their branch.
    pub fn branch_update(&self) -> super::BranchUpdate {
        self.branch_update
    }
    /// The provider accounts in the user's order, each with its state and plan.
    pub fn account_logins(&self) -> &[super::AccountLogin] { &self.account_logins }
    pub fn accounts(&self) -> &[alondra_core::accounts::AccountStatus] {
        &self.accounts
    }
    /// How new work is spread over the accounts.
    pub fn account_policy(&self) -> alondra_core::accounts::Policy {
        self.account_policy
    }
    /// Whether a node whose account reaches its limit goes on with another account.
    pub fn account_moves(&self) -> bool {
        self.account_moves
    }
    /// How many open tasks' nodes run on each account that has some.
    pub fn nodes_on_account(&self, account: &alondra_core::accounts::AccountId) -> usize {
        self.nodes_on_account_key(&alondra_core::accounts::AccountKey::new(alondra_core::accounts::Provider::Claude, account.clone()))
    }
    pub fn nodes_on_account_key(&self, account: &alondra_core::accounts::AccountKey) -> usize {
        self.account_nodes.iter().find(|(on, _)| on == account).map_or(0, |(_, count)| *count)
    }
    pub fn account_order(&self) -> &[alondra_core::accounts::AccountKey] { &self.account_order }
    pub fn account_config_version(&self) -> &str { &self.account_config_version }
    pub fn model_catalogs(&self) -> &[alondra_core::model_selection::AccountModelCatalog] { &self.model_catalogs }
    pub fn model_profiles(&self) -> &alondra_core::model_selection::ModelProfiles { &self.model_profiles }
    pub fn model_profiles_version(&self) -> &str { &self.model_profiles_version }
    pub fn task_selection(&self, task: &TaskId) -> Option<&alondra_core::model_selection::TaskSelection> { self.task_selections.get(task) }
    pub fn pending_task_selection(&self, task: &TaskId) -> Option<&alondra_core::model_selection::PendingTaskSelection> { self.pending_selections.get(task) }
    /// What each account last said of its usage.
    pub fn account_usage(&self) -> &[alondra_core::usage::AccountUsage] {
        &self.account_usage
    }
    /// Each account's margin and their combined margin at `now`, on the local `today`.
    pub fn margins(&self, now: alondra_core::model::Millis, today: &str) -> alondra_core::usage::Margins {
        alondra_core::usage::margins(&self.accounts, &self.account_usage, self.account_reserve, now, today)
    }
    /// The accounts' usage together, as the usage gauges and the pace card read it.
    pub fn usage(&self, now: alondra_core::model::Millis, today: &str) -> Option<alondra_core::usage::Usage> {
        alondra_core::usage::summary(&self.accounts, &self.account_usage, self.account_reserve, now, today)
    }
    /// Every provider's accounts and where each stands, as the usage indicator reads them.
    pub fn providers(&self, now: alondra_core::model::Millis, today: &str) -> Vec<alondra_core::usage::ProviderUsage> {
        alondra_core::usage::providers(&self.accounts, &self.account_usage, self.account_reserve, now, today)
    }
    /// A scheduled run created the task.
    pub fn scheduled(&self, task: &TaskId) -> bool {
        self.schedule.scheduled.contains(task)
    }
    /// The error of the latest scheduled run that failed to launch the task, empty when it gave none.
    pub fn failed_launch(&self, task: &TaskId) -> Option<&str> {
        self.schedule.failed_launches.get(task).map(String::as_str)
    }
    /// The title of the schedule whose run launched a node, by the node or the name it was launched with.
    pub fn schedule_title(&self, node: &AgentId, name: Option<&str>) -> Option<&str> {
        let by_node = self.schedule.titles.by_node.get(node);
        let by_name = name.and_then(|name| self.schedule.titles.by_name.get(name));
        [by_node, by_name].into_iter().flatten().min_by_key(|(at, _)| *at).and_then(|(_, title)| title.as_deref())
    }
}

/// The first run, by its place among the runs, that launched each node, with its schedule's title.
#[derive(Clone, Debug, Default, PartialEq)]
struct ScheduleTitles {
    by_node: HashMap<AgentId, (usize, Option<String>)>,
    by_name: HashMap<String, (usize, Option<String>)>,
}

impl Holds for ReadIndex {
    fn first_blocker(&self, task: &TaskId) -> Option<TaskId> {
        self.task(task).and_then(|read| read.open_blockers.first()).cloned()
    }
    fn first_card(&self, delivery: &InteractionId) -> Option<InteractionId> {
        self.cards_before.get(delivery).and_then(|cards| cards.first()).cloned()
    }
}

/// A committed state and the index built from it: one revision of one epoch, never two.
#[derive(Clone, Debug)]
pub struct ReadSnapshot {
    state: Arc<DomainState>,
    index: Arc<ReadIndex>,
    #[doc(hidden)]
    pub node_history: NodeHistory,
}

impl ReadSnapshot {
    pub fn build(state: Arc<DomainState>) -> Self {
        let index = Arc::new(ReadIndex::build(&state));
        Self { state, index, node_history: NodeHistory::default() }
    }
    /// Pairs a state with an index built before, refusing one built from another revision.
    pub fn pair(state: Arc<DomainState>, index: Arc<ReadIndex>) -> std::result::Result<Self, DomainError> {
        if !index.describes(&state) {
            let mut error = DomainError::new(
                "stale_revision",
                &format!(
                    "The read index describes revision {} of {}, the state is revision {} of {}",
                    index.revision, index.data_epoch.0, state.revision, state.data_epoch.0
                ),
            );
            error.current_revision = Some(state.revision);
            return Err(error);
        }
        Ok(Self { state, index, node_history: NodeHistory::default() })
    }
    pub fn state(&self) -> &Arc<DomainState> {
        &self.state
    }
    pub fn index(&self) -> &Arc<ReadIndex> {
        &self.index
    }
    pub fn node_pause(&self, agent: &AgentId) -> Option<Pause> {
        super::measure::pause_query();
        // The node machine selects in task-id order, including archived history; the screen's
        // `task_of_node` instead selects by revision and is not interchangeable with it.
        let tasks: Vec<&Task> = self.index.node(agent)?.all_tasks.iter()
            .filter_map(|id| self.state.tasks.get(id))
            .inspect(|_| super::measure::task_read())
            .collect();
        self.state.node_pause_of(agent, super::node_machine::current_of(&tasks))
    }
}

impl TaskReading {
    /// It says more than that the task ended.
    fn says_something(&self) -> bool {
        self.tally().is_some() || self.uses_slot || self.unlisted.is_some() || self.plan_refusal.is_some()
            || !self.waiting.is_empty() || !self.open_blockers.is_empty() || !self.open_dependencies.is_empty()
    }

    /// The group the task is counted in: in the inbox while it waits for the user, working while it uses
    /// a slot, so the working count is the slots in use, and queued otherwise. None once it ended.
    pub fn tally(&self) -> Option<Tally> {
        match self.situation {
            _ if self.for_you() => Some(Tally::Inbox),
            _ if self.uses_slot => Some(Tally::Working),
            Situation::Finished | Situation::Cancelled => None,
            _ => Some(Tally::Queued),
        }
    }

    /// The task belongs in «For you»: a card of it the inbox lists asks the user, or its delivery
    /// is in front of them for review and nothing it asked the orchestrator holds it.
    pub fn for_you(&self) -> bool {
        match self.situation {
            Situation::NeedsYou => true,
            Situation::Delivered(crate::Delivery::ForReview) =>
                self.waits_for_review && !matches!(self.attention, Attention::Wait(super::attention::WaitReason::Answer { .. })),
            _ => false,
        }
    }
}

impl Holds for Builder<'_> {
    fn first_blocker(&self, task: &TaskId) -> Option<TaskId> {
        self.open_blockers.get(task).and_then(|b| b.first()).cloned()
    }
    fn first_card(&self, delivery: &InteractionId) -> Option<InteractionId> {
        self.cards_before.get(delivery).and_then(|c| c.first()).cloned()
    }
}

/// The ids that gained or lost a place under a key, to regroup only those keys.
struct Touched<K, V> {
    keys: BTreeSet<K>,
    added: std::collections::BTreeMap<K, Vec<V>>,
}

impl<K, V> Default for Touched<K, V> {
    fn default() -> Self {
        Self { keys: BTreeSet::new(), added: std::collections::BTreeMap::new() }
    }
}

impl<K: Ord + Clone, V: Ord + Clone> Touched<K, V> {
    fn dropped(&mut self, key: &K) {
        if !self.keys.contains(key) {
            self.keys.insert(key.clone());
        }
    }

    fn gained(&mut self, key: &K, value: V) {
        self.dropped(key);
        self.added.entry(key.clone()).or_default().push(value);
    }

    /// Each touched key holds what it held that `keeps` still says belongs to it, and what it gained,
    /// placed by `place` and then by id.
    fn regroup(self, groups: &mut PersistentMap<K, Vec<V>>, keeps: impl Fn(&K, &V) -> bool, place: impl Fn(&V) -> u8) {
        let Self { keys, added } = self;
        for key in keys {
            let mut members: Vec<V> = groups.get(&key).into_iter().flatten().filter(|member| keeps(&key, member)).cloned().collect();
            members.extend(added.get(&key).into_iter().flatten().cloned());
            members.sort_by(|a, b| place(a).cmp(&place(b)).then_with(|| a.cmp(b)));
            members.dedup();
            if members.is_empty() {
                groups.unset(&key);
            } else {
                groups.set(key, members);
            }
        }
    }
}

/// What a card is listed under.
#[derive(PartialEq)]
struct CardLinks {
    task: Option<TaskId>,
    node: Option<AgentId>,
    group: Option<(String, u8)>,
    prs: BTreeSet<PrId>,
    revisions: BTreeSet<DocumentRevisionId>,
}

impl CardLinks {
    fn of(card: &Interaction) -> Self {
        let mut prs = BTreeSet::new();
        let mut revisions = BTreeSet::new();
        if let InteractionPayload::Delivery { targets, .. } = &card.payload {
            for target in targets {
                match target {
                    DeliveryTarget::PullRequest { pr_id, .. } => {
                        prs.insert(pr_id.clone());
                    }
                    DeliveryTarget::DocumentRevision { revision_id, .. } => {
                        revisions.insert(revision_id.clone());
                    }
                    DeliveryTarget::Text { .. } => {}
                }
            }
        }
        match &card.subject {
            Some(InteractionSubject::PullRequest { pr_id }) => {
                prs.insert(pr_id.clone());
            }
            Some(InteractionSubject::DocumentReview { revision_id, .. }) => {
                revisions.insert(revision_id.clone());
            }
            None => {}
        }
        Self {
            task: match &card.scope {
                Scope::Task { task_id } => Some(task_id.clone()),
                _ => None,
            },
            node: match &card.author {
                Author::Agent { agent_id } => Some(agent_id.clone()),
                _ => None,
            },
            group: card.card.group.as_ref().map(|group| (group.id.clone(), group.index)),
            prs,
            revisions,
        }
    }
}

/// The entries of the domain that are not what they were in the state the index is built after.
struct Moved<'a> {
    tasks: Changes<'a, TaskId>,
    prs: Changes<'a, PrId>,
    cards: Changes<'a, InteractionId>,
    agents: Changes<'a, AgentId>,
}

/// The state and index of the revision before, which the index of this one builds on.
type Before<'a> = (&'a DomainState, &'a ReadIndex);

struct Builder<'a> {
    state: &'a DomainState,
    before: Option<Before<'a>>,
    open_blockers: HashMap<&'a TaskId, Vec<TaskId>>,
    /// The open cards in front of each delivery, without the upstream delivery of its stack.
    cards_before: HashMap<&'a InteractionId, Vec<InteractionId>>,
    blocks: HashMap<InteractionId, Vec<InteractionId>>,
}

impl<'a> Builder<'a> {
    fn new(state: &'a DomainState, before: Option<Before<'a>>) -> Self {
        Self { state, before, open_blockers: HashMap::new(), cards_before: HashMap::new(), blocks: HashMap::new() }
    }

    fn moved(&self) -> Moved<'a> {
        let state = self.state;
        match self.before {
            Some((earlier, _)) => Moved {
                tasks: state.tasks.changes_from(&earlier.tasks),
                prs: state.pull_requests.changes_from(&earlier.pull_requests),
                cards: state.interactions.changes_from(&earlier.interactions),
                agents: state.agents.changes_from(&earlier.agents),
            },
            None => Moved {
                tasks: Changes { changed: state.tasks.keys().collect(), removed: vec![] },
                prs: Changes { changed: state.pull_requests.keys().collect(), removed: vec![] },
                cards: Changes { changed: state.interactions.keys().collect(), removed: vec![] },
                agents: Changes { changed: state.agents.keys().collect(), removed: vec![] },
            },
        }
    }

    fn build(mut self) -> ReadIndex {
        let state = self.state;
        let mut index = ReadIndex { data_epoch: state.data_epoch.clone(), revision: state.revision, ..Default::default() };
        if let Some((_, earlier)) = self.before {
            index.inherit(earlier);
        }
        let moved = self.moved();
        self.link_tasks(&mut index, &moved);
        self.link_prs(&mut index, &moved);
        self.link_cards(&mut index, &moved);
        index.schedule = match self.before {
            Some((earlier, before)) if earlier.schedule == state.schedule => Arc::clone(&before.schedule),
            _ => Arc::new(Self::schedules(state)),
        };
        index.mcp_waiting = state.mcp_waiting();
        index.mcp_nodes = state.mcp_nodes();
        index.accounts = state.accounts.clone();
        index.account_logins = state.account_logins.clone();
        index.account_reserve = state.account_reserve;
        index.account_policy = state.account_policy;
        index.account_moves = state.account_moves;
        index.merge_method = state.merge_method;
        index.branch_update = state.branch_update;
        index.account_usage = state.account_usage.clone();
        index.account_order = state.account_order.clone();
        index.account_config_version = state.account_config_version.clone();
        index.model_catalogs = state.model_catalogs.clone();
        index.model_profiles = state.model_profiles.clone();
        index.model_profiles_version = state.model_profiles_version.clone();
        let mut account_nodes = std::collections::BTreeMap::new();
        for task in state.open_tasks().filter(|task| task.agent_id.is_some()) {
            *account_nodes.entry(task.account_key()).or_insert(0) += 1;
        }
        index.account_nodes = account_nodes.into_iter().collect();
        self.blockers();
        for d in state.interactions.values().filter(|d| matches!(d.payload, InteractionPayload::Delivery { .. })) {
            let by = self.delivery_blocked_by(d);
            if !by.is_empty() {
                index.blocked_by.insert(d.id.clone(), by);
            }
        }
        let attention: HashMap<&TaskId, Attention> = state.open_tasks().map(|t| (&t.id, self.attention(t))).collect();
        let attention_of = |t: &Task| attention.get(&t.id).cloned().unwrap_or(Attention::Idle);
        index.acting = state.open_tasks().filter_map(|t| match attention.get(&t.id) {
            Some(Attention::Act(card)) => Some((t.id.clone(), card.clone())),
            _ => None,
        }).collect();
        let unsettled = self.unsettled(&moved);
        self.inbox(&mut index, &attention_of, &moved, &unsettled);
        let mut waiting_of_task: HashMap<&TaskId, Vec<&InboxItem>> = HashMap::new();
        let mut waiting_of_node: HashMap<AgentId, Vec<InteractionId>> = HashMap::new();
        for item in index.queue.iter().filter_map(|id| {
            index.waiting_at.get(id).map(|at| &index.waiting[*at])
                .or_else(|| index.snoozed_at.get(id).map(|at| &index.snoozed[*at].card))
        }).filter(|item| {
            let InboxSubject::Interaction { interaction_id, .. } = &item.subject;
            state.card_waits_for_user(&state.interactions[interaction_id], &attention_of)
        }) {
            let InboxSubject::Interaction { interaction_id, .. } = &item.subject;
            if let Some(task) = &item.task_id {
                waiting_of_task.entry(task).or_default().push(item);
            }
            if let Some(agent) = &item.agent_id {
                waiting_of_node.entry(agent.clone()).or_default().push(interaction_id.clone());
            }
        }
        let shown = |id: &InteractionId| index.waiting_at.contains_key(id) || index.snoozed_at.contains_key(id);
        let listed = |card: &InteractionId| shown(card)
            || state.interactions.get(card).and_then(|i| i.card.group.as_ref()).and_then(|group| index.groups.get(&group.id))
                .is_some_and(|members| members.iter().any(shown))
            || state.interactions.get(card).is_some_and(|i| state.grouped_away(i) || state.mcp_grouped_away(i));
        let mut read = vec![];
        let problems = StartProblems::new(state);
        let nodes = super::slot::OpenNodeTasks::new(state);
        for t in self.unkept_tasks(&index, &waiting_of_task, &moved, &unsettled) {
            let waiting = waiting_of_task.remove(&t.id).unwrap_or_default();
            let waits_for_user = waiting.iter().any(|item| item.kind != "information");
            let waits_for_review = waits_for_user
                && waiting.iter().filter(|item| item.kind != "information").all(|item| item.kind == "delivery");
            let waits_as_before = |prior: &TaskReading| {
                prior.waits_for_user == waits_for_user
                    && prior.waits_for_review == waits_for_review
                    && prior.waiting.len() == waiting.len()
                    && prior.waiting.iter().zip(&waiting).all(|(id, item)| {
                        let InboxSubject::Interaction { interaction_id, .. } = &item.subject;
                        interaction_id == id
                    })
            };
            if index.task(&t.id).is_some_and(waits_as_before) && self.kept(t, index.task(&t.id), &unsettled, &problems, &index) {
                continue;
            }
            let Reckoned { situation, unlisted } = problems.situation(t, &Listing { needs_you: waits_for_user && !waits_for_review, listed: &listed });
            let governed = !t.state.terminal() && state.governed(t);
            let facts = TaskReading {
                attention: attention_of(t),
                activity: state.task_activity(t),
                live: state.live_state(&t.id),
                running: t.running_reason,
                handed_back: state.task_handed_back(&t.id),
                merge_failure: state.task_merge_failure(&t.id),
                open_blockers: self.open_blockers.get(&t.id).cloned().unwrap_or_default(),
                open_dependencies: Self::open_dependencies(state, t),
                waits_for_user,
                waits_for_review,
                waiting: waiting.iter().map(|item| {
                    let InboxSubject::Interaction { interaction_id, .. } = &item.subject;
                    interaction_id.clone()
                }).collect(),
                situation,
                uses_slot: governed && state.takes_slot(t, situation, &nodes),
                unlisted,
                plan_refusal: problems.plan_refusal(&t.id).map(|card| card.id.clone()),
                replanned_for: problems.replanned_for(t),
            };
            read.push((&t.id, Arc::new(facts)));
        }
        for id in moved.tasks.removed.iter().copied() {
            index.tasks.unset(id);
            index.speaking.unset(id);
        }
        for (id, reading) in read {
            index.read_task(id, reading);
        }
        index.slots = index.speaking_tasks().filter(|(_, reading)| reading.uses_slot)
            .filter_map(|(id, _)| state.tasks.get(id)?.agent_id.clone()).collect();
        self.nodes(&mut index, waiting_of_node, &moved, &unsettled);
        index.activity = ActivityCounts::of_tasks(index.cards.len() as u32, index.speaking_tasks().map(|(_, reading)| reading));
        index.cards_before = self.cards_before.into_iter().map(|(delivery, cards)| (delivery.clone(), cards)).collect();
        index.blocks = self.blocks;
        index
    }

    fn open_dependencies(state: &DomainState, t: &Task) -> Vec<TaskId> {
        t.dependencies.iter().chain(&t.delivered_dependencies)
            .filter(|id| **id != t.id && state.tasks.get(id).is_some_and(|d| !d.state.terminal()))
            .collect::<BTreeSet<_>>().into_iter()
            .cloned()
            .collect()
    }

    /// The tasks and agents whose reading may differ from the one before: those the revision
    /// changed, those a card it changed belongs to, and the agents of tasks that came or went.
    fn unsettled(&self, moved: &Moved<'a>) -> Unsettled<'a> {
        let mut unsettled = Unsettled::default();
        unsettled.tasks.extend(moved.tasks.changed.iter().copied());
        unsettled.tasks.extend(moved.tasks.removed.iter().copied());
        let Some((earlier, _)) = self.before else { return unsettled };
        let task_of = |card: &'a Interaction| match &card.scope {
            Scope::Task { task_id } => Some(task_id),
            _ => None,
        };
        for id in moved.cards.changed.iter().copied() {
            unsettled.tasks.extend(self.state.interactions.get(id).and_then(task_of));
            unsettled.tasks.extend(earlier.interactions.get(id).and_then(task_of));
        }
        for id in moved.cards.removed.iter().copied() {
            unsettled.tasks.extend(earlier.interactions.get(id).and_then(task_of));
        }
        for id in moved.tasks.changed.iter().copied() {
            unsettled.agents.extend(self.state.tasks.get(id).and_then(|t| t.agent_id.as_ref()));
            unsettled.agents.extend(earlier.tasks.get(id).and_then(|t| t.agent_id.as_ref()));
        }
        for id in moved.tasks.removed.iter().copied() {
            unsettled.agents.extend(earlier.tasks.get(id).and_then(|t| t.agent_id.as_ref()));
        }
        unsettled
    }

    /// The tasks whose reading [`Builder::kept`] may not keep: every one without an index before;
    /// otherwise those still open, unsettled, waited on or held back now, whose reading before
    /// was more than an ended task's, whose lifecycle or pull requests moved, or that depend on a
    /// task that opened again.
    fn unkept_tasks(&self, index: &ReadIndex, waiting: &HashMap<&TaskId, Vec<&InboxItem>>, moved: &Moved<'a>, unsettled: &Unsettled<'a>) -> Vec<&'a Task> {
        let state = self.state;
        let Some((earlier, _)) = self.before else { return state.tasks.values().collect() };
        let mut tasks: BTreeSet<&TaskId> = state.unsettled_tasks().map(|t| &t.id).collect();
        tasks.extend(unsettled.tasks.iter().copied());
        tasks.extend(waiting.keys().copied());
        tasks.extend(self.open_blockers.keys().copied());
        tasks.extend(index.speaking.keys());
        tasks.extend(state.changed_lifecycles(earlier));
        for pr in moved.prs.changed.iter().chain(&moved.prs.removed).copied() {
            tasks.extend(state.pull_requests.get(pr).map(|pr| &pr.task_id));
            tasks.extend(earlier.pull_requests.get(pr).map(|pr| &pr.task_id));
        }
        let opened: BTreeSet<&TaskId> = moved.tasks.changed.iter().copied()
            .filter(|id| !state.tasks[*id].state.terminal() && earlier.tasks.get(*id).is_none_or(|t| t.state.terminal()))
            .collect();
        if !opened.is_empty() {
            tasks.extend(state.tasks.values().filter(|t| {
                t.dependencies.iter().chain(&t.delivered_dependencies).any(|id| opened.contains(id))
            }).map(|t| &t.id));
        }
        tasks.into_iter().filter_map(|id| state.tasks.get(id)).collect()
    }

    /// An ended task nothing touched, still waiting on the same cards, reads as it did: `prior` stays.
    fn kept(&self, t: &Task, prior: Option<&TaskReading>, unsettled: &Unsettled<'_>, problems: &StartProblems<'_>, index: &ReadIndex) -> bool {
        let (Some((earlier, _)), Some(prior)) = (self.before, prior) else { return false };
        let state = self.state;
        t.state.terminal()
            && !unsettled.tasks.contains(&t.id)
            && prior.plan_refusal.is_none()
            && prior.open_dependencies.is_empty()
            && problems.plan_refusal(&t.id).is_none()
            && prior.open_blockers.as_slice() == self.open_blockers.get(&t.id).map_or(&[][..], Vec::as_slice)
            && Self::open_dependencies(state, t).is_empty()
            && state.same_lifecycle_as(earlier, &t.id)
            && index.prs_of_task(&t.id).iter().all(|pr| state.pull_requests.get(pr) == earlier.pull_requests.get(pr))
    }

    fn link_tasks(&self, index: &mut ReadIndex, moved: &Moved<'_>) {
        let state = self.state;
        let earlier = |id: &TaskId| self.before.and_then(|(earlier, _)| earlier.tasks.get(id));
        let mut requests = Touched::default();
        let mut reviewers = Touched::default();
        let mut dependents = Touched::default();
        let mut nodes = Touched::default();
        let mut projects = BTreeSet::new();
        let drop_links = |old: &Task, requests: &mut Touched<RequestId, TaskId>, reviewers: &mut Touched<TaskId, TaskId>, dependents: &mut Touched<TaskId, TaskId>, nodes: &mut Touched<AgentId, TaskId>| {
            requests.dropped(&old.request_id);
            old.blocks.iter().for_each(|blocked| reviewers.dropped(blocked));
            old.dependencies.iter().for_each(|dependency| dependents.dropped(dependency));
            old.agent_id.iter().for_each(|agent| nodes.dropped(agent));
        };
        for id in moved.tasks.removed.iter().copied() {
            if let Some(old) = earlier(id) {
                drop_links(old, &mut requests, &mut reviewers, &mut dependents, &mut nodes);
                projects.insert(old.request_id.clone());
            }
            index.task_selections.unset(id);
            index.pending_selections.unset(id);
        }
        for id in moved.tasks.changed.iter().copied() {
            let task = &state.tasks[id];
            let old = earlier(id);
            if old.is_none_or(|old| old.request_id != task.request_id || old.blocks != task.blocks || old.dependencies != task.dependencies || old.agent_id != task.agent_id) {
                if let Some(old) = old {
                    drop_links(old, &mut requests, &mut reviewers, &mut dependents, &mut nodes);
                }
                requests.gained(&task.request_id, task.id.clone());
                task.blocks.iter().for_each(|blocked| reviewers.gained(blocked, task.id.clone()));
                task.dependencies.iter().for_each(|dependency| dependents.gained(dependency, task.id.clone()));
                task.agent_id.iter().for_each(|agent| nodes.gained(agent, task.id.clone()));
            }
            if old.is_none_or(|old| old.request_id != task.request_id || old.project != task.project) {
                projects.insert(task.request_id.clone());
                projects.extend(old.map(|old| old.request_id.clone()));
            }
            match &task.selection {
                Some(selection) if index.task_selections.get(id) != Some(selection) => index.task_selections.set(task.id.clone(), selection.clone()),
                Some(_) => {}
                None => index.task_selections.unset(id),
            }
            match &task.pending_selection {
                Some(selection) if index.pending_selections.get(id) != Some(selection) => index.pending_selections.set(task.id.clone(), selection.clone()),
                Some(_) => {}
                None => index.pending_selections.unset(id),
            }
        }
        requests.regroup(&mut index.tasks_by_request, |request, task| state.tasks.get(task).is_some_and(|t| &t.request_id == request), |_| 0);
        reviewers.regroup(&mut index.reviewers, |blocked, task| state.tasks.get(task).is_some_and(|t| t.blocks.contains(blocked)), |_| 0);
        dependents.regroup(&mut index.dependents, |dependency, task| state.tasks.get(task).is_some_and(|t| t.dependencies.contains(dependency)), |_| 0);
        nodes.regroup(&mut index.tasks_by_node, |agent, task| state.tasks.get(task).is_some_and(|t| t.agent_id.as_ref() == Some(agent)), |_| 0);
        for request in projects {
            let project = index.tasks_by_request.get(&request).into_iter().flatten().find_map(|id| state.tasks.get(id).and_then(|t| t.project.clone()));
            match project {
                Some(project) => index.request_projects.set(request, project),
                None => index.request_projects.unset(&request),
            }
        }
    }

    fn link_prs(&self, index: &mut ReadIndex, moved: &Moved<'_>) {
        let state = self.state;
        let earlier = |id: &PrId| self.before.and_then(|(earlier, _)| earlier.pull_requests.get(id));
        let mut by_task = Touched::default();
        for id in moved.prs.removed.iter().copied() {
            if let Some(old) = earlier(id) {
                by_task.dropped(&old.task_id);
            }
            index.untracked_prs.unset(id);
        }
        for id in moved.prs.changed.iter().copied() {
            let pr = &state.pull_requests[id];
            let old = earlier(id);
            if old.is_none_or(|old| old.task_id != pr.task_id) {
                if let Some(old) = old {
                    by_task.dropped(&old.task_id);
                }
                by_task.gained(&pr.task_id, pr.id.clone());
            }
            if pr.is_tracked() {
                index.untracked_prs.unset(id);
            } else if !index.untracked_prs.contains_key(id) {
                index.untracked_prs.set(pr.id.clone(), ());
            }
        }
        by_task.regroup(&mut index.prs_by_task, |task, pr| state.pull_requests.get(pr).is_some_and(|p| &p.task_id == task), |_| 0);
    }

    fn link_cards(&self, index: &mut ReadIndex, moved: &Moved<'_>) {
        let state = self.state;
        let earlier = |id: &InteractionId| self.before.and_then(|(earlier, _)| earlier.interactions.get(id));
        let mut by_task = Touched::default();
        let mut by_node = Touched::default();
        let mut by_pr = Touched::default();
        let mut by_revision = Touched::default();
        let mut groups = Touched::default();
        let drop_links = |old: &CardLinks, by_task: &mut Touched<TaskId, InteractionId>, by_node: &mut Touched<AgentId, InteractionId>, by_pr: &mut Touched<PrId, InteractionId>, by_revision: &mut Touched<DocumentRevisionId, InteractionId>, groups: &mut Touched<String, InteractionId>| {
            old.task.iter().for_each(|task| by_task.dropped(task));
            old.node.iter().for_each(|node| by_node.dropped(node));
            old.prs.iter().for_each(|pr| by_pr.dropped(pr));
            old.revisions.iter().for_each(|revision| by_revision.dropped(revision));
            old.group.iter().for_each(|(group, _)| groups.dropped(group));
        };
        for id in moved.cards.removed.iter().copied() {
            if let Some(old) = earlier(id) {
                drop_links(&CardLinks::of(old), &mut by_task, &mut by_node, &mut by_pr, &mut by_revision, &mut groups);
            }
        }
        for id in moved.cards.changed.iter().copied() {
            let card = &state.interactions[id];
            let links = CardLinks::of(card);
            let old = earlier(id).map(CardLinks::of);
            if old.as_ref() == Some(&links) {
                continue;
            }
            if let Some(old) = &old {
                drop_links(old, &mut by_task, &mut by_node, &mut by_pr, &mut by_revision, &mut groups);
            }
            links.task.iter().for_each(|task| by_task.gained(task, card.id.clone()));
            links.node.iter().for_each(|node| by_node.gained(node, card.id.clone()));
            links.prs.iter().for_each(|pr| by_pr.gained(pr, card.id.clone()));
            links.revisions.iter().for_each(|revision| by_revision.gained(revision, card.id.clone()));
            links.group.iter().for_each(|(group, _)| groups.gained(group, card.id.clone()));
        }
        let card_of = |id: &InteractionId| state.interactions.get(id);
        by_task.regroup(&mut index.cards_by_task, |task, card| card_of(card).is_some_and(|i| matches!(&i.scope, Scope::Task { task_id } if task_id == task)), |_| 0);
        by_node.regroup(&mut index.cards_by_node, |node, card| card_of(card).is_some_and(|i| matches!(&i.author, Author::Agent { agent_id } if agent_id == node)), |_| 0);
        by_pr.regroup(&mut index.cards_by_pr, |pr, card| card_of(card).is_some_and(|i| CardLinks::of(i).prs.contains(pr)), |_| 0);
        by_revision.regroup(&mut index.cards_by_document_revision, |revision, card| card_of(card).is_some_and(|i| CardLinks::of(i).revisions.contains(revision)), |_| 0);
        groups.regroup(
            &mut index.groups,
            |group, card| card_of(card).and_then(|i| i.card.group.as_ref()).is_some_and(|member| &member.id == group),
            |card| card_of(card).and_then(|i| i.card.group.as_ref()).map_or(0, |group| group.index),
        );
    }

    fn schedules(state: &DomainState) -> ScheduleReading {
        let mut reading = ScheduleReading::default();
        let mut failed: HashMap<&TaskId, &ScheduleRun> = HashMap::new();
        for (at, run) in state.schedule.runs.values().enumerate() {
            if let Some(task) = &run.task_id {
                reading.scheduled.insert(task.clone());
                if run.state == ScheduleRunState::Failed
                    && failed.get(task).is_none_or(|latest| run.finished_at >= latest.finished_at) {
                    failed.insert(task, run);
                }
            }
            let Some(launch) = &run.launch else { continue };
            let title = || run.definition_snapshot.as_ref().map(|snapshot| snapshot.title.clone())
                .or_else(|| state.schedule.schedules.get(&run.schedule_id).map(|schedule| schedule.title.clone()));
            if let Some(agent) = &launch.agent_id {
                reading.titles.by_node.entry(agent.clone()).or_insert_with(|| (at, title()));
            }
            reading.titles.by_name.entry(launch.intent.name.clone()).or_insert_with(|| (at, title()));
        }
        reading.failed_launches = failed.into_iter().map(|(task, run)| {
            (task.clone(), run.error.as_deref().map(str::trim).filter(|error| !error.is_empty()).unwrap_or("").to_owned())
        }).collect();
        reading
    }

    /// R16 for every card at once: the open deliveries each open card stands in front of, by the
    /// delivery, PR or document it names, and the open tasks that hold each task back.
    fn blockers(&mut self) {
        let state = self.state;
        let mut by_pr: HashMap<&PrId, Vec<&InteractionId>> = HashMap::new();
        let mut by_document: HashMap<&DocumentId, Vec<&InteractionId>> = HashMap::new();
        for d in state.interactions.values().filter(|d| state.open(d)) {
            let InteractionPayload::Delivery { targets, .. } = &d.payload else { continue };
            let prs: BTreeSet<&PrId> = targets.iter().filter_map(|target| match target {
                DeliveryTarget::PullRequest { pr_id, .. } => Some(pr_id),
                _ => None,
            }).collect();
            let documents: BTreeSet<&DocumentId> = targets.iter().filter_map(|target| match target {
                DeliveryTarget::DocumentRevision { document_id, .. } => Some(document_id),
                _ => None,
            }).collect();
            for pr in prs {
                by_pr.entry(pr).or_default().push(&d.id);
            }
            for document in documents {
                by_document.entry(document).or_default().push(&d.id);
            }
        }
        let mut cards_before: HashMap<&InteractionId, Vec<&Interaction>> = HashMap::new();
        for i in state.interactions.values().filter(|i| !i.card.blocks.is_empty() && state.open(i)) {
            let mut blocked = vec![];
            for target in &i.card.blocks {
                let delivery = match target {
                    CardTarget::Delivery { interaction_id } => state.interactions.get_key_value(interaction_id)
                        .filter(|(_, d)| state.open(d) && matches!(d.payload, InteractionPayload::Delivery { .. }))
                        .map(|(id, _)| vec![id]).unwrap_or_default(),
                    CardTarget::PullRequest { pr_id } => by_pr.get(pr_id).cloned().unwrap_or_default(),
                    CardTarget::Document { document_id } => by_document.get(document_id).cloned().unwrap_or_default(),
                };
                blocked.extend(delivery.into_iter().filter(|d| **d != i.id));
            }
            if blocked.is_empty() {
                continue;
            }
            let mut once = BTreeSet::new();
            for d in &blocked {
                if once.insert(*d) {
                    cards_before.entry(*d).or_default().push(i);
                }
            }
            self.blocks.insert(i.id.clone(), blocked.into_iter().cloned().collect());
        }
        self.cards_before = cards_before.into_iter().map(|(d, mut by)| {
            by.sort_by_key(|i| i.order);
            (d, by.into_iter().map(|i| i.id.clone()).collect())
        }).collect();
        for b in state.open_tasks().filter(|b| state.holds_back(b)) {
            for t in &b.blocks {
                self.open_blockers.entry(t).or_default().push(b.id.clone());
            }
        }
    }

    fn attention(&self, t: &Task) -> Attention {
        self.state.attention_given(t, self)
    }

    /// `delivery_blocked_by`, from the cards already found in front of each delivery.
    fn delivery_blocked_by(&self, delivery: &Interaction) -> Vec<InteractionId> {
        self.cards_before.get(&delivery.id).cloned().unwrap_or_default()
    }

    fn inbox(&self, index: &mut ReadIndex, attention: &dyn Fn(&Task) -> Attention, moved: &Moved<'a>, unsettled: &Unsettled<'a>) {
        let state = self.state;
        let project = |i: &'a Interaction| {
            let blocked_by = index.blocked_by.get(&i.id).cloned().unwrap_or_default();
            let pending = state.inbox_pending(i, attention);
            (i, blocked_by, pending)
        };
        // A card enters or leaves the inbox, or turns read, only when it or its task changes: the
        // inbox before and the cards the revision touched are all it can list.
        let touched = self.before.map(|(_, before)| Self::touched_cards(before, moved, unsettled));
        let entries: Vec<_> = match (self.before, &touched) {
            (Some((_, before)), Some(touched)) => {
                let reached: BTreeSet<&InteractionId> = before.queue.iter().chain(touched.iter().copied()).collect();
                reached.into_iter().filter_map(|id| state.interactions.get(id)).filter(|i| state.in_inbox(i)).map(project).collect()
            }
            _ => state.select_inbox(project),
        };
        let holds_kept = self.before.is_some_and(|(earlier, _)| earlier.holds == state.holds);
        let sequence = {
            let facts: Vec<_> = entries.iter().map(|(i, blocked_by, _)| InboxOrderFacts {
                id: &i.id.0,
                interaction_id: &i.id,
                order: i.order,
                resurfaced: i.resurfaced_at_revision,
                kind: i.card.kind,
                blocking: i.blocking,
                blocked_by,
            }).collect();
            DomainState::inbox_sequence(&facts)
        };
        let mut slots: Vec<_> = entries.into_iter().map(Some).collect();
        for at in sequence {
            let Some((i, blocked_by, pending)) = slots[at].take() else { continue };
            index.queue_at.insert(i.id.clone(), index.queue.len());
            index.queue.push(i.id.clone());
            if let Some(until) = i.snoozed_until.filter(|_| state.open(i)) {
                let blocks = self.blocks.get(&i.id).cloned().unwrap_or_default();
                index.snoozed_at.insert(i.id.clone(), index.snoozed.len());
                index.snoozed.push(SnoozedCard { until, card: state.item_given(i, false, blocked_by.clone(), blocks, self) });
            }
            if pending {
                let blocks = self.blocks.get(&i.id).cloned().unwrap_or_default();
                let item = self.notice_kept(i, &blocked_by, &blocks, holds_kept)
                    .unwrap_or_else(|| state.item_given(i, true, blocked_by, blocks, self));
                index.waiting_at.insert(i.id.clone(), index.waiting.len());
                index.waiting.push(item);
            }
        }
        for (at, item) in index.waiting.iter().enumerate() {
            let InboxSubject::Interaction { interaction_id, .. } = &item.subject;
            let start = index.cards.len();
            index.cards.extend(state.pr_cards(item).into_iter().map(|card| match card {
                Cow::Borrowed(_) => ShownCard::Whole(at),
                Cow::Owned(card) => ShownCard::OfPr(Box::new(card)),
            }));
            index.cards_at.insert(interaction_id.clone(), start..index.cards.len());
        }
        index.asks_outside_tasks = index.waiting.iter().any(|item| item.task_id.is_none() && item.kind != "information");
        index.requests_asking = index.waiting.iter().chain(index.snoozed.iter().map(|snoozed| &snoozed.card))
            .filter(|item| item.task_id.is_none() && item.kind != "information")
            .filter_map(|item| item.request_id.clone())
            .collect();
        index.counts = InboxCounts {
            roots: index.queue.len() as u64,
            pending: index.waiting.len() as u64,
            unread_information: match (self.before, &touched) {
                (Some((earlier, before)), Some(cards)) => {
                    let unread = |state: &DomainState| cards.iter().filter(|id| state.interactions.get(*id).is_some_and(|i| state.unread_notice(i))).count() as u64;
                    before.counts.unread_information + unread(state) - unread(earlier)
                }
                _ => state.interactions.values().filter(|i| state.unread_notice(i)).count() as u64,
            },
        };
    }

    /// The cards whose place in the inbox or whose count may differ from what the index before
    /// says of them: those the revision changed or removed, and every card of a task it unsettled.
    /// With the cards the index before listed, they are every card the inbox can list.
    fn touched_cards(before: &'a ReadIndex, moved: &Moved<'a>, unsettled: &Unsettled<'a>) -> BTreeSet<&'a InteractionId> {
        let mut cards: BTreeSet<&'a InteractionId> = moved.cards.changed.iter().chain(&moved.cards.removed).copied().collect();
        for task in unsettled.tasks.iter().copied() {
            cards.extend(before.cards_by_task.get(task).into_iter().flatten());
        }
        cards
    }

    /// The item of a notice the index before listed, when nothing it is made of changed: the
    /// notice, its task, what holds it and what it holds. Only its buttons move to this revision.
    fn notice_kept(&self, i: &Interaction, blocked_by: &[InteractionId], blocks: &[InteractionId], holds_kept: bool) -> Option<InboxItem> {
        let (earlier, before) = self.before?;
        let state = self.state;
        if !holds_kept || !matches!(i.payload, InteractionPayload::Information { .. }) {
            return None;
        }
        let task = |state: &'a DomainState| match &i.scope {
            Scope::Task { task_id } => state.tasks.get(task_id),
            _ => None,
        };
        let same_task = match (task(state), task(earlier)) {
            (Some(now), Some(then)) => crate::same_entry(now, then),
            (None, None) => true,
            _ => false,
        };
        let prior = before.waiting_at.get(&i.id).map(|at| &before.waiting[*at])?;
        if !same_task || !earlier.interactions.holds(&i.id, i) || !prior.pending || prior.blocked_by != blocked_by || prior.blocks != blocks {
            return None;
        }
        let mut item = prior.clone();
        item.available_actions.iter_mut().for_each(|action| action.expected_revision = state.revision);
        Some(item)
    }

    fn nodes(&self, index: &mut ReadIndex, mut waiting: HashMap<AgentId, Vec<InteractionId>>, moved: &Moved<'_>, unsettled: &Unsettled<'_>) {
        let state = self.state;
        for id in moved.agents.removed.iter().copied() {
            index.nodes.unset(id);
            index.live_nodes.unset(id);
        }
        let merging: BTreeSet<&AgentId> = state.merge_authorizations.values()
            .filter(|a| matches!(a.attempt, MergeAttemptState::Claimed | MergeAttemptState::Uncertain)
                && state.pull_requests.get(&a.pr_id).is_some_and(|pr| pr.state == PrState::Open))
            .filter_map(|a| a.claimed_by.as_ref())
            .collect();
        for agent in self.unkept_agents(&waiting, &merging, moved, unsettled) {
            if self.node_kept(agent, index, &waiting, &merging, unsettled) {
                continue;
            }
            let all: Vec<&Task> = index.tasks_by_node.get(&agent.id).into_iter().flatten().filter_map(|id| state.tasks.get(id)).collect();
            index.live_nodes.set(agent.id.clone(), Arc::new(LiveNodeReading::of(state, agent, &all)));
            let mine = || all.iter().copied().filter(|t| !t.archived);
            let task = mine().filter(|t| !t.state.terminal()).max_by_key(|t| t.revision)
                .or_else(|| mine().max_by_key(|t| t.revision));
            let (stoppable, sdk_turn_stop) = task.filter(|t| admitted_through_sdk(state, &t.id, &agent.id))
                .map_or((false, None), |t| sdk_stopping(state, &t.id));
            let sdk_interruptible = stoppable && task.is_some_and(|t| !t.over());
            index.nodes.set(agent.id.clone(), Arc::new(NodeReading {
                phase: agent.phase.clone(),
                tasks: mine().map(|t| t.id.clone()).collect(),
                all_tasks: all.iter().map(|t| t.id.clone()).collect(),
                task: task.map(|t| t.id.clone()),
                merging: merging.contains(&agent.id),
                waiting: waiting.remove(&agent.id).unwrap_or_default(),
                post_merge_work: all.iter().filter(|t| !t.state.terminal())
                    .find_map(|t| t.wrap_up.post_merge_work.as_ref().map(|work| work.reason.clone())),
                through_sdk: task.is_some_and(|t| admitted_through_sdk(state, &t.id, &agent.id)),
                sdk_interruptible,
                sdk_turn_stop,
            }));
        }
    }

    /// The agents whose reading [`Builder::node_kept`] may not keep: every one without an index
    /// before; otherwise those the revision changed or unsettled, those cards wait on or a merge
    /// claims now or before, and those of a task still open or whose lifecycle moved.
    fn unkept_agents(&self, waiting: &HashMap<AgentId, Vec<InteractionId>>, merging: &BTreeSet<&AgentId>, moved: &Moved<'a>, unsettled: &Unsettled<'a>) -> Vec<&'a Agent> {
        let state = self.state;
        let Some((earlier, before)) = self.before else { return state.agents.values().collect() };
        let mut agents: BTreeSet<&AgentId> = moved.agents.changed.iter().copied().collect();
        agents.extend(unsettled.agents.iter().copied());
        agents.extend(waiting.keys());
        agents.extend(merging.iter().copied());
        let waited_before = before.waiting.iter().chain(before.snoozed.iter().map(|snoozed| &snoozed.card)).filter_map(|item| item.agent_id.as_ref());
        agents.extend(waited_before);
        agents.extend(earlier.merge_authorizations.values().filter_map(|a| a.claimed_by.as_ref()));
        let reread_tasks = unsettled.tasks.iter().copied()
            .chain(state.changed_lifecycles(earlier))
            .chain(state.unsettled_tasks().map(|t| &t.id));
        for task in reread_tasks {
            agents.extend(state.tasks.get(task).and_then(|t| t.agent_id.as_ref()));
            agents.extend(earlier.tasks.get(task).and_then(|t| t.agent_id.as_ref()));
        }
        agents.into_iter().filter_map(|id| state.agents.get(id)).collect()
    }

    /// A node whose agent and tasks are all as they were, ended, and that nothing waits on reads as it did.
    fn node_kept(&self, agent: &Agent, index: &ReadIndex, waiting: &HashMap<AgentId, Vec<InteractionId>>, merging: &BTreeSet<&AgentId>, unsettled: &Unsettled<'_>) -> bool {
        let Some((earlier, _)) = self.before else { return false };
        let state = self.state;
        let (Some(node), Some(_)) = (index.nodes.get(&agent.id), index.live_nodes.get(&agent.id)) else { return false };
        earlier.agents.get(&agent.id) == Some(agent)
            && !unsettled.agents.contains(&agent.id)
            && !waiting.contains_key(&agent.id)
            && node.waiting.is_empty()
            && !merging.contains(&agent.id)
            && !node.merging
            && index.tasks_by_node.get(&agent.id).into_iter().flatten().all(|id| {
                state.tasks.get(id).is_some_and(|t| t.state.terminal() && !unsettled.tasks.contains(&t.id) && state.same_lifecycle_as(earlier, &t.id))
            })
    }
}

/// The tasks and agents whose reading may differ from the one before it.
#[derive(Default)]
struct Unsettled<'a> {
    tasks: HashSet<&'a TaskId>,
    agents: HashSet<&'a AgentId>,
}

/// What the schedule's runs say of tasks and nodes, shared by every index built while they stay as they are.
#[derive(Clone, Debug, Default, PartialEq)]
struct ScheduleReading {
    scheduled: HashSet<TaskId>,
    failed_launches: HashMap<TaskId, String>,
    titles: ScheduleTitles,
}

/// The inbox as the index lists it, each card with its buttons.
#[doc(hidden)]
pub fn inbox_items(state: &DomainState) -> Vec<InboxItem> {
    ReadIndex::build(state).queued(state).map(Cow::into_owned).collect()
}

/// Whether the latest admission of `task` gave `node` an execution of its own: only the SDK's
/// carry one, `claude --bg` nodes are admitted without.
pub(super) fn admitted_through_sdk(state: &DomainState, task: &TaskId, node: &AgentId) -> bool {
    state.lifecycle_journal.get(task).and_then(|journal| journal.last_of(|record| match record {
        LifecycleRecord::Admitted { node: admitted, execution } => Some(admitted == node && execution.is_some()),
        _ => None,
    })) == Some(true)
}

/// Whether the SDK execution of `task` is connected with something an interrupt stops, and how
/// far stopping its turn went.
fn sdk_stopping(state: &DomainState, task: &TaskId) -> (bool, Option<alondra_domain::TurnStop>) {
    let Ok(lifecycle) = state.lifecycle_of(task) else { return (false, None) };
    if lifecycle.resource() != Some(alondra_domain::ResourceEvidence::Available) {
        return (false, None);
    }
    let interruptible = !matches!(lifecycle.activity(), alondra_domain::ActivityView::None | alondra_domain::ActivityView::Resting);
    (interruptible, lifecycle.turn_stop().filter(|_| lifecycle.activity() == alondra_domain::ActivityView::Working))
}

/// A state read both ways: the index must say what the state answers on demand, card by card and
/// task by task. `read_index_tests` checks it after every command of arbitrary histories.
#[doc(hidden)]
pub fn assert_index_matches(state: &DomainState) {
    for card in state.interactions.values().filter(|card| card.author == super::Author::System || card.system_card == Some(super::SystemCard::Unheard)) {
        if !matches!(card.system_card, Some(super::SystemCard::RefusedCards { .. })) {
            // An outage card also keeps what Claude Code said and whether Alondra retried, and a
            // lost host whether its account was signed out, which their ids never held: only
            // their kind is read from the id.
            let kind = match &card.system_card {
                Some(super::SystemCard::ClaudeOutage { .. }) => Some(super::SystemCard::ClaudeOutage { quiet: false, detail: None, said: None }),
                Some(super::SystemCard::HostLost { .. } | super::SystemCard::SessionNeverStarts { .. } | super::SystemCard::WorktreeUnrecoverable | super::SystemCard::NewSessionCancelled | super::SystemCard::LaunchRefusedAnew { .. }) => Some(super::SystemCard::HostLost { signed_out: false }),
                other => other.clone(),
            };
            assert_eq!(kind, super::SystemCard::of_stored_id(&card.id.0), "Alondra's card {} says what it is as its id does", card.id);
        }
    }
    if let Err(divergence) = state.kept_lifecycles_agree_with_journals() {
        panic!("the lifecycles the domain keeps are the ones its journals replay to: {divergence}");
    }
    for (task, _) in state.lifecycle_journal.iter() {
        let lifecycle = state.lifecycle_of(task).expect("a journal replays");
        let live = !matches!(lifecycle.phase(), alondra_domain::TaskPhase::Unstarted | alondra_domain::TaskPhase::Completed | alondra_domain::TaskPhase::Cancelled);
        assert_eq!(state.live_state(task).is_some(), live, "every live task, and only a live one, is working or waits on someone: {task} in {:?}", lifecycle.phase());
    }
    for task in state.tasks.values() {
        let owed = state.lifecycle_journal.get(&task.id)
            .and_then(|journal| super::replay(&task.id, journal).ok())
            .is_some_and(|lifecycle| lifecycle.post_merge().is_some());
        assert_eq!(task.wrap_up.post_merge_work.is_some(), owed, "the work after the merge {} shows matches what its lifecycle owes", task.id);
    }
    let index = ReadIndex::build(state);
    thread_local! {
        static LAST: std::cell::RefCell<Option<(DomainState, ReadIndex)>> = const { std::cell::RefCell::new(None) };
    }
    LAST.with(|last| {
        let mut last = last.borrow_mut();
        if let Some((earlier, before)) = last.as_ref() {
            assert!(ReadIndex::build_after(state, earlier, before) == index, "the index built on the one of an earlier state is the one built whole");
        }
        *last = Some((state.clone(), index.clone()));
    });
    let ids = |items: &[InboxItem]| -> Vec<InteractionId> {
        items.iter().map(|item| {
            let InboxSubject::Interaction { interaction_id, .. } = &item.subject;
            interaction_id.clone()
        }).collect()
    };
    let orders: Vec<InteractionId> = state.inbox_orders().into_iter()
        .map(|(id, _)| id.strip_prefix("interaction:").expect("inbox ids name their card").into())
        .collect();
    assert_eq!(index.queue(), orders.as_slice(), "the queue's order");
    let inbox: Vec<InboxItem> = orders.iter().map(|id| state.item(&state.interactions[id])).collect();
    let waiting: Vec<InboxItem> = inbox.iter().filter(|item| item.pending).cloned().collect();
    assert_eq!(index.waiting(), waiting.as_slice(), "Waiting for You, with its buttons");
    for item in &waiting {
        let InboxSubject::Interaction { interaction_id, .. } = &item.subject;
        assert_eq!(index.waiting_card(interaction_id), Some(item));
        assert_eq!(index.cards_of(interaction_id), state.pr_cards(item).iter().map(|card| &**card).collect::<Vec<_>>(), "the cards {interaction_id} is shown as");
    }
    let cards: Vec<Cow<InboxItem>> = waiting.iter().flat_map(|item| state.pr_cards(item)).collect();
    assert_eq!(index.cards(), cards.iter().map(|card| &**card).collect::<Vec<_>>(), "Waiting for You, one card per open PR");
    let unread_information = state.interactions.values().filter(|i| {
        i.recipient == Recipient::User
            && matches!(&i.payload, InteractionPayload::Information { read_by } if read_by.is_empty())
            && !matches!(&i.scope, Scope::Task { task_id } if state.tasks.get(task_id).is_some_and(|t| t.archived))
    }).count() as u64;
    let counts = InboxCounts { roots: inbox.len() as u64, pending: waiting.len() as u64, unread_information };
    assert_eq!(index.counts(), &counts, "the counts");
    let snoozed: Vec<_> = inbox.iter().filter_map(|item| {
        let InboxSubject::Interaction { interaction_id, .. } = &item.subject;
        let card = &state.interactions[interaction_id];
        card.snoozed_until.filter(|_| state.open(card)).map(|until| SnoozedCard { card: item.clone(), until })
    }).collect();
    assert_eq!(index.snoozed(), snoozed.as_slice(), "snoozed cards and their return times");
    assert_eq!(index.next_snoozed_until(), snoozed.iter().map(|entry| entry.until).min());
    for (at, entry) in snoozed.iter().enumerate() {
        let InboxSubject::Interaction { interaction_id, .. } = &entry.card.subject;
        assert_eq!(index.snoozed_at.get(interaction_id), Some(&at));
        assert_eq!(index.snoozed_card(interaction_id), Some(entry));
        assert_eq!(index.waiting_card(interaction_id), None);
    }
    let logical_waiting: Vec<_> = inbox.iter().filter(|item| {
        let InboxSubject::Interaction { interaction_id, .. } = &item.subject;
        state.card_waits_for_user(&state.interactions[interaction_id], |task| state.attention(task))
    }).cloned().collect();
    let activity = ActivityCounts::of_tasks(cards.len() as u32, state.tasks.values().filter_map(|task| index.task(&task.id)));
    assert_eq!(index.activity(), activity, "the activity counts");
    assert_eq!(index.mcp_waiting(), state.mcp_waiting().as_slice(), "the tasks that wait for an MCP server");
    let reported: Vec<(TaskId, Vec<McpServerState>)> = state.tasks.values().filter(|task| !task.over())
        .filter_map(|task| Some((task.id.clone(), state.mcp.get(task.agent_id.as_ref()?)?.servers.clone()))).collect();
    let indexed: Vec<(TaskId, Vec<McpServerState>)> = index.mcp_nodes().iter().map(|node| (node.task.clone(), node.servers.clone())).collect();
    assert_eq!(indexed, reported, "the MCP servers each open task's node reported");
    assert_eq!(index.accounts(), state.accounts.as_slice(), "the provider accounts");
    assert_eq!(index.account_logins(), state.account_logins.as_slice(), "the pending provider sign-ins");
    assert_eq!(index.account_usage(), state.account_usage.as_slice(), "the accounts' usage");
    assert_eq!(index.account_reserve, state.account_reserve, "the accounts' reserve");
    assert_eq!(index.account_policy(), state.account_policy, "how work is spread over the accounts");
    assert_eq!(index.account_moves(), state.account_moves, "whether nodes move between accounts");
    let accounts: BTreeSet<_> = state.accounts.iter().map(|account| alondra_core::accounts::AccountKey::new(account.provider, account.id.clone()))
        .chain(state.tasks.values().map(|task| task.account_key())).collect();
    for account in accounts {
        assert_eq!(index.nodes_on_account_key(&account), state.tasks_on_account_key(&account), "the nodes on account {}", account.wire_id());
        if account.provider == alondra_core::accounts::Provider::Claude {
            assert_eq!(index.nodes_on_account(&account.account), state.tasks_on_account(&account.account));
        }
    }
    assert_eq!(index.merge_method, state.merge_method, "the merge method");
    assert_eq!(index.branch_update, state.branch_update, "the branch update");
    for request in state.requests.keys() {
        assert_eq!(index.request_project(request), state.request_project(request), "the project of request {request}");
    }
    let acting: Vec<(TaskId, CardRef)> = state.acting().into_iter().collect();
    assert_eq!(index.acting(), acting.as_slice(), "the cards that act");
    for i in state.interactions.values() {
        let blocked_by = match &i.payload {
            InteractionPayload::Delivery { .. } => state.delivery_blocked_by(i),
            _ => vec![],
        };
        assert_eq!(index.blocked_by(&i.id), blocked_by.as_slice(), "what holds {} back", i.id);
        assert_eq!(index.blocks(&i.id), state.blocked_deliveries(i).as_slice(), "what {} holds back", i.id);
    }
    let cards = |keep: &dyn Fn(&Interaction) -> bool| -> Vec<InteractionId> {
        state.interactions.values().filter(|i| keep(i)).map(|i| i.id.clone()).collect()
    };
    for request in state.requests.keys() {
        let tasks: Vec<TaskId> = state.tasks.values().filter(|t| &t.request_id == request).map(|t| t.id.clone()).collect();
        assert_eq!(index.tasks_of_request(request), tasks.as_slice());
    }
    for (pr, record) in &state.pull_requests {
        let about = cards(&|i| {
            record.is_tracked() && matches!(&i.subject, Some(InteractionSubject::PullRequest { pr_id }) if pr_id == pr)
                || record.is_tracked() && matches!(&i.payload, InteractionPayload::Delivery { targets, .. }
                    if targets.iter().any(|t| matches!(t, DeliveryTarget::PullRequest { pr_id, .. } if pr_id == pr)))
        });
        assert_eq!(index.cards_of_pr(pr), about.as_slice(), "the cards of {pr}");
    }
    for revision in state.document_revisions.keys() {
        let about = cards(&|i| {
            matches!(&i.subject, Some(InteractionSubject::DocumentReview { revision_id, .. }) if revision_id == revision)
                || matches!(&i.payload, InteractionPayload::Delivery { targets, .. }
                    if targets.iter().any(|t| matches!(t, DeliveryTarget::DocumentRevision { revision_id, .. } if revision_id == revision)))
        });
        assert_eq!(index.cards_of_document_revision(revision), about.as_slice(), "the cards of {revision}");
    }
    for t in state.tasks.values() {
        let read = index.task(&t.id).expect("every task is read");
        assert_eq!(index.cards_of_task(&t.id), cards(&|i| i.scope == Scope::Task { task_id: t.id.clone() }).as_slice());
        assert_eq!(read.attention, state.attention(t), "the attention of {}", t.id);
        assert_eq!(read.open_blockers, state.open_blockers(&t.id), "what holds {} back", t.id);
        assert_eq!(read.activity, state.task_activity(t));
        assert_eq!(read.live, state.live_state(&t.id), "what {} is doing", t.id);
        assert_eq!(read.handed_back, state.task_handed_back(&t.id));
        assert_eq!(read.merge_failure, state.task_merge_failure(&t.id));
        let on_task: Vec<InboxItem> = logical_waiting.iter().filter(|item| item.task_id.as_ref() == Some(&t.id)).cloned().collect();
        let answers = || on_task.iter().filter(|item| item.kind != "information");
        assert_eq!(read.waiting, ids(&on_task), "the cards {} waits on", t.id);
        assert_eq!(read.waits_for_user, answers().next().is_some());
        assert_eq!(read.waits_for_review, answers().next().is_some() && answers().all(|item| item.kind == "delivery"));
        let open: Vec<TaskId> = t.dependencies.iter().chain(&t.delivered_dependencies)
            .filter(|id| **id != t.id)
            .filter_map(|id| state.tasks.get(id))
            .filter(|d| !d.state.terminal())
            .map(|d| d.id.clone())
            .collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        assert_eq!(read.open_dependencies, open);
    }
    let mut queued = 0;
    for i in state.interactions.values() {
        assert_eq!(index.item(state, i).as_ref(), &state.item(i), "the card {} with its buttons", i.id);
        assert_eq!(index.group_members(state, i), state.group_members(i), "the questions asked with {}", i.id);
        assert_eq!(index.group_complete(state, i), state.group_complete(i));
        if let Some(at) = index.queue_position(&i.id) {
            assert_eq!(index.queue()[at], i.id);
            queued += 1;
        }
    }
    assert_eq!(queued, index.queue().len(), "every queued card has its place");
    assert_eq!(index.asks_outside_tasks(),
        waiting.iter().any(|item| item.task_id.is_none() && item.kind != "information"));
    for request in state.requests.keys() {
        let snoozed = index.snoozed().iter().map(|entry| &entry.card);
        assert_eq!(index.asks_about(request), index.waiting().iter().chain(snoozed)
            .any(|item| item.task_id.is_none() && item.kind != "information" && item.request_id.as_ref() == Some(request)),
            "whether {request} waits for the user");
    }
    for t in state.tasks.values() {
        let by = |keep: &dyn Fn(&Task) -> bool| -> Vec<TaskId> { state.tasks.values().filter(|o| keep(o)).map(|o| o.id.clone()).collect() };
        assert_eq!(index.reviewers(&t.id), by(&|o| o.blocks.contains(&t.id)).as_slice(), "who reviews {}", t.id);
        assert_eq!(index.dependents(&t.id), by(&|o| o.dependencies.contains(&t.id)).as_slice(), "who depends on {}", t.id);
        let prs: Vec<PrId> = state.pull_requests.values().filter(|pr| pr.task_id == t.id).map(|pr| pr.id.clone()).collect();
        assert_eq!(index.prs_of_task(&t.id), prs.as_slice());
        assert_eq!(index.task_actions(state, &t.id), state.task_actions(&t.id), "the buttons of {}", t.id);
        assert_eq!(index.grant_actions(state, &t.id), state.grant_actions(&t.id), "the Revoke buttons of {}", t.id);
        let runs = || state.schedule.runs.values().filter(|run| run.task_id.as_ref() == Some(&t.id));
        assert_eq!(index.scheduled(&t.id), runs().next().is_some());
        let failed = runs().filter(|run| run.state == ScheduleRunState::Failed).max_by_key(|run| run.finished_at)
            .map(|run| run.error.as_deref().map(str::trim).filter(|error| !error.is_empty()).unwrap_or(""));
        assert_eq!(index.failed_launch(&t.id), failed, "the failed launch of {}", t.id);
    }
    for agent in state.agents.values() {
        let read = index.node(&agent.id).expect("every node is read");
        let all: Vec<TaskId> = state.tasks.values().filter(|t| t.agent_id.as_ref() == Some(&agent.id)).map(|t| t.id.clone()).collect();
        assert_eq!(read.all_tasks, all);
        let name = Some(agent.name.as_str());
        let title = state.schedule.runs.values().find(|run| run.launch.as_ref().is_some_and(|launch| {
            launch.agent_id.as_ref() == Some(&agent.id) || Some(launch.intent.name.as_str()) == name
        })).and_then(|run| run.definition_snapshot.as_ref().map(|snapshot| snapshot.title.clone())
            .or_else(|| state.schedule.schedules.get(&run.schedule_id).map(|schedule| schedule.title.clone())));
        assert_eq!(index.schedule_title(&agent.id, name), title.as_deref(), "the schedule that launched {}", agent.id);
        let mine = || state.tasks.values().filter(|t| t.agent_id.as_ref() == Some(&agent.id) && !t.archived);
        let task = mine().filter(|t| !t.state.terminal()).max_by_key(|t| t.revision).or_else(|| mine().max_by_key(|t| t.revision));
        assert_eq!(index.task_of_node(&agent.id), task.map(|t| &t.id), "the task of {}", agent.id);
        assert_eq!(read.phase, agent.phase);
        assert_eq!(read.tasks, mine().map(|t| t.id.clone()).collect::<Vec<_>>());
        assert_eq!(index.cards_of_node(&agent.id), cards(&|i| i.author == Author::Agent { agent_id: agent.id.clone() }).as_slice());
        let merging = state.merge_authorizations.values().any(|a| a.claimed_by.as_ref() == Some(&agent.id)
            && matches!(a.attempt, MergeAttemptState::Claimed | MergeAttemptState::Uncertain)
            && state.pull_requests.get(&a.pr_id).is_some_and(|pr| pr.state == PrState::Open));
        assert_eq!(read.merging, merging, "whether {} merges", agent.id);
        let through_sdk = task.is_some_and(|t| {
            let admissions = state.lifecycle_journal[&t.id].iter().filter_map(|record| match record {
                LifecycleRecord::Admitted { node, execution } => Some((node, execution)),
                _ => None,
            });
            admissions.last().is_some_and(|(node, execution)| {
                *node == agent.id && execution.as_ref().is_some_and(|identity| identity.host != alondra_domain::CLAUDE_BG_HOST)
            })
        });
        assert_eq!(read.through_sdk, through_sdk, "whether {} runs through the SDK", agent.id);
        let interrupt = CommandEnvelope { protocol_version: crate::PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(),
            command_id: "index-check".into(), expected_revision: state.revision, command: Command::InterruptTurn { agent_id: agent.id.clone() } };
        let guarded = state.guard(&Actor::System, &interrupt);
        assert_eq!(read.sdk_interruptible, through_sdk && guarded.is_ok(),
            "whether {} offers Interrupt exactly when its guard lets it: {guarded:?}", agent.id);
        let force_stop = CommandEnvelope { protocol_version: crate::PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(),
            command_id: "index-check".into(), expected_revision: state.revision, command: Command::ForceStopTurn { agent_id: agent.id.clone() } };
        assert_eq!(read.sdk_turn_stop == Some(alondra_domain::TurnStop::InterruptAccepted), through_sdk && state.guard(&Actor::System, &force_stop).is_ok(),
            "whether {} offers to force its turn to stop exactly when its guard lets it", agent.id);
        let stop = through_sdk.then(|| task.and_then(|t| {
            let lifecycle = replay(&t.id, &state.lifecycle_journal[&t.id]).unwrap();
            (lifecycle.resource() == Some(alondra_domain::ResourceEvidence::Available) && lifecycle.activity() == alondra_domain::ActivityView::Working)
                .then(|| lifecycle.turn_stop()).flatten()
        })).flatten();
        assert_eq!(read.sdk_turn_stop, stop, "how far stopping the turn of {} went", agent.id);
        let asking: Vec<InboxItem> = logical_waiting.iter().filter(|item| item.agent_id.as_ref() == Some(&agent.id)).cloned().collect();
        assert_eq!(read.waiting, ids(&asking));
        let work = state.tasks.values().filter(|t| t.agent_id.as_ref() == Some(&agent.id) && !t.state.terminal())
            .find_map(|t| t.wrap_up.post_merge_work.as_ref().map(|work| work.reason.clone()));
        assert_eq!(read.post_merge_work, work);
    }
}
