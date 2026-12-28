//! The map of a task's specs, the views suite of the component `task-specs-screen`: what the daemon
//! builds for a client that announces `spec_map`, in both languages.
use super::*;
use alondra_domain_model::specs::{self, DecisionFields, KeptComponent, KeptSpec, SpecDirs, StoredImage};
use alondra_view_model::MapDiffKind;
use alondra_domain_model::{
    DeclaringTest, DeliveredScenario, DeliveredSpec, DeliveredValidation, DeliveredVerdict, Hold, ValidationKind, ValidationVerdict, SpecCheck, SpecContent, SpecDraft, SpecFiles, SpecLevel, SpecMode, SpecProblem,
};
use std::collections::BTreeMap;

pub(super) const PARTIAL_PATH: &str = "specs/billing/partial.feature";
pub(super) const REFUNDS_PATH: &str = "specs/billing/refunds.feature";
pub(super) const BALANCES_PATH: &str = "specs/payments/balances.feature";
pub(super) const BOUNDARY_PATH: &str = "specs/billing/boundary.toml";
const DIAGRAM_PATH: &str = "specs/billing/refund-flow.mmd";
const MOCKUP_PATH: &str = "specs/billing/refund-sheet.png";
pub(super) const DECISION_PATH: &str = "docs/decisions/refund-what-is-left.md";
const REFERENCE_PATH: &str = "docs/reference/billing.md";
const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

pub(super) const PARTIAL: &str = "@spec:billing.partial\n@decision:refund-what-is-left\n@diagram:refund-flow.mmd\nFeature: Partial refunds\n  Any amount up to what is left of the order comes back.\n\n  @id:part @mockup:refund-sheet.png\n  Scenario: Part of an order\n    Given a paid order of 30 EUR\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n\n  @id:more-than-left\n  Scenario: More than what is left\n    Given an order with 20 EUR left\n    When 30 EUR are refunded\n    Then the refund is refused\n\n  @id:at-once\n  Scenario: Two refunds at the same time\n    Given an order with 20 EUR left\n    When two refunds of 20 EUR arrive together\n    Then only one is paid\n";
pub(super) const REFUNDS_BEFORE: &str = "@spec:billing.refunds\nFeature: Refunds\n\n  @id:full\n  Scenario: Full refund\n    Given a paid order of 30 EUR\n    When the order is refunded\n    Then the customer receives 30 EUR\n\n  @id:refused\n  Scenario: Partial is refused\n    Given a paid order of 30 EUR\n    When 10 EUR are refunded\n    Then the refund is refused\n";
const BALANCES_BEFORE: &str = "@spec:payments.balances\nFeature: Balances\n\n  @id:sum\n  Scenario: Entries add up\n    Given two entries\n    When the balance is read\n    Then it is their sum\n";
const BALANCES_AFTER: &str = "@spec:payments.balances\nFeature: Balances\n\n  @id:sum\n  Scenario: Entries add up\n    Given two entries\n    When the balance is read\n    Then it is their sum\n\n  @id:refund-entry\n  Scenario: A refund posts an entry\n    Given a refund\n    When it is paid\n    Then the payments holds its entry\n";
pub(super) const BILLING_BOUNDARY: &str = "id = \"billing\"\nowns = [\"src/billing/**\"]\nregenerates = [\"src/billing/src/**\"]\ndepends_on = [\"payments\"]\n\n[[suite]]\nid = \"unit\"\nrun = [\"bazelisk\", \"test\", \"//src/billing:test\"]\n";
const LEDGER_BOUNDARY: &str = "id = \"payments\"\nowns = [\"src/payments/**\"]\n";
const REFERENCE_BEFORE: &str = "# Billing\n\n## How refunds work\n<!-- section: billing.how-refunds-work explains: billing.refunds -->\n\nA refund returns the money.\n";
const REFERENCE_AFTER: &str = "# Billing\n\n## How refunds work\n<!-- section: billing.how-refunds-work explains: billing.refunds, billing.partial -->\n\nA refund returns the money, all or part of it.\n";

fn refunds_after() -> String {
    REFUNDS_BEFORE.replace("    Then the customer receives 30 EUR\n", "    Then the customer receives 30 EUR\n    And the sheet says \"Refunded\"\n    And nothing is left to refund\n")
}

pub(super) fn dirs() -> SpecDirs {
    SpecDirs { specs: "specs".into(), decisions: Some("docs/decisions".into()), reference: Some("docs/reference".into()), probata: false }
}

fn image() -> StoredImage {
    StoredImage { file: "files/images/abc.png".into(), fingerprint: "sha256:abc".into(), bytes: 10, width: 1170, height: 2532 }
}

fn decision() -> String {
    specs::decision_text(&DecisionFields {
        id: "refund-what-is-left".into(), title: "A refund never exceeds what is left of its order".into(), context: "Why".into(),
        decision: "What".into(), consequences: "Then".into(), confirmation: "A test".into(), supersedes: vec![],
    }, "proposed", "2026-11-30")
}

fn text(text: &str) -> Option<SpecContent> {
    Some(SpecContent::Text(text.into()))
}

