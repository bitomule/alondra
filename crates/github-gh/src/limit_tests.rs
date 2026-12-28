use crate::cli::GhCli;
use alondra_core::clock::{self, VirtualRuntime};
use alondra_domain_model::{MergeMethod, PrState, PullRequest};
use alondra_engine_ports::github::{DiffError, GhFailure, Gh, HttpAnswer, PrMerger, PrObserver};
use alondra_engine_ports::github_limit::{Budget, LimitKind, Origin, RateLimit, counted_as};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

const EPOCH: i64 = 1_700_000_000_000;
const DATE: &str = "Tue, 01 Dec 2026 15:18:11 GMT";
const DATE_EPOCH: u64 = 1_796_138_291;
const RESET_EPOCH: u64 = 1_796_138_417;
const SPENT_GRAPHQL: &str = r#"{"errors":[{"message":"API rate limit already exceeded for user ID 1."}]}"#;

fn answer(status: u16, headers: &[(&str, String)], body: &str) -> HttpAnswer {
    HttpAnswer {
        status,
        headers: headers.iter().map(|(name, value)| (name.to_ascii_lowercase(), value.clone())).collect(),
        body: body.as_bytes().to_vec(),
    }
}

fn held_pr() -> PullRequest {
    PullRequest { id: "pr".into(), task_id: "t".into(), host: "github.com".into(), repository: "owner/site".into(),
        number: 7, head: "a".repeat(40), base: "main".into(), state: PrState::Open, merged_head: None,
        allowed_methods: vec![MergeMethod::Squash], review: None, aliases: Default::default(), address_read_at: 0, identity: Default::default(),
        tracking: Default::default(), missing: None, relocation_asked_at: None, branch: None }
}

fn held_seconds(limit: &RateLimit) -> i64 {
    (limit.resumes.expect("a time to resume") - clock::now_millis() + 500).div_euclid(1000)
}

/// A `gh` that logs every call and answers each `gh api --include` with `answer`, or fails with
/// `stderr` for any other command.
struct ScriptedGh {
    directory: crate::test_support::Directory,
}

impl ScriptedGh {
    fn new(answer: &str, stderr: &str) -> Self {
        let directory = crate::test_support::Directory::new();
        std::fs::create_dir_all(&*directory).unwrap();
        std::fs::write(directory.join("answer"), answer).unwrap();
        std::fs::write(directory.join("stderr"), stderr).unwrap();
        let program = directory.join("gh");
        std::fs::write(&program, format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {log}\ncase \"$1\" in auth) echo token;; api) cat {answer};; *) cat {stderr} >&2; exit 1;; esac\n",
            log = directory.join("calls").display(), answer = directory.join("answer").display(), stderr = directory.join("stderr").display())).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        Self { directory }
    }

    fn program(&self) -> PathBuf {
        self.directory.join("gh")
    }

    fn answer_with(&self, answer: &str) {
        std::fs::write(self.directory.join("answer"), answer).unwrap();
    }

    fn calls(&self) -> usize {
        calls_in(&self.directory.join("calls"))
    }
}

fn calls_in(log: &Path) -> usize {
    std::fs::read_to_string(log).map(|calls| calls.lines().count()).unwrap_or(0)
}

fn http(status: &str, headers: &[(&str, String)], body: &str) -> String {
    let headers: String = headers.iter().map(|(name, value)| format!("{name}: {value}\r\n")).collect();
    format!("HTTP/2.0 {status}\r\n{headers}\r\n{body}")
}

fn spent_headers() -> Vec<(&'static str, String)> {
    vec![("Date", DATE.into()), ("X-Ratelimit-Remaining", "0".into()), ("X-Ratelimit-Reset", RESET_EPOCH.to_string())]
}

const FOUND: &str = r#"{"data":{"repository":{"mergeCommitAllowed":false,"squashMergeAllowed":true,"rebaseMergeAllowed":false,"p7":{"state":"OPEN","headRefOid":"0123456789abcdef0123456789abcdef01234567","baseRefName":"main"}}}}"#;

