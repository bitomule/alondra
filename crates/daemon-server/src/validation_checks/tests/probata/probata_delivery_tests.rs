use super::*;

// spec: probata-delivery/probata-delivery/a-round-lists-its-checks [unit]
#[test]
fn a_round_lists_what_the_ledger_does_not_hold_valid_on_the_commit() {
    let shared_by_another_task = one(FULL, ProbataKind::Test, ProbataState::Valid);
    let (repo, c1) = at_c1(of(vec![left(ProbataState::Valid), shared_by_another_task, review(ProbataState::Pending)]));

    let (head, items) = ready(&repo, &state_with(task(ExecutionRole::Implementer))).unwrap();

    assert_eq!(head, c1);
    assert_eq!(named(&items), [format!("{REVIEW} judged")]);
    assert_eq!(items[0].inputs, format!("sha256:{REVIEW}"), "at the fingerprint Alondra read of c1");
}

// spec: probata-delivery/probata-delivery/a-result-counts-whoever-recorded-it [unit]
#[test]
fn a_valid_result_counts_whoever_recorded_it() {
    let (repo, c1) = at_c1(all_valid());
    let state = state_with(task(ExecutionRole::Implementer));
    assert!(state.tasks[&TaskId::from("t")].validation.records.is_empty(), "no validator of the task recorded either result");

    let (head, items) = ready(&repo, &state).unwrap();

    assert_eq!((head, named(&items)), (c1.clone(), Vec::<String>::new()), "Probata lists nothing on c1, which the domain refuses with nothing_to_validate, and no round opens");
    assert_eq!(deliver(&repo, state, &c1), Ok(()), "the pull request at c1 is presented as the final result");
}

// spec: probata-delivery/probata-delivery/another-tasks-results-count [unit]
#[test]
fn results_other_tasks_recorded_count_for_a_branch_that_adds_a_rule_of_its_own() {
    let twice = |state: ProbataState| one(TWICE, ProbataKind::Judgment, state);
    let mut found = every_check_of_a_large_project();
    found.checks.push(twice(ProbataState::Pending));
    let repo = Repo::new(project());
    let feature = format!("{REFUNDS}{TWICE_SCENARIO}");
    let c1 = repo.commit('1', project().with(BILLING, &feature).with("src/twice.rs", TWICE_CODE));
    repo.read_as(&c1, found.clone());
    let mut state = state_with(task(ExecutionRole::Implementer));
    approve_twice(&mut state, &feature);

    let (head, items) = ready(&repo, &state).unwrap();

    assert_eq!((head, named(&items)), (c1.clone(), vec![format!("{TWICE} judged")]));
    let mut validated = round_at(&c1, &of(vec![twice(ProbataState::Valid)]), &[]);
    approve_twice(&mut validated, &feature);
    *found.checks.last_mut().unwrap() = twice(ProbataState::Valid);
    repo.read_as(&c1, found);
    assert_eq!(deliver(&repo, validated, &c1), Ok(()), "once it is recorded as met, the pull request at c1 is presented");
}

// spec: probata-delivery/probata-delivery/the-composition-of-a-parent-is-listed [unit]
#[test]
fn a_round_lists_the_composition_of_a_parent_rule() {
    let child = |subject: &str| one(subject, ProbataKind::Test, ProbataState::Valid);
    let (repo, _) = at_c1(of(vec![child(FULL), child("billing/refund-in-part [unit]"), one("billing/refunds", ProbataKind::Composition, ProbataState::Pending)]));

    let (_, items) = ready(&repo, &state_with(task(ExecutionRole::Implementer))).unwrap();

    assert_eq!(named(&items), ["billing/refunds composition"]);
}

// spec: probata-delivery/probata-delivery/tests-pass-first [unit]
#[test]
fn a_test_without_a_pass_holds_the_round_back() {
    let refused = refused_ready(of(vec![left(ProbataState::Pending), review(ProbataState::Pending)]));

    assert_refused(Err(refused), "suites_not_passed", &[LEFT, "spec_run", "shares the results", "nothing to commit"]);
}

// spec: probata-delivery/probata-delivery/a-check-without-fingerprint [unit]
#[test]
fn a_judgment_that_reads_something_missing_holds_the_round_back_by_name() {
    let unfingerprinted = ProbataCheck { fingerprint: None, shared: None, ..review(ProbataState::Pending) };
    let refused = refused_ready(of(vec![left(ProbataState::Valid), unfingerprinted]));

    assert_refused(Err(refused), "check_unrecordable", &[REVIEW, "is missing or unreadable", "call ready_for_validation again"]);
}

