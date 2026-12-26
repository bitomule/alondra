// implements: task-flow
//! The user's own edit of a task's specs: saved in Alondra, then applied or discarded. Applying it
//! while the plan waits changes the proposal; once the plan is approved it is one more change of
//! the approved specs, approved by the user, and takes back a validation or delivery under way.
use super::*;
use alondra_domain_model::specs::{self, AmendmentState, EditReading, EditedFile, SavedSpecFile, SpecAmendment, SpecCheck, SpecContent, SpecDraft, SpecFiles, UserChange, UserSpecEdit, MAX_EDITED_FILE_BYTES, MAX_EDIT_FILES, MAX_SPEC_FILES};
use alondra_domain_model::{stage_input, ExecutionRole, HandoverCause, RoundState, StageHandover, ValidationState};

const ENDED: &str = "This task has ended: its specs can only be read";
const GONE: &str = "This edit was already applied or discarded";
const EDITED_ELSEWHERE: &str = "This edit changed in another terminal";
const STOPPED: &str = "The user edited the specs: this round ends without a verdict";
const WITHDRAWN: &str = "The user edited the specs, so your delivery was withdrawn. Alondra tells you what changed; make the code, its tests and their marks follow, then deliver again.";

fn editor(domain: &DomainState, actor: &Actor, task_id: &TaskId) -> Result<String> {
    let Actor::User { user_id } = actor else {
        return fail("forbidden", "Only the user edits the specs");
    };
    if domain.task(task_id)?.over() {
        return refuse("task_not_active", "task_id", ENDED);
    }
    Ok(user_id.clone())
}

fn unread<T>() -> Result<T> {
    refuse("worktree_unreadable", "task_id", "Alondra could not read the task's specs: try again")
}

/// Saves files of the user's edit over the version `expected`. A file saved with the text the
/// task's specs hold leaves the edit, and an edit with no file is none.
#[allow(clippy::too_many_arguments)]
pub(crate) fn save_spec_edit(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, expected: Option<Revision>, files: &[SavedSpecFile], at: u64, reading: &EditReading) -> Result<()> {
    let user_id = editor(domain, actor, task_id)?;
    let specs = &domain.tasks[task_id].specs;
    let Some(dirs) = specs.dirs().filter(|dirs| dirs.probata) else {
        return refuse("no_specs", "task_id", "This task has no specs to edit");
    };
    if specs.edit.as_ref().map(|edit| edit.version) != expected {
        return refuse("stale_edit", "expected", EDITED_ELSEWHERE);
    }
    let mut kept = specs.edit.as_ref().map(|edit| edit.files.clone()).unwrap_or_default();
    for file in files {
        if !dirs.editable(&file.path) {
            return refuse("invalid_input", "files", "Only the files Probata reads as specs are edited");
        }
        if file.text.len() > MAX_EDITED_FILE_BYTES {
            return refuse("invalid_input", "files", "A file edited here holds at most 128 KiB");
        }
        let Some(held) = reading.held.get(&file.path) else { return unread() };
        if held.as_deref() == Some(file.text.as_str()) {
            kept.remove(&file.path);
            continue;
        }
        let from = file.from.clone()
            .or_else(|| kept.get(&file.path).map(|known| known.from.clone()))
            .unwrap_or_else(|| specs::fingerprint_of(held.as_deref().map(str::as_bytes)));
        kept.insert(file.path.clone(), EditedFile { text: file.text.clone(), from });
    }
    if kept.len() > MAX_EDIT_FILES {
        return refuse("invalid_input", "files", &format!("An edit changes at most {MAX_EDIT_FILES} files"));
    }
    let version = domain.revision + 1;
    domain.tasks.get_mut(task_id).expect("read above").specs.edit =
        (!kept.is_empty()).then_some(UserSpecEdit { version, files: kept, user_id, saved_at: at });
    Ok(())
}

pub(crate) fn discard_spec_edit(domain: &mut DomainState, actor: &Actor, task_id: &TaskId) -> Result<()> {
    editor(domain, actor, task_id)?;
    if domain.tasks[task_id].specs.edit.is_none() {
        return refuse("edit_gone", "task_id", GONE);
    }
    domain.tasks.get_mut(task_id).expect("read above").specs.edit = None;
    Ok(())
}

