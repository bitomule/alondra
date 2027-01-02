//! The card of a change to approved specs draws the author's plain summary and no spec file.
use super::spec_view_tests::{amended_plan, texts};
use super::*;
use alondra_domain_model::spec_card::SpecCard;
use alondra_domain_model::spec_summary::SpecSummary;
use alondra_domain_model::{AmendmentState, Author, CardSpec, DeliveryTarget, InteractionPayload, SpecAmendment, SystemCard};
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
    let title = amended_plan(0).tasks[&"t-1".into()].title.clone();
    change_card_saying(&title, summary(), Lang::En)
}

/// `change_card` of the task `title`, with what `summary` says, written in `lang`.
pub(super) fn change_card_saying(title: &str, summary: SpecSummary, lang: Lang) -> DomainState {
    let mut state = amended_plan(0);
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    task.title = title.into();
    let draft = task.specs.draft.take().unwrap();
    task.specs.amendments.push(SpecAmendment {
        id: "a1".into(), reason: "Refund in two steps".into(), state: AmendmentState::Proposed, files: draft.files, before: draft.check.before.clone(),
        check: Some(Box::new(draft.check)), card: Some("i-1".into()), words: None, summary: Some(summary), by_user: None,
    });
    state.holds.remove(&"i-1".into());
    let spec_card = SpecCard::Amendment { task: "t-1".into(), id: "a1".into() };
    let own = CardSpec { system: Some(SystemCard::SpecChange), ..spec_card.card(&state.tasks[&"t-1".into()], lang) };
    let card = state.interactions.get_mut(&"i-1".into()).unwrap();
    card.author = Author::System;
    card.system_card = Some(SystemCard::SpecChange);
    card.card = own;
    card.payload = InteractionPayload::Question { options: spec_card.options(lang), answer: None };
    card.body = spec_card.to_body();
    state
}

fn viewed(capabilities: &str) -> View {
    let mut view = render(&change_card(), &LiveSnapshot::default(), Client::Tui, Lang::En, "card:i-1", "");
    ClientCapabilities::parse(capabilities).unwrap().adapt_view(&mut view, Lang::En);
    view
}

// spec: spec-summaries/card/no-file-sheets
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

// spec: spec-summaries/card/plan-card
#[test]
fn a_plan_card_shows_the_whole_summary_of_its_specs_and_no_path() {
    let mut state = amended_plan(0);
    let mut proposed = summary();
    proposed.technical = Some("It also adjusts which files the spec covers".into());
    proposed.blocks.push(serde_json::from_value(serde_json::json!({ "kind": "mermaid", "mermaid": "flowchart LR\n  push --> read" })).unwrap());
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.draft.as_mut().unwrap().summary = Some(proposed);
    let view = render(&state, &LiveSnapshot::default(), Client::Tui, Lang::En, "card:i-1", "");
    let shown = texts(&view, "summary");
    let parts = ["Alondra reads GitHub more often", "| 40 quiet pull requests | 4 calls an hour | 8 calls an hour |", "push --> read", "With 4 calls an hour", "It also adjusts which files the spec covers"];
    let found: Vec<_> = parts.iter().map(|part| shown.find(part).unwrap_or_else(|| panic!("{part}: {shown}"))).collect();
    assert!(found.is_sorted() && !shown.contains("specs/billing"), "{found:?} {shown}");
    let ids: Vec<&str> = view.sections.iter().map(|section| section.id.as_str()).collect();
    assert_eq!(&ids[..3], ["card", "summary", "content"], "{ids:?}");
    let detail = serde_json::to_string(&view.sections[1..]).unwrap();
    assert_eq!(detail.matches("Alondra reads GitHub more often").count(), 1, "{detail}");
}