// spec: probata-delivery/probata-delivery/a-rule-without-its-test [unit]
#[test]
fn a_rule_no_test_names_holds_the_round_back() {
    let refused = refused_ready(of(vec![ProbataCheck { fingerprint: None, ..one(LEFT, ProbataKind::Untested, ProbataState::Pending) }, review(ProbataState::Pending)]));

    assert_refused(Err(refused), "specs_uncovered", &[LEFT]);
}

// spec: probata-delivery/probata-delivery/unreadable-is-never-without-specs [unit]
#[test]
fn specs_probata_cannot_read_are_never_a_project_without_specs() {
    let refused = refused_ready(ProbataReading { problems: vec![ProbataProblem { path: BILLING.into(), line: 5, code: "P113".into(), message: "The scenario has a When and no Then".into() }], ..Default::default() });

    assert_refused(Err(refused), "specs_unreadable", &["specs/billing/billing.feature:5"]);
}

// spec: probata-delivery/probata-delivery/a-manual-reminder-never-blocks [unit]
#[test]
fn a_manual_reminder_holds_neither_the_round_nor_the_delivery() {
    let mut found = all_valid();
    found.checks.push(ProbataCheck { fingerprint: None, shared: None, ..one("billing/refund-what-is-left [manual]", ProbataKind::Manual, ProbataState::Pending) });
    let (repo, c1) = at_c1(found.clone());

    assert_eq!(named(&ready(&repo, &state_with(task(ExecutionRole::Implementer))).unwrap().1), Vec::<String>::new(), "every other check is valid and the reminder is not listed");
    assert_eq!(deliver(&repo, round_at(&c1, &found, &[]), &c1), Ok(()));
}

// spec: probata-delivery/probata-delivery/delivered-with-everything-validated [unit]
#[test]
fn a_commit_with_everything_recorded_and_shared_is_delivered_as_it_is() {
    let (repo, c1) = at_c1(all_valid());

    assert_eq!(deliver(&repo, round_at(&c1, &all_valid(), &[]), &c1), Ok(()), "presented at the commit the round validated, with none after it");
}

// spec: probata-delivery/probata-delivery/the-card-shows-the-rules [unit]
#[test]
fn the_delivery_keeps_each_rule_with_its_steps_its_test_and_what_was_judged() {
    let mut found = all_valid();
    found.rules = vec![ProbataRule { id: "billing/refund-what-is-left".into(), path: BILLING.into(), title: "Refund what is left".into(), steps: vec!["When the rest is refunded".into()],
        criteria: None, tests: vec![(TEST_FILE.into(), 1)] }];
    let (repo, c1) = at_c1(found.clone());

    let shown = shown_of(&repo, &with_pr(round_at(&c1, &found, &[]), "ana/app", 12, &c1));

    let [spec] = &shown.specs[..] else { panic!("one file is shown: {shown:?}") };
    assert_eq!((spec.id.as_str(), spec.path.as_str()), ("billing", BILLING));
    let [rule] = &spec.scenarios[..] else { panic!("one rule is shown: {shown:?}") };
    assert_eq!((rule.title.as_str(), rule.steps.as_slice()), ("Refund what is left", &["When the rest is refunded".to_owned()][..]));
    assert_eq!(rule.states, [("check:unit".to_owned(), "valid".to_owned()), ("judged:review".to_owned(), "valid".to_owned())]);
    assert_eq!(rule.tests.iter().map(|test| test.path.as_str()).collect::<Vec<_>>(), [TEST_FILE], "the test that proves it");
    assert_eq!(rule.verdicts.iter().map(|verdict| (verdict.kind, verdict.reasoning.as_deref())).collect::<Vec<_>>(), [(ValidationKind::Judged, Some("The refund screen shows what is left"))]);
}

