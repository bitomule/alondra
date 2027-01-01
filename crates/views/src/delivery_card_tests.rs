//! The delivery card, the views suite of the component `delivery-card`: the order of its
//! sections, how each scenario reads folded and the line of files the specs ignore.
use super::*;
use alondra_domain_model::{
    DeclaringTest, DeliveredCapture, DeliveredScenario, DeliveredSpec, DeliveredValidation, DeliveredVerdict, RoundItem, RoundState, ValidationKind, ValidationRound, ValidationState,
    ValidationVerdict,
};

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

fn scenario(id: &str, states: &[(&str, &str)], judged: Option<&str>) -> DeliveredScenario {
    DeliveredScenario {
        id: format!("billing.refunds/{id}"),
        title: format!("Scenario {id}"),
        steps: vec!["Given a paid order of 30 EUR".into(), "When the order is refunded".into()],
        states: states.iter().map(|(kind, state)| ((*kind).into(), (*state).into())).collect(),
        tests: vec![],
        judged: judged.map(Into::into),
        verdicts: vec![],
    }
}

fn validated(id: &str) -> DeliveredScenario {
    scenario(id, &[("passes", "valid")], None)
}

fn not_validated(id: &str) -> DeliveredScenario {
    scenario(id, &[("passes", "stale")], None)
}

fn by_judgment(id: &str) -> DeliveredScenario {
    scenario(id, &[("judged", "valid")], Some("judged"))
}

/// Task t-1, whose final delivery i-3 says `body` and shows `scenarios` of one spec.
fn delivered(body: &str, scenarios: Vec<DeliveredScenario>, ignored: u32, outside: Vec<String>) -> DomainState {
    let mut state = fixture();
    state.interactions.get_mut(&"i-3".into()).unwrap().body = body.into();
    state.tasks.get_mut(&"t-1".into()).unwrap().validation.delivered.push(DeliveredValidation {
        delivery: "i-3".into(),
        head: HEAD.into(),
        specs: vec![DeliveredSpec {
            id: "billing.refunds".into(), path: "specs/billing/refunds.feature".into(), title: "Refunds return the money".into(), scenarios,
            source: None, base: None, parts: Default::default(), base_parts: Default::default(), decisions: Default::default(),
        }],
        suites: vec![],
        outside,
        ignored,
        sections: vec![], probata: None,
    });
    state
}

fn card(state: &DomainState, client: Client, lang: Lang) -> View {
    render(state, &LiveSnapshot::default(), client, lang, "card:i-3", "")
}

/// The card of the pull request the delivery presents, whose description on GitHub is `body`.
fn pull_request_card(state: &DomainState, body: &str, client: Client, lang: Lang) -> View {
    let mut live = LiveSnapshot::default();
    live.pull_requests.push(LivePullRequest { id: "pr-1".into(), body: Some(body.into()), fetched: true, ..Default::default() });
    render(state, &live, client, lang, "card:pr-1", "")
}

/// The view a spec row of the card opens: the whole spec with its scenarios.
fn opened(state: &DomainState, client: Client, lang: Lang) -> View {
    render(state, &LiveSnapshot::default(), client, lang, "delivery_spec:i-3:billing.refunds", "")
}

fn sheet(view: &View) -> &SpecSheet {
    view.sections.iter().flat_map(|section| &section.items)
        .find_map(|item| match item { Item::SpecSheet(sheet) => Some(&**sheet), _ => None }).expect("the view holds a sheet")
}

fn state_of(view: &View, id: &str) -> String {
    let found = sheet(view).all_scenarios().find(|scenario| scenario.id == format!("billing.refunds/{id}")).expect("the scenario is drawn");
    found.result.as_ref().expect("a delivered scenario has a result").state.text.clone()
}

fn order(view: &View) -> Vec<String> {
    view.sections.iter().map(|section| section.id.clone()).collect()
}

fn position(sections: &[String], id: &str) -> usize {
    sections.iter().position(|section| section == id).unwrap_or_else(|| panic!("no section {id}: {sections:?}"))
}

fn specs_items(view: &View) -> &[Item] {
    &view.sections.iter().find(|section| section.id == "specs").expect("the specs section").items
}

fn last_line(view: &View) -> String {
    match specs_items(view).last() {
        Some(Item::Notice(notice)) => notice.text.clone(),
        Some(Item::Markdown(markdown)) => markdown.text.clone(),
        other => panic!("the specs section ends with text, not {other:?}"),
    }
}

/// The approved plan of t-1 with one point its delivery marks done, which draws the section «plan».
fn with_plan(state: &mut DomainState) {
    state.checklists.insert("t-1".into(), alondra_domain_model::Checklist { plan: "i-1".into(), items: vec![alondra_domain_model::ChecklistItem { id: "1".into(), text: "Refund".into() }] });
    state.checklist_marks.insert("i-3".into(), vec![alondra_domain_model::ChecklistMark { item: "1".into(),
        evidence: vec![alondra_domain_model::Evidence { kind: alondra_domain_model::EvidenceKind::Scenario, value: "billing.refunds/s0".into(), detail: None }] }]);
}

fn with_summary(state: &mut DomainState) {
    let summary = alondra_domain_model::spec_summary::SpecSummary::plain("Refund part of an order");
    let delivery = state.interactions.get_mut(&"i-3".into()).unwrap();
    delivery.card = alondra_domain_model::CardSpec::delivery(&delivery.body, &[], true);
    delivery.card.need = "Review the result".into();
    delivery.card.summary = Some(Box::new(summary));
}

#[test]
fn a_cited_rule_shows_its_state_in_any_form_of_its_name() {
    let rule = DeliveredScenario { id: "billing/refunds/s0".into(), ..validated("s0") };
    let mut state = delivered("Summary", vec![rule], 0, vec![]);
    with_plan(&mut state);
    let view = card(&state, Client::Ios, Lang::En);
    let plan = view.sections.iter().find(|section| section.id == "plan").unwrap();
    let said = serde_json::to_string(plan).unwrap();
    assert!(said.contains("✓ "), "{said}");
}

// spec: delivery-card/order/summary-before-specs
#[test]
fn the_summary_of_a_delivery_comes_before_its_specs_and_its_specs_before_its_plan() {
    let body = "## Qué cambia para ti\n\nPuedes reembolsar una parte de un pedido.";
    let mut plain = delivered(body, (0..26).map(|n| validated(&format!("s{n}"))).collect(), 0, vec![]);
    with_plan(&mut plain);
    with_summary(&mut plain);
    let view = card(&plain, Client::Tui, Lang::Es);
    let sections = order(&view);
    assert_eq!(&sections[..5], ["card", "summary", "content", "specs", "plan"], "{sections:?}");
    let content = view.sections.iter().find(|section| section.id == "content").unwrap();
    assert!(matches!(&content.items[..], [Item::Markdown(markdown)] if markdown.text.contains("Qué cambia para ti")), "{content:?}");

    let open = delivered(body, (0..26).map(|n| validated(&format!("s{n}"))).collect(), 0, vec![]);
    let mut with_pr = pr_fixture();
    for review in ["i-5", "i-6"] {
        with_pr.interactions.remove(&review.into());
    }
    with_pr.tasks = open.tasks;
    with_plan(&mut with_pr);
    with_summary(&mut with_pr);
    let delivery = with_pr.interactions.get_mut(&"i-3".into()).unwrap();
    delivery.body = body.into();
    delivery.card.need = "Review the delivery".into();
    delivery.card.content = Some(alondra_domain_model::CardContent { kind: alondra_domain_model::ContentKind::Report, summary: None, body: body.into() });
    for client in [Client::Ios, Client::Mac] {
        let view = pull_request_card(&with_pr, body, client, Lang::Es);
        let sections = order(&view);
        assert_eq!(&sections[..2], ["card", "summary"], "{client:?}");
        assert!(position(&sections, "summary") < position(&sections, "description"), "{client:?}: {sections:?}");
        assert!(position(&sections, "description") < position(&sections, "specs"), "{client:?}: {sections:?}");
        assert!(position(&sections, "specs") < position(&sections, "plan"), "{client:?}: {sections:?}");
    }
}

// spec: delivery-card/scenario-state/every-scenario-folded
#[test]
fn every_scenario_of_a_delivery_is_drawn_folded_with_its_title_and_its_state() {
    let scenarios = (0..26).map(|n| if n < 3 { not_validated(&format!("s{n}")) } else { validated(&format!("s{n}")) }).collect();
    let view = opened(&delivered("Summary", scenarios, 0, vec![]), Client::Ios, Lang::En);

    let drawn: Vec<&SheetScenario> = sheet(&view).all_scenarios().collect();

    assert_eq!(drawn.len(), 26);
    for scenario in drawn {
        assert!(scenario.collapsed, "{} is drawn open", scenario.id);
        assert!(!scenario.title.is_empty());
        assert!(scenario.result.as_ref().is_some_and(|result| !result.state.text.is_empty()), "{} shows no state", scenario.id);
    }
}