pub(super) fn kept() -> BTreeMap<String, KeptComponent> {
    let other = |id: &str, title: &str, scenarios: usize| KeptSpec { id: id.into(), path: format!("specs/billing/{id}.feature"), title: title.into(), scenarios };
    let payments_other = |id: &str| KeptSpec { id: format!("payments.{id}"), path: format!("specs/payments/{id}.feature"), title: format!("Payments {id}"), scenarios: 1 };
    [
        ("billing".to_owned(), KeptComponent { path: BOUNDARY_PATH.into(), boundary: BILLING_BOUNDARY.into(), specs: vec![other("billing.receipts", "Refund receipts", 4), other("billing.reports", "Refund reports", 2)], more: 0 }),
        ("payments".to_owned(), KeptComponent { path: "specs/payments/boundary.toml".into(), boundary: LEDGER_BOUNDARY.into(), specs: vec![payments_other("a"), payments_other("b")], more: 0 }),
    ].into()
}

/// The proposal of the plan: a new spec, a changed one, a changed spec of another component, a
/// decision, a diagram, a mockup and a changed reference section.
pub(super) fn proposal() -> (SpecFiles, SpecCheck) {
    let files: SpecFiles = [
        (PARTIAL_PATH.to_owned(), text(PARTIAL)),
        (REFUNDS_PATH.to_owned(), text(&refunds_after())),
        (BALANCES_PATH.to_owned(), text(BALANCES_AFTER)),
        (DIAGRAM_PATH.to_owned(), text("flowchart LR\n  a --> b")),
        (MOCKUP_PATH.to_owned(), Some(SpecContent::Mockup(image()))),
        (DECISION_PATH.to_owned(), text(&decision())),
        (REFERENCE_PATH.to_owned(), text(REFERENCE_AFTER)),
    ].into();
    let before: SpecFiles = [
        (PARTIAL_PATH.to_owned(), None),
        (REFUNDS_PATH.to_owned(), text(REFUNDS_BEFORE)),
        (BALANCES_PATH.to_owned(), text(BALANCES_BEFORE)),
        (DIAGRAM_PATH.to_owned(), None),
        (MOCKUP_PATH.to_owned(), None),
        (DECISION_PATH.to_owned(), None),
        (REFERENCE_PATH.to_owned(), text(REFERENCE_BEFORE)),
    ].into();
    let decisions = [("refund-what-is-left".to_owned(), "A refund never exceeds what is left of its order".to_owned())].into();
    (files, SpecCheck { mode: SpecMode::Committed, before, dirs: dirs(), decisions, kept: kept(), ..SpecCheck::default() })
}

/// Task t-1, whose plan i-1 waits for the user with `proposal`.
pub(super) fn planned() -> DomainState {
    planned_with(proposal())
}

pub(super) fn planned_with((files, check): (SpecFiles, SpecCheck)) -> DomainState {
    let mut state = fixture();
    super::tests::hold_plan(&mut state);
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    task.title = "Partial refunds".into();
    task.specs.draft = Some(SpecDraft { level: SpecLevel::Light, files, check, revision: 7, edited: false, summary: None });
    state
}

/// Where the button of the card `key` leads; any other key is itself.
pub(super) fn specs_of(state: &DomainState, key: &str) -> String {
    match key.strip_prefix("card:") {
        Some(card) if state.holds.get(&card.into()) == Some(&Hold::Plan) => "task_specs:t-1".into(),
        Some(_) => format!("task_specs:t-1:{key}"),
        None => key.into(),
    }
}

pub(super) fn with_map(state: &DomainState, lang: Lang, key: &str) -> View {
    let mut view = render(state, &LiveSnapshot::default(), Client::Tui, lang, &specs_of(state, key), "");
    ClientCapabilities::parse("spec_map").unwrap().adapt_view(&mut view, lang);
    view
}

pub(super) fn the_map(view: &View) -> SpecMap {
    let maps: Vec<&SpecMap> = view.sections.iter().flat_map(|section| &section.items).filter_map(|item| match item { Item::SpecMap(map) => Some(&**map), _ => None }).collect();
    let [map] = &maps[..] else { panic!("one map expected: {view:?}") };
    (*map).clone()
}

pub(super) fn node<'a>(map: &'a SpecMap, id: &str) -> &'a MapNode {
    map.node(id).unwrap_or_else(|| panic!("no node {id} in {:?}", map.nodes.iter().map(|node| &node.id).collect::<Vec<_>>()))
}

fn lines<'a>(node: &'a MapNode, label: &str) -> &'a [MapLine] {
    node.blocks.iter().find_map(|block| match block {
        MapBlock::Lines { label: Some(found), lines } if found == label => Some(&lines[..]),
        _ => None,
    }).unwrap_or_else(|| panic!("no lines {label} in {node:?}"))
}

fn facts(node: &MapNode) -> Vec<(String, String, Option<String>)> {
    node.blocks.iter().filter_map(|block| match block { MapBlock::Facts { items } => Some(items), _ => None }).flatten()
        .map(|fact| (fact.label.clone(), fact.value.clone(), fact.mark.as_ref().map(|mark| mark.word.clone()))).collect()
}

