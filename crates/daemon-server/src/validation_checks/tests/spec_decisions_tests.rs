use super::*;

// spec: spec-decisions/approval-notice/refused-while-unwritten
#[test]
fn ready_for_validation_waits_until_the_approved_files_are_written() {
    let repo = Repo::new(base());
    implemented(&repo);
    let mut task = task(ExecutionRole::Implementer);
    let files = SpecFiles::from([("specs/billing/partial.feature".to_owned(), Some(FEATURE.into()))]);
    task.specs.approve(&InteractionId("spec-amendment-t-a1".into()), 1, alondra_domain_model::SpecLevel::Light, &files, &alondra_domain_model::SpecCheck { mode: alondra_domain_model::SpecMode::Committed, ..Default::default() });
    assert!(!task.specs.due().is_empty(), "the approved file is owed to the worktree");
    let state = state_with(task);
    let mut command = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: String::new(), items: vec![], scope: vec![], unpassed: vec![], own_decisions: None, language: None };
    let refused = stamp_with(&repo, &CommitReadings::default(), &state, &mut command, &Tips::new()).unwrap_err();
    assert_eq!(refused.code, "specs_unwritten");
    assert!(refused.message.contains("specs/billing/partial.feature") && refused.message.contains("End your turn"), "{}", refused.message);
}

// spec: spec-decisions/spec-decision-wait/no-delivery-while-waiting
// spec: spec-decisions/spec-decision-wait/no-delivery-while-waiting-2
#[test]
fn a_delivery_whose_branch_holds_the_drafted_change_waits_for_the_users_decision() {
    let repo = Repo::new(base());
    let head = repo.commit('1', repo.tree(&sha('0')).with(REFUNDS, REFUNDS_FEATURE));
    let waiting = |state: AmendmentState| {
        let mut task = task(ExecutionRole::Implementer);
        task.stages.staged = false;
        task.stages.runs.clear();
        task.specs.approved = Some(serde_json::from_value(serde_json::json!({ "card": "plan", "revision": 1, "level": "light", "mode": "committed", "files": {} })).expect("approved specs as stored"));
        task.specs.amendments.push(alondra_domain_model::SpecAmendment { id: "a1".into(), reason: "Refund in two steps".into(), state,
            files: SpecFiles::from([(REFUNDS.to_owned(), Some(alondra_domain_model::specs::SpecContent::Text(REFUNDS_FEATURE.to_owned())))]), before: BTreeMap::new(), check: None, card: None, words: None, summary: None, by_user: None });
        with_pr(state_with(task), "ana/app", 7, &head)
    };

    let refused = presenting(&repo, waiting(AmendmentState::Proposed)).unwrap_err();

    assert_eq!(refused.code, "spec_change_open", "never specs_differ while the drafted change waits: {}", refused.message);
    assert_eq!(presenting(&repo, waiting(AmendmentState::Rejected)).unwrap_err().code, "specs_differ", "once rejected, its files are a change nobody approved");
}