// spec: probata-delivery/probata-delivery/blocked-deliveries [unit]
#[test]
fn a_validators_delivery_is_refused_with_its_reason() {
    let elsewhere = of(vec![left(ProbataState::Unmet), review(ProbataState::Valid)]);
    let (repo, c1) = at_c1(elsewhere);
    assert_refused(deliver(&repo, round_at(&c1, &all_valid(), &[]), &c1), "validation_pending", &[LEFT]);

    let unmarked = of(vec![ProbataCheck { fingerprint: None, ..one(LEFT, ProbataKind::Untested, ProbataState::Pending) }, review(ProbataState::Valid)]);
    let stale = of(vec![ProbataCheck { fingerprint: Some("sha256:changed".into()), ..left(ProbataState::Pending) }, review(ProbataState::Valid)]);
    let uncovered = ProbataReading { uncovered: vec!["tools/report.py".into()], ..all_valid() };
    for (path, text, found, code, named) in [
        (TEST_FILE, "fn refunds() {}\n", unmarked, "validation_pending", LEFT),
        ("src/billing/refund.rs", "pub fn refund(_: u32) {}\n", stale, "validation_pending", LEFT),
        ("Cargo.lock", "version = 5\n", all_valid(), "changed_after_validation", "Cargo.lock"),
        ("tools/report.py", "print(1)\n", uncovered, "files_without_spec", "tools/report.py"),
        ("alondra.toml", SETTINGS, all_valid(), "specs_differ", "alondra.toml"),
    ] {
        let (repo, c1) = at_c1(all_valid());
        let c2 = repo.commit('2', repo.tree(&c1).with(path, text));
        repo.read_as(&c2, found);
        assert_refused(deliver(&repo, round_at(&c1, &all_valid(), &[]), &c2), code, &[named]);
        assert!(repo.compared.lock().unwrap().iter().all(|base| *base == Some(sha('0'))), "the pull request is read against its base: {:?}", repo.compared.lock().unwrap());
    }
}

// spec: probata-delivery/probata-delivery/a-judgment-never-recorded [unit]
#[test]
fn a_judgment_never_recorded_holds_the_delivery_by_name() {
    let found = of(vec![left(ProbataState::Valid), review(ProbataState::Pending)]);
    let (repo, c1) = at_c1(found.clone());

    let refused = deliver(&repo, round_at(&c1, &found, &[REVIEW]), &c1);

    assert!(!refused.as_ref().unwrap_err().message.contains(LEFT), "the test is recorded: {refused:?}");
    assert_refused(refused, "validation_pending", &[REVIEW]);
}

// spec: probata-delivery/probata-delivery/recorded-at-the-commit-of-the-round [unit]
#[test]
fn a_verdict_is_recorded_only_with_the_worktree_at_the_validated_commit() {
    let found = of(vec![left(ProbataState::Valid), review(ProbataState::Pending)]);
    let (repo, c1) = at_c1(found.clone());
    repo.read_as(&sha('0'), Default::default());
    let state = round_at(&c1, &found, &[REVIEW]);
    let recording = |repo: &Repo| {
        let mut command = record(REVIEW, ValidationKind::Judged);
        stamp_with(repo, &CommitReadings::default(), &state, &mut command, &Tips::new()).map(|()| command)
    };
    assert_eq!(recorded_inputs(&recording(&repo).unwrap()), format!("sha256:{REVIEW}"));

    for ((leave, names), code) in away_from(&repo, &c1).into_iter().zip(["uncommitted_work", "commit_not_checked_out"]) {
        leave(&repo);
        assert_refused(recording(&repo).map(|_| ()), code, &[&names]);
    }
    assert!(state.tasks[&TaskId::from("t")].validation.current().unwrap().owed().any(|item| item.subject == REVIEW), "still pending");
}

// spec: probata-delivery/probata-delivery/delivered-from-its-worktree [unit]
#[test]
fn a_pull_request_is_delivered_only_with_the_worktree_at_its_commit() {
    let (repo, c1) = at_c1(all_valid());
    let state = with_pr(round_at(&c1, &all_valid(), &[]), "ana/app", 12, &c1);

    for ((leave, names), code) in away_from(&repo, &c1).into_iter().zip(["worktree_not_clean", "commit_not_checked_out"]) {
        leave(&repo);
        assert_refused(read_as_delivered(&repo, &state).map(|_| ()), code, &[&names]);
    }

    repo.check_out(&c1);
    assert_eq!(presenting(&repo, state), Ok(()), "what the round recorded still counts once the worktree is back");
}

