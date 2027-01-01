// implements: stage-handover
//! What a new execution of a task in stages starts from: a short packet for its role that names
//! the files holding the approved plan, the task's record and, for a project that keeps its specs
//! out of the repository, the approved specs. The packet is worked out from the domain's state and
//! the task's folder its caller gives; the caller writes the files it names. A validator starts from
//! less: the commit to validate, the approved specs and how to validate, and nothing anybody said.
use alondra_domain_model::{DomainState, ExecutionRole, HandoverCause, SpecMode, Task};
use alondra_domain_model::specs::SpecContent;

/// The file of the task's folder that holds the approved plan.
pub const PLAN_FILE: &str = "approved-plan.md";
/// The file of the task's folder that holds the task's record.
pub const RECORD_FILE: &str = "task-records.md";
/// The folder of the task's folder that holds specs a project keeps out of the repository.
pub const SPECS_FOLDER: &str = "specs";

/// What one file the packet names holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StageFileBody<'a> {
    Text(String),
    Spec(&'a SpecContent),
}

/// A file the packet names, by its path inside the task's folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageFile<'a> {
    pub path: String,
    pub body: StageFileBody<'a>,
}

/// The files the packet of `role` names, to write into the task's folder before it starts: the
/// approved specs a project keeps out of the repository and, except for a validator, the approved
/// plan and the task's record without the plan. A source of the record Alondra no longer has is
/// missing.
pub fn stage_files<'a>(state: &DomainState, task: &'a Task, role: ExecutionRole) -> Result<Vec<StageFile<'a>>, Vec<String>> {
    let mut files = vec![];
    if role != ExecutionRole::Validator {
        let record = crate::launches::task_record(state, task, false);
        if !record.missing_sources.is_empty() {
            return Err(record.missing_sources);
        }
        let plan = stage_plan(state, task);
        if !plan.is_empty() {
            files.push(StageFile { path: PLAN_FILE.to_owned(), body: StageFileBody::Text(plan) });
        }
        files.push(StageFile { path: RECORD_FILE.to_owned(), body: StageFileBody::Text(record.text) });
    }
    if let Some(approved) = task.specs.approved.as_ref().filter(|approved| approved.mode == SpecMode::Uncommitted) {
        for (path, content) in &approved.files {
            if let Some(content) = content {
                files.push(StageFile { path: format!("{SPECS_FOLDER}/{path}"), body: StageFileBody::Spec(content) });
            }
        }
    }
    Ok(files)
}

