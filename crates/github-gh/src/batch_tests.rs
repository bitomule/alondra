use super::*;
use alondra_domain_model::{MergeMethod, PrChecks, PrState};
use alondra_engine_ports::github::{PrObserver, pr_facts};
use std::os::unix::fs::PermissionsExt;

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

fn graphql(body: serde_json::Value) -> HttpAnswer {
    HttpAnswer { status: 200, headers: Default::default(), body: body.to_string().into_bytes() }
}

fn open_pr(number: u64) -> serde_json::Value {
    serde_json::json!({"state": "OPEN", "headRefOid": HEAD, "baseRefName": "main", "fullDatabaseId": format!("{number}00"), "id": format!("PR_{number}"),
        "url": format!("https://github.com/owner/site/pull/{number}"), "headRefName": format!("branch-{number}"),
        "commits": {"nodes": [{"commit": {"statusCheckRollup": {"contexts": {"nodes": [
            {"__typename": "CheckRun", "name": "build", "status": "COMPLETED", "conclusion": "SUCCESS"}]}}}}]}})
}

#[test]
fn one_query_asks_for_every_pull_request_with_what_says_which_one_it_is_and_the_merge_settings() {
    let query = query(&[7, 8]);
    for asked in ["p7:pullRequest(number:7)", "p8:pullRequest(number:8)", "mergeCommitAllowed", "squashMergeAllowed", "rebaseMergeAllowed",
        "fullDatabaseId", " id ", " url ", "headRefName", "baseRefOid", "baseRef{target{oid}}", "statusCheckRollup"] {
        assert!(query.contains(asked), "{asked} in {query}");
    }
}

// spec: github-reads/budget/missing-pr-in-a-batch
#[test]
fn a_pull_request_github_no_longer_has_does_not_stop_the_others_of_its_repository() {
    let answer = graphql(serde_json::json!({
        "data": {"repository": {"mergeCommitAllowed": true, "squashMergeAllowed": true, "rebaseMergeAllowed": false, "p7": open_pr(7), "p8": open_pr(8), "p9": null}},
        "errors": [{"type": "NOT_FOUND", "path": ["repository", "p9"], "message": "Could not resolve to a PullRequest with the number of 9."}]}));
    let batch = read(&answer, &[7, 8, 9]).unwrap();
    let [(7, Ok(seven)), (8, Ok(eight)), (9, Err(nine))] = &batch.prs[..] else { panic!("7 and 8 read, 9 missing") };
    for (pr, number) in [(seven, 7), (eight, 8)] {
        let facts = pr_facts(pr).unwrap();
        assert_eq!((facts.state, facts.head.as_str(), facts.checks), (PrState::Open, HEAD, PrChecks::Passed));
        assert_eq!(facts.identity.unwrap().head_ref, format!("branch-{number}"));
    }
    assert!(nine.not_found(), "GitHub's NOT_FOUND for the alias says pull request 9 is gone");
}

#[test]
fn a_repository_github_has_nothing_for_makes_each_of_its_pull_requests_missing_and_anything_else_unreadable() {
    let gone = graphql(serde_json::json!({"data": {"repository": null},
        "errors": [{"type": "NOT_FOUND", "path": ["repository"], "message": "Could not resolve to a Repository with the name 'owner/site'."}]}));
    let batch = read(&gone, &[7, 8]).unwrap();
    assert!(batch.prs.iter().all(|(_, pr)| pr.as_ref().is_err_and(GhFailure::not_found)));
    let outage = graphql(serde_json::json!({"data": {"repository": null}, "errors": [{"message": "Something went wrong"}]}));
    assert!(matches!(read(&outage, &[7]), Err(GhFailure::Unreadable(message)) if message == "Something went wrong"));
    let no_answer = graphql(serde_json::json!({"data": {"repository": {"squashMergeAllowed": true}}}));
    assert!(matches!(&read(&no_answer, &[7]).unwrap().prs[..], [(7, Err(failure))] if !failure.not_found()), "a pull request GitHub left out is not gone for certain");
}

// spec: github-reads/budget/one-call-per-repository
// spec: github-reads/budget/an-hour-of-following
#[tokio::test]
async fn the_pull_requests_of_one_repository_cost_one_call_with_its_merge_methods_and_their_details_one_more() {
    let directory = crate::test_support::Directory::new();
    std::fs::create_dir_all(&*directory).unwrap();
    let repository = |name: &str, numbers: &[u64]| {
        let mut prs: serde_json::Map<String, serde_json::Value> = numbers.iter().map(|number| (format!("p{number}"), open_pr(*number))).collect();
        prs.insert("mergeCommitAllowed".into(), (name == "app").into());
        prs.insert("squashMergeAllowed".into(), true.into());
        prs.insert("rebaseMergeAllowed".into(), false.into());
        format!("HTTP/2.0 200 OK\r\n\r\n{}", serde_json::json!({"data": {"repository": prs}}))
    };
    let site: Vec<u64> = (1..=25).collect();
    let app = [31, 32, 33];
    std::fs::write(directory.join("site"), repository("site", &site)).unwrap();
    std::fs::write(directory.join("app"), repository("app", &app)).unwrap();
    let program = directory.join("gh");
    crate::write_program(&program, format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> {log}\ncase \"$*\" in *name=site*) cat {site};; *) cat {app};; esac\n",
        log = directory.join("calls").display(), site = directory.join("site").display(), app = directory.join("app").display())).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let gh = crate::GhCli::at(program).without_limits();
    let read_site = gh.observe_many("github.com", "owner/site", &site).await.unwrap();
    let read_app = gh.observe_many("github.com", "owner/app", &app).await.unwrap();
    assert_eq!(read_site.len() + read_app.len(), 28);
    assert!(read_site.iter().all(|(_, facts)| facts.as_ref().unwrap().allowed_methods == [MergeMethod::Squash]));
    assert!(read_app.iter().all(|(_, facts)| facts.as_ref().unwrap().allowed_methods == [MergeMethod::Squash, MergeMethod::Merge]));
    let details = alondra_engine_ports::github::Gh::view_many(&gh, "github.com", "owner/site", &site).await;
    assert_eq!(details.iter().filter(|(_, view)| view.as_ref().is_some_and(|view| view["headRefName"].is_string())).count(), 25);
    let calls = std::fs::read_to_string(directory.join("calls")).unwrap();
    assert_eq!(calls.lines().count(), 3, "the details of 25 pull requests are one more call: {calls}");
    assert!(calls.lines().all(|call| call.starts_with("api --include graphql --hostname github.com -f query=")), "{calls}");
}