// spec: probata-delivery/probata-delivery/each-pull-request-in-its-worktree [unit]
#[test]
fn two_pull_requests_of_one_repository_are_each_read_in_the_worktree_at_their_commit() {
    let (repo, state, c1, c2) = two_pull_requests();
    let second = PathBuf::from("/second");
    repo.origins.lock().unwrap().insert(second.clone(), "ana/app".into());

    for (own, other) in [(&c1, &c2), (&c2, &c1)] {
        repo.check_out(own);
        repo.checkouts.lock().unwrap().insert(second.clone(), (other.clone(), sha('0')));
        assert_eq!(presenting(&repo, state.clone()), Ok(()));
        assert_eq!(shown_of(&repo, &state).head, c1, "its card shows the first pull request's specs from the worktree at its commit");
    }
}

// spec: probata-delivery/probata-delivery/a-worktree-for-each-pull-request [unit]
#[test]
fn a_pull_request_without_a_worktree_at_its_commit_asks_for_one_and_never_to_switch() {
    let (repo, state, c1, c2) = two_pull_requests();

    for (own, missing, pr, kept) in [(&c1, &c2, "ana/app#13", "ana/app#12"), (&c2, &c1, "ana/app#12", "ana/app#13")] {
        repo.check_out(own);
        let refused = read_as_delivered(&repo, &state).map(|_| ()).unwrap_err();
        assert!(!refused.message.contains("Check out"), "{}", refused.message);
        assert!(!refused.message.contains(kept), "{}", refused.message);
        assert_refused(Err(refused), "commit_not_checked_out", &[pr, missing, "git worktree add", "register_pr", "worktree", "branch"]);
    }
}

// spec: probata-delivery/probata-delivery/results-not-in-origin [unit]
#[test]
fn results_that_did_not_reach_origin_hold_the_delivery() {
    let mut found = all_valid();
    found.checks.iter_mut().for_each(|check| check.shared = Some(false));
    let (repo, c1) = at_c1(found);

    assert_refused(deliver(&repo, round_at(&c1, &all_valid(), &[]), &c1), "ledger_not_shared", &[LEFT, REVIEW, "spec_run", "shares them again", "ask the user"]);
}

// spec: probata-delivery/probata-delivery/origin-cannot-be-read [unit]
#[test]
fn a_ledger_origin_does_not_give_holds_the_delivery_and_keeps_what_was_recorded() {
    let (repo, c1) = at_c1(ProbataReading { ledger_unread: Some("the connection timed out".into()), ..all_valid() });
    let state = round_at(&c1, &all_valid(), &[]);

    assert_refused(deliver(&repo, state.clone(), &c1), "ledger_unread", &["the connection timed out", "Present the result again"]);

    repo.read_as(&c1, all_valid());
    assert_eq!(deliver(&repo, state, &c1), Ok(()));
}

// spec: probata-delivery/probata-delivery/a-new-engine-the-user-approved [unit]
#[test]
fn a_branch_that_moves_the_project_to_probata_is_read_by_probata() {
    let repo = Repo::new(base());
    let c1 = repo.commit('1', base().with("alondra.toml", BY_PROBATA).with("specs/probata.toml", METHODS).with(BILLING, REFUNDS));
    repo.read_as(&c1, of(vec![left(ProbataState::Valid), review(ProbataState::Pending), one(FULL, ProbataKind::Test, ProbataState::Valid)]));
    let mut moved = task(ExecutionRole::Implementer);
    let files = [("alondra.toml", BY_PROBATA), ("specs/probata.toml", METHODS), (BILLING, REFUNDS)].map(|(path, text)| (path.to_owned(), Some(text.into()))).into();
    let before = BTreeMap::from([("alondra.toml".to_owned(), Some(String::from_utf8(base().0["alondra.toml"].clone()).unwrap().into()))]);
    moved.specs.approve(&"plan".into(), 1, SpecLevel::Light, &files, &alondra_domain_model::SpecCheck { before, ..by_probata() });
    moved.specs.approved.as_mut().unwrap().unwritten.clear();
    let state = state_with(moved);

    let (_, items) = ready(&repo, &state).unwrap();

    assert_eq!(named(&items), [format!("{REVIEW} judged")], "the checks Probata reads of the commit and finds without a valid result, none that holds one");
    assert_eq!(*repo.compared.lock().unwrap(), [Some(sha('0'))], "the files the branch changed are counted from the commit its own engine read");
    assert_eq!(spec_checks::delivery_refusal_with(&repo, &state, &"t".into(), &[]), None, "the settings and the specs are the approved ones");
}
