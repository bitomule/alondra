use super::*;

// spec: approved-specs/approved-reference-sections/pull-request-merged-main-cleanly [unit]
#[test]
fn a_pull_request_that_merged_main_cleanly_holds_the_approved_boundary_as_approved() {
    let changes = read_merged(|repo, moved| repo.tree(moved).with(BOUNDARY_PATH, &boundary(Some(APPROVED_OWNS), Some(MAIN_TESTS))));
    assert_eq!(changes, [], "main's line with the approved one over it is what the approval allows");
}

// spec: approved-specs/approved-reference-sections/pull-request-edited-after-merge [unit]
// spec: approved-specs/approved-reference-sections/unapproved-change-by-the-task [unit]
#[test]
fn a_pull_request_that_edits_the_approved_boundary_after_merging_main_or_another_spec_is_read_with_them_changed() {
    let edited = "owns = [\"crates/billing/**\", \"crates/refunds/**\", \"crates/credits/**\"]\n";
    let changes = read_merged(|repo, moved| repo.tree(moved).with(BOUNDARY_PATH, &boundary(Some(edited), Some(MAIN_TESTS)))
        .with("specs/billing/partial.feature", &FEATURE.replace("10 EUR are refunded", "12 EUR are refunded")));
    let found: Vec<(&str, bool)> = changes.iter().map(|change| (change.path.as_str(), change.approved)).collect();
    assert_eq!(found, [(BOUNDARY_PATH, true), ("specs/billing/partial.feature", false)]);
}

// spec: approved-specs/approved-specs-across-prs/only-one-needs-the-file [unit]
#[test]
fn an_approved_file_is_asked_only_of_the_pull_request_that_carries_it() {
    let approved = boundary(Some(APPROVED_OWNS), None);
    assert_eq!(two_pull_requests(Some(&approved), None), None);
    assert_eq!(two_pull_requests(None, Some(&approved)), None, "whichever carries it");
}

// spec: approved-specs/approved-specs-across-prs/no-pull-request-carries-it [unit]
#[test]
fn an_approved_file_no_pull_request_carries_is_refused_while_it_still_applies() {
    let (code, message) = two_pull_requests(None, None).expect("refused");
    assert_eq!(code, "specs_differ");
    assert!(message.contains("no pull request of this task carries") && message.contains(BOUNDARY_PATH), "{message}");
}

// spec: approved-specs/approved-specs-across-prs/refusal-names-the-pull-request [unit]
#[test]
fn the_refusal_names_the_pull_request_whose_file_nobody_approved() {
    let approved = boundary(Some(APPROVED_OWNS), None);
    let unapproved = boundary(Some("owns = [\"crates/billing/**\", \"crates/credits/**\"]\n"), None);
    let (code, message) = two_pull_requests(Some(&approved), Some(&unapproved)).expect("refused");
    assert_eq!(code, "specs_differ");
    assert!(message.contains(&format!("{BOUNDARY_PATH} in pull request ana/app#6")), "{message}");
    assert!(!message.contains("ana/app#5"), "{message}");
    let (_, message) = two_pull_requests(Some(&unapproved), Some(&approved)).expect("refused in the worktree too");
    assert!(message.contains("crates/credits") && message.contains("in pull request ana/app#5") && !message.contains("ana/app#6"), "{message}");
}

// spec: approved-specs/approved-specs-across-prs/merged-then-changed-on-main [unit]
#[test]
fn an_approved_file_a_pull_request_of_the_task_merged_is_not_asked_again_once_main_changed_it() {
    let (repo, state, main) = merged_then_changed_on_main();
    let head = repo.commit('6', repo.tree(&main).with(CODE, "pub fn other() {}\n"));
    let state = with_pr(state, "ana/app", 6, &head);
    assert_eq!(refused_for_its_specs(&repo, state, (&head, &main), &[(6, &main)]), None);
}

// spec: approved-specs/approved-specs-across-prs/merged-then-changed-on-main [unit]
#[test]
fn an_approved_file_merged_and_then_reverted_on_main_is_not_asked_again() {
    let (repo, state, main) = merged_then_reverted_on_main();
    let head = repo.commit('6', repo.tree(&main).with(CODE, "pub fn other() {}\n"));
    let state = with_pr(state, "ana/app", 6, &head);
    assert_eq!(refused_for_its_specs(&repo, state, (&head, &main), &[(6, &main)]), None);
}

// spec: approved-specs/approved-specs-across-prs/result-without-pull-request [unit]
#[test]
fn a_text_result_after_the_merge_owes_no_approved_file() {
    let (repo, state, main) = merged_then_changed_on_main();
    assert_eq!(refused_for_its_specs(&repo, state, (&main, &main), &[]), None);
    let (repo, mut state, main) = merged_then_reverted_on_main();
    state.pull_requests.get_mut(&numbered(5)).unwrap().merged_head = Some(sha('9'));
    assert_eq!(refused_for_its_specs(&repo, state, (&main, &main), &[]), None, "nor when the merged commit can no longer be read");
}

// spec: approved-specs/approved-specs-across-prs/approval-without-object [unit]
#[test]
fn an_approval_whose_lines_main_removed_is_not_asked() {
    let listed = "[runner.speed]\ntimeout = \"30min\"\ntargets = [\n  \"//a:a\",\n]\n";
    let approved = "[runner.speed]\ntimeout = \"30min\"\ntargets = [\n  \"//a:a\",\n  \"//b:b\",\n]\n";
    const PAGE: &str = "specs/billing/runners.feature";
    let repo = Repo::new(base().with(PAGE, listed));
    let main = repo.commit('5', repo.tree(&sha('0')).with(PAGE, "[runner.speed]\ntimeout = \"30min\"\n"));
    let head = repo.commit('6', repo.tree(&main).with(CODE, "pub fn other() {}\n"));
    let state = with_pr(approving(&[(PAGE, listed, approved)]), "ana/app", 6, &head);
    assert_eq!(refused_for_its_specs(&repo, state, (&head, &main), &[(6, &main)]), None);
}

// spec: approved-specs/changes-from-the-base/base-files-do-not-count [unit]
#[test]
fn a_file_brought_in_from_the_base_does_not_count_as_changed_after_validation() {
    let repo = Repo::new(base());
    let (handed_over, moved) = base_moved_on(&repo);
    let merged = repo.commit('6', repo.tree(&handed_over).with(CATALOG, "pub fn list() {}\n"));
    assert_eq!(changed_after_validation(&repo, &handed_over, &merged, &moved), Vec::<String>::new());
}

// spec: approved-specs/changes-from-the-base/own-changes-still-count [unit]
#[test]
fn a_base_file_the_task_then_changes_still_counts_as_changed_after_validation() {
    let repo = Repo::new(base());
    let (handed_over, moved) = base_moved_on(&repo);
    let merged = repo.commit('6', repo.tree(&handed_over).with(CATALOG, "pub fn list() { sorted() }\n"));
    assert_eq!(changed_after_validation(&repo, &handed_over, &merged, &moved), [CATALOG]);
}

// spec: approved-specs/changes-from-the-base/reverting-to-the-base-still-counts [unit]
#[test]
fn a_task_file_set_back_to_the_bases_text_still_counts_as_changed_after_validation() {
    let repo = Repo::new(base());
    let (handed_over, moved) = base_moved_on(&repo);
    let merged = repo.commit('6', repo.tree(&moved));
    assert_eq!(changed_after_validation(&repo, &handed_over, &merged, &moved), ["crates/billing/src/lib.rs"]);
}
