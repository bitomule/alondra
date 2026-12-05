use super::*;
use alondra_domain_model::{MergeVerdict, PrChecks, PrMergeable, PrState, PullRequest};
use alondra_engine_ports::github::{Checks, Gh, MergeState, PrMerger, PrObserver, now_secs};
use std::os::unix::fs::PermissionsExt;

const HEAD: &str = "1111111111111111111111111111111111111111";

fn rest_pr(mergeable_state: &str) -> Value {
    json!({
        "id": 9007, "node_id": "PR_7", "html_url": "https://github.com/ana/site/pull/7", "number": 7, "state": "open", "merged": false, "merged_at": null,
        "draft": false, "title": "Add the CSV export", "body": "Exports the report", "additions": 10, "deletions": 2, "changed_files": 3,
        "mergeable": true, "mergeable_state": mergeable_state,
        "head": {"ref": "csv-export", "sha": HEAD}, "base": {"ref": "main", "sha": "2222222222222222222222222222222222222222"},
    })
}

/// A `gh` whose GraphQL limit is spent until `reset` and whose REST API answers for PR 7 of
/// `ana/site`, its checks and its repository.
fn spent_graphql(mergeable_state: &str) -> (crate::test_support::Directory, GhCli, std::path::PathBuf) {
    let fixture = crate::test_support::Directory::new();
    std::fs::create_dir_all(&*fixture).unwrap();
    let (program, log) = (fixture.join("gh"), fixture.join("calls"));
    let reset = now_secs() + 1200;
    let files = [
        ("pr.json", rest_pr(mergeable_state)),
        ("runs.json", json!({"total_count": 1, "check_runs": [{"name": "CI", "status": "completed", "conclusion": "success",
            "started_at": "2027-01-15T08:00:00Z", "completed_at": "2027-01-15T08:05:00Z", "details_url": "https://example.com/ci"}]})),
        ("status.json", json!({"state": "success", "statuses": [{"context": "deploy", "state": "success", "created_at": "2027-01-15T08:01:00Z"}]})),
        ("repo.json", json!({"allow_squash_merge": true, "allow_merge_commit": false, "allow_rebase_merge": true})),
    ];
    for (name, value) in &files {
        std::fs::write(fixture.join(name), value.to_string()).unwrap();
    }
    let ok = "printf 'HTTP/2.0 200 OK\\r\\nX-Ratelimit-Resource: core\\r\\nX-Ratelimit-Remaining: 4000\\r\\n\\r\\n'";
    std::fs::write(&program, format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> {log}\ncase \"$*\" in\n\
        *rateLimit*) printf 'HTTP/2.0 200 OK\\r\\nX-Ratelimit-Remaining: 0\\r\\nX-Ratelimit-Reset: {reset}\\r\\n\\r\\n%s' '{{\"data\":{{\"rateLimit\":{{\"remaining\":0}}}}}}';;\n\
        *check-runs*) {ok}; cat {dir}/runs.json;;\n\
        *commits/*/status*) {ok}; cat {dir}/status.json;;\n\
        *\"repos/ana/site/pulls/7 \"*|*\"repos/ana/site/pulls/7\") {ok}; cat {dir}/pr.json;;\n\
        *\"repos/ana/site\") {ok}; cat {dir}/repo.json;;\n\
        *) echo 'GraphQL: API rate limit already exceeded for user ID 1.' >&2; exit 1;;\nesac\n", log = log.display(), dir = fixture.display())).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    (fixture, GhCli::at(program), log)
}

fn pr() -> PullRequest {
    PullRequest { id: "pr".into(), task_id: "t".into(), host: "github.com".into(), repository: "ana/site".into(),
        number: 7, head: HEAD.into(), base: "main".into(), state: PrState::Open, merged_head: None,
        allowed_methods: vec![MergeMethod::Squash], review: None, aliases: Default::default(), address_read_at: 0, identity: Default::default(),
        tracking: Default::default(), missing: None, relocation_asked_at: None, branch: None }
}

