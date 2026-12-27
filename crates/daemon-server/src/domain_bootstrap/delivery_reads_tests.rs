// implements: github-reads
//! What a whole final delivery asks of GitHub, sent over HTTP as a node sends it and answered by the
//! daemon's own GitHub adapter, whose `gh` is a script that logs each call.
use super::*;
use alondra_engine_ports::github::{GitHub, PrObserver as _, ViaGh};
use alondra_engine_ports::github_limit::{Origin, counted_as};
use alondra_github_gh::GhCli;
use std::os::unix::fs::PermissionsExt as _;

const NEWER: &str = "3333333333333333333333333333333333333333";

fn in_site(number: u64, head: &str) -> Value {
    json!({"state":"OPEN", "headRefOid":head, "headRefName":format!("work-{number}"), "baseRefName":"main", "baseRefOid":ELSEWHERE,
        "fullDatabaseId":number.to_string(), "id":format!("PR_{number}"), "url":format!("https://github.com/owner/site/pull/{number}"),
        "body":"", "isDraft":false, "mergeable":"MERGEABLE", "mergeStateStatus":"CLEAN"})
}

struct ScriptedGithub {
    directory: crate::test_support::Directory,
    gh: Arc<GhCli>,
}

impl ScriptedGithub {
    fn new(fixture: &Fixture) -> Self {
        let directory = crate::test_support::Directory::new();
        std::fs::create_dir_all(&*directory).unwrap();
        let program = directory.join("gh");
        let [calls, graphql, protection] = ["calls", "graphql", "protection"].map(|name| directory.join(name).display().to_string());
        let ok = |body: &Value| format!("printf 'HTTP/2.0 200 OK\\r\\n\\r\\n%s' '{body}'");
        let rules = json!([
            {"type":"required_status_checks", "ruleset_id":99, "parameters":{"required_status_checks":[{"context":"build"}]}},
            {"type":"pull_request", "ruleset_id":99, "parameters":{"required_approving_review_count":1}},
        ]);
        std::fs::write(&program, format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> {calls}\ncase \"$*\" in\n\
            *graphql*) /bin/cat {graphql};;\n\
            *rules/branches/main*) {};;\n\
            *rulesets/99*) {};;\n\
            *protection*) /bin/cat {protection};;\n\
            *\"repo view\"*) printf '%s' '{{\"defaultBranchRef\":{{\"name\":\"main\"}}}}';;\n\
            *isDraft*) printf 'false';;\n\
            *) exit 1;;\nesac\n",
            ok(&rules), ok(&json!({"name":"main rules", "current_user_can_bypass":"always"})))).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let gh = Arc::new(GhCli::at(program).without_limits());
        fixture.domain.ports().provide(Arc::new(GitHub::of(gh.clone())));
        fixture.work.use_pr_view(Arc::new(ViaGh(gh.clone())));
        fixture.work.use_pr_merger(gh.clone());
        let github = Self { directory, gh };
        github.protection("404 Not Found");
        github
    }

    /// GitHub now answers `status` for the classic protection of a branch.
    fn protection(&self, status: &str) {
        std::fs::write(self.directory.join("protection"), format!("HTTP/2.0 {status}\r\n\r\n{{}}")).unwrap();
    }

    /// Pull request 7 waits for a required check and a review.
    fn blocks(&self) {
        self.report(&[(7, REGISTERED)], json!({"mergeStateStatus":"BLOCKED", "reviewDecision":"REVIEW_REQUIRED", "viewerCanMergeAsAdmin":true,
            "commits":{"nodes":[{"commit":{"statusCheckRollup":{"contexts":{"nodes":[{"__typename":"CheckRun", "name":"build", "status":"IN_PROGRESS"}]}}}}]}}));
    }

    /// GitHub now reports each `(number, commit)` of owner/site open, with `merge` over its fields.
    fn report(&self, prs: &[(u64, &str)], merge: Value) {
        let mut repository = json!({"squashMergeAllowed":true, "viewerPermission":"ADMIN", "defaultBranchRef":{"name":"main"}});
        for (number, head) in prs {
            let mut view = in_site(*number, head);
            view.as_object_mut().unwrap().extend(merge.as_object().unwrap().clone());
            repository[format!("p{number}")] = view;
        }
        std::fs::write(self.directory.join("graphql"), format!("HTTP/2.0 200 OK\r\n\r\n{}", json!({"data":{"repository":repository}}))).unwrap();
    }

    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.directory.join("calls")).unwrap_or_default().lines().map(str::to_owned).collect()
    }

    fn calls_to(&self, what: &str) -> usize {
        self.calls().iter().filter(|call| call.contains(what)).count()
    }
}