/// What a new execution of a staged task starts from, written by Alondra instead of the
/// conversation of the execution before it: what its role does, where its work is, the files in
/// `folder` (the task's folder in Alondra's home) that hold its plan and record, its specs and
/// the validation that concerns its role.
pub fn stage_packet(state: &DomainState, task: &Task, role: ExecutionRole, worktree: &str, branch: Option<&str>, folder: &str) -> Result<String, Vec<String>> {
    if role == ExecutionRole::Validator {
        return Ok(validator_packet(task, worktree, branch, folder));
    }
    let record = crate::launches::task_record(state, task, false);
    if !record.missing_sources.is_empty() {
        return Err(record.missing_sources);
    }
    let instructions = match role {
        ExecutionRole::Author => "You are the author of this task: plan it through plan mode, ask the user every decision first, and end your turn once the user approves the plan. Do not build it.",
        ExecutionRole::Implementer => "You are the implementer of this task. The user approved the plan named below, which another agent wrote: implement exactly that plan and its tests, validate them as the repository says, and deliver the result with present_result, marking every point of the plan done with its evidence. Do not plan again. When the plan does not cover something that changes what the product does or that the user would want to choose, ask the user with `ask` instead of deciding it. Tell in own_decisions, when you hand the work over, the rest the user would see or use differently (a text, a limit, a default), what is costly to undo and every departure from the plan; leave out internal names and code organisation unless they depart from the plan; an empty list means nothing was decided.",
        ExecutionRole::Validator => VALIDATOR,
    };
    let mut lines = opening(task, instructions);
    lines.push(format!("Work in {worktree}{}. Earlier work on this task is already there: read it, never redo it.", on_branch(branch)));
    let prs: Vec<String> = state.task_prs(task).map(|pr| format!("- https://{}/{}/pull/{}", pr.host, pr.repository, pr.number)).collect();
    if !prs.is_empty() {
        lines.extend([String::new(), "Its pull requests:".to_owned()]);
        lines.extend(prs);
    }
    if role == ExecutionRole::Implementer {
        let checks = state.told_checks(task);
        if !checks.is_empty() {
            lines.push(String::new());
            lines.extend(checks);
        }
    }
    if !stage_plan(state, task).is_empty() {
        lines.extend([String::new(), "## The plan the user approved".to_owned(), String::new(), format!(
            "The plan the user approved is in {folder}/{PLAN_FILE}: read it there before you start. It is already this task's approved plan, so do not plan again or send it for approval.{} Implement it, and mark every point of yours done with its evidence in your final result. If a point turns out wrong or impossible, send a revised plan with ExitPlanMode.",
            phase_part(state, task))]);
    }
    let specs = spec_packet(task, role, folder);
    if !specs.is_empty() {
        lines.extend([String::new(), specs]);
    }
    let validation = match (role, task.stages.handover.as_ref().map(|handover| &handover.cause)) {
        (ExecutionRole::Implementer, Some(HandoverCause::WorkReturned)) => returned_packet(state, task),
        (ExecutionRole::Implementer, Some(HandoverCause::SpecsEdited)) => SPECS_EDITED.to_owned(),
        _ => validation_packet(state, task, role),
    };
    if !validation.is_empty() {
        lines.extend([String::new(), validation]);
    }
    if role == ExecutionRole::Implementer
        && let Some(said) = declared_before(state, task)
    {
        lines.extend([String::new(), said]);
    }
    lines.extend([String::new(), "## The task's record".to_owned(), String::new(), format!(
        "The task's record (its request, every message and answer of the user, the changes asked of it, the decisions on its cards, its documents and the earlier work it builds on) is in {folder}/{RECORD_FILE}: search it with grep and read only the part you need, never the whole file.")]);
    Ok(lines.join("\n"))
}

const VALIDATOR: &str = "You are the validator of this task: another agent implemented it, and you check it against its specs. \
    Load the spec-validation skill first (read_skill spec-validation where the provider has no Skill tool) and follow it: run and judge every validation of the round below, \
    record the results of each spec or suite together in one call of record_validation with `results`, then either commit only the ledger, push and deliver with present_result, \
    or send the work back with end_validation. Never change its code, tests, specs or plan.\n\n\
    Judge from the commit and the specs alone: Alondra gives you nothing the implementer or an earlier validator said. \
    When you deliver, present_result names the points of the approved plan that need evidence.";

/// How many checks of its round a validator's packet names; the rest go by their count.
const NAMED_CHECKS: usize = 100;

fn opening(task: &Task, instructions: &str) -> Vec<String> {
    vec![
        format!("# Alondra task {}: {}", task.id, task.title),
        String::new(),
        format!("This work is Alondra task {}; pass it as task_id to the Alondra tools. Load the role skill alondra:alondra before your first Alondra call and follow it: ask through Alondra, and deliver with present_result and is_final true.", task.id),
        String::new(),
        "## Your stage".to_owned(),
        String::new(),
        instructions.to_owned(),
        String::new(),
    ]
}

fn on_branch(branch: Option<&str>) -> String {
    branch.map(|branch| format!(", on branch {branch}")).unwrap_or_default()
}

/// What every session of a validator starts from, the first of a round or a later one: where the
/// commit is, the approved specs and the checks of its round. It reads no record of the task, so
/// it is as large in the last round as in the first.
fn validator_packet(task: &Task, worktree: &str, branch: Option<&str>, folder: &str) -> String {
    let mut lines = opening(task, VALIDATOR);
    lines.push(format!("Work in {worktree}{}.", on_branch(branch)));
    let moved = match task.stages.handover.as_ref().map(|handover| &handover.cause) {
        Some(HandoverCause::HeadMoved { round }) => moved_packet(task, *round),
        _ => String::new(),
    };
    for section in [validator_specs(task, folder), moved, round_packet(task)] {
        if !section.is_empty() {
            lines.extend([String::new(), section]);
        }
    }
    lines.join("\n")
}

