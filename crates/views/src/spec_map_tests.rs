//! The map of a task's specs, the views suite of the component `task-specs-screen`: what the daemon
//! builds for a client that announces `spec_map`, in both languages.
use super::*;
use alondra_domain_model::specs::{self, DecisionFields, KeptComponent, KeptSpec, SpecDirs, StoredImage};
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
const DECISION_PATH: &str = "docs/decisions/refund-what-is-left.md";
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
        .replace("And the sheet", "And the sheet")
}

pub(super) fn dirs() -> SpecDirs {
    SpecDirs { specs: "specs".into(), decisions: Some("docs/decisions".into()), reference: Some("docs/reference".into()) }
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
    state.holds.insert("i-1".into(), Hold::Plan);
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    task.title = "Partial refunds".into();
    task.specs.draft = Some(SpecDraft { level: SpecLevel::Light, files, check, revision: 7, edited: false });
    state
}

pub(super) fn with_map(state: &DomainState, lang: Lang, key: &str) -> View {
    let mut view = render(state, &LiveSnapshot::default(), Client::Tui, lang, key, "");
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

// spec: task-specs-screen.map/summary
#[test]
fn the_summary_says_what_the_specs_change() {
    let state = planned();
    for (lang, stage, summary, first) in [
        (Lang::En, "Plan waiting for approval · Light", "2 components · 3 specs · 5 scenarios: 4 new, 1 changed · 1 decision · 1 diagram · 1 mockup", "Summary"),
        (Lang::Es, "Plan por aprobar · Ligero", "2 componentes · 3 specs · 5 escenarios: 4 nuevos, 1 cambiado · 1 decisión · 1 diagrama · 1 mockup", "Resumen"),
    ] {
        let map = the_map(&with_map(&state, lang, "task_specs:t-1"));
        assert_eq!((map.stage.as_str(), map.summary.as_str()), (stage, summary), "{lang:?}");
        assert_eq!((map.nodes[0].title.as_str(), map.nodes[0].kind, map.selected.as_str()), (first, MapKind::Summary, "summary"));
    }
}

// spec: task-specs-screen.map/summary-components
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

// spec: task-specs-screen.map/tree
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
    let (mut files, mut check) = proposal();
    for tree in [&mut files, &mut check.before] {
        for (from, to) in [(PARTIAL_PATH, "specs/billing/z-partial.feature"), (REFUNDS_PATH, "specs/billing/a-refunds.feature")] {
            let content = tree.remove(from).unwrap();
            tree.insert(to.into(), content);
        }
    }
    let map = the_map(&with_map(&planned_with((files, check)), Lang::En, "task_specs:t-1"));
    let of_billing: Vec<&str> = map.nodes.iter().filter(|node| node.parent.as_deref() == Some("component:billing")).map(|node| node.id.as_str()).collect();
    assert_eq!(of_billing, ["spec:billing.partial", "spec:billing.refunds"], "inside a component the specs follow the order of their identifiers, not of their files");
    let specs: Vec<(&str, Option<&str>)> = lines(node(&map, "component:billing"), "Specs").iter().map(|line| (line.text.as_str(), line.node.as_deref())).collect();
    assert_eq!(specs, [
        ("Partial refunds", Some("spec:billing.partial")),
        ("Refunds", Some("spec:billing.refunds")),
        ("Refund receipts", None),
        ("Refund reports", None),
    ], "the specs the plan changes come first, in the order of their identifiers, then the ones it does not change");
    let components: Vec<&str> = map.nodes.iter().filter(|node| node.kind == MapKind::Component).map(|node| node.id.as_str()).collect();
    assert_eq!(components, ["component:billing", "component:payments"]);
}

// spec: task-specs-screen.map/marks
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
        suites: vec![], outside: vec![], ignored: 0, sections: vec![],
    });
    state
}

// spec: task-specs-screen.map/starts-open
#[test]
fn what_starts_open_is_decided_by_the_daemon() {
    let map = the_map(&with_map(&planned(), Lang::En, "task_specs:t-1"));
    for open in ["components", "component:billing", "component:payments", "decisions", "reference"] {
        assert!(node(&map, open).open, "{open}");
    }
    assert!(map.nodes.iter().filter(|node| node.kind == MapKind::Spec).all(|node| !node.open));
    let map = the_map(&with_map(&delivery(), Lang::En, "card:i-3"));
    let opened: Vec<&str> = map.nodes.iter().filter(|node| node.kind == MapKind::Spec && node.open).map(|node| node.id.as_str()).collect();
    assert_eq!(opened, ["spec:billing.partial"]);
    for open in ["components", "component:billing", "component:payments", "decisions", "reference"] {
        assert!(node(&map, open).open, "{open} starts open in a delivery too");
    }
    assert!(node(&map, "component:billing").open);
}