impl Fixture {
    /// The task has the pull requests `numbers`, each already known to be the one GitHub has at its address.
    async fn registered_in_site(&mut self, numbers: &[u64]) {
        self.task("pr-task", true).await;
        for number in numbers {
            self.producer(false, json!({"kind":"register_pr", "task_id":"pr-task", "pr_id":format!("pr-{number}"), "host":"github.com",
                "repository":"owner/site", "number":number, "head":REGISTERED, "base":"main", "allowed_methods":["squash"]})).await;
            let known = alondra_engine_ports::github::pr_facts(&in_site(*number, REGISTERED)).unwrap().identity.unwrap();
            let pr = self.domain.state().unwrap().pull_requests.values().find(|pr| pr.number == *number).unwrap().clone();
            crate::pr_identity::identify(&*self.domain, &pr, "owner/site", crate::pr_identity::read_start(), Ok((Some(&known), REGISTERED)))
                .unwrap().expect("the pull request GitHub has at that address");
        }
    }

    fn delivered_heads(&self) -> Vec<String> {
        let state = self.domain.state().unwrap();
        let InteractionPayload::Delivery { targets, .. } = &state.interactions[&"pr-delivery".into()].payload else { panic!("a delivery") };
        targets.iter().map(|target| match target {
            DeliveryTarget::PullRequest { head, .. } => head.clone(),
            other => panic!("a pull request: {other:?}"),
        }).collect()
    }
}

// spec: github-reads/delivery-reads/one-read-for-every-check [unit]
#[tokio::test]
async fn http_a_final_delivery_of_two_pull_requests_of_one_repository_asks_github_once() {
    let mut fixture = Fixture::start().await;
    fixture.registered_in_site(&[7, 8]).await;
    let github = ScriptedGithub::new(&fixture);
    github.report(&[(7, PUSHED), (8, NEWER)], json!({}));

    let (status, body) = fixture.present_as_mcp(json!({"kind":"pull_request", "pr_id":"pr-7"})).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    let calls = github.calls();
    assert_eq!(calls.len(), 1, "the whole delivery asked GitHub:\n{}", calls.join("\n"));
    assert!(calls[0].contains("graphql") && calls[0].contains("p7:") && calls[0].contains("p8:"), "{}", calls[0]);
    let mut heads = fixture.delivered_heads();
    heads.sort();
    assert_eq!(heads, [PUSHED, NEWER], "each at the commit that read reported");
    fixture.finish().await;
}

// spec: github-reads/delivery-reads/branch-rules-asked-once [unit]
#[tokio::test]
async fn http_a_final_delivery_github_blocks_asks_for_each_rule_of_its_base_once() {
    let mut fixture = Fixture::start().await;
    fixture.registered_in_site(&[7]).await;
    let github = ScriptedGithub::new(&fixture);
    github.blocks();

    let (status, body) = fixture.present_as_mcp(json!({"kind":"pull_request", "pr_id":"pr-7"})).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    let asked = ["rules/branches/main", "protection", "rulesets/99", "graphql"].map(|what| github.calls_to(what));
    assert_eq!((asked, github.calls().len()), ([1, 1, 1, 1], 4), "the whole delivery asked GitHub:\n{}", github.calls().join("\n"));
    fixture.finish().await;
}

// spec: github-reads/delivery-reads/rule-the-plan-lacks-asked-once [unit]
#[tokio::test]
async fn http_a_final_delivery_asks_once_for_the_protection_the_plan_of_the_repository_lacks() {
    let mut fixture = Fixture::start().await;
    fixture.registered_in_site(&[7]).await;
    let github = ScriptedGithub::new(&fixture);
    github.protection("403 Forbidden");
    github.blocks();

    let (status, body) = fixture.present_as_mcp(json!({"kind":"pull_request", "pr_id":"pr-7"})).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(github.calls_to("protection"), 1, "{}", github.calls().join("\n"));
    fixture.finish().await;
}

// spec: github-reads/delivery-reads/nothing-read-before-counts [unit]
#[tokio::test]
async fn http_each_presentation_reads_github_anew_whatever_the_watcher_or_an_earlier_one_read() {
    let mut fixture = Fixture::start().await;
    fixture.registered_in_site(&[7]).await;
    let github = ScriptedGithub::new(&fixture);
    github.report(&[(7, REGISTERED)], json!({}));
    counted_as(Origin::Watcher, github.gh.observe_many("github.com", "owner/site", &[7])).await.unwrap();
    github.report(&[(7, PUSHED)], json!({"mergeable":"CONFLICTING", "mergeStateStatus":"DIRTY"}));

    let (status, refused) = fixture.present_as_mcp(json!({"kind":"pull_request", "pr_id":"pr-7"})).await;

    assert_eq!((status, refused["code"].as_str()), (StatusCode::CONFLICT, Some("pr_conflicts")), "{refused}");
    assert_eq!(fixture.domain.state().unwrap().pull_requests[&fixture.pr_id()].head, PUSHED, "judged on the commit pushed after the watcher read");
    assert_eq!(github.calls_to("graphql"), 2);
    github.report(&[(7, PUSHED)], json!({}));

    let (status, body) = fixture.present_as_mcp(json!({"kind":"pull_request", "pr_id":"pr-7"})).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(github.calls_to("graphql"), 3, "the second presentation reads GitHub again");
    assert_eq!(fixture.delivered_heads(), [PUSHED]);
    fixture.finish().await;
}
