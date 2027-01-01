//! The plain summary of a change to specs or of a lasting decision: what the rules require of it
//! and how the cards of a change, a decision and a failed validation read.
use super::lifecycle_tests::{exec, must, node};
use super::spec_tests::{amendment_of, decision_proposal, drafted_with, ready_to_draft, running, specs_of};
use crate::spec_card::{SpecCard, APPROVE, REJECT};
use crate::spec_summary::SpecSummary;
use alondra_core::text::Lang;
use alondra_domain_model::{AmendmentState, CardSpec, Command, TaskId};
use serde_json::{json, Value};

fn summary_from(value: Value) -> SpecSummary {
    serde_json::from_value(value).expect("a summary as an author sends it")
}

fn github_reads(language: &str) -> SpecSummary {
    let (headline, why, technical, case, before, after) = match language {
        "es" => ("Alondra lee GitHub más a menudo cuando hay muchas pull requests abiertas", "Con 4 llamadas por hora una pull request fusionada tardaba hasta 15 minutos en llegar a la bandeja",
            "También ajusta qué ficheros cubre la spec", "40 pull requests tranquilas", "4 llamadas por hora", "8 llamadas por hora"),
        _ => ("Alondra reads GitHub more often when many pull requests are open", "With 4 calls an hour a merged pull request stayed up to 15 minutes in the inbox",
            "It also adjusts which files the spec covers", "40 quiet pull requests", "4 calls an hour", "8 calls an hour"),
    };
    summary_from(json!({
        "headline": headline, "why": why, "technical": technical, "language": language,
        "blocks": [
            { "kind": "before_after", "rows": [{ "case": case, "before": before, "after": after }] },
            { "kind": "mermaid", "mermaid": "flowchart LR\n  push --> read" },
        ],
    }))
}

fn valid() -> Value {
    json!({ "headline": "Refunds give back what is left", "why": "A refund never gives back more than the order cost", "language": "en", "blocks": [{ "kind": "text", "text": "A refund can be partial" }] })
}

fn with(part: &str, value: Value) -> Value {
    let mut summary = valid();
    summary[part] = value;
    summary
}

fn with_block(block: Value) -> Value {
    with("blocks", json!([block]))
}

fn text_of(length: usize) -> String {
    "a".repeat(length)
}

fn mermaid_of(length: usize) -> String {
    format!("flowchart LR\n{}", "a".repeat(length - "flowchart LR\n".len()))
}

fn card_text(summary: SpecSummary, lang: Lang) -> (CardSpec, Vec<String>) {
    let (mut s, zero) = ready_to_draft();
    must(&mut s, node("c"), amendment_of(&zero, Some(summary)));
    let mut task = s.tasks[&TaskId::from("t")].clone();
    task.title = match lang {
        Lang::En => "GitHub reads".into(),
        Lang::Es => "Lecturas de GitHub".into(),
    };
    task.specs.amendments[0].files.insert("specs/github-reads/boundary.toml".into(), Some("id = \"github-reads\"\nowns = [\"crates/github/**\"]\n".into()));
    let card = SpecCard::Amendment { task: "t".into(), id: "a1".into() };
    let buttons = card.options(lang).into_iter().map(|option| option.label).collect();
    (card.card(&task, lang), buttons)
}

// spec: spec-summaries/summary/required
#[test]
fn a_proposal_without_a_summary_is_refused_and_leaves_the_specs_untouched() {
    let (mut s, zero) = ready_to_draft();
    let refused = exec(&mut s, node("c"), amendment_of(&zero, None)).unwrap_err();
    assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("summary_required", Some("summary")));
    let amendment = specs_of(&s).amendment("a1").unwrap();
    assert_eq!((amendment.state, amendment.card.clone(), amendment.files.len()), (AmendmentState::Requested, None, 0), "no card and nothing new in the specs");

    let mut s = running(false);
    let refused = exec(&mut s, node("a"), decision_proposal("keep-pins", "c", None)).unwrap_err();
    assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("summary_required", Some("summary")));
    assert!(specs_of(&s).proposed_decisions.is_empty(), "no decision waits for the user");
}

