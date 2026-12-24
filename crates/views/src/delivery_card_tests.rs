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
        sections: vec![],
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

// spec: delivery-card/order/summary-before-specs [unit]
#[test]
fn the_summary_of_a_delivery_comes_before_its_specs_and_its_specs_before_its_plan() {
    let body = "## Qué cambia para ti\n\nPuedes reembolsar una parte de un pedido.";
    let mut plain = delivered(body, (0..26).map(|n| validated(&format!("s{n}"))).collect(), 0, vec![]);
    with_plan(&mut plain);
    let view = card(&plain, Client::Tui, Lang::Es);
    let sections = order(&view);
    assert_eq!(&sections[..4], ["card", "content", "specs", "plan"], "{sections:?}");
    let content = view.sections.iter().find(|section| section.id == "content").unwrap();
    assert!(matches!(&content.items[..], [Item::Markdown(markdown)] if markdown.text.contains("Qué cambia para ti")), "{content:?}");

    let open = delivered(body, (0..26).map(|n| validated(&format!("s{n}"))).collect(), 0, vec![]);
    let mut with_pr = pr_fixture();
    for review in ["i-5", "i-6"] {
        with_pr.interactions.remove(&review.into());
    }
    with_pr.tasks = open.tasks;
    with_plan(&mut with_pr);
    let delivery = with_pr.interactions.get_mut(&"i-3".into()).unwrap();
    delivery.body = body.into();
    delivery.card.need = "Review the delivery".into();
    delivery.card.content = Some(alondra_domain_model::CardContent { kind: alondra_domain_model::ContentKind::Report, summary: None, body: body.into() });
    for client in [Client::Ios, Client::Mac] {
        let view = pull_request_card(&with_pr, body, client, Lang::Es);
        let sections = order(&view);
        assert!(position(&sections, "card") < position(&sections, "description"), "{client:?}: {sections:?}");
        assert!(position(&sections, "description") < position(&sections, "specs"), "{client:?}: {sections:?}");
        assert!(position(&sections, "specs") < position(&sections, "plan"), "{client:?}: {sections:?}");
    }
}

// spec: delivery-card/scenario-state/every-scenario-folded [unit]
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

// spec: delivery-card/scenario-state/state-words [unit]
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
        number: 1, head: HEAD.into(), implemented: HEAD.into(), scope: vec![], state: RoundState::Validating, generation: None, findings: None, retried: false, returned: false,
        items: vec![RoundItem { subject: "billing.refunds/running".into(), kind: ValidationKind::Adequate, inputs: "x".into(), state: ValidationState::Running, reason: None }],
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

// spec: delivery-card/scenario-state/not-validated-first [unit]
#[test]
fn what_is_not_validated_comes_first_then_what_rests_on_a_judgment() {
    let state = delivered("Summary", vec![validated("a"), not_validated("b"), by_judgment("c"), not_validated("d")], 0, vec![]);

    let view = opened(&state, Client::Mac, Lang::En);

    let ids: Vec<&str> = sheet(&view).all_scenarios().map(|scenario| scenario.id.rsplit('/').next().unwrap()).collect();
    assert_eq!(ids, ["b", "d", "c", "a"]);
}

// spec: delivery-card/ignored-files/ignored-total [unit]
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

// spec: delivery-card/ignored-files/nothing-ignored [unit]
#[test]
fn a_delivery_that_changed_no_ignored_file_holds_no_line_about_them() {
    for lang in [Lang::Es, Lang::En] {
        let view = card(&delivered("Summary", vec![validated("a")], 0, vec![]), Client::Tui, lang);

        let said = serde_json::to_string(specs_items(&view)).unwrap();
        assert!(!said.contains("ignorados") && !said.contains("ignore"), "{said}");
    }
}

// spec: delivery-card/ignored-files/older-delivery-kept [unit]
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
    assert!(said.contains("tools/file-000.py") && said.contains("tools/file-019.py") && !said.contains("tools/file-020.py"), "{said}");
    assert!(said.contains("y 180 más"), "{said}");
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

// spec: delivery-card/boundary/draws-from-state-only [unit]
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
    state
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

// spec: delivery-card/order/summary-before-specs [unit]
// spec: delivery-card/scenario-state/not-validated-first [unit]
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
        assert_eq!(&order(&view)[..3], ["card", "content", "specs"], "{filename}");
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

// spec: delivery-card/captures/shows-without-provider [unit]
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

// spec: delivery-card/captures/older-delivery-unchanged [unit]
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

// spec: delivery-card/whole-card/own-summary-not-pr-description [unit]
#[test]
fn the_pull_request_description_stays_out_of_the_card() {
    let state = delivery_with_pull_request("## Qué cambia para ti\n\nPuedes reembolsar.");
    let view = pull_request_card(&state, "Texto largo del pull request", Client::Ios, Lang::Es);

    let said = everything_said(&view);
    assert!(said.contains("Qué cambia para ti"), "{said}");
    assert!(!said.contains("Texto largo del pull request"), "{said}");
}

// spec: delivery-card/whole-card/summary-never-cut [unit]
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
        delivery: "i-3".into(), head: HEAD.into(), specs, suites: vec![], outside: vec![], ignored: 0, sections: vec![],
    });
    state
}

// spec: delivery-card/whole-card/spec-row-counts-only [unit]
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

// spec: delivery-card/whole-card/six-hundred-scenarios [unit]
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

// spec: delivery-card/whole-card/spec-opens-on-demand [unit]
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

// spec: delivery-card/whole-card/spec-view-refuses-unknown [unit]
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
