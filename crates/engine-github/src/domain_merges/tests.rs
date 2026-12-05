use crate::domain_runtime::DomainRuntime;
use alondra_store_sqlite::AsSqlite as _;
use super::*;
use crate::domain_store::StoreError;
use alondra_github_gh::GhCli;
use alondra_domain_model::*;
use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;

pub(crate) const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

pub(crate) struct Home(crate::test_support::Directory);
impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn command(domain: &DomainRuntime, actor: Actor, id: &str, command: Command) {
    for (n, observation) in domain.state().unwrap().mergeable_observations(&command).into_iter().enumerate() {
        let seen = domain.state().unwrap();
        domain.execute(&Actor::System, &CommandEnvelope {
            protocol_version: PROTOCOL_VERSION, data_epoch: seen.data_epoch.clone(), command_id: format!("{}-merge-verdict-{n}", id).into(),
            expected_revision: seen.revision, command: observation,
        }, None, || Ok(())).unwrap();
    }
    let state = domain.state().unwrap();
    domain.execute(&actor, &CommandEnvelope {
        protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: id.into(),
        expected_revision: state.revision, command,
    }, None, || Ok(())).unwrap();
}

/// The task waits in Closing for its node; Alondra records it closed and the task is done.
pub(crate) fn end_node(domain: &DomainRuntime) {
    assert_eq!(task(domain), TaskState::Closing);
    command(domain, Actor::System, "node-end", Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: None });
}

pub(crate) fn user() -> Actor {
    Actor::User { user_id: "u".into() }
}

pub(crate) fn targets() -> Vec<DeliveryTarget> {
    vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: HEAD.into() }]
}

pub(crate) fn now() -> Merger {
    let mut merger = Merger::with(Duration::ZERO, Duration::from_secs(3600));
    merger.first_retry = Duration::ZERO;
    merger
}

/// A node's Task with its PR #7 presented as the final result, which GitHub reports open with
/// its checks passed.
pub(crate) fn presented(tag: &str, auto_merge: bool) -> (Home, Arc<DomainRuntime>, FakeGithub) {
    let (home, domain, github) = presented_unread(tag, auto_merge);
    observe_verdict(&domain, "pr", HEAD, MergeVerdict::mergeable());
    (home, domain, github)
}

/// `presented`, before Alondra has asked GitHub whether the PR can merge.
pub(crate) fn presented_unread(_tag: &str, auto_merge: bool) -> (Home, Arc<DomainRuntime>, FakeGithub) {
    let home = Home(crate::test_support::Directory::new());
    std::fs::create_dir(&home.0).unwrap();
    let domain = Arc::new(crate::unwired(&home.0).unwrap());
    command(&domain, Actor::System, "agent", Command::RegisterAgent { agent_id: "a".into(), name: "A".into(), at: 0 });
    command(&domain, user(), "request", Command::CreateRequest { request_id: "r".into(), body: "Work".into(), auto_merge, maintenance: false, message: false });
    command(&domain, Actor::Orchestrator { generation: 0 }, "task", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: "t".into(), request_id: "r".into(), title: "Task".into(), agent_id: Some("a".into()),
        review_prs: true, dependencies: BTreeSet::new(), stack: None,
        launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
    });
    command(&domain, Actor::Agent { agent_id: "a".into() }, "pr", Command::RegisterPr {
        task_id: "t".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "owner/repo".into(),
        number: 7, head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash, MergeMethod::Merge], branch: None,
    });
    command(&domain, Actor::System, "checked", Command::ObservePrAddress { pr_id: "pr".into(),
        read: alondra_domain_model::PrRead::Address { repository: "owner/repo".into() }, read_started_at: 1_000,
        verdict: alondra_domain_model::PrAddressVerdict::Confirmed { key: fake_key(7), locator: alondra_domain_model::ProviderLocator("PR_7".into()),
            current_repository: "owner/repo".into(), branch: None } });
    command(&domain, Actor::Agent { agent_id: "a".into() }, "present", Command::PresentResult {
        checklist: Vec::new(),
        attachments: vec![], task_id: "t".into(), interaction_id: "d".into(), body: "Ready".into(),
        targets: targets(), is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the result", &[], true),
    });
    let github = FakeGithub::new();
    github.open(7, HEAD, Checks::Passed);
    (home, domain, github)
}

pub(crate) fn observe_verdict(domain: &DomainRuntime, pr: &str, head: &str, verdict: MergeVerdict) {
    command(domain, Actor::System, &format!("verdict-{pr}-{}", head.len() + domain.state().unwrap().revision as usize),
        Command::ObserveMergeVerdict { pr_id: pr.into(), head: head.into(), verdict });
}

pub(crate) fn accept(domain: &DomainRuntime) {
    command(domain, user(), "accept", Command::AcceptDelivery { presentation_id: "d".into(), targets: targets() });
}

pub(crate) fn told(domain: &DomainRuntime) -> Vec<String> {
    domain.store.lock().unwrap().pending_messages().unwrap().into_iter()
        .filter(|message| message.agent_id.as_deref() == Some("a")).map(|message| message.message).collect()
}

pub(crate) fn task(domain: &DomainRuntime) -> TaskState {
    domain.state().unwrap().tasks[&TaskId::from("t")].state
}

pub(crate) fn feedback(domain: &DomainRuntime) -> Vec<String> {
    match &domain.state().unwrap().interactions[&InteractionId::from("d")].payload {
        InteractionPayload::Delivery { feedback, .. } => feedback.iter().map(|f| f.body.clone()).collect(),
        _ => vec![],
    }
}

pub(crate) fn accepted(domain: &DomainRuntime) -> bool {
    matches!(&domain.state().unwrap().interactions[&InteractionId::from("d")].payload,
        InteractionPayload::Delivery { acceptance: Some(a), .. } if a.valid)
}

pub(crate) fn problems(domain: &DomainRuntime) -> Vec<Interaction> {
    domain.state().unwrap().interactions.values().cloned().filter(|card| card.card.kind == CardKind::Problem).collect()
}

#[tokio::test]
async fn an_accepted_delivery_is_merged_by_alondra_and_the_node_is_only_asked_to_clean_up() {
    let (_home, domain, github) = presented("accept", false);
    let mut merger = now();
    assert!(!merger.merge_due(&*domain, &github).await.unwrap());
    assert!(github.merged.lock().unwrap().is_empty(), "nothing is merged before the user accepts");
    accept(&domain);
    assert_eq!(task(&domain), TaskState::WaitingDependency, "accepted, waiting for Alondra's merge");
    merger.merge_due(&*domain, &github).await.unwrap();
    assert_eq!(*github.merged.lock().unwrap(), vec![(7, HEAD.to_owned(), MergeMethod::Squash)]);
    let state = domain.state().unwrap();
    assert_eq!(state.pull_requests[&PrId::from("pr")].merged_head.as_deref(), Some(HEAD));
    assert_eq!(state.merge_authorizations.values().next().unwrap().attempt, MergeAttemptState::Confirmed);
    end_node(&domain);
    assert_eq!(task(&domain), TaskState::Done);
    assert_eq!(told(&domain), vec![cleanup_request("Task", &"t".into(), &[])]);
    merger.merge_due(&*domain, &github).await.unwrap();
    assert_eq!(github.merged.lock().unwrap().len(), 1, "a merged PR is not merged again");
}

#[tokio::test]
async fn the_users_merge_button_is_merged_with_the_method_they_chose() {
    let (_home, domain, github) = presented("authorize", false);
    command(&domain, user(), "authorize", Command::AuthorizeMerge { authorization_id: "auth".into(),
        presentation_id: "d".into(), pr_id: "pr".into(), expected_head: HEAD.into(), method: MergeMethod::Merge, despite_pending_message: false });
    now().merge_due(&*domain, &github).await.unwrap();
    assert_eq!(*github.merged.lock().unwrap(), vec![(7, HEAD.to_owned(), MergeMethod::Merge)]);
    end_node(&domain);
    assert_eq!(task(&domain), TaskState::Done);
}

/// 2026-11-14 23:29: a plain message to the task arrived 0.6 s after the user pressed merge. The
/// merge goes ahead, and the task stays open for the message.
#[tokio::test]
async fn a_message_right_after_the_merge_button_is_merged_and_the_task_stays_for_the_message() {
    let (_home, domain, github) = presented("message-after-merge", false);
    command(&domain, user(), "authorize", Command::AuthorizeMerge { authorization_id: "auth".into(),
        presentation_id: "d".into(), pr_id: "pr".into(), expected_head: HEAD.into(), method: MergeMethod::Squash, despite_pending_message: false });
    command(&domain, Actor::System, "message", Command::TellNode { task_id: "t".into(), text: "Rename the button too".into(), from_user: true, answers: None });
    now().merge_due(&*domain, &github).await.unwrap();
    assert_eq!(*github.merged.lock().unwrap(), vec![(7, HEAD.to_owned(), MergeMethod::Squash)], "the message does not take the merge back");
    let state = domain.state().unwrap();
    assert!(!state.tasks[&TaskId::from("t")].pending_user_inputs.is_empty(), "the message still waits for its answer");
    assert_ne!(task(&domain), TaskState::Done);
}

#[tokio::test]
async fn an_accepted_delivery_is_merged_with_the_method_set_in_settings() {
    let (_home, domain, github) = presented("accept-method", false);
    command(&domain, user(), "method", Command::SetMergeMethod { method: MergeMethod::Merge });
    accept(&domain);
    now().merge_due(&*domain, &github).await.unwrap();
    assert_eq!(*github.merged.lock().unwrap(), vec![(7, HEAD.to_owned(), MergeMethod::Merge)]);
}

#[tokio::test]
async fn auto_merge_uses_the_method_set_in_settings_or_the_first_the_repository_allows() {
    for (preferred, merged) in [(MergeMethod::Merge, MergeMethod::Merge), (MergeMethod::Rebase, MergeMethod::Squash)] {
        let (_home, domain, github) = presented("auto-method", true);
        command(&domain, user(), "method", Command::SetMergeMethod { method: preferred });
        now().merge_due(&*domain, &github).await.unwrap();
        assert_eq!(*github.merged.lock().unwrap(), vec![(7, HEAD.to_owned(), merged)], "preferred {preferred:?}, allowed squash and merge");
    }
}

#[tokio::test]
async fn auto_merge_claims_durably_and_merges_without_waiting_for_checks_nothing_requires() {
    let (_home, domain, github) = presented("auto", true);
    github.open(7, HEAD, Checks::Pending);
    let mut merger = now();
    assert!(!merger.merge_due(&*domain, &github).await.unwrap(), "running checks hold nothing back");
    assert_eq!(*github.merged.lock().unwrap(), vec![(7, HEAD.to_owned(), MergeMethod::Squash)]);
    let state = domain.state().unwrap();
    let authorization = state.merge_authorizations.values().next().unwrap();
    assert_eq!((authorization.user_id.as_str(), authorization.attempt), (Feedback::ALONDRA, MergeAttemptState::Confirmed));
    assert!(state.pull_requests[&PrId::from("pr")].review.as_ref().unwrap().decisions.is_empty(), "no review is made up");
    end_node(&domain);
    assert_eq!(task(&domain), TaskState::Done);
    assert_eq!(told(&domain), vec![cleanup_request("Task", &"t".into(), &[])]);
}

