use super::*;

pub fn validate_absorptions(domain: &DomainState) -> Result<()> {
    fn visit(state: &DomainState, id: &TaskId, visiting: &mut BTreeSet<TaskId>, checked: &mut BTreeSet<TaskId>) -> Result<()> {
        if checked.contains(id) { return Ok(()); }
        if !visiting.insert(id.clone()) {
            return refuse("absorption_cycle", "into_task", "A task absorption cannot form a cycle");
        }
        for next in outcome_successors(state, state.task(id)?) {
            visit(state, &next.id, visiting, checked)?;
        }
        visiting.remove(id);
        checked.insert(id.clone());
        Ok(())
    }
    let mut checked = BTreeSet::new();
    for (source, destination) in &domain.task_absorptions {
        if !domain.task(source)?.cancelled() {
            return refuse("invalid_absorption", "task_id", "An absorbed task must be cancelled");
        }
        domain.task(destination)?;
        visit(domain, source, &mut BTreeSet::new(), &mut checked)?;
    }
    Ok(())
}

fn outcome_successors<'a>(domain: &'a DomainState, task: &'a Task) -> Vec<&'a Task> {
    domain.task_absorptions.get(&task.id).and_then(|id| domain.tasks.get(id)).into_iter()
        .chain(domain.tasks.values().filter(|next| next.continues.as_ref() == Some(&task.id))).collect()
}

pub fn outcome_tasks<'a>(domain: &'a DomainState, task: &'a Task) -> Vec<&'a Task> {
    let mut pending = vec![task];
    let mut leaves = Vec::new();
    let mut seen = BTreeSet::new();
    while let Some(current) = pending.pop() {
        if !seen.insert(&current.id) { continue; }
        let next = outcome_successors(domain, current);
        if next.is_empty() || !current.over() { leaves.push(current); }
        pending.extend(next);
    }
    leaves.sort_by(|a, b| a.id.cmp(&b.id));
    leaves
}

