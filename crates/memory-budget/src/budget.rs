use crate::allocation::kept_by;
use crate::home::{Home, REALISTIC};
use crate::runtime::open;

const CEILING: i64 = 64 * 1024 * 1024;

// spec: daemon-memory/budget/realistic-home-at-rest
#[test]
fn the_realistic_home_fits_in_64_mb_at_rest() {
    let home = Home::realistic();

    let (runtime, kept) = kept_by(|| {
        let runtime = open(&home);
        runtime.read();
        runtime
    });

    assert!(kept <= CEILING, "the realistic HOME keeps {kept} bytes allocated once opened, over the {CEILING} of the ceiling");
    drop(runtime);
}

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const BASE: &str = "fedcba9876543210fedcba9876543210fedcba98";
const GROWTH: i64 = 4 * 1024 * 1024;

/// The n-th task of the week: created, started, asking and answered, delivering a pull request
/// with a validation, specs and stages, merged and done.
fn work_one_task(runtime: &alondra_engine_kernel::domain_runtime::DomainRuntime, n: usize) {
    use crate::runtime::{run, user};
    use alondra_domain_model::*;
    let (task, node, request, pr) = (TaskId::from(format!("week-{n}")), AgentId::from(format!("week-node-{n}")), RequestId::from(format!("week-request-{n}")), PrId::from(format!("week-pr-{n}")));
    let orchestrator = Actor::Orchestrator { generation: 0 };
    let node_actor = Actor::Agent { agent_id: node.clone() };
    let step = |actor: &Actor, name: &str, command: Command| {
        run(runtime, actor, &format!("week-{n}-{name}"), command).unwrap_or_else(|error| panic!("task {n}, step {name}: {error:?}"));
    };
    step(&Actor::System, "node", Command::RegisterAgent { agent_id: node.clone(), name: format!("Week node {n}"), at: 0 });
    step(&orchestrator, "request", Command::CreateRequest { request_id: request.clone(), body: format!("Week work {n}"), auto_merge: false, maintenance: false, message: false });
    step(&orchestrator, "task", Command::CreateTask {
        priority: Default::default(), plan_items: None, continues: None, task_id: task.clone(), request_id: request, title: format!("Week task {n}"),
        agent_id: Some(node.clone()), review_prs: true, dependencies: Default::default(), stack: None, launch: Some(LaunchPlan::new("node", "/tmp")),
    });
    step(&Actor::System, "stages", Command::RecordTaskStages { task_id: task.clone(), staged: false, reason: "Simple work in one go".into(), selections: Default::default() });
    let question = InteractionId::from(format!("week-{n}-question"));
    step(&node_actor, "ask", Command::AskQuestion {
        attachments: vec![], interaction_id: question.clone(), scope: Scope::Task { task_id: task.clone() }, recipient: Recipient::User,
        body: "Which way goes first?".into(), blocking: true,
        options: vec![QuestionOption { id: "first".into(), label: "The first way".into(), description: None }, QuestionOption { id: "second".into(), label: "The second way".into(), description: None }],
        card: CardSpec::new(CardKind::Decide, "Choose the way to go first").why("The node goes on once it knows"),
    });
    step(&user(), "answer", Command::AnswerQuestion { attachments: vec![], interaction_id: question, option_id: "first".into(), inputs: Default::default() });
    step(&node_actor, "specs", Command::ProposeSpecs {
        task_id: task.clone(), level: SpecLevel::Light,
        files: vec![SpecFile::of(format!("specs/week/task-{n}.feature"), Some("Feature: The week's work\n  Scenario: It is done\n".into()))],
        check: SpecCheck { mode: SpecMode::Uncommitted, ..SpecCheck::default() }, summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) });
    step(&node_actor, "pr", Command::RegisterPr {
        task_id: task.clone(), pr_id: pr.clone(), host: "github.com".into(), repository: "owner/repo".into(), number: 10_000 + n as u64, head: HEAD.into(),
        base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
    });
    let reading: CommitReading = serde_json::from_value(serde_json::json!({
        "commit": HEAD, "specs": true, "base": BASE, "tip": BASE, "pr_base": "main", "default_branch": "main",
    })).unwrap();
    step(&Actor::System, "reading", Command::RecordCommitReading { task_id: task.clone(), reading });
    let item = ValidationItem { subject: "week/suite".into(), kind: ValidationKind::Suite, inputs: format!("sha256:{n:064x}") };
    step(&node_actor, "ready", Command::ReadyForValidation { pull_request: None, task_id: task.clone(), head: HEAD.into(), items: vec![item.clone()], scope: vec![], unpassed: vec![], own_decisions: None, language: None });
    step(&node_actor, "validate", Command::RecordValidation {
        task_id: task.clone(), subject: item.subject, check: item.kind, verdict: ValidationVerdict::Met, reasoning: None, nearest_wrong: None,
        output: Some("ok".into()), evidence: vec![], inputs: item.inputs, listed: None, head: None,
    });
    let targets = vec![DeliveryTarget::PullRequest { pr_id: pr.clone(), head: HEAD.into() }];
    let delivery = InteractionId::from(format!("week-{n}-result"));
    step(&node_actor, "present", Command::PresentResult {
        attachments: vec![], task_id: task.clone(), interaction_id: delivery.clone(), body: format!("Week task {n} is done"), targets: targets.clone(),
        is_final: true, nothing_to_review: false, checklist: vec![], card: CardSpec::delivery("Review the result", &targets, true),
    });
    step(&user(), "accept", Command::AcceptDelivery { presentation_id: delivery, targets });
    step(&Actor::System, "merged", Command::ObservePrState { pr_id: pr, head: HEAD.into(), base: "main".into(), state: PrState::Merged, merged_head: Some(HEAD.into()) });
    step(&Actor::System, "end", Command::RecordNodeEnd { task_id: task, end: NodeEnd::Closed, agent_id: None });
}

// spec: daemon-memory/budget/seven-days-grow-little
#[test]
fn seven_days_of_work_grow_memory_by_at_most_4_mb() {
    use crate::home::{DAY, NOW};
    use alondra_foundation::clock;
    let home = Home::realistic();
    let time = clock::VirtualRuntime::new(NOW).unwrap();
    let _entered = time.enter();
    let before = crate::allocation::live();
    let runtime = open(&home);
    runtime.read();
    let start = crate::allocation::live() - before;

    for n in 0..300 {
        work_one_task(&runtime, n);
        time.block_on(clock::advance(std::time::Duration::from_millis((7 * DAY / 300) as u64)));
    }

    runtime.read();
    let end = crate::allocation::live() - before;
    let state = runtime.state().unwrap();
    let done = (0..300).filter(|n| state.tasks[&alondra_domain_model::TaskId::from(format!("week-{n}"))].state == alondra_domain_model::TaskState::Done).count();
    assert_eq!(done, 300, "every task of the week is done");
    drop(state);
    assert!(end - start <= GROWTH, "a week of work grew the memory kept from {start} to {end} bytes");
}