/// The paths of the approved specs a validator judges against.
fn validator_specs(task: &Task, folder: &str) -> String {
    let Some(approved) = &task.specs.approved else { return String::new() };
    let mut out = vec!["## The approved specs".to_owned(), String::new(),
        "Specs are the only source of truth: where any other text disagrees with a spec, the spec wins.".to_owned(), String::new()];
    let paths: Vec<&str> = approved.files.iter().filter(|(_, content)| content.is_some()).map(|(path, _)| path.as_str()).collect();
    out.push(match approved.mode {
        SpecMode::Uncommitted => {
            let files: Vec<String> = paths.iter().map(|path| format!("{folder}/{SPECS_FOLDER}/{path}")).collect();
            format!("This project keeps its specs in Alondra, never in the repository. The approved ones are in the task's folder: {}.", files.join(", "))
        }
        _ if approved.unwritten.is_empty() => format!("The approved spec files are in the worktree: {}.", paths.join(", ")),
        _ => format!("Alondra could not write these approved spec files into the worktree yet: {}{}. Alondra keeps trying and tells you once they are there.", paths.join(", "),
            task.specs.write_failure.as_ref().map(|reason| format!(" ({reason})")).unwrap_or_default()),
    });
    let removed: Vec<&str> = approved.files.iter().filter(|(_, content)| content.is_none()).map(|(path, _)| path.as_str()).collect();
    if !removed.is_empty() {
        out.extend([String::new(), format!("The approved specs remove these files: {}.", removed.join(", "))]);
    }
    out.extend([String::new(), "Never edit a spec, boundary or decision: a delivery whose spec files differ from what the user approved is refused.".to_owned()]);
    out.join("\n")
}

/// What the open round of `task` asks of its validator: the commit and the checks not met on it,
/// judgments first and at most `NAMED_CHECKS` by name, without what was said of any of them.
fn round_packet(task: &Task) -> String {
    use alondra_domain_model::ValidationState;
    let Some(round) = task.validation.current().filter(|round| round.state.open()) else { return String::new() };
    let mut out = vec![format!("## Round {} of validation", round.number), String::new(),
        if by_probata(task) {
            format!("Validate commit {} and deliver that same commit: Probata keeps the results outside every branch, so nothing is committed after validating. Keep your worktree at it with nothing left to commit: Alondra reads it there and records the fingerprint of each validation itself. Ask the user with ask and judges for each check of kind person. {}", round.head, alondra_domain_model::validation::READ_THE_TESTS)
        } else {
            format!("Validate commit {}: between it and the commit you deliver only the ledger may change. Alondra records the fingerprint of each validation from that commit itself.", round.head)
        }];
    if let Some(pr) = round.pr.as_ref().filter(|_| !task.later_prs.is_empty()) {
        out.push(format!("This round validates pull request {}. Work in the worktree of this task that has its branch checked out (`git worktree list` shows it), and leave the others on their branches.", pr.0));
    }
    let left = round.owed().count();
    let mut owed: Vec<_> = round.items.iter().filter(|item| item.left()).collect();
    owed.sort_by_key(|item| !item.kind.judgment() && !item.rejected);
    out.extend([String::new(), format!("{left} of the {} checks of this round are left to run. The checks not met on that commit, judgments first:", round.items.len())]);
    out.extend(owed.iter().take(NAMED_CHECKS).map(|item| format!("- {} · {}{}", item.subject, item.kind.as_str(),
        match (item.state, item.rejected) {
            (ValidationState::Unmet, _) => " · recorded as unmet",
            (_, true) => " · rejected before, judge it again",
            _ => "",
        })));
    if let Some(more) = owed.len().checked_sub(NAMED_CHECKS).filter(|more| *more > 0) {
        out.push(format!("- {more} more are not validated: spec_validate lists them, one component at a time with `component`"));
    }
    if !round.scope.is_empty() {
        out.extend([String::new(), format!("The branch also changed files outside the components of its specs: {}. Say in your delivery whether each belongs to the work.", round.scope.join(", "))]);
    }
    out.join("\n")
}