/// Why the edit cannot be applied while the task is where it is: there is never more than one
/// change of specs to decide, and a merge under way is not taken back.
fn not_now(domain: &DomainState, task_id: &TaskId) -> Result<()> {
    let specs = &domain.tasks[task_id].specs;
    let orphans = orphaned_proposals(domain, task_id);
    if specs.amendments.iter().any(|a| a.state == AmendmentState::Proposed && !orphans.contains(&a.id)) {
        return refuse("spec_change_pending", "task_id", "Answer first the change of the specs the agent proposed");
    }
    if specs.requested().is_some() {
        return refuse("spec_change_pending", "task_id", "The agent is preparing a change of these specs: answer it first");
    }
    if specs.approved.is_none() && specs.draft.is_some() && domain.open_plan_card(task_id).is_none() {
        return refuse("plan_changing", "task_id", "The agent is changing the plan: apply your edit when the new one arrives");
    }
    let merging = domain.merge_authorizations.values().any(|a| {
        a.task_id == *task_id
            && matches!(a.attempt, MergeAttemptState::Claimed | MergeAttemptState::Uncertain)
            && domain.pull_requests.get(&a.pr_id).is_some_and(|pr| pr.state == PrState::Open && pr.head == a.head)
    });
    if merging {
        return refuse("merge_in_progress", "task_id", "A pull request of this task is being merged");
    }
    Ok(())
}

/// The edit is refused when a file it changes is no longer the one it started from.
fn changed_underneath(edit: &UserSpecEdit, reading: &EditReading) -> Result<()> {
    let mut changed = vec![];
    for (path, file) in &edit.files {
        let Some(held) = reading.held.get(path) else { return unread() };
        if specs::fingerprint_of(held.as_deref().map(str::as_bytes)) != file.from {
            changed.push(path.as_str());
        }
    }
    if changed.is_empty() {
        return Ok(());
    }
    refuse("stale_specs", "task_id", &format!("{} changed since your edit began. Your text is still saved", changed.join(", ")))
}

pub(crate) fn apply_spec_edit(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, expected: Revision, reading: &EditReading,
    effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    let user_id = editor(domain, actor, task_id)?;
    let Some(edit) = domain.tasks[task_id].specs.edit.clone() else {
        return refuse("edit_gone", "task_id", GONE);
    };
    if edit.version != expected {
        return refuse("stale_edit", "expected", EDITED_ELSEWHERE);
    }
    not_now(domain, task_id)?;
    changed_underneath(&edit, reading)?;
    if !reading.check.clean() {
        return refuse("specs_unreadable", "task_id", &format!("Probata cannot read your edit:\n{}", reading.check.summary()));
    }
    let proposed = domain.tasks[task_id].specs.draft.clone().filter(|_| domain.open_plan_card(task_id).is_some());
    if let Some(draft) = proposed {
        return change_the_proposal(domain, task_id, &edit, draft, &reading.check);
    }
    if domain.tasks[task_id].specs.approved.is_none() {
        return refuse("no_specs", "task_id", "This task has no specs to edit");
    }
    change_the_approved(domain, task_id, &edit, reading, user_id, effects, lifecycles)
}

fn change_the_proposal(domain: &mut DomainState, task_id: &TaskId, edit: &UserSpecEdit, draft: SpecDraft, check: &SpecCheck) -> Result<()> {
    let mut files = draft.files;
    files.extend(edit.changes());
    if files.len() > MAX_SPEC_FILES {
        return refuse("invalid_input", "files", &format!("A proposal changes at most {MAX_SPEC_FILES} files"));
    }
    let revision = domain.revision + 1;
    let specs = &mut domain.tasks.get_mut(task_id).expect("active").specs;
    specs.settings = None;
    specs.edit = None;
    specs.draft = Some(SpecDraft { level: draft.level, files, check: check.clone(), revision, summary: draft.summary, edited: true });
    mark_orphans_of_the_proposal(domain, task_id);
    Ok(())
}

fn change_the_approved(domain: &mut DomainState, task_id: &TaskId, edit: &UserSpecEdit, reading: &EditReading, user_id: String,
    effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    let files = specs::accepted(&edit.changes(), &reading.check.dirs);
    let before: SpecFiles = edit.files.keys()
        .map(|path| (path.clone(), reading.held.get(path).cloned().flatten().map(SpecContent::Text)))
        .collect();
    let change = UserChange { user_id, changes: specs::edit_changes(&reading.check, &files) };
    let told = change.told();
    let orphans = orphaned_proposals(domain, task_id);
    let task = domain.tasks.get_mut(task_id).expect("active");
    for amendment in task.specs.amendments.iter_mut().filter(|a| orphans.contains(&a.id)) {
        amendment.state = AmendmentState::Rejected;
    }
    let next = task.specs.amendments.iter().filter_map(|a| a.id.strip_prefix('a')?.parse::<u64>().ok()).max().unwrap_or(0) + 1;
    let check = SpecCheck { before: before.clone(), ..reading.check.clone() };
    task.specs.approved.as_mut().expect("checked above").merge(&files, &check, &reading.check.before);
    task.specs.amended(SpecAmendment {
        id: format!("a{next}"), reason: "The user edited the specs".into(), state: AmendmentState::Approved, files, before,
        check: Some(Box::new(reading.check.clone())), card: None, words: None, summary: None, by_user: Some(change),
    });
    task.specs.edit = None;
    take_work_back(domain, task_id, effects, lifecycles)?;
    let task = &domain.tasks[task_id];
    if !task.specs.due().is_empty() || packet_tells(task) {
        return Ok(());
    }
    tell(domain, task_id, told, lifecycles)
}