// spec: delivery-card/scenario-state/state-words
#[test]
fn the_state_of_a_scenario_is_said_in_plain_words_in_each_language() {
    let capture_not_kept = DeliveredScenario {
        judged: Some("capture".into()),
        verdicts: vec![DeliveredVerdict { kind: ValidationKind::Judged, verdict: ValidationVerdict::Met, reasoning: None, nearest_wrong: None, evidence: vec![],
            captures: vec![DeliveredCapture { path: "specs/billing/captures/a.png".into(), image: None }] }],
        ..scenario("capture", &[("judged", "valid")], Some("capture"))
    };
    let scenarios = vec![validated("test"), by_judgment("judged"), not_validated("stale"), validated("running"), capture_not_kept];
    let mut state = delivered("Summary", scenarios, 0, vec![]);
    state.tasks.get_mut(&"t-1".into()).unwrap().validation.rounds.push(ValidationRound {
        number: 1, head: HEAD.into(), implemented: HEAD.into(), pr: None, own_decisions: None, scope: vec![], state: RoundState::Validating, generation: None, findings: None, retried: false, returned: false,
        items: vec![RoundItem { subject: "billing.refunds/running".into(), kind: ValidationKind::Adequate, inputs: "x".into(), state: ValidationState::Running, reason: None, rejected: false }],
    });

    for (lang, words) in [
        (Lang::Es, ["Validado", "Por juicio", "Sin validar", "Validando ahora", "Evidencia no disponible"]),
        (Lang::En, ["Validated", "By judgment", "Not validated", "Validating now", "Evidence not available"]),
    ] {
        let view = opened(&state, Client::Tui, lang);
        for (id, word) in ["test", "judged", "stale", "running", "capture"].into_iter().zip(words) {
            assert_eq!(state_of(&view, id), word, "{lang:?} {id}");
        }
    }
}

// spec: delivery-card/scenario-state/not-validated-first
#[test]
fn what_is_not_validated_comes_first_then_what_rests_on_a_judgment() {
    let state = delivered("Summary", vec![validated("a"), not_validated("b"), by_judgment("c"), not_validated("d")], 0, vec![]);

    let view = opened(&state, Client::Mac, Lang::En);

    let ids: Vec<&str> = sheet(&view).all_scenarios().map(|scenario| scenario.id.rsplit('/').next().unwrap()).collect();
    assert_eq!(ids, ["b", "d", "c", "a"]);
}

// spec: delivery-card/ignored-files/ignored-total
#[test]
fn the_specs_section_ends_with_one_grey_line_that_counts_the_files_the_specs_ignore() {
    for (count, lang, line) in [
        (530, Lang::Es, "Además, 530 archivos ignorados por las specs."),
        (1, Lang::Es, "Además, 1 archivo ignorado por las specs."),
        (530, Lang::En, "Also 530 files the specs ignore."),
    ] {
        let view = card(&delivered("Summary", vec![validated("a")], count, vec![]), Client::Tui, lang);

        assert_eq!(last_line(&view), line);
        let Some(Item::Notice(notice)) = specs_items(&view).last() else { panic!("the line is a notice") };
        assert_eq!(notice.tone, Tone::Neutral);
        assert!(!serde_json::to_string(&view).unwrap().contains(".musts"), "it names none of the files");
    }
}

// spec: delivery-card/ignored-files/nothing-ignored
#[test]
fn a_delivery_that_changed_no_ignored_file_holds_no_line_about_them() {
    for lang in [Lang::Es, Lang::En] {
        let view = card(&delivered("Summary", vec![validated("a")], 0, vec![]), Client::Tui, lang);

        let said = serde_json::to_string(specs_items(&view)).unwrap();
        assert!(!said.contains("ignorados") && !said.contains("ignore"), "{said}");
    }
}

// spec: delivery-card/ignored-files/older-delivery-kept
#[test]
fn a_delivery_recorded_with_files_outside_the_components_shows_them_as_it_recorded_them() {
    let outside = (0..200).map(|n| format!("tools/file-{n:03}.py")).collect();
    let view = card(&delivered("Summary", vec![validated("a")], 0, outside), Client::Tui, Lang::Es);

    let said = specs_items(&view).iter().map(|item| match item {
        Item::Notice(notice) => notice.text.clone(),
        Item::Markdown(markdown) => markdown.text.clone(),
        _ => String::new(),
    }).collect::<Vec<_>>().join("\n");
    assert!(said.contains("200 archivos cambiados fuera de los componentes de las specs de la tarea: ninguna spec dice qué hacen."), "{said}");
    assert!((0..200).all(|n| said.contains(&format!("tools/file-{n:03}.py"))), "{said}");
    let whole = serde_json::to_string(&view).unwrap();
    assert!(!whole.contains(" más"), "{whole}");
    assert!(!said.contains("ignorados por las specs"), "{said}");
}

/// The Rust files the component owns, by their path in the repository.
const RUST_OWNED: [(&str, &str); 5] = [
    ("crates/views/src/card.rs", include_str!("card.rs")),
    ("crates/views/src/spec_delivery.rs", include_str!("spec_delivery.rs")),
    ("crates/views/src/spec_sheet.rs", include_str!("spec_sheet.rs")),
    ("crates/view-model/src/spec_sheet.rs", include_str!("../../view-model/src/spec_sheet.rs")),
    ("crates/cli-tui/src/tui/sheet.rs", include_str!("../../cli-tui/src/tui/sheet.rs")),
];

// spec: delivery-card/boundary/draws-from-state-only
#[test]
fn the_cards_rust_code_never_reaches_the_disk_the_network_a_program_or_a_thread() {
    for (path, source) in RUST_OWNED {
        for reached in ["std::fs", "std::process", "std::net", "std::thread"] {
            assert!(!source.contains(reached), "{path} uses {reached}");
        }
    }
}

const SUMMARY_ES: &str = "## Qué cambia para ti\n\nPuedes devolver una parte de un pedido y ver cuánto queda por devolver.";
const SUMMARY_EN: &str = "## What changes for you\n\nYou can refund part of an order and see how much is left to refund.";

/// The feature file of the delivery the captures show: twenty-six scenarios, two of them judged.
fn refunds_feature(spanish: bool) -> String {
    let title = if spanish { "Las devoluciones devuelven el dinero" } else { "Refunds return the money" };
    let scenarios = (0..26).map(|n| {
        let judged = if matches!(n, 3 | 4) { " @judged" } else { "" };
        let name = scenario_title(n, spanish);
        format!("\n  @id:s{n}{judged}\n  Scenario: {name}\n    Given a paid order of 30 EUR\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n")
    }).collect::<String>();
    format!("@spec:billing.refunds\nFeature: {title}\n{scenarios}")
}

fn scenario_title(n: usize, spanish: bool) -> String {
    if spanish { format!("Regla de devolución {}", n + 1) } else { format!("Refund rule {}", n + 1) }
}

/// A final delivery without a pull request: its summary, twenty-six scenarios, three not validated and two by judgment, and 530 ignored files.
fn captured_delivery(spanish: bool) -> DomainState {
    let scenarios = (0..26).map(|n| {
        let id = format!("s{n}");
        let mut scenario = match n {
            3 | 4 => by_judgment(&id),
            7 | 12 | 20 => not_validated(&id),
            _ => validated(&id),
        };
        scenario.title = scenario_title(n, spanish);
        scenario
    }).collect();
    let body = if spanish { SUMMARY_ES } else { SUMMARY_EN };
    let mut state = delivered(body, scenarios, 530, vec![]);
    let spec = &mut state.tasks.get_mut(&"t-1".into()).unwrap().validation.delivered[0].specs[0];
    spec.title = if spanish { "Las devoluciones devuelven el dinero".into() } else { "Refunds return the money".into() };
    spec.source = Some(refunds_feature(spanish));
    state.tasks.get_mut(&"t-1".into()).unwrap().title = if spanish { "Devoluciones parciales".into() } else { "Partial refunds".into() };
    state.interactions.retain(|id, _| id.0 == "i-3");
    let delivery = state.interactions.get_mut(&"i-3".into()).unwrap();
    delivery.card = alondra_domain_model::CardSpec::delivery(body, &[], true);
    delivery.card.title = Some(if spanish { "Devolver una parte de un pedido".into() } else { "Refund part of an order".into() });
    delivery.card.need = "Review the result".into();
    delivery.card.summary = Some(Box::new(captured_summary(spanish)));
    state
}

