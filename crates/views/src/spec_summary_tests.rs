//! The card of a change to approved specs draws the author's plain summary and no spec file.
use super::spec_view_tests::{amended_plan, texts};
use super::*;
use alondra_domain_model::spec_card::SpecCard;
use alondra_domain_model::spec_summary::SpecSummary;
use alondra_domain_model::{AmendmentState, Author, CardSpec, SpecAmendment, SystemCard};
use alondra_view_model::ClientCapabilities;

fn summary() -> SpecSummary {
    serde_json::from_value(serde_json::json!({
        "headline": "Alondra reads GitHub more often when many pull requests are open",
        "why": "With 4 calls an hour a merged pull request stayed up to 15 minutes in the inbox", "language": "en",
        "blocks": [{ "kind": "before_after", "rows": [{ "case": "40 quiet pull requests", "before": "4 calls an hour", "after": "8 calls an hour" }] }],
    })).unwrap()
}

/// Task t-1 whose card i-1 asks to approve a change of its spec, with the author's summary.
fn change_card() -> DomainState {
    let mut state = amended_plan(0);
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    let draft = task.specs.draft.take().unwrap();
    task.specs.amendments.push(SpecAmendment {
        id: "a1".into(), reason: "Refund in two steps".into(), state: AmendmentState::Proposed, files: draft.files, before: draft.check.before.clone(),
        check: Some(Box::new(draft.check)), card: Some("i-1".into()), words: None, summary: Some(summary()),
    });
    state.holds.remove(&"i-1".into());
    let spec_card = SpecCard::Amendment { task: "t-1".into(), id: "a1".into() };
    let own = CardSpec { system: Some(SystemCard::SpecChange), ..spec_card.card(&state.tasks[&"t-1".into()], Lang::En) };
    let card = state.interactions.get_mut(&"i-1".into()).unwrap();
    card.author = Author::System;
    card.system_card = Some(SystemCard::SpecChange);
    card.card = own;
    card.payload = InteractionPayload::Question { options: spec_card.options(Lang::En), answer: None };
    card.body = spec_card.to_body();
    state
}

fn viewed(capabilities: &str) -> View {
    let mut view = render(&change_card(), &LiveSnapshot::default(), Client::Tui, Lang::En, "card:i-1", "");
    ClientCapabilities::parse(capabilities).unwrap().adapt_view(&mut view, Lang::En);
    view
}

// spec: spec-summaries.card/no-file-sheets
#[test]
fn a_client_that_does_not_draw_the_map_gets_the_summary_and_no_file() {
    let view = viewed("");
    let shown = serde_json::to_string(&view).unwrap();
    assert!(view.sections.iter().all(|section| section.id != "specs" && section.id != "spec_map"), "{shown}");
    assert!(!shown.contains("SpecSheet") && !shown.contains("Partial refunds") && !shown.contains("specs/billing"), "{shown}");
    assert!(texts(&view, "content").contains("| 40 quiet pull requests | 4 calls an hour | 8 calls an hour |"), "{shown}");
    assert!(shown.contains("Approve the change") && shown.contains("Keep the approved specs"), "{shown}");
}

// spec: spec-summaries.card/spanish-words
#[test]
fn the_row_that_opens_the_summary_is_labelled_in_the_users_language() {
    let state = change_card();
    let row = |lang| {
        let view = render(&state, &LiveSnapshot::default(), Client::Tui, lang, "card:i-1", "");
        let card = view.sections.iter().flat_map(|section| &section.items).find_map(|item| if let Item::Card(card) = item { Some(card.clone()) } else { None });
        card.expect("the view draws the card").content_row.expect("the card has its row").summary
    };
    assert_eq!(row(Lang::En), "What changes and why");
    assert_eq!(row(Lang::Es), "Qué cambia y por qué");
}

// spec: spec-summaries.card/change-tab
#[test]
fn a_client_that_draws_the_map_keeps_its_tabs_with_the_summary_in_change() {
    let view = viewed("spec_map");
    assert_eq!(view.tabs.iter().map(|tab| tab.title.as_str()).collect::<Vec<_>>(), ["Specs", "Change"]);
    let in_tab = |tab: &str| view.sections.iter().filter(|section| section.tab.as_deref() == Some(tab)).map(|section| section.id.as_str()).collect::<Vec<_>>();
    assert_eq!(in_tab("specs"), ["spec_map"]);
    assert!(in_tab("change").contains(&"content"), "{:?}", in_tab("change"));
    assert!(texts(&view, "content").contains("**Why**\n\nWith 4 calls an hour"), "the Change tab holds the summary as the card's body draws it");
}

const BOUNDARY: &str = include_str!("../../../specs/spec-summaries/boundary.toml");

// spec: spec-summaries.boundary/depends-on-engine-and-flow
#[test]
fn the_components_the_summaries_depend_on_are_the_spec_engine_and_the_task_flow() {
    let boundary: toml::Table = BOUNDARY.parse().expect("the boundary of spec-summaries reads");
    let depends_on: Vec<&str> = boundary["depends_on"].as_array().unwrap().iter().map(|value| value.as_str().unwrap()).collect();
    assert_eq!(depends_on, ["spec-engine", "task-flow"]);
}
