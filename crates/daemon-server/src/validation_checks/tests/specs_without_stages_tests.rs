use super::*;

// spec: specs-without-stages/specs-without-stages/refusal-names-the-way-out [unit]
#[test]
fn the_delivery_of_a_task_without_stages_that_changed_a_spec_is_refused_with_the_way_out() {
    const REFUNDS: &str = "specs/billing/refunds.feature";
    let repo = Repo::new(base());
    repo.commit('1', repo.tree(&sha('0')).with(REFUNDS, &FEATURE.replace("billing.partial", "billing.refunds")));
    let mut unstaged = task(ExecutionRole::Implementer);
    unstaged.stages = Default::default();
    assert!(unstaged.specs.approved.is_none() && !unstaged.stages.staged);

    let refused = crate::spec_checks::delivery_refusal_with(&repo, &state_with(unstaged), &"t".into(), &[]).expect("refused");
    assert_eq!(refused.code, "specs_differ");
    for wanted in [REFUNDS, "propose_specs", "present a plan"] {
        assert!(refused.message.contains(wanted), "the refusal says «{wanted}»: {}", refused.message);
    }

    let staged = crate::spec_checks::delivery_refusal_with(&repo, &state_with(task(ExecutionRole::Implementer)), &"t".into(), &[]).expect("refused");
    assert_eq!(staged.code, "specs_differ");
    assert!(!staged.message.contains("propose_specs"), "an implementer of a staged task asks for a change instead: {}", staged.message);
}

// spec: specs-without-stages/suites-before-validation/refused-while-a-suite-has-no-pass [unit]
#[test]
fn a_commit_without_a_pass_of_a_suite_is_stamped_with_that_suite() {
    let repo = Repo::new(base());
    implemented(&repo);

    let (unpassed, _) = stamped(&repo);

    assert_eq!(unpassed, ["billing/unit"]);
}

// spec: specs-without-stages/suites-before-validation/every-suite-named-at-once [unit]
#[test]
fn a_commit_is_stamped_with_every_suite_without_a_pass_at_once() {
    let two_suites = format!("{BOUNDARY}\n[[suite]]\nid = \"wide\"\nrun = [\"true\"]\ntests = [\"crates/billing/wide/*.rs\"]\n");
    let repo = Repo::new(base().with("specs/billing/boundary.toml", &two_suites).with("crates/billing/wide/all.rs", "#[test]\nfn all() {}\n"));
    let c1 = implemented(&repo);

    assert_eq!(stamped(&repo).0, ["billing/unit", "billing/wide"]);
    suite_run(&repo, &c1, '2');
    assert_eq!(stamped(&repo).0, ["billing/wide"]);
}

// spec: specs-without-stages/suites-before-validation/stale-run-is-refused [unit]
#[test]
fn a_pass_recorded_before_a_file_of_the_suite_changed_does_not_count() {
    let repo = Repo::new(base());
    let c1 = implemented(&repo);
    let ran = suite_run(&repo, &c1, '2');
    assert_eq!(stamped(&repo).0, Vec::<String>::new(), "the run counts on the commit it ran on");
    let changed = repo.tree(&ran).with("crates/billing/tests/refunds.rs", &format!("{TESTS}\n// one more check\n"));
    repo.commit('3', changed);

    let (unpassed, _) = stamped(&repo);

    assert_eq!(unpassed, ["billing/unit"]);
}

// spec: specs-without-stages/suites-before-validation/accepted-with-every-suite-passed [unit]
#[test]
fn a_commit_with_every_suite_passed_opens_a_round_of_only_what_is_not_valid() {
    let repo = Repo::new(base());
    let c1 = implemented(&repo);
    suite_run(&repo, &c1, '2');

    let (unpassed, items) = stamped(&repo);

    assert_eq!(unpassed, Vec::<String>::new());
    assert_eq!(items, [("billing.partial/alone".to_owned(), ValidationKind::Adequate), ("billing.partial/part".to_owned(), ValidationKind::Adequate)],
        "the passed suite is valid and is not listed again");
}

// spec: specs-without-stages/specs-without-stages/unvalidated-legacy-refused [unit]
#[test]
fn a_pull_request_commit_alondra_cannot_read_refuses_a_task_that_already_reads_as_a_project_with_specs() {
    let (repo, mut state) = changing(base(), &[file("crates/billing/src/lib.rs")], false);
    let task_id = TaskId::from("t");
    let tips: BTreeMap<_, _> = state.open_prs(&state.tasks[&task_id]).map(|pr| (pr.id.clone(), github_base(&pr.base, sha('0')))).collect();
    assert_eq!(spec_reading::read_delivery(&repo, &state, &task_id, &[], &tips).map(|readings| readings.len()), Ok(1), "its pull request's commit is read");
    let task = state.tasks.get_mut(&task_id).unwrap();
    task.validation.push_reading(alondra_domain_model::CommitReading { commit: sha('1'), worktree: false, specs: true, owed: vec![], problems: vec![], since: None, changed: vec![], base: None, tip: None, pr_base: Some("main".into()), default_branch: Some("main".into()), spec_changes: vec![], uncovered: vec![], uncovered_count: 0, rejected: vec![], repository: None, merged: None, shared_ledger: None });
    let pr = state.pull_requests.find_mut(|_, _| true).unwrap();
    pr.head = sha('9');

    let refused = spec_reading::read_delivery(&repo, &state, &task_id, &[], &tips).unwrap_err().to_string();
    assert!(refused.contains("cannot be read"), "{refused}");
}
