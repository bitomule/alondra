//! The user's edit of a task's specs: saved, applied or discarded.
use super::lifecycle_tests::{exec, must, node, user};
use super::requested_changes_tests::{accepting, merging, waiting_delivery};
use super::several_prs_tests as prs;
use super::task_flow_tests as flow;
use super::spec_tests::{answer, drafted_with, implementing, plan_card, plan_id, running, specs_of, told, written};
use super::specs_tests::Mem;
use super::validation_tests::{hand_over, handover, validating};
use super::*;
use crate::specs::{self, AmendmentState, SpecContent};
use serde_json::json;

const REFUNDS: &str = "specs/billing/refunds.feature";
const RECEIPTS: &str = "specs/billing/receipts.feature";
const OLD: &str = "Feature: Refunds\n\n  Scenario: Refund in full\n    Given a paid order of 30 EUR\n    Then the customer receives 30 EUR\n";
const NEW: &str = "Feature: Refunds\n\n  Scenario: Refund in full\n    Given a paid order of 30 EUR\n    Then the customer receives 30 EUR and a receipt\n";
const RECEIPT: &str = "Feature: Receipts\n\n  Scenario: Receipt by email\n    Then an email is sent\n";
const HOLDS_NOT: &str = "Feature: Refunds\n\n  Scenario: Refund in full\n    When the order is refunded\n";

fn checked() -> SpecCheck {
    SpecCheck { mode: SpecMode::Committed, dirs: SpecDirs { probata: true, ..Default::default() }, ..Default::default() }
}

fn texts(entries: &[(&str, &str)]) -> specs::SpecFiles {
    entries.iter().map(|(path, text)| ((*path).to_owned(), Some(SpecContent::Text((*text).to_owned())))).collect()
}

fn id() -> TaskId {
    "t".into()
}

/// The task of a Probata project whose approved specs hold the two files of the background.
fn probata(mut s: DomainState) -> DomainState {
    let specs = &mut s.tasks.get_mut(&id()).unwrap().specs;
    if specs.approved.is_none() {
        specs.approve(&"approved".into(), 1, SpecLevel::Light, &texts(&[]), &checked());
    }
    let approved = specs.approved.as_mut().unwrap();
    approved.dirs.probata = true;
    approved.files.extend(texts(&[(REFUNDS, OLD), (RECEIPTS, RECEIPT)]));
    approved.unwritten.clear();
    s
}

fn building() -> DomainState {
    probata(implementing())
}

