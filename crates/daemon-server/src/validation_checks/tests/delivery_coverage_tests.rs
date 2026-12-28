use super::*;

// spec: delivery-coverage/delivery-evidence/every-deliverer [unit]
#[test]
fn whoever_presents_a_validated_delivery_its_card_keeps_what_was_validated() {
    let repo = Repo::new(base());
    let head = implemented(&repo);
    let validator = validated(&repo, &head, true);
    let implementer = blocked_then_implementer(&repo, &head);
    let mut itself = validated(&repo, &head, true);
    let task = itself.tasks.get_mut(&TaskId::from("t")).unwrap();
    task.stages = Default::default();
    task.specs.approved = Some(serde_json::from_value(serde_json::json!({ "card": "plan", "revision": 1, "level": "light", "mode": "committed", "files": {} })).expect("approved specs as stored"));
    repo.commit('2', ledger_for(&repo, &head));
    repo.commit('3', repo.tree(&sha('2')).with("version.bzl", "VERSION = \"2\"\n"));

    for state in [validator, implementer.clone(), itself] {
        assert_shows_what_was_validated(&shown_of(&repo, &state));
    }

    let mut by_alondra = presented(&repo, implementer, &sha('3'), "alondra-delivers");
    by_alondra.interactions.get_mut(&InteractionId("alondra-delivers".into())).unwrap().system_card = Some(SystemCard::OpenPrDelivery);
    let mut tried = BTreeSet::new();
    let kept = recover_pass(&repo, &NoImages, &by_alondra, false, &mut tried);
    assert_shows_what_was_validated(kept[0].2.as_ref().unwrap().as_ref().expect("Alondra's own delivery keeps it too"));
    assert!(recover_pass(&repo, &NoImages, &by_alondra, false, &mut tried).is_empty(), "each is tried once while Alondra runs");
}

// spec: delivery-coverage/delivery-evidence/recovered-from-saved-validations [unit]
#[test]
fn a_delivery_stored_without_its_evidence_gets_it_back_once_its_worktree_is_gone() {
    let repo = Repo::new(base());
    let head = implemented(&repo);
    let state = blocked_then_implementer(&repo, &head);
    let delivered_commit = repo.commit('2', ledger_for(&repo, &head).with("specs/billing/notes.feature", NOTES));
    let mut state = presented(&repo, state, &delivered_commit, "result-1");
    let records = &mut state.tasks.get_mut(&TaskId::from("t")).unwrap().validation.records;
    for subject in ["billing.partial/part", "billing.partial/alone"] {
        records.push(ValidationRecord { subject: subject.into(), kind: ValidationKind::Adequate, inputs: "sha256:an-older-commit".into(), verdict: ValidationVerdict::Unmet, round: 2, generation: 5,
            reasoning: Some("Saved at another fingerprint".into()), nearest_wrong: None, output: None, evidence: vec![], revision: 2 });
    }
    *repo.gone.lock().unwrap() = true;
    *repo.no_base.lock().unwrap() = true;
    let state = merged_and_released(state);

    assert!(pass_due(&state, true, &BTreeSet::new()) && !pass_due(&state, false, &BTreeSet::new()), "a pass runs when Alondra starts, though nothing in memory lacks its evidence");
    assert!(recover_pass(&repo, &NoImages, &state, false, &mut BTreeSet::new()).is_empty(), "a node's delivery is recovered only when Alondra starts");
    let recovered = recover_pass(&repo, &NoImages, &state, true, &mut BTreeSet::new());

    let [(task, id, Ok(Some(shown)))] = &recovered[..] else { panic!("{recovered:?}") };
    assert_eq!((task.0.as_str(), id, shown.head.as_str()), ("t", &delivery(), delivered_commit.as_str()));
    let bases: Vec<(&str, Option<&str>)> = shown.specs.iter().map(|spec| (spec.id.as_str(), spec.base.as_deref())).collect();
    assert_eq!(bases, [("billing.notes", None), ("billing.partial", Some(FEATURE))], "compared with the base of the reading, where the notes spec does not exist yet");
    let mut validated = shown.clone();
    validated.specs.retain(|spec| spec.id == "billing.partial");
    assert_shows_what_was_validated(&validated);
}