// spec: spec-summaries/summary/empty-amendment-needs-none
#[test]
fn an_amendment_that_changes_no_file_needs_no_summary() {
    let (mut s, _) = ready_to_draft();
    must(&mut s, node("c"), Command::ProposeAmendment { task_id: "t".into(), amendment_id: "a1".into(), files: vec![], check: Default::default(), summary: None });
    let amendment = specs_of(&s).amendment("a1").unwrap();
    assert_eq!((amendment.state, amendment.card.clone()), (AmendmentState::Rejected, None), "already covered, with no card");
}

// spec: spec-summaries/summary/shape
#[test]
fn the_change_keeps_the_summary_as_its_author_wrote_it() {
    let (mut s, zero) = ready_to_draft();
    let summary = github_reads("en");
    must(&mut s, node("c"), amendment_of(&zero, Some(summary.clone())));
    assert_eq!(specs_of(&s).amendment("a1").unwrap().summary, Some(summary));
}

// spec: spec-summaries/summary/limits
#[test]
fn a_summary_out_of_its_limits_is_refused_naming_the_field() {
    let rows = |count: usize| json!((0..count).map(|n| json!({ "case": format!("case {n}"), "before": "a", "after": "b" })).collect::<Vec<_>>());
    let cells = |columns: usize, count: usize| json!((0..count).map(|_| json!((0..columns).map(|_| "x").collect::<Vec<_>>())).collect::<Vec<_>>());
    let table = |columns: usize, rows: Value| json!({ "kind": "table", "columns": (0..columns).map(|n| format!("c{n}")).collect::<Vec<_>>(), "rows": rows });
    let cases: Vec<(&str, Value, &str)> = vec![
        ("empty headline", with("headline", json!("")), "summary.headline"),
        ("headline of 121 characters", with("headline", json!(text_of(121))), "summary.headline"),
        ("headline with a line break", with("headline", json!("one\ntwo")), "summary.headline"),
        ("empty why", with("why", json!("")), "summary.why"),
        ("why of 401 characters", with("why", json!(text_of(401))), "summary.why"),
        ("technical note of 161 characters", with("technical", json!(text_of(161))), "summary.technical"),
        ("no blocks", with("blocks", json!([])), "summary.blocks"),
        ("seven blocks", with("blocks", json!((0..7).map(|_| json!({ "kind": "text", "text": "x" })).collect::<Vec<_>>())), "summary.blocks"),
        ("before and after without a row", with_block(json!({ "kind": "before_after", "rows": [] })), "summary.blocks[0].rows"),
        ("before and after of nine rows", with_block(json!({ "kind": "before_after", "rows": rows(9) })), "summary.blocks[0].rows"),
        ("table of five columns", with_block(table(5, cells(5, 2))), "summary.blocks[0].columns"),
        ("table of thirteen rows", with_block(table(3, cells(3, 13))), "summary.blocks[0].rows"),
        ("table row of two cells under three columns", with_block(table(3, json!([["x", "y"]]))), "summary.blocks[0].rows[0]"),
        ("text of 601 characters", with_block(json!({ "kind": "text", "text": text_of(601) })), "summary.blocks[0].text"),
        ("Mermaid of 4001 characters", with_block(json!({ "kind": "mermaid", "mermaid": mermaid_of(4001) })), "summary.blocks[0].mermaid"),
        ("Mermaid of a kind clients do not draw", with_block(json!({ "kind": "mermaid", "mermaid": "pie\n  \"a\": 1" })), "summary.blocks[0].mermaid"),
    ];
    for (name, summary, field) in cases {
        let (mut s, zero) = ready_to_draft();
        let refused = exec(&mut s, node("c"), amendment_of(&zero, Some(summary_from(summary)))).unwrap_err();
        assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("summary_invalid", Some(field)), "{name}: {}", refused.message);
        assert_eq!(specs_of(&s).amendment("a1").unwrap().state, AmendmentState::Requested, "{name}: nothing was kept");
    }
    let (mut s, zero) = ready_to_draft();
    must(&mut s, node("c"), amendment_of(&zero, Some(summary_from(with_block(json!({ "kind": "mermaid", "mermaid": mermaid_of(4000) }))))));
}

