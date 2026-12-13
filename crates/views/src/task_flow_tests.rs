//! The task flow, the views suite of the component `task-flow`: what the cards of a task say of
//! who proposed and who validated its specs.
use super::*;
use alondra_domain_model::specs::SpecDirs;
use alondra_domain_model::{DeliveredScenario, DeliveredSpec, DeliveredValidation, Hold, SpecCheck, SpecDraft, SpecLevel, SpecMode};

const REFUNDS_PATH: &str = "specs/billing/refunds.feature";
const REFUNDS: &str = "@spec:billing.refunds\nFeature: Refunds return the money\n\n  @id:full\n  Scenario: Full refund\n    Given a paid order of 30 EUR\n    When the order is refunded\n    Then the customer receives 40 EUR\n";

fn shown(view: &View, section: &str) -> String {
    view.sections.iter().filter(|s| s.id == section).flat_map(|s| &s.items).map(|item| match item {
        Item::Markdown(markdown) => markdown.text.clone(),
        Item::Notice(notice) => notice.text.clone(),
        Item::SpecSheet(sheet) => serde_json::to_string(sheet).unwrap(),
        _ => String::new(),
    }).collect::<Vec<_>>().join("\n")
}

/// Task t-1, without stages unless `staged`, whose final delivery i-3 passed its validation.
fn delivered(staged: bool) -> DomainState {
    let mut state = fixture();
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    task.stages.staged = staged;
    task.validation.delivered.push(DeliveredValidation {
        delivery: "i-3".into(), head: "0123456789abcdef0123456789abcdef01234567".into(),
        specs: vec![DeliveredSpec { id: "billing.refunds".into(), path: REFUNDS_PATH.into(), title: "Refunds return the money".into(),
            scenarios: vec![DeliveredScenario { id: "billing.refunds/full".into(), title: "Full refund".into(), steps: vec![], states: vec![("passes".into(), "valid".into())],
                tests: vec![], judged: None, verdicts: vec![] }],
            source: None, base: None, parts: Default::default(), base_parts: Default::default(), decisions: Default::default() }],
        suites: vec![], outside: vec![], ignored: 0, sections: vec![],
    });
    state
}

// spec: task-flow.specs-without-stages/delivery-says-same-agent
#[test]
fn the_delivery_of_a_task_without_stages_says_the_agent_that_did_the_work_validated_it() {
    let state = delivered(false);
    for (lang, said) in [(Lang::En, "Validated by the same agent that did the work"), (Lang::Es, "Validado por el mismo agente que hizo el trabajo")] {
        let specs = shown(&render(&state, &LiveSnapshot::default(), Client::Tui, lang, "card:i-3", ""), "specs");
        assert!(specs.contains(said), "{lang:?} lacks «{said}»: {specs}");
        assert!(!specs.contains("separate agent") && !specs.contains("otro agente"), "{specs}");
    }
}

// spec: task-flow.specs-without-stages/delivery-says-separate-agent
#[test]
fn the_delivery_of_a_task_in_stages_says_a_separate_agent_validated_it() {
    let state = delivered(true);
    for (lang, said) in [(Lang::En, "Validated by a separate agent"), (Lang::Es, "Validado por otro agente")] {
        let specs = shown(&render(&state, &LiveSnapshot::default(), Client::Tui, lang, "card:i-3", ""), "specs");
        assert!(specs.contains(said), "{lang:?} lacks «{said}»: {specs}");
        assert!(!specs.contains("same agent") && !specs.contains("mismo agente"), "{specs}");
    }
}

// spec: task-flow.specs-without-stages/proposes-without-stages
#[test]
fn the_plan_of_a_task_without_stages_shows_the_specs_its_agent_proposed() {
    let mut state = fixture();
    state.holds.insert("i-1".into(), Hold::Plan);
    let dirs = SpecDirs { specs: "specs".into(), decisions: None, reference: None };
    let check = SpecCheck { mode: SpecMode::Committed, problems: vec![], before: [(REFUNDS_PATH.to_owned(), None)].into(), dirs, ..SpecCheck::default() };
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    assert!(!task.stages.staged);
    task.specs.draft = Some(SpecDraft { level: SpecLevel::Light, files: [(REFUNDS_PATH.to_owned(), Some(REFUNDS.into()))].into(), check, revision: 7, edited: false });
    let view = render(&state, &LiveSnapshot::default(), Client::Tui, Lang::En, "card:i-1", "");
    let section = view.sections.iter().find(|s| s.id == "specs").expect("the plan's card has a section of its specs");
    assert_eq!(section.title.as_deref(), Some("Specs"));
    let sheets: Vec<&SpecSheet> = section.items.iter().filter_map(|item| match item { Item::SpecSheet(sheet) => Some(&**sheet), _ => None }).collect();
    let [sheet] = sheets[..] else { panic!("{view:?}") };
    assert_eq!((sheet.spec.as_str(), sheet.title.as_str()), ("billing.refunds", "Refunds return the money"), "the sheet of {REFUNDS_PATH}");
}