// spec: delivery-coverage/delivery-evidence/kept-once [unit]
#[test]
fn a_delivery_whose_evidence_is_kept_is_never_read_again() {
    let repo = Repo::new(base());
    let head = implemented(&repo);
    let state = blocked_then_implementer(&repo, &head);
    let delivered_commit = repo.commit('2', ledger_for(&repo, &head));
    let mut state = presented(&repo, state, &delivered_commit, "result-1");
    let kept = DeliveredValidation { delivery: delivery(), head: delivered_commit, ..Default::default() };
    state.tasks.get_mut(&TaskId::from("t")).unwrap().validation.push_delivered(kept);
    repo.commits.lock().unwrap().clear();
    let on_disk = merged_and_released(state.clone());

    assert!(recover_pass(&repo, &NoImages, &state, true, &mut BTreeSet::new()).is_empty());
    assert!(recover_pass(&repo, &NoImages, &on_disk, true, &mut BTreeSet::new()).is_empty(), "the kept evidence of a task whose details are on disk only is not read again");
}

// spec: delivery-coverage/delivery-evidence/unreadable-delivery [unit]
#[test]
fn a_commit_that_cannot_be_read_says_which_delivery_and_why_and_keeps_nothing() {
    let repo = Repo::new(base());
    let head = implemented(&repo);
    let state = blocked_then_implementer(&repo, &head);
    let delivered_commit = repo.commit('2', ledger_for(&repo, &head));
    let state = presented(&repo, state, &delivered_commit, "result-1");
    repo.commits.lock().unwrap().remove(&delivered_commit);
    let on_disk = merged_and_released(state.clone());
    let unreadable_details = released(state.clone(), false);

    for state in [&state, &on_disk] {
        let recovered = recover_pass(&repo, &NoImages, state, true, &mut BTreeSet::new());

        let [(task, id, read)] = &recovered[..] else { panic!("{recovered:?}") };
        let Kept::Unreadable(said) = kept(task, id, read.clone()) else { panic!("{read:?} is kept") };
        assert!(said.starts_with("result-1 of t: ") && said.ends_with(&format!("no commit {delivered_commit}")), "{said}");
        assert_eq!(state.tasks[&TaskId::from("t")].final_presentation.as_ref(), Some(&delivery()), "the delivery stays as it was presented");
    }
    let recovered = recover_pass(&repo, &NoImages, &unreadable_details, true, &mut BTreeSet::new());
    let [(task, id, read)] = &recovered[..] else { panic!("{recovered:?}") };
    let Kept::Unreadable(said) = kept(task, id, read.clone()) else { panic!("{read:?} is kept") };
    assert!(said.starts_with("result-1 of t: ") && said.ends_with("the database cannot be read"), "{said}");
}

// spec: delivery-coverage/files-outside-the-task/rest-file-inside-when-the-rest-is-the-tasks [unit]
#[test]
fn a_file_of_the_rest_is_inside_a_task_of_the_rest_owner() {
    let repo = with_a_rest_owner("");

    let told = told_outside(&repo, validating(&["legacy/all-tests"]), &edited(&["tools/report.py", "crates/billing/src/lib.rs"]));

    assert_eq!(told, ["crates/billing/src/lib.rs"]);
}

// spec: delivery-coverage/files-outside-the-task/rest-file-outside-for-another-component [unit]
#[test]
fn a_file_of_the_rest_is_outside_a_task_of_another_component() {
    let repo = with_a_rest_owner("");
    let mut task = validating(&["billing/unit"]);
    task.specs.approved = Some(serde_json::from_value(serde_json::json!({
        "card": "plan", "revision": 0, "level": "full", "mode": "committed", "files": { "specs/billing/partial.feature": null },
    })).expect("approved specs as they are stored"));

    let told = told_outside(&repo, task, &edited(&["tools/report.py", "crates/billing/src/lib.rs"]));

    assert_eq!(told, ["tools/report.py"]);
}

// spec: delivery-coverage/files-outside-the-task/input-of-the-task-is-inside [unit]
#[test]
fn a_file_a_component_of_the_task_names_as_an_input_is_inside() {
    let named = with_a_rest_owner("\"Cargo.toml\"");
    let unnamed = with_a_rest_owner("");

    assert_eq!(told_outside(&named, validating(&["billing/unit"]), &edited(&["Cargo.toml"])), Vec::<String>::new());
    assert_eq!(told_outside(&unnamed, validating(&["billing/unit"]), &edited(&["Cargo.toml"])), ["Cargo.toml"], "only naming it puts it inside");
}