// spec: task-specs-screen.map/validated-states
#[test]
fn once_delivered_each_scenario_says_its_state() {
    for (lang, summary) in [
        (Lang::En, "6 scenarios: 4 validated · 1 by judgment · 1 not validated · on the commit 0123456"),
        (Lang::Es, "6 escenarios: 4 validados · 1 por juicio · 1 sin validar · en el commit 0123456"),
    ] {
        let map = the_map(&with_map(&delivery(), lang, "card:i-3"));
        assert_eq!(map.summary, summary);
        let opened_maps: Vec<SpecMap> = ["billing.partial", "billing.refunds"].into_iter().map(|spec| the_map(&with_map(&delivery(), lang, &format!("delivery_spec:i-3:{spec}")))).collect();
        let held = |id: &str| opened_maps.iter().flat_map(|opened| &opened.nodes).find(|node| node.id == id).unwrap_or_else(|| panic!("{id} is not in the opened specs"));
        let failed = held("scenario:billing.partial/at-once");
        assert!(failed.state.as_ref().is_some_and(|state| state.icon == Icon::Warning), "{failed:?}");
        assert!(failed.blocks.iter().any(|block| matches!(block, MapBlock::Result { .. })));
        let partial = node(&map, "spec:billing.partial");
        let (own, refunds) = if lang == Lang::En { ("1 validated · 1 by judgment · 1 not validated", "3 validated") } else { ("1 validado · 1 por juicio · 1 sin validar", "3 validados") };
        assert_eq!(partial.note.as_deref(), Some(own), "a spec counts its own scenarios, not its component's");
        assert_eq!(node(&map, "spec:billing.refunds").note.as_deref(), Some(refunds));
        let first = &lines(held("spec:billing.partial"), if lang == Lang::En { "Scenarios" } else { "Escenarios" })[0];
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
            let found = held(&format!("scenario:{id}"));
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

// spec: task-specs-screen.map/validated-states
#[test]
fn a_component_lists_what_is_not_validated_first() {
    let mut state = delivery();
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    let specs = &mut task.validation.delivered.last_mut().unwrap().specs;
    let at_once = specs[0].scenarios.iter_mut().find(|scenario| scenario.id.ends_with("/at-once")).unwrap();
    at_once.states = vec![("passes".into(), "valid".into())];
    at_once.tests = vec![DeclaringTest { path: "src/billing/at-once.rs".into(), line: 12, name: None, suites: vec!["billing/unit".into()] }];
    let third = specs[1].scenarios.iter_mut().find(|scenario| scenario.id.ends_with("/third")).unwrap();
    third.states = vec![("passes".into(), "failed".into())];
    let map = the_map(&with_map(&state, Lang::En, "card:i-3"));
    let nodes: Vec<&str> = map.nodes.iter().filter(|node| node.kind == MapKind::Spec).map(|node| node.id.as_str()).collect();
    assert_eq!(nodes, ["spec:billing.refunds", "spec:billing.partial"], "the spec with the scenario not validated comes first although it sorts last by identifier");
    let listed: Vec<Option<&str>> = lines(node(&map, "component:billing"), "Specs").iter().map(|line| line.node.as_deref()).collect();
    assert_eq!(&listed[..2], [Some("spec:billing.refunds"), Some("spec:billing.partial")], "and so does the component's line for it");
}

// spec: task-specs-screen.map/component-node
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
        let (new, changed, same, reports) = if lang == Lang::En { ("new", "changed", "unchanged", "2 scenarios") } else { ("nueva", "cambiada", "sin cambios", "2 escenarios") };
        let marks: Vec<Option<&str>> = specs.iter().map(|line| line.mark.as_ref().map(|mark| mark.word.as_str())).collect();
        assert_eq!(marks, [Some(new), Some(changed), Some(same), Some(same)], "each spec line carries its mark");
        assert_eq!((specs[3].detail.as_deref(), specs[3].node.as_deref()), (Some(reports), None), "an unchanged spec says its scenarios and shows no steps");
        assert!(diagram(billing).contains("billing --> payments"));
        assert_eq!(diagram(billing).matches("-->").count(), 1, "one arrow from billing to what it depends on");
    }
}

