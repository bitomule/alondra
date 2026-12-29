use super::*;

// spec: delivered-prs/other-repository/validation-ignores-another-repository [unit]
#[test]
fn a_pull_request_of_another_repository_never_gives_the_base() {
    let repo = in_app();
    let state = state_with(task(ExecutionRole::Implementer));
    let alone = listed(&repo, &state, &Tips::new());
    let other = with_pr(state, "owner/tool", 1, &sha('7'));
    let id = alondra_domain_model::PrId("github.com/owner/tool#1".into());
    assert_eq!(listed(&repo, &other, &Tips::from([(id, github_base("main", sha('9')))])), alone);
}

// spec: delivered-prs/other-repository/own-pull-request-gives-the-base [unit]
#[test]
fn the_base_comes_from_the_pull_request_of_the_tasks_own_repository() {
    let repo = in_app();
    let state = with_pr(with_pr(state_with(task(ExecutionRole::Implementer)), "owner/tool", 1, &sha('7')), "owner/app", 2, &sha('6'));
    let tips = Tips::from([
        (alondra_domain_model::PrId("github.com/owner/tool#1".into()), github_base("main", sha('9'))),
        (alondra_domain_model::PrId("github.com/owner/app#2".into()), github_base("main", sha('8'))),
    ]);
    let mut command = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: String::new(), items: vec![], scope: vec![], unpassed: vec![] };
    let refused = stamp_with(&repo, &CommitReadings::default(), &state, &mut command, &tips).unwrap_err();
    assert!(refused.message.contains(&sha('8')) && !refused.message.contains(&sha('9')), "{}", refused.message);
}

// spec: delivered-prs/other-repository-prs/blocked-train-is-delivered [unit]
#[test]
fn a_task_in_stages_delivers_its_pull_request_of_another_repository_read_in_its_worktree_of_it() {
    let (repo, state) = other_repository(Tree(BTreeMap::new()).with("src/parser.rs", "pub fn parse() {}\n"), true);
    let readings = read_as_delivered(&repo, &state).unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));
    let lib = readings.iter().find(|reading| reading.commit == sha('a')).expect("the pull request's commit is read");
    assert_eq!((lib.repository.as_deref(), lib.specs), (Some("owner/lib"), false), "read in the worktree of owner/lib, which has no specs");
    assert_eq!(check(&repo, state), Ok(DeliveryCheck::NotGated), "nothing more is asked of a repository without specs");
}

// spec: delivered-prs/other-repository-prs/approved-specs-only-in-own-repository [unit]
#[test]
fn the_approved_specs_are_compared_only_with_the_worktrees_of_the_tasks_own_repository() {
    let (repo, state) = with_lib_worktree();
    let refused = crate::spec_checks::delivery_refusal_with(&repo, &state, &"t".into(), &[]).map(|refused| refused.message);
    assert_eq!(refused, None, "neither the boundary owner/lib lacks nor owner/lib's own spec counts");

    let unapproved = |repo: &Repo, name: char| {
        let tree = repo.tree(&sha('1')).with("specs/billing/partial.feature", &FEATURE.replace("10 EUR are refunded", "12 EUR are refunded"));
        repo.commits.lock().unwrap().insert(sha(name), tree);
        sha(name)
    };
    let subagent = PathBuf::from("/subagent");
    repo.origins.lock().unwrap().insert(subagent.clone(), "owner/app".into());
    repo.checkouts.lock().unwrap().insert(subagent.clone(), (unapproved(&repo, '2'), sha('0')));
    let refused = crate::spec_checks::delivery_refusal_with(&repo, &state, &"t".into(), &[]).expect("another worktree of owner/app is still compared");
    assert_eq!(refused.code, "specs_differ");
    assert!(refused.message.contains("specs/billing/partial.feature") && !refused.message.contains("grammar"), "{}", refused.message);

    repo.checkouts.lock().unwrap().remove(&subagent);
    repo.origins.lock().unwrap().remove(&subagent);
    let own = unapproved(&repo, '3');
    repo.check_out(&own);
    let refused = crate::spec_checks::delivery_refusal_with(&repo, &state, &"t".into(), &[]).expect("the own worktree is still compared");
    assert!(refused.message.contains("specs/billing/partial.feature") && !refused.message.contains("grammar"), "{}", refused.message);
}