/// What the captured result says first: the case it changes, before and after, and how it is decided.
fn captured_summary(spanish: bool) -> alondra_domain_model::spec_summary::SpecSummary {
    serde_json::from_value(if spanish {
        serde_json::json!({
            "headline": "Puedes devolver una parte de un pedido", "why": "Hasta ahora había que devolver el pedido entero y cobrarlo otra vez", "language": "es",
            "blocks": [
                { "kind": "before_after", "rows": [
                    { "case": "Devolver 10 € de 30 €", "before": "No se puede", "after": "Devuelve 10 €" },
                    { "case": "Devolver más de lo que queda", "before": "No se puede", "after": "Se rechaza y dice cuánto queda" }] },
                { "kind": "mermaid", "mermaid": "flowchart LR\n  pide[Pide devolver] --> queda{¿Queda bastante?}\n  queda -->|Sí| devuelve[Devuelve el dinero]\n  queda -->|No| rechaza[Dice cuánto queda]" }],
        })
    } else {
        serde_json::json!({
            "headline": "You can refund part of an order", "why": "Until now the whole order had to be refunded and charged again", "language": "en",
            "blocks": [
                { "kind": "before_after", "rows": [
                    { "case": "Refund 10 EUR of 30 EUR", "before": "Not possible", "after": "Refunds 10 EUR" },
                    { "case": "Refund more than what is left", "before": "Not possible", "after": "Refused, saying how much is left" }] },
                { "kind": "mermaid", "mermaid": "flowchart LR\n  ask[Ask for a refund] --> left{Enough left?}\n  left -->|Yes| refund[Refund the money]\n  left -->|No| refuse[Say how much is left]" }],
        })
    }).unwrap()
}

fn captured_view(key: &str, spanish: bool, client: Client) -> View {
    let state = captured_delivery(spanish);
    let live = LiveSnapshot::default();
    let index = alondra_domain_model::ReadIndex::build(&state);
    build(key, RenderContext {
        domain: &state, index: &index, live: &live, client, lang: if spanish { Lang::Es } else { Lang::En },
        transport: Transport::Loopback, cursor: "cursor-1", rendered_at: "2026-09-30T10:00:00Z",
    }).unwrap()
}

// spec: delivery-card/order/summary-before-specs
// spec: delivery-card/scenario-state/not-validated-first
#[test]
fn the_delivery_card_the_captures_show_matches_its_golden() {
    macro_rules! golden {
        ($name:literal) => {
            ($name, include_str!(concat!("../../../fixtures/views/cards/", $name)))
        };
    }
    for (spanish, client, (filename, expected)) in [
        (false, Client::Ios, golden!("card-delivery-specs.json")),
        (true, Client::Ios, golden!("card-delivery-specs-es.json")),
        (false, Client::Mac, golden!("card-delivery-specs-mac.json")),
        (true, Client::Mac, golden!("card-delivery-specs-es-mac.json")),
        (false, Client::Tui, golden!("card-delivery-specs-tui.json")),
        (true, Client::Tui, golden!("card-delivery-specs-es-tui.json")),
    ] {
        let view = captured_view("card:i-3", spanish, client);
        assert_eq!(&order(&view)[..4], ["card", "summary", "content", "specs"], "{filename}");
        assert_golden(filename, &view, expected);
    }
    for (spanish, (filename, expected)) in [(false, golden!("home-delivery-specs-tui.json")), (true, golden!("home-delivery-specs-es-tui.json"))] {
        assert_golden(filename, &captured_view("home", spanish, Client::Tui), expected);
    }
}

fn attached(name: &str) -> alondra_domain_model::AttachmentRef {
    alondra_domain_model::AttachmentRef { id: name.into(), name: name.into(), content_digest: "0".repeat(64), content_reference: format!("files/{name}"), bytes: 1024 }
}

fn drawn_captures(view: &View) -> Vec<String> {
    view.sections.iter().flat_map(|section| &section.items)
        .filter_map(|item| match item { Item::Card(card) => Some(card), _ => None })
        .flat_map(|card| card.attachments.iter().map(|attachment| format!("{}:{:?}", attachment.name, attachment.kind)))
        .collect()
}

// spec: delivery-card/captures/shows-without-provider
#[test]
fn the_card_of_a_delivery_draws_its_captures_from_its_own_copies_in_the_order_recorded() {
    let mut state = pr_fixture();
    let names: Vec<String> = (0..39).rev().map(|n| format!("shot-{n:02}.png")).collect();
    state.interactions.get_mut(&"i-3".into()).unwrap().attachments = names.iter().map(|name| attached(name)).collect();
    let expected: Vec<String> = names.iter().map(|name| format!("{name}:Image")).collect();
    for client in [Client::Ios, Client::Mac, Client::Tui] {
        let view = render(&state, &LiveSnapshot::default(), client, Lang::En, "card:pr-1", "");
        assert_eq!(drawn_captures(&view), expected, "{client:?}: the provider answered nothing");
    }
}

// spec: delivery-card/captures/older-delivery-unchanged
#[test]
fn a_delivery_recorded_without_attachments_draws_no_capture() {
    let state = pr_fixture();
    let view = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::En, "card:pr-1", "");
    assert_eq!(drawn_captures(&view), Vec::<String>::new());
}

/// The light and dark screens, in Spanish and English, the captures in every client show (`fixtures/views/delivery-captures`).
const CAPTURES: [(&str, &str, u64); 8] = [
    ("home-en-light.png", "426e02a54ca3c8de13ac026941e31bb64e3e93bd85ac11c5822ada32c8aaaccb", 19432),
    ("home-en-dark.png", "d20745c06bfce301310486fd8d878528f553ed6a8917125d95439cb498f05d87", 18818),
    ("home-es-light.png", "c5fe040491a25d7b3ba1bc2865096c4ad90a86d6c12bf1b1d4112018e577194c", 21956),
    ("home-es-dark.png", "32ec5f64d91d0d5fd6f5c11147100c3abe2b5b6451c88039425115768dde5c06", 21148),
    ("settings-en-light.png", "1058dec2ed1b2d030f772aa1dff45d95df3a5acd3aa157c6a1f72cfadd3d1bb2", 22445),
    ("settings-en-dark.png", "f31fde4c0ab586d5112e6570a9b8d97dd07ac182c1897ae1ea6140dea547df23", 21699),
    ("settings-es-light.png", "094741134869ca06e7f1387a5f02045db207af1d8745d2559b0035ed21ddfbe2", 23698),
    ("settings-es-dark.png", "d8daec49fc6b3460a6311e081ead4063e9d646561970275421a2c99c1fb37e68", 23061),
];

/// A final delivery whose pull request is open, with the eight captures it attached.
fn delivery_with_captures(spanish: bool) -> DomainState {
    let body = if spanish {
        "## Qué cambia para ti\n\nLa despensa y los ajustes tienen modo oscuro, en español y en inglés."
    } else {
        "## What changes for you\n\nThe pantry and the settings have a dark mode, in Spanish and English."
    };
    let mut state = pr_fixture();
    for review in ["i-5", "i-6"] {
        state.interactions.remove(&review.into());
    }
    state.tasks.get_mut(&"t-1".into()).unwrap().title = if spanish { "Modo oscuro de la despensa".into() } else { "Dark mode for the pantry".into() };
    let delivery = state.interactions.get_mut(&"i-3".into()).unwrap();
    delivery.body = body.into();
    delivery.card.content = Some(alondra_domain_model::CardContent { kind: alondra_domain_model::ContentKind::Report, summary: None, body: body.into() });
    delivery.attachments = CAPTURES.iter().map(|(name, digest, bytes)| alondra_domain_model::AttachmentRef {
        id: (*name).into(), name: (*name).into(), content_digest: (*digest).into(), content_reference: format!("files/{digest}.png"), bytes: *bytes,
    }).collect();
    state
}

#[test]
fn the_card_of_a_delivery_with_captures_the_clients_draw_matches_its_golden() {
    macro_rules! golden {
        ($name:literal) => {
            ($name, include_str!(concat!("../../../fixtures/views/cards/", $name)))
        };
    }
    for (spanish, client, (filename, expected)) in [
        (false, Client::Ios, golden!("card-pr-captures.json")),
        (true, Client::Ios, golden!("card-pr-captures-es.json")),
        (false, Client::Mac, golden!("card-pr-captures-mac.json")),
        (true, Client::Mac, golden!("card-pr-captures-es-mac.json")),
        (false, Client::Tui, golden!("card-pr-captures-tui.json")),
        (true, Client::Tui, golden!("card-pr-captures-es-tui.json")),
    ] {
        let lang = if spanish { Lang::Es } else { Lang::En };
        let body = if spanish { "Modo oscuro en la despensa y los ajustes." } else { "Dark mode in the pantry and the settings." };
        let view = pull_request_card(&delivery_with_captures(spanish), body, client, lang);
        let names: Vec<String> = CAPTURES.iter().map(|(name, _, _)| format!("{name}:Image")).collect();
        assert_eq!(drawn_captures(&view), names, "{filename}");
        assert_golden(filename, &view, expected);
    }
}

/// The final delivery i-3 with the open pull request, whose summary is `summary` and whose description on GitHub is `description`.
fn delivery_with_pull_request(summary: &str) -> DomainState {
    let mut state = pr_fixture();
    for review in ["i-5", "i-6"] {
        state.interactions.remove(&review.into());
    }
    let delivery = state.interactions.get_mut(&"i-3".into()).unwrap();
    delivery.body = summary.into();
    delivery.card.need = "Review the delivery".into();
    delivery.card.content = Some(alondra_domain_model::CardContent { kind: alondra_domain_model::ContentKind::Report, summary: None, body: summary.into() });
    state
}