/// Work being validated or delivered was checked against the specs before the edit: the round
/// ends without a verdict, the delivery and its merge authorizations are withdrawn, and the task
/// goes back to the agent that implements it.
fn take_work_back(domain: &mut DomainState, task_id: &TaskId, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    let task = &domain.tasks[task_id];
    let question = task.validation.exhausted.clone();
    let checking = task.validation.current().is_some_and(|round| round.state.open());
    let delivery = task.final_presentation.as_ref().and_then(|id| domain.interactions.get(id))
        .filter(|p| !p.withdrawn && !domain.settled(task, p) && matches!(p.payload, InteractionPayload::Delivery { is_final: true, .. }))
        .map(|p| p.id.clone());
    if question.is_none() && !checking && delivery.is_none() {
        return Ok(());
    }
    if let Some(card) = &question {
        domain.retire(card);
    }
    let task = domain.tasks.get_mut(task_id).expect("active");
    if question.is_some() {
        task.validation.exhausted = None;
        task.validation.failed = 0;
    }
    if let Some(round) = task.validation.current_mut().filter(|round| round.state.open()) {
        round.state = RoundState::Stopped;
        for item in round.items.iter_mut().filter(|item| item.state == ValidationState::Running) {
            item.state = ValidationState::Incomplete;
            item.reason = Some(STOPPED.into());
        }
        round.findings = Some(STOPPED.into());
    }
    let staged = task.stages.staged;
    let hands_over = staged && task.stages.role() != Some(ExecutionRole::Author);
    if hands_over {
        task.stages.handover = Some(StageHandover { to: ExecutionRole::Implementer, cause: HandoverCause::SpecsEdited, transition: None, attempts: 0, refused: false });
    }
    if let Some(delivery) = delivery {
        domain.invalidate(task_id);
        domain.retire(&delivery);
        let text = if staged { stage_input(ExecutionRole::Implementer) } else { WITHDRAWN.to_owned() };
        let told = domain.hand_back(task_id, &delivery, text, lifecycles)?;
        if let Some(agent_id) = domain.tasks[task_id].agent_id.clone().filter(|_| !told) {
            effects.push(DomainEffect::NotifyAgent { agent_id, task_id: Some(task_id.clone()), interaction_id: None, message: WITHDRAWN.into() });
        }
        return Ok(());
    }
    if !hands_over {
        return Ok(());
    }
    let input = domain.next_input(task_id);
    domain.decide(lifecycles, task_id, LifecycleRecord::Told { input, text: Some(stage_input(ExecutionRole::Implementer)), answers: None })
}

/// Takes a delivery as good and discards the user's edit, in one step.
pub(crate) fn take_discarding_spec_edit(domain: &mut DomainState, actor: &Actor, take: &Command,
    effects: &mut Vec<DomainEffect>, created: &mut Vec<String>, lifecycles: &mut Lifecycles) -> Result<()> {
    user(actor)?;
    let card = match take.taken() {
        Command::AcceptDelivery { presentation_id, .. }
        | Command::DecideProposedPlan { presentation_id, .. }
        | Command::AuthorizeMerge { presentation_id, .. } => presentation_id,
        _ => return refuse("not_a_take", "take", "An edit of the specs is discarded this way only by taking a delivery as good"),
    };
    let Scope::Task { task_id } = domain.interaction(card)?.scope.clone() else {
        return refuse("not_found", "take", "This card belongs to no task");
    };
    domain.active(&task_id)?;
    domain.tasks.get_mut(&task_id).expect("active").specs.edit = None;
    apply(domain, actor, take, effects, created, lifecycles)
}

/// Taking a delivery as good while an edit waits is refused: it is applied, or discarded on purpose.
pub(crate) fn spec_edit_refusal(domain: &DomainState, task_id: &TaskId) -> Result<()> {
    if domain.tasks.get(task_id).is_some_and(|task| task.specs.edit.is_some()) {
        return fail("edit_unapplied", "Your edit of the specs is not applied");
    }
    Ok(())
}

pub(crate) fn drop_spec_edits_of_ended_tasks(domain: &mut DomainState) {
    let ended: Vec<TaskId> = domain.tasks.values().filter(|task| task.over() && task.specs.edit.is_some()).map(|task| task.id.clone()).collect();
    for id in ended {
        if let Some(task) = domain.tasks.get_mut(&id) {
            task.specs.edit = None;
        }
    }
}