// spec: delivery-coverage/files-outside-the-task/spec-files-are-inside [unit]
#[test]
fn the_files_of_the_specs_are_inside_every_task() {
    let repo = with_a_rest_owner("");
    let refunds = FEATURE.replace("billing.partial", "billing.refunds");
    let tests = format!("{TESTS}\n// spec: billing.refunds/part\n#[test]\nfn refunds_part() {{}}\n\n// spec: billing.refunds/alone\n#[test]\nfn refunds_alone() {{}}\n");
    let entry = engine::load(&repo.tree(&sha('0'))).unwrap().suite_passed("billing", "unit").unwrap();
    assert_eq!(entry.path, "specs/ledger/billing/suites/unit.toml");
    let specs_changed = [("specs/billing/refunds.feature", refunds), (
        "specs/ledger/billing/suites/unit.toml", String::from_utf8(entry.bytes).unwrap()),
        ("alondra.toml", format!("{SETTINGS}# changed\n"))];
    let marked = ("crates/billing/tests/refunds.rs", tests);

    let told = told_outside(&repo, validating(&["billing/unit"]), &[&specs_changed[..], &[marked.clone()]].concat());
    assert_eq!(told, Vec::<String>::new());

    let told = told_outside(&repo, validating(&["billing/unit"]), &[&specs_changed[..], &[marked], &edited(&["tools/report.py"])].concat());
    assert_eq!(told, ["tools/report.py"], "the list is filled by the same hand-over");
}

// spec: delivery-coverage/uncovered-files/uncovered-refused [unit]
// spec: delivery-coverage/uncovered-files/every-task-of-the-project [unit]
#[test]
fn a_commit_that_changes_a_file_no_component_names_is_read_with_it_uncovered_in_every_kind_of_task() {
    for staged in [true, false] {
        let (repo, state) = changing(base(), &[file("crates/billing/src/lib.rs"), file("tools/report.py")], staged);

        assert_eq!(check(&repo, state), Ok(DeliveryCheck::FilesWithoutSpec { paths: vec!["tools/report.py".into()], total: 1 }), "staged {staged}");
    }
}

// spec: delivery-coverage/uncovered-files/covered-by-another-component [unit]
#[test]
fn a_file_another_component_owns_is_covered() {
    let accounts = |text: &str| text.replace("billing", "accounts");
    let repo = Repo::new(base().with("specs/accounts/boundary.toml", &accounts(BOUNDARY)).with("specs/accounts/partial.feature", &accounts(FEATURE))
        .with("crates/accounts/tests/refunds.rs", &accounts(TESTS)));
    let about_billing = repo.tree(&sha('0')).with("crates/billing/src/lib.rs", "pub fn refund(paid: u32, part: u32) -> u32 { part.min(paid) }\n");
    let implemented = repo.commit('1', about_billing.clone().with("crates/accounts/src/lib.rs", "pub fn balance() -> u32 { 0 }\n"));
    let validated_state = validated(&repo, &implemented, true);
    assert!(validated_state.tasks[&TaskId::from("t")].validation.current().unwrap().items.iter().any(|item| item.subject == "accounts/unit"), "the file is read as the accounts component's");
    let delivered = repo.commit('2', ledger_of_everything_owed(&repo, &implemented));
    let state = with_pr(validated_state, "ana/app", 12, &delivered);
    repo.check_out(&sha('0'));

    assert_eq!(presenting(&repo, state), Ok(()), "every validation it lists is recorded, so the delivery is presented");

    let uncovered = repo.commit('3', about_billing.with("tools/report.py", "x\n"));
    let mut implementer = task(ExecutionRole::Implementer);
    implementer.stages.staged = false;
    let refused = presenting(&repo, with_pr(state_with(implementer), "ana/app", 12, &uncovered)).unwrap_err();
    assert_eq!(refused.code, "files_without_spec", "a file no component owns still holds it: {}", refused.message);
}

// spec: delivery-coverage/uncovered-files/ignored-files-pass-and-count [unit]
#[test]
fn files_the_settings_ignore_pass_and_are_counted_without_being_named() {
    let ignoring = base().with("alondra.toml", &format!("{SETTINGS}ignore = [\".musts/**\"]\n"));
    let ledger: Vec<(String, &str)> = (0..530).map(|n| file(&format!(".musts/ledger/{n}.json"))).collect();
    let repo = Repo::new(ignoring);
    let tree = ledger.iter().fold(repo.tree(&sha('0')).with("crates/billing/src/lib.rs", "pub fn refund(paid: u32, part: u32) -> u32 { part.min(paid) }\n"), |tree, (path, text)| tree.with(path, text));
    let implemented = repo.commit('1', tree);
    let validated_state = validated(&repo, &implemented, true);
    let delivered = repo.commit('2', ledger_of_everything_owed(&repo, &implemented));
    let state = with_pr(validated_state, "ana/app", 12, &delivered);
    repo.check_out(&sha('0'));

    assert_eq!(presenting(&repo, state.clone()), Ok(()), "ignored files are not files without a spec, so the delivery is presented");
    let shown = shown_of(&repo, &state);
    assert_eq!((shown.ignored, shown.outside), (530, vec![]));
}