// spec: github-reads/rate-limit/graphql-budget-spent [unit]
#[test]
fn a_graphql_answer_with_no_points_left_holds_every_call_until_githubs_reset() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let spent = answer(200, &spent_headers(), SPENT_GRAPHQL);
        let limit = spent.rate_limit().expect("a spent budget is a limit");
        assert_eq!(limit.kind, LimitKind::Primary);
        assert_eq!(held_seconds(&limit), (RESET_EPOCH - DATE_EPOCH) as i64, "counted from GitHub's Date, not from the Mac's clock");
        assert!(matches!(spent.failure(), GhFailure::RateLimited(_)));
        let typed = answer(200, &spent_headers(), r#"{"data":null,"errors":[{"type":"RATE_LIMITED","message":"API rate limit exceeded for user ID 1."}]}"#);
        assert_eq!(typed.rate_limit().map(|limit| limit.kind), Some(LimitKind::Primary));

        let gh = ScriptedGh::new(&http("200 OK", &spent_headers(), SPENT_GRAPHQL), "");
        let cli = GhCli::at(gh.program()).without_limits();
        assert!(cli.observe("github.com", "owner/site", 7).await.unwrap_err().rate_limited());
        assert_eq!(held_seconds(&cli.paused().expect("every call held")), 126);
    });
}

// spec: github-reads/rate-limit/rest-budget-spent [unit]
#[test]
fn a_rest_403_with_no_requests_left_holds_every_rest_call_until_its_reset() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let headers = vec![("Date", DATE.into()), ("X-Ratelimit-Remaining", "0".into()), ("X-Ratelimit-Resource", "core".into()),
            ("X-Ratelimit-Reset", (DATE_EPOCH + 300).to_string())];
        let spent = answer(403, &headers, r#"{"message":"API rate limit exceeded for user ID 1."}"#);
        let limit = spent.rate_limit().expect("a spent budget is a limit");
        assert_eq!(limit.kind, LimitKind::Primary);
        assert_eq!(limit.budget, Some(Budget::Rest));

        let gh = ScriptedGh::new(&http("403 Forbidden", &headers, r#"{"message":"API rate limit exceeded for user ID 1."}"#), "");
        let cli = GhCli::at(gh.program()).without_limits();
        assert!(cli.api(&[RULES], Duration::from_secs(30)).await.unwrap_err().rate_limited());
        assert_eq!(cli.holding(Budget::Rest).as_ref().map(held_seconds), Some(300));
        assert!(cli.api(&[RULES], Duration::from_secs(30)).await.unwrap_err().rate_limited());
        assert!(matches!(Gh::diff(&cli, "https://github.com/owner/site/pull/7").await, Err(DiffError::Start(failure)) if failure.rate_limited()),
            "the diff reads the REST pulls endpoint");
        assert_eq!(gh.calls(), 1, "no REST gh runs while the reset has not come");
    });
}

const RULES: &str = "repos/owner/site/rules/branches/main?per_page=100";

// spec: github-reads/rate-limit/secondary-with-retry-after [unit]
#[test]
fn a_secondary_limit_waits_the_seconds_of_its_retry_after() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let headers = vec![("Date", DATE.into()), ("Retry-After", "30".into()), ("X-Ratelimit-Remaining", "4200".into())];
        let burst = answer(403, &headers, r#"{"message":"You have exceeded a secondary rate limit"}"#);
        let limit = burst.rate_limit().expect("a secondary limit");
        assert_eq!(limit.kind, LimitKind::Secondary);

        let gh = ScriptedGh::new(&http("403 Forbidden", &headers, r#"{"message":"You have exceeded a secondary rate limit"}"#), "");
        let cli = GhCli::at(gh.program()).without_limits();
        assert_eq!(cli.observe("github.com", "owner/site", 7).await.unwrap_err().limit().map(|limit| limit.kind), Some(LimitKind::Secondary));
        for budget in [Budget::Rest, Budget::Graphql, Budget::Search] {
            assert_eq!(cli.holding(budget).as_ref().map(held_seconds), Some(30), "{budget:?}");
        }
        assert!(cli.observe("github.com", "owner/site", 7).await.unwrap_err().rate_limited());
        assert!(cli.api(&[RULES], Duration::from_secs(30)).await.unwrap_err().rate_limited());
        assert_eq!(gh.calls(), 1, "no gh runs during the seconds of its Retry-After");
    });
}