fn diagram(node: &MapNode) -> String {
    node.blocks.iter().find_map(|block| match block { MapBlock::Diagram { code, .. } if code.starts_with("flowchart") => Some(code.clone()), _ => None }).expect("a flowchart")
}

// spec: task-specs-screen/map/summary [unit]
#[test]
fn the_summary_says_what_the_specs_change() {
    let state = planned();
    for (lang, stage, summary, first) in [
        (Lang::En, "Plan waiting for approval · Light", "2 components · 3 specs · 5 scenarios: 4 new, 1 changed · 1 decision · 1 diagram · 1 mockup", "Summary"),
        (Lang::Es, "Plan por aprobar · Ligero", "2 componentes · 3 specs · 5 escenarios: 4 nuevos, 1 cambiado · 1 decisión · 1 diagrama · 1 mockup", "Resumen"),
    ] {
        let map = the_map(&with_map(&state, lang, "task_specs:t-1"));
        assert_eq!((map.stage.as_str(), map.summary.as_str()), (stage, summary), "{lang:?}");
        assert_eq!((map.nodes[0].title.as_str(), map.nodes[0].kind, map.selected.as_str()), (first, MapKind::Summary, "scenario:billing.partial/part"));
    }
}

// spec: task-specs-screen/map/summary-components [unit]
#[test]
fn the_summary_names_each_touched_component_and_draws_what_it_depends_on() {
    let map = the_map(&with_map(&planned(), Lang::En, "task_specs:t-1"));
    let summary = node(&map, "summary");
    let found: Vec<(&str, &str)> = lines(summary, "Components it touches").iter().map(|line| (line.text.as_str(), line.detail.as_deref().unwrap())).collect();
    assert_eq!(found, [("billing", "src/billing/** · 2 of its 4 specs change"), ("payments", "src/payments/** · 1 of its 3 specs change")]);
    let spanish = the_map(&with_map(&planned(), Lang::Es, "task_specs:t-1"));
    let said: Vec<&str> = lines(node(&spanish, "summary"), "Componentes que toca").iter().map(|line| line.detail.as_deref().unwrap()).collect();
    assert_eq!(said, ["src/billing/** · cambian 2 de sus 4 specs", "src/payments/** · cambia 1 de sus 3 specs"]);
    let code = diagram(summary);
    assert!(code.contains("billing[\"billing\"]") && code.contains("payments[\"payments\"]") && code.contains("billing --> payments"), "{code}");
    assert_eq!(code.matches("-->").count(), 1);
}

// spec: task-specs-screen/map/tree [unit]
#[test]
fn the_map_lists_its_nodes_in_a_fixed_order() {
    let map = the_map(&with_map(&planned(), Lang::En, "task_specs:t-1"));
    let order: Vec<(&str, Option<&str>)> = map.nodes.iter().filter(|node| node.kind != MapKind::Scenario).map(|node| (node.title.as_str(), node.parent.as_deref())).collect();
    assert_eq!(order, [
        ("Summary", None),
        ("Components", None),
        ("billing", Some("components")),
        ("Partial refunds", Some("component:billing")),
        ("Refunds", Some("component:billing")),
        ("payments", Some("components")),
        ("Balances", Some("component:payments")),
        ("Decisions", None),
        ("A refund never exceeds what is left of its order", Some("decisions")),
        ("Reference", None),
        ("How refunds work", Some("reference")),
    ]);
    let partial: Vec<&str> = map.nodes.iter().filter(|node| node.parent.as_deref() == Some("spec:billing.partial")).map(|node| node.title.as_str()).collect();
    assert_eq!(partial, ["Part of an order", "More than what is left", "Two refunds at the same time"]);
}

// spec: task-specs-screen/map/marks [unit]
#[test]
fn a_spec_says_how_it_changed_with_a_mark_and_a_word() {
    let removed = "@spec:billing.gone\nFeature: Gone\n\n  @id:x\n  Scenario: Gone\n    Given a thing\n    When it happens\n    Then it is done\n";
    let files: SpecFiles = [(PARTIAL_PATH.to_owned(), text(PARTIAL)), (REFUNDS_PATH.to_owned(), text(&refunds_after())), ("specs/billing/gone.feature".to_owned(), None)].into();
    let before: SpecFiles = [(PARTIAL_PATH.to_owned(), None), (REFUNDS_PATH.to_owned(), text(REFUNDS_BEFORE)), ("specs/billing/gone.feature".to_owned(), text(removed))].into();
    let (_, mut check) = proposal();
    check.before = before;
    let state = planned_with((files, check));
    for (lang, words) in [(Lang::En, ["new", "changed", "removed", "unchanged"]), (Lang::Es, ["nueva", "cambiada", "eliminada", "sin cambios"])] {
        let map = the_map(&with_map(&state, lang, "task_specs:t-1"));
        let mark = |id: &str| node(&map, id).mark.as_ref().map(|mark| (mark.symbol.clone(), mark.word.clone())).unwrap();
        assert_eq!(mark("spec:billing.partial"), ("+".into(), words[0].into()));
        assert_eq!(mark("spec:billing.refunds"), ("~".into(), words[1].into()));
        assert_eq!(mark("spec:billing.gone"), ("−".into(), words[2].into()));
        let billing = node(&map, "component:billing");
        let other = lines(billing, "Specs").iter().find(|line| line.text == "Refund receipts").and_then(|line| line.mark.clone()).unwrap();
        assert_eq!((other.symbol.as_str(), other.word.as_str()), ("·", words[3]));
    }
}