/// PR #765 was accepted and never merged: its task waited on another one only to commit, and
/// every merge step was refused with dependency_not_done.
#[tokio::test]
async fn a_task_that_waited_on_another_to_start_has_its_accepted_pr_merged() {
    let (_home, domain, github) = presented("waited", false);
    command(&domain, user(), "title", Command::TitleRequest { request_id: "r".into(), title: "Work".into() });
    command(&domain, Actor::Orchestrator { generation: 0 }, "fix", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: "fix".into(), request_id: "r".into(), title: "Fix main".into(), agent_id: None,
        review_prs: false, dependencies: BTreeSet::new(), stack: None,
        launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
    });
    command(&domain, Actor::Orchestrator { generation: 0 }, "wait", Command::SetDependencies {
        task_id: "t".into(), dependencies: BTreeSet::from(["fix".into()]), stack: None, reason: None,});
    accept(&domain);
    now().merge_due(&*domain, &github).await.unwrap();
    assert_eq!(*github.merged.lock().unwrap(), vec![(7, HEAD.to_owned(), MergeMethod::Squash)]);
    end_node(&domain);
    assert_eq!(task(&domain), TaskState::Done);
}

#[tokio::test]
async fn an_auto_merge_waits_for_the_task_that_reviews_it_and_merges_once_it_approves() {
    let (_home, domain, github) = presented("reviewed", true);
    let reviewer = || Actor::Agent { agent_id: "rev".into() };
    command(&domain, Actor::System, "reviewer-agent", Command::RegisterAgent { agent_id: "rev".into(), name: "Reviewer".into(), at: 0 });
    command(&domain, user(), "title", Command::TitleRequest { request_id: "r".into(), title: "Work".into() });
    command(&domain, Actor::Orchestrator { generation: 0 }, "reviewer", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: "review".into(), request_id: "r".into(), title: "Review".into(), agent_id: Some("rev".into()),
        review_prs: false, dependencies: BTreeSet::new(), stack: None,
        launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
    });
    command(&domain, user(), "relations", Command::SetRelations {
        task_id: "review".into(), delivered_dependencies: BTreeSet::from(["t".into()]), blocks: BTreeSet::from(["t".into()]),
    });
    command(&domain, reviewer(), "start", Command::StartTask { task_id: "review".into() });
    command(&domain, reviewer(), "present-review", Command::PresentResult {
        checklist: Vec::new(),
        attachments: vec![], task_id: "review".into(), interaction_id: "rd".into(), body: "Looked at it".into(),
        targets: vec![DeliveryTarget::Text { text: "The review".into() }], is_final: true,
        nothing_to_review: false,
        card: CardSpec::delivery("Review the result", &[], true),
    });
    let mut merger = now();
    assert!(!merger.merge_due(&*domain, &github).await.unwrap());
    assert!(github.merged.lock().unwrap().is_empty(), "nothing is merged while its review is open");
    assert!(domain.state().unwrap().merge_authorizations.is_empty());
    command(&domain, reviewer(), "approve", Command::RecordVerdict {
        task_id: "review".into(), presentation_id: "rd".into(), verdict: Verdict::Approved { summary: "fine".into(), open_issues: false, serious_findings: 0 },
    });
    merger.merge_due(&*domain, &github).await.unwrap();
    assert_eq!(*github.merged.lock().unwrap(), vec![(7, HEAD.to_owned(), MergeMethod::Squash)], "approved: auto-merge goes ahead");
}

#[tokio::test]
async fn an_auto_merge_goes_through_the_claims_checks() {
    let (_home, domain, github) = presented("auto-base", true);
    github.statuses.lock().unwrap().insert(7, Ok(Status { state: PrState::Open, head: HEAD.into(), head_ref: String::new(), base: "develop".into(), checks: Checks::Passed, passed: BTreeSet::new(), merge_state: MergeState::Clean, review_required: false, identity: None }));
    assert!(now().merge_due(&*domain, &github).await.unwrap());
    assert!(github.merged.lock().unwrap().is_empty(), "GitHub's base differs from the registered one: the claim refuses");
    assert_eq!(domain.state().unwrap().merge_authorizations.values().next().unwrap().attempt, MergeAttemptState::Unclaimed);
}

#[tokio::test]
async fn feedback_given_while_alondra_reads_github_stops_the_merge() {
    let (_home, domain, github) = presented("raced", false);
    accept(&domain);
    let racing = domain.clone();
    *github.on_read.lock().unwrap() = Some(Box::new(move || command(&racing, user(), "changes", Command::SubmitFeedback { merge_failure: None,
        attachments: vec![], presentation_id: "d".into(), targets: targets(), body: "One more fix".into(), instruction: Instruction::Changes,
    })));
    now().merge_due(&*domain, &github).await.unwrap();
    assert!(github.merged.lock().unwrap().is_empty());
    assert_eq!(task(&domain), TaskState::Running);
}

#[tokio::test]
async fn an_open_reply_request_blocks_auto_merge_before_and_during_github_reads() {
    for during_read in [false, true] {
        let (_home, domain, github) = presented("open-reply", true);
        let reply = |domain: &DomainRuntime| command(domain, user(), "reply", Command::CreateCardReply {
            request_id: "reply-request".into(), interaction_id: "d".into(), body: "Explain this change before it merges".into(), auto_merge: false,
        });
        if during_read {
            let racing = domain.clone();
            *github.on_read.lock().unwrap() = Some(Box::new(move || reply(&racing)));
        } else {
            reply(&domain);
        }
        now().merge_due(&*domain, &github).await.unwrap();
        assert!(github.merged.lock().unwrap().is_empty(), "an unanswered reply prevents an automatic merge");
        assert!(!accepted(&domain));
        assert!(!domain.state().unwrap().finished(&domain.state().unwrap().tasks[&TaskId::from("t")]));
    }
}

#[tokio::test]
async fn a_cancel_after_alondra_claimed_the_merge_stops_it() {
    let (_home, domain, github) = presented("cancelled", false);
    github.merges.lock().unwrap().insert(7, Err("Required status check \"build\" is expected.".into()));
    accept(&domain);
    let mut merger = now();
    merger.merge_due(&*domain, &github).await.unwrap();
    assert_eq!(domain.state().unwrap().merge_authorizations.values().next().unwrap().attempt, MergeAttemptState::Claimed);
    github.merges.lock().unwrap().remove(&7);
    let racing = domain.clone();
    *github.on_read.lock().unwrap() = Some(Box::new(move || command(&racing, user(), "cancel", Command::CancelTask { task_id: "t".into(), reason: None })));
    merger.merge_due(&*domain, &github).await.unwrap();
    assert!(github.merged.lock().unwrap().is_empty(), "the delivery is read again right before merging");
}

/// A repo with no CI and no required checks: GitHub says CLEAN and nothing is waited for.
#[tokio::test]
async fn no_required_checks_and_a_clean_pr_merge_at_once() {
    let (_home, domain, github) = presented("no-checks", true);
    github.open(7, HEAD, Checks::None);
    assert!(!now().merge_due(&*domain, &github).await.unwrap(), "nothing waits");
    assert_eq!(github.merged.lock().unwrap().len(), 1);
    assert!(!github.calls.lock().unwrap().iter().any(|call| call.starts_with("required")), "CLEAN needs no look at the rules");
}

#[tokio::test]
async fn pending_required_checks_that_have_not_reported_make_it_wait() {
    let (_home, domain, github) = presented("required-pending", true);
    github.open_blocked(7, HEAD, Checks::None);
    github.required.lock().unwrap().insert(7, Ok(vec!["build".into()]));
    assert!(now().merge_due(&*domain, &github).await.unwrap());
    assert!(github.merged.lock().unwrap().is_empty());
    assert!(!github.calls.lock().unwrap().iter().any(|call| call.starts_with("merge")), "merge is not even tried");
}

#[tokio::test]
async fn a_running_check_nothing_requires_does_not_hold_the_merge_but_a_required_one_does() {
    let (_home, domain, github) = presented("running-required", true);
    github.open(7, HEAD, Checks::Pending);
    assert!(!now().merge_due(&*domain, &github).await.unwrap(), "a running check the repository does not require waits for nothing");
    assert_eq!(github.merged.lock().unwrap().len(), 1);

    let (_home, domain, github) = presented("running-required", true);
    github.open_blocked(7, HEAD, Checks::Pending);
    github.required.lock().unwrap().insert(7, Ok(vec!["build".into()]));
    let mut merger = now();
    assert!(merger.merge_due(&*domain, &github).await.unwrap(), "it waits for the check the repository requires");
    assert!(!github.calls.lock().unwrap().iter().any(|call| call.starts_with("merge")), "merge is not even tried");
    assert!(feedback(&domain).is_empty());
    github.open(7, HEAD, Checks::Passed);
    github.statuses.lock().unwrap().get_mut(&7).unwrap().as_mut().unwrap().passed.insert("build".into());
    assert!(!merger.merge_due(&*domain, &github).await.unwrap());
    assert_eq!(github.merged.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn blocked_without_required_checks_is_left_to_githubs_answer() {
    let (_home, domain, github) = presented("blocked-other", true);
    github.open_blocked(7, HEAD, Checks::None);
    github.merges.lock().unwrap().insert(7, Err("Pull request #7 is not mergeable: the base branch policy prohibits the merge. A review is required".into()));
    let mut merger = Merger::with(Duration::from_secs(3600), Duration::from_secs(3600));
    merger.merge_due(&*domain, &github).await.unwrap();
    assert!(github.calls.lock().unwrap().iter().any(|call| call == "merge 7"), "no required check holds it, so the merge is tried");
}

#[tokio::test]
async fn rules_github_does_not_answer_make_it_wait_instead_of_merging_blind() {
    let (_home, domain, github) = presented("rules-unreadable", true);
    github.open_blocked(7, HEAD, Checks::None);
    github.required.lock().unwrap().insert(7, Err("error connecting to api.github.com".into()));
    assert!(now().merge_due(&*domain, &github).await.unwrap());
    assert!(github.merged.lock().unwrap().is_empty());
}

/// A `gh` that answers like GitHub does for a private repository without a paid plan: no
/// rulesets, and a 403 for the classic branch protection. `view` is its answer to `gh pr view`
/// until `gh pr merge` runs; after that the PR reads as merged.
fn private_repo_gh(home: &Home, view: &str) -> (GhCli, std::path::PathBuf) {
    let program = home.0.join("gh");
    let log = home.0.join("calls");
    let merged = home.0.join("merged");
    std::fs::write(&program, format!(r#"#!/bin/sh
printf '%s\n' "$*" >> {log}
case "$*" in
  *protection*) printf 'HTTP/2.0 403 Forbidden\r\nX-Ratelimit-Remaining: 4999\r\n\r\n{{"message":"Upgrade to GitHub Pro"}}'
    echo 'gh: Upgrade to GitHub Pro or make this repository public to enable this feature. (HTTP 403)' >&2; exit 1;;
  *rules/branches*) printf 'HTTP/2.0 200 OK\r\n\r\n[]';;
  *isDraft*) echo false;;
  *"pr merge"*) touch {merged};;
  *statusCheckRollup*) if [ -f {merged} ]; then printf '%s' '{{"fullDatabaseId":"7","id":"PR_7","url":"https://github.com/owner/repo/pull/7","headRefName":"work","state":"MERGED","headRefOid":"{HEAD}","baseRefName":"main","statusCheckRollup":[]}}'; else printf '%s' '{view}'; fi;;
esac
"#, log = log.display(), merged = merged.display())).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    (GhCli::at(program).without_limits(), log)
}