// spec: github-reads/rate-limit/secondary-without-a-time [unit]
#[test]
fn a_secondary_limit_without_a_time_doubles_while_it_repeats_and_starts_again_after_an_answer() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let burst = http("403 Forbidden", &[("X-Ratelimit-Remaining", "4200".into())], r#"{"message":"You have exceeded a secondary rate limit"}"#);
        let gh = ScriptedGh::new(&burst, "");
        let cli = GhCli::at(gh.program()).without_limits();
        let mut held = Vec::new();
        for _ in 0..6 {
            let refused = cli.observe("github.com", "owner/site", 7).await.unwrap_err();
            assert_eq!(refused.limit().map(|limit| limit.kind), Some(LimitKind::Secondary));
            let limit = cli.paused().expect("every call held");
            held.push(held_seconds(&limit) / 60);
            clock::advance(limit.left().unwrap()).await;
            assert!(cli.paused().is_none(), "the calls go again at the time it held them until");
        }
        assert_eq!(held, [1, 2, 4, 8, 16, 16]);
        gh.answer_with(&http("200 OK", &[("X-Ratelimit-Remaining", "4999".into())], FOUND));
        assert!(cli.observe("github.com", "owner/site", 7).await.is_ok(), "GitHub answers one call");
        clock::advance(Duration::from_secs(16 * 60 + 1)).await;
        gh.answer_with(&burst);
        assert!(cli.observe("github.com", "owner/site", 7).await.unwrap_err().rate_limited());
        assert_eq!(cli.paused().as_ref().map(held_seconds), Some(60), "after a whole wait without a refusal the next secondary limit without a time holds them for a minute");
        assert_eq!(gh.calls(), 8);
    });
}

// spec: github-reads/rate-limit/refused-only-in-words [unit]
#[test]
fn a_close_gh_refuses_only_in_words_holds_every_call_for_githubs_minute_doubled_while_it_repeats() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let gh = ScriptedGh::new("", "GraphQL: API rate limit already exceeded for user ID 1.");
        let cli = GhCli::at(gh.program()).without_limits();
        let key = alondra_domain_model::ProviderPrKey("7007".into());
        let mut held = Vec::new();
        for _ in 0..5 {
            let failure = cli.close("github.com", "owner/site", 7, &key, "Cancelled in Alondra").await.unwrap_err();
            assert_eq!(failure.limit().map(|limit| limit.kind), Some(LimitKind::Primary));
            assert!(!failure.not_found(), "a limit says nothing about the pull request");
            let limit = cli.paused().expect("every call held");
            held.push(held_seconds(&limit) / 60);
            assert!(cli.observe("github.com", "owner/site", 7).await.unwrap_err().rate_limited(), "no other GraphQL call goes while it holds");
            assert!(cli.holding(Budget::Rest).is_none(), "REST calls are not held");
            clock::advance(limit.left().unwrap()).await;
        }
        assert_eq!(held, [1, 2, 4, 8, 16]);
        assert_eq!(gh.calls(), 5, "only the closes reached gh");
    });
}

// spec: github-reads/rate-limit/other-refusals-are-not-limits [unit]
#[test]
fn a_refusal_that_is_not_a_rate_limit_holds_no_call() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let answers = [
            answer(403, &[("X-Ratelimit-Remaining", "4999".into())], r#"{"message":"Must have admin rights to the rate limit settings"}"#),
            answer(200, &[("X-Ratelimit-Remaining", "0".into())], FOUND),
            answer(200, &[("X-Ratelimit-Remaining", "3000".into())], r#"{"data":{"repository":null},"errors":[{"type":"NOT_FOUND","path":["repository"],"message":"Could not resolve to a Repository with the name 'owner/site'."}]}"#),
        ];
        for refused in answers {
            assert_eq!(refused.rate_limit(), None, "{}", String::from_utf8_lossy(&refused.body));
            let gh = ScriptedGh::new(&http(&format!("{} X", refused.status), &[("X-Ratelimit-Remaining", refused.headers["x-ratelimit-remaining"].clone())],
                std::str::from_utf8(&refused.body).unwrap()), "");
            let cli = GhCli::at(gh.program()).without_limits();
            let _ = cli.observe("github.com", "owner/site", 7).await;
            assert!(cli.paused().is_none(), "no call is held after {}", String::from_utf8_lossy(&refused.body));
        }
    });
}

