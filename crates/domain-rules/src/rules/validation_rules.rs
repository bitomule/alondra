// implements: validation-rounds
use super::*;
use alondra_domain_model::person_judgment::{self, AskedJudgment, JudgedRule, JudgmentAnswer, OwedJudgment};
use alondra_domain_model::spec_card::{self, SpecCard, VALIDATION_PREFIX};
use alondra_domain_model::specs::{self, AmendmentState, SpecAmendment, SpecFiles};
use alondra_domain_model::validation::{self, DeliveredValidation, RoundItem, RoundState, TaskValidation, ValidationItem, ValidationKind, ValidationRecord, ValidationResult, ValidationRound, ValidationState, ValidationVerdict,
MAX_SCOPE_FILES, MAX_VALIDATION_OUTPUT, MAX_VALIDATION_RESULTS, MAX_VALIDATION_ROUNDS, MAX_VALIDATION_TEXT};
use alondra_domain_model::{stage_input, CardSpec, DeliveryTarget, ExecutionRole, OwnDecision, PrId, HandoverCause, RoleTool, StageHandover};

/// A check of the round the validator asks the user to judge.
pub(crate) struct JudgmentQuestion<'a> {
    pub card: &'a InteractionId,
    pub scope: &'a Scope,
    pub judges: &'a str,
    pub blocking: bool,
    pub why: &'a str,
    pub lang: Option<alondra_core::text::Lang>,
    pub replaces: Option<&'a InteractionId>,
    /// The rule and its evidence, as Alondra read them of the commit the round validates.
    pub asked: Option<&'a JudgedRule>,
    /// That commit, when the round follows the validator's worktree there.
    pub head: Option<&'a str>,
}

/// What the validator says of one validation, as `record_validation` takes it.
pub(crate) struct Recorded<'a> {
pub subject: &'a str,
pub kind: ValidationKind,
pub verdict: ValidationVerdict,
pub reasoning: Option<&'a str>,
pub nearest_wrong: Option<&'a str>,
pub output: Option<&'a str>,
pub evidence: &'a [String],
pub inputs: &'a str,
/// What the spec engine lists on the round's commit, as Alondra read it.
pub listed: Option<&'a [ValidationItem]>,
/// The commit Alondra read it on when the round follows the validator's worktree there: the
/// round's item takes the fingerprint read there.
pub head: Option<&'a str>,
}

fn handover(to: ExecutionRole, cause: HandoverCause) -> StageHandover {
StageHandover { to, cause, transition: None, attempts: 0, refused: false }
}

fn bounded(field: &'static str, text: Option<&str>) -> Result<Option<String>> {
    bounded_text(field, text).or_else(Problem::refused)
}

/// The round the validator of `task_id` records in and ends: the one open for it, or the one of the
/// merged work it says something is lacking in.
fn open_validation_round<'a>(domain: &'a DomainState, task_id: &TaskId) -> Result<&'a ValidationRound> {
    let task = domain.tasks.get(task_id);
    if let Some(round) = task.and_then(|task| domain.merged_work_round(task)) {
        return Ok(round);
    }
    match task.and_then(|task| task.validation.current()) {
        Some(round) if round.state == RoundState::Validating && round.generation.is_some() => Ok(round),
        _ => refuse("no_validation", "task_id",
            "No round of validation is open for you: call ready_for_validation first. It opens the round on your commit: in a task in stages its implementer calls it and a validator records inside that round; \
             the agent of a task without stages in a project with specs calls it itself and records inside the round it opens"),
    }
}

