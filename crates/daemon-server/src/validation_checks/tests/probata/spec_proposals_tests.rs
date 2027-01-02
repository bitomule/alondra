use super::*;

// spec: spec-proposals/probata-proposals/a-proposal-probata-reads
#[test]
fn a_proposal_probata_reads_is_kept_exactly_as_it_was_sent() {
    let repo = Repo::new(project());
    let mut s = authoring();
    proposing(&repo, &mut s, "a", &[(BILLING, REFUNDS)], false).unwrap();
    assert_eq!(s.tasks[&TaskId::from(TASK)].specs.draft.as_ref().unwrap().files, SpecFiles::from([(BILLING.to_owned(), Some(REFUNDS.into()))]));

    let mut s = implementing();
    must(&mut s, node("i2"), Command::RequestSpecChange { task_id: TASK.into(), reason: "A refund of zero is not covered".into() });
    hand_over(&mut s, "a3", 3);
    proposing(&repo, &mut s, "a3", &[(BILLING, REFUNDS)], true).unwrap();
    assert_eq!(s.tasks[&TaskId::from(TASK)].specs.amendments[0].files, SpecFiles::from([(BILLING.to_owned(), Some(REFUNDS.into()))]));
}

// spec: spec-proposals/probata-proposals/a-proposal-with-errors
#[test]
fn a_proposal_with_errors_is_refused_with_every_one_of_them() {
    let repo = Repo::new(project());
    *repo.proposal.lock().unwrap() = Some(|_, _| [(5, "The scenario has a When and no Then"), (11, "A Then takes no data table")]
        .map(|(line, message)| ProbataProblem { path: BILLING.into(), line, code: "P113".into(), message: message.into() }).into());
    let mut s = authoring();

    let refused = proposing(&repo, &mut s, "a", &[(BILLING, "Feature: Billing\n")], false);

    assert_refused(refused, "specs_unreadable", &["specs/billing/billing.feature:5", "The scenario has a When and no Then", "specs/billing/billing.feature:11", "A Then takes no data table"]);
    assert_eq!(s.tasks[&TaskId::from(TASK)].specs.draft, None);
}

// spec: spec-proposals/probata-proposals/read-over-the-commit
#[test]
fn a_proposal_is_read_together_with_what_the_commit_has() {
    const SHIPPING: &str = "specs/shipping/shipping.toml";
    let repo = Repo::new(Tree(BTreeMap::new()).with("alondra.toml", BY_PROBATA).with("specs/probata.toml", METHODS).with("specs/shipping/shipping.feature", "Feature: Shipping\n"));
    *repo.proposal.lock().unwrap() = Some(|commit, changes| {
        assert!(commit.read("specs/shipping/shipping.feature").is_some() && changes.contains_key(SHIPPING), "Probata reads the commit and the whole proposal");
        if changes.contains_key(BILLING) { vec![] } else { vec![ProbataProblem { path: SHIPPING.into(), line: 1, code: "P092".into(), message: "billing is not a component".into() }] }
    });
    let depends = (SHIPPING, "depends = ['billing']\n");

    assert_refused(proposing(&repo, &mut authoring(), "a", &[depends], false), "specs_unreadable", &[SHIPPING, "billing is not a component"]);
    assert_eq!(proposing(&repo, &mut authoring(), "a", &[depends, (BILLING, REFUNDS)], false), Ok(()));
}

// spec: spec-proposals/probata-proposals/an-approved-file-outside-the-folders-is-retired
#[test]
fn an_approved_file_outside_the_spec_folders_is_retired_once_the_user_approves_it() {
    let (repo, mut s) = approved_before_probata();

    assert_eq!(retiring(&repo, &mut s, DECISION), Ok(()));
    assert_eq!(s.tasks[&TaskId::from(TASK)].specs.amendments[0].state, AmendmentState::Proposed);
    assert_eq!(approved_file(&s, DECISION), Some(KEPT.into()), "nothing is retired before the user answers");
    answer_change(&mut s, "approve");
    written(&mut s);

    assert_eq!(approved_file(&s, DECISION), None);
    assert_eq!(delivered(&repo, &s), Ok(()));
}