// spec: github-reads/rate-limit/no-call-while-held [unit]
#[test]
fn no_gh_starts_while_the_calls_are_held_and_the_first_starts_at_the_reset() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let gh = ScriptedGh::new(&http("200 OK", &spent_headers(), SPENT_GRAPHQL), "");
        let cli = GhCli::at(gh.program()).without_limits();
        assert!(cli.observe("github.com", "owner/site", 7).await.unwrap_err().rate_limited());
        assert_eq!(gh.calls(), 1);
        let merger = cli.clone();
        let pr = held_pr();
        let key = alondra_domain_model::ProviderPrKey("7".into());
        for _ in 0..125 {
            clock::advance(Duration::from_secs(1)).await;
            assert!(cli.observe_many("github.com", "owner/site", &[7, 8]).await.unwrap_err().rate_limited(), "the PR watcher waits");
            assert!(PrMerger::status(&merger, &pr).await.unwrap_err().rate_limited(), "the merger's read waits");
            assert!(PrMerger::merge(&merger, &pr, &key, &pr.head, MergeMethod::Squash).await.unwrap_err().rate_limited(), "the merge waits");
            assert!(PrMerger::verdicts(&merger, std::slice::from_ref(&pr)).await.unwrap_err().rate_limited(), "the merge verdicts wait");
            assert!(cli.read_prs("github.com", "owner/site", &[7]).await.unwrap_err().rate_limited(), "the details of the apps wait");
            assert!(matches!(Gh::diff(&cli, "https://github.com/owner/site/pull/7").await, Err(DiffError::Start(failure)) if failure.rate_limited()),
                "the diff of the apps waits");
        }
        assert_eq!(gh.calls(), 1, "no gh started before the reset");
        gh.answer_with(&http("200 OK", &[("Date", DATE.into()), ("X-Ratelimit-Remaining", "4999".into())], FOUND));
        clock::advance(Duration::from_secs(1)).await;
        assert!(cli.paused().is_none());
        assert!(cli.observe("github.com", "owner/site", 7).await.is_ok(), "the PR watcher reads again at the reset");
        assert_eq!(gh.calls(), 2);
    });
}

// spec: github-reads/budget/hourly-line [unit]
#[test]
fn the_daemons_gh_counts_every_call_for_the_part_of_the_daemon_that_made_it() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let gh = ScriptedGh::new(&http("200 OK", &[("X-Ratelimit-Remaining", "4999".into())], FOUND), "");
        let cli = GhCli::daemon(gh.program()).without_limits();
        let daemon = alondra_engine_ports::github_limit::daemon_calls();
        daemon.take();
        counted_as(Origin::Watcher, cli.observe_many("github.com", "owner/site", &[7])).await.unwrap();
        alondra_engine_ports::github_reads::ReadChanges::invalidate(&cli, "github.com", "owner/site");
        counted_as(Origin::Merger, cli.observe_many("github.com", "owner/site", &[7])).await.unwrap();
        let counted = daemon.take();
        assert_eq!(counted.by_origin.into_iter().collect::<Vec<_>>(), [(Origin::Watcher, 1), (Origin::Merger, 1)]);
        assert_eq!(counted.by_pr.get(&("owner/site".to_owned(), 7)), Some(&2));
    });
}

// spec: github-reads/rate-limit/budgets-held-apart [unit]
#[test]
fn a_spent_rest_budget_does_not_hold_the_graphql_read_of_a_delivery() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let core = vec![("Date", DATE.into()), ("X-Ratelimit-Remaining", "0".into()), ("X-Ratelimit-Reset", (DATE_EPOCH + 858).to_string()),
            ("X-Ratelimit-Resource", "core".into())];
        let gh = ScriptedGh::new(&http("403 Forbidden", &core, r#"{"message":"API rate limit already exceeded for user ID 1."}"#), "");
        let cli = GhCli::at(gh.program()).without_limits();
        assert!(cli.api(&[RULES], Duration::from_secs(30)).await.unwrap_err().rate_limited());
        clock::advance(Duration::from_secs(19)).await;
        gh.answer_with(&http("200 OK", &[("Date", DATE.into()), ("X-Ratelimit-Remaining", "3426".into()), ("X-Ratelimit-Resource", "graphql".into())], FOUND));
        let read = cli.observe("github.com", "owner/site", 7).await;
        assert!(read.is_ok(), "the GraphQL budget has room: {read:?}");
        assert_eq!(read.unwrap().head, "0123456789abcdef0123456789abcdef01234567");
        assert_eq!(gh.calls(), 2);
        assert_eq!(cli.holding(Budget::Rest).as_ref().map(held_seconds), Some(858 - 19), "REST calls stay held until GitHub's reset");
    });
}

