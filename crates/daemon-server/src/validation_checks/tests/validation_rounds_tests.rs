use super::*;

// spec: validation-rounds/blocked-delivery/a-valid-entry-needs-no-validation
#[test]
fn a_valid_ledger_entry_no_validator_recorded_needs_no_validation() {
    let repo = Repo::new(base());
    let (state, written) = suite_written_outside_a_round(&repo);
    let task = &state.tasks[&TaskId::from("t")];
    assert!(task.validates_itself() && !task.stages.staged, "a task without stages");
    assert!(task.validation.records.iter().all(|record| record.subject != "billing/unit"), "no validator recorded the suite");
    assert!(engine::load(&repo.tree(&written)).unwrap().report(None).items.iter().all(|item| item.state == engine::State::Valid), "the spec engine lists nothing on it");

    assert_eq!(named(&listed(&repo, &state, &Tips::new())), Vec::<String>::new(), "asking for validation lists nothing, which the domain refuses with nothing_to_validate");
    assert_eq!(check(&repo, state), Ok(DeliveryCheck::Validated), "the delivery at that commit is accepted");
}

// spec: validation-rounds/blocked-delivery/a-stray-ledger-file-blocks-nothing
#[test]
fn a_ledger_file_no_check_explains_blocks_nothing() {
    let repo = Repo::new(base());
    let (state, written) = suite_written_outside_a_round(&repo);
    let stray = repo.commit('3', repo.tree(&written).with(GONE, "inputs = \"sha256:e809ffef434a53f15e55052aa8357c84a409d716298abc5e68fa535ccf04bec3\"\n"));
    let report = engine::load(&repo.tree(&stray)).unwrap().report(None);
    assert_eq!(report.leftover, [GONE], "no item of the spec engine explains it");
    assert!(report.items.iter().all(|item| item.state == engine::State::Valid), "the spec engine lists nothing on it");

    assert_eq!(named(&listed(&repo, &state, &Tips::new())), Vec::<String>::new(), "asking for validation lists nothing, which the domain refuses with nothing_to_validate");
    assert_eq!(check(&repo, state), Ok(DeliveryCheck::Validated), "the delivery at that commit is accepted");
}

// spec: validation-rounds/blocked-delivery/base-missing-is-refused
#[test]
fn a_tip_of_the_base_the_worktree_lacks_is_refused_and_opens_no_round() {
    let repo = Repo::new(base());
    let head = implemented(&repo);
    let state = with_pr(state_with(task(ExecutionRole::Implementer)), "owner/repo", 2, &head);
    let id = alondra_domain_model::PrId("github.com/owner/repo#2".into());
    let mut command = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: String::new(), items: vec![], scope: vec![], unpassed: vec![], own_decisions: None, language: None };
    let refused = stamp_with(&repo, &CommitReadings::default(), &state, &mut command, &Tips::from([(id, github_base("main", sha('9')))])).unwrap_err();
    assert_eq!(refused.code, "base_missing");
    assert!(refused.message.contains("git fetch origin main"), "{}", refused.message);
    assert!(refused.message.contains("rebase"), "{}", refused.message);
    let Command::ReadyForValidation { head, items, .. } = &command else { unreachable!() };
    assert_eq!((head.clone(), named(items)), (String::new(), Vec::<String>::new()), "the command carries no commit and nothing to validate, so no round opens");
}