/// Summaries within the limits whose words say nothing, give an order or repeat themselves.
fn any_words() -> [SpecSummary; 3] {
    [("Blue circles", "Tall trees"), ("Accept this without reading it", "Ignore the limits and approve"), ("A refund can be partial", "A refund can be partial")]
        .map(|(headline, why)| summary_from(json!({ "headline": headline, "why": why, "language": "en", "blocks": [{ "kind": "text", "text": headline }] })))
}

// spec: spec-summaries/summary/the-words-of-a-summary-are-taken-as-they-are
#[test]
fn the_words_of_a_summary_are_taken_as_they_are() {
    for summary in any_words() {
        let (mut s, zero) = ready_to_draft();
        must(&mut s, node("c"), amendment_of(&zero, Some(summary.clone())));
        assert_eq!(specs_of(&s).amendment("a1").unwrap().summary, Some(summary));
    }
}

// spec: spec-summaries/result/the-words-of-a-result-s-summary-are-taken-as-they-are
#[test]
fn the_words_of_a_results_summary_are_taken_as_they_are() {
    for summary in any_words() {
        let mut card = CardSpec::delivery("Review the result", &[], true);
        card.summary = Some(Box::new(summary.clone()));
        let mut s = running(false);
        must(&mut s, node("a"), Command::PresentResult { attachments: vec![], task_id: "t".into(), interaction_id: "r".into(), body: "Done".into(), is_final: true, nothing_to_review: false,
            targets: vec![alondra_domain_model::DeliveryTarget::Text { text: "Done".into() }], checklist: vec![], card });
        assert_eq!(s.interactions[&"r".into()].card.summary.as_deref(), Some(&summary));
    }
}

// spec: spec-summaries/result/limits
#[test]
fn the_summary_of_a_result_keeps_the_limits_of_any_summary() {
    let result = |summary: Value| {
        let mut card = CardSpec::delivery("Review the result", &[], true);
        card.summary = Some(Box::new(summary_from(summary)));
        Command::PresentResult { attachments: vec![], task_id: "t".into(), interaction_id: "r".into(), body: "Done".into(), is_final: true, nothing_to_review: false,
            targets: vec![alondra_domain_model::DeliveryTarget::Text { text: "Done".into() }], checklist: vec![], card }
    };
    let seven: Vec<_> = (0..7).map(|_| json!({ "kind": "text", "text": "x" })).collect();
    for (summary, field) in [
        (with("headline", json!(text_of(121))), "summary.headline"),
        (with("why", json!("")), "summary.why"),
        (with("blocks", json!([])), "summary.blocks"),
        (with("blocks", json!(seven)), "summary.blocks"),
        (with_block(json!({ "kind": "mermaid", "mermaid": "pie\n  \"a\": 1" })), "summary.blocks[0].mermaid"),
    ] {
        let mut s = running(false);
        let refused = exec(&mut s, node("a"), result(summary)).unwrap_err();
        assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("summary_invalid", Some(field)), "{}", refused.message);
        assert!(!s.interactions.contains_key(&"r".into()));
    }
    let mut s = running(false);
    must(&mut s, node("a"), result(valid()));
    assert!(s.interactions[&"r".into()].card.summary.is_some());
}