// spec: github-reads/rate-limit/one-pull-request-read-gives-the-reset [unit]
#[test]
fn the_read_of_one_pull_request_learns_the_reset_github_gives() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let mut headers = spent_headers();
        headers.push(("X-Ratelimit-Resource", "graphql".into()));
        let gh = ScriptedGh::new(&http("200 OK", &headers, SPENT_GRAPHQL), "");
        let cli = GhCli::at(gh.program()).without_limits();
        assert_eq!(Gh::view(&cli, "https://github.com/owner/site/pull/7").await, None);
        assert_eq!(cli.paused().as_ref().map(held_seconds), Some(126), "held until GitHub's reset, not a guessed minute");
        assert_eq!(Gh::limited(&cli).as_ref().map(held_seconds), Some(126));
        gh.answer_with(&http("200 OK", &[("Date", DATE.into()), ("X-Ratelimit-Remaining", "4999".into())], FOUND));
        clock::advance(Duration::from_secs(125)).await;
        assert_eq!(Gh::view(&cli, "https://github.com/owner/site/pull/7").await, None);
        assert_eq!(gh.calls(), 1, "no gh before the reset");
        clock::advance(Duration::from_secs(1)).await;
        let view = Gh::view(&cli, "https://github.com/owner/site/pull/7").await.expect("GitHub answers at the reset");
        assert_eq!(view["headRefOid"], "0123456789abcdef0123456789abcdef01234567");
        assert_eq!(gh.calls(), 2);
    });
}

// spec: github-reads/rate-limit/an-unrelated-answer-keeps-the-backoff [unit]
#[test]
fn a_call_that_works_does_not_restart_the_wait_of_a_read_github_keeps_refusing() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let gh = ScriptedGh::new(&http("200 OK", &[("X-Ratelimit-Remaining", "4000".into())], "{}"), "GraphQL: API rate limit already exceeded for user ID 1.");
        let cli = GhCli::at(gh.program()).without_limits();
        let mut held = Vec::new();
        for _ in 0..4 {
            assert!(cli.default_branch_of("github.com", "owner/site").await.unwrap_err().rate_limited());
            let limit = cli.paused().expect("GraphQL held");
            held.push(held_seconds(&limit) / 60);
            clock::advance(limit.left().unwrap()).await;
            assert!(cli.api(&["graphql", "--hostname", "github.com"], Duration::from_secs(30)).await.is_ok(), "another GraphQL call GitHub lets through");
        }
        assert_eq!(held, [1, 2, 4, 8], "the refused read waits longer each time, whatever else GitHub answered");
    });
}

// spec: github-reads/rate-limit/delivery-reads-over-rest-while-graphql-is-held [unit]
#[test]
fn a_held_graphql_budget_leaves_the_rest_read_of_a_pull_request_working() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let gh = ScriptedGh::new(&http("200 OK", &spent_headers(), SPENT_GRAPHQL), "");
        let cli = GhCli::at(gh.program()).without_limits();
        assert!(cli.observe("github.com", "owner/site", 7).await.unwrap_err().rate_limited());
        assert_eq!(Gh::view(&cli, "https://github.com/owner/site/pull/7").await, None, "GraphQL is held");
        let pull = r#"{"id":7007,"node_id":"PR_kwDO7","html_url":"https://github.com/owner/site/pull/7","state":"open","merged":false,"title":"Fix","draft":false,
            "head":{"sha":"0123456789abcdef0123456789abcdef01234567","ref":"fix"},"base":{"ref":"main","sha":"89abcdef0123456789abcdef0123456789abcdef"}}"#;
        gh.answer_with(&http("200 OK", &[("X-Ratelimit-Remaining", "4000".into()), ("X-Ratelimit-Resource", "core".into())], pull));
        let view = Gh::view_over_rest(&cli, "https://github.com/owner/site/pull/7").await.expect("REST answers");
        let facts = alondra_engine_ports::github::pr_facts(&view).unwrap();
        assert_eq!((facts.head.as_str(), facts.base.as_str(), facts.state), ("0123456789abcdef0123456789abcdef01234567", "main", PrState::Open));
        assert_eq!(facts.identity.map(|identity| identity.key.0), Some("7007".to_owned()));
        assert_eq!(facts.base_head.as_deref(), Some("89abcdef0123456789abcdef0123456789abcdef"), "the commit of the base branch, which a delivery is compared with");
    });
}