/// The implementer says its work is ready: a new execution, the validator, checks what the
/// spec engine lists on its commit. In a task without stages in a project with specs, the same
/// agent validates it: its round opens at once, with that agent as its validator. Alondra stamps
/// `head` only on a commit the spec engine reads as a project with specs, so that commit is enough
/// for it, before any delivery of the task was read as after. `named` is the pull request it
/// validates: an open round of another one whose every check is met ends to give way to it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ready_for_validation(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, named: Option<&str>, head: &str, items: &[ValidationItem], scope: &[String], unpassed: &[String], own_decisions: Option<&[OwnDecision]>, lifecycles: &mut Lifecycles) -> Result<()> {
    role_allows(domain, actor, task_id, RoleTool::ReadyForValidation)?;
    let task = domain.assigned(actor, task_id)?;
    let named = named.map(|named| domain.open_pr_named(task, named)).transpose()?;
    let itself = !task.stages.staged && (task.validates_itself() || is_commit_sha(head));
    if task.stages.staged && task.stages.role() != Some(ExecutionRole::Implementer) {
        return refuse("validation_needs_stages", "task_id",
            "In a task in stages only its implementer asks for validation, and a validator records it inside the round that call opens");
    }
    if !task.stages.staged && !itself {
        return refuse("validation_needs_stages", "task_id",
            "Alondra read no commit of this task as a project with specs: nothing here needs validating, so deliver with present_result as usual. \
             In a project with specs, commit your work in this task's worktree and call ready_for_validation again: you validate your own work in the round it opens");
    }
    let open = task.validation.current().filter(|round| itself && round.state == RoundState::Validating);
    let gives_way = open.zip(named).filter(|(round, pr)| domain.pr_of_round(task, round) != Some(&pr.id));
    if let Some((round, pr)) = gives_way {
        let left: Vec<&str> = round.items.iter().filter(|item| item.left()).map(|item| item.subject.as_str()).collect();
        if !left.is_empty() {
            return refuse("validation_open", "task_id", &format!(
                "Your round {} of validation is open with checks not met: {}. Record each as met before you validate pull request {}#{}, \
                 or end the round with end_validation saying what is not met or could not run, fix it and validate it again.",
                round.number, left.join(", "), pr.repository, pr.number));
        }
    } else if open.is_some() {
        return refuse("validation_open", "task_id",
            "Your round of validation is open: validate what it lists, record the results of each spec or suite together in one call of record_validation with `results`, then deliver, or end it with end_validation. \
             If you changed your work after the commit this round validates, for a reason outside your specs (a build the base branch broke, a conflict with it), \
             end the round with end_validation saying what changed and why, then call ready_for_validation on your new commit: it opens a new round there");
    }
    if task.stages.handover.is_some() {
        return refuse("handover_pending", "task_id", "This task already passes to another agent: end your turn");
    }
    if task.specs.amendments.iter().any(|a| matches!(a.state, AmendmentState::Requested | AmendmentState::Proposed)) {
        return refuse("spec_change_pending", "task_id",
            "A change of the specs waits for the user: the work is validated against the specs the user decides, so carry on with what does not depend on it and say it is ready once it is settled");
    }
    super::spec_rules::unwritten_refusal(domain, task_id)?;
    if task.validation.exhausted.is_some() {
        return refuse("validation_exhausted", "task_id", "The user decides how this task goes on after its last round of validation failed: wait for that answer");
    }
    if !is_commit_sha(head) {
        return refuse("worktree_unreadable", "task_id", "Alondra could not read the commit of your worktree: commit your work and call ready_for_validation again");
    }
    repeated_failure_refusal(domain, task_id)?;
    own_decisions.map_or(Ok(()), check_own_decisions)?;
    if !unpassed.is_empty() {
        return refuse("suites_not_passed", "task_id", &suites_not_passed(head, unpassed));
    }
    if items.is_empty() {
        return refuse("nothing_to_validate", "task_id", &format!(
            "The spec engine lists nothing to validate on {head}: every scenario, suite and section is valid there. Deliver with present_result as usual"));
    }
    let without_fingerprint: Vec<&str> = items.iter().filter(|item| item.inputs.trim().is_empty()).map(|item| item.subject.as_str()).collect();
    if !without_fingerprint.is_empty() {
        return refuse("invalid_input", "items", &format!(
            "No round of validation opened: the spec engine gives these checks no fingerprint on {head}, so nothing can be recorded for them: {}. \
             Something each of them reads is missing or cannot be read there: restore it, commit, and call ready_for_validation again", without_fingerprint.join(", ")));
    }
    let number = task.validation.rounds.last().map_or(1, |round| round.number + 1);
    let round = ValidationRound {
        number,
        head: head.to_owned(),
        implemented: head.to_owned(),
        pr: named.or_else(|| domain.open_pr_at(task, head)).map(|pr| pr.id.clone()),
        items: task.validation.listed(items),
        scope: scope.iter().take(MAX_SCOPE_FILES).cloned().collect(),
        own_decisions: own_decisions.filter(|_| task.stages.staged).map(without_pr),
        state: RoundState::Requested,
        generation: None,
        findings: None,
        retried: false, returned: false,
    };
    let generation = itself.then(|| task.stages.runs.last().map(|run| run.generation)).flatten();
    let round = if itself { ValidationRound { state: RoundState::Validating, generation: generation.or(Some(0)), ..round } } else { round };
    let met = gives_way.map(|(_, pr)| format!("Every check of this round is met: its agent went on to validate pull request {}#{}.", pr.repository, pr.number));
    let task = domain.tasks.get_mut(task_id).expect("assigned");
    if let Some((last, findings)) = task.validation.current_mut().zip(met) {
        last.state = RoundState::Blocked;
        last.findings = Some(findings);
    }
    task.validation.push_round(round);
    if itself {
        return Ok(());
    }
    task.stages.handover = Some(handover(ExecutionRole::Validator, HandoverCause::ReadyForValidation { round: number }));
    let input = domain.next_input(task_id);
    domain.decide(lifecycles, task_id, LifecycleRecord::Told { input, text: Some(stage_input(ExecutionRole::Validator)), answers: None })
}

/// What `suites_not_passed` says: each suite without a pass on `head`, and the one command that
/// runs and records them all.
fn check_own_decisions(list: &[OwnDecision]) -> Result<()> {
    alondra_domain_model::own_decisions::check(list).or_else(|problem| refuse("own_decisions_invalid", &problem.field, &problem.message))
}

/// The list as its author sent it: only Alondra says which pull request an entry is of.
fn without_pr(list: &[OwnDecision]) -> Vec<OwnDecision> {
    list.iter().map(|decision| OwnDecision { pr: None, ..decision.clone() }).collect()
}

// implements: delivery-card/own-decisions/validator-has-none
/// A validator declares nothing of its own, and its refusal holds no word of the implementer's.
pub(crate) fn own_decisions_of_delivery(domain: &DomainState, task_id: &TaskId, list: Option<&[OwnDecision]>, is_final: bool) -> Result<()> {
    let Some(list) = list else { return Ok(()) };
    let task = domain.task(task_id)?;
    if is_final && task.stages.staged && task.stages.role() == Some(ExecutionRole::Validator) {
        return refuse("own_decisions_invalid", "own_decisions",
            "The implementer already answered what was decided without asking, and Alondra puts it on the card: deliver again without own_decisions");
    }
    check_own_decisions(list)
}

// implements: delivery-card/own-decisions/stages
/// The card of a final delivery shows the list of whoever built the work: the sender's own, or in a
/// task in stages, when its validator delivers, the one of the last round of each delivered pull
/// request.
pub(crate) fn carry_own_decisions(domain: &DomainState, task_id: &TaskId, targets: &[DeliveryTarget], card: &mut CardSpec) {
    let Some(task) = domain.tasks.get(task_id) else { return };
    if !task.stages.staged || task.stages.role() != Some(ExecutionRole::Validator) {
        card.own_decisions = card.own_decisions.as_deref().map(without_pr);
        return;
    }
    let prs: Vec<Option<&PrId>> = targets.iter().filter_map(|target| match target {
        DeliveryTarget::PullRequest { pr_id, .. } => Some(Some(pr_id)),
        _ => None,
    }).collect();
    let prs = if prs.is_empty() { vec![None] } else { prs };
    let mut said: Option<Vec<OwnDecision>> = None;
    let mut taken = BTreeSet::new();
    for pr in prs {
        // A round handed over before its commit reached the pull request names none.
        let round = task.validation.rounds.iter().rev().find(|round| pr.is_none() || domain.pr_of_round(task, round).is_none_or(|of| Some(of) == pr));
        let Some(round) = round.filter(|round| taken.insert(round.number)) else { continue };
        if let Some(list) = round.own_decisions.as_deref() {
            let of = domain.pr_of_round(task, round);
            said.get_or_insert_with(Vec::new).extend(list.iter().map(|decision| OwnDecision { pr: of.cloned(), ..decision.clone() }));
        }
    }
    card.own_decisions = said;
}

