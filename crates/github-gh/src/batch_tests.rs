use super::*;
use alondra_domain_model::{MergeMethod, MergeVerdict, PrState, PullRequest};
use alondra_engine_ports::github::{Gh, PrMerger, PrObserver, Reuse};
use serde_json::json;
use std::os::unix::fs::PermissionsExt;

fn head(number: u64) -> String {
    format!("{number:040x}")
}

/// GraphQL's answer for pull requests `numbers` of a repository, each open, clean and green.
fn repository(numbers: impl Iterator<Item = u64>, repository: &str) -> Value {
    let prs: Map<String, Value> = numbers.map(|number| (format!("p{number}"), json!({
        "state": "OPEN", "headRefOid": head(number), "headRefName": format!("branch-{number}"), "baseRefName": "main", "baseRefOid": head(999),
        "mergeable": "MERGEABLE", "mergeStateStatus": "CLEAN", "reviewDecision": null, "isDraft": false,
        "fullDatabaseId": format!("{}", 9000 + number), "id": format!("PR_{number}"), "url": format!("https://github.com/{repository}/pull/{number}"),
        "title": format!("Change {number}"), "body": "", "additions": 1, "deletions": 0, "changedFiles": 1,
        "commits": {"nodes": [{"commit": {"statusCheckRollup": {"contexts": {"nodes": [
            {"__typename": "CheckRun", "name": "CI", "status": "COMPLETED", "conclusion": "SUCCESS", "startedAt": "2027-01-15T08:00:00Z",
                "completedAt": "2027-01-15T08:05:00Z", "detailsUrl": "https://example.com/ci", "checkSuite": {"workflowRun": {"workflow": {"name": "Checks"}}}},
            {"__typename": "StatusContext", "context": "deploy", "state": "SUCCESS", "targetUrl": "https://example.com/deploy", "createdAt": "2027-01-15T08:01:00Z"},
        ]}}}}]},
    }))).collect();
    json!({"data": {"repository": prs}})
}

/// A `gh` that logs each call and answers one query for each repository and its merge methods.
fn scripted() -> (crate::test_support::Directory, GhCli, std::path::PathBuf) {
    let fixture = crate::test_support::Directory::new();
    std::fs::create_dir_all(&*fixture).unwrap();
    let (program, log) = (fixture.join("gh"), fixture.join("calls"));
    let (site, docs) = (fixture.join("site.json"), fixture.join("docs.json"));
    std::fs::write(&site, repository(1..=12, "ana/site").to_string()).unwrap();
    std::fs::write(&docs, repository(1..=3, "ana/docs").to_string()).unwrap();
    std::fs::write(&program, format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> {log}\ncase \"$*\" in\n\
        *graphql*name=site*) printf 'HTTP/2.0 200 OK\\r\\nX-Ratelimit-Remaining: 4000\\r\\n\\r\\n'; cat {site};;\n\
        *graphql*name=docs*) printf 'HTTP/2.0 200 OK\\r\\nX-Ratelimit-Remaining: 4000\\r\\n\\r\\n'; cat {docs};;\n\
        *\"repo view\"*) printf '%s' '{{\"mergeCommitAllowed\":false,\"squashMergeAllowed\":true,\"rebaseMergeAllowed\":false}}';;\n\
        *) echo 'unexpected call' >&2; exit 1;;\nesac\n", log = log.display(), site = site.display(), docs = docs.display())).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    (fixture, GhCli::at(program).without_limits(), log)
}

fn calls(log: &std::path::Path) -> (usize, usize) {
    let calls = std::fs::read_to_string(log).unwrap_or_default();
    (calls.lines().filter(|call| call.contains("graphql")).count(), calls.lines().filter(|call| call.starts_with("repo view")).count())
}

fn delivered(repository: &str, number: u64) -> PullRequest {
    PullRequest { id: alondra_domain_model::PrId(format!("{repository}#{number}")), task_id: "t".into(), host: "github.com".into(), repository: repository.into(),
        number, head: head(number), base: "main".into(), state: PrState::Open, merged_head: None,
        allowed_methods: vec![MergeMethod::Squash], review: None, aliases: Default::default(), address_read_at: 0, identity: Default::default(),
        tracking: Default::default(), missing: None, relocation_asked_at: None, branch: None }
}

