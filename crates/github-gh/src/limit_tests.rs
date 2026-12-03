use super::*;
use crate::cli::GhCli;
use alondra_engine_ports::github::PrObserver;
use std::os::unix::fs::PermissionsExt;

fn answer(status: u16, headers: &[(&str, &str)], body: &str) -> HttpAnswer {
    HttpAnswer { status, headers: headers.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect(), body: body.as_bytes().to_vec() }
}

const SPENT: &str = r#"{"errors":[{"type":"RATE_LIMIT","code":"graphql_rate_limit","message":"API rate limit already exceeded for user ID 1."}]}"#;

// spec: legacy.github-api-limit/spent-answer-is-a-limit
#[test]
fn githubs_answer_to_a_spent_graphql_limit_is_its_rate_limit_with_the_reset() {
    let spent = answer(200, &[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "1800000000")], SPENT);
    assert!(spent.limited(), "a 200 with an error of type RATE_LIMIT is the spent limit");
    let failure = spent.failure();
    assert!(failure.rate_limited(), "{failure:?}");
    assert_eq!(failure.resets_at(), Some(1_800_000_000));
    assert!(failure.to_string().contains("API rate limit already exceeded"), "{failure}");

    let older = answer(200, &[], r#"{"errors":[{"type":"RATE_LIMITED","message":"API rate limit exceeded"}]}"#);
    assert!(older.limited());
    for status in [403, 429] {
        let refused = answer(status, &[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "1800000000")], r#"{"message":"API rate limit exceeded"}"#);
        assert!(refused.limited(), "{status}");
        assert_eq!(refused.failure().resets_at(), Some(1_800_000_000), "{status}");
    }
    let last = answer(200, &[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "1800000000")], r#"{"data":{"rateLimit":{"remaining":0}}}"#);
    assert!(last.exhausted() && !last.limited(), "the last call left is answered, and says none is left after it");
    let fine = answer(200, &[("x-ratelimit-remaining", "4321")], r#"{"data":{}}"#);
    assert!(!fine.limited() && !fine.exhausted());
    assert!(!answer(403, &[("x-ratelimit-remaining", "4999")], r#"{"message":"Resource not accessible by integration"}"#).limited());
}

// spec: legacy.github-api-limit/spent-answer-is-a-limit
#[test]
fn a_spent_limit_holds_until_its_reset_and_no_longer() {
    let limits = Limits::default();
    let now = now_secs();
    limits.note("github.com", Api::GraphQl, &answer(200, &[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", &(now + 600).to_string())], SPENT));
    let refusal = limits.refusal("GitHub.com", Api::GraphQl).expect("spent until the reset");
    assert_eq!(refusal.resets_at(), Some(now + 600));
    assert!(refusal.rate_limited());
    assert_eq!(limits.spent("github.com", Api::Rest), None, "REST's limit is apart from GraphQL's");
    assert_eq!(limits.spent("git.example.com", Api::GraphQl), None, "another host's limit is apart from this one's");
    limits.note("github.com", Api::Rest, &answer(200, &[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", &(now - 1).to_string())], "{}"));
    assert_eq!(limits.spent("github.com", Api::Rest), None, "a reset that already passed holds nothing");
    assert_eq!(sooner(refused(Api::GraphQl, now + 600), refused(Api::Rest, now + 60)).resets_at(), Some(now + 60));
}

/// A `gh` that logs every call, answers the limit query as spent until `reset`, and fails every
/// other call as `gh` does when GitHub refuses it for its limit.
fn spent_gh(reset: u64) -> (crate::test_support::Directory, GhCli, std::path::PathBuf) {
    let fixture = crate::test_support::Directory::new();
    std::fs::create_dir_all(&*fixture).unwrap();
    let (program, log) = (fixture.join("gh"), fixture.join("calls"));
    std::fs::write(&program, format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> {log}\ncase \"$*\" in\n\
        *rateLimit*) printf 'HTTP/2.0 200 OK\\r\\nX-Ratelimit-Remaining: 0\\r\\nX-Ratelimit-Reset: {reset}\\r\\n\\r\\n%s' '{{\"data\":{{\"rateLimit\":{{\"remaining\":0}}}}}}';;\n\
        *) echo 'GraphQL: API rate limit already exceeded for user ID 1.' >&2; exit 1;;\nesac\n", log = log.display())).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    (fixture, GhCli::at(program), log)
}

// spec: legacy.github-api-limit/spent-answer-is-a-limit
#[tokio::test]
async fn a_gh_that_failed_for_the_spent_limit_is_told_by_a_typed_query_and_no_graphql_call_follows_until_the_reset() {
    let reset = now_secs() + 1200;
    let (_fixture, gh, log) = spent_gh(reset);
    let failure = gh.run(&["pr", "merge", "https://github.com/ana/site/pull/7", "--squash"], None, std::time::Duration::from_secs(30)).await.unwrap_err();
    assert!(failure.rate_limited(), "{failure:?}");
    assert_eq!(failure.resets_at(), Some(reset));
    let calls = std::fs::read_to_string(&log).unwrap();
    assert_eq!(calls.lines().count(), 2, "the merge, then one query of the limit: {calls}");

    let read = gh.read_identity("github.com", "ana/site", 7).await;
    let view = gh.run(&["pr", "view", "https://github.com/ana/site/pull/7", "--json", "state"], None, std::time::Duration::from_secs(30)).await;
    assert!(view.as_ref().is_err_and(|failure| failure.rate_limited() && failure.resets_at() == Some(reset)), "{view:?}");
    assert!(read.is_err());
    let after = std::fs::read_to_string(&log).unwrap();
    assert!(!after.lines().skip(2).any(|call| call.starts_with("pr ") || call.contains("graphql")),
        "no GraphQL call leaves the Mac until the reset: {after}");
}

/// The limit of one host never holds the calls to another: the query of the limit asks the host
/// the failed call went to, and another host's pull request is still read.
#[tokio::test]
async fn a_spent_limit_holds_only_the_host_that_spent_it() {
    let reset = now_secs() + 1200;
    let (_fixture, gh, log) = spent_gh(reset);
    let failure = gh.run(&["pr", "merge", "https://github.com/ana/site/pull/7", "--squash"], None, std::time::Duration::from_secs(30)).await.unwrap_err();
    assert!(failure.rate_limited(), "{failure:?}");
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(calls.lines().nth(1).is_some_and(|call| call.contains("rateLimit") && call.contains("--hostname github.com")), "{calls}");
    gh.run(&["pr", "view", "https://git.example.com/ana/site/pull/7", "--json", "state"], None, std::time::Duration::from_secs(30)).await.unwrap_err();
    let after = std::fs::read_to_string(&log).unwrap();
    assert!(after.lines().any(|call| call.starts_with("pr view https://git.example.com/")), "another host's read still goes to GitHub: {after}");
}

#[test]
fn a_call_goes_to_the_host_its_arguments_name() {
    assert_eq!(host_of(&["pr", "merge", "https://GitHub.com/ana/site/pull/7", "--comment", "https://example.com/x"]).as_deref(), Some("github.com"));
    assert_eq!(host_of(&["graphql", "--hostname", "git.example.com", "-f", "query=x"]).as_deref(), Some("git.example.com"));
    assert_eq!(host_of(&["pr", "view", "--json", "url,state"]), None);
}

#[tokio::test]
async fn a_gh_that_failed_for_another_reason_keeps_its_failure() {
    let fixture = crate::test_support::Directory::new();
    std::fs::create_dir_all(&*fixture).unwrap();
    let program = fixture.join("gh");
    std::fs::write(&program, "#!/bin/sh\ncase \"$*\" in\n\
        *rateLimit*) printf 'HTTP/2.0 200 OK\\r\\nX-Ratelimit-Remaining: 4000\\r\\n\\r\\n%s' '{\"data\":{\"rateLimit\":{\"remaining\":4000}}}';;\n\
        *) echo 'Pull request is not mergeable' >&2; exit 1;;\nesac\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let failure = GhCli::at(program).run(&["pr", "merge", "https://github.com/ana/site/pull/7"], None, std::time::Duration::from_secs(30)).await.unwrap_err();
    assert!(matches!(&failure, GhFailure::Exit(Some(1), text) if text == "Pull request is not mergeable"), "{failure:?}");
}