fn suites_not_passed(head: &str, unpassed: &[String]) -> String {
    let suites: Vec<String> = unpassed.iter().map(|suite| format!("- {suite}")).collect();
    format!(
        "No round of validation opened: these suites hold no pass at their current fingerprint on {head}. Call spec_run without a component on this commit: it runs every suite not validated, \
         and a command several suites share only once. Commit the ledger entries it writes and call ready_for_validation again. A suite that fails writes no entry, \
         and a file of a suite that changed after its run leaves its entry stale.\n{}",
        suites.join("\n"))
}

/// The refusal while a scenario failed in two rounds and the implementer has not asked since.
fn repeated_failure_refusal(domain: &DomainState, task_id: &TaskId) -> Result<()> {
    let repeated = domain.repeated_failures(task_id);
    if repeated.is_empty() {
        return Ok(());
    }
    let named: Vec<String> = repeated.iter().map(|failure| format!("{} (rounds {})", failure.subject, failure.rounds_text())).collect();
    refuse("repeated_failure", "task_id", &format!(
        "No round of validation opened: a validator found {} unmet in two rounds. Another way of trying it would waste a third round: it usually asks for something a rule of the repository forbids. \
         Ask for a change of specs with request_spec_change, or ask the user with ask; once the user decides that change or answers, call ready_for_validation again.",
        named.join(", ")))
}

/// Why one validation result is refused: what `refuse` says of it.
struct Problem {
    code: &'static str,
    field: &'static str,
    message: String,
}

impl Problem {
    fn new(code: &'static str, field: &'static str, message: impl Into<String>) -> Self {
        Self { code, field, message: message.into() }
    }

    fn refused<T>(self) -> Result<T> {
        refuse(self.code, self.field, &self.message)
    }
}

/// One validation result that passed every check and waits to be stored.
struct Checked {
    subject: String,
    kind: ValidationKind,
    verdict: ValidationVerdict,
    reasoning: Option<String>,
    nearest_wrong: Option<String>,
    output: Option<String>,
    evidence: Vec<String>,
    inputs: String,
}

fn bounded_text(field: &'static str, text: Option<&str>) -> std::result::Result<Option<String>, Problem> {
    let Some(text) = text.map(str::trim).filter(|text| !text.is_empty()) else { return Ok(None) };
    if text.chars().count() > MAX_VALIDATION_TEXT {
        return Err(Problem::new("invalid_input", field, format!("Say it in at most {MAX_VALIDATION_TEXT} characters")));
    }
    Ok(Some(text.to_owned()))
}

/// Checks one result against the task's `rejected` tests: only one of those is recorded as met.
fn check_result(record: &Recorded<'_>, rejected: &[String]) -> std::result::Result<Checked, Problem> {
    if record.subject.trim().is_empty() {
        return Err(Problem::new("invalid_input", "subject", "subject is required"));
    }
    if record.inputs.trim().is_empty() {
        return Err(Problem::new("unknown_subject", "subject", format!(
            "The spec engine has no {} validation of {} on the commit this round validates: use a subject spec_validate lists",
            record.kind.as_str(), record.subject)));
    }
    if record.kind == ValidationKind::Person {
        return Err(Problem::new("person_judges", "check", format!(
            "Only the user judges {subject}: ask them with ask and judges \"{subject}\". Alondra shows them the rule with its evidence and records their answer",
            subject = record.subject.trim())));
    }
    let test = record.kind == ValidationKind::Check;
    let judged_again = record.verdict == ValidationVerdict::Met && rejected.iter().any(|subject| subject == record.subject.trim());
    if test && record.verdict != ValidationVerdict::Unmet && !judged_again {
        return Err(Problem::new("pass_from_the_ledger", "check", format!(
            "Nobody records that {} passed: its pass comes from Probata's ledger, where spec_run writes it. Record only a test that does not prove its rule, as unmet with its reasoning",
            record.subject.trim())));
    }
    let reasoning = bounded_text("reasoning", record.reasoning)?;
    if test && reasoning.is_none() {
        return Err(Problem::new("invalid_input", "reasoning", "Say in reasoning what the test checks and why that proves its rule or does not"));
    }
    let nearest_wrong = bounded_text("nearest_wrong", record.nearest_wrong)?;
    if record.verdict == ValidationVerdict::Incomplete && reasoning.is_none() {
        return Err(Problem::new("invalid_input", "reasoning", "Say in reasoning why it could not run: a missing tool, a time limit, an error before the tests started"));
    }
    if record.kind.judgment() && record.verdict != ValidationVerdict::Incomplete && reasoning.is_none() {
        return Err(Problem::new("invalid_input", "reasoning", "A judgment carries its reasoning: what you looked at and why it holds or does not"));
    }
    if record.kind == ValidationKind::Adequate && record.verdict == ValidationVerdict::Met && nearest_wrong.is_none() {
        return Err(Problem::new("invalid_input", "nearest_wrong",
            "Name in nearest_wrong the nearest wrong behaviour these tests would still accept: it shows how far the tests reach"));
    }
    if record.evidence.len() > 32 || record.evidence.iter().any(|path| specs::path_problem(path).is_some()) {
        return Err(Problem::new("invalid_input", "evidence", "Evidence is at most 32 paths of committed files, relative to the repository root"));
    }
    let output = record.output.map(str::trim).filter(|output| !output.is_empty()).map(|output| validation::tail(output, MAX_VALIDATION_OUTPUT));
    Ok(Checked {
        subject: record.subject.trim().to_owned(), kind: record.kind, verdict: record.verdict, reasoning, nearest_wrong, output,
        evidence: record.evidence.to_vec(), inputs: record.inputs.to_owned(),
    })
}