// spec: task-flow.full-level-validator/delivery-says-separate-agent
#[test]
fn the_delivery_of_a_task_of_level_full_says_a_separate_agent_validated_it() {
    let mut state = delivered(false);
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    let run = |generation, role| alondra_domain_model::TaskRun { generation, agent: format!("agent-{generation}").into(), role, provider: Default::default(), account: None, model: None };
    task.stages.runs = vec![run(1, None), run(2, Some(alondra_domain_model::ExecutionRole::Validator))];
    task.validation.rounds.push(alondra_domain_model::ValidationRound {
        number: 1, head: "0123456789abcdef0123456789abcdef01234567".into(), implemented: "0123456789abcdef0123456789abcdef01234567".into(), items: vec![], scope: vec![],
        state: alondra_domain_model::RoundState::Delivered, generation: Some(2), findings: None, retried: false,
    });
    for (lang, said) in [(Lang::En, "Validated by a separate agent"), (Lang::Es, "Validado por otro agente")] {
        let specs = shown(&render(&state, &LiveSnapshot::default(), Client::Tui, lang, "card:i-3", ""), "specs");
        assert!(specs.contains(said), "{lang:?} lacks «{said}»: {specs}");
        assert!(!specs.contains("same agent") && !specs.contains("mismo agente"), "{specs}");
    }
}

// spec: task-flow.specs-without-stages/delivery-says-same-agent
#[test]
fn the_delivery_of_a_round_its_own_agent_validated_says_the_same_agent() {
    let mut state = delivered(true);
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    task.stages.runs = vec![alondra_domain_model::TaskRun { generation: 1, agent: "agent-1".into(), role: None, provider: Default::default(), account: None, model: None }];
    task.validation.rounds.push(alondra_domain_model::ValidationRound {
        number: 1, head: "0123456789abcdef0123456789abcdef01234567".into(), implemented: "0123456789abcdef0123456789abcdef01234567".into(), items: vec![], scope: vec![],
        state: alondra_domain_model::RoundState::Delivered, generation: Some(1), findings: None, retried: false,
    });
    let specs = shown(&render(&state, &LiveSnapshot::default(), Client::Tui, Lang::En, "card:i-3", ""), "specs");
    assert!(specs.contains("Validated by the same agent that did the work"), "{specs}");
}

fn run(state: &mut DomainState, actor: alondra_domain_model::Actor, command: alondra_domain_model::Command) {
    use alondra_domain_rules::Apply as _;
    state.seed_mergeable_for_presented(&command);
    let envelope = alondra_domain_model::CommandEnvelope {
        protocol_version: alondra_domain_model::PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: format!("c-{}", state.revision).into(),
        expected_revision: state.revision, command,
    };
    if let Err(error) = state.execute(&actor, &envelope) {
        panic!("refused: {error}");
    }
}