// spec: spec-proposals/probata-proposals/a-refused-retirement-changes-nothing
#[test]
fn an_approved_file_the_user_does_not_retire_is_still_delivered_as_approved() {
    let (repo, mut s) = approved_before_probata();

    retiring(&repo, &mut s, DECISION).unwrap();
    answer_change(&mut s, "reject");

    assert_eq!(approved_file(&s, DECISION), Some(KEPT.into()));
    assert_refused(delivered(&repo, &s), "specs_differ", &[DECISION]);
}

// spec: spec-proposals/probata-proposals/outside-the-folders-only-an-approved-file-is-retired
#[test]
fn a_file_never_approved_outside_the_spec_folders_is_not_retired() {
    const OTHER: &str = "docs/decisions/other.md";
    let (repo, mut s) = approved_before_probata();
    let cards = s.interactions.len();

    assert_refused(retiring(&repo, &mut s, OTHER), "specs_unreadable", &[OTHER]);

    assert_eq!(s.tasks[&TaskId::from(TASK)].specs.amendments[0].state, AmendmentState::Requested);
    assert_eq!(s.interactions.len(), cards);
}

// spec: spec-proposals/probata-proposals/outside-the-folders-an-approved-file-takes-no-text
#[test]
fn an_approved_file_outside_the_spec_folders_takes_no_new_text() {
    let (repo, mut s) = approved_before_probata();

    let refused = proposing(&repo, &mut s, "a3", &[(DECISION, "# Keep refunds for a year\n")], true);

    assert_refused(refused, "specs_unreadable", &[DECISION, "it can only be retired: send it without text"]);
}

// spec: spec-proposals/probata-proposals/approved-and-merged-is-read-from-main
#[test]
fn an_approved_file_already_merged_is_read_as_main_has_it_now() {
    for main in [format!("{METHODS}{SCREEN}{SPEED}"), format!("{METHODS}\n{SPEED}")] {
        let (repo, mut s) = approved_a_method(&main);
        merged_with_the_method(&repo, &mut s);

        assert_eq!(methods_read(&repo, &mut s), main);
    }
}

// spec: spec-proposals/probata-proposals/approved-and-not-merged-is-still-applied
#[test]
fn an_approved_file_not_merged_yet_is_applied_over_what_main_added() {
    let (repo, mut s) = approved_a_method(&format!("{SPEED}{METHODS}"));

    assert_eq!(methods_read(&repo, &mut s), format!("{SPEED}{METHODS}{SCREEN}"));
}

// spec: spec-proposals/probata-proposals/a-decision-is-an-adr
#[test]
fn an_accepted_decision_is_written_as_a_record_of_its_component() {
    let accepted = decided(deciding("billing/refund-what-is-left", &[]), alondra_domain_model::spec_card::APPROVE);
    let due = accepted.tasks[&TaskId::from(TASK)].specs.due();
    assert_eq!(due.keys().collect::<Vec<_>>(), [RECORD]);
    let text = due[RECORD].as_ref().and_then(specs::SpecContent::text).unwrap();
    for wanted in ["title = \"Refund what is left\"", "component = \"billing\"", "## Context\n\nOrders grew", "## Decision\n\nGive back what is left", "## Consequences\n\nPartial refunds", "## Confirmation\n\nA test refunds twice"] {
        assert!(text.contains(wanted), "it lacks «{wanted}»: {text}");
    }

    let rejected = decided(deciding("billing/refund-what-is-left", &[]), alondra_domain_model::spec_card::REJECT);
    assert!(rejected.tasks[&TaskId::from(TASK)].specs.due().is_empty(), "a rejected decision writes no file");
}

// spec: spec-proposals/probata-proposals/a-superseded-decision-keeps-its-text
#[test]
fn a_decision_that_replaces_another_leaves_the_old_one_as_it_was() {
    let accepted = decided(deciding("billing/refund-what-is-left", &["billing/refund-everything"]), alondra_domain_model::spec_card::APPROVE);
    let due = accepted.tasks[&TaskId::from(TASK)].specs.due();
    assert_eq!(due.keys().collect::<Vec<_>>(), [RECORD], "the old file is not written");
    assert!(due[RECORD].as_ref().and_then(specs::SpecContent::text).unwrap().contains("supersedes = \"refund-everything\""));
}