// spec: task-specs-screen.map/changed-boundary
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
    assert!(facts(billing).iter().filter(|(label, ..)| label != "Stored data").all(|(.., mark)| mark.is_none()), "only what the plan adds is marked: {:?}", facts(billing));
    assert!(billing.blocks.iter().any(|block| matches!(block, MapBlock::Text { text, .. } if text == "boundary changed")));
    let (mut files, mut check) = proposal();
    let proposed = BILLING_BOUNDARY.replace("depends_on", "data = [\"specs/payments/**\"]\ndepends_on");
    files.insert(BOUNDARY_PATH.into(), text(&proposed));
    check.before.insert(BOUNDARY_PATH.into(), text(BILLING_BOUNDARY));
    check.kept.get_mut("billing").unwrap().boundary = proposed;
    let spanish = the_map(&with_map(&planned_with((files, check)), Lang::Es, "task_specs:t-1"));
    assert!(node(&spanish, "component:billing").blocks.iter().any(|block| matches!(block, MapBlock::Text { text, .. } if text == "frontera cambiada")));
}

// spec: task-specs-screen.map/boundary-not-kept
#[test]
fn a_task_proposed_before_components_were_kept_says_so() {
    let (files, mut check) = proposal();
    check.kept.clear();
    for (lang, notice) in [(Lang::En, "This task did not keep this component's boundary"), (Lang::Es, "Esta tarea no guardó la frontera de este componente")] {
        let map = the_map(&with_map(&planned_with((files.clone(), check.clone())), lang, "task_specs:t-1"));
        let billing = node(&map, "component:billing");
        assert!(billing.blocks.iter().any(|block| matches!(block, MapBlock::Notice { text, .. } if text == notice)), "{billing:?}");
        let names: Vec<&str> = lines(billing, if lang == Lang::En { "Specs" } else { "Specs" }).iter().map(|line| line.text.as_str()).collect();
        assert_eq!(names, ["Partial refunds", "Refunds"]);
    }
}

// spec: task-specs-screen.map/spec-node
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
    assert_eq!(scenarios.iter().map(|line| line.text.as_str()).collect::<Vec<_>>(), ["Part of an order", "More than what is left", "Two refunds at the same time"]);
    assert!(scenarios.iter().all(|line| line.mark.as_ref().is_some_and(|mark| mark.word == "new")), "{scenarios:?}");
}

// spec: task-specs-screen.map/scenario-node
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
        let labels: Vec<&str> = lanes.iter().map(|lane| lane.label.as_str()).collect();
        assert_eq!(labels, if lang == Lang::En { ["Given", "When", "Then"] } else { ["Partiendo de", "Cuando", "Entonces"] });
        let unchanged: Vec<(&str, Option<&str>)> = lanes[0].steps.iter().chain(&lanes[1].steps).map(|step| (step.text.as_str(), step.mark.as_ref().map(|mark| mark.word.as_str()))).collect();
        assert_eq!(unchanged, [("a paid order of 30 EUR", None), ("the order is refunded", None)], "the steps it does not change are there, unmarked");
        let (kind, title, word) = if lang == Lang::En { ("test", "Refunds", "changed") } else { ("test", "Refunds", "cambiado") };
        let found = facts(full);
        assert_eq!((found[0].1.as_str(), found[1].1.as_str(), full.mark.as_ref().unwrap().word.as_str()), (kind, title, word));
    }
}

// spec: task-specs-screen.map/reference-as-prose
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

// spec: task-specs-screen.map/settings-unreadable
#[test]
fn a_project_whose_settings_cannot_be_read_says_so_first() {
    let mut state = fixture();
    state.holds.insert("i-1".into(), Hold::Plan);
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.settings = Some(SpecProblem::new("unreadable_file", "alondra.toml", 3, "expected a table"));
    for (lang, fix, stage) in [
        (Lang::En, "Fix this before approving the plan.", "Plan waiting for approval · cannot be approved yet"),
        (Lang::Es, "Corrige esto antes de aprobar el plan.", "Plan por aprobar · aún no se puede aprobar"),
    ] {
        let map = the_map(&with_map(&state, lang, "card:i-1"));
        assert_eq!(map.stage, stage);
        let MapBlock::Notice { text, .. } = &node(&map, "summary").blocks[0] else { panic!("{map:?}") };
        let cannot = if lang == Lang::En { "The project's alondra.toml cannot be read: alondra.toml:3: expected a table" } else { "No se puede leer el alondra.toml del proyecto: alondra.toml:3: expected a table" };
        assert!(text.starts_with(fix) && text.contains(cannot), "the problem is said with where it is and what it says: {text}");
    }
}