// spec: legacy.github-api-limit/merge-through-rest-when-graphql-is-spent
#[test]
fn githubs_rest_pull_request_reads_as_gh_pr_view_reports_it() {
    let runs = json!({"check_runs": [{"name": "CI", "status": "in_progress", "conclusion": null}]});
    let statuses = json!({"statuses": [{"context": "deploy", "state": "failure", "created_at": "2027-01-15T08:01:00Z"}]});
    let viewed = as_viewed(&rest_pr("blocked"), &runs, &statuses);
    assert_eq!(viewed["state"], "OPEN");
    assert_eq!((viewed["headRefOid"].as_str(), viewed["headRefName"].as_str(), viewed["baseRefName"].as_str()), (Some(HEAD), Some("csv-export"), Some("main")));
    assert_eq!((viewed["mergeable"].as_str(), viewed["mergeStateStatus"].as_str()), (Some("MERGEABLE"), Some("BLOCKED")));
    assert_eq!((viewed["fullDatabaseId"].as_str(), viewed["id"].as_str()), (Some("9007"), Some("PR_7")));
    assert!(viewed["baseRefOid"].is_null(), "REST's base commit is not where the base branch is now");
    assert_eq!(viewed["statusCheckRollup"], json!([
        {"__typename": "CheckRun", "name": "CI", "status": "IN_PROGRESS", "conclusion": "", "startedAt": null, "completedAt": null, "detailsUrl": null, "workflowName": ""},
        {"__typename": "StatusContext", "context": "deploy", "state": "FAILURE", "startedAt": "2027-01-15T08:01:00Z", "createdAt": "2027-01-15T08:01:00Z", "targetUrl": null},
    ]));
    let merged = as_viewed(&json!({"state": "closed", "merged": true, "head": {"sha": HEAD}}), &json!({}), &json!({}));
    assert_eq!(merged["state"], "MERGED");
    let unknown = as_viewed(&json!({"state": "open", "mergeable": null, "mergeable_state": "unknown"}), &json!({}), &json!({}));
    assert_eq!((unknown["mergeable"].as_str(), unknown["mergeStateStatus"].as_str()), (Some("UNKNOWN"), Some("UNKNOWN")));
}

// spec: legacy.github-api-limit/delivery-while-the-limit-is-spent
#[tokio::test]
async fn with_graphql_spent_the_reads_a_merge_and_a_delivery_wait_for_go_through_rest() {
    let (_fixture, gh, log) = spent_graphql("clean");
    let status = gh.status(&pr()).await.unwrap();
    assert_eq!((status.state, status.head.as_str(), status.base.as_str(), status.checks.clone(), status.merge_state), (PrState::Open, HEAD, "main", Checks::Passed, MergeState::Clean));
    assert_eq!(status.identity.map(|identity| identity.key.0), Some("9007".to_owned()));
    assert!(!gh.is_draft(&pr()).await.unwrap());
    assert_eq!(gh.verdict(&pr()).await, Ok(MergeVerdict::mergeable()));
    let facts = gh.observe("github.com", "ana/site", 7).await.unwrap();
    assert_eq!((facts.state, facts.head.as_str(), facts.mergeable, facts.checks), (PrState::Open, HEAD, PrMergeable::Clean, PrChecks::Passed));
    assert_eq!(facts.allowed_methods, vec![MergeMethod::Squash, MergeMethod::Rebase], "the merge methods come from REST too");
    let viewed = gh.read("https://github.com/ana/site/pull/7").await.unwrap();
    assert_eq!(viewed["title"], "Add the CSV export");
    let calls = std::fs::read_to_string(&log).unwrap();
    assert_eq!(calls.lines().filter(|call| call.starts_with("pr ") || call.starts_with("repo ")).count(), 1,
        "after the first GraphQL call told the limit, no other one is run: {calls}");
}

#[tokio::test]
async fn with_both_limits_spent_a_read_tells_the_reset_that_comes_first() {
    let fixture = crate::test_support::Directory::new();
    std::fs::create_dir_all(&*fixture).unwrap();
    let program = fixture.join("gh");
    let (graphql, rest) = (now_secs() + 1800, now_secs() + 600);
    std::fs::write(&program, format!("#!/bin/sh\ncase \"$*\" in\n\
        *rateLimit*) printf 'HTTP/2.0 200 OK\\r\\nX-Ratelimit-Remaining: 0\\r\\nX-Ratelimit-Reset: {graphql}\\r\\n\\r\\n{{}}';;\n\
        *repos/*) printf 'HTTP/2.0 403 Forbidden\\r\\nX-Ratelimit-Remaining: 0\\r\\nX-Ratelimit-Reset: {rest}\\r\\n\\r\\n%s' '{{\"message\":\"API rate limit exceeded\"}}';;\n\
        *) echo 'GraphQL: API rate limit already exceeded for user ID 1.' >&2; exit 1;;\nesac\n")).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let failure = GhCli::at(program).status(&pr()).await.unwrap_err();
    assert!(failure.rate_limited(), "{failure:?}");
    assert_eq!(failure.resets_at(), Some(rest));
}