/// What an implementer started because the user edited the specs is told.
const SPECS_EDITED: &str = "## The user edited the specs\n\n\
    The work that was being checked or delivered was taken back: make the code, its tests and their marks follow the approved specs, commit, \
    and validate and deliver as this task does.";

/// The points of a plan in phases that are this task's, when it implements only some of them.
pub fn phase_part(state: &DomainState, task: &Task) -> String {
    use alondra_domain_model::checklist_items;
    let Some(checklist) = state.checklists.get(&task.id) else { return String::new() };
    if checklist.items.len() >= checklist_items(&stage_plan(state, task)).len() {
        return String::new();
    }
    let numbers: Vec<&str> = checklist.items.iter().map(|item| item.id.as_str()).collect();
    format!(" Your part of it is points {}; the other points are other tasks: do not implement them.", numbers.join(", "))
}

/// What a new execution of a staged task is told of its specs: the paths of the approved ones,
/// which win over any other text, and the change of them its role has to draft or wait for.
pub fn spec_packet(task: &Task, role: ExecutionRole, folder: &str) -> String {
    use alondra_domain_model::AmendmentState;
    let Some(approved) = &task.specs.approved else { return String::new() };
    let mut out = vec!["## The approved specs".to_owned(), String::new(),
        "Specs are the only source of truth: where any other text, the plan included, disagrees with a spec, the spec wins.".to_owned(), String::new()];
    let paths: Vec<&str> = approved.files.iter().filter(|(_, content)| content.is_some()).map(|(path, _)| path.as_str()).collect();
    match approved.mode {
        SpecMode::Uncommitted => {
            let files: Vec<String> = paths.iter().map(|path| format!("{folder}/{SPECS_FOLDER}/{path}")).collect();
            out.push(format!("This project keeps its specs in Alondra, never in the repository: do not commit them. Alondra wrote the approved ones into the task's folder: {}. Read them there before you start.", files.join(", ")));
        }
        _ if approved.unwritten.is_empty() => out.push(format!(
            "Alondra wrote the approved spec files into the worktree: {}. Read them in the worktree before you start, and commit them exactly as they are, in a commit of their own if they are not committed yet.", paths.join(", "))),
        _ => out.push(match &task.specs.write_failure {
            Some(reason) => format!("Alondra could not write these approved spec files into the worktree yet: {} ({reason}). Fix what stops it if it is in your worktree or on your disk, and go on meanwhile with what does not need them. Alondra keeps trying and tells you once they are there.", paths.join(", ")),
            None => format!("Alondra writes these approved spec files into the worktree: {}. Read them in the worktree before you start.", paths.join(", ")),
        }),
    }
    let removed: Vec<&str> = approved.files.iter().filter(|(_, content)| content.is_none()).map(|(path, _)| path.as_str()).collect();
    if !removed.is_empty() {
        out.extend([String::new(), format!("The approved specs remove these files: {}.", removed.join(", "))]);
    }
    out.extend([String::new(), "Never edit a spec, boundary or decision: a delivery whose spec files differ from what the user approved is refused. A change the work needs goes through request_spec_change.".to_owned()]);
    for amendment in &task.specs.amendments {
        match (role, amendment.state) {
            (ExecutionRole::Author, AmendmentState::Requested) => out.extend([String::new(), format!("## The change of specs the implementer asks for ({})", amendment.id), String::new(),
                amendment.reason.clone(), String::new(),
                format!("Draft it with propose_amendment, amendment_id {}, as the whole new text of each file it changes, then end your turn. If the user has to decide something first, ask with `ask` before drafting it.", amendment.id)]),
            (ExecutionRole::Implementer, AmendmentState::Proposed) => out.extend([String::new(), format!("## A change of specs waits for the user ({})", amendment.id), String::new(),
                format!("You asked: {}. The author drafted it and the user decides on its card; carry on with what does not depend on it. Alondra tells you what the user decided.", amendment.reason)]),
            _ => {}
        }
    }
    let settled: Vec<String> = task.specs.amendments.iter().filter_map(|amendment| amendment_state(amendment, &approved.unwritten, role)).collect();
    if !settled.is_empty() {
        out.extend([String::new(), "## Where each change of the specs stands".to_owned(), String::new()]);
        out.extend(settled);
    }
    out.join("\n")
}