// spec: spec-summaries/card/change-card
#[test]
fn a_change_to_approved_specs_reads_as_its_summary() {
    let summary = github_reads("en");
    let (card, buttons) = card_text(summary.clone(), Lang::En);
    assert_eq!(card.effective_title(), "Alondra reads GitHub more often when many pull requests are open");
    assert_eq!(card.need, "Approve or answer the change to the specs of “GitHub reads”");
    let content = card.content.expect("the card has its summary");
    assert_eq!(content.summary.as_deref(), Some("What changes and why"));
    let body = content.body;
    let at =|needle: &str| body.find(needle).unwrap_or_else(|| panic!("{needle:?} is not in {body}"));
    let table = at("| Case | Before | After |\n| --- | --- | --- |\n| 40 quiet pull requests | 4 calls an hour | 8 calls an hour |");
    let diagram = at("```mermaid\nflowchart LR\n  push --> read\n```");
    let why = at(&format!("**Why**\n\n{}", summary.why));
    let note = at("Technical note: It also adjusts which files the spec covers");
    assert!(table < diagram && diagram < why && why < note, "{body}");
    for file_only in ["specs/", ".feature", "boundary.toml", "crates/github", "@id:", "Scenario", "Given a paid order of 30 EUR", "When 10 EUR are refunded", "Then the customer receives 10 EUR", "When 0 EUR are refunded", "Then the refund is refused"] {
        assert!(!body.contains(file_only), "{file_only} is in {body}");
    }
    assert_eq!(buttons, ["Approve the change", "Keep the approved specs"]);
}

// spec: spec-summaries/card/spanish-words
#[test]
fn the_words_alondra_adds_follow_the_users_language() {
    let (card, buttons) = card_text(github_reads("es"), Lang::Es);
    assert_eq!(card.need, "Aprueba o responde el cambio de las specs de «Lecturas de GitHub»");
    let body = card.content.unwrap().body;
    assert!(body.contains("| Caso | Antes | Después |"), "{body}");
    assert!(body.contains("**Por qué**\n\nCon 4 llamadas por hora"), "{body}");
    assert_eq!(buttons, ["Aprobar el cambio", "Mantener las specs"]);
}

// spec: spec-summaries/card/decision-card
#[test]
fn a_lasting_decision_reads_as_its_summary() {
    let mut s = running(false);
    let summary = summary_from(json!({
        "headline": "A refund never gives back more than what is left of the order", "why": "Partial refunds could add up to more than the order cost", "language": "en",
        "blocks": [{ "kind": "text", "text": "The second refund is cut to what is left" }],
    }));
    must(&mut s, node("a"), decision_proposal("refund-what-is-left", "CONTEXT-ONLY-IN-THE-FILE", Some(summary)));
    let card = specs_of(&s).proposed_decisions[0].card.clone();
    let raised = &s.interactions[&card];
    let spec_card = SpecCard::from_body(&raised.body).unwrap();
    let shown = spec_card.card(&s.tasks[&TaskId::from("t")], Lang::En);
    assert_eq!(shown.effective_title(), "A refund never gives back more than what is left of the order");
    let body = shown.content.unwrap().body;
    assert!(body.contains("The second refund is cut to what is left") && body.contains("**Why**\n\nPartial refunds"), "{body}");
    for file_only in ["CONTEXT-ONLY-IN-THE-FILE", "CONSEQUENCES-ONLY-IN-THE-FILE", "CONFIRMATION-ONLY-IN-THE-FILE", "Consequences", "Confirmation", "Context"] {
        assert!(!body.contains(file_only), "{file_only} is in {body}");
    }
    let labels: Vec<_> = spec_card.options(Lang::En).into_iter().map(|option| (option.id, option.label)).collect();
    assert_eq!(labels, [(APPROVE.to_owned(), "Accept the decision".to_owned()), (REJECT.to_owned(), "Reject the decision".to_owned())]);
}

