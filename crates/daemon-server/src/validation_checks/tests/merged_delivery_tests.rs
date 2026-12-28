use super::*;

// spec: merged-delivery/merged-delivery/a-result-on-work-already-merged-is-not-asked-for-its-specs-again [unit]
#[test]
fn a_text_result_on_a_commit_its_pull_request_merged_is_presented_without_its_specs_or_its_checks() {
    let (repo, state, earlier, _) = at_a_merged_commit();
    let owed: Vec<String> = owed_items(&engine::load(&repo.tree(&earlier)).unwrap(), &engine::load(&repo.tree(&earlier)).unwrap().report(None)).into_iter().map(|item| item.subject).collect();
    assert!(owed.contains(&"billing/unit".to_owned()), "the engine lists the suite there: {owed:?}");

    assert_eq!(presenting_text(&repo, state, &earlier), Ok(()));
}

// spec: merged-delivery/merged-delivery/a-result-on-work-already-merged-is-not-asked-for-its-specs-again [unit]
#[test]
fn a_task_that_continues_another_is_not_asked_for_what_the_first_one_merged() {
    let (repo, mut state, earlier, _) = at_a_merged_commit();
    let mut first = state.tasks[&TaskId::from("t")].clone();
    first.id = "first".into();
    state.pull_requests.get_mut(&numbered(5)).unwrap().task_id = "first".into();
    state.tasks.insert("first".into(), first);
    let task = state.tasks.get_mut(&TaskId::from("t")).unwrap();
    (task.pr_id, task.continues) = (None, Some("first".into()));

    assert_eq!(presenting_text(&repo, state, &earlier), Ok(()));
}

// spec: merged-delivery/merged-delivery/a-spec-change-nobody-approved-on-top-of-merged-work-is-refused [unit]
#[test]
fn a_spec_change_on_top_of_the_merged_commit_that_nobody_approved_is_refused() {
    let (repo, state, _, merged) = at_a_merged_commit();
    let on_top = repo.commit('3', repo.tree(&merged).with(PARTIAL, &FEATURE.replace("10 EUR are refunded", "12 EUR are refunded")));

    let refused = presenting_text(&repo, state.clone(), &on_top).unwrap_err();

    assert_eq!(refused.code, "specs_differ");
    assert!(refused.message.contains(PARTIAL) && !refused.message.contains(BOUNDARY_PATH), "only the file nobody approved: {}", refused.message);
    let task_id = TaskId::from("t");
    let mut read = state;
    for reading in spec_reading::read_delivery(&repo, &read, &task_id, &[], &BTreeMap::new()).expect("read") {
        read.tasks.get_mut(&task_id).unwrap().validation.push_reading(reading);
    }
    let by_the_domain = read.delivery_check(&task_id, &[DeliveryTarget::Text { text: "Done".into() }]);
    assert!(matches!(&by_the_domain, DeliveryCheck::SpecsDiffer { unapproved, .. } if *unapproved == [PARTIAL]), "{by_the_domain:?}");
}

// spec: merged-delivery/merged-delivery/no-round-opens-on-a-commit-already-merged [unit]
#[test]
fn asking_for_validation_of_a_commit_already_merged_names_its_pull_request_and_opens_no_round() {
    let (repo, _, earlier, merged) = at_a_merged_commit();
    let state = ended(with_pr(state_with(task(ExecutionRole::Implementer)), "ana/app", 5, &merged), 5, alondra_domain_model::PrState::Merged);
    let mut command = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: String::new(), items: vec![], scope: vec![], unpassed: vec![] };

    let refused = stamp_with(&repo, &CommitReadings::default(), &state, &mut command, &Tips::new()).unwrap_err();

    assert_eq!(refused.code, "nothing_to_validate");
    assert!(refused.message.contains("ana/app#5") && refused.message.contains(&earlier), "{}", refused.message);
    assert!(matches!(&command, Command::ReadyForValidation { head, items, .. } if head.is_empty() && items.is_empty()), "nothing opens a round");
    let ahead = repo.commit('3', repo.tree(&merged).with(CODE, "pub fn refund_after_midnight() {}\n"));
    stamp_with(&repo, &CommitReadings::default(), &state, &mut command, &Tips::new()).expect("work on top of the merged commit is validated");
    assert!(matches!(&command, Command::ReadyForValidation { head, .. } if *head == ahead));
}

// spec: merged-delivery/merged-delivery/a-round-left-open-on-merged-work-holds-the-result-only-for-what-it-found-not-met [unit]
#[test]
fn an_open_round_on_a_merged_commit_holds_the_result_only_for_what_is_not_met() {
    for (recorded, outcome) in [(ValidationState::Running, None), (ValidationState::Incomplete, None), (ValidationState::Unmet, Some("validation_unmet"))] {
        let (repo, _, earlier, merged) = at_a_merged_commit();
        let mut state = ended(with_pr(validated(&repo, &earlier, false), "ana/app", 5, &merged), 5, alondra_domain_model::PrState::Merged);
        let round = state.tasks.get_mut(&TaskId::from("t")).unwrap().validation.current_mut().unwrap();
        round.items.retain(|item| item.subject == "billing/unit");
        assert_eq!(round.items.len(), 1);
        round.items[0].state = recorded;

        let refused = presenting_text(&repo, state, &earlier).err();

        assert_eq!(refused.as_ref().map(|refused| refused.code.as_str()), outcome, "{recorded:?}: {refused:?}");
    }
}

// spec: merged-delivery/merged-delivery/a-check-that-fails-after-the-merge-is-recorded-and-goes-with-the-findings [unit]
#[test]
fn a_result_recorded_after_the_merge_takes_the_fingerprint_of_the_commit_the_worktree_is_at() {
    let repo = Repo::new(base());
    let merged = implemented(&repo);
    let mut state = ended(with_pr(validated(&repo, &merged, true), "ana/app", 5, &merged), 5, alondra_domain_model::PrState::Merged);
    state.tasks.get_mut(&TaskId::from("t")).unwrap().validation.current_mut().unwrap().state = RoundState::Delivered;
    let main = repo.commit('5', repo.tree(&merged).with(CODE, "pub fn refund_on_main() {}\n"));
    let mut command = Command::RecordValidation { task_id: "t".into(), subject: "billing/unit".into(), check: ValidationKind::Suite, verdict: ValidationVerdict::Unmet,
        reasoning: None, nearest_wrong: None, output: Some("1 failed".into()), evidence: vec![], inputs: "an agent's guess".into(), listed: None, head: None };

    stamp_with(&repo, &CommitReadings::default(), &state, &mut command, &Tips::new()).unwrap();

    let fingerprint = |commit: &str| engine::load(&repo.tree(commit)).unwrap().fingerprint("billing/unit", engine::Kind::Suite).unwrap();
    assert_ne!(fingerprint(&main), fingerprint(&merged));
    let Command::RecordValidation { inputs, head, .. } = command else { unreachable!() };
    assert_eq!((inputs, head), (fingerprint(&main), Some(main)));
}
