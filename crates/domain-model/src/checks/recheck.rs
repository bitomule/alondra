//! What the check of a command's result reads again: the entries the command wrote, and those
//! whose check reads one it wrote. Everything else passed the check of the state before, and its
//! check reads only what did not change, so it passes again.
use super::*;

/// The entries of a state to check again after a change. A change that removes an entry, or that
/// reaches what few commands change (the documents, the plans and holds, the tasks let go of to
/// disk), is checked whole instead.
#[derive(Debug, Default)]
pub(crate) struct Recheck {
    pub tasks: BTreeSet<TaskId>,
    pub requests: BTreeSet<RequestId>,
    pub agents: BTreeSet<AgentId>,
    pub prs: BTreeSet<PrId>,
    pub interactions: BTreeSet<InteractionId>,
    pub authorizations: BTreeSet<AuthorizationId>,
    pub checklists: BTreeSet<TaskId>,
    pub marks: BTreeSet<InteractionId>,
    pub schedule: bool,
    pub dependencies: bool,
    pub absorptions: bool,
}

/// The entries of `map`, or only those whose keys `only` holds.
pub(crate) fn chosen<'a, K: Ord, V>(map: &'a PersistentMap<K, V>, only: Option<&'a BTreeSet<K>>) -> Box<dyn Iterator<Item = (&'a K, &'a V)> + 'a> {
    match only {
        None => Box::new(map.iter()),
        Some(keys) => Box::new(keys.iter().filter_map(|key| map.get_key_value(key))),
    }
}

/// The keys `now` wrote since `earlier`, or none when it removed any.
fn written<K: Ord + Clone, V: PartialEq>(now: &PersistentMap<K, V>, earlier: &PersistentMap<K, V>) -> Option<BTreeSet<K>> {
    let changes = now.changes_from(earlier);
    changes.removed.is_empty().then(|| changes.changed.into_iter().cloned().collect())
}

fn task_of(card: &Interaction) -> Option<&TaskId> {
    match &card.scope {
        Scope::Task { task_id } => Some(task_id),
        Scope::Orchestrator { .. } => None,
    }
}

impl DomainState {
    /// What to check again in this state, made from `earlier`, or none to check it whole.
    pub(crate) fn recheck(&self, earlier: &DomainState) -> Option<Recheck> {
        if self.data_epoch != earlier.data_epoch
            || self.orchestrator_generation != earlier.orchestrator_generation
            || self.task_absorptions != earlier.task_absorptions
            || self.documents != earlier.documents
            || self.document_revisions != earlier.document_revisions
            || self.document_reviews != earlier.document_reviews
            || self.holds != earlier.holds
            || self.request_plans != earlier.request_plans
            || !self.ended_details.releases_the_same_as(&earlier.ended_details)
        {
            return None;
        }
        let tasks = written(&self.tasks, &earlier.tasks)?;
        let prs = written(&self.pull_requests, &earlier.pull_requests)?;
        let history = written(&self.pr_task_history, &earlier.pr_task_history)?;
        let cards = written(&self.interactions, &earlier.interactions)?;
        let mut recheck = Recheck {
            requests: written(&self.requests, &earlier.requests)?,
            agents: written(&self.agents, &earlier.agents)?,
            authorizations: written(&self.merge_authorizations, &earlier.merge_authorizations)?,
            checklists: written(&self.checklists, &earlier.checklists)?,
            marks: written(&self.checklist_marks, &earlier.checklist_marks)?,
            schedule: self.schedule != earlier.schedule,
            dependencies: tasks.iter().any(|id| earlier.tasks.get(id).is_none_or(|before| {
                let now = &self.tasks[id];
                before.dependencies != now.dependencies
                    || before.waiting_for_tasks != now.waiting_for_tasks
                    || before.ended_task_waits.keys().ne(now.ended_task_waits.keys())
                    || before.delivered_dependencies != now.delivered_dependencies
                    || before.stack.as_ref().map(|s| &s.upstream_task) != now.stack.as_ref().map(|s| &s.upstream_task)
            })),
            absorptions: !self.task_absorptions.is_empty() && tasks.iter().any(|id| earlier.tasks.get(id).is_none_or(|before| {
                let now = &self.tasks[id];
                before.continues != now.continues || before.cancelled() != now.cancelled()
            })),
            ..Recheck::default()
        };
        // The tasks whose check reads a task, pull request or card the change wrote.
        let mut reread = tasks.clone();
        for id in &prs {
            reread.extend(self.pull_requests.get(id).map(|pr| pr.task_id.clone()));
            reread.extend(earlier.pull_requests.get(id).map(|pr| pr.task_id.clone()));
        }
        for id in &history {
            reread.extend(self.pr_task_history.get(id).into_iter().flatten().cloned());
            reread.extend(earlier.pr_task_history.get(id).into_iter().flatten().cloned());
        }
        for id in &cards {
            reread.extend(self.interactions.get(id).and_then(task_of).cloned());
            reread.extend(earlier.interactions.get(id).and_then(task_of).cloned());
        }
        let stacked: Vec<TaskId> = self.tasks.values()
            .filter(|t| t.stack.as_ref().is_some_and(|s| reread.contains(&s.upstream_task)))
            .map(|t| t.id.clone())
            .collect();
        reread.extend(stacked);
        // The pull requests whose check reads one of those tasks or a pull request the change wrote.
        let mut prs_reread: BTreeSet<PrId> = prs.iter().chain(&history).cloned().collect();
        for id in &reread {
            for task in [self.tasks.get(id), earlier.tasks.get(id)].into_iter().flatten() {
                prs_reread.extend(task.pr_ids().cloned());
            }
        }
        let of_reread: Vec<PrId> = self.pull_requests.values()
            .filter(|pr| reread.contains(&pr.task_id) || matches!(&pr.tracking, PrTracking::Superseded { by } if prs_reread.contains(by) || prs.contains(by)))
            .map(|pr| pr.id.clone())
            .collect();
        prs_reread.extend(of_reread);
        // The cards of those tasks, which read their task and its pull requests.
        recheck.interactions = cards.clone();
        recheck.interactions.extend(self.interactions.values().filter(|card| task_of(card).is_some_and(|task| reread.contains(task))).map(|card| card.id.clone()));
        let reads_a_card = |card: &InteractionId| recheck.interactions.contains(card);
        let authorizations: Vec<AuthorizationId> = self.merge_authorizations.values()
            .filter(|a| reread.contains(&a.task_id) || prs_reread.contains(&a.pr_id) || reads_a_card(&a.presentation_id))
            .map(|a| a.id.clone())
            .collect();
        let checklists: Vec<TaskId> = self.checklists.iter()
            .filter(|(task, checklist)| reread.contains(*task) || reads_a_card(&checklist.plan))
            .map(|(task, _)| task.clone())
            .collect();
        let marks: Vec<InteractionId> = self.checklist_marks.keys().filter(|card| reads_a_card(card)).cloned().collect();
        recheck.authorizations.extend(authorizations);
        recheck.checklists.extend(checklists);
        recheck.marks.extend(marks);
        recheck.tasks = reread;
        recheck.prs = prs_reread;
        Some(recheck)
    }
}