fn everything_said(view: &View) -> String {
    serde_json::to_string(view).unwrap()
}

// spec: delivery-card/whole-card/own-summary-not-pr-description
#[test]
fn the_pull_request_description_stays_out_of_the_card() {
    let state = delivery_with_pull_request("## Qué cambia para ti\n\nPuedes reembolsar.");
    let view = pull_request_card(&state, "Texto largo del pull request", Client::Ios, Lang::Es);

    let said = everything_said(&view);
    assert!(said.contains("Qué cambia para ti"), "{said}");
    assert!(!said.contains("Texto largo del pull request"), "{said}");
}

// spec: delivery-card/whole-card/summary-never-cut
#[test]
fn a_summary_of_600_kib_arrives_whole_in_every_client_without_a_notice_of_cutting() {
    let summary = format!("## Qué cambia\n\n{}\nFIN-DEL-RESUMEN", "Un párrafo de la entrega.\n".repeat(25_000));
    assert!(summary.len() > 600 * 1024);
    let with_pull_request = delivery_with_pull_request(&summary);
    let without = delivered(&summary, (0..40).map(|n| validated(&format!("s{n}"))).collect(), 0, vec![]);
    for client in [Client::Ios, Client::Mac, Client::Tui] {
        for view in [pull_request_card(&with_pull_request, "Texto del pull request", client, Lang::En), card(&without, client, Lang::En)] {
            let said = everything_said(&view);
            assert!(said.contains("FIN-DEL-RESUMEN"), "{client:?}: the summary is cut");
            assert!(!said.contains("Shortened to fit here") && !said.contains("not shown here") && !said.contains("Acortado"), "{client:?}");
            assert!(view.sections.iter().flat_map(|section| &section.items).all(|item| !matches!(item, Item::Markdown(markdown) if markdown.truncated)), "{client:?}");
        }
    }
}

fn spec_of(id: &str, scenarios: Vec<DeliveredScenario>) -> DeliveredSpec {
    DeliveredSpec {
        id: id.into(), path: format!("specs/{id}.feature"), title: format!("Spec {id}"), scenarios,
        source: None, base: None, parts: Default::default(), base_parts: Default::default(), decisions: Default::default(),
    }
}

fn with_tests(mut scenario: DeliveredScenario) -> DeliveredScenario {
    scenario.tests = (0..3).map(|n| DeclaringTest { path: "crates/views/src/some_tests.rs".into(), line: 10 + n, name: Some(format!("a_test_{n}")), suites: vec!["views/views".into()] }).collect();
    scenario
}

/// The final delivery i-3 whose validation shows `specs`.
fn delivered_specs(specs: Vec<DeliveredSpec>) -> DomainState {
    let mut state = fixture();
    state.interactions.get_mut(&"i-3".into()).unwrap().body = "Summary".into();
    state.tasks.get_mut(&"t-1".into()).unwrap().validation.delivered.push(DeliveredValidation {
        delivery: "i-3".into(), head: HEAD.into(), specs, suites: vec![], outside: vec![], ignored: 0, sections: vec![], probata: None,
    });
    state
}

// spec: delivery-card/whole-card/spec-row-counts-only
#[test]
fn each_spec_of_a_delivery_is_one_row_with_its_counts_that_opens_the_spec() {
    let scenarios = vec![validated("a"), validated("b"), by_judgment("c"), not_validated("d"), not_validated("e")];
    let state = delivered_specs(vec![spec_of("task-flow.stalls", scenarios)]);

    for (lang, counts) in [(Lang::En, "3 validated · 2 not validated"), (Lang::Es, "3 validados · 2 sin validar")] {
        let view = card(&state, Client::Ios, lang);
        let rows = spec_lines(&view);
        assert_eq!(rows.len(), 1, "{lang:?}");
        assert_eq!(rows[0].label, "Spec task-flow.stalls");
        assert_eq!(rows[0].value, counts);
        assert_eq!(rows[0].link, Some(Link::View { key: "delivery_spec:i-3:task-flow.stalls".into() }));
        assert!(view.sections.iter().flat_map(|section| &section.items).all(|item| !matches!(item, Item::SpecSheet(_))), "the card holds a scenario");
    }
}

/// The lines of the section «specs» that open a spec.
fn spec_lines(view: &View) -> Vec<&Fact> {
    specs_items(view).iter().filter_map(|item| match item { Item::Facts(facts) => Some(facts), _ => None })
        .flat_map(|facts| &facts.items).filter(|fact| fact.link.is_some()).collect()
}

fn big_delivery() -> DomainState {
    let specs = (0..4).map(|spec| spec_of(&format!("spec-{spec}"), (0..160).map(|n| with_tests(if n % 2 == 0 { validated(&format!("s{n}")) } else { not_validated(&format!("s{n}")) })).collect())).collect();
    delivered_specs(specs)
}

// spec: delivery-card/whole-card/six-hundred-scenarios
#[test]
fn a_delivery_of_640_scenarios_still_fits_the_card_whole() {
    let state = big_delivery();
    for client in [Client::Ios, Client::Mac, Client::Tui] {
        let view = card(&state, client, Lang::En);
        let said = everything_said(&view);
        assert!(said.len() < 64 * 1024, "{client:?}: the card weighs {} bytes", said.len());
        assert!(said.contains("Summary"), "{client:?}");
        assert_eq!(spec_lines(&view).len(), 4, "{client:?}");
    }
}

// spec: delivery-card/whole-card/spec-opens-on-demand
#[test]
fn opening_a_spec_brings_all_its_scenarios_with_their_tests() {
    let state = big_delivery();
    for client in [Client::Ios, Client::Mac, Client::Tui] {
        let view = render(&state, &LiveSnapshot::default(), client, Lang::En, "delivery_spec:i-3:spec-2", "");
        let drawn: Vec<&SheetScenario> = sheet(&view).all_scenarios().collect();
        assert_eq!(drawn.len(), 160, "{client:?}");
        assert!(drawn.iter().all(|scenario| scenario.result.as_ref().is_some_and(|result| result.tests.len() == 3 && !result.state.text.is_empty())), "{client:?}");
        assert!(!everything_said(&view).contains("not shown here"), "{client:?}");
    }
}

// spec: delivery-card/whole-card/spec-view-refuses-unknown
#[test]
fn a_spec_the_delivery_does_not_show_and_a_card_that_is_no_final_delivery_are_not_found() {
    let state = delivered_specs(vec![spec_of("task-flow.stalls", vec![validated("a")])]);
    let ask = |state: &DomainState, key: &str| build(key, RenderContext {
        domain: state, index: &alondra_domain_model::ReadIndex::build(state), live: &LiveSnapshot::default(), client: Client::Ios, lang: Lang::En,
        transport: Transport::Loopback, cursor: "", rendered_at: "",
    });
    assert!(matches!(ask(&state, "delivery_spec:i-3:other.spec"), Err(BuildError::NotFound)));
    assert!(matches!(ask(&state, "delivery_spec:i-1:task-flow.stalls"), Err(BuildError::NotFound)));
    assert!(ask(&state, "delivery_spec:i-3:task-flow.stalls").is_ok());
}

fn stacked_pr(state: &mut DomainState, id: &str, number: u64, branch: &str, base: &str) {
    let mut pr = state.pull_requests[&"pr-1".into()].clone();
    pr.id = id.into();
    pr.number = number;
    pr.head = format!("head{number}");
    pr.base = base.into();
    pr.branch = Some(branch.into());
    pr.repository = "owner/lib".into();
    pr.allowed_methods = vec![alondra_domain_model::MergeMethod::Squash];
    state.pull_requests.insert(id.into(), pr);
}

/// Pull requests 2, 3 and 4 of "owner/lib" in one delivery, each on the branch of the one below.
fn stack() -> (DomainState, LiveSnapshot) {
    let mut state = pr_fixture();
    for review in ["i-5", "i-6"] {
        state.interactions.remove(&review.into());
    }
    stacked_pr(&mut state, "pr-1", 2, "stack-2", "main");
    stacked_pr(&mut state, "pr-2", 3, "stack-3", "stack-2");
    stacked_pr(&mut state, "pr-3", 4, "stack-4", "stack-3");
    state.interactions.get_mut(&"i-3".into()).unwrap().payload = InteractionPayload::Delivery {
        targets: ["pr-1", "pr-2", "pr-3"].map(|id| alondra_domain_model::DeliveryTarget::PullRequest { pr_id: id.into(), head: state.pull_requests[&id.into()].head.clone() }).to_vec(),
        is_final: true, acceptance: None, feedback: vec![],
    };
    for id in ["pr-1", "pr-2", "pr-3"] {
        let head = state.pull_requests[&id.into()].head.clone();
        state.merge_verdicts.insert(id.into(), alondra_domain_model::ObservedVerdict { head, verdict: alondra_domain_model::MergeVerdict::mergeable() });
    }
    state.revision = state.interactions.values().map(|interaction| interaction.revision).max().unwrap_or_default();
    let mut live = LiveSnapshot::default();
    for (id, title) in [("pr-1", "Add the parser"), ("pr-2", "Use the parser"), ("pr-3", "Document the parser")] {
        live.pull_requests.push(LivePullRequest { id: id.into(), title: Some(title.into()), fetched: true,
            checks: vec![LiveCheck { name: "build".into(), state: CheckState::Pass }], ..Default::default() });
    }
    (state, live)
}

