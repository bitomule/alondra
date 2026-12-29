// implements: spec-decisions
use super::*;
use alondra_domain_model::spec_card::{self, SpecCard, AMENDMENT_PREFIX, DECISION_PREFIX};
use alondra_domain_model::specs::{self, AmendmentState, DecisionAnswer, DecisionFields, DecisionVerdict, ProposedDecision, SpecAmendment, SpecCheck, SpecDraft, SpecFile, SpecFiles, SpecLevel, SpecMode, SpecProblem, MAX_SPEC_REASON};
use alondra_domain_model::spec_summary::SpecSummary;
use alondra_domain_model::{stage_input, ExecutionRole, HandoverCause, RoleTool, StageHandover};

pub(crate) fn proposal_files(level: SpecLevel, files: &[SpecFile]) -> Result<SpecFiles> {
    specs::proposal(level, files).map_err(|(field, message)| refusal("invalid_input", &field, &message))
}
/// What the engine found wrong in the worktree with a proposal over it, as a refusal.
pub(crate) fn check_refusal(check: &SpecCheck) -> Result<()> {
    match check.mode {
        SpecMode::Off => refuse("specs_disabled", "files", SPECS_OFF),
        SpecMode::Unreadable => refuse("spec_settings_unreadable", "files", &format!(
            "The project's alondra.toml cannot be read, so no spec can be proposed or approved until it is fixed:\n{}", check.summary())),
        _ if !check.problems.is_empty() => refuse("specs_unreadable", "files", &format!(
            "The engine cannot read the specs with this proposal; fix each problem and send the whole proposal again:\n{}", check.summary())),
        _ => Ok(()),
    }
}
/// The author of a task in stages, or the agent of a task without them, proposes the specs that go
/// with its plan: the plan's card shows them, the user edits them there, and approving the plan
/// approves this exact set.
pub(crate) fn propose_specs(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, level: SpecLevel, files: &[SpecFile], check: &SpecCheck, summary: Option<&SpecSummary>) -> Result<()> {
    role_allows(domain, actor, task_id, RoleTool::ProposeSpecs)?;
    let task = domain.assigned(actor, task_id)?;
    if task.specs.approved.as_ref().is_some_and(|approved| domain.holds.get(&approved.card) == Some(&Hold::Plan)) {
        return refuse("specs_approved", "task_id",
            "The user already approved this task's specs: a change to them goes through request_spec_change, never a new proposal");
    }
    if domain.open_plan_card(task_id).is_some() {
        return refuse("plan_open", "task_id",
            "The user is deciding on your plan: specs go before the plan. To change them, wait for the user's answer, propose them again and present the plan again");
    }
    let files = proposal_files(level, files)?;
    check_refusal(check)?;
    let summary = match files.is_empty() {
        true => None,
        false => Some(required_summary(summary)?.clone()),
    };
    let revision = domain.revision + 1;
    let specs = &mut domain.tasks.get_mut(task_id).expect("assigned").specs;
    specs.settings = None;
    specs.draft = Some(SpecDraft { level, files, check: check.clone(), revision, summary, edited: false });
    mark_orphans_of_the_proposal(domain, task_id);
    Ok(())
}
/// The user edits the proposal on the plan's card: `expected` is the revision of the proposal
/// they edited, so an edit never overwrites one they did not see.
pub(crate) fn revise_specs(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, expected: Revision, level: SpecLevel, files: &[SpecFile], check: &SpecCheck) -> Result<()> {
    let Actor::User { .. } = actor else {
        return fail("forbidden", "Only the user edits the specs on the plan's card");
    };
    let task = domain.active(task_id)?;
    let Some(draft) = task.specs.draft.clone() else {
        return refuse("no_specs", "task_id", "This task has no proposed specs to edit");
    };
    let Some(card) = domain.open_plan_card(task_id).map(|card| card.id.clone()) else {
        return refuse("plan_not_open", "task_id", "The specs are edited on the plan's card while it waits for you");
    };
    if draft.revision != expected {
        return refuse("stale_specs", "expected", "The specs changed since you opened them: look at them again");
    }
    let files = proposal_files(level, files)?;
    check_refusal(check)?;
    let removed = specs::removed_decisions(&draft, &files);
    let revision = domain.revision + 1;
    let specs = &mut domain.tasks.get_mut(task_id).expect("active").specs;
    for id in removed {
        specs.answered(DecisionAnswer { id, verdict: DecisionVerdict::Rejected, card: card.clone(), words: None, revision, probata: None });
    }
    specs.settings = None;
    specs.draft = Some(SpecDraft { level, files, check: check.clone(), revision, summary: draft.summary, edited: true });
    mark_orphans_of_the_proposal(domain, task_id);
    Ok(())
}
/// What Alondra last read of the settings of the task's worktree.
pub(crate) fn record_spec_settings(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, problem: Option<&SpecProblem>) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    domain.tasks.get_mut(task_id).expect("checked above").specs.settings = problem.cloned();
    Ok(())
}
/// Why the plan of `task` cannot be approved for its specs, if it cannot: the settings of its
/// worktree cannot be read, or its proposal holds what the engine cannot read.
pub(crate) fn plan_specs_refusal(domain: &DomainState, task_id: &TaskId) -> Result<()> {
    let Some(task) = domain.tasks.get(task_id) else { return Ok(()) };
    if let Some(problem) = &task.specs.settings {
        return refuse("spec_settings_unreadable", "option_id", &format!(
            "The plan cannot be approved while the project's alondra.toml cannot be read: {}", problem.located()));
    }
    if task.specs.edit.is_some() {
        return fail("edit_unapplied", "Your edit of the specs is not applied: apply it or discard it first");
    }
    if let Some(draft) = &task.specs.draft
        && !draft.check.clean()
    {
        return refuse("specs_unreadable", "option_id", &format!("The plan's specs cannot be read:\n{}", draft.check.summary()));
    }
    Ok(())
}
/// The user approved the plan on `card`: its proposal becomes the task's approved specs, with
/// the decisions it proposes accepted in the user's words.
pub(crate) fn approve_plan_specs(domain: &mut DomainState, task_id: &TaskId, card: &InteractionId, words: Option<&str>) {
    let revision = domain.revision + 1;
    let Some(task) = domain.tasks.get_mut(task_id) else { return };
    let Some(draft) = task.specs.draft.take() else { return };
    let dirs = draft.check.dirs.clone();
    for (_, fields) in specs::draft_decisions(&draft.files, &dirs) {
        task.specs.answered(DecisionAnswer { id: fields.id, verdict: DecisionVerdict::Accepted, card: card.clone(), words: words.map(str::to_owned), revision, probata: None });
    }
    let files = specs::accepted(&draft.files, &dirs);
    task.specs.approve(card, revision, draft.level, &files, &draft.check);
}
/// Alondra wrote these approved files into the task's worktree while no agent worked. The
/// execution working on the task hears once what the user approved and that it commits them,
/// unless a change of role not started yet tells it in its packet.
pub(crate) fn record_specs_written(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, written: &BTreeMap<String, String>, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    let task = domain.tasks.get_mut(task_id).expect("checked above");
    let done = task.specs.written(written);
    if done.is_empty() || packet_tells(task) {
        return Ok(());
    }
    let text = format!(
        "{}Alondra wrote into your worktree the spec changes the user approved: {}. Commit them exactly as they are, in a commit of their own; never edit them.",
        approvals(domain, &domain.tasks[task_id], &done), done.join(", "));
    tell(domain, task_id, text, lifecycles)
}
/// Alondra could not write the approved files into the task's worktree. Its step ends there: the
/// execution working on the task hears it once, and Alondra goes on trying.
pub(crate) fn record_specs_unwritten(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, reason: &str, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    nonempty(reason)?;
    let due = domain.task(task_id)?.specs.due();
    if due.is_empty() {
        return Ok(());
    }
    let task = domain.tasks.get_mut(task_id).expect("checked above");
    let known = task.specs.write_failure.replace(reason.to_owned());
    if known.is_some() || packet_tells(task) {
        return Ok(());
    }
    let text = format!(
        "Alondra could not write into your worktree the spec changes the user approved ({}): {reason}. Fix what stops it if it is in your worktree or on your disk, and go on meanwhile with what does not need them. Alondra keeps trying and tells you once they are there.",
        due.keys().cloned().collect::<Vec<_>>().join(", "));
    tell(domain, task_id, text, lifecycles)
}
/// Whether a change of role that has not started yet owes the task: the packet of its new
/// execution says what the user decided, so no message says it again.
pub(crate) fn packet_tells(task: &Task) -> bool {
    task.stages.handover.as_ref().is_some_and(|handover| handover.transition.is_none())
}
fn said(words: Option<&str>) -> String {
    words.map(|words| format!(" The user wrote: «{words}».")).unwrap_or_default()
}
/// What the user approved that the files of `done` carry: the last approved change of each, and
/// the lasting decisions accepted on cards of their own.
fn approvals(domain: &DomainState, task: &Task, done: &[String]) -> String {
    let mut changes: Vec<&SpecAmendment> = vec![];
    for path in done {
        let last = task.specs.amendments.iter().rev().find(|a| a.state == AmendmentState::Approved && a.files.contains_key(path));
        if let Some(amendment) = last.filter(|a| !changes.iter().any(|known| known.id == a.id)) {
            changes.push(amendment);
        }
    }
    let mut out: Vec<String> = changes.iter()
        .map(|a| match &a.by_user {
            Some(change) => format!("{} ", change.told()),
            None => format!("The user approved the change of the specs you asked for («{}»).{} ", a.reason, said(a.words.as_deref())),
        })
        .collect();
    let Some(approved) = task.specs.approved.as_ref() else { return out.concat() };
    let written: SpecFiles = approved.files.iter().filter(|(path, _)| done.contains(path)).map(|(path, content)| (path.clone(), content.clone())).collect();
    for (_, fields) in specs::draft_decisions(&written, &approved.dirs) {
        let own_card = |card: &InteractionId| domain.interactions.get(card).is_some_and(|i| i.system_card == Some(SystemCard::SpecChange));
        let answer = task.specs.decisions.iter().rev().find(|d| d.id == fields.id && d.verdict == DecisionVerdict::Accepted && own_card(&d.card));
        if let Some(answer) = answer {
            out.push(format!("The user accepted the decision «{}».{} ", fields.title, said(answer.words.as_deref())));
        }
    }
    out.concat()
}
/// Queues `text` for the task's current execution, if it has one that takes inputs; once a change
/// of role started, the next execution gets it after its packet.
pub(crate) fn tell(domain: &mut DomainState, task_id: &TaskId, text: String, lifecycles: &mut Lifecycles) -> Result<()> {
    let Some(execution) = domain.lifecycle(lifecycles, task_id)?.execution().cloned() else { return Ok(()) };
    if execution.host().as_str() == alondra_domain::CLAUDE_BG_HOST || domain.tasks.get(task_id).is_none_or(|task| task.over()) {
        return Ok(());
    }
    domain.tell_task(task_id, text, lifecycles)
}
/// The refusal of a call that needs the approved files while Alondra still owes them to the
/// worktree.
pub(crate) fn unwritten_refusal(domain: &DomainState, task_id: &TaskId) -> Result<()> {
    match domain.unwritten_specs(task_id) {
        Some(message) => refuse("specs_unwritten", "task_id", &message),
        None => Ok(()),
    }
}
/// The implementer found something the approved specs do not cover: the author drafts the
/// change once the implementer rests, and the user decides on it.
pub(crate) fn request_spec_change(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, reason: &str, lifecycles: &mut Lifecycles) -> Result<()> {
    role_allows(domain, actor, task_id, RoleTool::RequestSpecChange)?;
    let task = domain.assigned(actor, task_id)?;
    nonempty(reason)?;
    if reason.chars().count() > MAX_SPEC_REASON {
        return refuse("invalid_input", "reason", &format!("Say why in at most {MAX_SPEC_REASON} characters"));
    }
    if task.specs.approved.is_none() {
        return refuse("no_approved_specs", "task_id", "This task has no approved specs to change: deliver what the plan asks, or ask the user");
    }
    unwritten_refusal(domain, task_id)?;
    let itself = !task.stages.staged;
    if task.stages.role() != Some(ExecutionRole::Implementer) && !itself {
        return refuse("specs_need_stages", "task_id", "Only the implementer of a task in stages, or the agent of a task without them, asks for a change of its specs");
    }
    let orphans = orphaned_proposals(domain, task_id);
    let task = domain.tasks.get(task_id).expect("assigned");
    let waiting = task.specs.amendments.iter().any(|a| match a.state {
        AmendmentState::Requested => true,
        AmendmentState::Proposed => !orphans.contains(&a.id),
        _ => false,
    });
    if waiting || task.stages.handover.is_some() {
        return refuse("spec_change_pending", "task_id",
            "A change of the specs is already on its way: the author drafts it or the user decides on it. Carry on with what does not depend on it, and ask again once it is settled");
    }
    let task = domain.tasks.get_mut(task_id).expect("assigned");
    for amendment in task.specs.amendments.iter_mut().filter(|a| orphans.contains(&a.id)) {
        amendment.state = AmendmentState::Rejected;
        amendment.words = Some("The card of this change was closed without an answer: it was dropped and asked for again".into());
    }
    let next = task.specs.amendments.iter().filter_map(|a| a.id.strip_prefix('a')?.parse::<u64>().ok()).max().unwrap_or(0) + 1;
    let id = format!("a{next}");
    task.specs.amended(SpecAmendment { id: id.clone(), reason: reason.trim().to_owned(), state: AmendmentState::Requested, files: SpecFiles::new(), before: BTreeMap::new(), check: None, card: None, words: None, summary: None, by_user: None });
    if itself {
        let text = format!(
            "Draft the change of the specs you asked for yourself: call propose_amendment with amendment_id {id} and every spec, boundary or decision file it changes, whole, or with no files if the approved specs already cover it. The user decides it on its card; carry on meanwhile with what does not depend on it.");
        return tell(domain, task_id, text, lifecycles);
    }
    task.stages.handover = Some(StageHandover { to: ExecutionRole::Author, cause: HandoverCause::SpecChangeRequested { amendment: id }, transition: None, attempts: 0, refused: false });
    let input = domain.next_input(task_id);
    domain.decide(lifecycles, task_id, LifecycleRecord::Told { input, text: Some(stage_input(ExecutionRole::Author)), answers: None })
}
/// Changes of the specs asked for in a task in stages that no author will draft, neither the one
/// working on it nor one it hands over to for that change: nobody can settle them any more, so
/// they are dropped instead of holding the task's delivery for good.
pub(crate) fn drop_undrafted_spec_changes(domain: &mut DomainState) {
    let undrafted: Vec<TaskId> = domain.open_tasks()
        .filter(|task| task.stages.staged)
        .filter(|task| task.specs.amendments.iter().any(|a| a.state == AmendmentState::Requested && !drafter_owed(task, &a.id)))
        .map(|task| task.id.clone())
        .collect();
    for id in undrafted {
        let task = domain.tasks.get_mut(&id).expect("listed above");
        let owed: Vec<bool> = task.specs.amendments.iter().map(|a| drafter_owed(task, &a.id)).collect();
        for (amendment, owed) in task.specs.amendments.iter_mut().zip(owed) {
            if amendment.state == AmendmentState::Requested && !owed {
                amendment.state = AmendmentState::Rejected;
                amendment.words = Some(UNDRAFTED.into());
            }
        }
    }
}
const UNDRAFTED: &str = "Nobody is left to draft it: it was dropped";
fn drafter_owed(task: &Task, amendment: &str) -> bool {
    match &task.stages.handover {
        Some(handover) => matches!(&handover.cause, HandoverCause::SpecChangeRequested { amendment: owed } if owed == amendment),
        None => task.stages.role() == Some(ExecutionRole::Author),
    }
}
/// Proposed changes of the task whose card is gone or closed without the user's answer: nobody
/// can decide them any more, so they must not block the task.
pub(crate) fn orphaned_proposals(domain: &DomainState, task_id: &TaskId) -> Vec<String> {
    let Some(task) = domain.tasks.get(task_id) else { return Vec::new() };
    task.specs.amendments.iter()
        .filter(|a| a.state == AmendmentState::Proposed)
        .filter(|a| !a.card.as_ref().and_then(|card| domain.interactions.get(card)).is_some_and(|card| domain.open(card)))
        .map(|a| a.id.clone())
        .collect()
}
/// The author drafted the change the implementer asked for: the user gets a card with what
/// each file held and what it would hold, and the implementer carries on meanwhile.
#[allow(clippy::too_many_arguments)]
pub(crate) fn propose_amendment(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, amendment_id: &str, files: &[SpecFile], check: &SpecCheck, summary: Option<&SpecSummary>,
    effects: &mut Vec<DomainEffect>, created: &mut Vec<String>, lifecycles: &mut Lifecycles) -> Result<()> {
    role_allows(domain, actor, task_id, RoleTool::ProposeAmendment)?;
    let task = domain.assigned(actor, task_id)?;
    let Some(requested) = task.specs.amendment(amendment_id).filter(|a| a.state == AmendmentState::Requested).cloned() else {
        return refuse("no_spec_change", "amendment_id", "No change of the specs with this id waits for a draft: draft the one the implementer asked for");
    };
    let Some(approved) = task.specs.approved.clone() else {
        return refuse("no_approved_specs", "task_id", "This task has no approved specs to change");
    };
    let itself = !task.stages.staged;
    if files.is_empty() {
        let task = domain.tasks.get_mut(task_id).expect("assigned");
        let amendment = task.specs.amendments.iter_mut().find(|a| a.id == requested.id).expect("found above");
        amendment.state = AmendmentState::Rejected;
        amendment.words = Some("The author found the approved specs already cover it: nothing changes".into());
        if itself {
            return Ok(());
        }
        task.stages.handover = Some(StageHandover { to: ExecutionRole::Implementer, cause: HandoverCause::AmendmentProposed { amendment: requested.id.clone() }, transition: None, attempts: 0, refused: false });
        let input = domain.next_input(task_id);
        let text = format!("{} The author found that the approved specs already cover what you asked («{}»): they stay as they are.", stage_input(ExecutionRole::Implementer), requested.reason);
        return domain.decide(lifecycles, task_id, LifecycleRecord::Told { input, text: Some(text), answers: None });
    }
    let files = proposal_files(SpecLevel::Light, files)?;
    check_refusal(check)?;
    let summary = required_summary(summary)?;
    let before: SpecFiles = files.iter()
        .map(|(path, _)| (path.clone(), approved.files.get(path).cloned()
            .unwrap_or_else(|| check.before.get(path).cloned().flatten())))
        .collect();
    let card_id = InteractionId(format!("{AMENDMENT_PREFIX}{}-{}", task_id.0, requested.id));
    let files = specs::accepted(&files, &check.dirs);
    let task = domain.tasks.get_mut(task_id).expect("assigned");
    let amendment = task.specs.amendments.iter_mut().find(|a| a.id == requested.id).expect("found above");
    amendment.state = AmendmentState::Proposed;
    amendment.files = files;
    amendment.before = before;
    amendment.check = Some(Box::new(check.clone()));
    amendment.summary = Some(summary.clone());
    amendment.card = Some(card_id.clone());
    let body = SpecCard::Amendment { task: task_id.0.clone(), id: requested.id.clone() };
    raise_spec_card(domain, &card_id, task_id, &body, effects, created)?;
    if itself {
        return Ok(());
    }
    let task = domain.tasks.get_mut(task_id).expect("assigned");
    task.stages.handover = Some(StageHandover { to: ExecutionRole::Implementer, cause: HandoverCause::AmendmentProposed { amendment: requested.id }, transition: None, attempts: 0, refused: false });
    let input = domain.next_input(task_id);
    domain.decide(lifecycles, task_id, LifecycleRecord::Told { input, text: Some(stage_input(ExecutionRole::Implementer)), answers: None })
}
/// The summary a proposal carries, when it keeps its limits: the author writes what the user reads.
fn required_summary(summary: Option<&SpecSummary>) -> Result<&SpecSummary> {
    let Some(summary) = summary else {
        return refuse("summary_required", "summary", "Send the summary of the change with it: its headline, why, and one to six blocks that show it, in the user's language. Read the views of your draft with spec_view first");
    };
    check_summary(summary)?;
    Ok(summary)
}
pub(crate) fn check_summary(summary: &SpecSummary) -> Result<()> {
    summary.check().or_else(|problem| refuse("summary_invalid", &problem.field, &problem.message))
}
/// The author proposes a lasting decision on a card of its own; Alondra writes it once the
/// user accepts it, with any decision it replaces marked as replaced.
#[allow(clippy::too_many_arguments)]
pub(crate) fn propose_decision(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, fields: &DecisionFields, files: &SpecFiles, check: &SpecCheck, summary: Option<&SpecSummary>,
    effects: &mut Vec<DomainEffect>, created: &mut Vec<String>) -> Result<()> {
    role_allows(domain, actor, task_id, RoleTool::ProposeDecision)?;
    let task = domain.assigned(actor, task_id)?;
    check_refusal(check)?;
    let summary = required_summary(summary)?;
    let written = if check.dirs.probata {
        !files.is_empty()
    } else {
        let Some(path) = check.dirs.decision_path(&fields.id) else {
            return refuse("decisions_disabled", "decision", "This project does not keep decisions: its alondra.toml has no [decisions] enabled");
        };
        files.get(&path).is_some_and(Option::is_some)
    };
    if !written || files.len() > specs::MAX_SPEC_FILES {
        return refuse("invalid_input", "decision", "Alondra could not write this decision's file");
    }
    if fields.title.trim().is_empty() {
        return refuse("invalid_input", "decision.title", "A decision has a title");
    }
    if task.specs.proposed_decisions.iter().any(|d| d.id == fields.id) {
        return refuse("decision_pending", "decision.id", "This decision already waits for the user on its card");
    }
    let card_id = InteractionId(format!("{DECISION_PREFIX}{}-{}", task_id.0, fields.id.replace('/', ".")));
    if domain.interactions.contains_key(&card_id) {
        return refuse("decision_pending", "decision.id", "The user already answered a decision with this id in this task: choose another id");
    }
    let proposed = ProposedDecision { id: fields.id.clone(), title: fields.title.trim().to_owned(), card: card_id.clone(), files: files.clone(), before: check.before.clone(), dirs: check.dirs.clone(), mode: check.mode, probata: check.probata.clone(), probata_joined: check.probata_joined.clone(), summary: Some(summary.clone()) };
    domain.tasks.get_mut(task_id).expect("assigned").specs.proposed_decisions.push(proposed);
    let body = SpecCard::Decision { task: task_id.0.clone(), id: fields.id.clone() };
    raise_spec_card(domain, &card_id, task_id, &body, effects, created)
}
pub(crate) fn raise_spec_card(domain: &mut DomainState, card_id: &InteractionId, task_id: &TaskId, body: &SpecCard, effects: &mut Vec<DomainEffect>, created: &mut Vec<String>) -> Result<()> {
    let lang = alondra_core::text::Lang::En;
    let card = CardSpec { system: Some(SystemCard::SpecChange), ..body.card(&domain.tasks[task_id], lang) };
    let options = body.options(lang);
    domain.insert_interaction(&Actor::System, card_id, &Scope::Task { task_id: task_id.clone() }, &Recipient::User, &body.to_body(), false, &[],
        InteractionPayload::Question { options, answer: None }, &card, Source::Question)?;
    created.push(card_id.0.clone());
    effects.push(DomainEffect::NotifyUser { task_id: Some(task_id.clone()), interaction_id: card_id.clone() });
    Ok(())
}
/// The user decided on one of Alondra's spec cards: an approved change or accepted decision
/// joins the approved specs, to be written while no agent works; the task's agent is told.
pub(crate) fn settle_spec_card(domain: &mut DomainState, card: &InteractionId, option: &str, words: Option<&str>, lifecycles: &mut Lifecycles) -> Result<()> {
    let Some(i) = domain.interactions.get(card).filter(|i| i.system_card == Some(SystemCard::SpecChange) && i.author == Author::System) else { return Ok(()) };
    let Scope::Task { task_id } = i.scope.clone() else { return Ok(()) };
    let Some(body @ (SpecCard::Amendment { .. } | SpecCard::Decision { .. })) = SpecCard::from_body(&i.body) else { return Ok(()) };
    if domain.tasks.get(&task_id).is_none_or(Task::over) {
        return Ok(());
    }
    let approved = option == spec_card::APPROVE;
    let revision = domain.revision + 1;
    let words = words.map(str::trim).filter(|words| !words.is_empty()).map(str::to_owned);
    let said = said(words.as_deref());
    let task = domain.tasks.get_mut(&task_id).expect("checked above");
    let text = match body {
        SpecCard::Amendment { id, .. } => {
            let Some(amendment) = task.specs.amendments.iter_mut().find(|a| a.id == id && a.state == AmendmentState::Proposed) else { return Ok(()) };
            amendment.state = if approved { AmendmentState::Approved } else { AmendmentState::Rejected };
            amendment.words = words.clone();
            let (files, reason) = (amendment.files.clone(), amendment.reason.clone());
            let read = amendment.check.as_deref().cloned().unwrap_or_default();
            let (base, check) = (read.before.clone(), SpecCheck { before: amendment.before.clone(), ..read });
            if approved {
                if let Some(specs) = task.specs.approved.as_mut() {
                    specs.merge(&files, &check, &base);
                }
                format!("The user approved the change of the specs you asked for («{reason}»).{said}")
            } else {
                format!("The user kept the approved specs: the change you asked for («{reason}») is not made. Carry on within the approved specs.{said}")
            }
        }
        SpecCard::Decision { id, .. } => {
            let Some(index) = task.specs.proposed_decisions.iter().position(|d| d.id == id) else { return Ok(()) };
            let proposed = task.specs.proposed_decisions.remove(index);
            let verdict = if approved { DecisionVerdict::Accepted } else { DecisionVerdict::Rejected };
            task.specs.answered(DecisionAnswer { id: id.clone(), verdict, card: card.clone(), words: words.clone(), revision, probata: proposed.probata.clone() });
            if approved {
                let files = specs::accepted(&proposed.files, &proposed.dirs);
                let check = SpecCheck { mode: proposed.mode, dirs: proposed.dirs.clone(), before: proposed.before.clone(), probata: proposed.probata.clone(), probata_joined: proposed.probata_joined.clone(), ..SpecCheck::default() };
                task.specs.approve(card, revision, SpecLevel::None, &files, &check);
                format!("The user accepted the decision «{}».{said}", proposed.title)
            } else {
                format!("The user rejected the decision «{}»: nothing is written.{said}", proposed.title)
            }
        }
        SpecCard::ValidationExhausted { .. } | SpecCard::ValidationStuck { .. } => return Ok(()),
    };
    if (approved && !task.specs.due().is_empty()) || packet_tells(task) {
        return Ok(());
    }
    tell(domain, &task_id, text, lifecycles)
}
/// While a card on the task's specs waits for the user, the task already waits for them: a
/// blocking card of its agent to the user is refused when it is sent, never withdrawn later.
pub(crate) fn refuse_blocking_during_spec_decision(domain: &DomainState, actor: &Actor, scope: &Scope, recipient: &Recipient, blocking: bool) -> Result<()> {
    let (Actor::Agent { .. }, Scope::Task { task_id }, Recipient::User, true) = (actor, scope, recipient, blocking) else { return Ok(()) };
    match domain.open_spec_decision(task_id) {
        Some(card) => refuse("spec_decision_open", "blocking", &format!(
            "Your task already waits for the user's decision on its specs, on card {card}: that card is the wait, so ask nothing about it and end your turn. To ask the user about something else, send it with blocking false.")),
        None => Ok(()),
    }
}
/// A task whose card on its specs waits for the user is not stopped: the orchestrator raises no
/// problem about it.
pub(crate) fn refuse_problem_during_spec_decision(domain: &DomainState, actor: &Actor, scope: &Scope) -> Result<()> {
    let (Actor::Orchestrator { .. }, Scope::Task { task_id }) = (actor, scope) else { return Ok(()) };
    match domain.open_spec_decision(task_id) {
        Some(card) => refuse("spec_decision_open", "scope", &format!(
            "Task {task_id} waits for the user's decision on its specs, on card {card}: it is not stopped and the user decides there. Raise no problem about it: Alondra tells its node once the user decides.")),
        None => Ok(()),
    }
}
pub(crate) fn refusal(code: &str, field: &str, message: &str) -> DomainError {
    refuse::<()>(code, field, message).expect_err("a refusal is an error")
}