/// One line of where `amendment` stands, unless the sections above already say it for `role`.
fn amendment_state(amendment: &alondra_domain_model::SpecAmendment, unwritten: &std::collections::BTreeSet<String>, role: ExecutionRole) -> Option<String> {
    use alondra_domain_model::AmendmentState;
    let said = amendment.words.as_deref().map(|words| format!(" The user wrote: «{words}».")).unwrap_or_default();
    let paths = || amendment.files.keys().cloned().collect::<Vec<_>>().join(", ");
    if let Some(change) = &amendment.by_user {
        let files = if amendment.files.keys().any(|path| unwritten.contains(path)) {
            format!("Alondra writes its files into the worktree ({}) and tells you to commit them.", paths())
        } else {
            format!("Its files are in the worktree: {}.", paths())
        };
        return Some(format!("- {}: {} {files}", amendment.id, change.told()));
    }
    let state = match amendment.state {
        AmendmentState::Requested if role == ExecutionRole::Author => return None,
        AmendmentState::Proposed if role == ExecutionRole::Implementer => return None,
        AmendmentState::Requested => "asked for, waiting for its draft; Alondra tells you what the user decides.".to_owned(),
        AmendmentState::Proposed => "waits for the user; Alondra tells you what the user decides.".to_owned(),
        AmendmentState::Approved if amendment.files.keys().any(|path| unwritten.contains(path)) =>
            format!("approved by the user.{said} Alondra writes its files into the worktree ({}) and tells you to commit them.", paths()),
        AmendmentState::Approved if amendment.files.is_empty() => format!("approved by the user.{said}"),
        AmendmentState::Approved => format!("approved by the user.{said} Its files are in the worktree: {}.", paths()),
        AmendmentState::Rejected => format!("rejected.{said} The approved specs stay as they are."),
    };
    Some(format!("- {} («{}»): {state}", amendment.id, amendment.reason))
}

/// What an implementer whose work came back does when a scenario asks for what a rule forbids,
/// or fails in two rounds.
const RULE_CLASH: &str = "When a scenario asks for something a rule of the repository forbids (a test that may not start a program, a layer a test may not reach), \
    do not try another way: ask for a change of specs with request_spec_change, or ask the user with ask. \
    A scenario a validator finds unmet in two rounds is the same case: ready_for_validation is then refused with repeated_failure \
    until, after the later of those rounds, you ask for a change of specs the user decides or ask the user a question the user answers.";

/// What an implementer does before it asks for validation again.
const SUITES_FIRST: &str = "Before ready_for_validation, call spec_run without a component \
    on the final commit you hand over, and commit the ledger entries it writes: ready_for_validation is refused while a suite holds no pass on that commit, \
    and a suite that fails writes no entry.";

/// The same when Probata reads the specs: its results live outside every branch.
const TESTS_FIRST: &str = "Before ready_for_validation, call spec_run without a component on the final commit you hand over: it runs every test of the project together \
    when no green run of that content is recorded, and shares the result, so there is nothing to commit. ready_for_validation is refused while that run is not green on that commit.";

/// Whether Probata reads the specs of `task`, as its approved specs or its validation say.
fn by_probata(task: &Task) -> bool {
    task.specs.approved.as_ref().is_some_and(|approved| approved.dirs.probata) || task.validation.by_probata()
}