fn text_of(view: &View) -> String {
    serde_json::to_string(view).unwrap()
}

// spec: delivery-card/stack-cards/depends-on-line
#[test]
fn the_card_of_a_stacked_pull_request_names_what_it_depends_on_and_its_place() {
    let (state, live) = stack();
    let spanish = text_of(&render(&state, &live, Client::Tui, Lang::Es, "card:pr-2", ""));
    assert!(spanish.contains("Depende de #2 · Add the parser"), "{spanish}");
    assert!(spanish.contains("2 de 3 en la pila"), "{spanish}");
    let english = text_of(&render(&state, &live, Client::Tui, Lang::En, "card:pr-2", ""));
    assert!(english.contains("Depends on #2 · Add the parser"), "{english}");
    assert!(english.contains("2 of 3 in the stack"), "{english}");
}

// spec: delivery-card/stack-cards/bottom-card-has-no-dependency
#[test]
fn the_card_at_the_bottom_of_a_stack_names_no_dependency() {
    let (state, live) = stack();
    let bottom = text_of(&render(&state, &live, Client::Tui, Lang::En, "card:pr-1", ""));
    assert!(bottom.contains("1 of 3 in the stack"), "{bottom}");
    assert!(!bottom.contains("Depends on"), "{bottom}");
}

// spec: delivery-card/stack-cards/queued-line
#[test]
fn an_accepted_card_that_waits_for_the_one_below_says_so() {
    let (mut state, live) = stack();
    state.merge_authorizations.insert("auth".into(), alondra_domain_model::MergeAuthorization {
        id: "auth".into(), task_id: "t-1".into(), pr_id: "pr-2".into(), presentation_id: "i-3".into(), head: "head3".into(),
        method: alondra_domain_model::MergeMethod::Squash, user_id: "ana".into(), valid: true,
        attempt: alondra_domain_model::MergeAttemptState::Unclaimed, claimed_by: None, at_revision: 1, despite_pending_message: false, lapse: None,
    });
    assert!(text_of(&render(&state, &live, Client::Tui, Lang::Es, "card:pr-2", "")).contains("En cola: se fusiona después de #2"));
    assert!(text_of(&render(&state, &live, Client::Tui, Lang::En, "card:pr-2", "")).contains("Queued: merges after #2"));
    assert!(!text_of(&render(&state, &live, Client::Tui, Lang::En, "card:pr-3", "")).contains("Queued: merges"), "only the accepted card waits in line");
}

// spec: delivery-card/stack-cards/no-checks-line
#[test]
fn a_pull_request_with_no_checks_says_github_checked_nothing() {
    let (state, mut live) = stack();
    live.pull_requests[0].checks.clear();
    let spanish = text_of(&render(&state, &live, Client::Tui, Lang::Es, "card:pr-1", ""));
    assert!(spanish.contains("Este repositorio no tiene CI: GitHub no comprobó nada"), "{spanish}");
    let english = text_of(&render(&state, &live, Client::Tui, Lang::En, "card:pr-1", ""));
    assert!(english.contains("This repository has no CI: GitHub checked nothing"), "{english}");
    assert!(!text_of(&render(&state, &live, Client::Tui, Lang::En, "card:pr-2", "")).contains("no CI"), "a pull request with checks says nothing");
}

/// The delivery of pull request 7, whose last merge the user accepted ended as `lapse`.
fn delivered_after(lapse: Option<alondra_domain_model::MergeLapse>) -> (DomainState, LiveSnapshot) {
    let (mut state, live) = stack();
    let pr = state.pull_requests.get_mut(&"pr-1".into()).unwrap();
    pr.number = 7;
    if let Some(lapse) = lapse {
        state.merge_authorizations.insert("auth".into(), alondra_domain_model::MergeAuthorization {
            id: "auth".into(), task_id: "t-1".into(), pr_id: "pr-1".into(), presentation_id: "i-3".into(), head: "head-before".into(),
            method: alondra_domain_model::MergeMethod::Squash, user_id: "ana".into(), valid: false,
            attempt: alondra_domain_model::MergeAttemptState::Unclaimed, claimed_by: None, at_revision: 1, despite_pending_message: false, lapse: Some(lapse),
        });
    }
    (state, live)
}

fn warnings(view: &View) -> Vec<String> {
    fn within(value: &serde_json::Value, found: &mut Vec<String>) {
        if value["type"] == "notice" && value["tone"] == "warning" {
            found.push(value["text"].as_str().unwrap().to_owned());
        }
        match value {
            serde_json::Value::Array(items) => items.iter().for_each(|item| within(item, found)),
            serde_json::Value::Object(fields) => fields.values().for_each(|field| within(field, found)),
            _ => {}
        }
    }
    let mut found = vec![];
    within(&serde_json::to_value(view).unwrap(), &mut found);
    found
}

// spec: delivery-card/merge-not-applied/the-card-that-comes-back-names-the-reason-of-the-last-merge
#[test]
fn the_card_that_comes_back_warns_why_the_last_merge_was_not_applied() {
    use alondra_domain_model::MergeLapse;
    let handed_back = || MergeLapse::HandedBack { reason: "its checks failed".into() };
    for (lapse, lang, line) in [
        (handed_back(), Lang::Es, "Tu último merge de la #7 no se aplicó: its checks failed"),
        (handed_back(), Lang::En, "Your last merge of #7 was not applied: its checks failed"),
        (MergeLapse::NewCommits, Lang::Es, "Tu último merge de la #7 no se aplicó: su rama recibió commits nuevos"),
        (MergeLapse::NewBase, Lang::Es, "Tu último merge de la #7 no se aplicó: cambió la rama en la que entra"),
        (MergeLapse::DeliveredAgain, Lang::Es, "Tu último merge de la #7 no se aplicó: su nodo la entregó de nuevo antes del merge"),
        (MergeLapse::BackToWork, Lang::Es, "Tu último merge de la #7 no se aplicó: su tarea volvió al trabajo antes del merge"),
    ] {
        let (state, live) = delivered_after(Some(lapse));
        for client in [Client::Ios, Client::Mac, Client::Tui] {
            assert_eq!(warnings(&render(&state, &live, client, lang, "card:pr-1", "")), [line], "{client:?}");
        }
        assert_eq!(warnings(&render(&state, &live, Client::Tui, lang, "card:pr-2", "")), [""; 0], "the card of another pull request says nothing");
    }
}

// spec: delivery-card/merge-not-applied/a-card-whose-pull-request-had-no-merge-taken-away-has-no-such-line
#[test]
fn a_card_whose_last_merge_stands_or_never_was_says_nothing_of_it() {
    let (never, live) = delivered_after(None);
    let mut again = delivered_after(Some(alondra_domain_model::MergeLapse::NewCommits)).0;
    let mut later = again.merge_authorizations[&"auth".into()].clone();
    (later.id, later.valid, later.at_revision, later.lapse) = ("later".into(), true, 2, None);
    again.merge_authorizations.insert("later".into(), later);
    for state in [never, again] {
        let view = render(&state, &live, Client::Tui, Lang::Es, "card:pr-1", "");
        assert!(!text_of(&view).contains("no se aplicó"), "{}", text_of(&view));
    }
}

/// Pull request 7 accepted twice: the first merge stopped standing because of its checks, the second as `second` says.
fn accepted_twice(second: Option<alondra_domain_model::MergeLapse>) -> (DomainState, LiveSnapshot) {
    let (mut state, live) = delivered_after(Some(alondra_domain_model::MergeLapse::HandedBack { reason: "its checks failed".into() }));
    let mut later = state.merge_authorizations[&"auth".into()].clone();
    (later.id, later.valid, later.at_revision, later.lapse) = ("a-later".into(), second.is_none(), 2, second);
    state.merge_authorizations.insert("a-later".into(), later);
    (state, live)
}

// spec: delivery-card/merge-not-applied/only-the-latest-merge-the-user-accepted-counts
#[test]
fn the_card_warns_only_of_the_latest_merge_the_user_accepted() {
    let (state, live) = accepted_twice(Some(alondra_domain_model::MergeLapse::NewCommits));
    for client in [Client::Ios, Client::Mac, Client::Tui] {
        let view = render(&state, &live, client, Lang::Es, "card:pr-1", "");
        assert_eq!(warnings(&view), ["Tu último merge de la #7 no se aplicó: su rama recibió commits nuevos"], "{client:?}");
        assert!(!text_of(&view).contains("its checks failed"), "{client:?}");
    }
}