// spec: delivered-prs/own-stack/whole-stack [unit]
#[test]
fn a_whole_stack_of_the_tasks_own_pull_requests_is_compared_each_with_the_one_below() {
    let (repo, state) = stack();
    assert_eq!(refused_for_its_specs(&repo, state, (&sha('2'), &sha('0')), &[(1, &sha('0')), (2, &sha('1'))]), None);
}

// spec: delivered-prs/own-stack/only-the-lowest [unit]
#[test]
fn the_lowest_of_a_stack_is_delivered_without_reading_the_one_above() {
    let (repo, state) = stack();
    let readings = spec_reading::read_delivery(&repo, &state, &"t".into(), &[at(1, '1')], &BTreeMap::from([(numbered(1), github_base("main", sha('0')))]));
    assert_eq!(readings.expect("the one above is not read").iter().filter(|reading| !reading.worktree).map(|reading| reading.commit.clone()).collect::<Vec<_>>(), [sha('1')]);
    assert_eq!(refused_presenting(&repo, state, &[at(1, '1')], (&sha('1'), &sha('0')), &[(1, &sha('0'))]), None);
}

// spec: delivered-prs/own-stack/only-the-lowest [unit]
#[test]
fn a_worktree_on_the_pull_request_left_out_is_not_compared() {
    let (repo, mut state) = stack();
    let unfinished = repo.commit('3', repo.tree(&sha('2')).with("alondra.toml", &format!("{SETTINGS}ignore = [\"tools/**\"]\n")));
    state.pull_requests.get_mut(&numbered(2)).unwrap().head = unfinished.clone();
    repo.branches.lock().unwrap().insert("/worktree".into(), "printer".into());
    let tips = [(1, &*sha('0')), (2, &*sha('1'))];
    assert_eq!(refused_presenting(&repo, state.clone(), &[at(1, '1')], (&unfinished, &sha('0')), &tips), None);
    let (code, message) = refused_presenting(&repo, state, &[at(1, '1'), at(2, '3')], (&unfinished, &sha('0')), &tips).expect("delivered, it is");
    assert!(code == "specs_differ" && message.contains("ana/app#2") && !message.contains("ana/app#1"), "{message}");
}

// spec: delivered-prs/own-stack/the-one-above-closed [unit]
#[test]
fn the_lowest_is_delivered_without_the_specs_of_the_one_above_closed_without_merging() {
    let (repo, state) = stack();
    let state = ended(state, 2, alondra_domain_model::PrState::Closed);
    assert_eq!(refused_for_its_specs(&repo, state, (&sha('1'), &sha('0')), &[(1, &sha('0'))]), None);
}

// spec: delivered-prs/other-repository-prs/closed-pull-request-worktree-not-read [unit]
#[test]
fn the_worktree_of_a_pull_request_of_another_repository_closed_without_merging_is_not_read() {
    let (repo, state) = with_lib_worktree();
    let mut state = with_pr(with_pr(state, "owner/app", 5, &sha('1')), "owner/lib", 2, &sha('l'));
    state.pull_requests.get_mut(&alondra_domain_model::PrId("github.com/owner/lib#2".into())).unwrap().state = alondra_domain_model::PrState::Closed;

    assert_eq!(crate::spec_checks::delivery_refusal_with(&repo, &state, &"t".into(), &[]).map(|refused| refused.message), None);
    let readings = read_as_delivered(&repo, &state).unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));
    assert!(readings.iter().all(|reading| reading.repository.is_none() && reading.commit != sha('l')), "{readings:?}");
    assert_eq!(repo.reads(&sha('l')), 0, "its commit is never read");
}