fn plan_waits() -> DomainState {
    let mut s = running(true);
    let files = vec![SpecFile::of(REFUNDS.into(), Some(SpecContent::Text(OLD.into()))), SpecFile::of(RECEIPTS.into(), Some(SpecContent::Text(RECEIPT.into())))];
    must(&mut s, node("a"), Command::ProposeSpecs { task_id: id(), level: SpecLevel::Light, files, check: checked(),
        summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what was paid")) });
    must(&mut s, Actor::System, plan_card());
    s
}

fn held(s: &DomainState, path: &str) -> Option<String> {
    let specs = specs_of(s);
    let content = specs.draft.as_ref().and_then(|draft| draft.files.get(path))
        .or_else(|| specs.approved.as_ref().and_then(|approved| approved.files.get(path)));
    content.and_then(|content| content.as_ref()?.text().map(str::to_owned))
}

fn version(s: &DomainState) -> Option<Revision> {
    specs_of(s).edit.as_ref().map(|edit| edit.version)
}

fn saving(s: &DomainState, expected: Option<Revision>, files: &[(&str, &str)]) -> Command {
    let reading = EditReading { held: files.iter().map(|(path, _)| ((*path).to_owned(), held(s, path))).collect(), check: SpecCheck::default() };
    let files = files.iter().map(|(path, text)| SavedSpecFile { path: (*path).into(), text: (*text).into(), from: None, removed: false }).collect();
    Command::SaveSpecEdit { task_id: id(), expected, files, at: 7, reading }
}

fn save(s: &mut DomainState, files: &[(&str, &str)]) -> Result<CommandOutcome, DomainError> {
    let command = saving(s, version(s), files);
    exec(s, user(), command)
}

fn reading(s: &DomainState) -> EditReading {
    let paths = specs_of(s).edit.iter().flat_map(|edit| edit.files.keys());
    EditReading { held: paths.map(|path| (path.clone(), held(s, path))).collect(), check: checked() }
}

fn applying(s: &DomainState) -> Command {
    Command::ApplySpecEdit { task_id: id(), expected: version(s).unwrap_or_default(), reading: reading(s) }
}

fn apply(s: &mut DomainState) -> Result<CommandOutcome, DomainError> {
    let command = applying(s);
    exec(s, user(), command)
}

fn discard(s: &mut DomainState) -> Result<CommandOutcome, DomainError> {
    exec(s, user(), Command::DiscardSpecEdit { task_id: id() })
}

fn refusal(result: Result<CommandOutcome, DomainError>) -> (String, String) {
    let error = result.expect_err("refused");
    (error.code.to_string(), error.message.to_string())
}

fn both(s: &DomainState) -> (Option<alondra_domain_model::specs::SpecDraft>, Option<alondra_domain_model::specs::ApprovedSpecs>) {
    (specs_of(s).draft.clone(), specs_of(s).approved.clone())
}

// spec: task-flow/spec-edits/kept [unit]
#[test]
fn a_saved_edit_is_kept_with_the_task() {
    for mut s in [plan_waits(), building()] {
        let before = both(&s);
        save(&mut s, &[(REFUNDS, NEW)]).unwrap();
        let stored = serde_json::to_string(specs_of(&s)).unwrap();
        let restarted: TaskSpecs = serde_json::from_str(&stored).unwrap();
        let edit = restarted.edit.expect("kept after a restart");
        assert_eq!(edit.files.keys().collect::<Vec<_>>(), [REFUNDS]);
        assert_eq!((edit.files[REFUNDS].text.as_str(), edit.user_id.as_str(), edit.saved_at), (NEW, specs_of(&s).edit.as_ref().unwrap().user_id.as_str(), 7));
        assert_eq!(both(&s), before);
    }
}

// spec: task-flow/spec-edits/older-state-reads [unit]
#[test]
fn a_state_written_before_edits_existed_reads_with_none() {
    let mut s = plan_waits();
    let mut stored = serde_json::to_value(specs_of(&s)).unwrap();
    assert!(stored.as_object_mut().unwrap().remove("edit").is_none(), "no edit is not stored");
    let restarted: TaskSpecs = serde_json::from_value(stored).unwrap();
    assert_eq!(restarted.edit, None);
    s.tasks.get_mut(&id()).unwrap().specs = restarted;
    answer(&mut s, plan_id(), Hold::APPROVE, None).unwrap();
}

// spec: task-flow/spec-edits/only-what-changed [unit]
#[test]
fn an_edit_holds_only_the_files_that_differ() {
    let mut s = building();
    let other = RECEIPT.replace("email", "post");
    save(&mut s, &[(REFUNDS, NEW), (RECEIPTS, &other)]).unwrap();
    save(&mut s, &[(RECEIPTS, RECEIPT)]).unwrap();
    assert_eq!(specs_of(&s).edit.as_ref().unwrap().files.keys().collect::<Vec<_>>(), [REFUNDS]);
    save(&mut s, &[(REFUNDS, OLD)]).unwrap();
    assert_eq!(specs_of(&s).edit, None);
}

// spec: task-flow/spec-edits/only-the-user [unit]
#[test]
fn only_the_user_edits() {
    let mut s = building();
    save(&mut s, &[(REFUNDS, NEW)]).unwrap();
    let kept = specs_of(&s).edit.clone();
    let save = saving(&s, version(&s), &[(REFUNDS, OLD)]);
    let apply = applying(&s);
    for (actor, command) in [(node("b"), save), (Actor::Orchestrator { generation: 0 }, apply), (node("b"), Command::DiscardSpecEdit { task_id: id() })] {
        assert_eq!(refusal(exec(&mut s, actor, command)).0, "forbidden");
        assert_eq!(specs_of(&s).edit, kept);
    }
}

// spec: task-flow/spec-edits/two-terminals [unit]
#[test]
fn two_terminals_save_the_same_edit() {
    let mut s = building();
    save(&mut s, &[(RECEIPTS, "Feature: Receipts by post\n")]).unwrap();
    let opened = version(&s);
    let first = saving(&s, opened, &[(REFUNDS, NEW)]);
    let second = saving(&s, opened, &[(REFUNDS, HOLDS_NOT)]);
    must(&mut s, user(), first);
    assert_eq!(refusal(exec(&mut s, user(), second)), ("stale_edit".into(), "This edit changed in another terminal".into()));
    assert_eq!(specs_of(&s).edit.as_ref().unwrap().files[REFUNDS].text, NEW);
}

// spec: task-flow/spec-edits/discarded [unit]
#[test]
fn a_discarded_edit_is_gone() {
    let mut s = building();
    save(&mut s, &[(REFUNDS, NEW), (RECEIPTS, "Feature: Receipts by post\n")]).unwrap();
    let before = both(&s);
    discard(&mut s).unwrap();
    assert_eq!(specs_of(&s).edit, None);
    assert_eq!(both(&s), before);
}

// spec: task-flow/spec-edits/limits [unit]
#[test]
fn an_edit_has_limits() {
    let mut s = building();
    let paths: Vec<String> = (0..64).map(|n| format!("specs/billing/new-{n}.feature")).collect();
    let many: Vec<(&str, &str)> = paths.iter().map(|path| (path.as_str(), NEW)).collect();
    save(&mut s, &many).unwrap();
    let kept = specs_of(&s).edit.clone();
    assert_eq!(refusal(save(&mut s, &[(REFUNDS, NEW)])).1, "An edit changes at most 64 files");
    assert_eq!(specs_of(&s).edit, kept);

    let mut s = building();
    let large = "x".repeat(131_073);
    assert_eq!(refusal(save(&mut s, &[(REFUNDS, &large)])).1, "A file edited here holds at most 128 KiB");
    assert_eq!(refusal(save(&mut s, &[("src/billing.rs", "fn main() {}")])).1, "Only the files Probata reads as specs are edited");
    assert_eq!(specs_of(&s).edit, None);
}

// spec: task-specs-screen/edits-on-the-map/edited-by-the-user [unit]
#[test]
fn applying_to_a_waiting_plan_replaces_what_its_card_counts() {
    let mut s = plan_waits();
    save(&mut s, &[(REFUNDS, NEW)]).unwrap();
    assert_eq!(specs_of(&s).draft.as_ref().unwrap().check.probata, None);
    apply_marked(&mut s);
    assert_eq!(specs_of(&s).draft.as_ref().unwrap().check.probata, marked().probata);
}

// spec: task-specs-screen/edits-on-the-map/delivery-with-requested-changes-too [unit]
#[test]
fn merging_discards_the_edit_and_drops_the_requested_changes_at_once() {
    let (s, _) = waiting_delivery(&[7], false, 3);
    let mut s = probata(s);
    save(&mut s, &[(REFUNDS, NEW)]).unwrap();
    let take = Command::DiscardingSpecEdit { take: Box::new(Command::DroppingRequestedChanges { take: Box::new(merging(7)) }) };
    prs::must(&mut s, prs::user(), take);
    assert_eq!(specs_of(&s).edit, None);
    assert!(specs_of(&s).requested.0.is_empty());
    assert!(s.merge_authorizations.values().any(|authorization| authorization.valid));
}

// spec: task-flow/spec-edits/goes-back [unit]
#[test]
fn work_sent_back_by_an_edit_is_delivered_only_once_what_it_left_stale_is_valid() {
    let stale = vec![ValidationItem { subject: "billing.partial/part".into(), kind: ValidationKind::Adequate, inputs: "sha256:edited".into() }];
    let head = "3333333333333333333333333333333333333333";
    let read = |owed: Vec<ValidationItem>, since: Option<&str>| Command::RecordCommitReading { task_id: id(), reading: CommitReading {
        commit: head.into(), worktree: true, specs: true, owed, problems: vec![], since: since.map(str::to_owned), changed: vec![], base: Some("b".repeat(40)), tip: None, pr_base: None,
        default_branch: Some("main".into()), spec_changes: vec![], uncovered: vec![], uncovered_count: 0, rejected: vec![], repository: None, merged: None, shared_ledger: None,
    } };
    let delivery = |name: &str| Command::PresentResult {
        attachments: vec![], task_id: id(), interaction_id: name.into(), body: "Partial refunds work".into(),
        targets: vec![DeliveryTarget::Text { text: "Done".into() }], is_final: true, nothing_to_review: false,
        checklist: vec![ChecklistMark { item: "1".into(), evidence: vec![Evidence { kind: EvidenceKind::Scenario, value: "billing.partial/part".into(), detail: None }] }],
        card: CardSpec::delivery("Review the result", &[], true),
    };
    let mut s = probata(validating());
    save(&mut s, &[(REFUNDS, NEW)]).unwrap();
    apply(&mut s).unwrap();
    let record = written(&s);
    must(&mut s, Actor::System, record);
    hand_over(&mut s, "d", 4);
    must(&mut s, Actor::System, read(stale.clone(), None));
    assert_eq!(refusal(exec(&mut s, node("d"), delivery("early"))).0, "validation_required");

    must(&mut s, node("d"), Command::ReadyForValidation { pull_request: None, task_id: id(), head: head.into(), items: stale, scope: vec![], unpassed: vec![] });
    hand_over(&mut s, "e", 5);
    assert_eq!(refusal(exec(&mut s, node("e"), delivery("unchecked"))).0, "validation_pending");
    must(&mut s, node("e"), Command::RecordValidation {
        task_id: id(), subject: "billing.partial/part".into(), check: ValidationKind::Adequate, verdict: ValidationVerdict::Met,
        reasoning: Some("The test asserts the receipt".into()), nearest_wrong: Some("No receipt".into()), output: None, evidence: vec![],
        inputs: "sha256:edited".into(), listed: None, head: None,
    });
    must(&mut s, Actor::System, read(vec![], Some(head)));
    must(&mut s, node("e"), delivery("checked"));
    assert_eq!(s.tasks[&id()].final_presentation, Some("checked".into()));
}

// spec: task-flow/spec-edits/applied-to-a-waiting-plan [unit]
#[test]
fn applying_while_the_plan_waits_changes_the_proposal() {
    let mut s = plan_waits();
    save(&mut s, &[(REFUNDS, NEW)]).unwrap();
    apply(&mut s).unwrap();
    let draft = specs_of(&s).draft.clone().expect("still a proposal");
    assert!(draft.edited);
    assert_eq!(crate::specs_tests::text(&draft.files, REFUNDS), Some(NEW));
    assert_eq!(specs_of(&s).edit, None);
    answer(&mut s, plan_id(), Hold::APPROVE, None).unwrap();
    assert_eq!(crate::specs_tests::text(&specs_of(&s).approved.as_ref().unwrap().files, REFUNDS), Some(NEW));
}

fn marked() -> SpecCheck {
    let rule = |reference: &str, title: &str, change: &str| json!({ "view": "rule", "ref": reference, "title": title, "parent": "billing/refunds", "change": change });
    let mut renamed = rule("billing/refunds/receipt-by-post", "Receipt by post", "renamed");
    renamed["was"] = json!({ "ref": "billing/refunds/receipt-by-email", "title": "Receipt by email" });
    let map = alondra_domain_model::ProbataMap {
        views: json!({ "views": [rule("billing/refunds/refund-in-full", "Refund in full", "changed"), renamed, rule("billing/refunds/refund-twice", "Refund twice", "new")] }),
        ..Default::default()
    };
    SpecCheck { probata: Some(Box::new(map)), ..checked() }
}

fn apply_marked(s: &mut DomainState) {
    let reading = EditReading { check: marked(), ..reading(s) };
    let expected = version(s).unwrap();
    must(s, user(), Command::ApplySpecEdit { task_id: id(), expected, reading });
}

const NAMED: [&str; 4] = [
    "The user edited the specs",
    "Changed: «Refund in full» (billing/refunds/refund-in-full).",
    "Renamed: «Receipt by email» (billing/refunds/receipt-by-email) is now «Receipt by post» (billing/refunds/receipt-by-post).",
    "Added: «Refund twice» (billing/refunds/refund-twice).",
];

// spec: task-flow/spec-edits/applied-to-approved-specs [unit]
#[test]
fn applying_once_the_plan_is_approved_is_a_change_the_user_approved() {
    let mut s = building();
    save(&mut s, &[(REFUNDS, NEW)]).unwrap();
    let cards = s.interactions.len();
    apply_marked(&mut s);
    assert_eq!(s.interactions.len(), cards, "no card asks to approve it");
    let change = specs_of(&s).amendments.last().unwrap().clone();
    assert_eq!(change.state, AmendmentState::Approved);
    assert!(change.by_user.is_some() && change.card.is_none());
    assert_eq!(crate::specs_tests::text(&specs_of(&s).approved.as_ref().unwrap().files, REFUNDS), Some(NEW));
    assert!(specs_of(&s).due().contains_key(REFUNDS));
    let record = written(&s);
    must(&mut s, Actor::System, record);
    let heard: Vec<String> = told(&s).into_iter().filter(|text| text.contains("The user edited the specs")).collect();
    assert_eq!(heard.len(), 1, "told once: {heard:?}");
    for named in NAMED {
        assert!(heard[0].contains(named), "{named}: {}", heard[0]);
    }

    let mut s = running(true);
    must(&mut s, node("a"), Command::ProposeSpecs { task_id: id(), level: SpecLevel::Light, files: vec![SpecFile::of(REFUNDS.into(), Some(SpecContent::Text(OLD.into())))],
        check: checked(), summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what was paid")) });
    must(&mut s, Actor::System, plan_card());
    answer(&mut s, plan_id(), Hold::APPROVE, None).unwrap();
    save(&mut s, &[(REFUNDS, NEW)]).unwrap();
    apply_marked(&mut s);
    let record = written(&s);
    must(&mut s, Actor::System, record);
    assert!(told(&s).iter().all(|text| !text.contains("The user edited the specs")), "the implementer learns it from its first packet");
    assert!(specs_of(&s).amendments.last().unwrap().by_user.as_ref().unwrap().told().contains(NAMED[2]));
}

// spec: task-flow/spec-edits/goes-back [unit]
#[test]
fn applying_while_the_work_is_checked_sends_it_back_to_the_implementer() {
    let mut s = probata(validating());
    save(&mut s, &[(REFUNDS, NEW)]).unwrap();
    apply(&mut s).unwrap();
    let round = s.tasks[&id()].validation.current().unwrap();
    assert_eq!(round.state, RoundState::Stopped);
    let handover = handover(&s).expect("back to the implementer");
    assert_eq!((handover.to, handover.cause), (ExecutionRole::Implementer, HandoverCause::SpecsEdited));
}

// spec: task-flow/spec-edits/goes-back [unit]
#[test]
fn applying_withdraws_a_delivery_and_its_merge_authorization() {
    for (numbers, authorize) in [(vec![], false), (vec![7], true), (vec![7, 8], false)] {
        let (s, _) = waiting_delivery(&numbers, false, 0);
        let mut s = probata(s);
        if authorize {
            prs::must(&mut s, prs::user(), merging(7));
        }
        save(&mut s, &[(REFUNDS, NEW)]).unwrap();
        apply(&mut s).unwrap();
        assert!(s.interactions[&InteractionId::from("d1")].withdrawn, "{numbers:?}");
        assert_eq!(crate::specs_tests::text(&specs_of(&s).approved.as_ref().unwrap().files, REFUNDS), Some(NEW));
        let record = written(&s);
        must(&mut s, Actor::System, record);
        assert_eq!(told(&s).iter().filter(|text| text.contains("The user edited the specs")).count(), 1, "{numbers:?}");
        assert_eq!(s.tasks[&id()].final_presentation, None);
        assert!(s.merge_authorizations.values().all(|authorization| !authorization.valid));
    }
}

// spec: task-flow/spec-edits/goes-back [unit]
#[test]
fn applying_withdraws_the_question_of_a_validation_that_could_not_succeed() {
    let mut s = flow::approved();
    flow::register_pr(&mut s, "a");
    for round in 0..crate::validation::MAX_VALIDATION_ROUNDS {
        if round == 2 {
            must(&mut s, node("a"), flow::blocking_question("q-refund", false));
            answer(&mut s, "q-refund".into(), "ok", Some("Keep the full refund")).unwrap();
        }
        must(&mut s, node("a"), flow::ready());
        must(&mut s, node("a"), flow::record(ValidationVerdict::Unmet));
        must(&mut s, node("a"), Command::EndValidation { task_id: id(), findings: "A full refund still pays 30 EUR".into() });
    }
    let mut s = probata(s);
    let card = s.tasks[&id()].validation.exhausted.clone().expect("the user is asked how to go on");
    save(&mut s, &[(REFUNDS, NEW)]).unwrap();
    apply(&mut s).unwrap();
    assert!(s.interactions[&card].withdrawn);
    assert_eq!((s.tasks[&id()].validation.exhausted.clone(), s.tasks[&id()].validation.failed), (None, 0));
    assert_eq!(crate::specs_tests::text(&specs_of(&s).approved.as_ref().unwrap().files, REFUNDS), Some(NEW));
}

// spec: task-flow/spec-edits/goes-back [unit]
#[test]
fn applying_after_one_pull_request_merged_withdraws_the_delivery_of_the_other() {
    let (s, _) = waiting_delivery(&[7, 8], false, 0);
    let mut s = probata(s);
    let first = hosted_pr_id("github.com", "example/repo", 7);
    prs::must(&mut s, Actor::System, Command::ObservePrState {
        pr_id: first.clone(), head: prs::FIRST_HEAD.into(), base: "main".into(), state: PrState::Merged, merged_head: Some(prs::FIRST_HEAD.into()) });
    save(&mut s, &[(REFUNDS, NEW)]).unwrap();
    apply(&mut s).unwrap();
    assert!(s.interactions[&InteractionId::from("d1")].withdrawn);
    assert_eq!(s.tasks[&id()].final_presentation, None);
    assert_eq!(s.pull_requests[&first].state, PrState::Merged);
}

// spec: task-flow/spec-edits/applied-to-approved-specs [unit]
#[test]
fn a_paused_task_is_told_of_the_applied_edit_once() {
    let mut s = building();
    must(&mut s, Actor::System, Command::MoveNode { agent_id: "b".into(), event: NodeEvent::Paused {
        pause: Pause { reason: PauseReason::Memory, since: 1, cut: None, turn_since: None, cleanup: PauseCleanup::Done, released: false } } });
    save(&mut s, &[(REFUNDS, NEW)]).unwrap();
    apply_marked(&mut s);
    let record = written(&s);
    must(&mut s, Actor::System, record);
    assert_eq!(crate::specs_tests::text(&specs_of(&s).approved.as_ref().unwrap().files, REFUNDS), Some(NEW));
    assert_eq!(told(&s).iter().filter(|text| text.contains("The user edited the specs")).count(), 1);
}

// spec: task-flow/spec-edits/not-now [unit]
#[test]
fn an_edit_that_cannot_be_applied_now_is_kept() {
    let drafting = || {
        let mut s = building();
        must(&mut s, node("b"), Command::RequestSpecChange { task_id: id(), reason: "Refunds of zero".into() });
        s
    };
    let proposed = || probata(drafted_with(crate::specs_tests::plain_summary()).0);
    let changing = || {
        let mut s = plan_waits();
        answer(&mut s, plan_id(), Hold::REQUEST_CHANGES, Some("Round up")).unwrap();
        s
    };
    let merging_now = merge_under_way;
    let cases: [(&dyn Fn() -> DomainState, &str); 4] = [
        (&proposed, "Answer first the change of the specs the agent proposed"),
        (&drafting, "The agent is preparing a change of these specs: answer it first"),
        (&changing, "The agent is changing the plan: apply your edit when the new one arrives"),
        (&merging_now, "A pull request of this task is being merged"),
    ];
    for (state, message) in cases {
        let mut s = state();
        save(&mut s, &[(REFUNDS, NEW)]).unwrap();
        let before = (both(&s), specs_of(&s).edit.clone());
        assert_eq!(refusal(apply(&mut s)).1, message);
        assert_eq!((both(&s), specs_of(&s).edit.clone()), before);
    }
}

/// Alondra's claim of the one merge the user authorized.
fn claim(s: &DomainState) -> Command {
    let authorization = s.merge_authorizations.values().next().expect("authorized");
    Command::ClaimMergeAuthorization { authorization_id: authorization.id.clone(), remote_head: authorization.head.clone(),
        remote_base: s.pull_requests[&authorization.pr_id].base.clone(), base_verified: true }
}

/// A task whose delivered pull request Alondra is merging.
fn merge_under_way() -> DomainState {
    let (mut s, _) = waiting_delivery(&[7], false, 0);
    prs::must(&mut s, prs::user(), merging(7));
    let claimed = claim(&s);
    prs::must(&mut s, Actor::System, claimed);
    probata(s)
}

// spec: task-flow/spec-edits/applying-reads-again [unit]
#[test]
fn an_edit_probata_cannot_read_is_refused_naming_the_line() {
    let mut s = building();
    save(&mut s, &[(REFUNDS, HOLDS_NOT)]).unwrap();
    let before = both(&s);
    let mut reading = reading(&s);
    reading.check.problems = vec![SpecProblem::new("probata", REFUNDS, 3, "The scenario has a When and no Then")];
    let expected = version(&s).unwrap();
    let (code, message) = refusal(exec(&mut s, user(), Command::ApplySpecEdit { task_id: id(), expected, reading }));
    assert_eq!(code, "specs_unreadable");
    assert!(message.contains("specs/billing/refunds.feature:3"), "{message}");
    assert_eq!(both(&s), before);
    assert!(specs_of(&s).edit.is_some());
}

// spec: task-flow/spec-edits/the-same-file-changed [unit]
#[test]
fn an_edit_is_refused_when_a_file_it_changes_moved_under_it() {
    let mut s = building();
    save(&mut s, &[(REFUNDS, NEW)]).unwrap();
    let approved = s.tasks.get_mut(&id()).unwrap().specs.approved.as_mut().unwrap();
    approved.files.extend(texts(&[(RECEIPTS, "Feature: Receipts from main\n")]));
    let mut moved = s.clone();
    moved.tasks.get_mut(&id()).unwrap().specs.approved.as_mut().unwrap().files.extend(texts(&[(REFUNDS, "Feature: Refunds from main\n")]));
    let (code, message) = refusal(apply(&mut moved));
    assert_eq!(code, "stale_specs");
    assert!(message.contains(REFUNDS), "{message}");
    assert_eq!(specs_of(&moved).edit.as_ref().unwrap().files[REFUNDS].text, NEW);

    apply(&mut s).unwrap();
    let approved = &specs_of(&s).approved.as_ref().unwrap().files;
    assert_eq!(crate::specs_tests::text(approved, RECEIPTS), Some("Feature: Receipts from main\n"));
}

// spec: task-flow/spec-edits/applied-once [unit]
#[test]
fn applying_twice_applies_once() {
    let mut s = building();
    save(&mut s, &[(REFUNDS, NEW)]).unwrap();
    let (first, second) = (applying(&s), applying(&s));
    must(&mut s, user(), first);
    assert_eq!(refusal(exec(&mut s, user(), second)).1, "This edit was already applied or discarded");
    assert_eq!(specs_of(&s).amendments.iter().filter(|a| a.by_user.is_some()).count(), 1);
}

// spec: task-flow/spec-edits/crossing-a-delivery [unit]
#[test]
fn an_edit_that_crosses_what_the_task_does_leaves_one_result() {
    let mut s = building();
    save(&mut s, &[(REFUNDS, NEW)]).unwrap();
    apply(&mut s).unwrap();
    let delivered = Mem::project().with(REFUNDS, OLD);
    let drift = specs::drift(&delivered, &Mem::project(), &s.allowed_specs(&s.tasks[&id()])).unwrap();
    assert!(drift.iter().any(|file| file.path == REFUNDS && file.approved), "{drift:?}");

    let (s, _) = waiting_delivery(&[7], false, 0);
    let mut s = probata(s);
    prs::must(&mut s, prs::user(), merging(7));
    save(&mut s, &[(REFUNDS, NEW)]).unwrap();
    apply(&mut s).unwrap();
    let claimed = claim(&s);
    assert_eq!(prs::exec(&mut s, Actor::System, claimed).expect_err("the merge does not start").code.to_string(), "acceptance_stale");

    let mut s = merge_under_way();
    save(&mut s, &[(REFUNDS, NEW)]).unwrap();
    assert_eq!(refusal(apply(&mut s)).1, "A pull request of this task is being merged");
}

// spec: task-flow/spec-edits/plan-refused-with-an-edit [unit]
#[test]
fn a_plan_is_not_approved_while_an_edit_waits() {
    for applied in [true, false] {
        let mut s = plan_waits();
        save(&mut s, &[(REFUNDS, NEW)]).unwrap();
        assert_eq!(refusal(answer(&mut s, plan_id(), Hold::APPROVE, None)).1, "Your edit of the specs is not applied: apply it or discard it first");
        assert!(s.open_plan_card(&id()).is_some());
        if applied { apply(&mut s).unwrap() } else { discard(&mut s).unwrap() };
        answer(&mut s, plan_id(), Hold::APPROVE, None).unwrap();
    }
}

// spec: task-flow/spec-edits/delivery-refused-with-an-edit [unit]
#[test]
fn taking_a_delivery_as_good_while_an_edit_waits_needs_the_choice_to_discard_it() {
    for numbers in [vec![], vec![7]] {
        let (s, targets) = waiting_delivery(&numbers, false, 0);
        let mut s = probata(s);
        save(&mut s, &[(REFUNDS, NEW)]).unwrap();
        let take = || if numbers.is_empty() { accepting(&targets) } else { merging(7) };
        let refused = prs::exec(&mut s, prs::user(), take()).expect_err("refused");
        assert_eq!(refused.message.to_string(), "Your edit of the specs is not applied");
        assert!(specs_of(&s).edit.is_some());
        assert!(s.merge_authorizations.is_empty());
        prs::must(&mut s, prs::user(), Command::DiscardingSpecEdit { take: Box::new(take()) });
        assert_eq!(s.tasks[&id()].specs.edit, None);
        assert_eq!(s.merge_authorizations.values().filter(|authorization| authorization.valid).count(), numbers.len());
    }
}

// spec: task-flow/spec-edits/auto-merge-waits [unit]
#[test]
fn alondra_does_not_merge_on_its_own_while_an_edit_waits() {
    let (s, _) = waiting_delivery(&[7], false, 0);
    let mut s = probata(s);
    let request = s.tasks[&id()].request_id.clone();
    s.requests.get_mut(&request).unwrap().auto_merge = true;
    save(&mut s, &[(REFUNDS, NEW)]).unwrap();
    let Command::AuthorizeMerge { authorization_id, presentation_id, pr_id, expected_head, method, .. } = merging(7) else { unreachable!() };
    let alondra = || Command::AuthorizeMerge { authorization_id: authorization_id.clone(), presentation_id: presentation_id.clone(), pr_id: pr_id.clone(),
        expected_head: expected_head.clone(), method, despite_pending_message: false };
    assert_eq!(prs::exec(&mut s, Actor::System, alondra()).expect_err("waits").code.to_string(), "edit_unapplied");
    discard(&mut s).unwrap();
    prs::must(&mut s, Actor::System, alondra());
}

// spec: task-flow/spec-edits/dropped-when-the-task-ends [unit]
#[test]
fn a_task_that_ends_drops_its_edit() {
    let cancelled = || {
        let mut s = building();
        save(&mut s, &[(REFUNDS, NEW)]).unwrap();
        must(&mut s, user(), Command::CancelTask { task_id: id(), reason: None });
        s
    };
    let merged = || {
        let (s, _) = waiting_delivery(&[7], false, 0);
        let mut s = probata(s);
        save(&mut s, &[(REFUNDS, NEW)]).unwrap();
        prs::observe(&mut s, "github.com/example/repo#7", prs::FIRST_HEAD, PrState::Merged);
        prs::must(&mut s, Actor::System, Command::RecordNodeEnd { task_id: id(), end: NodeEnd::Closed, agent_id: None });
        s
    };
    for mut s in [cancelled(), merged()] {
        assert_eq!(specs_of(&s).edit, None);
        assert_eq!(refusal(save(&mut s, &[(REFUNDS, NEW)])).1, "This task has ended: its specs can only be read");
    }
}