/// Stores what passed its checks in the round that is open, and moves the round's item. What is
/// found not met in a round already delivered opens it again, so the task is not delivered over it.
fn store_result(domain: &mut DomainState, task_id: &TaskId, checked: Checked, number: u32, generation: u64, revision: alondra_domain_model::Revision) {
    let task = domain.tasks.get_mut(task_id).expect("assigned");
    let test = checked.kind == ValidationKind::Check;
    if test {
        list_rejected(&mut task.validation, &checked);
    }
    task.validation.push_record(ValidationRecord {
        subject: checked.subject.clone(), kind: checked.kind, inputs: checked.inputs.clone(), verdict: checked.verdict, round: number, generation,
        reasoning: checked.reasoning.clone(), nearest_wrong: checked.nearest_wrong, output: checked.output, evidence: checked.evidence, revision,
    });
    let round = task.validation.current_mut().expect("open above");
    if round.state == RoundState::Delivered && checked.verdict == ValidationVerdict::Unmet {
        round.state = RoundState::Validating;
        if round.item_mut(&checked.subject, checked.kind).is_none() {
            round.items.push(RoundItem::pending(&ValidationItem { subject: checked.subject.clone(), kind: checked.kind, inputs: checked.inputs.clone() }, false));
        }
    }
    if let Some(item) = round.item_mut(&checked.subject, checked.kind).filter(|item| item.inputs == checked.inputs) {
        item.state = match checked.verdict {
            ValidationVerdict::Met => ValidationState::Met,
            ValidationVerdict::Unmet => ValidationState::Unmet,
            ValidationVerdict::Incomplete => ValidationState::Incomplete,
        };
        item.reason = (checked.verdict == ValidationVerdict::Incomplete).then(|| checked.reasoning.unwrap_or_default());
    }
}

/// The round lists the test `checked` judges, which it did not when the ledger holds its pass, and
/// a commit read before it was rejected no longer reads as clean.
fn list_rejected(validation: &mut TaskValidation, checked: &Checked) {
    let item = ValidationItem { subject: checked.subject.clone(), kind: checked.kind, inputs: checked.inputs.clone() };
    let round = validation.current_mut().expect("open above");
    match round.item_mut(&item.subject, item.kind) {
        Some(known) => (known.rejected, known.inputs) = (true, item.inputs.clone()),
        None => round.items.push(RoundItem::pending(&item, true)),
    }
    let own = validation.readings.iter_mut().filter(|reading| reading.repository.is_none() && reading.shared_ledger.is_some());
    for reading in own.filter(|reading| reading.rejected.iter().all(|known| known.subject != item.subject)) {
        reading.rejected.push(item.clone());
    }
}

/// The tests of `task_id` a validator rejected and none judged met since.
fn rejected_tests(domain: &DomainState, task_id: &TaskId) -> Vec<String> {
    domain.tasks[task_id].validation.rejected_tests().into_iter().map(str::to_owned).collect()
}

/// What Alondra read of the commit, applied to the round once for everything recorded at it.
fn follow_reading(round: &mut ValidationRound, head: Option<&str>, followed: &[(&str, ValidationKind, &str)], listed: Option<&[ValidationItem]>) {
    if let Some(head) = head.filter(|head| is_commit_sha(head)) {
        round.head = head.to_owned();
        for (subject, kind, inputs) in followed {
            if let Some(item) = round.item_mut(subject, *kind) {
                item.inputs = (*inputs).to_owned();
            }
        }
    }
    if let Some(listed) = listed {
        round.items = listed.iter().map(|item| round.items.iter()
            .find(|known| known.subject == item.subject && known.kind == item.kind && known.inputs == item.inputs).cloned()
            .unwrap_or_else(|| RoundItem::pending(item, false)))
            .collect();
    }
}

/// The validator records what one validation found, at the fingerprint Alondra read.
pub(crate) fn record_validation(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, record: Recorded<'_>) -> Result<()> {
    role_allows(domain, actor, task_id, RoleTool::RecordValidation)?;
    domain.assigned(actor, task_id)?;
    let round = open_validation_round(domain, task_id)?;
    let (number, generation) = (round.number, round.generation.unwrap_or_default());
    let checked = check_result(&record, &rejected_tests(domain, task_id)).or_else(Problem::refused)?;
    let revision = domain.revision + 1;
    let round = domain.tasks.get_mut(task_id).expect("assigned").validation.current_mut().expect("open above");
    follow_reading(round, record.head, &[(&checked.subject, checked.kind, &checked.inputs)], record.listed);
    store_result(domain, task_id, checked, number, generation, revision);
    Ok(())
}

/// The validator records the results of several validations in one call: Alondra checks every
/// one before it stores any, so a list with a wrong item records nothing and names each wrong one.
pub(crate) fn record_validations(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, results: &[ValidationResult],
    listed: Option<&[ValidationItem]>, head: Option<&str>) -> Result<()> {
    role_allows(domain, actor, task_id, RoleTool::RecordValidation)?;
    domain.assigned(actor, task_id)?;
    let round = open_validation_round(domain, task_id)?;
    let (number, generation) = (round.number, round.generation.unwrap_or_default());
    if results.is_empty() || results.len() > MAX_VALIDATION_RESULTS {
        return refuse("invalid_input", "results", &format!("results holds 1 to {MAX_VALIDATION_RESULTS} items"));
    }
    let mut seen: Vec<(&str, ValidationKind)> = Vec::with_capacity(results.len());
    let mut wrong = Vec::new();
    let mut checked = Vec::with_capacity(results.len());
    let rejected = rejected_tests(domain, task_id);
    for (at, result) in results.iter().enumerate() {
        let (position, subject) = (at + 1, result.subject.trim());
        if let Some(first) = seen.iter().position(|(known, kind)| *known == subject && *kind == result.kind) {
            return refuse("invalid_input", "results", &format!("item {position} repeats item {}: {subject} ({})", first + 1, result.kind.as_str()));
        }
        seen.push((subject, result.kind));
        let record = Recorded {
            subject: &result.subject, kind: result.kind, verdict: result.verdict, reasoning: result.reasoning.as_deref(),
            nearest_wrong: result.nearest_wrong.as_deref(), output: result.output.as_deref(), evidence: &result.evidence, inputs: &result.inputs,
            listed: None, head: None,
        };
        match check_result(&record, &rejected) {
            Ok(result) => checked.push(result),
            Err(problem) if result.kind == ValidationKind::Person => return problem.refused(),
            Err(problem) => wrong.push(format!("item {position} {subject} ({}): field {}, code {}: {}", result.kind.as_str(), problem.field, problem.code, problem.message)),
        }
    }
    if !wrong.is_empty() {
        return refuse("invalid_batch", "results", &format!("Nothing was recorded: {}. Fix them and send the whole list again.", wrong.join("; ")));
    }
    let revision = domain.revision + 1;
    let round = domain.tasks.get_mut(task_id).expect("assigned").validation.current_mut().expect("open above");
    let followed: Vec<(&str, ValidationKind, &str)> = checked.iter().map(|result| (result.subject.as_str(), result.kind, result.inputs.as_str())).collect();
    follow_reading(round, head, &followed, listed);
    for result in checked {
        store_result(domain, task_id, result, number, generation, revision);
    }
    Ok(())
}