// spec: delivery-coverage/uncovered-files/project-without-specs [unit]
// spec: specs-without-stages/specs-without-stages/project-without-specs-unchanged [unit]
#[test]
fn a_project_without_settings_has_no_file_without_a_spec() {
    let (repo, state) = changing(Tree(BTreeMap::new()).with("README.md", "x\n"), &[file("tools/report.py")], false);
    let task_id = TaskId::from("t");
    let tips = state.open_prs(&state.tasks[&task_id]).map(|pr| (pr.id.clone(), github_base(&pr.base, sha('0')))).collect();
    let readings = spec_reading::read_delivery(&repo, &state, &task_id, &[], &tips).unwrap();

    assert!(!readings.is_empty() && readings.iter().all(|reading| !reading.specs && reading.owed.is_empty() && reading.problems.is_empty()), "{readings:?}");
    assert_eq!(check(&repo, state), Ok(DeliveryCheck::NotGated));
}

// spec: delivery-coverage/uncovered-files/many-uncovered [unit]
#[test]
fn many_uncovered_files_are_kept_by_count_and_named_twenty_at_a_time() {
    let files: Vec<(String, &str)> = (0..45).map(|n| file(&format!("tools/file-{n:02}.py"))).collect();
    let (repo, state) = changing(base(), &files, false);

    let held = check(&repo, state).unwrap();

    let DeliveryCheck::FilesWithoutSpec { paths, total } = &held else { panic!("{held:?}") };
    assert_eq!((paths.len(), *total), (45, 45));
    let said = held.refusal(None).unwrap();
    assert_eq!(said.code, "files_without_spec");
    assert!(said.message.contains(&paths[..20].join(", ")) && said.message.contains("and 25 more") && !said.message.contains("file-20.py"), "{}", said.message);
}

// spec: delivery-coverage/uncovered-files/ignoring-needs-approval [unit]
#[test]
fn a_branch_that_adds_an_ignore_pattern_is_refused_as_a_change_of_specs() {
    let repo = Repo::new(base());
    let ignoring = repo.tree(&sha('0')).with("alondra.toml", &format!("{SETTINGS}ignore = [\"tools/**\"]\n"))
        .with("tools/release.py", "print(1)\n");
    let head = repo.commit('1', ignoring);
    repo.check_out(&sha('0'));
    let state = with_pr(state_with(task(ExecutionRole::Implementer)), "ana/app", 1, &head);
    let refused = check(&repo, state).unwrap();
    assert_eq!(refused, DeliveryCheck::SpecsDiffer { unapproved: vec!["alondra.toml in pull request ana/app#1".into()], other: vec![], missing: vec![] });
    let refusal = refused.refusal(Some(ExecutionRole::Implementer)).unwrap();
    assert_eq!(refusal.code, "specs_differ");
    assert!(refusal.message.contains("alondra.toml"), "{}", refusal.message);
}

// spec: delivery-coverage/uncovered-files/ignoring-needs-approval [unit]
#[test]
fn a_branch_that_adds_an_ignore_pattern_the_user_never_approved_is_refused_as_a_change_of_specs() {
    let repo = Repo::new(base());
    let ignoring = repo.tree(&sha('0')).with("alondra.toml", &format!("{SETTINGS}ignore = [\"tools/**\"]\n"))
        .with("tools/report.py", "print('report')\n");
    let head = repo.commit('1', ignoring);
    repo.check_out(&sha('0'));
    let state = with_pr(state_with(task(ExecutionRole::Implementer)), "ana/app", 1, &head);
    let refused = check(&repo, state).unwrap();
    assert_eq!(refused, DeliveryCheck::SpecsDiffer { unapproved: vec!["alondra.toml in pull request ana/app#1".into()], other: vec![], missing: vec![] });
    let refusal = refused.refusal(Some(ExecutionRole::Implementer)).unwrap();
    assert_eq!(refusal.code, "specs_differ");
    assert!(refusal.message.contains("alondra.toml"), "{}", refusal.message);
}

// spec: delivery-coverage/delivery-evidence/every-deliverer [unit]
#[test]
fn a_result_on_an_earlier_commit_of_the_merged_history_shows_what_was_merged() {
    let repo = Repo::new(base());
    let draft = repo.commit('4', repo.tree(&sha('0')).with(CODE, "pub fn refund_draft() {}\n"));
    let head = implemented(&repo);
    let merged = repo.commit('2', ledger_for(&repo, &head));
    repo.forks.lock().unwrap().insert((draft.clone(), merged.clone()), draft.clone());
    repo.check_out(&draft);
    let state = ended(with_pr(validated(&repo, &head, true), "ana/app", 5, &merged), 5, alondra_domain_model::PrState::Merged);

    let shown = shown_of(&repo, &state);

    assert_eq!(shown.head, merged);
    assert_shows_what_was_validated(&shown);
}