// spec: github-reads/rate-limit/accepted-merge-goes-through-rest-while-graphql-is-held [unit]
#[test]
fn a_held_graphql_budget_leaves_the_status_and_the_merge_of_a_clean_pull_request_working_over_rest() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let gh = ScriptedGh::new(&http("200 OK", &spent_headers(), SPENT_GRAPHQL), "GraphQL: API rate limit already exceeded for user ID 1.");
        let cli = GhCli::at(gh.program()).without_limits();
        let pr = held_pr();
        assert!(matches!(PrMerger::status(&cli, &pr).await, Err(GhFailure::RateLimited(_))), "GraphQL is held");
        let rest = |mergeable_state: &str| format!(r#"{{"id":7007,"node_id":"PR_kwDO7","html_url":"https://github.com/owner/site/pull/7","state":"open","merged":false,"title":"Fix",
            "draft":false,"mergeable_state":"{mergeable_state}","head":{{"sha":"{head}","ref":"fix"}},"base":{{"ref":"main"}}}}"#, head = pr.head);
        let ok = |body: String| http("200 OK", &[("X-Ratelimit-Remaining", "4000".into()), ("X-Ratelimit-Resource", "core".into())], &body);
        gh.answer_with(&ok(rest("clean")));
        let status = PrMerger::status_over_rest(&cli, &pr).await.unwrap().expect("REST says it is clean");
        assert_eq!((status.merge_state, status.head.as_str()), (alondra_engine_ports::github::MergeState::Clean, pr.head.as_str()));
        gh.answer_with(&ok(rest("blocked")));
        assert!(PrMerger::status_over_rest(&cli, &pr).await.unwrap().is_none(), "REST does not tell what a blocked merge waits for");
        gh.answer_with(&ok(rest("dirty")));
        assert_eq!(PrMerger::status_over_rest(&cli, &pr).await.unwrap().map(|status| status.merge_state), Some(alondra_engine_ports::github::MergeState::Conflicting));
        gh.answer_with(&ok(r#"{"merged":true}"#.into()));
        assert_eq!(PrMerger::merge_over_rest(&cli, &pr, &pr.head, MergeMethod::Squash).await, Ok(Some(Ok(()))));
        let calls = std::fs::read_to_string(gh.directory.join("calls")).unwrap();
        assert!(calls.lines().last().unwrap().contains(&format!("-X PUT repos/owner/site/pulls/7/merge -f sha={} ", pr.head)) && calls.contains("merge_method=squash"), "{calls}");
        gh.answer_with(&http("405 Method Not Allowed", &[], r#"{"message":"Pull Request is not mergeable"}"#));
        assert!(matches!(PrMerger::merge_over_rest(&cli, &pr, &pr.head, MergeMethod::Squash).await, Ok(Some(Err(GhFailure::Http(405, _))))));
    });
}

// spec: github-reads/rate-limit/last-call-holds-its-budget [unit]
#[tokio::test]
async fn an_answer_that_spent_the_last_call_holds_its_budget_until_the_reset() {
    let directory = crate::test_support::Directory::new();
    std::fs::create_dir_all(&*directory).unwrap();
    let program = directory.join("gh");
    std::fs::write(&program, "#!/bin/sh\nprintf 'HTTP/2.0 200 OK\\r\\nDate: Tue, 01 Dec 2026 15:18:11 GMT\\r\\nX-Ratelimit-Resource: graphql\\r\\nX-Ratelimit-Remaining: 0\\r\\nX-Ratelimit-Reset: 1796138591\\r\\n\\r\\n{\"data\":{\"repository\":{\"p7\":{\"state\":\"OPEN\"}}}}'\n").unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let gh = crate::cli::GhCli::at(program).without_limits();
    let read = gh.read_prs("github.com", "owner/site", &[7]).await.unwrap();
    assert!(read.prs[0].1.is_ok(), "the pull requests are recorded as GitHub reported them");
    let held = gh.holding(alondra_engine_ports::github_limit::Budget::Graphql).unwrap().left().unwrap();
    assert!(held > std::time::Duration::from_secs(295) && held <= std::time::Duration::from_secs(300), "{held:?}");
    assert!(gh.holding(alondra_engine_ports::github_limit::Budget::Rest).is_none(), "REST calls go on");
}