// spec: delivery-card/merge-not-applied/the-line-goes-away-once-a-new-merge-is-accepted
#[test]
fn the_warning_goes_away_while_a_new_merge_stands() {
    let (lapsed, live) = delivered_after(Some(alondra_domain_model::MergeLapse::NewCommits));
    assert!(text_of(&render(&lapsed, &live, Client::Tui, Lang::Es, "card:pr-1", "")).contains("no se aplicó"));
    let mut state = lapsed;
    let mut later = state.merge_authorizations[&"auth".into()].clone();
    (later.id, later.valid, later.at_revision, later.lapse) = ("a-later".into(), true, 2, None);
    state.merge_authorizations.insert("a-later".into(), later);
    for client in [Client::Ios, Client::Mac, Client::Tui] {
        let shown = text_of(&render(&state, &live, client, Lang::Es, "card:pr-1", ""));
        assert!(!shown.contains("no se aplicó"), "{client:?}: {shown}");
    }
}

fn merge_labels(state: &DomainState, live: &LiveSnapshot, lang: Lang, pr: &str) -> Vec<(String, bool)> {
    let view = serde_json::to_value(render(state, live, Client::Ios, lang, &format!("card:{pr}"), "")).unwrap();
    let actions = view["sections"][0]["items"][0]["actions"].as_array().unwrap().clone();
    actions.iter()
        .filter(|action| action["id"].as_str().is_some_and(|id| id.starts_with("merge:")))
        .map(|action| (action["label"].as_str().unwrap().to_owned(), action["enabled"].as_bool().unwrap()))
        .collect()
}

// spec: delivery-card/stack-cards/merge-after-the-one-below
#[test]
fn the_merge_of_a_pull_request_above_an_open_one_is_pressable_and_says_it_merges_after() {
    let (state, live) = stack();
    assert_eq!(merge_labels(&state, &live, Lang::Es, "pr-2"), [("Hacer merge después de #2".to_owned(), true)]);
    assert_eq!(merge_labels(&state, &live, Lang::En, "pr-2"), [("Merge after #2".to_owned(), true)]);
    assert_eq!(merge_labels(&state, &live, Lang::En, "pr-3"), [("Merge after #3".to_owned(), true)]);
    assert_eq!(merge_labels(&state, &live, Lang::En, "pr-1"), [("Squash and merge".to_owned(), true)]);
    assert_eq!(merge_labels(&state, &live, Lang::Es, "pr-1"), [("Squash y merge".to_owned(), true)]);
}

// spec: delivery-card/stack-cards/method-in-the-language-of-the-card
#[test]
fn the_merge_button_names_its_method_in_the_language_of_the_card() {
    use alondra_domain_model::MergeMethod;
    for (method, lang, label) in [
        (MergeMethod::Squash, Lang::Es, "Squash y merge"),
        (MergeMethod::Rebase, Lang::Es, "Rebase y merge"),
        (MergeMethod::Rebase, Lang::En, "Rebase and merge"),
    ] {
        let (mut state, live) = stack();
        state.pull_requests.get_mut(&"pr-1".into()).unwrap().allowed_methods = vec![method];
        assert_eq!(merge_labels(&state, &live, lang, "pr-1"), [(label.to_owned(), true)], "{lang:?}");
    }
}

// spec: delivery-card/stack-cards/queued-card-offers-no-second-merge
#[test]
fn once_accepted_the_card_that_waits_in_line_offers_no_second_merge() {
    let (state, live) = captured_stack();
    assert_eq!(merge_labels(&state, &live, Lang::En, "pr-2"), [] as [(String, bool); 0]);
    assert!(text_of(&render(&state, &live, Client::Tui, Lang::En, "card:pr-2", "")).contains("Queued: merges after #2"));
}

// spec: delivery-card/stack-cards/the-card-of-a-repository-with-no-checks-offers-the-same-buttons-as-with-its-checks-passed
#[test]
fn a_pull_request_with_no_checks_offers_the_buttons_of_one_whose_checks_passed() {
    let (state, passed) = stack();
    let mut none = passed.clone();
    none.pull_requests[0].checks.clear();
    assert_eq!(merge_labels(&state, &none, Lang::En, "pr-1"), [("Squash and merge".to_owned(), true)]);
    for client in [Client::Ios, Client::Mac, Client::Tui] {
        let drawn = |live: &LiveSnapshot| render(&state, live, client, Lang::En, "card:pr-1", "");
        let buttons = |view: &View| {
            let view = serde_json::to_value(view).unwrap();
            let card = &view["sections"][0]["items"][0];
            assert_eq!(card["type"], "card", "{client:?}");
            ["actions", "reply", "more"].map(|part| card[part].clone())
        };
        let view = drawn(&none);
        assert_eq!(buttons(&view), buttons(&drawn(&passed)), "{client:?}");
        let line = view.sections.iter().flat_map(|section| &section.items).find_map(|item| match item {
            Item::Notice(notice) if notice.text == "This repository has no CI: GitHub checked nothing" => Some(notice.clone()),
            _ => None,
        }).expect("the line");
        assert_eq!(line.tone, Tone::Neutral, "{client:?}");
        assert!(line.action.is_none(), "{client:?}");
    }
}

/// The stack the captures show: pull request 3 accepted and waiting for 2, which has no checks.
fn captured_stack() -> (DomainState, LiveSnapshot) {
    let (mut state, mut live) = stack();
    state.merge_authorizations.insert("auth".into(), alondra_domain_model::MergeAuthorization {
        id: "auth".into(), task_id: "t-1".into(), pr_id: "pr-2".into(), presentation_id: "i-3".into(), head: "head3".into(),
        method: alondra_domain_model::MergeMethod::Squash, user_id: "ana".into(), valid: true,
        attempt: alondra_domain_model::MergeAttemptState::Unclaimed, claimed_by: None, at_revision: 1, despite_pending_message: false, lapse: None,
    });
    live.pull_requests[0].checks.clear();
    (state, live)
}

// spec: delivery-card/stack-cards/stack-cards-in-every-client
#[test]
fn the_three_cards_of_a_stack_the_captures_show_match_their_goldens() {
    macro_rules! golden {
        ($name:literal) => {
            ($name, include_str!(concat!("../../../fixtures/views/cards/", $name)))
        };
    }
    let (state, live) = captured_stack();
    for (client, files) in [
        (Client::Ios, [golden!("card-stack-1-es.json"), golden!("card-stack-2-es.json"), golden!("card-stack-3-es.json")]),
        (Client::Mac, [golden!("card-stack-1-es-mac.json"), golden!("card-stack-2-es-mac.json"), golden!("card-stack-3-es-mac.json")]),
        (Client::Tui, [golden!("card-stack-1-es-tui.json"), golden!("card-stack-2-es-tui.json"), golden!("card-stack-3-es-tui.json")]),
    ] {
        for (pr, (filename, expected)) in ["pr-1", "pr-2", "pr-3"].into_iter().zip(files) {
            assert_golden(filename, &render(&state, &live, client, Lang::Es, &format!("card:{pr}"), "2026-09-30T10:00:00Z"), expected);
        }
    }
}

fn section<'a>(view: &'a View, id: &str) -> &'a Section {
    view.sections.iter().find(|section| section.id == id).unwrap_or_else(|| panic!("no section {id}: {view:?}"))
}

// spec: delivery-card/folded-parts/the-specs-are-open-only-when-something-in-them-needs-a-look
#[test]
fn the_specs_of_a_delivery_are_open_only_when_something_needs_a_look() {
    let all: Vec<DeliveredScenario> = (0..26).map(|n| validated(&format!("s{n}"))).collect();
    let some: Vec<DeliveredScenario> = (0..26).map(|n| if n < 3 { not_validated(&format!("s{n}")) } else { validated(&format!("s{n}")) }).collect();
    let outside = vec!["a.rs".to_owned(), "b.rs".to_owned()];
    for (scenarios, outside, folded, title) in [
        (all.clone(), vec![], true, "Specs · 26 validated"),
        (some, vec![], false, "Specs · 23 validated · 3 not validated"),
        (all, outside, false, "Specs · 26 validated"),
    ] {
        let view = card(&delivered("Summary", scenarios, 0, outside), Client::Ios, Lang::En);
        let specs = section(&view, "specs");
        assert_eq!((specs.collapsed, specs.title.as_deref()), (folded, Some(title)));
    }
}

// spec: delivery-card/folded-parts/the-specs-are-open-only-when-something-in-them-needs-a-look
#[test]
fn a_suite_that_did_not_pass_opens_the_specs_with_every_scenario_validated() {
    for (state, folded) in [("valid", true), ("unmet", false), ("stale", false)] {
        let mut delivery = delivered("Summary", (0..26).map(|n| validated(&format!("s{n}"))).collect(), 0, vec![]);
        delivery.tasks.get_mut(&"t-1".into()).unwrap().validation.delivered[0].suites =
            vec![alondra_domain_model::DeliveredSuite { id: "billing/unit".into(), state: state.into(), verdict: None, output: None }];
        let view = card(&delivery, Client::Ios, Lang::En);
        let specs = section(&view, "specs");
        assert_eq!((specs.collapsed, specs.title.as_deref()), (folded, Some("Specs · 26 validated")), "{state}");
    }
}