/// The validator asks the user for a judgment its round waits for, with a card Alondra writes.
pub(crate) fn ask_judgment(domain: &mut DomainState, actor: &Actor, question: JudgmentQuestion<'_>, effects: &mut Vec<DomainEffect>, created: &mut Vec<String>) -> Result<()> {
    let JudgmentQuestion { card: card_id, scope, judges, blocking, why, lang, replaces, asked, head } = question;
    let Scope::Task { task_id } = scope else {
        return refuse("invalid_input", "scope", "The validator of a task asks for a judgment, with the scope of its task");
    };
    role_allows(domain, actor, task_id, RoleTool::RecordValidation)?;
    domain.assigned(actor, task_id)?;
    let subject = judges.trim();
    let round = open_validation_round(domain, task_id)?;
    let Some(rule) = asked.filter(|rule| rule.subject == subject && round.awaits_person(subject)) else {
        return refuse("not_a_person_judgment", "judges", &format!(
            "Your round waits for no judgment of a person on {subject}: judges names a check spec_validate lists as judged by a person that the user has not judged yet, as <component>/<rule> [<method>]. \
             Every other check is yours: record it with record_validation"));
    };
    refuse_blocking_during_spec_decision(domain, actor, scope, &Recipient::User, blocking)?;
    let lang = lang.unwrap_or(alondra_core::text::Lang::En);
    let card = CardSpec { replaces: replaces.cloned(), ..rule.card(why, lang) };
    domain.insert_interaction(actor, card_id, scope, &Recipient::User, &card.need, blocking, &[],
        InteractionPayload::Question { options: JudgedRule::options(lang), answer: None }, &card, Source::Question)?;
    let validation = &mut domain.tasks.get_mut(task_id).expect("assigned").validation;
    follow_reading(validation.current_mut().expect("open above"), head, &[(subject, ValidationKind::Person, &rule.inputs)], None);
    let commit = validation.current().map(|round| round.head.clone()).unwrap_or_default();
    validation.push_judgment_card(AskedJudgment { card: card_id.clone(), subject: subject.to_owned(), inputs: rule.inputs.clone(), answered: None, commit, owed: None });
    created.push(card_id.0.clone());
    effects.push(DomainEffect::NotifyUser { task_id: Some(task_id.clone()), interaction_id: card_id.clone() });
    Ok(())
}

/// The user answered a card that asked for a judgment: the option they pressed is the record of
/// that validation, when the round still validates what the card showed.
pub(crate) fn settle_judgment_card(domain: &mut DomainState, card: &InteractionId, option: &str, words: Option<&str>) {
    let Some(Scope::Task { task_id }) = domain.interactions.get(card).map(|i| i.scope.clone()) else { return };
    let Some(verdict) = person_judgment::verdict(option) else { return };
    let revision = domain.revision + 1;
    let Some(task) = domain.tasks.get(&task_id) else { return };
    let Some(AskedJudgment { subject, inputs, .. }) = task.validation.judgment_card(card).cloned() else { return };
    let counts = task.validation.current().filter(|round| round.takes_judgment(&subject, &inputs)).map(|round| (round.number, round.generation.unwrap_or_default()));
    let mut owed = None;
    if let Some((number, generation)) = counts {
        let reasoning = words.map(str::trim).filter(|words| !words.is_empty()).map(|words| clip(words, MAX_VALIDATION_TEXT));
        let met = verdict == ValidationVerdict::Met;
        let pressed = if met { "The user pressed It holds" } else { "The user pressed It does not hold" };
        owed = Some(OwedJudgment { met, reasoning: reasoning.clone().unwrap_or_else(|| pressed.to_owned()), unwritten: None });
        let checked = Checked { subject, kind: ValidationKind::Person, verdict, reasoning, nearest_wrong: None, output: None, evidence: vec![], inputs };
        store_result(domain, &task_id, checked, number, generation, revision);
    }
    let cards = &mut domain.tasks.get_mut(&task_id).expect("read above").validation.judgment_cards;
    if let Some(asked) = cards.iter_mut().find(|asked| asked.card == *card) {
        asked.owed = owed;
        asked.answered = Some(match (counts, verdict) {
            (None, _) => JudgmentAnswer::Outdated,
            (_, ValidationVerdict::Met) => JudgmentAnswer::Met,
            _ => JudgmentAnswer::Unmet,
        });
    }
}

/// Alondra tried to write a judgment to Probata's ledger: it is no longer owed, or the node hears
/// why it still is.
pub(crate) fn record_judgment_ledger(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, card: &InteractionId, unwritten: Option<&str>,
    effects: &mut Vec<DomainEffect>) -> Result<()> {
    system(actor)?;
    let Some(asked) = domain.task(task_id)?.validation.judgment_card(card).filter(|asked| asked.owed.is_some()).cloned() else { return Ok(()) };
    let cards = &mut domain.tasks.get_mut(task_id).expect("found above").validation.judgment_cards;
    let Some(kept) = cards.iter_mut().find(|kept| kept.card == *card) else { return Ok(()) };
    if let Some(why) = unwritten {
        if let Some(owed) = &mut kept.owed {
            owed.unwritten = Some(clip(why, MAX_VALIDATION_TEXT));
        }
        let commit = asked.commit.get(..10).unwrap_or(&asked.commit);
        return notify(domain, task_id, None, &format!(
            "The user's judgment of {} is kept for commit {commit} and is not in the ledger yet: {why}. Alondra tries again when you next ask for validation or deliver, and writes it only at the files the card showed.",
            asked.subject), effects);
    }
    kept.owed = None;
    Ok(())
}