// spec: task-specs-screen.map/only-for-clients-that-draw-it
#[test]
fn a_client_that_does_not_announce_the_map_gets_the_screen_it_got_before() {
    let mut view = render(&planned(), &LiveSnapshot::default(), Client::Tui, Lang::En, "task_specs:t-1", "");
    ClientCapabilities::default().adapt_view(&mut view, Lang::En);
    let json = serde_json::to_string(&view).unwrap();
    assert!(!json.contains("spec_map") && !json.contains(r#""type":"spec_map""#) && !json.contains(r#""only""#), "no map");
    let ids: Vec<&str> = view.sections.iter().map(|section| section.id.as_str()).collect();
    assert_eq!(ids, ["level", "documents", "specs", "decisions", "files"], "{ids:?}");
    let items = |id: &str| view.sections.iter().find(|section| section.id == id).map(|section| section.items.clone()).unwrap_or_default();
    let specs: Vec<String> = items("specs").iter().filter_map(|item| match item { Item::SpecSheet(sheet) => Some(sheet.spec.clone()), _ => None }).collect();
    assert_eq!(specs, ["billing.partial", "billing.refunds", "payments.balances"], "the spec sheets it held before");
    let decisions: Vec<String> = items("decisions").iter().filter_map(|item| match item { Item::DecisionSheet(sheet) => Some(sheet.decision.clone()), _ => None }).collect();
    assert_eq!(decisions, ["refund-what-is-left"], "the decision sheets it held before");
    assert!(view.tabs.is_empty());
}

fn scenario_of(spec: &str, n: usize) -> DeliveredScenario {
    DeliveredScenario {
        id: format!("{spec}/s{n}"), title: format!("Scenario {n}"), steps: vec![], states: vec![("passes".into(), "valid".into())],
        tests: vec![DeclaringTest { path: format!("src/billing/{spec}.rs"), line: 12 + n, name: None, suites: vec!["billing/unit".into()] }],
        judged: None, verdicts: vec![],
    }
}

fn many_specs() -> DomainState {
    let mut state = delivery();
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    let specs = (0..4).map(|k| {
        let id = format!("billing.part{k}");
        let source = format!("@spec:{id}\nFeature: Part {k}\n") + &(0..160).map(|n| format!("\n  @id:s{n}\n  Scenario: Scenario {n}\n    Given a paid order of 30 EUR\n    When the order is refunded\n    Then the customer receives 30 EUR\n")).collect::<String>();
        DeliveredSpec {
            id: id.clone(), path: format!("specs/billing/part{k}.feature"), title: format!("Part {k}"), scenarios: (0..160).map(|n| scenario_of(&id, n)).collect(),
            source: Some(source.clone()), base: Some(source), parts: BTreeMap::new(), base_parts: BTreeMap::new(), decisions: BTreeMap::new(),
        }
    }).collect();
    task.validation.delivered.last_mut().unwrap().specs = specs;
    state
}

// spec: task-specs-screen.map/delivered-specs-on-demand
#[test]
fn the_map_of_a_delivery_holds_one_node_per_spec_and_no_scenario() {
    let state = many_specs();
    for lang in [Lang::En, Lang::Es] {
        let view = with_map(&state, lang, "card:i-3");
        let map = the_map(&view);
        let specs: Vec<&MapNode> = map.nodes.iter().filter(|node| node.kind == MapKind::Spec).collect();
        assert_eq!(specs.len(), 4);
        for (k, spec) in specs.iter().enumerate() {
            assert_eq!(spec.detail, Some(Link::View { key: format!("delivery_spec:i-3:billing.part{k}") }));
            assert!(spec.state.as_ref().is_some_and(|state| state.icon == Icon::Check), "{spec:?}");
            assert_eq!(spec.title, format!("Part {k}"));
            assert_eq!(spec.note.as_deref(), Some(if lang == Lang::En { "160 validated" } else { "160 validados" }));
            assert!(spec.mark.is_some());
            assert!(spec.blocks.iter().all(|block| !matches!(block, MapBlock::Lines { label: Some(label), .. } if label == "Scenarios" || label == "Escenarios")), "no line lists the scenarios");
        }
        assert!(map.nodes.iter().all(|node| node.kind != MapKind::Scenario), "no scenario node");
        assert!(map.nodes.iter().filter(|node| node.kind != MapKind::Spec).all(|node| node.detail.is_none()));
        let weight = serde_json::to_vec(&view).unwrap().len();
        assert!(weight < 64 * 1024, "the card weighs {weight} bytes");
    }
}

// spec: task-specs-screen.map/delivered-spec-opens
#[test]
fn opening_a_spec_of_a_delivery_brings_its_scenarios() {
    let state = many_specs();
    for lang in [Lang::En, Lang::Es] {
        let view = with_map(&state, lang, "delivery_spec:i-3:billing.part2");
        let map = the_map(&view);
        assert_eq!(map.selected, "spec:billing.part2");
        assert_eq!(map.nodes[0].id, "spec:billing.part2");
        assert_eq!(map.nodes.len(), 161);
        let listed: Vec<&str> = lines(&map.nodes[0], if lang == Lang::En { "Scenarios" } else { "Escenarios" }).iter().map(|line| line.node.as_deref().unwrap()).collect();
        let held: Vec<&str> = map.nodes[1..].iter().map(|node| node.id.as_str()).collect();
        assert_eq!(listed, held, "a node for each line, in the same order");
        let in_the_order_of_the_spec: Vec<String> = (0..160).map(|n| format!("scenario:billing.part2/s{n}")).collect();
        assert_eq!(held, in_the_order_of_the_spec, "the nodes come in the order the spec lists its scenarios");
        for node in &map.nodes[1..] {
            assert_eq!((node.kind, node.parent.as_deref()), (MapKind::Scenario, Some("spec:billing.part2")));
        }
        assert!(map.nodes.iter().all(|node| node.detail.is_none()));
        assert!(!view.sections.iter().flat_map(|section| &section.items).any(|item| matches!(item, Item::SpecSheet(_))), "a client that draws the map gets no sheet");
    }
    let mut mixed = many_specs();
    let spec = &mut mixed.tasks.get_mut(&"t-1".into()).unwrap().validation.delivered.last_mut().unwrap().specs[2];
    spec.scenarios[3].states = vec![("passes".into(), "failed".into())];
    let judged = &mut spec.scenarios[7];
    judged.states = vec![("judged".into(), "valid".into())];
    judged.tests.clear();
    judged.judged = Some("judged".into());
    judged.verdicts = vec![DeliveredVerdict { kind: ValidationKind::Judged, verdict: ValidationVerdict::Met, reasoning: Some("It is refused.".into()), nearest_wrong: None, evidence: vec![], captures: vec![] }];
    for lang in [Lang::En, Lang::Es] {
        let mut sheet = render(&mixed, &LiveSnapshot::default(), Client::Tui, lang, "delivery_spec:i-3:billing.part2", "");
        ClientCapabilities::parse("").unwrap().adapt_view(&mut sheet, lang);
        let card: BTreeMap<String, SheetResult> = sheet.sections.iter().flat_map(|section| &section.items)
            .filter_map(|item| match item { Item::SpecSheet(sheet) => Some(sheet), _ => None })
            .flat_map(|sheet| sheet.all_scenarios()).map(|scenario| (scenario.id.clone(), scenario.result.clone().expect("a result"))).collect();
        assert_eq!(card.len(), 160);
        assert!(card.values().any(|result| result.state.icon == Icon::Warning) && card.values().any(|result| !result.verdicts.is_empty()), "the fixture holds a failed scenario and a judged one");
        let map = the_map(&with_map(&mixed, lang, "delivery_spec:i-3:billing.part2"));
        assert_eq!(map.nodes.len(), 161);
        for node in &map.nodes[1..] {
            let id = node.id.strip_prefix("scenario:").expect("a scenario node");
            let wanted = &card[id];
            let result = node.blocks.iter().find_map(|block| match block { MapBlock::Result { result } => Some(result), _ => None });
            assert_eq!(result, Some(wanted), "{id}: the node holds the state, checks, tests and judgments the card holds");
            assert_eq!(node.state.as_ref(), Some(&wanted.state), "{id}");
        }
    }
    let mut sheet = render(&state, &LiveSnapshot::default(), Client::Tui, Lang::En, "delivery_spec:i-3:billing.part2", "");
    ClientCapabilities::parse("").unwrap().adapt_view(&mut sheet, Lang::En);
    let items: Vec<&Item> = sheet.sections.iter().flat_map(|section| &section.items).collect();
    assert!(items.iter().any(|item| matches!(item, Item::SpecSheet(_))), "a client that does not draw the map gets the sheet");
    assert!(!items.iter().any(|item| matches!(item, Item::SpecMap(_))), "and no map");
}