// spec: card-reading/plan-detail/with-specs-their-summary-opens-the-card
#[test]
fn with_specs_their_summary_opens_the_card_and_the_plan_follows() {
    let mut state = amended_plan(0);
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.draft.as_mut().unwrap().summary = Some(summary());
    let plan = "Today it opens blank.\n\n- [ ] Shorten long code\n\n## How\n\nWith one walk.\n";
    state.interactions.get_mut(&"i-1".into()).unwrap().card.content.as_mut().unwrap().body = plan.into();
    let view = render(&state, &LiveSnapshot::default(), Client::Mac, Lang::En, "card:i-1", "");
    let ids: Vec<&str> = view.sections.iter().map(|section| section.id.as_str()).filter(|id| ["summary", "content", "plan_work", "plan_detail_1", "specs"].contains(id)).collect();
    assert_eq!(ids, ["summary", "content", "plan_work", "plan_detail_1", "specs"], "{view:?}");
    let shown = serde_json::to_string(&view).unwrap();
    assert_eq!(shown.matches(r#""key":"task_specs:t-1""#).count(), 1, "{shown}");
}

fn faster_search() -> SpecSummary {
    serde_json::from_value(serde_json::json!({
        "headline": "A search answers in half the time", "why": "It read every file twice", "technical": "The index is kept", "language": "en",
        "blocks": [{ "kind": "before_after", "rows": [{ "case": "1,000 files", "before": "2 s", "after": "1 s" }] }, { "kind": "mermaid", "mermaid": "flowchart LR\n  ask --> index" }],
    })).unwrap()
}

/// `state` with its final result i-3 saying "Detail of the work" under `summary`.
pub(super) fn resulting(mut state: DomainState, summary: Option<SpecSummary>) -> DomainState {
    state.revision = 10;
    state.tasks.get_mut(&"t-1".into()).unwrap().state = alondra_domain_model::TaskState::ForYourReview;
    let result = state.interactions.get_mut(&"i-3".into()).unwrap();
    result.body = "Detail of the work".into();
    result.author = Author::Agent { agent_id: "a-1".into() };
    result.blocking = false;
    if let InteractionPayload::Delivery { targets, .. } = &mut result.payload
        && targets.is_empty()
    {
        targets.push(DeliveryTarget::Text { text: "Detail of the work".into() });
    }
    result.card = CardSpec::delivery("Detail of the work", &[], true);
    result.card.need = "Review the result".into();
    result.card.content = Some(alondra_domain_model::CardContent { kind: alondra_domain_model::ContentKind::Report, summary: None, body: "Detail of the work".into() });
    result.card.summary = summary.map(Box::new);
    state
}

fn section_holding(view: &View, text: &str) -> usize {
    view.sections.iter().skip(1).position(|section| serde_json::to_string(section).unwrap().contains(text)).unwrap_or_else(|| panic!("no {text}: {view:?}"))
}

// spec: spec-summaries/result/opens-the-card
#[test]
fn the_card_of_a_result_opens_with_its_summary() {
    let mut pr = pr_fixture();
    for review in ["i-5", "i-6"] {
        pr.interactions.remove(&review.into());
    }
    for (state, key) in [(fixture(), "card:i-3"), (pr, "card:pr-1")] {
        let state = resulting(state, Some(faster_search()));
        for client in [Client::Tui, Client::Ios, Client::Mac] {
            let view = render(&state, &LiveSnapshot::default(), client, Lang::En, key, "");
            assert_eq!(view.sections[1].id, "summary", "{key} {client:?}: {view:?}");
            let shown = texts(&view, "summary");
            let at: Vec<usize> = ["A search answers in half the time", "| 1,000 files | 2 s | 1 s |", "ask --> index", "**Why**", "It read every file twice", "Technical note: The index is kept"]
                .iter().map(|part| shown.find(part).unwrap_or_else(|| panic!("{part}: {shown}"))).collect();
            assert!(at.is_sorted(), "{shown}");
            assert!(section_holding(&view, "Detail of the work") > 0, "{key} {client:?}");
        }
    }
}

// spec: spec-summaries/result/proposed-plan
#[test]
fn a_result_that_proposes_a_plan_shows_its_summary_and_then_the_plan() {
    let mut state = resulting(fixture(), Some(faster_search()));
    state.interactions.get_mut(&"i-3".into()).unwrap().card.plan = Some("- [ ] Keep the index\n".into());
    let view = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::En, "card:i-3", "");
    assert_eq!(view.sections[1].id, "summary");
    assert!(section_holding(&view, "Keep the index") > 0, "{view:?}");
    assert!(!serde_json::to_string(&view.sections[2..]).unwrap().contains("A search answers in half the time"), "{view:?}");
}

// spec: spec-summaries/result/stored-before
#[test]
fn a_result_stored_before_summaries_reads_as_it_did() {
    let mut state = resulting(fixture(), None);
    state.interactions.retain(|id, _| id.0 == "i-3");
    let stored = serde_json::to_value(&state.interactions[&"i-3".into()]).unwrap();
    assert!(stored["card"].get("summary").is_none(), "it is stored as an older version did: {stored}");
    let mut read = state.clone();
    read.interactions.insert("i-3".into(), serde_json::from_value(stored).unwrap());
    let view = render(&read, &LiveSnapshot::default(), Client::Ios, Lang::En, "card:i-3", "");
    let ids: Vec<&str> = view.sections.iter().map(|section| section.id.as_str()).collect();
    assert_eq!(&ids[..2], ["card", "content"], "{ids:?}");
    assert!(texts(&view, "content").contains("Detail of the work"));
    assert!(serde_json::to_string(&view).unwrap().contains("\"accept:"), "{view:?}");
}

// spec: spec-summaries/agents-words/the-summary-of-a-plan-is-not-marked
#[test]
fn the_summary_of_a_plan_is_not_marked_and_its_count_follows_the_plan() {
    let mut state = amended_plan(0);
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.draft.as_mut().unwrap().summary = Some(summary());
    for (lang, line) in [(Lang::En, "The agent's explanation, not taken from the specs"), (Lang::Es, "Explicación del agente, no sale de las specs")] {
        let view = render(&state, &LiveSnapshot::default(), Client::Tui, lang, "card:i-1", "");
        let shown = texts(&view, "summary");
        assert!(shown.trim_start().starts_with("**Alondra reads GitHub more often"), "{shown}");
        assert!(!serde_json::to_string(&view.sections).unwrap().contains(line), "{view:?}");
        let order: Vec<&str> = view.sections.iter().map(|section| section.id.as_str()).collect();
        assert!(order.iter().position(|id| *id == "content") < order.iter().position(|id| *id == "specs"), "{order:?}");
        assert!(texts(&view, "specs").contains("spec"), "the count of the specs is after the plan: {view:?}");
    }
}