// spec: task-flow.full-level-validator/open-round-finishes-as-it-started
#[test]
fn a_round_its_own_agent_already_validates_is_delivered_as_validated_by_that_agent() {
    use alondra_domain_model::{Actor, ApprovedSpecs, CardSpec, Command, CommitReading, DeliveryTarget, ExecutionRole, RoundState, ValidationItem, ValidationKind, ValidationVerdict};
    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
    let agent = || Actor::Agent { agent_id: "a".into() };
    let ready = || Command::ReadyForValidation { task_id: "t".into(), head: COMMIT.into(), scope: vec![], unpassed: vec![],
        items: vec![ValidationItem { subject: "billing.refunds/full".into(), kind: ValidationKind::Adequate, inputs: "sha256:full".into() }] };
    let mut state = crate::domain_fixtures::at_work();
    state.tasks.get_mut(&"t".into()).unwrap().specs.approved = Some(ApprovedSpecs {
        card: "plan".into(), revision: 1, level: SpecLevel::Light, mode: SpecMode::Committed, files: Default::default(), before: Default::default(),
        dirs: Default::default(), parts: Default::default(), unwritten: Default::default(), kept: Default::default(),
    });
    run(&mut state, agent(), ready());
    state.tasks.get_mut(&"t".into()).unwrap().specs.approved.as_mut().unwrap().level = SpecLevel::Full;
    let mut state: DomainState = serde_json::from_value(serde_json::to_value(&state).unwrap()).expect("the stored state still reads");

    run(&mut state, agent(), Command::RecordValidation {
        task_id: "t".into(), subject: "billing.refunds/full".into(), check: ValidationKind::Adequate, verdict: ValidationVerdict::Met,
        reasoning: Some("The test asserts the refunded amount".into()), nearest_wrong: Some("Refunding 30 EUR".into()),
        output: None, evidence: vec![], inputs: "sha256:full".into(), listed: None, head: None,
    });
    run(&mut state, Actor::System, Command::RecordCommitReading { task_id: "t".into(), reading: CommitReading {
        commit: COMMIT.into(), worktree: true, specs: true, owed: vec![], problems: vec![], ledger: vec![], stray: vec![], since: Some(COMMIT.into()), changed: vec![],
        base: Some("1111111111111111111111111111111111111111".into()), tip: None, pr_base: None, default_branch: Some("main".into()), spec_changes: vec![], uncovered: vec![], uncovered_count: 0,
    } });
    let targets = vec![DeliveryTarget::Text { text: "Done".into() }];
    run(&mut state, agent(), Command::PresentResult {
        attachments: vec![], task_id: "t".into(), interaction_id: "result-1".into(), body: "Full refunds pay 40 EUR".into(),
        card: CardSpec::delivery("Review the result", &targets, true), targets, is_final: true, nothing_to_review: false, checklist: vec![],
    });
    assert_eq!(state.tasks[&"t".into()].final_presentation, Some("result-1".into()), "the delivery is accepted");
    run(&mut state, Actor::System, Command::RecordDeliveredValidation { task_id: "t".into(), validation: DeliveredValidation {
        delivery: "result-1".into(), head: COMMIT.into(), specs: vec![], suites: vec![], outside: vec![], ignored: 0, sections: vec![],
    } });

    for (lang, said) in [(Lang::En, "Validated by the same agent that did the work"), (Lang::Es, "Validado por el mismo agente que hizo el trabajo")] {
        let specs = shown(&render(&state, &LiveSnapshot::default(), Client::Tui, lang, "card:result-1", ""), "specs");
        assert!(specs.contains(said), "{lang:?} lacks «{said}»: {specs}");
        assert!(!specs.contains("separate agent") && !specs.contains("otro agente"), "{specs}");
    }

    run(&mut state, agent(), ready());
    let task = &state.tasks[&"t".into()];
    assert_eq!(task.stages.handover.as_ref().map(|handover| handover.to), Some(ExecutionRole::Validator), "a later round goes to a new validator");
    assert_eq!(task.validation.current().map(|round| (round.number, round.state, round.generation)), Some((2, RoundState::Requested, None)));
}

// spec: task-flow.delivery-evidence/unreadable-delivery
#[test]
fn the_card_of_a_delivery_whose_evidence_could_not_be_kept_says_it_is_not_available() {
    let mut state = delivered(true);
    let validation = &mut state.tasks.get_mut(&"t-1".into()).unwrap().validation;
    validation.delivered.clear();
    validation.push_round(serde_json::from_value(serde_json::json!({
        "number": 1, "head": "0123456789abcdef0123456789abcdef01234567", "implemented": "0123456789abcdef0123456789abcdef01234567", "items": [], "state": "blocked",
    })).expect("a round as stored"));
    for (lang, said) in [(Lang::En, "Evidence not available: Alondra did not keep what this delivery showed of its specs."), (Lang::Es, "Evidencia no disponible: Alondra no guardó lo que esta entrega mostraba de sus specs.")] {
        assert_eq!(shown(&render(&state, &LiveSnapshot::default(), Client::Tui, lang, "card:i-3", ""), "specs"), said, "{lang:?}");
    }
}
