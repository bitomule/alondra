//! The adapter suite of reading by events: a pull request is read once and kept until GitHub says
//! its repository changed, and GitHub is asked whether it changed with conditional requests.
use crate::cli::GhCli;
use alondra_domain_model::{MergeBlocker, MergeMethod, MergeVerdict, PrState, PullRequest};
use alondra_engine_ports::github::{Gh, PrMerger, PrObserver};
use alondra_engine_ports::github_limit::{CallCount, GithubCalls, Origin, counted_as};
use alondra_engine_ports::github_reads::{DEFAULT_POLL_INTERVAL, Moment, ReadChanges, afresh, since};
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const NEW_HEAD: &str = "fedcba9876543210fedcba9876543210fedcba98";

fn pull(number: u64, head: &str, running: bool) -> serde_json::Value {
    let status = if running { "IN_PROGRESS" } else { "COMPLETED" };
    serde_json::json!({"state": "OPEN", "headRefOid": head, "baseRefName": "main", "baseRefOid": HEAD, "baseRef": {"target": {"oid": NEW_HEAD}}, "fullDatabaseId": format!("{number}00"), "id": format!("PR_{number}"),
        "url": format!("https://github.com/owner/site/pull/{number}"), "headRefName": format!("branch-{number}"), "isDraft": false, "isInMergeQueue": false,
        "commits": {"nodes": [{"commit": {"statusCheckRollup": {"contexts": {"nodes": [
            {"__typename": "CheckRun", "name": "build", "status": status, "conclusion": "SUCCESS"}]}}}}]}})
}

fn repository(heads: impl Fn(u64) -> (String, bool)) -> String {
    let mut repository = serde_json::json!({"mergeCommitAllowed": false, "squashMergeAllowed": true, "rebaseMergeAllowed": false});
    for number in 1..=10 {
        let (head, running) = heads(number);
        repository[format!("p{number}")] = pull(number, &head, running);
    }
    format!("HTTP/2.0 200 OK\r\n\r\n{}", serde_json::json!({"data": {"repository": repository}}))
}

fn http(status: &str, headers: &[(&str, &str)], body: &str) -> String {
    let headers: String = headers.iter().map(|(name, value)| format!("{name}: {value}\r\n")).collect();
    format!("HTTP/2.0 {status}\r\n{headers}\r\n{body}")
}

/// A `gh` that logs its calls and answers from files its test changes: the grouped read, the
/// listing and the check runs of a commit, each with an ETag that a request carrying it gets 304 for.
struct World {
    directory: crate::test_support::Directory,
    gh: GhCli,
    calls: &'static GithubCalls,
}