/// The validator ends its round without delivering. What failed goes back to the implementer,
/// up to three rounds in a row, and so do commits the PR received after the implementer handed it
/// over; what it could not run goes to one new validator, then to the user. A round whose every
/// validation is met ends as blocked: something outside the specs keeps it from being delivered,
/// and an implementer resolves it without the round counting as failed. Alondra decides on the
/// states of the round's validations, never on the findings.
/// The pull request `pr_id` of `task_id` was closed without merging: the open round on its commit,
/// or the one left once no other pull request of its repository is open, validates what nobody will
/// deliver, so it ends. A validator on it, or coming for it, hands the work to an implementer.
pub(crate) fn end_round_of_closed_pr(domain: &mut DomainState, task_id: &TaskId, pr_id: &PrId, lifecycles: &mut Lifecycles) -> Result<()> {
    let (Some(task), Some(pr)) = (domain.tasks.get(task_id), domain.pull_requests.get(pr_id)) else { return Ok(()) };
    let Some(round) = task.validation.open_round() else { return Ok(()) };
    let of_its_commit = round.pr.as_ref() == Some(pr_id) || round.head == pr.head || round.implemented == pr.head;
    let own_repository = task.validation.reading_of(&pr.head, false).is_none_or(|reading| reading.repository.is_none());
    let last_of_its_repository = own_repository && !domain.open_prs(task)
        .any(|other| other.host == pr.host && normalize_pr_repository(&other.repository) == normalize_pr_repository(&pr.repository));
    if !of_its_commit && !last_of_its_repository {
        return Ok(());
    }
    let (number, held) = (round.number, task.round_awaiting_validator().is_some());
    let findings = format!("Pull request {}#{} was closed without merging, so nobody will deliver the commit this round validates.", pr.repository, pr.number);
    let task = domain.tasks.get_mut(task_id).expect("found above");
    let staged = task.stages.staged;
    let round = task.validation.current_mut().expect("open above");
    round.state = RoundState::Blocked;
    for item in round.items.iter_mut().filter(|item| item.state == ValidationState::Running) {
        item.state = ValidationState::Incomplete;
        item.reason = Some(findings.clone());
    }
    round.findings = Some(findings);
    if !staged || !held {
        return Ok(());
    }
    task.stages.handover = Some(handover(ExecutionRole::Implementer, HandoverCause::ValidationBlocked { round: number }));
    let input = domain.next_input(task_id);
    domain.decide(lifecycles, task_id, LifecycleRecord::Told { input, text: Some(stage_input(ExecutionRole::Implementer)), answers: None })
}

pub(crate) fn end_validation(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, findings: &str,
    effects: &mut Vec<DomainEffect>, created: &mut Vec<String>, lifecycles: &mut Lifecycles) -> Result<()> {
    role_allows(domain, actor, task_id, RoleTool::EndValidation)?;
    domain.assigned(actor, task_id)?;
    let round = open_validation_round(domain, task_id)?;
    let Some(findings) = bounded("findings", Some(findings))? else {
        return refuse("invalid_input", "findings", "Say what failed and why, so the implementer can fix it");
    };
    if domain.merged_work_round(&domain.tasks[task_id]).is_some() {
        return return_merged_work(domain, task_id, findings, lifecycles);
    }
    let unmet = round.items.iter().any(|item| item.state == ValidationState::Unmet);
    let owed = round.owed().count() > 0;
    let moved = round.head != round.implemented;
    let (number, retried) = (round.number, round.retried);
    let returned_before = domain.tasks[task_id].validation.rounds.iter().any(|round| round.returned);
    let task = domain.tasks.get_mut(task_id).expect("assigned");
    let itself = task.validates_itself();
    let round = task.validation.current_mut().expect("open above");
    round.findings = Some(findings.clone());
    if !unmet && !owed && !moved {
        round.state = RoundState::Blocked;
        if task.validates_itself() {
            let text = format!(
                "Your round of validation ended as blocked: every validation of it is met and stays recorded, and you said this keeps the work from being delivered: {findings}. \
                 Fix what blocks the delivery, commit and push, then call ready_for_validation: it lists what the spec engine finds not valid on your new commit, \
                 and you validate only that. When it answers nothing_to_validate, deliver with present_result.");
            return tell(domain, task_id, text, lifecycles);
        }
        task.stages.handover = Some(handover(ExecutionRole::Implementer, HandoverCause::ValidationBlocked { round: number }));
    } else if unmet || moved {
        round.state = RoundState::Failed;
        if unmet {
            task.validation.failed = task.validation.failed.saturating_add(1);
        }
        if unmet && task.validation.failed >= MAX_VALIDATION_ROUNDS {
            let card_id = InteractionId(format!("{VALIDATION_PREFIX}{}-{number}", task_id.0));
            task.validation.exhausted = Some(card_id.clone());
            let specs = task.specs.approved.is_some();
            let body = SpecCard::ValidationExhausted { task: task_id.0.clone(), round: number, specs };
            return raise_spec_card(domain, &card_id, task_id, &body, effects, created);
        }
        if task.validates_itself() {
            let unmet: Vec<String> = round_unmet(task);
            let text = format!(
                "Your round of validation ended with what is not met: {}. Fix it in your work, commit, and call ready_for_validation again to validate it once more. Your findings: {findings}",
                unmet.join(", "));
            return tell(domain, task_id, text, lifecycles);
        }
        task.stages.handover = Some(handover(ExecutionRole::Implementer, HandoverCause::ValidationFailed { round: number }));
    } else {
        round.state = RoundState::Interrupted;
        for item in round.items.iter_mut().filter(|item| item.state == ValidationState::Running) {
            item.state = ValidationState::Incomplete;
            item.reason = Some(findings.clone());
        }
        if retried && !returned_before {
            round.returned = true;
            round.state = RoundState::Blocked;
            if itself {
                let text = format!(
                    "Two validators could not run all of your round, and they said why: {findings}. Fix what keeps it from running, commit and push, then call ready_for_validation: \
                     it lists what your new commit still needs validated.");
                return tell(domain, task_id, text, lifecycles);
            }
            task.stages.handover = Some(handover(ExecutionRole::Implementer, HandoverCause::ValidationBlocked { round: number }));
        } else if retried {
            let card_id = InteractionId(format!("{VALIDATION_PREFIX}{}-{number}-stuck", task_id.0));
            if domain.interactions.contains_key(&card_id) {
                let task = domain.tasks.get_mut(task_id).expect("assigned");
                if task.validation.exhausted.as_ref() == Some(&card_id) {
                    return refuse("validation_stuck", "task_id", "The user already decides how this task goes on: end your turn");
                }
                task.validation.current_mut().expect("open above").state = RoundState::Blocked;
                if task.validates_itself() {
                    let text = format!(
                        "Your round of validation again ended without running all of it, after the user already chose how it goes on: {findings}. \
                         It ends as blocked. Fix what keeps it from running, commit and push, then call ready_for_validation.");
                    return tell(domain, task_id, text, lifecycles);
                }
                task.stages.handover = Some(handover(ExecutionRole::Implementer, HandoverCause::ValidationBlocked { round: number }));
                let input = domain.next_input(task_id);
                return domain.decide(lifecycles, task_id, LifecycleRecord::Told { input, text: Some(stage_input(ExecutionRole::Implementer)), answers: None });
            }
            domain.tasks.get_mut(task_id).expect("assigned").validation.exhausted = Some(card_id.clone());
            let body = SpecCard::ValidationStuck { task: task_id.0.clone(), round: number };
            return raise_spec_card(domain, &card_id, task_id, &body, effects, created);
        } else {
            round.retried = true;
            if itself {
                let text = format!(
                    "Your round of validation ended without running all of it: {findings}. Fix what kept it from running, commit, and call ready_for_validation again.");
                return tell(domain, task_id, text, lifecycles);
            }
            task.stages.handover = Some(handover(ExecutionRole::Validator, HandoverCause::ValidatorRetry { round: number }));
        }
    }
    let to = domain.tasks[task_id].stages.handover.as_ref().expect("set above").to;
    let input = domain.next_input(task_id);
    domain.decide(lifecycles, task_id, LifecycleRecord::Told { input, text: Some(stage_input(to)), answers: None })
}