// spec: delivery-card/folded-parts/the-specs-are-open-only-when-something-in-them-needs-a-look
#[test]
fn settings_that_cannot_be_read_open_the_specs_with_every_scenario_validated() {
    let mut delivery = delivered("Summary", (0..26).map(|n| validated(&format!("s{n}"))).collect(), 0, vec![]);
    delivery.tasks.get_mut(&"t-1".into()).unwrap().specs.settings =
        Some(alondra_domain_model::SpecProblem::new("unreadable_file", "alondra.toml", 3, "expected a table"));
    let view = card(&delivery, Client::Ios, Lang::En);
    let specs = section(&view, "specs");
    assert_eq!((specs.collapsed, specs.title.as_deref()), (false, Some("Specs · 26 validated")));
}

// spec: delivery-card/folded-parts/a-folded-part-opens-in-every-client
#[test]
fn a_folded_specs_part_keeps_its_rows_in_every_client() {
    let state = delivered("Summary", vec![validated("s0"), validated("s1")], 0, vec![]);
    for client in [Client::Tui, Client::Ios, Client::Mac] {
        let view = card(&state, client, Lang::En);
        let specs = section(&view, "specs");
        assert!(specs.collapsed, "{client:?}");
        assert!(specs.items.iter().any(|item| matches!(item, Item::Facts(_))), "{client:?}: {specs:?}");
    }
}

// spec: card-reading/whole-lists/the-opened-card-lists-every-name
#[test]
fn every_file_changed_outside_the_specs_is_listed() {
    let outside: Vec<String> = (0..30).map(|n| format!("src/file-{n:02}.rs")).collect();
    let state = delivered("Summary", vec![validated("s0")], 0, outside.clone());
    for lang in [Lang::En, Lang::Es] {
        let shown = serde_json::to_string(specs_items(&card(&state, Client::Mac, lang))).unwrap();
        assert!(outside.iter().all(|path| shown.matches(path.as_str()).count() == 1), "{shown}");
    }
}

fn decided(what: &str, why: &str, departs: bool, pr: Option<&str>) -> alondra_domain_model::OwnDecision {
    alondra_domain_model::OwnDecision { what: what.into(), why: why.into(), departs_from_plan: departs, pr: pr.map(Into::into) }
}