pub(super) fn delivery() -> DomainState {
    let mut state = planned();
    state.holds.clear();
    let (files, check) = proposal();
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    task.specs.draft = None;
    task.specs.approve(&"i-1".into(), 8, SpecLevel::Light, &files, &check);
    let scenario = |spec: &str, id: &str, state: &str, judged: Option<&str>| DeliveredScenario {
        id: format!("{spec}/{id}"), title: id.into(), steps: vec![],
        states: vec![(if judged.is_some() { "judged" } else { "passes" }.into(), state.into())],
        tests: if judged.is_some() { vec![] } else { vec![DeclaringTest { path: format!("src/billing/{id}.rs"), line: 12, name: None, suites: vec!["billing/unit".into()] }] },
        judged: judged.map(Into::into),
        verdicts: if judged.is_none() { vec![] } else { vec![DeliveredVerdict { kind: ValidationKind::Judged, verdict: ValidationVerdict::Met, reasoning: Some("It is refused.".into()), nearest_wrong: None, evidence: vec![], captures: vec![] }] },
    };
    let spec = |id: &str, path: &str, source: &str, base: Option<&str>, scenarios| DeliveredSpec {
        id: id.into(), path: path.into(), title: id.into(), scenarios, source: Some(source.into()), base: base.map(Into::into),
        parts: BTreeMap::new(), base_parts: BTreeMap::new(), decisions: BTreeMap::new(),
    };
    let refunds = REFUNDS_BEFORE.to_owned() + "\n  @id:third\n  Scenario: Third\n    Given a thing\n    When it happens\n    Then it is done\n";
    task.validation.delivered.push(DeliveredValidation {
        delivery: "i-3".into(), head: HEAD.into(),
        specs: vec![
            spec("billing.partial", PARTIAL_PATH, &PARTIAL.replace("@diagram:refund-flow.mmd\n", "").replace("  @id:part @mockup:refund-sheet.png", "  @id:part"), None, vec![
                scenario("billing.partial", "part", "valid", None), scenario("billing.partial", "more-than-left", "valid", Some("judged")), scenario("billing.partial", "at-once", "failed", None)]),
            spec("billing.refunds", REFUNDS_PATH, &refunds, Some(&refunds), vec![
                scenario("billing.refunds", "full", "valid", None), scenario("billing.refunds", "refused", "valid", None), scenario("billing.refunds", "third", "valid", None)]),
        ],
        suites: vec![], outside: vec![], ignored: 0, sections: vec![], probata: None,
    });
    state
}

// spec: task-specs-screen/map/starts-open [unit]
#[test]
fn what_starts_open_is_decided_by_the_daemon() {
    let map = the_map(&with_map(&planned(), Lang::En, "task_specs:t-1"));
    for open in ["components", "component:billing", "component:payments", "decisions", "reference"] {
        assert!(node(&map, open).open, "{open}");
    }
    let opened: Vec<&str> = map.nodes.iter().filter(|node| node.kind == MapKind::Spec && node.open).map(|node| node.id.as_str()).collect();
    assert_eq!(opened, ["spec:billing.partial"]);
    let map = the_map(&with_map(&delivery(), Lang::En, "card:i-3"));
    let opened: Vec<&str> = map.nodes.iter().filter(|node| node.kind == MapKind::Spec && node.open).map(|node| node.id.as_str()).collect();
    assert_eq!(opened, ["spec:billing.partial"]);
    assert!(node(&map, "component:billing").open);
}