/// The validator says what the merged work of `task_id` lacks: the task goes back to work and an
/// implementer takes the findings to a new pull request. The user is asked nothing, however many
/// rounds failed before.
fn return_merged_work(domain: &mut DomainState, task_id: &TaskId, findings: String, lifecycles: &mut Lifecycles) -> Result<()> {
    let lifecycle = domain.lifecycle(lifecycles, task_id)?;
    let delivery = lifecycle.delivery().filter(|_| lifecycle.in_review()).cloned();
    let task = domain.tasks.get_mut(task_id).expect("assigned");
    let after_merge = task.wrap_up.post_merge_work.as_ref().map(|work| work.reason.clone());
    let round = task.validation.current_mut().expect("open above");
    let number = round.number;
    let unmet = round.items.iter().any(|item| item.state == ValidationState::Unmet);
    for item in round.items.iter_mut().filter(|item| item.state == ValidationState::Running) {
        item.state = ValidationState::Incomplete;
        item.reason = Some(findings.clone());
    }
    round.findings = Some(findings);
    let cause = if unmet {
        round.state = RoundState::Failed;
        HandoverCause::ValidationFailed { round: number }
    } else {
        round.state = RoundState::Blocked;
        HandoverCause::ValidationBlocked { round: number }
    };
    task.stages.handover = Some(handover(ExecutionRole::Implementer, cause));
    let mut text = stage_input(ExecutionRole::Implementer);
    let Some(delivery) = delivery else {
        let input = domain.next_input(task_id);
        return domain.decide(lifecycles, task_id, LifecycleRecord::Told { input, text: Some(text), answers: None });
    };
    if let Some(reason) = after_merge {
        text.push_str(&format!("\n\nWhat this task had left for after the merge is still to be done: «{reason}». Declare it again with post_merge_work before you hand over the new pull request."));
    }
    domain.invalidate(task_id);
    domain.tasks.get_mut(task_id).expect("assigned").wrap_up = WrapUp::default();
    domain.hand_back(task_id, &delivery, text, lifecycles).map(drop)
}

/// What Alondra read of a validator's delivery once it passed the gate, for its card.
pub(crate) fn record_delivered_validation(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, delivered: &DeliveredValidation) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    domain.tasks.get_mut(task_id).expect("checked above").validation.push_delivered(delivered.clone());
    Ok(())
}

/// The validator delivered: its round is over.
pub(crate) fn validator_delivered(domain: &mut DomainState, task_id: &TaskId) {
    let Some(task) = domain.tasks.get_mut(task_id) else { return };
    if task.stages.role() != Some(ExecutionRole::Validator) && !task.validates_itself() {
        return;
    }
    if let Some(round) = task.validation.current_mut().filter(|round| round.state == RoundState::Validating) {
        round.state = RoundState::Delivered;
        task.validation.failed = 0;
    }
}

/// The PR of the validator's delivery received a commit after it: a new validator validates that
/// commit, and only what changed fingerprint is owed. Code in that commit is not the implementer's:
/// the validator never delivers it, it ends the round so the implementer takes it.
pub(crate) fn validated_head_moved(domain: &mut DomainState, task_id: &TaskId, head: &str) -> Option<String> {
    let task = domain.tasks.get_mut(task_id)?;
    if task.stages.role() != Some(ExecutionRole::Validator) || task.stages.handover.is_some() {
        return None;
    }
    let round = task.validation.current_mut().filter(|round| round.state == RoundState::Delivered)?;
    round.head = head.to_owned();
    round.state = RoundState::Validating;
    round.generation = None;
    let number = round.number;
    task.stages.handover = Some(handover(ExecutionRole::Validator, HandoverCause::HeadMoved { round: number }));
    Some(format!(
        "The validated pull request received commit {head} after its delivery, so the delivery was withdrawn. Bring that commit into your worktree, call spec_validate, \
         validate again only what it lists (record the results of each spec or suite together in one call of record_validation with `results`), commit only the ledger, push, and deliver again with present_result. \
         If that commit changed anything but the ledger, end the round with end_validation instead, naming those files: the implementer takes them."))
}

/// Delivered work came back: the user asked for changes on it, Alondra found conflicts with its
/// base, or its merge failed. A staged task's implementer does it in a new session, even when an
/// implementer delivered it; a task without stages starts a new session of its own.
pub(crate) fn return_to_implementer(domain: &mut DomainState, task_id: &TaskId) {
    let Some(task) = domain.tasks.get_mut(task_id) else { return };
    if !task.stages.staged {
        task.stages.returned = true;
        return;
    }
    if matches!(task.stages.role(), Some(ExecutionRole::Implementer | ExecutionRole::Validator)) && task.stages.handover.is_none() {
        task.stages.handover = Some(handover(ExecutionRole::Implementer, HandoverCause::WorkReturned));
    }
}

