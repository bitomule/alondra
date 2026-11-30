//! A plan held for the orchestrator's review, as the tests here and in the server set it up. No
//! library carries it: each test crate compiles this file as a module, and gives it
//! `crate::test_support` and `crate::engine_opening`.
use alondra_domain_model::TaskId;
use alondra_engine_ports::Runtime;
use alondra_daemon_engine_model::LaunchPlan;
use alondra_engine_kernel::domain_runtime::DomainRuntime;
use alondra_domain_model::{
    Actor, CardKind, CardSpec, Command, CommandEnvelope, PROTOCOL_VERSION, PlanReviewOutcome, QuestionOption, Recipient, Scope, SuggestionDecision,
};
use std::collections::{BTreeMap, BTreeSet};


pub fn run(domain: &dyn Runtime, actor: Actor, id: &str, command: Command) -> Result<(), alondra_domain_model::DomainError> {
    let state = domain.state();
    domain.execute(&actor, &CommandEnvelope {
        protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: id.into(),
        expected_revision: state.revision, command,
    }, None, || Ok(())).map(drop).map_err(|error| match error {
        alondra_engine_ports::journal::StoreError::Domain(error) => error,
        alondra_engine_ports::journal::StoreError::Storage(error) => panic!("{error:#}"),
    })
}

pub fn must(domain: &dyn Runtime, actor: Actor, id: &str, command: Command) {
    let shown = format!("{command:?}");
    if let Err(error) = run(domain, actor, id, command) {
        panic!("{shown} was refused: {error:?}");
    }
}

pub fn orchestrator() -> Actor {
    Actor::Orchestrator { generation: 0 }
}

pub fn plan(name: &str, mission: &str) -> LaunchPlan {
    LaunchPlan { mission: Some(mission.into()), ..LaunchPlan::new(name, "/tmp") }
}

pub fn task(domain: &dyn Runtime, id: &str, agent: Option<&str>, dependencies: &[&str], mission: &str) {
    must(domain, orchestrator(), &format!("create-{id}"), Command::CreateTask { priority: Default::default(),
        task_id: id.into(), request_id: "r".into(), title: format!("Redraft index · Phase {}", id.to_uppercase()), agent_id: agent.map(Into::into),
        review_prs: false, dependencies: dependencies.iter().map(|d| TaskId::from(*d)).collect(), stack: None, launch: Some(plan(id, mission)),
        plan_items: None, continues: None,
    });
}

/// 15 October: phase B of Redraft's index, with C, D and E waiting on plans written for the 360 px copy.
pub fn redraft() -> (crate::test_support::Directory, DomainRuntime) {
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    let domain = crate::engine_opening::open(&home).unwrap();
    must(&domain, Actor::System, "agent", Command::RegisterAgent { agent_id: "a".into(), name: "Phase B".into(), at: 0 });
    must(&domain, Actor::User { user_id: "u".into() }, "request", Command::CreateRequest {
        request_id: "r".into(), body: "Redraft index".into(), auto_merge: false, maintenance: false, message: false });
    must(&domain, orchestrator(), "title", Command::TitleRequest { request_id: "r".into(), title: "Redraft index".into() });
    task(&domain, "b", Some("a"), &[], "Shadow mode with the 360 px copy");
    must(&domain, Actor::Agent { agent_id: "a".into() }, "start", Command::StartTask { task_id: "b".into() });
    task(&domain, "c", None, &["b"], "Phase C: group with prints of the 360 px copy");
    task(&domain, "d", None, &["c"], "Phase D: 360 px everywhere");
    task(&domain, "e", None, &["d"], "Phase E: drop the old engine");
    must(&domain, Actor::Agent { agent_id: "a".into() }, "ask", Command::AskQuestion {
        attachments: vec![], interaction_id: "decision-1".into(), scope: Scope::Task { task_id: "b".into() }, recipient: Recipient::User,
        body: "Only 11 of 21 groups match with the 360 px copy".into(), blocking: true,
        options: vec![
            QuestionOption { id: "threshold".into(), label: "Adjust the threshold and repeat".into(), description: None },
            QuestionOption { id: "plan-512".into(), label: "Alternative plan: 512 px prints".into(), description: None },
        ],
        card: CardSpec::new(CardKind::Decide, "Decide the index's next step").why("Phase C starts after it"),
    });
    must(&domain, Actor::User { user_id: "u".into() }, "answer", Command::AnswerQuestion {
        attachments: vec![], interaction_id: "decision-1".into(), option_id: "plan-512".into(), inputs: BTreeMap::new() });
    (home, domain)
}

pub fn settle(domain: &dyn Runtime, id: &str, task: &str, outcome: PlanReviewOutcome) -> Result<(), alondra_domain_model::DomainError> {
    run(domain, orchestrator(), id, Command::SettlePlanReview { review_id: "decision-1".into(), task_id: task.into(), outcome })
}
