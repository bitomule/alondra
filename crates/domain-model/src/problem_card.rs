// implements: problem-cards
// implements: problem-cards/one-card/folded-card-closes-with-a-host
//! One breakdown of a task leaves the user one card: while a card says the task cannot start, the
//! card that says its session stopped is folded into it, still held by the task's records.

use super::*;

impl DomainState {
    /// A card about a stopped session that the card of the task's start problem stands for.
    pub fn folded_into_start_problem(&self, card: &Interaction) -> bool {
        card.author == Author::System
            && retakes(card)
            && matches!(&card.scope, Scope::Task { task_id } if self.open_start_problem(task_id).is_some())
    }
}