// spec: task-specs-screen/map/validated-states [unit]
#[test]
fn once_delivered_each_scenario_says_its_state() {
    for (lang, summary) in [
        (Lang::En, "6 scenarios: 4 validated · 1 by judgment · 1 not validated · on the commit 0123456"),
        (Lang::Es, "6 escenarios: 4 validados · 1 por juicio · 1 sin validar · en el commit 0123456"),
    ] {
        let map = the_map(&with_map(&delivery(), lang, "card:i-3"));
        assert_eq!(map.summary, summary);
        let failed = node(&map, "scenario:billing.partial/at-once");
        assert!(failed.state.as_ref().is_some_and(|state| state.icon == Icon::Warning), "{failed:?}");
        assert!(failed.blocks.iter().any(|block| matches!(block, MapBlock::Result { .. })));
        let partial = node(&map, "spec:billing.partial");
        assert!(partial.note.as_deref().unwrap().contains(if lang == Lang::En { "1 not validated" } else { "1 sin validar" }));
        let first = &lines(partial, if lang == Lang::En { "Scenarios" } else { "Escenarios" })[0];
        assert_eq!(first.text, "Two refunds at the same time", "the scenarios not validated come first");
        let counted = if lang == Lang::En { "4 validated · 1 by judgment · 1 not validated" } else { "4 validados · 1 por juicio · 1 sin validar" };
        let billing = node(&map, "component:billing");
        assert_eq!(billing.note.as_deref(), Some(counted));
        assert!(billing.state.as_ref().is_some_and(|state| state.icon == Icon::Warning), "{billing:?}");
        let delivery_card = render(&delivery(), &LiveSnapshot::default(), Client::Tui, lang, "card:i-3", "");
        assert!(delivery_card.sections.iter().flat_map(|section| &section.items).all(|item| !matches!(item, Item::SpecSheet(_))), "the card holds no scenario");
        let opened: Vec<View> = ["billing.partial", "billing.refunds"].into_iter()
            .filter_map(|id| crate::build(&format!("delivery_spec:i-3:{id}"), RenderContext { domain: &delivery(), index: &alondra_domain_model::ReadIndex::build(&delivery()), live: &LiveSnapshot::default(), client: Client::Tui, lang, transport: Transport::Loopback, cursor: "", rendered_at: "" }).ok())
            .collect();
        let shown: Vec<(&str, &SheetResult)> = opened.iter().flat_map(|view| &view.sections).flat_map(|section| &section.items)
            .filter_map(|item| match item { Item::SpecSheet(sheet) => Some(sheet), _ => None })
            .flat_map(|sheet| sheet.all_scenarios()).map(|scenario| (scenario.id.as_str(), scenario.result.as_ref().unwrap())).collect();
        assert_eq!(shown.len(), 6);
        for (id, wanted) in shown {
            let found = node(&map, &format!("scenario:{id}"));
            let result = found.blocks.iter().find_map(|block| match block { MapBlock::Result { result } => Some(result), _ => None });
            assert_eq!((result, found.state.as_ref()), (Some(wanted), Some(&wanted.state)), "{id}");
            assert!(!wanted.checks.is_empty(), "{id}");
            let judgment = if lang == Lang::En { "Judgment · " } else { "Juicio · " };
            assert!(wanted.verdicts.iter().all(|verdict| verdict.line.text.starts_with(judgment)), "{wanted:?}");
            assert_eq!(wanted.verdicts.is_empty(), !id.ends_with("more-than-left"), "{id}");
            assert_eq!(wanted.tests.is_empty(), id.ends_with("more-than-left"), "{id}");
        }
    }
}

// spec: task-specs-screen/map/component-node [unit]
#[test]
fn a_component_shows_its_boundary_all_its_specs_and_what_it_depends_on() {
    for (lang, note, unchanged, receipts) in [(Lang::En, "2 of 4 specs", "boundary unchanged", "4 scenarios"), (Lang::Es, "2 de 4 specs", "frontera sin cambios", "4 escenarios")] {
        let map = the_map(&with_map(&planned(), lang, "task_specs:t-1"));
        let billing = node(&map, "component:billing");
        assert_eq!(billing.note.as_deref(), Some(note));
        let found = facts(billing);
        let value = |label: &str| found.iter().find(|(name, ..)| name == label).map(|(_, value, _)| value.clone());
        if lang == Lang::En {
            assert_eq!(value("Owns").as_deref(), Some("src/billing/**"));
            assert_eq!(value("Regenerates").as_deref(), Some("src/billing/src/**"));
            assert_eq!(value("Depends on").as_deref(), Some("payments"));
            assert_eq!(value("Suites").as_deref(), Some("unit · bazelisk test //src/billing:test"));
        }
        assert!(billing.blocks.iter().any(|block| matches!(block, MapBlock::Text { text, .. } if text == unchanged)));
        let specs = lines(billing, "Specs");
        let names: Vec<&str> = specs.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(names, ["Partial refunds", "Refunds", "Refund receipts", "Refund reports"]);
        assert_eq!(specs[2].detail.as_deref(), Some(receipts));
        assert!(specs[2].node.is_none(), "an unchanged spec shows no steps");
        assert!(diagram(billing).contains("billing --> payments"));
    }
}

// spec: task-specs-screen/map/changed-boundary [unit]
#[test]
fn a_boundary_the_plan_changes_says_what_it_adds() {
    let (mut files, mut check) = proposal();
    let proposed = BILLING_BOUNDARY.replace("depends_on", "data = [\"specs/payments/**\"]\ndepends_on");
    files.insert(BOUNDARY_PATH.into(), text(&proposed));
    check.before.insert(BOUNDARY_PATH.into(), text(BILLING_BOUNDARY));
    check.kept.get_mut("billing").unwrap().boundary = proposed;
    let map = the_map(&with_map(&planned_with((files, check)), Lang::En, "task_specs:t-1"));
    let billing = node(&map, "component:billing");
    assert!(facts(billing).contains(&("Stored data".into(), "specs/payments/**".into(), Some("added".into()))), "{:?}", facts(billing));
    assert!(billing.blocks.iter().any(|block| matches!(block, MapBlock::Text { text, .. } if text == "boundary changed")));
}