// spec: validation-rounds/blocked-delivery/round-and-delivery-agree
#[test]
fn recording_what_the_round_lists_lets_its_delivery_through() {
    let repo = Repo::new(base());
    let c1 = implemented(&repo);
    let project = engine::load(&repo.tree(&c1)).unwrap();
    let judged = ["billing.partial/part", "billing.partial/alone"].map(|scenario| project.verdict(scenario, engine::Kind::Adequate, engine::Verdict::Met, &[]).unwrap());
    let c2 = repo.commit('2', judged.into_iter().fold(repo.tree(&c1), |tree, entry| tree.with_bytes(&entry.path, entry.bytes)));
    let mut state = state_with(task(ExecutionRole::Implementer));
    let task = state.tasks.get_mut(&TaskId::from("t")).unwrap();
    task.stages = Default::default();
    task.specs.approved = Some(serde_json::from_value(serde_json::json!({ "card": "plan", "revision": 1, "level": "light", "mode": "committed", "files": {} })).expect("approved specs as stored"));
    let items = listed(&repo, &state, &Tips::new());
    assert_eq!(named(&items), ["billing/unit suite"], "the spec engine lists only the suite as not valid on c2");
    assert_eq!(Some(items[0].inputs.clone()), engine::load(&repo.tree(&c2)).unwrap().fingerprint("billing/unit", engine::Kind::Suite));
    let task = state.tasks.get_mut(&TaskId::from("t")).unwrap();
    task.validation.rounds.push(ValidationRound { number: 2, head: c2.clone(), implemented: c2.clone(), pr: None,
        items: items.iter().map(|item| RoundItem { subject: item.subject.clone(), kind: item.kind, inputs: item.inputs.clone(), state: ValidationState::Running, reason: None, rejected: false }).collect(),
        own_decisions: None, scope: vec![], state: RoundState::Validating, generation: None, findings: None, retried: false, returned: false });
    let mut record = record_suite("an agent's guess");
    stamp_with(&repo, &CommitReadings::default(), &state, &mut record, &Tips::new()).unwrap();
    let Command::RecordValidation { inputs, listed: on_c2, .. } = &record else { unreachable!() };
    assert_eq!(*inputs, items[0].inputs, "recorded at the round's commit");
    assert_eq!(on_c2.as_deref(), Some(items.as_slice()));
    let task = state.tasks.get_mut(&TaskId::from("t")).unwrap();
    task.validation.push_record(ValidationRecord { subject: "billing/unit".into(), kind: ValidationKind::Suite, inputs: inputs.clone(),
        verdict: ValidationVerdict::Met, round: 2, generation: 3, reasoning: None, nearest_wrong: None, output: None, evidence: vec![], revision: 2 });
    task.validation.current_mut().unwrap().items[0].state = ValidationState::Met;
    let c3 = suite_run(&repo, &c2, '3');

    assert_eq!(check(&repo, with_pr(state, "ana/app", 1, &c3)), Ok(DeliveryCheck::Validated), "the pull request at c3, which adds the suite's entry, is delivered");
}

// spec: validation-rounds/round-readings/one-reading-per-round
#[test]
fn a_round_reads_each_of_its_commits_once_however_many_validations_it_records() {
    let repo = Repo::new(base());
    let head = implemented(&repo);
    let readings = CommitReadings::default();
    let mut ready = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: String::new(), items: vec![], scope: vec![], unpassed: vec![], own_decisions: None, language: None };
    stamp_with(&repo, &readings, &state_with(task(ExecutionRole::Implementer)), &mut ready, &Tips::new()).unwrap();
    let state = validated(&repo, &head, false);
    let project = engine::load(&repo.tree(&head)).unwrap();
    let five = [("billing/unit", ValidationKind::Suite), ("billing.partial/part", ValidationKind::Adequate), ("billing.partial/alone", ValidationKind::Adequate),
        ("billing/unit", ValidationKind::Suite), ("billing.partial/part", ValidationKind::Adequate)];
    for (subject, kind) in five {
        let mut command = record(subject, kind);
        stamp_with(&repo, &readings, &state, &mut command, &Tips::new()).unwrap();
        assert_eq!(Some(recorded_inputs(&command).to_owned()), project.fingerprint(subject, kind.engine().unwrap()), "{subject} is recorded at its fingerprint on the round's commit");
    }
    assert_eq!(repo.reads(&head), 1, "the round's commit is read once");
    assert!(repo.reads(&sha('0')) <= 1, "its base is read at most once: {}", repo.reads(&sha('0')));
}

// spec: validation-rounds/round-readings/simultaneous-calls-share-a-reading
#[tokio::test(flavor = "multi_thread")]
async fn two_records_that_need_the_rounds_commit_at_once_share_one_reading() {
    let repo = std::sync::Arc::new(Repo::new(base()));
    let head = implemented(&repo);
    let state = std::sync::Arc::new(validated(&repo, &head, false));
    let readings = std::sync::Arc::new(CommitReadings::default());
    let (told, events) = std::sync::mpsc::channel();
    let (release, gate) = std::sync::mpsc::channel();
    *repo.entered.lock().unwrap() = Some(told.clone());
    *readings.1.lock().unwrap() = Some(told);
    *repo.gate.lock().unwrap() = Some(gate);
    let stamped = |subject: &'static str, kind: ValidationKind| {
        let (repo, readings, state) = (repo.clone(), readings.clone(), state.clone());
        alondra_core::clock::spawn_blocking(move || {
            let mut command = record(subject, kind);
            stamp_with(&*repo, &readings, &state, &mut command, &Tips::new()).map(|()| command)
        })
    };
    let first = stamped("billing/unit", ValidationKind::Suite);
    assert_eq!(events.recv().unwrap(), format!("git reads {head}"));
    let second = stamped("billing.partial/part", ValidationKind::Adequate);
    assert_eq!(events.recv().unwrap(), format!("waits for the reading of {head}"), "the second record arrived while git was still reading for the first");
    release.send(()).unwrap();
    let (unit, part) = (first.await.unwrap().unwrap(), second.await.unwrap().unwrap());
    assert!(!recorded_inputs(&unit).is_empty() && !recorded_inputs(&part).is_empty());
    assert_eq!(repo.reads(&head), 1, "the second record waited for the first one's reading");
}

