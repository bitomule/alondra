// implements: github-reads
use super::*;
use alondra_domain_model::{PrChecks, PrMergeable, PrState};
use alondra_engine_ports::github::{PrFacts, PrObserver};
use std::os::unix::fs::PermissionsExt;

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER: &str = "89abcdef0123456789abcdef0123456789abcdef";

fn directory() -> crate::test_support::Directory {
    let directory = crate::test_support::Directory::new();
    std::fs::create_dir_all(&*directory).unwrap();
    directory
}

#[test]
fn githubs_rate_limit_is_told_apart_from_other_failures() {
    let spent = HttpAnswer { status: 403, headers: [("x-ratelimit-remaining".to_owned(), "0".to_owned())].into(),
        body: br#"{"message":"API rate limit exceeded for user ID 1."}"#.to_vec() };
    assert!(spent.failure().rate_limited());
    let refused = HttpAnswer { status: 403, headers: [("x-ratelimit-remaining".to_owned(), "4999".to_owned())].into(),
        body: br#"{"message":"Resource not accessible by integration"}"#.to_vec() };
    assert!(!refused.failure().rate_limited());
    let graphql = HttpAnswer { status: 200, headers: Default::default(),
        body: br#"{"data":{"node":null},"errors":[{"type":"RATE_LIMITED","message":"API rate limit exceeded for user ID 1."}]}"#.to_vec() };
    assert!(graphql.rate_limited() && spent.rate_limited() && secondary_limit().rate_limited() && !refused.rate_limited());
    let found = HttpAnswer { status: 200, headers: Default::default(), body: br#"{"data":{"repository":{"pullRequest":{"id":"PR_1"}}}}"#.to_vec() };
    assert!(!found.rate_limited());
}

fn secondary_limit() -> HttpAnswer {
    HttpAnswer { status: 429, headers: [("retry-after".to_owned(), "60".to_owned())].into(), body: br#"{"message":"You have exceeded a secondary rate limit."}"#.to_vec() }
}

#[tokio::test]
async fn a_branch_gh_does_not_name_within_the_limit_is_left_out() {
    let fixture = directory();
    let program = fixture.join("gh");
    crate::write_program(&program, "#!/bin/sh\nprintf '%s' '{\"url\":\"https://github.com/owner/site/pull/6\",\"state\":\"OPEN\"}'\n").unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let gh = GhCli::at(program);
    assert_eq!(gh.branch_pr_within(&fixture, Duration::from_secs(600)).await, Some(("github.com".into(), "owner/site".into(), 6)));
    assert_eq!(stopped_gh(&fixture).branch_pr_within(&fixture, Duration::ZERO).await, None);
}

/// A Mac so loaded that starting `gh` outlasts the limit a call asked for: a `gh` without limits
/// still answers, where the default one gives the call up.
#[tokio::test]
async fn a_gh_without_limits_answers_however_long_the_limit_a_call_asked_for_is_overrun() {
    let fixture = directory();
    let program = fixture.join("gh");
    crate::write_program(&program, "#!/bin/sh\nprintf '%s' '{\"url\":\"https://github.com/owner/site/pull/6\",\"state\":\"OPEN\"}'\n").unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    assert_eq!(stopped_gh(&fixture).branch_pr_within(&fixture, Duration::ZERO).await, None, "the default gh gives up at the limit");
    let unbounded = GhCli::at(program).without_limits();
    assert_eq!(unbounded.branch_pr_within(&fixture, Duration::ZERO).await, Some(("github.com".into(), "owner/site".into(), 6)));
}

/// A `gh` that never answers: it stops itself, so it can never finish before a limit is looked at.
fn stopped_gh(directory: &std::path::Path) -> GhCli {
    let program = directory.join("stopped-gh");
    crate::write_program(&program, "#!/bin/sh\nkill -STOP $$\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    GhCli::at(program)
}

fn scripted_gh(directory: &std::path::Path, script: &str) -> GhCli {
    let program = directory.join("gh");
    crate::write_program(&program, format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> {}\n{script}", directory.join("calls").display())).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    GhCli::at(program)
}

fn answering(directory: &std::path::Path, name: &str, body: serde_json::Value) -> String {
    let path = directory.join(name);
    std::fs::write(&path, format!("HTTP/2.0 200 OK\r\n\r\n{body}")).unwrap();
    format!("cat {}", path.display())
}

#[tokio::test]
async fn gh_reports_the_repository_merge_methods_with_the_pull_request() {
    let fixture = directory();
    let known = answering(&fixture, "known", serde_json::json!({"data": {"repository": {"mergeCommitAllowed": true, "squashMergeAllowed": false, "rebaseMergeAllowed": true,
        "p7": {"state": "OPEN", "headRefOid": HEAD, "baseRefName": "main"}}}}));
    let gh = scripted_gh(&fixture, &format!("{known}\n"));
    let facts = gh.observe("github.com", "owner/repo", 7).await.unwrap();
    assert_eq!(facts.allowed_methods, vec![MergeMethod::Merge, MergeMethod::Rebase]);
}

#[tokio::test]
async fn gh_output_is_parsed_from_a_fake_binary_and_failures_are_reported() {
    let fixture = directory();
    let answer = answering(&fixture, "answer", serde_json::json!({"data": {"repository": {
        "p7": {"state": "MERGED", "headRefOid": HEAD, "baseRefName": "main", "mergeCommit": {"oid": OTHER}},
        "p8": {"state": "OPEN", "headRefOid": "short", "baseRefName": "main"}}}}));
    let gh = scripted_gh(&fixture, &format!("case \"$*\" in *\"p9:\"*) echo 'gh: connection refused' >&2; exit 1;; *) {answer};; esac\n"));
    let read = gh.observe_many("github.com", "owner/repo", &[7, 8]).await.unwrap();
    let [(7, Ok(merged)), (8, Err(short))] = &read[..] else { panic!("{read:?}") };
    assert_eq!(*merged, PrFacts { head: HEAD.into(), base: "main".into(), base_head: None, state: PrState::Merged, merged_head: Some(HEAD.into()), allowed_methods: vec![],
        mergeable: PrMergeable::Computing, checks: PrChecks::None, checks_run: alondra_domain_model::ChecksRead::Unreported, identity: None });
    assert_eq!(short.to_string(), "gh reported no PR head");
    assert!(gh.observe("github.com", "owner/repo", 9).await.unwrap_err().to_string().contains("connection refused"));
    let calls = std::fs::read_to_string(fixture.join("calls")).unwrap();
    assert!(calls.contains("api --include graphql --hostname github.com -f query=") && calls.contains("-f owner=owner -f name=repo"), "{calls}");
}

#[tokio::test]
async fn a_registration_with_the_bare_host_github_is_polled_at_github_com() {
    let fixture = directory();
    let answer = answering(&fixture, "answer", serde_json::json!({"data": {"repository": {"p7": {"state": "OPEN", "headRefOid": HEAD, "baseRefName": "main"}}}}));
    scripted_gh(&fixture, &format!("{answer}\n")).observe("github", "owner/repo", 7).await.unwrap();
    let calls = std::fs::read_to_string(fixture.join("calls")).unwrap();
    assert!(calls.contains("graphql --hostname github.com "), "{calls}");
}

#[tokio::test]
async fn gh_closes_a_pr_with_its_comment() {
    let fixture = directory();
    let program = fixture.join("gh");
    let log = fixture.join("calls");
    crate::write_program(&program, format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> {}\ncase \"$*\" in *pull/7*) exit 0;; *) echo 'no pull requests found' >&2; exit 1;; esac\n", log.display())).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let gh = GhCli::at(program);
    let key = ProviderPrKey("7007".into());
    gh.close("github.com", "owner/repo", 7, &key, "Cancelled in Alondra: Task").await.unwrap();
    assert!(gh.close("github.com", "owner/repo", 9, &key, "Cancelled in Alondra: Task").await.unwrap_err().to_string().contains("no pull requests found"));
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(calls.contains("pr close https://github.com/owner/repo/pull/7 --comment Cancelled in Alondra: Task"), "{calls}");
}

/// T16: GitHub's `node(id:)` names the same pull request the observer's read named, or says for
/// certain it is gone.
#[test]
fn a_node_finds_the_pull_request_again() {
    let read = ReadIdentity {
        key: ProviderPrKey("15890129".into()), locator: ProviderLocator("PR_kwDOAOXXVc4A8nbR".into()),
        repository: "lumo-org/lumo".into(), head_ref: "csv-export".into(),
    };
    let located_at = |body: serde_json::Value| located(&HttpAnswer { status: 200, headers: Default::default(), body: body.to_string().into_bytes() });
    let node = serde_json::json!({"data": {"node": {"fullDatabaseId": "15890129", "id": "PR_kwDOAOXXVc4A8nbR",
        "url": "https://github.com/Lumo-Org/Lumo/pull/42", "headRefName": "csv-export"}}});
    assert_eq!(located_at(node).unwrap(), read);
    let gone = located_at(serde_json::json!({"data": {"node": null}, "errors": [{"type": "NOT_FOUND", "message": "Could not resolve to a node with the global id of 'PR_x'"}]}));
    assert!(gone.unwrap_err().not_found(), "a node GitHub no longer has is gone for certain");
    let limited = located(&HttpAnswer { status: 403, headers: [("x-ratelimit-remaining".to_owned(), "0".to_owned())].into(), body: b"{}".to_vec() });
    assert!(!limited.unwrap_err().not_found(), "a rate limit says nothing about the pull request");
}

fn graphql(status: u16, body: serde_json::Value) -> HttpAnswer {
    HttpAnswer { status, headers: Default::default(), body: body.to_string().into_bytes() }
}

/// GitHub's typed `NOT_FOUND` is the only answer that says for certain a pull request is not
/// there; a limit, an outage or an answer that found it say nothing about it.
#[test]
fn only_a_typed_not_found_is_a_definitive_not_found() {
    let gone = graphql(200, serde_json::json!({"data": {"repository": null}, "errors": [{"type": "NOT_FOUND", "message": "Could not resolve to a Repository with the name 'ana/lumo'."}]}));
    assert_eq!(missing(&gone).as_deref(), Some("Could not resolve to a Repository with the name 'ana/lumo'."));
    let answers = [
        graphql(200, serde_json::json!({"data": {"repository": {"pullRequest": {"id": "PR_x"}}}})),
        graphql(200, serde_json::json!({"data": null, "errors": [{"type": "RATE_LIMITED", "message": "API rate limit exceeded"}]})),
        graphql(502, serde_json::json!({"errors": [{"type": "NOT_FOUND"}]})),
        graphql(200, serde_json::json!({})),
    ];
    for answer in answers {
        assert_eq!(missing(&answer), None, "{}", String::from_utf8_lossy(&answer.body));
    }
}

#[tokio::test]
async fn a_graphql_read_of_a_pr_passes_the_host_query_and_variables_and_reports_a_failed_gh() {
    use alondra_engine_ports::github::Gh;
    let fixture = directory();
    let program = fixture.join("gh");
    let log = fixture.join("calls");
    crate::write_program(&program, format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> {}\ncase \"$*\" in *number=9*) echo boom >&2; exit 1;; *) printf '%s' '{{\"data\":{{}}}}';; esac\n", log.display())).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let gh = GhCli::at(program);
    let answer = gh.pr_graphql("github.com", "owner", "repo", 7, "query{x}").await.unwrap();
    assert_eq!(answer, br#"{"data":{}}"#);
    let calls = std::fs::read_to_string(&log).unwrap();
    assert_eq!(calls.trim(), "api graphql --hostname github.com -f query=query{x} -f owner=owner -f name=repo -F number=7");
    assert!(matches!(gh.pr_graphql("github.com", "owner", "repo", 9, "query{x}").await, Err(GhFailure::Exit(Some(1), message)) if message == "boom"));
}