impl World {
    fn new() -> Self {
        let directory = crate::test_support::Directory::new();
        std::fs::create_dir_all(&*directory).unwrap();
        let file = |name: &str| directory.join(name).display().to_string();
        let program = directory.join("gh");
        std::fs::write(&program, format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {log}\ncase \"$*\" in\n\
             *graphql*) cat {graphql};;\n\
             *git/ref/*) cat {base};;\n\
             *check-runs*) case \"$*\" in *\"If-None-Match: $(cat {runs_etag})\"*) cat {not_modified};; *) cat {runs};; esac;;\n\
             */status?*) case \"$*\" in *\"If-None-Match: $(cat {runs_etag})\"*) cat {not_modified};; *) cat {runs};; esac;;\n\
             *rules/branches*) case \"$*\" in *If-None-Match*) cat {not_modified};; *) printf 'HTTP/2.0 200 OK\\r\\nETag: \"rules\"\\r\\n\\r\\n[]';; esac;;\n\
             *protection*) cat {protection};;\n\
             *pulls*) case \"$*\" in *\"If-None-Match: $(cat {etag})\"*) cat {not_modified};; *) cat {listing};; esac;;\n\
             *\"pr view\"*) cat {view};;\n\
             *) exit 1;;\nesac\n",
            log = file("calls"), graphql = file("graphql"), runs_etag = file("runs_etag"), not_modified = file("not_modified"), runs = file("runs"),
            etag = file("etag"), listing = file("listing"), view = file("view"), base = file("base"), protection = file("protection"))).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let calls: &'static GithubCalls = Box::leak(Box::default());
        let world = Self { gh: GhCli::at(program).without_limits().counted_in(calls), directory, calls };
        world.set("graphql", &repository(|_| (HEAD.into(), false)));
        world.set("not_modified", &http("304 Not Modified", &[("X-Poll-Interval", "90")], ""));
        world.set("protection", &http("404 Not Found", &[], r#"{"message":"Not Found"}"#));
        world.listing("v1");
        world.base_at(HEAD);
        world.runs("r1");
        let mut view = pull(1, HEAD, false);
        view["statusCheckRollup"] = view["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]["nodes"].clone();
        view.as_object_mut().unwrap().remove("commits");
        world.set("view", &view.to_string());
        world
    }

    fn set(&self, name: &str, content: &str) {
        std::fs::write(self.directory.join(name), content).unwrap();
    }

    /// GitHub's listing of the repository is now `etag`.
    fn listing(&self, etag: &str) {
        self.set("etag", &format!("\"{etag}\""));
        self.answer_listing(etag, etag, "2026-01-01T00:00:00Z");
    }

    /// The listing answers `etag`, its pull request last updated at `updated` and the repository
    /// around it last pushed at `pushed`.
    fn answer_listing(&self, etag: &str, updated: &str, pushed: &str) {
        self.set("etag", &format!("\"{etag}\""));
        let body = serde_json::json!([{"number": 1, "updated_at": updated, "base": {"ref": "main", "repo": {"pushed_at": pushed}}}]).to_string();
        self.set("listing", &http("200 OK", &[("ETag", &format!("\"{etag}\"")), ("X-Poll-Interval", "90")], &body));
    }

    fn base_at(&self, commit: &str) {
        self.set("base", &http("200 OK", &[], &serde_json::json!({"object": {"sha": commit}}).to_string()));
    }

    fn runs(&self, etag: &str) {
        self.set("runs_etag", &format!("\"{etag}\""));
        self.set("runs", &http("200 OK", &[("ETag", &format!("\"{etag}\"")), ("X-Poll-Interval", "90")], "{\"check_runs\":[]}"));
    }

    fn calls_to(&self, what: &str) -> usize {
        std::fs::read_to_string(self.directory.join("calls")).unwrap_or_default().lines().filter(|call| call.contains(what)).count()
    }

    fn spent(&self) -> CallCount {
        self.calls.take()
    }

    /// Every part of the daemon that follows pull requests reads the same ten, once.
    async fn follow(&self) -> Vec<String> {
        let numbers: Vec<u64> = (1..=10).collect();
        let watcher = counted_as(Origin::Watcher, self.gh.observe_many("github.com", "owner/site", &numbers)).await.unwrap();
        let details = counted_as(Origin::Details, Gh::view_many(&self.gh, "github.com", "owner/site", &numbers)).await;
        let verdicts = counted_as(Origin::Verdicts, PrMerger::verdicts(&self.gh, &[followed(1, HEAD)])).await.unwrap();
        assert_eq!((watcher.len(), details.len(), verdicts.len()), (10, 10, 1));
        watcher.iter().map(|(_, facts)| facts.as_ref().unwrap().head.clone()).collect()
    }
}

fn followed(number: u64, head: &str) -> PullRequest {
    PullRequest { id: format!("pr-{number}").into(), task_id: "t".into(), host: "github.com".into(), repository: "owner/site".into(),
        number, head: head.into(), base: "main".into(), state: PrState::Open, merged_head: None,
        allowed_methods: vec![MergeMethod::Squash], review: None, aliases: Default::default(), address_read_at: 0, identity: Default::default(),
        tracking: Default::default(), missing: None, relocation_asked_at: None, branch: None }
}

fn total(count: &CallCount) -> u64 {
    count.by_origin.values().sum()
}

// spec: github-reads/events/quiet-pull-requests-cost-nothing
#[tokio::test]
async fn forty_quiet_pull_requests_cost_only_their_first_reads_and_listings_in_an_hour() {
    let world = World::new();
    let repositories = ["owner/a", "owner/b", "owner/c", "owner/d"];
    let numbers: Vec<u64> = (1..=10).collect();
    for _ in 0..60 {
        for repository in repositories {
            counted_as(Origin::Watcher, world.gh.observe_many("github.com", repository, &numbers)).await.unwrap();
            counted_as(Origin::Details, Gh::view_many(&world.gh, "github.com", repository, &numbers)).await;
            counted_as(Origin::Verdicts, PrMerger::verdicts(&world.gh, &[PullRequest { repository: repository.into(), ..followed(1, HEAD) }])).await.unwrap();
            world.gh.poll("github.com", repository).await.unwrap();
        }
    }
    let spent = world.spent();
    assert_eq!(world.calls_to("graphql"), 4, "one grouped read per repository, shared by the four parts of the daemon");
    assert_eq!(spent.by_origin.get(&Origin::Signal), Some(&4), "only the first listing of each repository, which gives its ETag, is charged");
    assert_eq!(total(&spent), 8, "40 pull requests: {} calls per pull request", total(&spent) as f64 / 40.0);
    assert_eq!(spent.not_modified, 4 * 59, "every later request is answered 304 and counted apart");
}

// spec: github-reads/events/a-change-reads-its-repository-once
#[tokio::test]
async fn a_change_makes_the_next_read_one_grouped_call_that_every_part_of_the_daemon_shares() {
    let world = World::new();
    world.follow().await;
    world.gh.poll("github.com", "owner/site").await.unwrap();
    world.spent();
    world.set("graphql", &repository(|number| (if number == 3 { NEW_HEAD } else { HEAD }.into(), false)));
    assert!(!world.gh.poll("github.com", "owner/site").await.unwrap().changed, "nothing changed yet");
    world.listing("v2");
    assert!(world.gh.poll("github.com", "owner/site").await.unwrap().changed, "the listing is not the one last answered");
    let heads = world.follow().await;
    assert_eq!(heads[2], NEW_HEAD);
    assert_eq!(world.calls_to("graphql"), 2, "one read before the change and one after it, for all four parts");
}

// spec: github-reads/events/a-change-reads-its-repository-once
#[tokio::test]
async fn a_push_that_touches_no_pull_request_reads_nothing_unless_it_moved_their_base() {
    let world = World::new();
    world.follow().await;
    world.gh.poll("github.com", "owner/site").await.unwrap();
    world.answer_listing("v2", "v1", "2026-01-01T00:05:00Z");
    assert!(!world.gh.poll("github.com", "owner/site").await.unwrap().changed, "another branch was pushed");
    world.base_at(NEW_HEAD);
    world.answer_listing("v3", "v1", "2026-01-01T00:10:00Z");
    assert!(world.gh.poll("github.com", "owner/site").await.unwrap().changed, "the base of the pull requests moved");
}

// spec: github-reads/events/running-checks-are-followed-until-they-finish
#[tokio::test]
async fn only_a_commit_whose_checks_are_running_has_its_check_runs_asked_about() {
    let world = World::new();
    world.set("graphql", &repository(|number| (format!("{number:040x}"), number == 3)));
    world.follow().await;
    world.gh.poll("github.com", "owner/site").await.unwrap();
    world.gh.poll("github.com", "owner/site").await.unwrap();
    assert_eq!(world.calls_to(&format!("commits/{:040x}/check-runs", 3)), 2, "asked about the commit whose checks run, with its ETag the second time");
    assert_eq!(world.calls_to("check-runs"), 2, "and about no other commit");
    world.runs("r2");
    world.set("graphql", &repository(|number| (format!("{number:040x}"), false)));
    assert!(world.gh.poll("github.com", "owner/site").await.unwrap().changed, "the check runs changed");
    world.follow().await;
    let asked = world.calls_to("check-runs");
    world.gh.poll("github.com", "owner/site").await.unwrap();
    assert_eq!(world.calls_to("check-runs"), asked, "no commit is running any more");
}

// spec: github-reads/events/pending-commit-statuses-are-followed
#[tokio::test]
async fn a_commit_status_still_pending_is_asked_about_until_it_finishes() {
    let world = World::new();
    let pending = |state: &str| {
        let mut read: serde_json::Value = serde_json::from_str(repository(|number| (format!("{number:040x}"), false)).split_once("\r\n\r\n").unwrap().1).unwrap();
        read["data"]["repository"]["p3"]["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]["nodes"] =
            serde_json::json!([{"__typename": "StatusContext", "context": "ci", "state": state}]);
        format!("HTTP/2.0 200 OK\r\n\r\n{read}")
    };
    world.set("graphql", &pending("PENDING"));
    world.follow().await;
    let asked = format!("commits/{:040x}/status", 3);
    let asked_with_etag = format!("If-None-Match: \"r1\" repos/owner/site/{asked}");
    world.gh.poll("github.com", "owner/site").await.unwrap();
    assert_eq!((world.calls_to(&asked), world.calls_to(&asked_with_etag)), (1, 0), "GitHub has given no ETag yet");
    assert!(!world.gh.poll("github.com", "owner/site").await.unwrap().changed, "the status is still pending");
    assert_eq!((world.calls_to(&asked), world.calls_to(&asked_with_etag)), (2, 1), "asked with the ETag of the last answer");
    assert_eq!(world.calls_to("check-runs"), 0);
    world.runs("r2");
    world.set("graphql", &pending("SUCCESS"));
    assert!(world.gh.poll("github.com", "owner/site").await.unwrap().changed);
    world.follow().await;
    assert_eq!(world.calls_to("graphql"), 2, "the change reads the repository once");
    world.gh.poll("github.com", "owner/site").await.unwrap();
    assert_eq!(world.calls_to(&asked), 3, "no status is pending any more");
}

// spec: github-reads/events/github-sets-the-pace
#[tokio::test]
async fn the_next_request_waits_the_interval_github_asked_for_or_a_minute() {
    let world = World::new();
    assert_eq!(world.gh.poll("github.com", "owner/site").await.unwrap().next_after, Duration::from_secs(90));
    assert_eq!(world.gh.poll("github.com", "owner/site").await.unwrap().next_after, Duration::from_secs(90), "also on a 304");
    world.set("listing", &http("200 OK", &[("ETag", "\"v9\"")], "[]"));
    world.set("etag", "\"other\"");
    assert_eq!(world.gh.poll("github.com", "owner/site").await.unwrap().next_after, DEFAULT_POLL_INTERVAL, "GitHub named no interval");
}

// spec: github-reads/events/a-failed-signal-is-not-a-change
#[tokio::test]
async fn a_request_github_fails_changes_nothing_and_the_pull_requests_are_not_read_again() {
    let world = World::new();
    world.follow().await;
    world.gh.poll("github.com", "owner/site").await.unwrap();
    world.set("etag", "\"stale\"");
    world.set("listing", &http("502 Bad Gateway", &[], "{\"message\":\"Server Error\"}"));
    assert!(world.gh.poll("github.com", "owner/site").await.is_err());
    world.follow().await;
    assert_eq!(world.calls_to("graphql"), 1, "nothing was read again");
}

// spec: github-reads/events/the-merger-uses-the-snapshot
#[tokio::test]
async fn the_merger_looks_at_a_pull_request_twenty_times_and_asks_github_once() {
    let world = World::new();
    let pr = followed(1, HEAD);
    for _ in 0..20 {
        let status = counted_as(Origin::Merger, PrMerger::status(&world.gh, &pr)).await.unwrap();
        assert_eq!(status.head, HEAD);
    }
    assert_eq!(world.calls_to("pr view"), 1);
    assert_eq!(world.spent().by_origin.get(&Origin::Merger), Some(&1));
}

// spec: branch-update/delivered-pr/accepted-merges-without-the-node
#[tokio::test]
async fn once_alondra_pushes_a_branch_the_merger_asks_github_for_its_new_head() {
    let world = World::new();
    let (pr, other) = (followed(1, HEAD), followed(2, HEAD));
    async fn read(world: &World, pr: &PullRequest) -> String {
        counted_as(Origin::Merger, async { PrMerger::status(&world.gh, pr).await.unwrap().head }).await
    }
    counted_as(Origin::Watcher, world.gh.observe_many("github.com", "owner/site", &[1, 2])).await.unwrap();
    assert_eq!(read(&world, &pr).await, HEAD);
    world.set("graphql", &repository(|number| (if number == 1 { NEW_HEAD } else { HEAD }.into(), false)));
    world.set("view", &pull(1, NEW_HEAD, false).to_string());
    assert_eq!(read(&world, &pr).await, HEAD, "nothing has said the repository changed");
    world.gh.branch_pushed(&pr);
    assert_eq!(read(&world, &pr).await, NEW_HEAD);
    counted_as(Origin::Watcher, world.gh.observe_many("github.com", "owner/site", &[1, 2])).await.unwrap();
    assert_eq!((read(&world, &pr).await, read(&world, &other).await), (NEW_HEAD.to_owned(), HEAD.to_owned()));
}

// spec: github-reads/events/repository-rules-are-asked-once
#[tokio::test]
async fn the_rules_of_a_branch_are_asked_once_however_often_the_merger_looks() {
    let world = World::new();
    for number in 1..=3 {
        let pr = followed(number, HEAD);
        for _ in 0..20 {
            counted_as(Origin::Merger, async {
                PrMerger::required_checks(&world.gh, &pr, "main").await.unwrap();
                PrMerger::bypassable_checks(&world.gh, &pr, "main").await.unwrap();
            }).await;
        }
    }
    assert_eq!(world.calls_to("rules/branches"), 1, "one answer serves what is required and what may be bypassed, for the three pull requests");
    world.gh.invalidate("github.com", "owner/site");
    world.spent();
    counted_as(Origin::Merger, PrMerger::required_checks(&world.gh, &followed(1, HEAD), "main")).await.unwrap();
    let spent = world.spent();
    assert_eq!(world.calls_to("If-None-Match: \"rules\""), 1, "asked after a change with the ETag of the last answer");
    assert_eq!(spent.not_modified, 1, "and the unchanged rules cost nothing");
}

// spec: github-reads/events/a-change-reads-its-repository-once
#[tokio::test]
async fn after_a_change_the_first_part_to_read_one_pull_request_reads_the_others_with_it() {
    let world = World::new();
    world.follow().await;
    world.gh.invalidate("github.com", "owner/site");
    counted_as(Origin::Verdicts, PrMerger::verdicts(&world.gh, &[followed(1, HEAD)])).await.unwrap();
    let numbers: Vec<u64> = (1..=10).collect();
    counted_as(Origin::Watcher, world.gh.observe_many("github.com", "owner/site", &numbers)).await.unwrap();
    assert_eq!(world.calls_to("graphql"), 2, "the read of one pull request brought the other nine");
}

// spec: github-reads/events/the-merger-uses-the-snapshot
#[tokio::test]
async fn the_merger_answers_status_draft_and_queue_from_the_grouped_read() {
    let world = World::new();
    world.follow().await;
    world.spent();
    counted_as(Origin::Merger, async {
        for _ in 0..20 {
            let pr = followed(1, HEAD);
            assert_eq!(PrMerger::status(&world.gh, &pr).await.unwrap().head, HEAD);
            assert!(!PrMerger::is_draft(&world.gh, &pr).await.unwrap());
            assert!(!PrMerger::in_queue(&world.gh, &pr).await.unwrap());
        }
    }).await;
    assert_eq!(total(&world.spent()), 0);
}

#[tokio::test]
async fn a_delivery_never_gets_what_was_read_before_it() {
    let world = World::new();
    world.follow().await;
    world.set("graphql", &repository(|_| (NEW_HEAD.into(), false)));
    let fresh = counted_as(Origin::Deliveries, world.gh.observe_many("github.com", "owner/site", &[1])).await.unwrap();
    assert_eq!(fresh[0].1.as_ref().unwrap().head, NEW_HEAD, "a delivery reads GitHub as it is now");
    let after = counted_as(Origin::Watcher, world.gh.observe_many("github.com", "owner/site", &[1])).await.unwrap();
    assert_eq!(after[0].1.as_ref().unwrap().head, NEW_HEAD, "and what it read is what the others find next");
    assert_eq!(world.calls_to("graphql"), 2);
}

// spec: github-reads/events/a-merge-rereads-the-siblings-once
#[tokio::test]
async fn a_pull_request_merged_on_github_makes_the_others_of_its_repository_be_read_once_together() {
    let world = World::new();
    world.follow().await;
    world.gh.poll("github.com", "owner/site").await.unwrap();
    world.spent();
    let mut merged = serde_json::from_str::<serde_json::Value>(repository(|_| (HEAD.into(), false)).split_once("\r\n\r\n").unwrap().1).unwrap();
    merged["data"]["repository"]["p3"]["state"] = "MERGED".into();
    world.set("graphql", &format!("HTTP/2.0 200 OK\r\n\r\n{merged}"));
    world.listing("v2");
    assert!(world.gh.poll("github.com", "owner/site").await.unwrap().changed);
    let numbers: Vec<u64> = (1..=10).collect();
    let read = counted_as(Origin::Watcher, world.gh.observe_many("github.com", "owner/site", &numbers)).await.unwrap();
    assert_eq!(read[2].1.as_ref().unwrap().state, PrState::Merged);
    assert_eq!(read[3].1.as_ref().unwrap().state, PrState::Open);
    counted_as(Origin::Details, Gh::view_many(&world.gh, "github.com", "owner/site", &numbers)).await;
    assert_eq!(world.calls_to("graphql"), 2, "one read before the merge and one after, for all the pull requests");
}

// spec: github-reads/events/start-and-limit-end-read-once
#[tokio::test]
async fn a_started_daemon_and_the_end_of_a_limit_each_read_every_repository_once_for_all_its_parts() {
    let world = World::new();
    let numbers: Vec<u64> = (1..=10).collect();
    let follow_both = || async {
        for repository in ["owner/site", "owner/app"] {
            counted_as(Origin::Watcher, world.gh.observe_many("github.com", repository, &numbers)).await.unwrap();
            counted_as(Origin::Details, Gh::view_many(&world.gh, "github.com", repository, &numbers)).await;
        }
    };
    follow_both().await;
    assert_eq!(world.calls_to("graphql"), 2, "a daemon that just started reads each repository once");
    follow_both().await;
    assert_eq!(world.calls_to("graphql"), 2, "and keeps what it read while nothing changes");
    for repository in ["owner/site", "owner/app"] {
        world.gh.invalidate("github.com", repository);
    }
    follow_both().await;
    assert_eq!(world.calls_to("graphql"), 4, "the end of a limit makes each repository be read once more, not once per part");
}

/// GitHub's grouped read of owner/site#1 alone, `mergeable` and `merge_state` being what it says of
/// its merge.
fn merging(mergeable: &str, merge_state: &str) -> String {
    let mut view = pull(1, HEAD, false);
    (view["mergeable"], view["mergeStateStatus"]) = (mergeable.into(), merge_state.into());
    http("200 OK", &[], &serde_json::json!({"data": {"repository": {"squashMergeAllowed": true, "defaultBranchRef": {"name": "main"}, "p1": view}}}).to_string())
}

fn delivering<F: Future>(presented: Moment, work: F) -> impl Future<Output = F::Output> {
    counted_as(Origin::Deliveries, since(presented, work))
}

// spec: github-reads/delivery-reads/an-unsettled-answer-is-asked-again
#[tokio::test]
async fn a_delivery_asks_github_again_when_its_first_answer_does_not_settle_whether_the_pull_request_merges() {
    let failed = http("200 OK", &[], r#"{"data":{"repository":{"squashMergeAllowed":true,"p1":null}},"errors":[{"type":"SERVICE_UNAVAILABLE","path":["repository","p1"],"message":"try again"}]}"#);
    let url = "https://github.com/owner/site/pull/1";
    let conflicts = MergeVerdict::Blocked { blockers: vec![MergeBlocker::Conflicts] };
    for (first, changes) in [(failed, false), (merging("UNKNOWN", "UNKNOWN"), false), (merging("MERGEABLE", "CLEAN"), true)] {
        let world = World::new();
        let presented = Moment::now();
        world.set("graphql", &first);
        delivering(presented, Gh::view(&world.gh, url)).await;
        world.set("graphql", &merging("CONFLICTING", "DIRTY"));
        if changes {
            world.gh.invalidate("github.com", "owner/site");
        }
        assert_eq!(delivering(presented, PrMerger::verdict(&world.gh, &followed(1, HEAD))).await.unwrap(), conflicts, "after {first}");
        assert_eq!(world.calls_to("graphql"), 2, "after {first}");
    }
}

// spec: github-reads/delivery-reads/rule-the-plan-lacks-asked-once
#[tokio::test]
async fn a_delivery_never_takes_a_rate_limit_for_a_rule_the_plan_lacks() {
    let world = World::new();
    let presented = Moment::now();
    world.set("protection", &http("403 Forbidden", &[("X-Ratelimit-Remaining", "4200")], r#"{"message":"You have exceeded a secondary rate limit"}"#));
    for _ in 0..2 {
        let refused = delivering(presented, PrMerger::required_checks(&world.gh, &followed(1, HEAD), "main")).await.unwrap_err();
        assert!(refused.rate_limited(), "{refused:?}");
    }
}

// spec: github-reads/delivery-reads/one-read-for-every-check
#[tokio::test]
async fn every_check_of_a_delivery_takes_its_part_from_one_read() {
    let world = World::new();
    world.set("graphql", &merging("MERGEABLE", "CLEAN"));
    let pr = followed(1, HEAD);
    delivering(Moment::now(), async {
        assert_eq!(Gh::view(&world.gh, "https://github.com/owner/site/pull/1").await.unwrap()["headRefOid"], HEAD);
        assert_eq!(PrMerger::verdict(&world.gh, &pr).await.unwrap(), MergeVerdict::mergeable());
        assert_eq!(PrMerger::default_branch(&world.gh, &pr).await.unwrap(), "main");
        assert!(!PrMerger::is_draft(&world.gh, &pr).await.unwrap());
    }).await;
    assert_eq!(total(&world.spent()), 1);
}

#[tokio::test]
async fn a_retry_of_a_delivery_reads_github_again_and_the_checks_after_it_take_the_new_answer() {
    let world = World::new();
    world.set("graphql", &merging("MERGEABLE", "CLEAN"));
    let view = || Gh::view(&world.gh, "https://github.com/owner/site/pull/1");
    delivering(Moment::now(), async {
        view().await.unwrap();
        world.set("graphql", &merging("CONFLICTING", "DIRTY"));
        assert_eq!(view().await.unwrap()["mergeable"], "MERGEABLE");
        assert_eq!(afresh(view()).await.unwrap()["mergeable"], "CONFLICTING");
        assert_eq!(view().await.unwrap()["mergeable"], "CONFLICTING");
    }).await;
    assert_eq!(world.calls_to("graphql"), 2);
}

/// What the daemon's loops worked out of an older read never reaches a delivery as if it were new.
// spec: github-reads/delivery-reads/nothing-read-before-counts
#[tokio::test]
async fn a_delivery_never_gets_what_a_loop_worked_out_after_it_from_a_read_made_before_it() {
    let world = World::new();
    let pr = followed(1, HEAD);
    world.set("graphql", &merging("MERGEABLE", "CLEAN"));
    counted_as(Origin::Watcher, world.gh.observe_many("github.com", "owner/site", &[1])).await.unwrap();
    let presented = Moment::now();
    assert_eq!(counted_as(Origin::Merger, PrMerger::default_branch(&world.gh, &pr)).await.unwrap(), "main");
    world.set("graphql", &merging("MERGEABLE", "CLEAN").replace(r#""defaultBranchRef":{"name":"main"}"#, r#""defaultBranchRef":{"name":"trunk"}"#));
    delivering(presented, Gh::view(&world.gh, "https://github.com/owner/site/pull/1")).await.unwrap();
    assert_eq!(delivering(presented, PrMerger::default_branch(&world.gh, &pr)).await.unwrap(), "trunk");
}

#[tokio::test]
async fn a_read_github_had_not_judged_yet_is_asked_again_only_by_who_wants_the_answer_of_this_moment() {
    let world = World::new();
    let read = |mergeable: &str| repository(|_| (HEAD.into(), false)).replace("\"state\":\"OPEN\"", &format!("\"state\":\"OPEN\",\"mergeable\":\"{mergeable}\""));
    let numbers = [1, 2];
    let looked = || counted_as(Origin::Verdicts, world.gh.read_prs("github.com", "owner/site", &numbers));

    world.set("graphql", &read("UNKNOWN"));
    looked().await.unwrap();
    world.set("graphql", &read("MERGEABLE"));
    looked().await.unwrap();
    assert_eq!(world.calls_to("graphql"), 1, "the rounds take what was read");
    let computed = afresh(looked()).await.unwrap();

    assert_eq!(computed.prs[0].1.as_ref().unwrap()["mergeable"], "MERGEABLE");
    assert_eq!(world.calls_to("graphql"), 2);
}

// spec: merge-queue/queue/a-failed-try-to-bring-an-accepted-pull-request-up-to-date-is-repeated-when-something-happens [unit]
#[tokio::test]
async fn github_answers_again_only_after_a_request_it_did_not_answer() {
    let world = World::new();
    let pr = followed(1, HEAD);
    let ask = async || {
        let _ = world.gh.api(&["repos/owner/site/pulls"], Duration::from_secs(30)).await;
        world.gh.answered_again(&pr)
    };
    assert_eq!(ask().await, 0);
    world.set("listing", &http("502 Bad Gateway", &[], "{}"));
    assert_eq!((ask().await, ask().await), (0, 0));
    world.listing("v2");
    assert_eq!((ask().await, ask().await), (1, 1));
    std::fs::remove_file(world.directory.join("listing")).unwrap();
    assert_eq!(ask().await, 1, "gh fails before GitHub answers");
    world.listing("v3");
    assert_eq!(ask().await, 2);
}

// spec: merge-queue/queue/a-failed-try-to-bring-an-accepted-pull-request-up-to-date-is-repeated-when-something-happens [unit]
#[tokio::test]
async fn the_grouped_read_says_the_commit_the_base_is_at_now() {
    let world = World::new();
    world.follow().await;
    let status = counted_as(Origin::Merger, PrMerger::status(&world.gh, &followed(1, HEAD))).await.unwrap();
    assert_eq!(status.base_head.as_deref(), Some(NEW_HEAD), "and not the one it was at when the pull request was last pushed");
}