/// What a new implementer of a staged task is told of its validation: why its work came back, or
/// what keeps work its validator validated from being delivered.
pub fn validation_packet(state: &DomainState, task: &Task, role: ExecutionRole) -> String {
    use alondra_domain_model::{InteractionPayload, RoundState, ValidationState};
    use alondra_core::text::Lang;
    let Some(round) = task.validation.current() else { return String::new() };
    let first = if by_probata(task) { TESTS_FIRST } else { SUITES_FIRST };
    let merged = state.merged_pr_names(task);
    match role {
        ExecutionRole::Implementer if matches!(round.state, RoundState::Failed | RoundState::Blocked) && !merged.is_empty() && state.open_prs(task).next().is_none() => {
            let failing = alondra_domain_model::spec_card::failing(&task.validation, round.number, Lang::En);
            format!("## The merged work lacks something (round {n})\n\n\
                {merged} is merged, and after that its validator found that the work lacks something:\n\n{failing}\n\n\
                Do that work and its tests in a new pull request: fetch the default branch, start a new branch from it as it is now, never from the merged one, commit there, \
                open the pull request and register it with register_pr. Then call ready_for_validation: a new validator checks it before it reaches the user. \
                Never change a spec to make a check pass. When nothing is missing after all, deliver a text with present_result that shows it.\n\n{RULE_CLASH}\n\n{first}",
                n = round.number, merged = merged.join(", "))
        }
        ExecutionRole::Implementer if round.state == RoundState::Failed => {
            let failing = alondra_domain_model::spec_card::failing(&task.validation, round.number, Lang::En);
            let mut out = format!("## The validator sent your work back (round {})\n\nFix what it found, commit, and call ready_for_validation again; a new validator checks it. Never change a spec to make a check pass.\n\n{failing}", round.number);
            for failure in state.repeated_failures(&task.id) {
                out.push_str(&format!("\n\n## {subject} failed in rounds {rounds}\n\n\
                    A validator found {subject} unmet in rounds {rounds}. ready_for_validation is refused until you ask for a change of specs with request_spec_change, \
                    or ask the user with ask and get the answer: a third way of trying it would waste another round.", subject = failure.subject, rounds = failure.rounds_text()));
            }
            out.push_str(&format!("\n\n{RULE_CLASH}\n\n{first}"));
            out
        }
        ExecutionRole::Implementer if round.state == RoundState::Blocked => {
            let findings = round.findings.as_deref().unwrap_or_default();
            let not_met = alondra_domain_model::spec_card::left_failing(&task.validation, round.number, Lang::En);
            let recorded = if round.returned { format!("What round {} validated", round.number) } else { format!("Every validation of round {} is met and", round.number) };
            let not_run = if round.returned { format!("Two validators could not run all of round {n}; what they left unrun stays owed:\n\n{not_met}\n\n", n = round.number) } else { String::new() };
            format!("## The validator could not deliver validated work (round {n})\n\n\
                {recorded} stays recorded at its fingerprint. Its validator said this keeps the work from being delivered:\n\n{findings}\n\n{not_run}\
                Resolve what blocks the delivery, commit and push, then call spec_validate. When it lists something, call ready_for_validation: a new validator checks only that. \
                When it lists nothing, deliver with present_result yourself.\n\n{first}", n = round.number)
        }
        ExecutionRole::Implementer => {
            let feedback = task.final_presentation.as_ref().or(state.interactions.values().filter(|i| i.scope == alondra_domain_model::Scope::Task { task_id: task.id.clone() }).filter(|i| matches!(i.payload, InteractionPayload::Delivery { is_final: true, .. })).map(|i| &i.id).next_back());
            let said = feedback.and_then(|id| state.interactions.get(id)).and_then(|i| match &i.payload {
                InteractionPayload::Delivery { feedback, .. } => feedback.last().map(|f| f.body.trim().to_owned()),
                _ => None,
            }).filter(|said| !said.is_empty());
            let returned = round.state == RoundState::Delivered && round.items.iter().all(|item| item.state != ValidationState::Running);
            match (returned, said) {
                (true, Some(said)) => format!("## The validated delivery came back\n\nThe user answered the delivery the validator presented: «{said}». Do that work, commit, and call ready_for_validation again so a validator checks it before it reaches the user."),
                (true, None) => "## The validated delivery came back\n\nDo the work its pull request needs now, commit, and call ready_for_validation again so a validator checks it before it reaches the user.".to_owned(),
                _ => String::new(),
            }
        }
        _ => String::new(),
    }
}

