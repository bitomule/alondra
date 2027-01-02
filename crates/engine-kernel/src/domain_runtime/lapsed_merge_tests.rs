//! The daemon's log says why a merge the user accepted was taken away from them.
use super::*;

const HEAD: &str = "1111111111111111111111111111111111111111";
const PUSHED: &str = "2222222222222222222222222222222222222222";

fn must(runtime: &DomainRuntime, actor: Actor, command: Command) {
    let state = runtime.state().unwrap();
    let envelope = CommandEnvelope {
        protocol_version: PROTOCOL_VERSION,
        data_epoch: state.data_epoch.clone(),
        command_id: format!("c-{}", state.revision).into(),
        expected_revision: state.revision,
        command,
    };
    runtime.execute(&actor, &envelope, None, || Ok(())).unwrap();
}

fn accepted(home: &Path) -> DomainRuntime {
    let runtime = DomainRuntime::open_unwired(home).unwrap();
    let node = || Actor::Agent { agent_id: "a".into() };
    let user = || Actor::User { user_id: "u".into() };
    let orchestrator = || Actor::Orchestrator { generation: 0 };
    must(&runtime, orchestrator(), Command::CreateRequest { request_id: "r".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false });
    must(&runtime, Actor::System, Command::RegisterAgent { agent_id: "a".into(), name: "a".into(), at: 0 });
    must(&runtime, orchestrator(), Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: "t".into(), request_id: "r".into(), title: "Refunds".into(), agent_id: Some("a".into()), review_prs: false,
        dependencies: Default::default(), stack: None, launch: Some(LaunchPlan::new("node", "/tmp")),
    });
    must(&runtime, node(), Command::StartTask { task_id: "t".into() });
    must(&runtime, node(), Command::RegisterPr { task_id: "t".into(), pr_id: "pr-7".into(), host: "github.com".into(), repository: "owner/repo".into(),
        number: 7, head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
    must(&runtime, Actor::System, Command::ObservePrAddress { pr_id: "pr-7".into(), read: PrRead::Address { repository: "owner/repo".into() }, read_started_at: 1_000,
        verdict: PrAddressVerdict::Confirmed { key: ProviderPrKey("7".into()), locator: ProviderLocator("PR_7".into()), current_repository: "owner/repo".into(), branch: None } });
    must(&runtime, node(), Command::PresentResult { checklist: vec![], attachments: vec![], task_id: "t".into(), interaction_id: "final".into(), body: "Done".into(),
        targets: vec![DeliveryTarget::PullRequest { pr_id: "pr-7".into(), head: HEAD.into() }], is_final: true, nothing_to_review: false,
        card: CardSpec::delivery("Review the change", &[], true) });
    must(&runtime, Actor::System, Command::ObserveMergeVerdict { pr_id: "pr-7".into(), head: HEAD.into(), verdict: MergeVerdict::mergeable() });
    must(&runtime, user(), Command::AuthorizeMerge { authorization_id: "go".into(), presentation_id: "final".into(), pr_id: "pr-7".into(),
        expected_head: HEAD.into(), method: MergeMethod::Squash, despite_pending_message: false });
    runtime
}

// spec: merge-queue/standing-acceptance/the-log-says-that-an-acceptance-stands-again
#[test]
fn an_acceptance_that_stands_again_is_logged_once_with_the_pull_request() {
    alondra_core::clock::VirtualRuntime::new(1_000_000).unwrap().block_on(async {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir_all(&*home).unwrap();
        let runtime = accepted(&home);
        let targets = vec![DeliveryTarget::PullRequest { pr_id: "pr-7".into(), head: HEAD.into() }];
        must(&runtime, Actor::System, Command::SubmitFeedback { attachments: vec![], presentation_id: "final".into(), targets: targets.clone(),
            body: "Look again".into(), instruction: Instruction::Conflicts, merge_failure: Some(MergeFailure { number: 7, reason: "its checks failed".into() }) });
        let log = alondra_foundation::log::record_run();
        must(&runtime, Actor::Agent { agent_id: "a".into() }, Command::PresentResult { checklist: vec![], attachments: vec![], task_id: "t".into(),
            interaction_id: "again".into(), body: "Done".into(), targets, is_final: true, nothing_to_review: false,
            card: CardSpec::delivery("Review the change", &[], true) });
        let lines: Vec<String> = log.lines().into_iter().filter(|line| line.contains("owner/repo#7")).collect();
        let [line] = &lines[..] else { panic!("one line expected: {lines:?}") };
        assert!(line.ends_with("the merge of owner/repo#7 the user accepted stands again because nothing changed since"), "{line}");
    });
}

// spec: merge-queue/lapsed-merge/the-log-says-why-a-go-ahead-was-taken-away
#[test]
fn a_commit_that_takes_a_merge_away_is_logged_once_with_the_pull_request() {
    alondra_core::clock::VirtualRuntime::new(1_000_000).unwrap().block_on(async {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir_all(&*home).unwrap();
        let runtime = accepted(&home);
        let log = alondra_foundation::log::record_run();
        for _seen_twice in 0..2 {
            must(&runtime, Actor::System, Command::ObservePrState { pr_id: "pr-7".into(), head: PUSHED.into(), base: "main".into(), state: PrState::Open, merged_head: None });
        }
        let lines: Vec<String> = log.lines().into_iter().filter(|line| line.contains("owner/repo#7")).collect();
        let [line] = &lines[..] else { panic!("one line expected: {lines:?}") };
        assert!(line.ends_with("the merge of owner/repo#7 the user accepted no longer stands because its branch has new commits"), "{line}");
    });
}
