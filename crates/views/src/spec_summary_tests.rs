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
        check: Some(Box::new(draft.check)), card: Some("i-1".into()), words: None, summary: Some(summary()), by_user: None,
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

// spec: spec-summaries/card/no-file-sheets [unit]
#[test]
fn the_change_card_holds_the_summary_and_no_file() {
    for capabilities in ["spec_map", "probata_map", ""] {
        let view = viewed(capabilities);
        let shown = serde_json::to_string(&view).unwrap();
        assert!(view.tabs.is_empty() && view.sections.iter().all(|section| section.id != "specs" && section.id != "spec_map"), "{shown}");
        assert!(!shown.contains("spec_sheet") && !shown.contains("specs/billing"), "{shown}");
        assert!(texts(&view, "content").contains("| 40 quiet pull requests | 4 calls an hour | 8 calls an hour |"), "{shown}");
        assert!(shown.contains("Approve the change") && shown.contains("Keep the approved specs") && shown.contains("See the specs"), "{shown}");
    }
}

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

// spec: spec-summaries/card/plan-card [unit]
#[test]
fn a_plan_card_shows_the_whole_summary_of_its_specs_and_no_path() {
    let mut state = amended_plan(0);
    let mut proposed = summary();
    proposed.technical = Some("It also adjusts which files the spec covers".into());
    proposed.blocks.push(serde_json::from_value(serde_json::json!({ "kind": "mermaid", "mermaid": "flowchart LR\n  push --> read" })).unwrap());
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.draft.as_mut().unwrap().summary = Some(proposed);
    let view = render(&state, &LiveSnapshot::default(), Client::Tui, Lang::En, "card:i-1", "");
    let shown = texts(&view, "specs");
    let parts = ["*The agent's explanation, not taken from the specs*", "Alondra reads GitHub more often", "| 40 quiet pull requests | 4 calls an hour | 8 calls an hour |", "push --> read", "With 4 calls an hour", "It also adjusts which files the spec covers"];
    let found: Vec<_> = parts.iter().map(|part| shown.find(part).unwrap_or_else(|| panic!("{part}: {shown}"))).collect();
    assert!(!shown.contains("specs/billing"), "{found:?} {shown}");
}

// spec: spec-summaries/agents-words/marked [unit]
#[test]
fn a_plan_card_says_whose_words_its_summary_is_under_what_alondra_counts() {
    let mut state = amended_plan(0);
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.draft.as_mut().unwrap().summary = Some(summary());
    for (lang, line) in [(Lang::En, "*The agent's explanation, not taken from the specs*"), (Lang::Es, "*Explicación del agente, no sale de las specs*")] {
        let shown = texts(&render(&state, &LiveSnapshot::default(), Client::Tui, lang, "card:i-1", ""), "specs");
        let at = shown.find(line).unwrap_or_else(|| panic!("{shown}"));
        assert_eq!(shown.matches(line).count(), 1);
        assert!(shown[..at].contains("spec"), "the count of the specs is above it: {shown}");
        assert!(shown[at + line.len()..].trim_start().starts_with("**Alondra reads GitHub more often"), "{shown}");
    }
}