// spec: task-specs-screen/map/boundary-not-kept [unit]
#[test]
fn a_task_proposed_before_components_were_kept_says_so() {
    let (files, mut check) = proposal();
    check.kept.clear();
    for (lang, notice) in [(Lang::En, "This task did not keep this component's boundary"), (Lang::Es, "Esta tarea no guardó la frontera de este componente")] {
        let map = the_map(&with_map(&planned_with((files.clone(), check.clone())), lang, "task_specs:t-1"));
        let billing = node(&map, "component:billing");
        assert!(billing.blocks.iter().any(|block| matches!(block, MapBlock::Notice { text, .. } if text == notice)), "{billing:?}");
        let names: Vec<&str> = lines(billing, "Specs").iter().map(|line| line.text.as_str()).collect();
        assert_eq!(names, ["Partial refunds", "Refunds"]);
    }
}

// spec: task-specs-screen/map/spec-node [unit]
#[test]
fn a_spec_shows_its_explanation_what_it_rests_on_its_diagrams_and_its_scenarios() {
    let map = the_map(&with_map(&planned(), Lang::En, "task_specs:t-1"));
    let partial = node(&map, "spec:billing.partial");
    assert_eq!((partial.title.as_str(), partial.mark.as_ref().unwrap().word.as_str()), ("Partial refunds", "new"));
    assert_eq!(facts(partial)[0].1, "billing.partial");
    assert!(partial.blocks.iter().any(|block| matches!(block, MapBlock::Text { text, .. } if text == "Any amount up to what is left of the order comes back.")));
    let rests = &lines(partial, "Rests on")[0];
    assert_eq!((rests.text.as_str(), rests.detail.as_deref()), ("A refund never exceeds what is left of its order", Some("proposed")));
    assert_eq!(lines(partial, "Explained in")[0].text, "How refunds work");
    assert!(partial.blocks.iter().any(|block| matches!(block, MapBlock::Diagram { code, mark: Some(mark), .. } if code.contains("a --> b") && mark.word == "new")));
    let scenarios = lines(partial, "Scenarios");
    assert_eq!(scenarios.len(), 3);
    assert_eq!(scenarios[0].detail.as_deref(), Some("test · 1 mockup"));
    assert_eq!(scenarios[1].detail.as_deref(), Some("test"));
}

// spec: task-specs-screen/map/scenario-node [unit]
#[test]
fn a_changed_scenario_shows_the_steps_it_removes_and_adds() {
    let (files, mut check) = proposal();
    let mut files = files;
    files.insert(REFUNDS_PATH.into(), text(&REFUNDS_BEFORE.replace(
        "    Then the customer receives 30 EUR\n", "    Then the customer receives 30 EUR and the sheet says \"Refunded\"\n    And nothing is left to refund\n")));
    check.before.insert(REFUNDS_PATH.into(), text(REFUNDS_BEFORE));
    let state = planned_with((files, check));
    for (lang, added, removed) in [(Lang::En, "added", "removed"), (Lang::Es, "añadido", "quitado")] {
        let map = the_map(&with_map(&state, lang, "task_specs:t-1"));
        let full = node(&map, "scenario:billing.refunds/full");
        let MapBlock::Steps { lanes } = full.blocks.iter().find(|block| matches!(block, MapBlock::Steps { .. })).unwrap() else { unreachable!() };
        let then: Vec<(&str, Option<&str>)> = lanes[2].steps.iter().map(|step| (step.text.as_str(), step.mark.as_ref().map(|mark| mark.word.as_str()))).collect();
        assert_eq!(then, [
            ("the customer receives 30 EUR", Some(removed)),
            ("the customer receives 30 EUR and the sheet says \"Refunded\"", Some(added)),
            ("nothing is left to refund", Some(added)),
        ]);
        assert!(lanes[0].steps.iter().chain(&lanes[1].steps).all(|step| step.mark.is_none()));
        let (kind, title, word) = if lang == Lang::En { ("test", "Refunds", "changed") } else { ("test", "Refunds", "cambiado") };
        let found = facts(full);
        assert_eq!((found[0].1.as_str(), found[1].1.as_str(), full.mark.as_ref().unwrap().word.as_str()), (kind, title, word));
    }
}

// spec: task-specs-screen/map/reference-as-prose [unit]
#[test]
fn reference_prose_reads_as_text() {
    let map = the_map(&with_map(&planned(), Lang::En, "task_specs:t-1"));
    let section = node(&map, "reference:billing.how-refunds-work");
    assert_eq!(section.mark.as_ref().unwrap().word, "changed");
    assert!(section.blocks.iter().any(|block| matches!(block, MapBlock::Text { text, .. } if text == "A refund returns the money, all or part of it.")));
    let json = serde_json::to_string(section).unwrap();
    assert!(!json.contains("```") && !json.contains("section:"), "{json}");
    let links: Vec<Option<&str>> = lines(section, "Explains").iter().map(|line| line.node.as_deref()).collect();
    assert_eq!(links, [Some("spec:billing.refunds"), Some("spec:billing.partial")]);
}