// spec: legacy.github-api-limit/one-query-per-repository
#[tokio::test(start_paused = true)]
async fn a_round_reads_each_repository_with_one_query_that_the_other_rounds_share() {
    let (_fixture, gh, log) = scripted();
    let site: Vec<u64> = (1..=12).collect();
    let docs: Vec<u64> = (1..=3).collect();
    let watched = [gh.observe_many("github.com", "ana/site", &site, Reuse::Recent).await, gh.observe_many("github.com", "ana/docs", &docs, Reuse::Recent).await];
    let details = [gh.view_many("github.com", "ana/site", &site).await, gh.view_many("github.com", "ana/docs", &docs).await];
    let verdicts = gh.verdicts(&[delivered("ana/site", 4), delivered("ana/docs", 2)]).await;
    assert_eq!(calls(&log), (2, 2), "one query and one read of the merge methods per repository");
    assert_eq!(watched[0].len() + watched[1].len(), 15);
    for (number, _, facts) in watched.iter().flatten() {
        let facts = facts.as_ref().unwrap();
        assert_eq!((facts.state, facts.head.clone(), facts.allowed_methods.clone()), (PrState::Open, head(*number), vec![MergeMethod::Squash]));
        assert_eq!(facts.checks, alondra_domain_model::PrChecks::Passed);
    }
    let (number, _, view) = &details[0][3];
    let view = view.as_ref().unwrap();
    assert_eq!((*number, view["title"].as_str(), view["statusCheckRollup"][0]["workflowName"].as_str()), (4, Some("Change 4"), Some("Checks")));
    assert_eq!(view["statusCheckRollup"][1]["startedAt"].as_str(), Some("2027-01-15T08:01:00Z"));
    assert_eq!(verdicts, vec![Ok(MergeVerdict::mergeable()), Ok(MergeVerdict::mergeable())]);

    alondra_core::clock::advance(Duration::from_secs(60)).await;
    gh.observe_many("github.com", "ana/site", &site, Reuse::Recent).await;
    gh.observe_many("github.com", "ana/docs", &docs, Reuse::Recent).await;
    assert_eq!(calls(&log), (4, 2), "a round a minute later reads again, and keeps the merge methods");

    alondra_core::clock::advance(Duration::from_secs(29 * 60)).await;
    gh.observe_many("github.com", "ana/site", &site, Reuse::Recent).await;
    assert_eq!(calls(&log), (5, 2), "within the hour the merge methods are kept");

    alondra_core::clock::advance(Duration::from_secs(31 * 60)).await;
    gh.observe_many("github.com", "ana/site", &site, Reuse::Recent).await;
    assert_eq!(calls(&log), (6, 3), "after an hour the merge methods are read again");
}

fn graphql_queries(log: &std::path::Path) -> usize {
    calls(log).0
}

// spec: legacy.github-api-limit/one-query-per-repository
/// Whichever round reads first, the details or the verdicts, it reads each repository with one
/// query, and the rounds after it in the same 30 seconds read nothing more.
#[tokio::test(start_paused = true)]
async fn the_details_or_the_verdicts_reading_first_read_each_repository_with_one_query() {
    let site: Vec<u64> = (1..=12).collect();
    let docs: Vec<u64> = (1..=3).collect();
    let delivered_all: Vec<PullRequest> = site.iter().map(|number| delivered("ana/site", *number))
        .chain(docs.iter().map(|number| delivered("ana/docs", *number))).collect();

    let (_fixture, gh, log) = scripted();
    let details = [gh.view_many("github.com", "ana/site", &site).await, gh.view_many("github.com", "ana/docs", &docs).await];
    assert_eq!(details[0].len() + details[1].len(), 15);
    assert!(details.iter().flatten().all(|(_, _, view)| view.is_ok()));
    assert_eq!(graphql_queries(&log), 2, "the details read each repository with one query");
    gh.verdicts(&delivered_all).await;
    gh.observe_many("github.com", "ana/site", &site, Reuse::Recent).await;
    gh.observe_many("github.com", "ana/docs", &docs, Reuse::Recent).await;
    assert_eq!(graphql_queries(&log), 2, "the verdicts and the watcher share the details' read");

    let (_fixture, gh, log) = scripted();
    let verdicts = gh.verdicts(&delivered_all).await;
    assert_eq!(verdicts.len(), 15);
    assert!(verdicts.iter().all(|verdict| *verdict == Ok(MergeVerdict::mergeable())), "{verdicts:?}");
    assert_eq!(graphql_queries(&log), 2, "the verdicts read each repository with one query");
    gh.view_many("github.com", "ana/site", &site).await;
    gh.view_many("github.com", "ana/docs", &docs).await;
    assert_eq!(graphql_queries(&log), 2, "the details share the verdicts' read");
}