// spec: spec-proposals/probata-proposals/a-decision-names-its-component
#[test]
fn a_decision_that_cannot_be_a_record_is_refused_naming_its_field() {
    let head = with_an_old_decision();
    let (_, dirs) = specs::mode(&head).unwrap();
    for (decision, field) in [
        (deciding("refund-what-is-left", &[]), "decision.id"),
        (deciding("parking/refund-what-is-left", &[]), "decision.id"),
        (deciding("billing/refund-everything", &[]), "decision.id"),
        (deciding("billing/refund-what-is-left", &["refund-everything", "refund-nothing"]), "decision.supersedes"),
    ] {
        let refused = spec_checks::decision_files(&head, &dirs, &decision).unwrap_err();
        assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("invalid_input", Some(field)), "{decision:?}");
    }
}

// spec: spec-proposals/probata-proposals/approved-files-are-delivered-as-approved
#[test]
fn the_approved_files_are_the_ones_delivered() {
    let start = Tree(BTreeMap::new()).with("alondra.toml", BY_PROBATA).with("specs/probata.toml", METHODS);
    let repo = Repo::new(start.clone());
    let mut s = authoring();
    proposing(&repo, &mut s, "a", &[(BILLING, REFUNDS)], false).unwrap();
    approve_plan(&mut s);
    written(&mut s);
    repo.commit('1', start.with(BILLING, REFUNDS));
    assert_eq!(spec_checks::delivery_refusal_with(&repo, &s, &TASK.into(), &[]), None, "delivered as approved");

    repo.commit('2', start.with(BILLING, &format!("{REFUNDS}\n  @unit\n  Scenario: Refund in full\n    When everything is refunded\n    Then the customer receives 30 EUR\n")));

    assert_refused(spec_checks::delivery_refusal_with(&repo, &s, &TASK.into(), &[]).map_or(Ok(()), Err), "specs_differ", &[BILLING]);
}

fn keeping_decisions() -> Tree {
    Tree(BTreeMap::new()).with("alondra.toml", &format!("{BY_PROBATA}\n[decisions]\nenabled = true\ndir = 'docs/decisions'\n"))
        .with("specs/probata.toml", METHODS).with(DECISION, KEPT)
}

fn without_the_decision(mut tree: Tree) -> Tree {
    tree.0.remove(DECISION);
    tree
}

/// `main` keeps `DECISION` and the user approved the settings that keep no folder of decisions.
fn approved_retiring_the_folder() -> (Repo, DomainState) {
    let repo = Repo::new(keeping_decisions());
    let mut s = authoring();
    proposing(&repo, &mut s, "a", &[("alondra.toml", BY_PROBATA)], false).unwrap();
    approve_plan(&mut s);
    written(&mut s);
    (repo, s)
}

// spec: spec-proposals/probata-proposals/approved-settings-that-retire-the-folder-of-decisions-let-its-files-be-deleted
#[test]
fn approved_settings_that_retire_the_folder_of_decisions_let_its_files_be_deleted() {
    let (repo, s) = approved_retiring_the_folder();
    repo.commit('1', without_the_decision(keeping_decisions().with("alondra.toml", BY_PROBATA)));

    assert_eq!(delivered(&repo, &s), Ok(()));
}

// spec: spec-proposals/probata-proposals/a-decision-is-not-deleted-or-changed-without-an-approval-that-covers-it
#[test]
fn a_decision_is_not_deleted_or_changed_without_an_approval_that_covers_it() {
    let unapproved = (Repo::new(keeping_decisions()), authoring());
    let retired = keeping_decisions().with("alondra.toml", BY_PROBATA);
    for ((repo, s), commit) in [
        (unapproved, without_the_decision(retired.clone())),
        (approved_retiring_the_folder(), without_the_decision(keeping_decisions())),
        (approved_retiring_the_folder(), retired.with(DECISION, "Refunds are no longer kept\n")),
    ] {
        repo.commit('1', commit);

        assert_refused(delivered(&repo, &s), "specs_differ", &[DECISION]);
    }
}