// spec: task-specs-screen/map/settings-unreadable [unit]
#[test]
fn a_project_whose_settings_cannot_be_read_says_so_first() {
    let mut state = fixture();
    state.holds.insert("i-1".into(), Hold::Plan);
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.settings = Some(SpecProblem::new("unreadable_file", "alondra.toml", 3, "expected a table"));
    for (lang, fix) in [
        (Lang::En, "Fix this before approving the plan."),
        (Lang::Es, "Corrige esto antes de aprobar el plan."),
    ] {
        let card = render(&state, &LiveSnapshot::default(), Client::Tui, lang, "card:i-1", "");
        assert!(card.sections.iter().flat_map(|section| &section.items).any(|item| matches!(item, Item::Notice(notice) if notice.text.starts_with(fix))), "{card:?}");
    }
}

// spec: task-specs-screen/map/only-for-clients-that-draw-it [unit]
#[test]
fn a_client_that_does_not_announce_the_map_gets_the_screen_it_got_before() {
    let mut view = render(&planned(), &LiveSnapshot::default(), Client::Tui, Lang::En, "task_specs:t-1", "");
    ClientCapabilities::default().adapt_view(&mut view, Lang::En);
    let json = serde_json::to_string(&view).unwrap();
    assert!(!json.contains("spec_map") && !json.contains(r#""type":"spec_map""#) && !json.contains(r#""only""#), "no map");
    let ids: Vec<&str> = view.sections.iter().map(|section| section.id.as_str()).collect();
    assert_eq!(ids, ["level", "documents", "specs", "decisions", "files"], "{ids:?}");
    assert!(view.tabs.is_empty());
}

// spec: task-specs-screen/map/opens-on-the-first-change [unit]
#[test]
fn the_map_opens_on_the_first_thing_that_changes() {
    let (mut files, check) = proposal();
    files.retain(|path, _| path == DECISION_PATH);
    let decision_only = planned_with((files, check.clone()));
    let nothing = planned_with((SpecFiles::new(), check));
    let mut all_valid = delivery();
    let delivered = &mut all_valid.tasks.get_mut(&"t-1".into()).unwrap().validation.delivered[0];
    delivered.specs.iter_mut().flat_map(|spec| &mut spec.scenarios).flat_map(|scenario| &mut scenario.states).for_each(|state| state.1 = "valid".into());
    let mut summed_up = planned();
    super::probata_map_tests::summed_up(&mut summed_up);
    let mut approved = delivery();
    approved.tasks.get_mut(&"t-1".into()).unwrap().validation.delivered.clear();
    for (state, key, selected) in [
        (summed_up, "task_specs:t-1", "summary"),
        (planned(), "task_specs:t-1", "scenario:billing.partial/part"),
        (approved, "task_specs:t-1", "scenario:billing.partial/part"),
        (decision_only, "task_specs:t-1", "decision:refund-what-is-left"),
        (delivery(), "card:i-3", "scenario:billing.partial/at-once"),
        (all_valid, "card:i-3", "scenario:billing.partial/more-than-left"),
        (nothing, "task_specs:t-1", "summary"),
    ] {
        let map = the_map(&with_map(&state, Lang::En, key));
        assert_eq!(map.selected, selected);
        let mut above = node(&map, selected).parent.clone();
        while let Some(id) = above {
            assert!(node(&map, &id).open, "{id} above {selected}");
            above = node(&map, &id).parent.clone();
        }
    }
}

fn shipping() -> Vec<specs::RestComponent> {
    let spec = |id: &str, title: &str, scenarios| KeptSpec { id: format!("shipping.{id}"), path: format!("specs/shipping/{id}.feature"), title: title.into(), scenarios };
    vec![specs::RestComponent { id: "shipping".into(), specs: vec![spec("parcels", "Parcels", 2), spec("returns", "Returns", 1)] }]
}

// spec: task-specs-screen/map/rest-of-the-project [unit]
#[test]
fn the_components_the_task_does_not_touch_are_listed_apart() {
    let (files, mut check) = proposal();
    check.rest = shipping();
    let waiting = planned_with((files, check));
    let mut approved = delivery();
    let task = approved.tasks.get_mut(&"t-1".into()).unwrap();
    task.specs.approved.as_mut().unwrap().rest = shipping();
    let delivered = approved.clone();
    approved.tasks.get_mut(&"t-1".into()).unwrap().validation.delivered.clear();
    let summary = the_map(&with_map(&planned(), Lang::En, "task_specs:t-1")).summary;
    for (state, key) in [(waiting.clone(), "task_specs:t-1"), (approved, "task_specs:t-1"), (delivered, "card:i-3")] {
        for (lang, title, two) in [(Lang::En, "Rest of the project", "2 scenarios"), (Lang::Es, "Resto del proyecto", "2 escenarios")] {
            let map = the_map(&with_map(&state, lang, key));
            let rest = node(&map, "rest");
            assert_eq!((rest.title.as_str(), rest.open), (title, false));
            assert!(!node(&map, "component:shipping").open);
            assert_eq!(node(&map, "spec:shipping.parcels").note.as_deref(), Some(two));
            assert!(map.nodes.iter().all(|node| !node.id.starts_with("scenario:shipping")));
            let after: Vec<&str> = map.nodes.iter().skip_while(|node| node.id != "rest").map(|node| node.id.as_str()).collect();
            assert_eq!(after, ["rest", "component:shipping", "spec:shipping.parcels", "spec:shipping.returns"]);
        }
    }
    assert_eq!(the_map(&with_map(&waiting, Lang::En, "task_specs:t-1")).summary, summary);
}

// spec: task-specs-screen/map/rest-stored-before [unit]
#[test]
fn specs_proposed_before_the_rest_was_kept_have_no_such_group() {
    assert!(the_map(&with_map(&planned(), Lang::En, "task_specs:t-1")).node("rest").is_none());
}

fn symbols(before: Option<&str>, after: Option<&str>) -> String {
    super::super::spec_diff::diff(before, after, Lang::En).map(|diff| diff.lines.iter().map(|line| line.symbol.as_str()).collect()).unwrap_or_default()
}

fn numbered(changed: &[usize]) -> String {
    (0..40).map(|line| if changed.contains(&line) { format!("new {line}\n") } else { format!("line {line}\n") }).collect()
}

// spec: task-specs-screen/map/diff [unit]
#[test]
fn a_changed_spec_holds_the_diff_of_its_file() {
    let before = numbered(&[]);
    assert_eq!(symbols(Some(&before), Some(&numbered(&[10]))), "   −+   ");
    assert_eq!(symbols(Some(&before), Some(&numbered(&[5, 25]))), "   −+   ⋯   −+   ");
    assert_eq!(symbols(Some(&before), Some(&numbered(&[10, 14]))), "   −+   −+   ");
    assert_eq!(symbols(None, Some("a\nb\n")), "++");
    assert_eq!(symbols(Some("a\nb\n"), None), "−−");
    let map = the_map(&with_map(&planned(), Lang::En, "task_specs:t-1"));
    let diff = node(&map, "spec:billing.refunds").diff.as_ref().expect("a diff");
    assert_eq!(diff.label, "Diff");
    assert!(diff.lines.iter().any(|line| line.kind == MapDiffKind::Added && line.text.contains("And nothing is left to refund")), "{diff:?}");
}

// spec: task-specs-screen/map/no-diff-without-change [unit]
#[test]
fn a_spec_that_does_not_change_holds_no_diff() {
    assert_eq!(symbols(Some("a\n"), Some("a\n")), "");
    let (mut files, mut check) = proposal();
    files.insert(REFUNDS_PATH.into(), text(REFUNDS_BEFORE));
    check.before.insert(REFUNDS_PATH.into(), text(REFUNDS_BEFORE));
    let map = the_map(&with_map(&planned_with((files, check)), Lang::En, "task_specs:t-1"));
    assert!(map.node("spec:billing.refunds").is_none_or(|node| node.diff.is_none()));
}

fn with_boundary(before: Option<&str>, proposed: &str) -> SpecMap {
    let (mut files, mut check) = proposal();
    files.insert(BOUNDARY_PATH.to_owned(), text(proposed));
    check.before.insert(BOUNDARY_PATH.to_owned(), before.and_then(text));
    check.kept.get_mut("billing").unwrap().boundary = proposed.into();
    the_map(&with_map(&planned_with((files, check)), Lang::En, "task_specs:t-1"))
}

fn depending_on(names: &str) -> String {
    BILLING_BOUNDARY.replace("depends_on = [\"payments\"]", &format!("depends_on = [{names}]"))
}

// spec: task-specs-screen/map/dependency-marks [unit]
#[test]
fn the_dependency_diagrams_mark_what_the_plan_adds_and_removes() {
    let map = with_boundary(Some(&depending_on("\"ledger\", \"orders\"")), &depending_on("\"ledger\", \"payments\""));
    for id in ["summary", "component:billing"] {
        let code = diagram(node(&map, id));
        for line in ["billing --> ledger", "billing -- \"+\" --> payments", "billing -- \"−\" --> orders", "classDef added ", "classDef removed ", "orders[\"orders\"]"] {
            assert!(code.contains(line), "{id}: {line} in {code}");
        }
        assert_eq!(code.matches("linkStyle").count(), 2, "{code}");
        assert!(!code.contains(":::"), "{code}");
    }
}

// spec: task-specs-screen/map/dependency-marks-edges [unit]
#[test]
fn every_dependency_of_the_plan_is_marked_also_when_none_is_left() {
    let ledger = depending_on("\"ledger\"");
    for (before, proposed, arrow) in [
        (None, ledger.clone(), "billing -- \"+\" --> ledger"),
        (Some(ledger.clone()), depending_on(""), "billing -- \"−\" --> ledger"),
    ] {
        let code = diagram(node(&with_boundary(before.as_deref(), &proposed), "component:billing"));
        assert!(code.contains(arrow), "{arrow} in {code}");
        assert_eq!(code.matches("-->").count(), 1, "{code}");
    }
}
