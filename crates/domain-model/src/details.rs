//! What a done or cancelled task lets go of in memory: its cards that no longer wait, its
//! validation, its specs and its stages. The store keeps them; whoever needs them reads them back.
use crate::{DomainError, DomainState, Interaction, Scope, Task, TaskSpecs, TaskStages, TaskValidation};
use alondra_foundation::{InteractionId, TaskId};
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::Arc;

/// A task's details as the store keeps them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskDetails {
    pub cards: Vec<Interaction>,
    pub stages: TaskStages,
    pub specs: TaskSpecs,
    pub validation: TaskValidation,
}

/// Where the details an ended task let go of are read back from: the store that kept them.
pub trait DetailsSource: Send + Sync {
    /// `task`'s cards, stages, specs and validation, as a load of the domain would read them.
    fn read(&self, task: &TaskId) -> Result<TaskDetails, DomainError>;
    /// The tasks whose cards are among `cards`, for the cards the store keeps.
    fn tasks_of_cards(&self, cards: &[InteractionId]) -> Result<BTreeSet<TaskId>, DomainError>;
}

/// The ended tasks whose details are on disk only, and the store they are read back from.
#[derive(Clone, Default)]
pub struct EndedDetails {
    released: crate::PersistentMap<TaskId, ()>,
    source: Option<Arc<dyn DetailsSource>>,
}

impl EndedDetails {
    pub fn read_from(&mut self, source: Arc<dyn DetailsSource>) {
        self.source = Some(source);
    }
    pub fn can_release(&self) -> bool {
        self.source.is_some()
    }
    /// Whether both have let go of the same tasks.
    pub fn releases_the_same_as(&self, other: &EndedDetails) -> bool {
        self.released == other.released
    }
    pub fn is_released(&self, task: &TaskId) -> bool {
        self.released.contains_key(task)
    }
    pub fn released(&self) -> impl Iterator<Item = &TaskId> {
        self.released.keys()
    }
    pub fn tasks_of_cards(&self, cards: &[InteractionId]) -> Result<BTreeSet<TaskId>, DomainError> {
        match &self.source {
            Some(source) if !self.released.is_empty() && !cards.is_empty() => source.tasks_of_cards(cards),
            _ => Ok(BTreeSet::new()),
        }
    }
    fn read(&self, task: &TaskId) -> Result<TaskDetails, DomainError> {
        let source = self.source.as_ref().ok_or_else(|| DomainError::new("task_details", format!("The details of task {task} were released and have no store to be read from")))?;
        source.read(task)
    }
}

impl PartialEq for EndedDetails {
    fn eq(&self, other: &Self) -> bool {
        self.released == other.released
    }
}

impl Eq for EndedDetails {}

impl std::fmt::Debug for EndedDetails {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_set().entries(self.released.keys()).finish()
    }
}

impl DomainState {
    /// Whether `task` has ended for good: done, or cancelled with nothing left to wind down.
    fn ended_for_good(task: &Task) -> bool {
        task.state.terminal() && !Self::winding_down(task)
    }

    /// A card an ended task keeps in memory: one that still waits for someone, or a decision a
    /// plan review of its dependents is about.
    fn kept_after_end(&self, task: &Task, card: &Interaction) -> bool {
        !task.archived && self.open(card)
            || self.plan_reviews.contains_key(&card.id)
            || self.plan_reviews.values().any(|review| review.decisions.contains(&card.id))
    }

    /// Lets go of the details of the ended tasks among `tasks` (every task when `None`) that are
    /// still in memory: its cards that no longer wait, its validation, specs and stages. A card of
    /// an already released task that stopped waiting goes too. Only for a state with a store to
    /// read them back from.
    pub fn release_ended_details(&mut self, tasks: Option<&BTreeSet<TaskId>>) {
        if !self.ended_details.can_release() {
            return;
        }
        let ended: BTreeSet<TaskId> = match tasks {
            Some(tasks) => tasks.iter().filter(|id| self.tasks.get(*id).is_some_and(Self::ended_for_good)).cloned().collect(),
            None => self.tasks.values().filter(|task| Self::ended_for_good(task)).map(|task| task.id.clone()).collect(),
        };
        if ended.is_empty() {
            return;
        }
        let gone: Vec<InteractionId> = self.interactions.values()
            .filter(|card| matches!(&card.scope, Scope::Task { task_id } if ended.contains(task_id)
                && !self.kept_after_end(&self.tasks[task_id], card)))
            .map(|card| card.id.clone())
            .collect();
        for card in &gone {
            self.interactions.remove(card);
        }
        for id in ended {
            let Some(task) = self.tasks.get_mut(&id) else { continue };
            task.stages = TaskStages::default();
            task.specs = TaskSpecs::default();
            task.validation = TaskValidation::default();
            self.ended_details.released.insert(id, ());
        }
    }