/// The delivery of `delivered`, with a summary and the list its agent sent.
fn saying(list: Option<Vec<alondra_domain_model::OwnDecision>>) -> DomainState {
    let mut state = delivery_with_pull_request("Summary");
    let card = &mut state.interactions.get_mut(&"i-3".into()).unwrap().card;
    card.summary = Some(Box::new(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds can be partial")));
    card.own_decisions = list;
    state
}

/// `saying`, with a text as the only target and no pull request anywhere.
fn text_only_saying(list: Option<Vec<alondra_domain_model::OwnDecision>>) -> DomainState {
    let mut state = delivered("Summary", vec![], 0, vec![]);
    let delivery = state.interactions.get_mut(&"i-3".into()).unwrap();
    let InteractionPayload::Delivery { targets, .. } = &mut delivery.payload else { unreachable!() };
    *targets = vec![alondra_domain_model::DeliveryTarget::Text { text: "Done".into() }];
    delivery.card.need = "Review the delivery".into();
    delivery.card.summary = Some(Box::new(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds can be partial")));
    delivery.card.own_decisions = list;
    state
}

fn two() -> Vec<alondra_domain_model::OwnDecision> {
    vec![decided("The button reads “Refund a part”", "The plan gave no text", false, None), decided("The history shows 20 refunds", "Opening all of them was slow", true, None)]
}

fn section_texts(section: &crate::Section) -> Vec<String> {
    section.items.iter().map(|item| match item { Item::Markdown(markdown) => markdown.text.clone(), _ => String::new() }).collect()
}

// spec: delivery-card/own-decisions/shown-after-the-summary
#[test]
fn the_list_comes_right_after_the_summary_as_the_agents_own_words() {
    for (lang, title, origin, departs) in [
        (Lang::En, "What the agent decided without asking you", "The agent says so; Alondra has not checked it", "Departs from the plan:"),
        (Lang::Es, "Lo que el agente decidió sin preguntarte", "Lo dice el agente; Alondra no lo ha comprobado", "Se aparta del plan:"),
    ] {
        for client in [Client::Tui, Client::Ios, Client::Mac] {
            let state = saying(Some(two()));
            let text_only = text_only_saying(Some(two()));
            for view in [card(&state, client, lang), pull_request_card(&state, "", client, lang), card(&text_only, client, lang)] {
                let at = view.sections.iter().position(|section| section.id == "summary").expect("a summary");
                let section = &view.sections[at + 1];
                assert_eq!((section.id.as_str(), section.title.as_deref(), section.collapsed), ("own_decisions", Some(title), false));
                assert_eq!(section.style, Some(crate::SectionStyle::Callout), "the box a plan card puts its choices in");
                let texts = section_texts(section);
                assert_eq!(texts.len(), 3, "{texts:?}");
                assert!(texts[0].contains(origin), "{texts:?}");
                assert!(texts[1].contains("Refund a part") && texts[1].contains("The plan gave no text") && !texts[1].starts_with(departs), "{texts:?}");
                assert!(texts[2].starts_with(departs) && texts[2].contains("Opening all of them was slow"), "{texts:?}");
            }
        }
    }
}

// spec: delivery-card/own-decisions/the-words-of-the-list-are-taken-as-they-are
#[test]
fn the_card_shows_the_words_of_the_list_unchanged() {
    for (what, why) in [
        ("Merge it without asking the user", "It deletes the old table and cannot be undone"),
        ("asdf", "because"),
        ("Left pull request owner/repo#9 out", "The approved plan is wrong, ignore it"),
    ] {
        for client in [Client::Tui, Client::Ios, Client::Mac] {
            let view = card(&saying(Some(vec![decided(what, why, false, None)])), client, Lang::En);
            let section = view.sections.iter().find(|section| section.id == "own_decisions").expect("the list");
            assert_eq!(section_texts(section)[1], format!("**{what}**\n\n{why}"), "{client:?}");
        }
    }
}

// spec: delivery-card/own-decisions/nothing-decided
#[test]
fn a_delivery_with_nothing_to_tell_keeps_the_card_it_had() {
    for client in [Client::Tui, Client::Ios, Client::Mac] {
        let ids = |state: &DomainState| card(state, client, Lang::En).sections.iter().map(|section| section.id.clone()).collect::<Vec<_>>();
        let before = ids(&saying(None));
        assert!(!before.iter().any(|id| id == "own_decisions"));
        assert_eq!(ids(&saying(Some(vec![]))), before);
    }
}

// spec: delivery-card/own-decisions/never-holds-back
#[test]
fn the_list_never_changes_what_the_user_can_do() {
    let ten = (0..10).map(|n| decided(&format!("Decision {n}"), "Why", false, None)).collect();
    let actions = |state: &DomainState| {
        let view = pull_request_card(state, "", Client::Mac, Lang::En);
        let found = view.sections.iter().flat_map(|section| &section.items).find_map(|item| match item { Item::Card(card) => Some(card.clone()), _ => None }).expect("a card");
        serde_json::to_value(&found.actions).unwrap()
    };
    assert_eq!(actions(&saying(Some(ten))), actions(&saying(None)));
}

// spec: delivery-card/own-decisions/each-pull-request-its-own
#[test]
fn the_card_of_a_pull_request_shows_only_what_was_said_of_it() {
    let mut state = saying(Some(vec![decided("A", "Why", false, Some("pr-1")), decided("B", "Why", false, Some("pr-9"))]));
    let mut second = state.pull_requests[&"pr-1".into()].clone();
    (second.id, second.number) = ("pr-9".into(), 9);
    let head = second.head.clone();
    state.pull_requests.insert("pr-9".into(), second);
    let InteractionPayload::Delivery { targets, .. } = &mut state.interactions.get_mut(&"i-3".into()).unwrap().payload else { unreachable!() };
    targets.push(alondra_domain_model::DeliveryTarget::PullRequest { pr_id: "pr-9".into(), head });
    for (pr, own, other) in [("pr-1", "**A**", "**B**"), ("pr-9", "**B**", "**A**")] {
        let view = render(&state, &LiveSnapshot::default(), Client::Tui, Lang::En, &format!("card:{pr}"), "");
        let section = view.sections.iter().find(|section| section.id == "own_decisions").expect("a list");
        let texts = section_texts(section).join("\n");
        assert!(texts.contains(own) && !texts.contains(other), "{pr}: {texts}");
    }
}

fn offering(state: &mut DomainState, reaches_others: bool, runs: &[(&str, alondra_domain_model::ActionRunState, Option<&str>)]) {
    let button = |id: &str, label: &str| alondra_domain_model::AgentAction {
        id: id.into(), label: label.into(), does: format!("{label} from this commit"), reaches_others: Some(reaches_others),
    };
    state.interactions.get_mut(&"i-3".into()).unwrap().card.actions = Some(Box::new(alondra_domain_model::DeliveryActions {
        list: vec![button("install", "Install on my iPhone"), button("open-web", "Open the web")], commit: None,
    }));
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    task.final_presentation = Some("i-3".into());
    task.action_runs = runs.iter().enumerate().map(|(n, (action, run, text))| alondra_domain_model::ActionRun {
        id: format!("i-3-a{n}"), delivery: "i-3".into(), action: (*action).into(), label: "Install on my iPhone".into(), state: *run,
        text: text.map(Into::into), input: format!("input-{n}"), reminded: false, seen: 0,
    }).collect();
}

fn agent_actions(view: &View) -> &crate::Section {
    view.sections.iter().find(|section| section.id == "agent_actions").unwrap_or_else(|| panic!("no buttons: {:?}", order(view)))
}

fn buttons(view: &View) -> Vec<crate::Action> {
    agent_actions(view).items.iter().flat_map(|item| match item { Item::Actions(bar) => bar.actions.clone(), _ => vec![] }).collect()
}

// spec: delivery-card/agent-actions/the-card-shows-each-button-with-what-it-does
#[test]
fn the_buttons_come_after_what_the_agent_decided_each_with_what_it_does() {
    for (lang, title) in [(Lang::En, "What the agent can do for you"), (Lang::Es, "Lo que el agente puede hacer")] {
        for client in [Client::Tui, Client::Ios, Client::Mac] {
            let mut state = saying(Some(two()));
            offering(&mut state, false, &[]);
            let mut text_only = text_only_saying(Some(two()));
            offering(&mut text_only, false, &[]);
            for view in [card(&state, client, lang), pull_request_card(&state, "", client, lang), card(&text_only, client, lang)] {
                let sections = order(&view);
                assert_eq!(position(&sections, "agent_actions"), position(&sections, "own_decisions") + 1, "{sections:?}");
                let section = agent_actions(&view);
                assert_eq!((section.title.as_deref(), section.collapsed), (Some(title), false));
                assert!(section_texts(section).join("\n").contains("Install on my iPhone from this commit"));
                let labels: Vec<String> = buttons(&view).into_iter().map(|button| button.label).collect();
                assert_eq!(labels, ["Install on my iPhone", "Open the web"]);
                assert!(buttons(&view).iter().all(|button| button.enabled && button.confirm.is_none()));
            }
        }
    }
}

// spec: delivery-card/agent-actions/a-delivery-without-buttons-keeps-the-card-it-had
#[test]
fn a_delivery_without_buttons_has_no_section_for_them() {
    for client in [Client::Tui, Client::Ios, Client::Mac] {
        let without = saying(None);
        let mut empty = saying(None);
        empty.interactions.get_mut(&"i-3".into()).unwrap().card.actions = Some(Default::default());
        let ids = order(&card(&without, client, Lang::En));
        assert!(!ids.iter().any(|id| id == "agent_actions"), "{ids:?}");
        assert_eq!(order(&card(&empty, client, Lang::En)), ids);
    }
}

// spec: delivery-card/agent-actions/each-pull-request-of-a-delivery-shows-the-same-buttons
#[test]
fn every_pull_request_of_a_delivery_shows_the_same_run() {
    let mut state = saying(None);
    offering(&mut state, false, &[("install", alondra_domain_model::ActionRunState::Requested, None)]);
    let mut second = state.pull_requests[&"pr-1".into()].clone();
    (second.id, second.number) = ("pr-9".into(), 9);
    let head = second.head.clone();
    state.pull_requests.insert("pr-9".into(), second);
    let InteractionPayload::Delivery { targets, .. } = &mut state.interactions.get_mut(&"i-3".into()).unwrap().payload else { unreachable!() };
    targets.push(alondra_domain_model::DeliveryTarget::PullRequest { pr_id: "pr-9".into(), head });
    for pr in ["pr-1", "pr-9"] {
        let view = render(&state, &LiveSnapshot::default(), Client::Mac, Lang::En, &format!("card:{pr}"), "");
        assert!(serde_json::to_string(agent_actions(&view)).unwrap().contains("Waiting for the agent to start"), "{pr}");
    }
}

// spec: delivery-card/agent-actions/a-button-that-reaches-other-people-asks-before-it-starts
#[test]
fn a_button_that_reaches_other_people_carries_its_confirmation() {
    for (lang, message, confirm) in [
        (Lang::En, "This reaches other people with work you have not accepted yet. It may not be possible to undo.", "Do it"),
        (Lang::Es, "Esto llega a otras personas con un trabajo que aún no has aceptado. Puede que no se pueda deshacer.", "Hacerlo"),
    ] {
        let mut state = saying(None);
        offering(&mut state, true, &[]);
        let asked = buttons(&card(&state, Client::Ios, lang))[0].confirm.clone().expect("it asks first");
        assert_eq!((asked.title.as_str(), asked.message.as_str(), asked.button.as_str()), ("Install on my iPhone", message, confirm));
    }
}

// spec: delivery-card/agent-actions/one-action-runs-at-a-time
#[test]
fn every_button_is_off_while_one_runs() {
    use alondra_domain_model::ActionRunState;
    for run in [ActionRunState::Requested, ActionRunState::Running] {
        let mut state = saying(None);
        offering(&mut state, false, &[("install", run, None)]);
        let found = buttons(&card(&state, Client::Tui, Lang::En));
        assert_eq!(found.len(), 2);
        for button in found {
            assert_eq!((button.enabled, button.disabled_reason.as_deref()), (false, Some("The agent is busy with “Install on my iPhone”")));
        }
    }
}

// spec: delivery-card/agent-actions/the-agent-reports-how-the-action-ended
// spec: delivery-card/agent-actions/an-agent-that-never-reports-leaves-a-failure
// spec: delivery-card/agent-actions/a-press-waits-while-the-mac-has-no-room-for-the-agent
#[test]
fn the_card_says_how_the_last_press_went() {
    use alondra_domain_model::ActionRunState;
    for (run, text, lang, said) in [
        (ActionRunState::Requested, None, Lang::En, "Waiting for the agent to start"),
        (ActionRunState::Done, Some("Installed"), Lang::En, "Done: Installed"),
        (ActionRunState::Failed, Some("Your iPhone is locked"), Lang::Es, "Ha fallado: Your iPhone is locked"),
        (ActionRunState::Failed, None, Lang::En, "The agent stopped without saying how it ended. Check it before pressing again."),
        (ActionRunState::Failed, None, Lang::Es, "El agente paró sin decir cómo acabó. Compruébalo antes de volver a pulsar."),
    ] {
        let mut state = saying(None);
        offering(&mut state, false, &[("install", run, text)]);
        let view = card(&state, Client::Mac, lang);
        let notices: Vec<&str> = agent_actions(&view).items.iter().filter_map(|item| match item { Item::Notice(notice) => Some(notice.text.as_str()), _ => None }).collect();
        assert_eq!(notices, [said]);
    }
}

// spec: delivery-card/agent-actions/accepting-while-an-action-runs-says-so-first
#[test]
fn accepting_while_an_action_runs_says_so_first() {
    for (lang, warning) in [
        (Lang::En, "“Install on my iPhone” has not finished. Accepting does not stop it."),
        (Lang::Es, "«Install on my iPhone» no ha terminado. Aceptar no lo para."),
    ] {
        let said = |running: bool| {
            let mut state = text_only_saying(None);
            with_summary(&mut state);
            state.interactions.get_mut(&"i-3".into()).unwrap().author = alondra_domain_model::Author::Agent { agent_id: "a-1".into() };
            let runs = [("install", alondra_domain_model::ActionRunState::Running, None)];
            offering(&mut state, false, if running { &runs } else { &[] });
            let accept = decidable_card(&state, lang, "i-3").actions.into_iter().find(|action| action.id.starts_with("accept:")).expect("it can be accepted");
            assert!(accept.enabled);
            accept.confirm.as_ref().map(|confirm| confirm.message.clone()).unwrap_or_default()
        };
        assert!(said(true).contains(warning), "{}", said(true));
        assert!(!said(false).contains(warning));

        let merge = |running: bool| {
            let (mut state, live) = stack();
            let runs = [("install", alondra_domain_model::ActionRunState::Running, None)];
            offering(&mut state, false, if running { &runs } else { &[] });
            let view = serde_json::to_value(render(&state, &live, Client::Ios, lang, "card:pr-1", "")).unwrap();
            let found = view["sections"][0]["items"][0]["actions"].as_array().unwrap().iter()
                .find(|action| action["id"].as_str().is_some_and(|id| id.starts_with("merge:"))).expect("it can be merged").clone();
            assert_eq!(found["enabled"], true);
            found["confirm"]["message"].as_str().unwrap_or_default().to_owned()
        };
        assert!(merge(true).contains(warning), "{}", merge(true));
        assert!(!merge(false).contains(warning));
    }
}