// spec: legacy.github-api-limit/one-query-per-repository
/// A verdict is never told from a shared read at another head than the pull request's: that one
/// is read again, and the others are not.
#[tokio::test(start_paused = true)]
async fn a_verdict_reads_again_a_shared_read_at_another_head() {
    let (_fixture, gh, log) = scripted();
    let docs: Vec<u64> = (1..=3).collect();
    gh.observe_many("github.com", "ana/docs", &docs, Reuse::Recent).await;
    assert_eq!(graphql_queries(&log), 1);
    let mut moved = delivered("ana/docs", 2);
    moved.head = "f".repeat(40);
    let verdicts = gh.verdicts(&[delivered("ana/docs", 1), moved]).await;
    assert_eq!(graphql_queries(&log), 2, "the PR at another head is read again");
    assert_eq!(verdicts[0], Ok(MergeVerdict::mergeable()));
    assert_eq!(verdicts[1], Ok(MergeVerdict::Unknown), "GitHub still has the old head: nothing to tell for the new one");
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(calls.lines().last().is_some_and(|call| call.contains("p2:pullRequest(number:2)") && !call.contains("p1:")), "{calls}");
}

/// A read another round made moments ago answers with the time it started, and a read that may
/// not reuse one goes to GitHub again.
#[tokio::test(start_paused = true)]
async fn a_shared_read_answers_when_it_started_and_a_fresh_one_reads_github_again() {
    let (_fixture, gh, log) = scripted();
    let docs: Vec<u64> = (1..=3).collect();
    let first = gh.observe_many("github.com", "ana/docs", &docs, Reuse::Recent).await;
    alondra_core::clock::advance(Duration::from_secs(10)).await;
    let shared = gh.observe_many("github.com", "ana/docs", &docs, Reuse::Recent).await;
    assert_eq!(graphql_queries(&log), 1);
    let started = |read: &[(u64, alondra_domain_model::Millis, Result<alondra_engine_ports::github::PrFacts, GhFailure>)]|
        read.iter().map(|(_, started, _)| *started).collect::<Vec<_>>();
    assert_eq!(started(&shared), started(&first), "a shared read started when the first round read it");
    let fresh = gh.observe_many("github.com", "ana/docs", &docs, Reuse::Never).await;
    assert_eq!(graphql_queries(&log), 2, "a fresh read is one more query");
    assert!(fresh.iter().all(|(_, _, facts)| facts.is_ok()));
    assert!(started(&fresh).iter().zip(started(&first)).all(|(fresh, first)| *fresh >= first));
}

#[test]
fn the_query_asks_for_each_pull_request_under_its_own_alias() {
    let query = query(&[7, 42]);
    assert!(query.starts_with("query($owner:String!,$name:String!){repository(owner:$owner,name:$name){p7:pullRequest(number:7){"), "{query}");
    assert!(query.contains("p42:pullRequest(number:42){") && query.contains("statusCheckRollup{contexts(first:100)"), "{query}");
}

// spec: legacy.github-api-limit/spent-answer-is-a-limit
#[test]
fn a_pull_request_github_does_not_have_is_gone_and_a_spent_limit_fails_them_all() {
    let body = json!({"data": {"repository": {"p7": repository(7..=7, "ana/site")["data"]["repository"]["p7"].clone(), "p8": null}},
        "errors": [{"type": "NOT_FOUND", "path": ["repository", "p8"], "message": "Could not resolve to a PullRequest with the number of 8."}]});
    let answer = HttpAnswer { status: 200, headers: Default::default(), body: body.to_string().into_bytes() };
    let read = answered(&answer, &[7, 8]);
    assert_eq!(read[0].1.as_ref().unwrap()["headRefOid"].as_str(), Some(head(7).as_str()));
    assert!(read[1].1.as_ref().unwrap_err().not_found(), "{:?}", read[1]);

    let gone = HttpAnswer { status: 200, headers: Default::default(), body: json!({"data": {"repository": null},
        "errors": [{"type": "NOT_FOUND", "path": ["repository"], "message": "Could not resolve to a Repository with the name 'ana/site'."}]}).to_string().into_bytes() };
    assert!(answered(&gone, &[7, 8]).iter().all(|(_, read)| read.as_ref().is_err_and(GhFailure::not_found)));

    let spent = HttpAnswer { status: 200, headers: [("x-ratelimit-remaining".to_owned(), "0".to_owned()), ("x-ratelimit-reset".to_owned(), "1800000000".to_owned())].into(),
        body: br#"{"errors":[{"type":"RATE_LIMIT","message":"API rate limit already exceeded for user ID 1."}]}"#.to_vec() };
    assert!(answered(&spent, &[7, 8]).iter().all(|(_, read)| read.as_ref().is_err_and(|failure| failure.resets_at() == Some(1_800_000_000))));
}