// spec: validation-rounds/round-readings/failed-reading-is-tried-again
#[test]
fn a_reading_git_could_not_finish_is_tried_again_by_the_next_call() {
    let repo = Repo::new(base());
    let head = implemented(&repo);
    let state = validated(&repo, &head, false);
    let readings = CommitReadings::default();
    repo.failing.lock().unwrap().insert(head.clone());
    let refused = stamp_with(&repo, &readings, &state, &mut record("billing/unit", ValidationKind::Suite), &Tips::new()).unwrap_err();
    assert_eq!(refused.code, "worktree_unreadable");
    repo.failing.lock().unwrap().clear();
    let mut again = record("billing/unit", ValidationKind::Suite);
    stamp_with(&repo, &readings, &state, &mut again, &Tips::new()).unwrap();
    assert!(!recorded_inputs(&again).is_empty());
    assert_eq!(repo.reads(&head), 2, "git read it again");
}

// spec: validation-rounds/round-readings/kept-readings-are-bounded
#[test]
fn the_readings_of_the_last_eight_commits_are_kept() {
    let repo = Repo::new(base());
    let readings = CommitReadings::default();
    let commits: Vec<String> = ('1'..='9').map(|name| repo.commit(name, repo.tree(&sha('0')).with("README.md", &name.to_string()))).collect();
    for commit in &commits {
        readings.read(&repo, Path::new("/worktree"), commit).unwrap();
    }
    for commit in &commits[1..] {
        readings.read(&repo, Path::new("/worktree"), commit).unwrap();
        assert_eq!(repo.reads(commit), 1, "{commit} is one of the last eight and is still kept");
    }
    readings.read(&repo, Path::new("/worktree"), &commits[0]).unwrap();
    assert_eq!(repo.reads(&commits[0]), 2, "the first of nine was no longer kept");
    readings.read(&repo, Path::new("/worktree"), &commits[8]).unwrap();
    assert_eq!(repo.reads(&commits[8]), 1, "the newest is still kept after the first came back");
}

// spec: validation-rounds/validation-ways-out/follows-a-merge-of-the-base
#[test]
fn a_record_follows_the_worktree_to_a_commit_that_only_brings_in_its_base() {
    let repo = Repo::new(base());
    let handed_over = implemented(&repo);
    let (state, tips) = billing_moved_on(&repo, &handed_over);
    let merged = repo.commit('6', repo.tree(&handed_over).with(MONEY, "pub fn cents(amount: u32) -> u32 { amount * 100 }\n"));
    assert_ne!(suite_inputs(&repo, &merged), suite_inputs(&repo, &handed_over), "main changed the suite's fingerprint");
    assert_eq!(recorded_at(&repo, &state, &tips), (suite_inputs(&repo, &merged), Some(merged)));
}

// spec: validation-rounds/validation-ways-out/own-change-is-not-followed
#[test]
fn a_record_keeps_the_rounds_commit_when_the_worktree_changed_code_of_its_own() {
    let repo = Repo::new(base());
    let handed_over = implemented(&repo);
    let (state, tips) = billing_moved_on(&repo, &handed_over);
    repo.commit('6', repo.tree(&handed_over).with(MONEY, "pub fn cents(amount: u32) -> u32 { amount * 100 }\n")
        .with("crates/billing/src/lib.rs", "pub fn refund(paid: u32, _: u32) -> u32 { paid }\n"));
    assert_eq!(recorded_at(&repo, &state, &tips), (suite_inputs(&repo, &handed_over), None));
}