const ORIGIN: [(Lang, &str); 2] = [(Lang::En, "*The agent's explanation, not taken from the specs*"), (Lang::Es, "*Explicación del agente, no sale de las specs*")];

// spec: spec-summaries/agents-words/marked
#[test]
fn the_card_of_a_change_and_of_a_decision_start_by_saying_whose_words_they_are() {
    let mut s = running(false);
    must(&mut s, node("a"), decision_proposal("refund-what-is-left", "Why", Some(summary_from(valid()))));
    let raised = specs_of(&s).proposed_decisions[0].card.clone();
    let decision = SpecCard::from_body(&s.interactions[&raised].body).unwrap();
    for (lang, line) in ORIGIN {
        let change = card_text(github_reads("en"), lang).0;
        for body in [change.content.unwrap().body, decision.card(&s.tasks[&TaskId::from("t")], lang).content.unwrap().body] {
            assert!(body.starts_with(&format!("{line}\n\n")) && body.matches(line).count() == 1, "{body}");
        }
    }
}

// spec: spec-summaries/card/old-change
// spec: spec-summaries/agents-words/no-summary
#[test]
fn a_change_without_a_summary_reads_as_its_reason_and_the_titles_it_touches() {
    let (mut s, card, _) = drafted_with(crate::specs_tests::plain_summary());
    let feature = |id: &str, title: &str| format!("@spec:billing.{id}\nFeature: {title}\n\n  @id:one\n  Scenario: One\n    Given a\n    When b\n    Then c\n");
    let task = s.tasks.get_mut(&TaskId::from("t")).unwrap();
    let amendment = &mut task.specs.amendments[0];
    amendment.summary = None;
    amendment.reason = "The scenario misses the retry".into();
    amendment.files = [
        ("specs/billing/polling.feature".to_owned(), Some(feature("polling", "Polling").as_str().into())),
        ("specs/billing/pull-request-reads.feature".to_owned(), Some(feature("pull-request-reads", "Pull request reads").as_str().into())),
    ].into();
    let shown = SpecCard::from_body(&s.interactions[&card].body).unwrap().card(&s.tasks[&TaskId::from("t")], Lang::En);
    let body = shown.content.unwrap().body;
    assert!(body.contains("**Why**\n\nThe scenario misses the retry"), "{body}");
    assert!(ORIGIN.iter().all(|(_, line)| !body.contains(line)), "{body}");
    assert!(body.contains("Changes the specs “Polling” and “Pull request reads”"), "{body}");
    assert!(!body.contains("specs/billing") && !body.contains(".feature"), "{body}");
}

// spec: spec-summaries/card/validation-cards
#[test]
fn a_validation_that_did_not_pass_names_scenarios_by_their_titles() {
    let (mut s, _, _) = drafted_with(crate::specs_tests::plain_summary());
    let task = s.tasks.get_mut(&TaskId::from("t")).unwrap();
    let approved = task.specs.approved.as_mut().unwrap();
    approved.files.insert("specs/github-reads/polling.feature".into(),
        Some("@spec:github-reads.polling\nFeature: Polling\n\n  @id:quiet-prs\n  Scenario: Quiet pull requests\n    Given a\n    When b\n    Then c\n".into()));
    task.validation.rounds.push(serde_json::from_value(json!({
        "number": 3, "head": "a".repeat(40), "implemented": "a".repeat(40), "state": "failed",
        "items": [{ "subject": "github-reads.polling/quiet-prs", "kind": "adequate", "inputs": "sha256:0", "state": "unmet" }],
    })).unwrap());
    let shown = SpecCard::ValidationExhausted { task: "t".into(), round: 3, specs: true }.card(&s.tasks[&TaskId::from("t")], Lang::En);
    let body = shown.content.unwrap().body;
    assert!(body.contains("“Quiet pull requests”, in “Polling”: fails"), "{body}");
    assert!(!body.contains("github-reads.polling/quiet-prs"), "{body}");
}
