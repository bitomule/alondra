//! The task flow, the views suite of the component `task-flow`: what the cards of a task say of
//! who proposed and who validated its specs.
use super::*;
use alondra_domain_model::specs::SpecDirs;
use alondra_domain_model::{RunningReason, DeliveredScenario, DeliveredSpec, DeliveredValidation, Hold, SpecCheck, SpecDraft, SpecLevel, SpecMode};

#[path = "task_flow_tests/delivery_coverage_tests.rs"]
mod delivery_coverage_tests;
#[path = "task_flow_tests/finished_checks_tests.rs"]
mod finished_checks_tests;
#[path = "task_flow_tests/github_reads_tests.rs"]
mod github_reads_tests;
#[path = "task_flow_tests/probata_delivery_tests.rs"]
mod probata_delivery_tests;
#[path = "task_flow_tests/running_reason_tests.rs"]
mod running_reason_tests;
#[path = "task_flow_tests/spec_proposals_tests.rs"]
mod spec_proposals_tests;
#[path = "task_flow_tests/specs_without_stages_tests.rs"]
mod specs_without_stages_tests;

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
        suites: vec![], outside: vec![], ignored: 0, sections: vec![], probata: None,
    });
    state
}

/// Task t-1 in progress for `reason`, with no card.
fn running(reason: RunningReason) -> DomainState {
    let mut state = fixture();
    state.interactions.clear();
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    task.final_presentation = None;
    task.state = TaskState::Running;
    task.running_reason = Some(reason);
    state
}

/// The line of t-1 as `client` reads it: the iPhone has it on the row's activity line.
fn line(state: &DomainState, client: Client, lang: Lang) -> String {
    let (_, row) = active_row(state, &LiveSnapshot::default(), client, lang, "t-1");
    match client {
        Client::Ios => row.children.iter().find(|child| child.id == "activity").map(|child| child.title.clone()),
        _ => row.subtitle,
    }.unwrap_or_default()
}

/// The line of the task of `command_runs_tests::running_a_command` as `client` reads it, and the
/// block of the list it sits in.
fn command_line(state: &DomainState, client: Client, lang: Lang) -> (String, String) {
    let (block, row) = active_row(state, &LiveSnapshot::default(), client, lang, "t");
    let line = match client {
        Client::Ios => active_rows(state, &LiveSnapshot::default(), client, lang).into_iter()
            .find(|(_, child)| child.id == "activity").map(|(_, child)| child.title),
        _ => row.subtitle,
    };
    (block, line.unwrap_or_default())
}

const BILLING_PATH: &str = "specs/billing/billing.feature";
const BILLING: &str = "Feature: Billing\n\n  @unit @review\n  Scenario: Refund what is left\n    Given a paid order of 30 EUR with 18 EUR refunded\n    When the rest is refunded\n    Then the customer receives 12 EUR\n";
const METHODS_PATH: &str = "specs/probata.toml";

#[test]
fn a_delivery_says_which_judgments_were_the_users() {
    let mut state = delivered(true);
    let scenario = |kind| DeliveredScenario { id: "billing/sheet".into(), title: "The refund sheet".into(), steps: vec![], states: vec![("judged:capture".into(), "valid".into())], tests: vec![], judged: Some("capture".into()),
        verdicts: vec![alondra_domain_model::DeliveredVerdict { kind, verdict: alondra_domain_model::ValidationVerdict::Met, reasoning: None, nearest_wrong: None, evidence: vec!["captures/sheet.png".into()], captures: vec![] }] };
    for (kind, en, es) in [(alondra_domain_model::ValidationKind::Person, ["yours or a validator's", "you judged for"], ["tuyo o de un validador", "que juzgaste para"]),
        (alondra_domain_model::ValidationKind::Judged, ["is a validator's verdict", "the validator judged for"], ["es el veredicto de un validador", "que el validador juzgó para"])] {
        state.tasks.get_mut(&"t-1".into()).unwrap().validation.delivered[0].specs = vec![DeliveredSpec { id: "billing".into(), path: BILLING_PATH.into(), title: "billing".into(), scenarios: vec![scenario(kind)],
            source: None, base: None, parts: Default::default(), base_parts: Default::default(), decisions: Default::default() }];
        for (lang, [sentence, alt]) in [(Lang::En, en), (Lang::Es, es)] {
            let card = serde_json::to_string(&render(&state, &LiveSnapshot::default(), Client::Tui, lang, "card:i-3", "")).unwrap();
            assert!(card.contains(sentence), "{lang:?} {kind:?} lacks «{sentence}»: {card}");
            let sheet = serde_json::to_string(&render(&state, &LiveSnapshot::default(), Client::Tui, lang, "delivery_spec:i-3:billing", "")).unwrap();
            assert!(sheet.contains(alt), "{lang:?} {kind:?} lacks «{alt}»: {sheet}");
        }
    }
}

/// Task t-1 in progress for `reason`, whose node was told that the checks of `numbers` failed.
fn told_its_checks_failed(numbers: &[u64], reason: RunningReason) -> DomainState {
    use alondra_domain_model::{ChecksNews, ChecksRun, ObservedChecks, PrId};
    let mut state = running(reason);
    let pr = pr_fixture().pull_requests.into_values().next().unwrap();
    for number in numbers {
        let id = PrId::from(format!("example/repo#{number}").as_str());
        let of = alondra_domain_model::PullRequest { id: id.clone(), number: *number, ..pr.clone() };
        let run = ChecksRun::Finished { failed: vec!["lint".into()], optional: vec![] };
        state.pr_checks.insert(id.clone(), ObservedChecks { head: of.head.clone(), run, news: ChecksNews::Told });
        state.pull_requests.insert(id, of);
    }
    state
}