// spec: delivered-prs/other-repository-prs/no-worktree-of-that-repository [unit]
#[test]
fn a_pull_request_of_a_repository_the_task_has_no_worktree_of_is_refused_naming_what_it_needs() {
    let (repo, state) = other_repository(Tree(BTreeMap::new()).with("src/parser.rs", "pub fn parse() {}\n"), false);
    let refused = read_as_delivered(&repo, &state).unwrap_err();
    assert_eq!(refused.code, "pr_repository_unreadable");
    assert!(refused.message.contains("owner/lib#2") && refused.message.contains("needs a worktree of owner/lib"), "{}", refused.message);
    assert!(refused.message.contains("register owner/lib#2 again with register_pr and that worktree's absolute path in worktree"), "{}", refused.message);
    assert_eq!(repo.reads(&sha('a')), 0, "its commit is never read in the task's own worktree");
}

// spec: delivered-prs/other-repository-prs/worktree-named-at-registration [unit]
// spec: delivered-prs/other-repository-prs/worktree-named-at-registration-2 [unit]
#[test]
fn a_worktree_of_the_pull_requests_repository_on_its_branch_is_taken_with_its_canonical_path() {
    let (top, repo, mut command) = named_worktree();
    stamp_named_worktree(&repo, &git_lists, &state_with(task(ExecutionRole::Implementer)), &mut command).unwrap();
    let Command::RegisterPr { worktree, .. } = command else { unreachable!() };
    assert_eq!(worktree.as_deref(), Some(top.display().to_string().as_str()));
}

// spec: delivered-prs/other-repository-prs/named-worktree-refused [unit]
#[test]
fn a_worktree_that_is_not_the_pull_requests_is_refused_saying_why() {
    let state = state_with(task(ExecutionRole::Implementer));
    let (top, repo, command) = named_worktree();
    repo.origins.lock().unwrap().insert(top.clone(), "owner/other".into());
    assert!(named_refusal(&repo, &state, &git_lists, command).contains("it pushes to owner/other, not to owner/lib"));

    let (top, repo, command) = named_worktree();
    repo.branches.lock().unwrap().insert(top.clone(), "main".into());
    assert!(named_refusal(&repo, &state, &git_lists, command).contains("it has main checked out, not parse-config"));

    let (top, repo, command) = named_worktree();
    repo.mains.lock().unwrap().insert(top.clone());
    assert!(named_refusal(&repo, &state, &git_lists, command).contains("it is the main checkout of its repository"));

    let (top, repo, command) = named_worktree();
    let mut held = state.clone();
    let mut other = task(ExecutionRole::Implementer);
    other.id = "t2".into();
    other.worktrees.insert(top.display().to_string(), alondra_domain_model::TaskWorktree {
        origin: alondra_domain_model::WorktreeOrigin::Entered, branch: None, discard: false, end: None });
    held.tasks.insert("t2".into(), other);
    assert!(named_refusal(&repo, &held, &git_lists, command).contains("task t2 holds it"));

    let (_, repo, command) = named_worktree();
    let unlisted = |_: &Path| Err("git does not list it among the worktrees of its repository".to_owned());
    assert!(named_refusal(&repo, &state, &unlisted, command).contains("git does not list it as a worktree"));

    let (_, repo, mut command) = named_worktree();
    if let Command::RegisterPr { branch, .. } = &mut command { *branch = None }
    assert!(named_refusal(&repo, &state, &git_lists, command).contains("the branch of the pull request is needed to check it"));
}

// spec: delivered-prs/other-repository-prs/other-repository-with-specs-not-passed [unit]
#[test]
fn a_pull_request_of_another_repository_with_specs_is_refused_until_its_suites_passed() {
    let (repo, state) = other_repository(base(), true);
    assert_eq!(check(&repo, state), Ok(DeliveryCheck::SuitesNotPassed { pr: "owner/lib#2".into(), suites: vec!["billing/unit".into()], shared_ledger: false }),
        "its suites are asked first");
}

// spec: delivered-prs/other-repository-prs/other-repository-with-specs-passes [unit]
#[test]
fn a_pull_request_of_another_repository_with_specs_is_delivered_once_its_suites_passed() {
    let (repo, state) = other_repository(base(), true);
    let passed = ledger_for(&repo, &sha('a'));
    repo.commits.lock().unwrap().insert(sha('a'), passed);
    assert_eq!(check(&repo, state), Ok(DeliveryCheck::Validated));
}