/// What an implementer started because delivered work came back is told: what came back, in the
/// words of whoever sent it back, and how the work goes out again.
pub fn returned_packet(state: &DomainState, task: &Task) -> String {
    use alondra_domain_model::{Instruction, InteractionPayload, RoundState, Scope};
    let delivery = task.final_presentation.as_ref().and_then(|id| state.interactions.get(id)).or_else(|| state.interactions.values()
        .filter(|i| i.scope == Scope::Task { task_id: task.id.clone() } && matches!(i.payload, InteractionPayload::Delivery { is_final: true, .. }))
        .max_by_key(|i| i.revision));
    let feedback = delivery.and_then(|i| match &i.payload {
        InteractionPayload::Delivery { feedback, .. } => feedback.last(),
        _ => None,
    });
    let what = match feedback {
        Some(feedback) => {
            let came = match (&feedback.merge_failure, feedback.instruction) {
                (Some(failure), _) => format!("Alondra could not merge pull request #{}: {}.", failure.number, failure.reason),
                (None, Instruction::Conflicts) => "Alondra found conflicts between the delivered pull request and its base branch.".to_owned(),
                (None, _) => "The user asked for changes on the delivered work.".to_owned(),
            };
            let said = feedback.body.trim();
            if said.is_empty() { came } else { format!("{came} What it said: «{said}»") }
        }
        None => "Delivered work came back.".to_owned(),
    };
    let validated = task.validation.current().is_some_and(|round| round.state == RoundState::Delivered);
    let next = if validated {
        "Do that work, commit, and call ready_for_validation again so a validator checks it before it reaches the user."
    } else {
        "Do that work, commit and push, and deliver it again with present_result, for a pull request with its new head. When the spec engine lists something on your new commit, call ready_for_validation instead."
    };
    format!("## Delivered work came back\n\nYou start a new session for this round; the conversation of the round before is not carried over. {what}\n\n{next}")
}

// implements: delivery-card/own-decisions/returned-work
/// What the implementers before this one said they decided without asking, of the last round of
/// each pull request: whoever takes the work over answers again.
fn declared_before(state: &DomainState, task: &Task) -> Option<String> {
    let mut last = std::collections::BTreeMap::new();
    for round in &task.validation.rounds {
        // A round that names no pull request speaks of the same work as the ones that do.
        let of = state.pr_of_round(task, round).cloned();
        match of {
            None => last.clear(),
            Some(_) => drop(last.remove(&None)),
        }
        last.insert(of, round.own_decisions.as_deref().unwrap_or_default());
    }
    let entries: Vec<String> = last.into_values().flatten()
        .map(|decision| decision.markdown(alondra_core::text::Lang::En))
        .collect();
    (!entries.is_empty()).then(|| format!(
        "## What was declared as decided without asking\n\n{}\n\nWhen you hand the work over, send in own_decisions the ones that still hold together with your own.",
        entries.join("\n\n")))
}

/// What a validator started because the pull request of the delivery validated in `round` moved is
/// told: that delivery was withdrawn, and what of the new commit it validates.
fn moved_packet(task: &Task, round: u32) -> String {
    let head = task.validation.current().map(|current| current.head.as_str()).unwrap_or_default();
    let (validated, but) = if by_probata(task) {
        ("validate again only what it lists", "If that commit changed files by someone else's hand")
    } else {
        ("validate again only what it lists, commit only the ledger, push", "If that commit changed anything but the ledger")
    };
    format!("## The validated pull request moved\n\n\
        The pull request delivered after round {round} received commit {head}, so that delivery was withdrawn and you validate that commit in a new session. \
        Bring it into your worktree and call spec_validate: {validated}, and deliver again with present_result. \
        {but}, end the round with end_validation instead, naming those files: the implementer takes them.")
}

/// The plan the user approved for the task, whoever wrote it.
pub fn stage_plan(state: &DomainState, task: &Task) -> String {
    use alondra_domain_model::InteractionPayload;
    let Some(source) = state.checklists.get(&task.id).and_then(|checklist| state.interactions.get(&checklist.plan)) else { return String::new() };
    match &source.payload {
        InteractionPayload::Delivery { .. } => source.card.plan.as_deref().unwrap_or_default(),
        _ => source.body.as_str(),
    }.trim().to_owned()
}

#[cfg(test)]
#[path = "stage_packet_tests.rs"]
mod tests;