/// The user decided how the task goes on after its validation could not succeed.
pub(crate) fn settle_validation_card(domain: &mut DomainState, actor: &Actor, card: &InteractionId, option: &str, words: Option<&str>,
    effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    let Some(i) = domain.interactions.get(card).filter(|i| i.system_card == Some(SystemCard::SpecChange) && i.author == Author::System) else { return Ok(()) };
    let Scope::Task { task_id } = i.scope.clone() else { return Ok(()) };
    let Some(body @ (SpecCard::ValidationExhausted { .. } | SpecCard::ValidationStuck { .. })) = SpecCard::from_body(&i.body) else { return Ok(()) };
    let Some(task) = domain.tasks.get(&task_id).filter(|task| !task.over() && task.validation.exhausted.as_ref() == Some(card)) else { return Ok(()) };
    let round = match body {
        SpecCard::ValidationExhausted { round, .. } | SpecCard::ValidationStuck { round, .. } => round,
        _ => unreachable!("matched above"),
    };
    let failing = spec_card::failing(&task.validation, round, alondra_core::text::Lang::En);
    let said = words.map(str::trim).filter(|words| !words.is_empty()).map(|words| format!(" The user wrote: «{words}»")).unwrap_or_default();
    if option == spec_card::CANCEL {
        domain.tasks.get_mut(&task_id).expect("checked above").validation.exhausted = None;
        return domain.close_task(actor, &task_id, effects, lifecycles);
    }
    let task = domain.tasks.get_mut(&task_id).expect("checked above");
    task.validation.exhausted = None;
    task.validation.failed = 0;
    if task.validates_itself() {
        let text = match option {
            spec_card::STRONGER | spec_card::VALIDATE_AGAIN => format!("The user asked you to go on with the work and validate it again.{said}\n\n{failing}"),
            spec_card::CHANGE_SPECS => format!("The user chose to change the specs these checks rest on: draft the change with request_spec_change.{said}\n\n{failing}"),
            _ => return Ok(()),
        };
        return tell(domain, &task_id, text, lifecycles);
    }
    let next = match option {
        spec_card::STRONGER => {
            if let Some(author) = task.stages.selections.get(&ExecutionRole::Author).cloned() {
                task.stages.selections.insert(ExecutionRole::Implementer, author);
            }
            handover(ExecutionRole::Implementer, HandoverCause::ValidationDecided { round })
        }
        spec_card::CHANGE_SPECS if task.specs.approved.is_some() => {
            let next = task.specs.amendments.iter().filter_map(|a| a.id.strip_prefix('a')?.parse::<u64>().ok()).max().unwrap_or(0) + 1;
            let id = format!("a{next}");
            let reason = clip(&format!("A validator sent the work back three times; the user chose to change the specs these checks rest on.{said}\n\n{failing}"), alondra_domain_model::specs::MAX_SPEC_REASON);
            task.specs.amended(SpecAmendment { id: id.clone(), reason, state: AmendmentState::Requested, files: SpecFiles::new(), before: BTreeMap::new(), check: None, card: None, words: words.map(str::to_owned), summary: None, by_user: None });
            handover(ExecutionRole::Author, HandoverCause::SpecChangeRequested { amendment: id })
        }
        spec_card::VALIDATE_AGAIN => {
            if let Some(round) = task.validation.current_mut() {
                round.retried = false;
            }
            handover(ExecutionRole::Validator, HandoverCause::ValidatorRetry { round })
        }
        _ => return Ok(()),
    };
    let to = next.to;
    task.stages.handover = Some(next);
    let input = domain.next_input(&task_id);
    domain.decide(lifecycles, &task_id, LifecycleRecord::Told { input, text: Some(stage_input(to)), answers: None })
}

/// What Alondra read of a commit of the task, kept for the guard of its delivery.
pub(crate) fn record_commit_reading(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, reading: &alondra_domain_model::CommitReading) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    if !is_commit_sha(&reading.commit) || [&reading.since, &reading.base, &reading.tip].into_iter().flatten().any(|commit| !is_commit_sha(commit)) {
        return refuse("invalid_input", "reading", "A reading names full commit shas");
    }
    if reading.base.is_none() && reading.problems.is_empty() {
        return refuse("invalid_input", "reading", "A reading compares the commit with its base, or says why it could not");
    }
    if !reading.bounded() {
        return refuse("invalid_input", "reading", "A reading holds more than a task keeps of one commit");
    }
    domain.tasks.get_mut(task_id).expect("checked above").validation.push_reading(reading.clone());
    Ok(())
}

/// Whether `id` names a scenario of the task: one of its approved specs, or one its validation checked.
/// In a project Probata reads, the approved specs are what it read of them, not only what a round
/// still owed.
pub(crate) fn task_scenario(domain: &DomainState, task_id: &TaskId, id: &str) -> bool {
    let Some(task) = domain.tasks.get(task_id) else { return false };
    let Some((spec, scenario)) = id.split_once('/') else { return false };
    let approved = task.specs.approved.iter().flat_map(|approved| approved.files.iter().map(move |(path, text)| (path, text, &approved.dirs)))
        .filter(|(path, _, dirs)| dirs.kind(path) == Some(alondra_domain_model::SpecFileKind::Spec))
        .filter_map(|(path, text, _)| alondra_domain_model::specs::engine::read_spec(path, text.as_ref()?.text()?.as_bytes()).ok())
        .any(|read| read.id == spec && read.scenarios.iter().any(|s| s.id == scenario));
    let named = alondra_domain_model::probata_name(id);
    approved || task.specs.approved.as_ref().is_some_and(|approved| approved.names_rule(&named))
        || task.validation.rounds.iter().flat_map(|round| &round.items).any(|item| item.cites(id) || item.cites(&named))
        || task.validation.delivered.iter().flat_map(|delivered| &delivered.specs).flat_map(|spec| &spec.scenarios).any(|s| s.id == id || s.id == named)
}

/// The validations of the task's current round found not met, by subject.
fn round_unmet(task: &Task) -> Vec<String> {
    task.validation.current().into_iter().flat_map(|round| &round.items)
        .filter(|item| item.state == ValidationState::Unmet)
        .map(|item| match task.validation.record(&item.subject, item.kind, &item.inputs).and_then(|record| record.reasoning.as_deref()).filter(|_| item.rejected) {
            Some(why) => format!("{} (the test does not prove its rule: {why})", item.subject),
            None => item.subject.clone(),
        }).collect()
}