fn private_repo_pr(home: &Home, merge_state: &str, mergeable: &str) -> (GhCli, std::path::PathBuf) {
    private_repo_gh(home, &format!(r#"{{"fullDatabaseId":"7","id":"PR_7","url":"https://github.com/owner/repo/pull/7","headRefName":"work","state":"OPEN","headRefOid":"{HEAD}","baseRefName":"main","statusCheckRollup":[],"mergeable":"{mergeable}","mergeStateStatus":"{merge_state}"}}"#))
}

#[tokio::test]
async fn an_accepted_pr_is_not_closing_until_github_says_it_is_merged() {
    let (_home, domain, github) = presented("closing-after-merge", false);
    github.open_blocked(7, HEAD, Checks::Pending);
    github.required.lock().unwrap().insert(7, Ok(vec!["build".into()]));
    accept(&domain);
    let mut merger = now();
    assert!(merger.merge_due(&*domain, &github).await.unwrap(), "the merge waits for the check the repository requires");
    assert_ne!(task(&domain), TaskState::Closing, "accepted is not merged");
    let state = domain.state().unwrap();
    assert_eq!(state.attention(&state.tasks[&TaskId::from("t")]), Attention::Wait(WaitReason::Merging { pr: 7 }));
    github.open(7, HEAD, Checks::Passed);
    merger.merge_due(&*domain, &github).await.unwrap();
    assert_eq!(task(&domain), TaskState::Closing, "GitHub confirmed the merge");
}

/// The #778 case: accepted while it conflicted with #772, with no checks run and the base's
/// branch protection unreadable (403).
#[tokio::test]
async fn a_conflicting_pr_goes_back_to_its_node_to_resolve_conflicts_with_main() {
    for (merge_state, mergeable) in [("DIRTY", "CONFLICTING"), ("DIRTY", "UNKNOWN"), ("UNKNOWN", "CONFLICTING")] {
        let (home, domain, _) = presented("conflicting", false);
        let (gh, log) = private_repo_pr(&home, merge_state, mergeable);
        accept(&domain);
        let mut merger = Merger::with(Duration::from_secs(3600), Duration::from_secs(3600));
        assert!(!merger.merge_due(&*domain, &gh).await.unwrap(), "nothing is left waiting ({merge_state}, {mergeable})");
        assert_eq!(task(&domain), TaskState::Running, "the node resolves the conflicts");
        let feedback = feedback(&domain);
        assert!(feedback.len() == 1 && feedback[0].contains("conflicts with main: rebase its branch on main"), "{feedback:?}");
        merger.merge_due(&*domain, &gh).await.unwrap();
        let calls = std::fs::read_to_string(&log).unwrap();
        assert!(!calls.contains("pr merge") && !calls.contains("protection"), "{calls}");
        assert_eq!(self::feedback(&domain).len(), 1, "handed back once");
    }
}

#[tokio::test]
async fn branch_protection_github_refuses_to_show_counts_as_no_required_checks() {
    let home = Home(crate::test_support::Directory::new());
    std::fs::create_dir(&home.0).unwrap();
    let (gh, _) = private_repo_gh(&home, "{}");
    let pr = PullRequest { id: "pr".into(), task_id: "t".into(), host: "github".into(), repository: "owner/repo".into(),
        number: 7, head: HEAD.into(), base: "main".into(), state: PrState::Open, merged_head: None,
        allowed_methods: vec![MergeMethod::Squash], review: None, aliases: Default::default(), address_read_at: 0, identity: Default::default(), tracking: Default::default(), missing: None, relocation_asked_at: None, branch: None, };
    assert_eq!(gh.required_checks(&pr, "main").await, Ok(vec![]));
}

/// A blocked PR with no checks in a private repository without a paid plan: the 403 on its
/// branch protection does not hold the merge, which is decided on the first pass.
#[tokio::test]
async fn a_403_on_branch_protection_is_decided_by_the_merge_state_and_never_retried() {
    let (home, domain, _) = presented("protection-403", false);
    let (gh, log) = private_repo_pr(&home, "BLOCKED", "MERGEABLE");
    accept(&domain);
    let mut merger = Merger::with(Duration::from_secs(3600), Duration::from_secs(3600));
    assert!(!merger.merge_due(&*domain, &gh).await.unwrap(), "nothing is left waiting");
    assert_eq!(domain.state().unwrap().pull_requests[&PrId::from("pr")].state, PrState::Merged);
    assert_eq!(task(&domain), TaskState::Closing);
    let calls = std::fs::read_to_string(&log).unwrap();
    assert_eq!(calls.matches("protection").count(), 1, "{calls}");
}

/// The #744 sequence: accepted (Alondra waits on the checks), then Merge pressed again with another
/// method. The press must be looked at at once, not after the wait the first one left behind.
#[tokio::test]
async fn pressing_merge_again_while_the_checks_wait_is_acted_on_at_once() {
    let (_home, domain, github) = presented("pressed", false);
    github.open_blocked(7, HEAD, Checks::Pending);
    github.required.lock().unwrap().insert(7, Ok(vec!["build".into()]));
    accept(&domain);
    assert_eq!(task(&domain), TaskState::WaitingDependency);
    let mut merger = Merger::with(Duration::from_secs(3600), Duration::from_secs(3600));
    assert!(merger.merge_due(&*domain, &github).await.unwrap(), "the required check is pending: Alondra waits");
    github.open(7, HEAD, Checks::Passed);
    assert!(merger.merge_due(&*domain, &github).await.unwrap(), "the same authorization waits out its poll");
    assert!(github.merged.lock().unwrap().is_empty());
    command(&domain, user(), "again", Command::AuthorizeMerge { authorization_id: "again".into(),
        presentation_id: "d".into(), pr_id: "pr".into(), expected_head: HEAD.into(), method: MergeMethod::Merge, despite_pending_message: false });
    merger.merge_due(&*domain, &github).await.unwrap();
    assert_eq!(*github.merged.lock().unwrap(), vec![(7, HEAD.to_owned(), MergeMethod::Merge)],
        "the new press merges with its method without waiting for the next poll");
    merger.merge_due(&*domain, &github).await.unwrap();
    assert_eq!(merger.tracked(), 0, "and nothing is left behind once it is merged");
}

#[tokio::test]
async fn a_restarted_merger_picks_up_an_authorization_it_never_saw() {
    let (_home, domain, github) = presented("restart", false);
    accept(&domain);
    now().merge_due(&*domain, &github).await.unwrap();
    assert_eq!(github.merged.lock().unwrap().len(), 1, "a fresh merger needs nothing but the domain to merge what was authorized");
}

#[tokio::test]
async fn github_waiting_for_required_checks_keeps_the_acceptance() {
    let (_home, domain, github) = presented("required", false);
    github.open_blocked(7, HEAD, Checks::Passed);
    github.required.lock().unwrap().insert(7, Ok(vec!["build".into()]));
    github.merges.lock().unwrap().insert(7, Err("Pull request #7 is not mergeable: Required status check \"build\" is expected.".into()));
    accept(&domain);
    let mut merger = now();
    assert!(merger.merge_due(&*domain, &github).await.unwrap());
    assert!(merger.merge_due(&*domain, &github).await.unwrap());
    assert!(feedback(&domain).is_empty() && accepted(&domain));
    assert_eq!(task(&domain), TaskState::WaitingDependency);
    github.merges.lock().unwrap().remove(&7);
    merger.merge_due(&*domain, &github).await.unwrap();
    end_node(&domain);
    assert_eq!(task(&domain), TaskState::Done, "Alondra's own claim carries on after a restart-free wait");
}

#[tokio::test]
async fn a_merge_queue_is_waited_on_and_only_githubs_merged_counts() {
    let (_home, domain, github) = presented("queue", false);
    github.queue.lock().unwrap().insert(7, true);
    accept(&domain);
    let mut merger = now();
    assert!(merger.merge_due(&*domain, &github).await.unwrap());
    assert_eq!(github.merged.lock().unwrap().len(), 1);
    assert_eq!(domain.state().unwrap().pull_requests[&PrId::from("pr")].state, PrState::Open, "queued is not merged");
    assert!(merger.merge_due(&*domain, &github).await.unwrap());
    assert_eq!(github.merged.lock().unwrap().len(), 1, "a queued PR is not merged again");
    github.statuses.lock().unwrap().get_mut(&7).unwrap().as_mut().unwrap().state = PrState::Merged;
    merger.merge_due(&*domain, &github).await.unwrap();
    end_node(&domain);
    assert_eq!(task(&domain), TaskState::Done);
}

#[tokio::test]
async fn a_pr_the_merge_queue_drops_goes_back_to_the_node() {
    let (_home, domain, github) = presented("dropped", false);
    github.queue.lock().unwrap().insert(7, true);
    accept(&domain);
    let mut merger = now();
    merger.merge_due(&*domain, &github).await.unwrap();
    github.queue.lock().unwrap().insert(7, false);
    merger.merge_due(&*domain, &github).await.unwrap();
    assert_eq!(task(&domain), TaskState::Running);
    assert!(feedback(&domain)[0].contains("GitHub's merge queue removed it"), "{:?}", feedback(&domain));
}

#[tokio::test]
async fn a_pr_the_queue_merges_while_alondra_checks_it_is_recorded_not_handed_back() {
    let (_home, domain, github) = presented("queue-race", false);
    github.queue.lock().unwrap().insert(7, true);
    accept(&domain);
    let mut merger = now();
    merger.merge_due(&*domain, &github).await.unwrap();
    github.merged_by_queue.lock().unwrap().insert(7);
    merger.merge_due(&*domain, &github).await.unwrap();
    assert!(feedback(&domain).is_empty(), "{:?}", feedback(&domain));
    end_node(&domain);
    assert_eq!(task(&domain), TaskState::Done);
}

#[tokio::test]
async fn a_merge_refused_for_access_raises_one_card_while_reads_work_until_a_merge_succeeds() {
    let (_home, domain, github) = presented("no-access", false);
    github.merges.lock().unwrap().insert(7, Err("GraphQL: must have admin rights to Repository. (mergePullRequest)".into()));
    github.no_access.lock().unwrap().insert(7);
    accept(&domain);
    let mut merger = now();
    for _ in 0..2 {
        merger.merge_due(&*domain, &github).await.unwrap();
    }
    assert!(problems(&domain).is_empty());
    merger.merge_due(&*domain, &github).await.unwrap();
    merger.merge_due(&*domain, &github).await.unwrap();
    let raised = problems(&domain);
    assert_eq!(raised.len(), 1, "the successful reads in between do not clear it");
    assert!(raised[0].card.effective_title().starts_with("Alondra can't merge PR #7: GraphQL: must have admin rights"), "{}", raised[0].card.effective_title());
    assert!(!raised[0].withdrawn);
    assert_eq!(task(&domain), TaskState::WaitingDependency, "not handed back: only the user can grant access");
    github.merges.lock().unwrap().remove(&7);
    merger.merge_due(&*domain, &github).await.unwrap();
    assert!(problems(&domain).iter().all(|card| card.withdrawn));
    end_node(&domain);
    assert_eq!(task(&domain), TaskState::Done);
}

#[tokio::test]
async fn cards_and_state_go_once_the_pr_is_no_longer_due() {
    let (_home, domain, github) = presented("leaves", true);
    github.open(7, HEAD, Checks::ActionRequired(vec!["deploy".into()]));
    let mut merger = now();
    merger.merge_due(&*domain, &github).await.unwrap();
    assert_eq!(problems(&domain).iter().filter(|card| !card.withdrawn).count(), 1);
    command(&domain, user(), "cancel", Command::CancelTask { task_id: "t".into(), reason: None });
    merger.merge_due(&*domain, &github).await.unwrap();
    assert!(problems(&domain).iter().all(|card| card.withdrawn), "a cancelled task keeps no card");
    assert_eq!(merger.tracked(), 0);
}

#[tokio::test]
async fn failing_checks_go_back_once_and_cancelled_or_skipped_ones_do_not() {
    let (_home, domain, github) = presented("auto-red", true);
    github.open(7, HEAD, Checks::Failed(vec!["lint".into()]));
    github.verdicts.lock().unwrap().insert(7, Ok(blocked(vec![MergeBlocker::RequiredCheckFailing { name: "lint".into() }])));
    let mut merger = now();
    merger.merge_due(&*domain, &github).await.unwrap();
    merger.merge_due(&*domain, &github).await.unwrap();
    assert!(github.merged.lock().unwrap().is_empty());
    assert_eq!(task(&domain), TaskState::Running);
    let feedback = feedback(&domain);
    assert_eq!(feedback.len(), 1, "{feedback:?}");
    assert_eq!(domain.state().unwrap().task_merge_failure(&"t".into()), Some((7, "its checks failed (lint)".into())), "the hand-back says which merge failed");
    assert_eq!(told(&domain), feedback, "the node gets the reason as it is");
}

#[tokio::test]
async fn checks_that_need_someone_on_github_raise_one_card_and_wait() {
    let (_home, domain, github) = presented("action", true);
    github.open(7, HEAD, Checks::ActionRequired(vec!["deploy".into()]));
    let mut merger = now();
    assert!(merger.merge_due(&*domain, &github).await.unwrap());
    assert!(merger.merge_due(&*domain, &github).await.unwrap());
    let raised = problems(&domain);
    assert_eq!(raised.len(), 1);
    assert_eq!(raised[0].card.effective_title(), "Act on the checks of PR #7 on GitHub");
    assert_eq!(task(&domain), TaskState::ForYourReview, "not handed back");
    github.open(7, HEAD, Checks::Passed);
    merger.merge_due(&*domain, &github).await.unwrap();
    assert!(problems(&domain).iter().all(|card| card.withdrawn));
    end_node(&domain);
    assert_eq!(task(&domain), TaskState::Done);
}

#[tokio::test]
async fn a_merge_github_refuses_hands_the_task_back_with_the_reason() {
    let (_home, domain, github) = presented("refused", false);
    github.merges.lock().unwrap().insert(7, Err("Pull request owner/repo#7 is not mergeable: the merge commit cannot be cleanly created".into()));
    github.refused_as.lock().unwrap().insert(7, MergeState::Conflicting);
    accept(&domain);
    let mut merger = now();
    merger.merge_due(&*domain, &github).await.unwrap();
    assert_eq!(task(&domain), TaskState::Running, "the node fixes it");
    assert_eq!(domain.state().unwrap().merge_authorizations.values().next().unwrap().attempt, MergeAttemptState::Failed);
    let feedback = feedback(&domain);
    assert!(feedback[0].contains("the merge commit cannot be cleanly created") && feedback[0].contains("present the result again"),
        "{feedback:?}");
    merger.merge_due(&*domain, &github).await.unwrap();
    assert_eq!(self::feedback(&domain).len(), 1, "a handed back delivery is not retried");
}

#[tokio::test]
async fn a_pr_github_says_is_already_merged_is_recorded_not_handed_back() {
    let (_home, domain, github) = presented("already", false);
    github.merges.lock().unwrap().insert(7, Err("Pull request owner/repo#7 was already merged".into()));
    accept(&domain);
    let mut merger = now();
    merger.merge_due(&*domain, &github).await.unwrap();
    github.statuses.lock().unwrap().get_mut(&7).unwrap().as_mut().unwrap().state = PrState::Merged;
    merger.merge_due(&*domain, &github).await.unwrap();
    assert!(feedback(&domain).is_empty());
    end_node(&domain);
    assert_eq!(task(&domain), TaskState::Done);
}

const SOMETHING_WENT_WRONG: &str =
    "GraphQL: Something went wrong while executing your query. This may be the result of a timeout, or it could be a GitHub bug.";

/// A `gh` that reports PR #7 open at `HEAD` with its checks passed, and whose `gh pr merge` fails
/// with `error` its first `failures` times, then merges it. Returns it and the file each merge
/// try is logged to.
fn scripted_gh(home: &Home, failures: u32, error: &str) -> (GhCli, std::path::PathBuf) {
    refusing_gh(home, failures, error, "CLEAN")
}

/// [`scripted_gh`] whose PR reads as `refused` (its `mergeStateStatus`) after a failed try.
fn refusing_gh(home: &Home, failures: u32, error: &str, refused: &str) -> (GhCli, std::path::PathBuf) {
    let program = home.0.join("gh");
    let tries = home.0.join("merge-tries");
    let merged = home.0.join("merged");
    std::fs::write(&program, format!(r#"#!/bin/sh
case "$*" in
  *"pr merge"*)
    echo try >> '{tries}'
    if [ "$(wc -l < '{tries}')" -le {failures} ]; then echo '{error}' >&2; exit 1; fi
    touch '{merged}';;
  *isDraft*) echo false;;
  *statusCheckRollup*)
    state=OPEN; [ -e '{merged}' ] && state=MERGED
    merge_state=CLEAN; [ -e '{tries}' ] && merge_state={refused}
    printf '{{"fullDatabaseId":"7","id":"PR_7","url":"https://github.com/owner/repo/pull/7","headRefName":"work","state":"%s","headRefOid":"{HEAD}","baseRefName":"main","mergeStateStatus":"%s","statusCheckRollup":[{{"name":"build","status":"COMPLETED","conclusion":"SUCCESS"}}]}}' "$state" "$merge_state";;
esac
"#, tries = tries.display(), merged = merged.display())).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    (GhCli::at(program).without_limits(), tries)
}

fn tries(log: &std::path::Path) -> usize {
    std::fs::read_to_string(log).map_or(0, |log| log.lines().count())
}

#[tokio::test]
async fn a_merge_github_fails_on_its_side_is_retried_and_merged_without_the_node() {
    let (home, domain, _) = presented("transient-then-merged", false);
    let (gh, log) = scripted_gh(&home, 2, SOMETHING_WENT_WRONG);
    accept(&domain);
    let mut merger = now();
    for _ in 0..3 {
        merger.merge_due(&*domain, &gh).await.unwrap();
    }
    assert_eq!(tries(&log), 3);
    assert!(feedback(&domain).is_empty(), "{:?}", feedback(&domain));
    assert_eq!(domain.state().unwrap().pull_requests[&PrId::from("pr")].state, PrState::Merged);
    end_node(&domain);
    assert_eq!(task(&domain), TaskState::Done);
}

#[tokio::test]
async fn a_merge_github_keeps_failing_on_its_side_goes_back_after_the_last_try() {
    let (home, domain, _) = presented("transient-forever", false);
    let (gh, log) = scripted_gh(&home, u32::MAX, SOMETHING_WENT_WRONG);
    accept(&domain);
    let mut merger = now();
    for _ in 1..TRANSIENT_MERGE_TRIES {
        assert!(merger.merge_due(&*domain, &gh).await.unwrap());
    }
    assert_eq!(task(&domain), TaskState::WaitingDependency, "still Alondra's to merge");
    assert!(feedback(&domain).is_empty());
    merger.merge_due(&*domain, &gh).await.unwrap();
    assert_eq!(tries(&log), TRANSIENT_MERGE_TRIES as usize);
    assert_eq!(task(&domain), TaskState::Running);
    let feedback = feedback(&domain);
    assert!(feedback[0].contains("GitHub kept failing after 6 tries") && feedback[0].contains("Something went wrong"), "{feedback:?}");
    merger.merge_due(&*domain, &gh).await.unwrap();
    assert_eq!(tries(&log), TRANSIENT_MERGE_TRIES as usize, "a handed back delivery is not retried");
}

#[tokio::test]
async fn a_merge_github_refuses_goes_back_at_once_with_its_reason() {
    let (home, domain, _) = presented("refused-at-once", false);
    let (gh, log) = refusing_gh(&home, u32::MAX, "Pull request owner/repo#7 is not mergeable: the merge commit cannot be cleanly created.", "DIRTY");
    accept(&domain);
    now().merge_due(&*domain, &gh).await.unwrap();
    assert_eq!(tries(&log), 1);
    assert_eq!(task(&domain), TaskState::Running);
    assert!(feedback(&domain)[0].contains("the merge commit cannot be cleanly created"), "{:?}", feedback(&domain));
}

#[tokio::test]
async fn a_transient_merge_failure_waits_its_backoff_not_the_poll() {
    let (_home, domain, github) = presented("backoff", false);
    github.merges.lock().unwrap().insert(7, Err("HTTP 502: Bad Gateway (https://api.github.com/graphql)".into()));
    accept(&domain);
    let mut merger = Merger::with(Duration::from_secs(3600), Duration::from_secs(3600));
    merger.merge_due(&*domain, &github).await.unwrap();
    assert!(merger.pause() <= FIRST_MERGE_RETRY && merger.pause() > FIRST_MERGE_RETRY - Duration::from_secs(5), "{:?}", merger.pause());
    merger.merge_due(&*domain, &github).await.unwrap();
    assert_eq!(*github.calls.lock().unwrap(), ["merge 7"], "not tried again before its backoff");
}

#[test]
fn transient_merge_retries_double_from_thirty_seconds() {
    let waits: Vec<u64> = (1..TRANSIENT_MERGE_TRIES).map(|failures| merge_retry_wait(FIRST_MERGE_RETRY, failures).as_secs()).collect();
    assert_eq!(waits, [30, 60, 120, 240, 480]);
}

/// D-01: a rule violation whose words say «permission» is GitHub refusing this PR, not gh without
/// access: with the PR blocked and no required check pending it goes back to its node, without a card.
#[tokio::test]
async fn a_rule_violation_that_mentions_permission_goes_back_to_the_node_without_a_sign_in_card() {
    let (_home, domain, github) = presented("rule-violation", false);
    github.open_blocked(7, HEAD, Checks::None);
    github.merges.lock().unwrap().insert(7,
        Err("GraphQL: Repository rule violations found\n\nyou need permission to bypass the required reviews (mergePullRequest)".into()));
    accept(&domain);
    now().merge_due(&*domain, &github).await.unwrap();
    assert_eq!(task(&domain), TaskState::Running, "the node deals with the rule");
    assert!(feedback(&domain)[0].contains("Repository rule violations"), "{:?}", feedback(&domain));
    assert!(problems(&domain).is_empty(), "no card about gh's sign-in or access");
}

/// D-01: whatever gh wrote, a PR GitHub then reports merged is merged.
#[tokio::test]
async fn a_pr_github_reports_merged_after_a_failed_merge_is_recorded_whatever_gh_wrote() {
    let (_home, domain, github) = presented("merged-anyway", false);
    github.merges.lock().unwrap().insert(7, Err("unexpected wording from a newer gh".into()));
    github.merged_anyway.lock().unwrap().insert(7);
    accept(&domain);
    now().merge_due(&*domain, &github).await.unwrap();
    assert!(feedback(&domain).is_empty(), "{:?}", feedback(&domain));
    assert_eq!(domain.state().unwrap().pull_requests[&PrId::from("pr")].state, PrState::Merged);
    end_node(&domain);
    assert_eq!(task(&domain), TaskState::Done);
}

#[tokio::test]
async fn a_merge_gh_cannot_run_for_raises_the_card_and_keeps_the_acceptance() {
    for failure in [GhFailure::Exit(Some(4), "needs a sign-in".into()), GhFailure::Launch(std::io::ErrorKind::NotFound, "no gh".into())] {
        let (_home, domain, github) = presented("gh-cannot-run", false);
        github.merges.lock().unwrap().insert(7, Err(failure.clone()));
        accept(&domain);
        let mut merger = now();
        for _ in 0..NON_TRANSIENT_FAILURES_BEFORE_CARD {
            merger.merge_due(&*domain, &github).await.unwrap();
        }
        assert_eq!(problems(&domain).len(), 1, "{failure:?}");
        assert_eq!(task(&domain), TaskState::WaitingDependency, "{failure:?}");
        assert!(feedback(&domain).is_empty(), "{failure:?}");
    }
}

#[tokio::test]
async fn a_merge_gh_did_not_finish_is_tried_again() {
    let (_home, domain, github) = presented("timed-out", false);
    github.open_blocked(7, HEAD, Checks::Passed);
    github.merges.lock().unwrap().insert(7, Err(GhFailure::TimedOut("gh pr did not finish within 120 s".into())));
    accept(&domain);
    let mut merger = now();
    assert!(merger.merge_due(&*domain, &github).await.unwrap());
    assert!(feedback(&domain).is_empty());
    github.merges.lock().unwrap().remove(&7);
    merger.merge_due(&*domain, &github).await.unwrap();
    assert_eq!(domain.state().unwrap().pull_requests[&PrId::from("pr")].state, PrState::Merged);
}

/// A `gh` whose `gh api --include` answers the rulesets with `rules` and the classic branch
/// protection with `protection`, each a status line and headers.
fn api_gh(home: &Home, rules: &str, protection: &str) -> GhCli {
    let program = home.0.join("gh");
    std::fs::write(&program, format!(r#"#!/bin/sh
case "$*" in
  *protection*) printf '{protection}\r\n\r\n{{"message":"whatever GitHub says"}}'; exit 1;;
  *rules/branches*) printf '{rules}\r\n\r\n[]';;
esac
"#)).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    GhCli::at(program).without_limits()
}

/// D-14: the HTTP status GitHub answered decides whether a branch has rules, never gh's words.
#[tokio::test]
async fn required_checks_are_read_from_githubs_http_status_and_its_rate_limit() {
    let home = Home(crate::test_support::Directory::new());
    std::fs::create_dir(&home.0).unwrap();
    let pr = PullRequest { id: "pr".into(), task_id: "t".into(), host: "github".into(), repository: "owner/repo".into(),
        number: 7, head: HEAD.into(), base: "main".into(), state: PrState::Open, merged_head: None,
        allowed_methods: vec![MergeMethod::Squash], review: None, aliases: Default::default(), address_read_at: 0, identity: Default::default(), tracking: Default::default(), missing: None, relocation_asked_at: None, branch: None, };
    let none = api_gh(&home, "HTTP/2.0 200 OK", "HTTP/2.0 404 Not Found\\r\\nX-Ratelimit-Remaining: 4999");
    assert_eq!(none.required_checks(&pr, "main").await, Ok(vec![]));
    let limited = api_gh(&home, "HTTP/2.0 200 OK", "HTTP/2.0 403 Forbidden\\r\\nX-Ratelimit-Remaining: 0");
    assert!(matches!(limited.required_checks(&pr, "main").await, Err(GhFailure::RateLimited(..))), "a rate limit is not «no rules»");
    let failing = api_gh(&home, "HTTP/2.0 502 Bad Gateway", "HTTP/2.0 404 Not Found");
    assert!(matches!(failing.required_checks(&pr, "main").await, Err(GhFailure::Http(502, _))));
}

#[tokio::test]
async fn gh_that_cannot_work_raises_one_card_until_it_works_again() {
    let (_home, domain, github) = presented("logged-out", false);
    accept(&domain);
    github.statuses.lock().unwrap().insert(7, Err(GhFailure::Exit(Some(4), "To get started with GitHub CLI, please run:  gh auth login".into())));
    let mut merger = now();
    for _ in 0..2 {
        merger.merge_due(&*domain, &github).await.unwrap();
    }
    assert!(problems(&domain).is_empty());
    for _ in 0..3 {
        merger.merge_due(&*domain, &github).await.unwrap();
    }
    let raised = problems(&domain);
    assert_eq!(raised.len(), 1, "one card however long it fails");
    assert!(raised[0].card.effective_title().starts_with("Alondra can't merge PR #7: To get started"), "{}", raised[0].card.effective_title());
    assert_eq!(raised[0].scope, Scope::Task { task_id: "t".into() });
    assert_eq!(task(&domain), TaskState::WaitingDependency, "the acceptance stands");
    github.open(7, HEAD, Checks::Passed);
    merger.merge_due(&*domain, &github).await.unwrap();
    assert!(problems(&domain).iter().all(|card| card.withdrawn));
    end_node(&domain);
    assert_eq!(task(&domain), TaskState::Done);
}

#[tokio::test]
async fn a_waiting_pr_is_read_from_github_at_most_once_per_poll() {
    let (_home, domain, github) = presented("throttle", true);
    github.open(7, HEAD, Checks::ActionRequired(vec!["deploy".into()]));
    let mut merger = Merger::with(Duration::from_secs(3600), Duration::from_secs(3600));
    for _ in 0..5 {
        merger.merge_due(&*domain, &github).await.unwrap();
    }
    assert_eq!(github.reads.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[test]
fn a_failing_loop_backs_off_up_to_five_minutes() {
    let mut backoff = FIRST_BACKOFF;
    let mut seen = vec![];
    for _ in 0..10 {
        seen.push(backoff.as_secs());
        backoff = next_backoff(backoff);
    }
    assert_eq!(seen, [5, 10, 20, 40, 80, 160, 300, 300, 300, 300]);
}

#[tokio::test]
async fn the_merge_loop_survives_a_storage_failure() {
    let (_home, domain, github) = presented("storage", false);
    let worker = tokio::spawn(run(domain.clone(), Arc::new(github), Merger::default()));
    domain.store.lock().unwrap().sqlite().conn_for_test().execute_batch("DROP TABLE domain_meta").ok();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!worker.is_finished(), "a failed read is logged and retried, never the end of merging");
    worker.abort();
}

const DRAFT_REFUSAL: &str = "PR #7 is a draft: mark it ready with gh pr ready before delivering";

#[tokio::test]
async fn a_final_delivery_of_a_draft_pr_is_refused_with_the_ready_instruction() {
    let (_home, domain, github) = presented("draft", false);
    github.drafts.lock().unwrap().insert(7, Ok(true));
    let refusal = draft_refusal(&domain.state().unwrap(), &targets(), &github).await.unwrap();
    assert_eq!(refusal.message, DRAFT_REFUSAL);
}

#[tokio::test]
async fn a_final_delivery_of_a_ready_pr_is_accepted() {
    let (_home, domain, github) = presented("ready-pr", false);
    github.drafts.lock().unwrap().insert(7, Ok(false));
    assert_eq!(draft_refusal(&domain.state().unwrap(), &targets(), &github).await, None);
}

#[tokio::test]
async fn when_github_cannot_say_if_the_pr_is_a_draft_the_delivery_is_accepted_and_the_merger_marks_it_ready_first() {
    let (_home, domain, github) = presented("draft-unknown", false);
    github.drafts.lock().unwrap().insert(7, Err("network down".into()));
    assert_eq!(draft_refusal(&domain.state().unwrap(), &targets(), &github).await, None);
    accept(&domain);
    now().merge_due(&*domain, &github).await.unwrap();
    assert_eq!(*github.calls.lock().unwrap(), vec!["ready 7".to_owned(), "merge 7".to_owned()]);
}

#[tokio::test]
async fn when_marking_the_pr_ready_fails_nothing_is_merged_and_the_real_reason_is_kept() {
    let (_home, domain, github) = presented("ready-fails", false);
    github.drafts.lock().unwrap().insert(7, Ok(true));
    github.readies.lock().unwrap().insert(7, Err("GraphQL: Pull request is in a state that cannot be marked ready".into()));
    accept(&domain);
    now().merge_due(&*domain, &github).await.unwrap();
    assert!(github.merged.lock().unwrap().is_empty());
    assert!(feedback(&domain).iter().any(|body| body.contains("cannot be marked ready")), "{:?}", feedback(&domain));
}

#[tokio::test]
async fn a_pr_github_says_is_ready_is_merged_without_marking_it_ready() {
    let (_home, domain, github) = presented("merge-ready", false);
    github.drafts.lock().unwrap().insert(7, Ok(false));
    accept(&domain);
    now().merge_due(&*domain, &github).await.unwrap();
    assert_eq!(*github.calls.lock().unwrap(), vec!["merge 7".to_owned()]);
}

#[tokio::test]
async fn a_draft_pr_is_marked_ready_before_it_is_merged() {
    let (_home, domain, github) = presented("merge-draft", false);
    github.drafts.lock().unwrap().insert(7, Ok(true));
    accept(&domain);
    now().merge_due(&*domain, &github).await.unwrap();
    assert_eq!(*github.calls.lock().unwrap(), vec!["ready 7".to_owned(), "merge 7".to_owned()]);
}

/// The release of beta 59 waited after its merge on the Mac package fix with only a reason in
/// words, and nothing woke its node when the fix merged. A wait that names the fix's pull request
/// holds the release on the fix, and Alondra's merge of that pull request wakes the release's
/// node with the fix's result.
#[tokio::test]
async fn work_after_the_merge_that_waits_on_another_tasks_pr_wakes_when_alondra_merges_it() {
    let (_home, domain, github) = presented("release", false);
    let node = |agent: &str| Actor::Agent { agent_id: agent.into() };
    command(&domain, node("a"), "declare", Command::DeclarePostMergeWork { task_id: "t".into(), reason: Some("publish beta 59".into()), waits_for: vec![] });
    accept(&domain);
    let mut merger = now();
    merger.merge_due(&*domain, &github).await.unwrap();
    assert_eq!(task(&domain), TaskState::Running, "its PR merged and its work after the merge goes on");

    command(&domain, user(), "title", Command::TitleRequest { request_id: "r".into(), title: "Beta 59".into() });
    command(&domain, Actor::System, "agent-b", Command::RegisterAgent { agent_id: "b".into(), name: "B".into(), at: 0 });
    command(&domain, Actor::Orchestrator { generation: 0 }, "fix", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: "fix".into(), request_id: "r".into(), title: "Fix the Mac package".into(), agent_id: Some("b".into()),
        review_prs: true, dependencies: BTreeSet::new(), stack: None,
        launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
    });
    command(&domain, node("b"), "fix-pr", Command::RegisterPr {
        task_id: "fix".into(), pr_id: "fix-pr".into(), host: "github.com".into(), repository: "owner/repo".into(),
        number: 8, head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None,
    });
    command(&domain, node("a"), "wait", Command::DeclarePostMergeWork { task_id: "t".into(), reason: Some("publish beta 59".into()),
        waits_for: vec![WaitTarget::parse("owner/repo#8")] });
    assert_eq!(task(&domain), TaskState::WaitingDependency);
    let before = told(&domain).len();

    let fix_targets = vec![DeliveryTarget::PullRequest { pr_id: "fix-pr".into(), head: HEAD.into() }];
    command(&domain, node("b"), "fix-present", Command::PresentResult {
        checklist: Vec::new(), attachments: vec![], task_id: "fix".into(), interaction_id: "fix-d".into(),
        body: "The Mac package no longer ships ._ entries".into(), targets: fix_targets.clone(), is_final: true,
        nothing_to_review: false, card: CardSpec::delivery("Review the fix", &[], true),
    });
    assert_eq!(told(&domain).len(), before, "nothing landed yet");
    command(&domain, user(), "fix-accept", Command::AcceptDelivery { presentation_id: "fix-d".into(), targets: fix_targets });
    github.open(8, HEAD, Checks::Passed);
    merger.merge_due(&*domain, &github).await.unwrap();
    assert!(github.merged.lock().unwrap().iter().any(|(number, ..)| *number == 8));

    assert_eq!(task(&domain), TaskState::Running);
    let woken = told(&domain)[before..].to_vec();
    assert_eq!(woken.len(), 1, "{woken:?}");
    assert!(woken[0].contains("publish beta 59") && woken[0].contains("The Mac package no longer ships ._ entries")
        && woken[0].contains("https://github.com/owner/repo/pull/8"), "{}", woken[0]);
}


pub(crate) fn stacked(default: &str) -> (Home, Arc<DomainRuntime>, FakeGithub) {
    let (home, domain, github) = presented("stack", false);
    command(&domain, Actor::Orchestrator { generation: 0 }, "title-stack-request", Command::TitleRequest {
        request_id: "r".into(), title: "Stacked changes".into(),
    });
    command(&domain, Actor::System, "parent-base", Command::ObservePrState {
        pr_id: "pr".into(), head: HEAD.into(), base: default.into(), state: PrState::Open, merged_head: None,
    });
    command(&domain, Actor::Agent { agent_id: "a".into() }, "ready-parent", Command::PublishStackReadiness {
        task_id: "t".into(), presentation_id: "d".into(), pr_id: "pr".into(), head: HEAD.into(), ready: true,
    });
    command(&domain, Actor::System, "agent-down", Command::RegisterAgent { agent_id: "b".into(), name: "B".into(), at: 0 });
    command(&domain, Actor::Orchestrator { generation: 0 }, "task-down", Command::CreateTask { priority: Default::default(),
        task_id: "down".into(), request_id: "r".into(), title: "Downstream".into(), agent_id: Some("b".into()),
        review_prs: true, dependencies: BTreeSet::new(), plan_items: None, continues: None,
        stack: Some(StackDependency { upstream_task: "t".into(), presentation_id: "d".into(), pr_id: "pr".into(), head: HEAD.into() }),
        launch: Some(LaunchPlan::new("node", "/synthetic/repository")),
    });
    let head = "2".repeat(40);
    command(&domain, Actor::Agent { agent_id: "b".into() }, "pr-down", Command::RegisterPr {
        task_id: "down".into(), pr_id: "pr-down".into(), host: "github.com".into(), repository: "owner/repo".into(),
        number: 8, head: head.clone(), base: "parent-feature".into(), allowed_methods: vec![MergeMethod::Squash], branch: None,
    });
    command(&domain, Actor::Agent { agent_id: "b".into() }, "present-down", Command::PresentResult {
        checklist: vec![], attachments: vec![], task_id: "down".into(), interaction_id: "d-down".into(),
        body: "Downstream ready".into(), targets: vec![DeliveryTarget::PullRequest { pr_id: "pr-down".into(), head: head.clone() }],
        is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the change", &[], true),
    });
    command(&domain, user(), "authorize-down", Command::AuthorizeMerge {
        authorization_id: "auth-down".into(), presentation_id: "d-down".into(), pr_id: "pr-down".into(),
        expected_head: head.clone(), method: MergeMethod::Squash, despite_pending_message: false,
    });
    command(&domain, Actor::System, "parent-merged", Command::ObservePrState {
        pr_id: "pr".into(), head: HEAD.into(), base: default.into(), state: PrState::Merged, merged_head: Some(HEAD.into()),
    });
    *github.default_base.lock().unwrap() = default.into();
    if let Some(Ok(parent)) = github.statuses.lock().unwrap().get_mut(&7) {
        parent.base = default.into();
        parent.state = PrState::Merged;
    }
    github.open(8, &head, Checks::Passed);
    if let Some(Ok(child)) = github.statuses.lock().unwrap().get_mut(&8) { child.base = "parent-feature".into(); }
    (home, domain, github)
}

#[tokio::test]
async fn an_approved_stack_is_retargeted_to_the_default_branch_before_merging() {
    for default in ["main", "develop"] {
        let (_home, domain, github) = stacked(default);
        let mut merger = now();
        merger.merge_due(&*domain, &github).await.unwrap();
        assert_eq!(*github.retargets.lock().unwrap(), vec![(8, default.into())]);
        assert_eq!(*github.merged.lock().unwrap(), vec![(8, "2".repeat(40), MergeMethod::Squash)]);
        assert_eq!(domain.state().unwrap().pull_requests[&PrId::from("pr-down")].base, default);
        assert_eq!(*github.calls.lock().unwrap(), vec![format!("retarget 8 {default}"), "merge 8".into()]);
    }
}

#[tokio::test]
async fn a_stack_never_merges_a_changed_head_or_an_unverified_parent() {
    for changed_child in [false, true] {
        let (_home, domain, github) = stacked("develop");
        if changed_child {
            let mut child = github.statuses.lock().unwrap().get(&8).unwrap().clone().unwrap();
            child.base = "develop".into();
            child.head = "3".repeat(40);
            github.after_retarget.lock().unwrap().insert(8, child);
        } else if let Some(Ok(parent)) = github.statuses.lock().unwrap().get_mut(&7) {
            parent.head = "3".repeat(40);
        }
        now().merge_due(&*domain, &github).await.unwrap();
        assert!(github.merged.lock().unwrap().is_empty());
        if changed_child {
            assert!(!domain.state().unwrap().merge_authorizations[&AuthorizationId::from("auth-down")].valid);
        } else {
            assert!(github.retargets.lock().unwrap().is_empty());
        }
    }
}


#[tokio::test]
async fn a_stack_base_changed_during_the_last_github_read_is_never_merged() {
    let (_home, domain, github) = stacked("develop");
    let github = Arc::new(github);
    let changed = github.clone();
    *github.on_draft.lock().unwrap() = Some(Box::new(move || {
        if let Some(Ok(status)) = changed.statuses.lock().unwrap().get_mut(&8) { status.base = "stale-feature".into(); }
    }));
    now().merge_due(&*domain, &github).await.unwrap();
    assert_eq!(*github.retargets.lock().unwrap(), [(8, "develop".into())]);
    assert!(github.merged.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_stack_changed_while_reading_its_default_branch_is_not_retargeted() {
    for change_head in [false, true] {
        let (_home, domain, github) = stacked("develop");
        let github = Arc::new(github);
        let changed = github.clone();
        *github.on_default.lock().unwrap() = Some(Box::new(move || {
            if let Some(Ok(status)) = changed.statuses.lock().unwrap().get_mut(&8) {
                if change_head { status.head = "3".repeat(40); }
                else { status.base = "another-feature".into(); }
            }
        }));
        now().merge_due(&*domain, &github).await.unwrap();
        assert!(github.retargets.lock().unwrap().is_empty());
        assert!(github.merged.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn a_stack_already_retargeted_on_github_is_observed_before_claiming() {
    let (_home, domain, github) = stacked("develop");
    if let Some(Ok(status)) = github.statuses.lock().unwrap().get_mut(&8) { status.base = "develop".into(); }
    now().merge_due(&*domain, &github).await.unwrap();
    assert!(github.retargets.lock().unwrap().is_empty());
    assert_eq!(*github.merged.lock().unwrap(), [(8, "2".repeat(40), MergeMethod::Squash)]);
    assert_eq!(domain.state().unwrap().pull_requests[&PrId::from("pr-down")].base, "develop");
}

#[tokio::test]
async fn a_claimed_stack_cannot_merge_after_readiness_is_revoked() {
    let (_home, domain, github) = stacked("develop");
    github.merges.lock().unwrap().insert(8, Err("HTTP 502: Bad Gateway".into()));
    let mut merger = now();
    merger.merge_due(&*domain, &github).await.unwrap();
    let state = domain.state().unwrap();
    let authorization = &state.merge_authorizations[&AuthorizationId::from("auth-down")];
    assert!(authorization.valid);
    assert_eq!(authorization.attempt, MergeAttemptState::Claimed);
    github.merges.lock().unwrap().remove(&8);
    let changed = domain.clone();
    *github.on_draft.lock().unwrap() = Some(Box::new(move || {
        command(&changed, Actor::Agent { agent_id: "a".into() }, "revoke-readiness", Command::PublishStackReadiness {
            task_id: "t".into(), presentation_id: "d".into(), pr_id: "pr".into(), head: HEAD.into(), ready: false,
        });
    }));
    merger.merge_due(&*domain, &github).await.unwrap();
    assert!(!domain.state().unwrap().stack_readiness[&TaskId::from("t")].ready);
    assert!(github.merged.lock().unwrap().is_empty());
    assert_eq!(github.calls.lock().unwrap().iter().filter(|call| *call == "merge 8").count(), 1);
}

#[tokio::test]
async fn a_claimed_stack_is_retargeted_again_if_its_base_changes_before_retry() {
    let (_home, domain, github) = stacked("main");
    let head = "2".repeat(40);
    command(&domain, Actor::System, "child-main", Command::ObservePrState {
        pr_id: "pr-down".into(), head: head.clone(), base: "main".into(), state: PrState::Open, merged_head: None,
    });
    if let Some(Ok(status)) = github.statuses.lock().unwrap().get_mut(&8) { status.base = "main".into(); }
    github.merges.lock().unwrap().insert(8, Err("HTTP 502: Bad Gateway".into()));
    let mut merger = now();
    merger.merge_due(&*domain, &github).await.unwrap();
    assert_eq!(domain.state().unwrap().merge_authorizations[&AuthorizationId::from("auth-down")].attempt, MergeAttemptState::Claimed);
    command(&domain, Actor::System, "child-stale-base", Command::ObservePrState {
        pr_id: "pr-down".into(), head, base: "stale-feature".into(), state: PrState::Open, merged_head: None,
    });
    if let Some(Ok(status)) = github.statuses.lock().unwrap().get_mut(&8) { status.base = "stale-feature".into(); }
    github.merges.lock().unwrap().remove(&8);
    merger.merge_due(&*domain, &github).await.unwrap();
    let state = domain.state().unwrap();
    let merged = &state.pull_requests[&PrId::from("pr-down")];
    assert_eq!(merged.state, PrState::Merged);
    assert_eq!(merged.base, "main", "a claimed retry cannot merge into an obsolete feature branch");
}

#[tokio::test]
async fn the_github_world_sees_the_stack_retargeted_before_it_merges() {
    use crate::github_world::GithubWorld;
    let (_home, domain, _) = stacked("main");
    let world = GithubWorld::new();
    world.open_pr_at(7, "parent-feature", "main", HEAD);
    world.merge_externally(7);
    world.open_pr_at(8, "child-feature", "parent-feature", &"2".repeat(40));
    now().merge_due(&*domain, &world).await.unwrap();
    assert_eq!(world.gh_calls(), ["edit 8 --base main", "merge 8"]);
    assert_eq!(world.merged_into(8).as_deref(), Some("main"));
}

fn bypass_world(checks: Checks, bypassable: &[&str]) -> crate::github_world::GithubWorld {
    let world = crate::github_world::GithubWorld::new();
    world.open_pr_at(7, "feature", "main", HEAD);
    world.set_checks(7, checks);
    world.set_merge_state(7, MergeState::Other);
    world.require_checks(7, &["CI"]);
    world.allow_bypass(7, bypassable);
    world
}

#[tokio::test]
async fn a_merge_the_user_authorized_goes_past_required_checks_they_may_bypass_while_they_run() {
    let (_home, domain, _) = presented("bypass", false);
    let world = bypass_world(Checks::Pending, &["CI"]);
    accept(&domain);
    assert!(!now().merge_due(&*domain, &world).await.unwrap(), "nothing is left waiting");
    assert_eq!(world.gh_calls(), ["merge 7 --admin"]);
    assert_eq!(world.state_of(7), PrState::Merged);
    end_node(&domain);
    assert_eq!(task(&domain), TaskState::Done);
}

#[tokio::test]
async fn required_checks_that_have_not_started_are_bypassed_too() {
    let (_home, domain, _) = presented("bypass-none", false);
    let world = bypass_world(Checks::None, &["CI"]);
    accept(&domain);
    now().merge_due(&*domain, &world).await.unwrap();
    assert_eq!(world.gh_calls(), ["merge 7 --admin"]);
}

#[tokio::test]
async fn an_auto_merge_waits_for_required_checks_even_when_they_could_be_bypassed() {
    let (_home, domain, _) = presented("bypass-auto", true);
    let world = bypass_world(Checks::Pending, &["CI"]);
    let mut merger = now();
    assert!(merger.merge_due(&*domain, &world).await.unwrap());
    assert!(world.gh_calls().is_empty(), "{:?}", world.gh_calls());
    world.set_checks(7, Checks::Passed);
    merger.merge_due(&*domain, &world).await.unwrap();
    assert_eq!(world.gh_calls(), ["merge 7"]);
}

#[tokio::test]
async fn required_checks_the_user_may_not_bypass_are_waited_for() {
    let (_home, domain, _) = presented("bypass-denied", false);
    let world = bypass_world(Checks::Pending, &[]);
    accept(&domain);
    let mut merger = now();
    assert!(merger.merge_due(&*domain, &world).await.unwrap());
    assert!(world.gh_calls().is_empty(), "{:?}", world.gh_calls());
    assert!(feedback(&domain).is_empty() && accepted(&domain));
    world.set_checks(7, Checks::Passed);
    merger.merge_due(&*domain, &world).await.unwrap();
    assert_eq!(world.gh_calls(), ["merge 7"]);
}

#[tokio::test]
async fn conflicts_and_failing_checks_go_back_to_the_node_whatever_the_user_may_bypass() {
    let (_home, domain, _) = presented("bypass-conflict", false);
    let world = bypass_world(Checks::Pending, &["CI"]);
    world.set_merge_state(7, MergeState::Conflicting);
    accept(&domain);
    now().merge_due(&*domain, &world).await.unwrap();
    assert!(world.gh_calls().is_empty(), "{:?}", world.gh_calls());
    assert!(feedback(&domain).iter().any(|f| f.contains("conflicts with main")), "{:?}", feedback(&domain));

    let (_home, domain, _) = presented("bypass-red", false);
    let world = bypass_world(Checks::Failed(vec!["CI".into()]), &["CI"]);
    accept(&domain);
    observe_verdict(&domain, "pr", HEAD, blocked(vec![MergeBlocker::RequiredCheckFailing { name: "CI".into() }]));
    now().merge_due(&*domain, &world).await.unwrap();
    assert!(world.gh_calls().is_empty(), "{:?}", world.gh_calls());
    let feedback = feedback(&domain);
    assert!(feedback.len() == 1 && feedback[0].contains("its checks failed (CI)"), "{feedback:?}");
}

#[tokio::test]
async fn a_bypass_github_refuses_waits_for_the_checks_instead_of_handing_back() {
    let (_home, domain, github) = presented("bypass-refused", false);
    github.open_blocked(7, HEAD, Checks::Pending);
    github.required.lock().unwrap().insert(7, Ok(vec!["build".into()]));
    github.bypassable.lock().unwrap().insert(7, Ok(vec!["build".into()]));
    github.merges.lock().unwrap().insert(7, Err("Pull request #7 is not mergeable: Required status check \"build\" is expected.".into()));
    accept(&domain);
    let mut merger = now();
    assert!(merger.merge_due(&*domain, &github).await.unwrap());
    assert!(merger.merge_due(&*domain, &github).await.unwrap());
    let merges: Vec<String> = github.calls.lock().unwrap().iter().filter(|call| call.starts_with("merge")).cloned().collect();
    assert_eq!(merges, ["merge 7 --admin"], "a refused bypass is not tried again on every poll");
    assert!(feedback(&domain).is_empty() && accepted(&domain));
    github.merges.lock().unwrap().remove(&7);
    github.open(7, HEAD, Checks::Passed);
    github.statuses.lock().unwrap().get_mut(&7).unwrap().as_mut().unwrap().passed.insert("build".into());
    assert!(!merger.merge_due(&*domain, &github).await.unwrap());
    assert_eq!(github.calls.lock().unwrap().last().map(String::as_str), Some("merge 7"));
}

fn blocked(blockers: Vec<MergeBlocker>) -> MergeVerdict {
    MergeVerdict::Blocked { blockers }
}

fn try_accept(domain: &DomainRuntime) -> Result<(), StoreError> {
    let state = domain.state().unwrap();
    domain.execute(&user(), &CommandEnvelope {
        protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: "try-accept".into(),
        expected_revision: state.revision, command: Command::AcceptDelivery { presentation_id: "d".into(), targets: targets() },
    }, None, || Ok(())).map(|_| ())
}

fn refused_with<T: std::fmt::Debug>(result: Result<T, StoreError>) -> String {
    match result {
        Err(StoreError::Domain(error)) => error.code,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[tokio::test]
async fn what_github_says_of_merging_is_recorded_and_decides_whether_the_delivery_can_be_accepted() {
    let (_home, domain, github) = presented("verdict", false);
    github.verdicts.lock().unwrap().insert(7, Ok(blocked(vec![MergeBlocker::ReviewRequired])));
    crate::domain_verdicts::refresh(&*domain, &github, true, Duration::from_secs(60), &mut Default::default()).await.unwrap();
    assert_eq!(domain.state().unwrap().merge_verdicts[&PrId::from("pr")].verdict, blocked(vec![MergeBlocker::ReviewRequired]));
    assert_eq!(refused_with(try_accept(&domain)), "merge_blocked");
    github.verdicts.lock().unwrap().insert(7, Ok(MergeVerdict::mergeable()));
    crate::domain_verdicts::refresh(&*domain, &github, true, Duration::from_secs(60), &mut Default::default()).await.unwrap();
    try_accept(&domain).unwrap();
}

#[tokio::test]
async fn a_merge_nobody_has_asked_github_about_is_unknown_and_stays_closed_while_github_does_not_answer() {
    let (_home, domain, github) = presented_unread("verdict-unknown", false);
    assert_eq!(refused_with(try_accept(&domain)), "merge_unknown");
    github.verdicts.lock().unwrap().insert(7, Err("error connecting to api.github.com".into()));
    crate::domain_verdicts::refresh(&*domain, &github, false, Duration::from_secs(60), &mut Default::default()).await.unwrap();
    assert_eq!(domain.state().unwrap().merge_verdicts[&PrId::from("pr")].verdict, MergeVerdict::Unknown);
    assert_eq!(refused_with(try_accept(&domain)), "merge_unknown");
}

#[tokio::test]
async fn a_verdict_about_an_older_head_is_refused() {
    let (_home, domain, _github) = presented("verdict-old-head", false);
    let state = domain.state().unwrap();
    let result = domain.execute(&Actor::System, &CommandEnvelope {
        protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: "old".into(), expected_revision: state.revision,
        command: Command::ObserveMergeVerdict { pr_id: "pr".into(), head: "1".repeat(40), verdict: MergeVerdict::mergeable() },
    }, None, || Ok(()));
    assert_eq!(refused_with(result), "stale_head");
}

#[tokio::test]
async fn a_merge_github_refuses_for_a_required_review_waits_and_keeps_the_acceptance() {
    let (_home, domain, github) = presented("review-required", false);
    github.open_blocked(7, HEAD, Checks::Passed);
    github.merges.lock().unwrap().insert(7, Err("Pull request #7 is not mergeable: the base branch policy prohibits the merge. A review is required".into()));
    accept(&domain);
    github.verdicts.lock().unwrap().insert(7, Ok(blocked(vec![MergeBlocker::ReviewRequired])));
    assert!(now().merge_due(&*domain, &github).await.unwrap(), "it waits for the review");
    assert!(feedback(&domain).is_empty(), "the node is told nothing: only a person gives a review");
    assert!(accepted(&domain), "and the user's acceptance stands");
    assert_eq!(domain.state().unwrap().merge_verdicts[&PrId::from("pr")].verdict, blocked(vec![MergeBlocker::ReviewRequired]),
        "the card learns why the merge waits");
}

#[tokio::test]
async fn a_failing_check_github_does_not_require_does_not_stop_the_merge() {
    let (_home, domain, github) = presented("not-required", false);
    github.open(7, HEAD, Checks::Failed(vec!["lint".into()]));
    observe_verdict(&domain, "pr", HEAD, MergeVerdict::Mergeable { notes: vec![MergeNote::CheckFailingNotRequired { name: "lint".into() }] });
    accept(&domain);
    now().merge_due(&*domain, &github).await.unwrap();
    assert_eq!(*github.merged.lock().unwrap(), vec![(7, HEAD.to_owned(), MergeMethod::Squash)]);
    assert!(feedback(&domain).is_empty());
}

#[tokio::test]
async fn a_required_check_that_failed_still_goes_back_to_the_node() {
    let (_home, domain, github) = presented("required-red", false);
    github.open(7, HEAD, Checks::Failed(vec!["build".into()]));
    accept(&domain);
    observe_verdict(&domain, "pr", HEAD, blocked(vec![MergeBlocker::RequiredCheckFailing { name: "build".into() }]));
    now().merge_due(&*domain, &github).await.unwrap();
    assert!(github.merged.lock().unwrap().is_empty());
    assert!(feedback(&domain).iter().any(|text| text.contains("its checks failed (build)")), "{:?}", feedback(&domain));
}

const OTHER_HEAD: &str = "89abcdef0123456789abcdef0123456789abcdef";

/// F-GH-9: what GitHub reported is recorded, so the PR stops being due and nothing reads it again
/// on the next domain commit.
#[tokio::test]
async fn a_pr_closed_or_pushed_outside_alondra_is_recorded_and_read_once() {
    for (tag, closed) in [("closed-outside", true), ("pushed-outside", false)] {
        let (_home, domain, github) = presented(tag, false);
        crate::domain_github::tests::verified(&domain, 7);
        accept(&domain);
        if closed {
            github.statuses.lock().unwrap().get_mut(&7).unwrap().as_mut().unwrap().state = PrState::Closed;
        } else {
            github.open(7, OTHER_HEAD, Checks::Passed);
        }
        let mut merger = Merger::with(Duration::from_secs(3600), Duration::from_secs(3600));
        for _ in 0..10 {
            merger.merge_due(&*domain, &github).await.unwrap();
        }
        assert_eq!(github.reads.load(std::sync::atomic::Ordering::SeqCst), 1, "{tag}");
        let state = domain.state().unwrap();
        let pr = &state.pull_requests[&PrId::from("pr")];
        assert_eq!((pr.state, pr.head.as_str()), if closed { (PrState::Closed, HEAD) } else { (PrState::Open, OTHER_HEAD) }, "{tag}");
        assert!(github.calls.lock().unwrap().is_empty(), "{tag}: nothing is merged");
    }
}

/// F-GH-7: only a person can give the review, so the node is not asked to fix anything and the
/// user's acceptance stands until GitHub has it.
#[tokio::test]
async fn a_merge_github_holds_for_a_required_review_waits_for_it_with_the_acceptance_intact() {
    let (_home, domain, github) = presented("review-required", false);
    github.open_blocked(7, HEAD, Checks::None);
    github.statuses.lock().unwrap().get_mut(&7).unwrap().as_mut().unwrap().review_required = true;
    github.merges.lock().unwrap().insert(7, Err("Pull request #7 is not mergeable: the base branch policy prohibits the merge. A review is required".into()));
    accept(&domain);
    let mut merger = now();
    for _ in 0..3 {
        assert!(merger.merge_due(&*domain, &github).await.unwrap(), "it waits");
    }
    assert!(feedback(&domain).is_empty() && accepted(&domain), "nothing goes back to the node: {:?}", feedback(&domain));
    let raised = problems(&domain);
    assert_eq!(raised.len(), 1, "one card however long it waits");
    assert_eq!(raised[0].card.effective_title(), "Get PR #7 approved on GitHub");
    github.merges.lock().unwrap().remove(&7);
    github.open(7, HEAD, Checks::None);
    assert!(!merger.merge_due(&*domain, &github).await.unwrap());
    assert_eq!(github.merged.lock().unwrap().len(), 1, "approved, it merges");
    assert!(problems(&domain).iter().all(|card| card.withdrawn));
}

/// F-GH-8: GitHub's API limit resets by itself, so neither reading nor merging raises a card or
/// hands the delivery back, however long it lasts.
#[tokio::test]
async fn githubs_api_limit_never_raises_a_merge_card_or_hands_the_delivery_back() {
    let limit = || GhFailure::RateLimited("API rate limit exceeded for user ID 1.".into(), None);
    let (_home, domain, github) = presented("rate-limited", false);
    accept(&domain);
    github.statuses.lock().unwrap().insert(7, Err(limit()));
    let mut merger = Merger::with(Duration::ZERO, Duration::ZERO);
    merger.first_retry = Duration::ZERO;
    for _ in 0..8 {
        merger.merge_due(&*domain, &github).await.unwrap();
    }
    assert!(problems(&domain).is_empty(), "reads");
    github.open(7, HEAD, Checks::Passed);
    github.merges.lock().unwrap().insert(7, Err(limit()));
    for _ in 0..8 {
        merger.merge_due(&*domain, &github).await.unwrap();
    }
    assert!(problems(&domain).is_empty(), "merges");
    assert!(feedback(&domain).is_empty() && accepted(&domain), "{:?}", feedback(&domain));
    github.merges.lock().unwrap().remove(&7);
    merger.merge_due(&*domain, &github).await.unwrap();
    assert_eq!(github.merged.lock().unwrap().len(), 1, "once the limit resets it merges");
}

// spec: legacy.github-api-limit/rate-limited-merge-waits-for-the-reset
/// A merge GitHub refuses for its spent limit waits for the reset GitHub gives: the PR is not read
/// or merged again before it, nothing goes back to its node, no card is raised, and the merge goes
/// through by itself once the limit resets.
#[test]
fn a_merge_refused_for_the_spent_limit_waits_for_its_reset_and_then_merges_by_itself() {
    // The checks run outside the virtual runtime: what it measured is asserted once it has ended.
    let seen = alondra_core::clock::VirtualRuntime::new(1_000_000).unwrap().block_on(async {
        let resets = alondra_engine_ports::github::now_secs() + 20 * 60;
        let (_home, domain, github) = presented("rate-limited-reset", false);
        accept(&domain);
        github.open(7, HEAD, Checks::Passed);
        github.merges.lock().unwrap().insert(7, Err(GhFailure::RateLimited("API rate limit already exceeded for user ID 1.".into(), Some(resets))));
        let mut merger = Merger::with(Duration::from_secs(60), Duration::from_secs(15 * 60));
        let waits_at_first = merger.merge_due(&*domain, &github).await.unwrap();
        let first_calls = github.calls.lock().unwrap().clone();
        let reads = github.reads.load(std::sync::atomic::Ordering::SeqCst);
        let mut waits = vec![];
        for _ in 0..19 {
            alondra_core::clock::advance(Duration::from_secs(60)).await;
            waits.push(merger.merge_due(&*domain, &github).await.unwrap());
        }
        let calls_before_reset = github.calls.lock().unwrap().clone();
        let reads_before_reset = github.reads.load(std::sync::atomic::Ordering::SeqCst) - reads;
        let quiet_before_reset = problems(&domain).is_empty() && feedback(&domain).is_empty() && accepted(&domain);
        github.merges.lock().unwrap().remove(&7);
        alondra_core::clock::advance(Duration::from_secs(61)).await;
        merger.merge_due(&*domain, &github).await.unwrap();
        let merged = github.merged.lock().unwrap().len();
        let quiet_after = problems(&domain).is_empty() && feedback(&domain).is_empty();
        (waits_at_first, first_calls, waits, calls_before_reset, reads_before_reset, quiet_before_reset, merged, quiet_after)
    });
    let (waits_at_first, first_calls, waits, calls_before_reset, reads_before_reset, quiet_before_reset, merged, quiet_after) = seen;
    assert!(waits_at_first && waits.iter().all(|waits| *waits), "it waits");
    assert_eq!(first_calls, ["merge 7"], "one merge, refused for the limit");
    assert_eq!(calls_before_reset, ["merge 7"], "no merge is tried again before the reset");
    assert_eq!(reads_before_reset, 0, "nor is the PR read");
    assert!(quiet_before_reset, "nothing goes back to its node and no card is raised");
    assert_eq!(merged, 1, "once the limit resets it merges");
    assert!(quiet_after);
}

// spec: legacy.github-api-limit/rate-limited-merge-waits-for-the-reset
/// A merge whose read GitHub refused for its spent limit waits for the reset without reading the
/// pull request again, and is looked at once when the user presses Merge again: the wait holds only
/// that pull request, and only until someone asks for it.
#[test]
fn pressing_merge_again_steps_a_merge_that_waits_for_the_reset() {
    let seen = alondra_core::clock::VirtualRuntime::new(1_000_000).unwrap().block_on(async {
        let resets = alondra_engine_ports::github::now_secs() + 20 * 60;
        let (_home, domain, github) = presented("rate-limited-pressed", false);
        accept(&domain);
        github.statuses.lock().unwrap().insert(7, Err(GhFailure::RateLimited("API rate limit already exceeded for user ID 1.".into(), Some(resets))));
        let mut merger = Merger::with(Duration::from_secs(60), Duration::from_secs(15 * 60));
        merger.merge_due(&*domain, &github).await.unwrap();
        let reads = github.reads.load(std::sync::atomic::Ordering::SeqCst);
        alondra_core::clock::advance(Duration::from_secs(120)).await;
        merger.merge_due(&*domain, &github).await.unwrap();
        let read_while_held = github.reads.load(std::sync::atomic::Ordering::SeqCst) - reads;
        github.open(7, HEAD, Checks::Passed);
        command(&domain, user(), "again", Command::AuthorizeMerge { authorization_id: "again".into(),
            presentation_id: "d".into(), pr_id: "pr".into(), expected_head: HEAD.into(), method: MergeMethod::Merge, despite_pending_message: false });
        merger.merge_due(&*domain, &github).await.unwrap();
        (read_while_held, github.merged.lock().unwrap().len())
    });
    assert_eq!(seen.0, 0, "the held pull request is not read again on its own before the reset");
    assert_eq!(seen.1, 1, "the new press merges it without waiting for the reset");
}

/// GitHub for a delivery while both of its limits are spent: every read answers the limit.
struct SpentObserver;

impl alondra_engine_ports::github::PrObserver for SpentObserver {
    fn observe<'a>(&'a self, _host: &'a str, _repository: &'a str, _number: u64) -> alondra_engine_ports::github::Observed<'a> {
        Box::pin(async { Err(GhFailure::RateLimited("API rate limit already exceeded for user ID 1.".into(), Some(1_800_000_000))) })
    }
}

// spec: legacy.github-api-limit/delivery-while-the-limit-is-spent
/// The final delivery's read of its pull request fails with GitHub's limit as a typed failure, with
/// its reset, so the server tells the node the limit and its reset instead of GitHub being unreachable.
#[tokio::test]
async fn a_final_delivery_github_refuses_for_its_limit_fails_with_the_typed_limit_and_its_reset() {
    let (_home, domain, _github) = presented_unread("delivery-spent", false);
    let world = std::sync::Arc::new(crate::github_world::GithubWorld::new());
    let github = alondra_engine_ports::github::GitHub::of(world);
    let failed = crate::domain_github::catch_up_task_using(&*domain, &github, &SpentObserver, &"t".into(), true).await.unwrap_err();
    let limit = failed.chain().find_map(|cause| cause.downcast_ref::<GhFailure>());
    assert_eq!(limit.and_then(GhFailure::resets_at), Some(1_800_000_000), "{failed:#}");
    assert!(limit.is_some_and(GhFailure::rate_limited), "{failed:#}");
}

/// A `gh` whose GraphQL limit is spent and whose REST API reports PR 7 of `owner/repo` open and
/// clean at [`HEAD`]; REST's merge answers 200, and the PR then reads as merged. Only the shell's
/// own commands run: the test may start no other program.
fn graphql_spent_gh(home: &Home) -> (GhCli, std::path::PathBuf) {
    let (program, log) = (home.0.join("gh"), home.0.join("calls"));
    let pr = |state: &str, merged: bool| serde_json::json!({"id": 7, "node_id": "PR_7", "html_url": "https://github.com/owner/repo/pull/7", "number": 7,
        "state": state, "merged": merged, "draft": false, "title": "Work", "body": "", "mergeable": true, "mergeable_state": "clean",
        "head": {"ref": "work", "sha": HEAD}, "base": {"ref": "main", "sha": "2222222222222222222222222222222222222222"}}).to_string();
    let (open, merged) = (pr("open", false), pr("closed", true));
    let reset = alondra_engine_ports::github::now_secs() + 1200;
    let ok = "printf 'HTTP/2.0 200 OK\\r\\nX-Ratelimit-Remaining: 4000\\r\\n\\r\\n'";
    std::fs::write(&program, format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> {log}\ncase \"$*\" in\n\
        *rateLimit*) printf 'HTTP/2.0 200 OK\\r\\nX-Ratelimit-Remaining: 0\\r\\nX-Ratelimit-Reset: {reset}\\r\\n\\r\\n%s' '{{\"data\":{{\"rateLimit\":{{\"remaining\":0}}}}}}';;\n\
        *\"-X PUT\"*) : > {dir}/merged; {ok}; printf '%s' '{{\"merged\":true}}';;\n\
        *check-runs*) {ok}; printf '%s' '{{\"check_runs\":[]}}';;\n\
        *commits/*/status*) {ok}; printf '%s' '{{\"state\":\"success\",\"statuses\":[]}}';;\n\
        *rules/branches*) {ok}; printf '[]';;\n\
        *protection*) printf 'HTTP/2.0 404 Not Found\\r\\nX-Ratelimit-Remaining: 4000\\r\\n\\r\\n%s' '{{\"message\":\"Branch not protected\"}}';;\n\
        *\"repos/owner/repo/pulls/7\") {ok}; if [ -f {dir}/merged ]; then printf '%s' '{merged}'; else printf '%s' '{open}'; fi;;\n\
        *\"repos/owner/repo\") {ok}; printf '%s' '{{\"allow_squash_merge\":true,\"allow_merge_commit\":true,\"allow_rebase_merge\":false}}';;\n\
        *) echo 'GraphQL: API rate limit already exceeded for user ID 1.' >&2; exit 1;;\nesac\n", log = log.display(), dir = home.0.display())).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    (GhCli::at(program), log)
}

// spec: legacy.github-api-limit/merge-through-rest-when-graphql-is-spent
/// An accepted pull request whose merge GitHub's GraphQL limit refuses is merged through REST at
/// its head, recorded merged when REST reports it so, and no card reaches the user.
#[tokio::test]
async fn a_merge_the_graphql_limit_refuses_is_merged_through_rest_and_recorded_with_no_card() {
    let (home, domain, _) = presented("rest-merge", false);
    let (gh, log) = graphql_spent_gh(&home);
    accept(&domain);
    let mut merger = Merger::with(Duration::from_secs(3600), Duration::from_secs(3600));
    for _ in 0..3 {
        if task(&domain) == TaskState::Closing {
            break;
        }
        merger.merge_due(&*domain, &gh).await.unwrap();
    }
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(calls.lines().any(|call| call.contains("-X PUT repos/owner/repo/pulls/7/merge") && call.contains(&format!("-f sha={HEAD}"))), "{calls}");
    let state = domain.state().unwrap();
    let pr = &state.pull_requests[&PrId::from("pr")];
    assert_eq!((pr.state, pr.merged_head.as_deref()), (PrState::Merged, Some(HEAD)), "REST's merge is recorded: {calls}");
    assert_eq!(task(&domain), TaskState::Closing, "{:?}", state.tasks[&TaskId::from("t")]);
    assert!(problems(&domain).is_empty() && feedback(&domain).is_empty(), "no card: {:?} {:?}", problems(&domain), feedback(&domain));
}