    /// Reads `task`'s released details back into memory; nothing to do when they are there.
    pub fn restore_details(&mut self, task: &TaskId) -> Result<(), DomainError> {
        if !self.ended_details.is_released(task) {
            return Ok(());
        }
        let details = self.ended_details.read(task)?;
        let held = self.tasks.get_mut(task).ok_or_else(|| DomainError::new("not_found", format!("Task {task} not found")))?;
        held.stages = details.stages;
        held.specs = details.specs;
        held.validation = details.validation;
        for card in details.cards {
            self.interactions.insert(card.id.clone(), card);
        }
        self.ended_details.released.remove(task);
        Ok(())
    }

    /// This state with the details of `tasks` in memory: itself when none of them was released.
    pub fn with_details_of<'t>(&self, tasks: impl IntoIterator<Item = &'t TaskId>) -> Result<Cow<'_, DomainState>, DomainError> {
        let released: Vec<&TaskId> = tasks.into_iter().filter(|task| self.ended_details.is_released(task)).collect();
        if released.is_empty() {
            return Ok(Cow::Borrowed(self));
        }
        let mut whole = self.clone();
        for task in released {
            whole.restore_details(task)?;
        }
        Ok(Cow::Owned(whole))
    }

    /// The tasks whose details a reader of `tasks` may need besides theirs: the tasks each
    /// continues (and the ones those continue), depends on, waits for, blocks or stacks on, and the task
    /// whose card holds the plan it implements.
    pub fn related_tasks(&self, tasks: &BTreeSet<TaskId>) -> Result<BTreeSet<TaskId>, DomainError> {
        let mut related = tasks.clone();
        for id in tasks {
            let Some(task) = self.tasks.get(id) else { continue };
            related.extend(task.dependencies.iter()
                .chain(&task.waiting_for_tasks)
                .chain(&task.delivered_dependencies)
                .chain(task.ended_task_waits.keys())
                .chain(&task.blocks)
                .chain(task.stack.as_ref().map(|stack| &stack.upstream_task))
                .chain(self.request_plans.get(&task.request_id).map(|approved| &approved.task_id))
                .cloned());
            if let Some(checklist) = self.checklists.get(id) {
                related.extend(self.task_of_card(&checklist.plan)?);
            }
            let mut source = task.continues.clone();
            while let Some(earlier) = source.filter(|earlier| related.insert(earlier.clone())) {
                source = self.tasks.get(&earlier).and_then(|t| t.continues.clone());
            }
        }
        Ok(related)
    }

    /// This state with the details in memory of `task` and of every task a reader of it may need.
    pub fn with_details_for(&self, task: &TaskId) -> Result<Cow<'_, DomainState>, DomainError> {
        let related = self.related_tasks(&BTreeSet::from([task.clone()]))?;
        self.with_details_of(&related)
    }

    /// Whether `card` is missing from memory because its ended task let go of it. Nothing removes
    /// a card otherwise, so a card some relation names and memory lacks is on disk.
    pub fn card_released(&self, card: &InteractionId) -> bool {
        !self.ended_details.released.is_empty() && !self.interactions.contains_key(card)
    }

    /// This state with `card` in memory, read back with its released task when it left.
    pub fn with_card(&self, card: &InteractionId) -> Result<Cow<'_, DomainState>, DomainError> {
        if !self.card_released(card) {
            return Ok(Cow::Borrowed(self));
        }
        let task = self.task_of_card(card)?;
        self.with_details_of(task.as_ref())
    }

    /// The task card `card` belongs to, whether it is in memory or on disk with its released task.
    pub fn task_of_card(&self, card: &InteractionId) -> Result<Option<TaskId>, DomainError> {
        if let Some(found) = self.interactions.get(card) {
            return Ok(match &found.scope {
                Scope::Task { task_id } => Some(task_id.clone()),
                _ => None,
            });
        }
        Ok(self.ended_details.tasks_of_cards(std::slice::from_ref(card))?.into_iter().next())
    }
}
