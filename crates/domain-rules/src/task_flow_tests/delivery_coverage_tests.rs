use super::*;

// spec: delivery-coverage/uncovered-files/uncovered-refused [unit]
#[test]
fn a_delivery_that_changes_a_file_no_spec_covers_is_refused_naming_it_and_the_way_out() {
    let mut s = with_pr();
    let (paths, count) = without_spec(&["tools/report.py"]);
    must(&mut s, Actor::System, covering(HEAD, true, paths, count, vec![]));

    let refused = exec(&mut s, node("a"), present_pull_request("result-1", PR, HEAD)).unwrap_err();

    assert_eq!(refused.code, "files_without_spec");
    assert!(refused.message.contains("tools/report.py"), "{}", refused.message);
    for way_out in ["boundary.toml", "`ignore`", "alondra.toml", "changes of specs the user approves"] {
        assert!(refused.message.contains(way_out), "the refusal lacks «{way_out}»: {}", refused.message);
    }
    assert!(!is_presented(&s, "result-1"), "nothing is presented");
}

// spec: delivery-coverage/uncovered-files/every-task-of-the-project [unit]
#[test]
fn every_kind_of_task_of_a_project_with_specs_is_held_for_a_file_no_spec_covers() {
    let (paths, count) = without_spec(&["tools/report.py"]);

    let mut staged = staged_validating();
    must(&mut staged, Actor::System, covering(C1, true, paths.clone(), count, vec![]));
    let staged_targets = vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: C1.into() }];

    let mut own_specs = approved();
    must(&mut own_specs, node("a"), Command::RegisterPr {
        task_id: "t".into(), pr_id: PR.into(), host: "github.com".into(), repository: "example/repo".into(), number: 7,
        head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
    });
    must(&mut own_specs, Actor::System, covering(HEAD, true, paths.clone(), count, vec![]));

    let mut no_specs = with_pr();
    must(&mut no_specs, Actor::System, covering(HEAD, true, paths.clone(), count, vec![]));

    let targets = vec![DeliveryTarget::PullRequest { pr_id: PR.into(), head: HEAD.into() }];
    assert!(the(&own_specs, "t").validates_itself() && !the(&no_specs, "t").gated() && the(&staged, "t").stages.staged);
    for (kind, check) in [
        ("a task in stages", staged.delivery_check(&"t".into(), &staged_targets)),
        ("a task without stages whose specs were approved", own_specs.delivery_check(&"t".into(), &targets)),
        ("a task without stages and without specs", no_specs.delivery_check(&"t".into(), &targets)),
    ] {
        assert_eq!(files_without_spec(check), (paths.clone(), count), "{kind}");
    }
}

// spec: delivery-coverage/uncovered-files/covered-by-another-component [unit]
#[test]
fn a_delivery_whose_files_are_all_covered_is_presented() {
    let mut s = with_pr();
    must(&mut s, Actor::System, covering(HEAD, true, vec![], 0, vec![]));

    must(&mut s, node("a"), present_pull_request("result-1", PR, HEAD));

    assert!(is_presented(&s, "result-1"));
}

// spec: delivery-coverage/uncovered-files/ignored-files-pass-and-count [unit]
#[test]
fn files_the_specs_ignore_never_hold_a_delivery() {
    let mut s = with_pr();
    must(&mut s, Actor::System, covering(HEAD, true, vec![], 0, vec![]));

    must(&mut s, node("a"), present_pull_request("result-1", PR, HEAD));

    assert!(is_presented(&s, "result-1"), "a reading counts no ignored file as uncovered");
}

// spec: delivery-coverage/uncovered-files/ignoring-needs-approval [unit]
#[test]
fn adding_an_ignore_pattern_without_the_users_approval_is_refused_as_a_change_of_specs() {
    let mut s = approved();
    must(&mut s, node("a"), Command::RegisterPr {
        task_id: "t".into(), pr_id: PR.into(), host: "github.com".into(), repository: "example/repo".into(), number: 7,
        head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
    });
    must(&mut s, Actor::System, covering(HEAD, true, vec![], 0, vec![alondra_domain_model::SpecFileChange { path: "alondra.toml".into(), approved: false, missing: false }]));

    let refused = exec(&mut s, node("a"), present_pull_request("result-1", PR, HEAD)).unwrap_err();

    assert_eq!(refused.code, "specs_differ");
    assert!(refused.message.contains("alondra.toml"), "{}", refused.message);
}

// spec: delivery-coverage/uncovered-files/ignoring-needs-approval [unit]
#[test]
fn an_ignore_pattern_added_to_the_settings_is_read_as_an_unapproved_change_and_refuses_the_delivery() {
    let base = Mem::project();
    let head = base.clone().with(specs::SETTINGS_PATH, &SETTINGS.replace("enabled = true\n\n[decisions]", "enabled = true\nignore = [\"tools/**\"]\n\n[decisions]"));
    let drift = specs::drift(&head, &base, &BTreeMap::new()).unwrap();
    assert_eq!(drift, [specs::SpecDrift { path: specs::SETTINGS_PATH.into(), approved: false }], "the ignore list is part of the settings the user approves");

    let mut s = approved();
    must(&mut s, node("a"), Command::RegisterPr {
        task_id: "t".into(), pr_id: PR.into(), host: "github.com".into(), repository: "example/repo".into(), number: 7,
        head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
    });
    let changed = drift.into_iter().map(|file| alondra_domain_model::SpecFileChange { path: file.path, approved: file.approved, missing: false }).collect();
    must(&mut s, Actor::System, covering(HEAD, true, vec![], 0, changed));

    let refused = exec(&mut s, node("a"), present_pull_request("result-1", PR, HEAD)).unwrap_err();

    assert_eq!(refused.code, "specs_differ");
    assert!(refused.message.contains("alondra.toml"), "{}", refused.message);
}

// spec: delivery-coverage/uncovered-files/project-without-specs [unit]
#[test]
fn a_project_without_specs_is_not_checked_for_files_without_a_spec() {
    let mut s = with_pr();
    must(&mut s, Actor::System, covering(HEAD, false, vec![], 0, vec![]));

    must(&mut s, node("a"), present_pull_request("result-1", PR, HEAD));

    assert!(is_presented(&s, "result-1"));
}

// spec: delivery-coverage/uncovered-files/many-uncovered [unit]
#[test]
fn a_refusal_names_the_first_twenty_files_and_counts_the_rest() {
    let all: Vec<String> = (0..45).map(|n| format!("tools/file-{n:02}.py")).collect();
    let mut s = with_pr();
    must(&mut s, Actor::System, covering(HEAD, true, all.clone(), 45, vec![]));

    let refused = exec(&mut s, node("a"), present_pull_request("result-1", PR, HEAD)).unwrap_err();

    assert_eq!(refused.code, "files_without_spec");
    assert!(refused.message.contains(&all[..20].join(", ")), "{}", refused.message);
    assert!(refused.message.contains("and 25 more") && !refused.message.contains("tools/file-20.py"), "{}", refused.message);
    assert_eq!(the(&s, "t").validation.reading_of(HEAD, false).map(|reading| reading.uncovered_count), Some(45), "the reading keeps the count");
}
