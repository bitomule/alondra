//! A GitHub that only answers a caller with the account's token: anonymous calls hit the limit of
//! 60 an hour and GitHub says so, as it did to the daemon's close of a pull request.
use crate::cli::GhCli;
use alondra_engine_ports::github::PrObserver;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

const ANONYMOUS: &str = "API rate limit exceeded for 203.0.113.7. (But here's the good news: Authenticated requests get a higher rate limit.)";

/// A `gh` that logs each call, hands out the token of its sign-in (when it has one) and refuses any
/// other command that does not carry that token in `GH_TOKEN`.
fn demanding_gh(signed_in: bool) -> (crate::test_support::Directory, GhCli) {
    let directory = crate::test_support::Directory::new();
    std::fs::create_dir_all(&*directory).unwrap();
    let program = directory.join("gh");
    std::fs::write(directory.join("anonymous"), ANONYMOUS).unwrap();
    let token = if signed_in { "echo token-of-ana; exit 0" } else { "echo 'not logged in' >&2; exit 1" };
    crate::write_program(&program, format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {log}\n\
         if [ \"$1 $2\" = \"auth token\" ]; then {token}; fi\n\
         if [ \"$GH_TOKEN\" != token-of-ana ]; then cat {anonymous} >&2; exit 1; fi\n\
         exit 0\n", log = directory.join("calls").display(), anonymous = directory.join("anonymous").display())).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let gh = GhCli::at(program);
    (directory, gh)
}

fn key() -> alondra_domain_model::ProviderPrKey {
    alondra_domain_model::ProviderPrKey("key".into())
}

#[tokio::test]
async fn an_authenticated_gh_closes_with_the_accounts_token() {
    let (_directory, gh) = demanding_gh(true);
    let gh = gh.authenticated();
    gh.close("github.com", "owner/site", 1, &key(), "closed").await.unwrap();
}

#[tokio::test]
async fn a_gh_without_credentials_is_refused_by_that_github_with_its_limit() {
    let (_directory, gh) = demanding_gh(true);
    let failure = gh.close("github.com", "owner/site", 1, &key(), "closed").await.unwrap_err();
    assert!(failure.rate_limited(), "{failure}");
}

#[tokio::test]
async fn an_authenticated_gh_that_has_no_sign_in_never_calls_anonymously() {
    let (directory, gh) = demanding_gh(false);
    let failure = gh.authenticated().close("github.com", "owner/site", 1, &key(), "closed").await.unwrap_err();
    assert!(failure.signed_out(), "{failure}");
    let calls = std::fs::read_to_string(directory.join("calls")).unwrap();
    assert!(calls.lines().all(|call| call.starts_with("auth token")), "{calls}");
}

#[tokio::test]
async fn every_kind_of_call_carries_the_token_and_asks_for_it_once_per_host() {
    let (directory, gh) = demanding_gh(true);
    let gh = gh.authenticated().without_limits();
    gh.api(&["graphql", "--hostname", "github.com", "-f", "query=q"], Duration::from_secs(5)).await.ok();
    gh.run(&["pr", "view", "https://github.com/owner/site/pull/1", "--json", "state"], None, Duration::from_secs(5)).await.unwrap();
    gh.run(&["search", "issues", "--owner", "owner"], None, Duration::from_secs(5)).await.unwrap();
    let calls = std::fs::read_to_string(directory.join("calls")).unwrap();
    assert_eq!(calls.lines().filter(|call| call.starts_with("auth token")).count(), 1, "{calls}");
    assert_eq!(calls.lines().count(), 4, "{calls}");
}
