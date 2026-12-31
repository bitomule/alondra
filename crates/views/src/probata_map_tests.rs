//! The map of a project Probata reads, as the daemon builds it from the reading kept with the task,
//! for a client that announces `probata_map`, in both languages.
use super::spec_map_tests::{delivery, dirs, node, planned, planned_with, the_map};
use super::*;
use alondra_domain_model::specs::{self, SpecDirs, StoredImage};
use alondra_domain_model::{
    AmendmentState, Author, CardSpec, ProbataAsset, ProbataFile, ProbataMap, ProposedDecision, RequestedChange, SpecAmendment, SpecCheck, SpecContent, SpecFiles, SpecLevel, SystemCard, TaskState, Hold,
};
use alondra_domain_model::{spec_card::SpecCard, spec_summary::SpecSummary};
use serde_json::{Value, json};

pub(super) const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const PARTIAL: &str = "billing/partial-refunds";
const AT_ONCE: &str = "billing/partial-refunds/at-once";
const DECISION: &str = "billing/never-exceeds";
const PARTIAL_FILE: &str = "specs/billing/partial-refunds.feature";
const REMOVED_FILE: &str = "specs/billing/vouchers.feature";
const REMOVED_TEXT: &str = "Feature: Vouchers\n  one\n  two\n  three\n  four\n  five\n  six\n  seven\n  Paid with a voucher.\n";

fn rule(reference: &str, title: &str, change: &str) -> Value {
    let (parent, id) = reference.rsplit_once('/').unwrap();
    let parent = (parent != "billing").then_some(parent);
    json!({ "view": "rule", "ref": reference, "id": id, "component": "billing", "title": title, "parent": parent, "rests_on": [], "background": [], "given": [], "examples": null, "properties": {}, "change": change })
}

pub(super) fn scenario(reference: &str, title: &str, change: &str, when: &str, then: &str) -> Value {
    let mut found = rule(reference, title, change);
    found["given"] = json!([{ "text": "a paid order of 30 EUR" }]);
    found["properties"] = json!({ "when": when, "then": then });
    found
}

fn rules() -> Vec<Value> {
    let mut full = scenario("billing/refunds/full", "Refund in full", "changed", "the order is refunded", "the customer receives 30 EUR and a receipt");
    full["was"] = json!({ "properties": { "when": "the order is refunded", "then": "the customer receives 30 EUR", "given": "a paid order of 30 EUR" } });
    let partial = rule(PARTIAL, "Partial refunds", "new");
    let mut part = scenario("billing/partial-refunds/part", "Part of an order", "new", "10 EUR are refunded", "the customer receives 10 EUR");
    part["background"] = json!([{ "text": "the shop is open" }]);
    part["given"] = json!([{ "text": "a paid order of 30 EUR", "table": [["item", "price"], ["Lamp", "30"]] }, { "text": "nothing was refunded yet" }]);
    part["properties"] = json!({ "when": "10 EUR are refunded", "then": ["the customer receives 10 EUR", "20 EUR are left"], "verify": ["unit", "look"],
        "assets": ["specs/billing/refund-flow.mmd", "specs/billing/refund-sheet.png"] });
    part["examples"] = json!({ "columns": ["paid", "refunded"], "rows": [["30", "10"], ["20", "20"], ["5", "1"]] });
    // Probata hands a feature's decision to its scenarios, not to the spec itself.
    part["rests_on"] = json!([DECISION]);
    let mut at_once = scenario(AT_ONCE, "Two refunds at the same time", "new", "two refunds arrive together", "only one is paid");
    at_once["rests_on"] = json!([DECISION]);
    vec![
        rule("billing/refunds", "Refunds", "unchanged"),
        full,
        scenario("billing/refunds/in-part", "Refund in part", "removed", "10 EUR are asked back", "the refund is refused"),
        rule("billing/receipts", "Receipts", "unchanged"),
        scenario("billing/receipts/email", "Receipt by email", "unchanged", "the order is paid", "a receipt is sent"),
        partial,
        part,
        at_once,
    ]
}

fn decision() -> Value {
    json!({ "view": "decision", "ref": DECISION, "component": "billing", "id": "never-exceeds", "status": "accepted", "title": "A refund never exceeds what is left",
        "body": "An order **never** pays back more than it took.", "rested_on_by": [PARTIAL], "change": "new" })
}

fn views(rules: Vec<Value>) -> Value {
    json!({
        "schema": "probata.views/0",
        "components": [{ "id": "billing", "depends": ["ledger"], "change": "changed" }],
        "views": rules.into_iter().chain([decision()]).collect::<Vec<_>>(),
        "against": { "counts": { "rules": { "new": 3, "changed": 1, "moved": 0, "renamed": 0, "removed": 1, "unchanged": 3 }, "decisions": { "new": 1, "changed": 0, "removed": 0 } } },
    })
}

fn image() -> StoredImage {
    StoredImage { file: "files/images/abc.png".into(), fingerprint: "sha256:abc".into(), bytes: 10, width: 1170, height: 2532 }
}

pub(super) fn file(path: &str, before: Option<&str>, text: Option<&str>) -> ProbataFile {
    ProbataFile { path: path.into(), before: before.map(str::to_owned), text: text.map(str::to_owned) }
}

/// A reading that holds only `views`.
pub(super) fn map_of_views(views: Value) -> ProbataMap {
    ProbataMap { views, ..ProbataMap::default() }
}

fn map_of(rules: Vec<Value>) -> ProbataMap {
    ProbataMap {
        views: views(rules),
        graph: vec![],
        events: vec![],
        links: vec![],
        impact: None,
        assets: vec![
            ProbataAsset { path: "specs/billing/refund-flow.mmd".into(), content: SpecContent::Text("flowchart LR\n  a --> b".into()) },
            ProbataAsset { path: "specs/billing/refund-sheet.png".into(), content: SpecContent::Mockup(image()) },
        ],
        files: vec![
            file(PARTIAL_FILE, None, Some("Feature: Partial refunds\n")),
            file("specs/billing/receipts.feature", Some("Feature: Receipts\n  Old words.\n  one\n  two\n  three\n  far\n"), Some("Feature: Receipts\n  New words.\n  one\n  two\n  three\n  far\n")),
            file("specs/probata.toml", Some("speed = \"old\"\n"), Some("speed = \"new\"\n")),
        ],
        commit: None,
        rest: vec![],
    }
}

pub(super) fn map() -> ProbataMap {
    map_of(rules())
}

pub(super) fn probata_dirs() -> SpecDirs {
    SpecDirs { probata: true, ..dirs() }
}

pub(super) fn proposal(map: Option<ProbataMap>) -> (SpecFiles, SpecCheck) {
    let methods = |last: &str| Some(SpecContent::Text(format!("[method.unit]\nfar = 1\nshard = 1\nkeep = 2\nkeep = 3\nspeed = \"{last}\"\n")));
    let files: SpecFiles = [(PARTIAL_FILE.to_owned(), Some(SpecContent::Text("Feature: Partial refunds\n".into()))), (REMOVED_FILE.to_owned(), None), ("specs/probata.toml".to_owned(), methods("new"))].into();
    let before: SpecFiles = [(PARTIAL_FILE.to_owned(), None), (REMOVED_FILE.to_owned(), Some(SpecContent::Text(REMOVED_TEXT.into()))), ("specs/probata.toml".to_owned(), methods("old"))].into();
    (files, SpecCheck { mode: specs::SpecMode::Committed, before, dirs: probata_dirs(), probata: map.map(Into::into), ..SpecCheck::default() })
}

/// Task t-1, whose plan i-1 waits with the Probata reading of its proposal.
pub(super) fn waiting() -> DomainState {
    planned_with(proposal(Some(map())))
}

pub(super) fn approved_with(map: Option<ProbataMap>) -> DomainState {
    let mut state = waiting();
    state.holds.clear();
    let (files, check) = proposal(map);
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    task.specs.draft = None;
    task.specs.approve(&"i-1".into(), 8, SpecLevel::Light, &files, &check);
    state
}

/// A final delivery i-3 of t-1 with `delivered` as what Probata read at its commit.
pub(super) fn delivered_with(delivered: Option<ProbataMap>) -> DomainState {
    let mut state = delivery();
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    let approved = task.specs.approved.as_mut().unwrap();
    approved.dirs = probata_dirs();
    approved.probata = Some(map().into());
    task.validation.delivered[0].probata = delivered.map(Into::into);
    state
}

fn read_at_the_commit(reference: &str, state: &str) -> Value {
    json!({ "ref": reference, "change": "new", "state": state, "why": ["the code changed since it was checked"],
        "tests": ["tests/refund_test.rs"], "implementation_files": ["src/billing/refund.rs"] })
}

fn delivered_state(state: &str) -> DomainState {
    let mut map = map();
    map.commit = Some(HEAD.into());
    map.graph = vec![read_at_the_commit(PARTIAL, state), read_at_the_commit(AT_ONCE, state), read_at_the_commit("billing/refunds/in-part", "passed")];
    delivered_with(Some(map))
}

pub(super) fn view(state: &DomainState, lang: Lang, key: &str, capabilities: &str) -> View {
    let mut view = render(state, &LiveSnapshot::default(), Client::Tui, lang, &super::spec_map_tests::specs_of(state, key), "");
    ClientCapabilities::parse(capabilities).unwrap().adapt_view(&mut view, lang);
    view
}

pub(super) fn drawn(state: &DomainState, lang: Lang, key: &str) -> SpecMap {
    the_map(&view(state, lang, key, "probata_map"))
}

fn mark(map: &SpecMap, id: &str) -> (String, String) {
    node(map, id).mark.as_ref().map(|mark| (mark.symbol.clone(), mark.word.clone())).unwrap()
}

pub(super) fn facts(node: &MapNode) -> Vec<(&str, &str)> {
    node.blocks.iter().filter_map(|block| match block { MapBlock::Facts { items } => Some(items), _ => None }).flatten()
        .map(|fact| (fact.label.as_str(), fact.value.as_str())).collect()
}

fn lines<'a>(node: &'a MapNode, label: &str) -> Vec<(&'a str, Option<&'a str>)> {
    node.blocks.iter().find_map(|block| match block {
        MapBlock::Lines { label: Some(found), lines } if found == label => Some(lines.iter().map(|line| (line.text.as_str(), line.node.as_deref())).collect()),
        _ => None,
    }).unwrap_or_else(|| panic!("no lines {label} in {node:?}"))
}

fn lanes(node: &MapNode) -> &[MapLane] {
    node.blocks.iter().find_map(|block| match block { MapBlock::Steps { lanes } => Some(&lanes[..]), _ => None }).unwrap_or_else(|| panic!("no steps in {node:?}"))
}

fn said(steps: &[MapStep]) -> Vec<&str> {
    steps.iter().map(|step| step.text.as_str()).collect()
}

fn no_map(view: &View) {
    assert!(view.tabs.is_empty(), "{:?}", view.tabs);
    assert!(view.sections.iter().flat_map(|section| &section.items).all(|item| !matches!(item, Item::SpecMap(_))), "{view:?}");
}

fn holds_the_file_as_text(view: &View) {
    let specs = view.sections.iter().find(|section| section.id == "specs").unwrap_or_else(|| panic!("no section of specs: {view:?}"));
    let removed: Vec<String> = specs.items.iter().map(|item| serde_json::to_string(item).unwrap()).filter(|item| item.contains(REMOVED_FILE)).collect();
    let whole = serde_json::to_string(REMOVED_TEXT.trim_end()).unwrap();
    assert!(matches!(&removed[..], [item] if item.contains("removed") && item.contains(whole.trim_matches('"'))), "the removed file is whole: {removed:?}");
    let specs = serde_json::to_string(specs).unwrap();
    assert!(specs.contains("Feature: Partial refunds"), "the new file is whole: {specs}");
    assert!(specs.contains("-speed = \\\"old\\\"\\n+speed = \\\"new\\\""), "the changed one by its lines: {specs}");
    assert!(!specs.contains("far = 1"), "lines far from a change are left out: {specs}");
}

/// The specs of the plan of t-1 with the summary their author wrote.
pub(super) fn summed_up(state: &mut DomainState) -> String {
    let summary: alondra_domain_model::spec_summary::SpecSummary = serde_json::from_value(serde_json::json!({
        "headline": "Refunds give back what is left", "why": "Orders come back in parts", "language": "en",
        "blocks": [{ "kind": "before_after", "rows": [{ "case": "Two parts", "before": "Refused", "after": "Paid" }] }, { "kind": "mermaid", "mermaid": "flowchart LR\n  order --> refund" }],
    })).unwrap();
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.draft.as_mut().unwrap().summary = Some(summary.clone());
    summary.explained(Lang::En)
}

// spec: task-specs-screen/map/summary-first
#[test]
fn the_specs_of_a_plan_show_the_authors_summary_at_the_top() {
    for (state, capabilities) in [(waiting(), "probata_map"), (planned(), "spec_map")] {
        let before = node(&the_map(&view(&state, Lang::En, "card:i-1", capabilities)), "summary").clone();
        let mut state = state;
        let written = summed_up(&mut state);
        let summary = node(&the_map(&view(&state, Lang::En, "card:i-1", capabilities)), "summary").clone();
        assert!(matches!(&summary.blocks[0], MapBlock::Text { text, .. } if *text == written), "{capabilities}: {summary:?}");
        assert_eq!(serde_json::to_string(&summary.blocks[1..]).unwrap(), serde_json::to_string(&before.blocks).unwrap(), "{capabilities}: the rest is as before");
        let card = render(&state, &LiveSnapshot::default(), Client::Tui, Lang::En, "card:i-1", "");
        let opening = card.sections.iter().find(|section| section.id == "summary").unwrap();
        assert!(matches!(&opening.items[..], [Item::Markdown(markdown)] if markdown.text.starts_with("**Refunds give back what is left**") && written.ends_with(&markdown.text)), "{opening:?}");
    }
}

// spec: task-specs-screen/probata-map/tree
#[test]
fn a_probata_map_follows_the_tree_probata_gives() {
    let mut read = map();
    read.rest = vec![alondra_domain_model::specs::RestComponent { id: "ledger".into(), specs: vec![] }];
    let mut state = planned_with(proposal(Some(read)));
    summed_up(&mut state);
    let map = drawn(&state, Lang::En, "card:i-1");
    let tree: Vec<(&str, Option<&str>)> = map.nodes.iter().map(|node| (node.title.as_str(), node.parent.as_deref())).collect();
    assert_eq!(tree, [
        ("Summary", None),
        ("Components", None),
        ("billing", Some("components")),
        ("Refunds", Some("component:billing")),
        ("Refund in full", Some("spec:billing/refunds")),
        ("Refund in part", Some("spec:billing/refunds")),
        ("Receipts", Some("component:billing")),
        ("Receipt by email", Some("spec:billing/receipts")),
        ("Partial refunds", Some("component:billing")),
        ("Part of an order", Some("spec:billing/partial-refunds")),
        ("Two refunds at the same time", Some("spec:billing/partial-refunds")),
        ("Decisions", None),
        ("A refund never exceeds what is left", Some("decisions")),
        ("Files", None),
        (PARTIAL_FILE, Some("files")),
        ("specs/billing/receipts.feature", Some("files")),
        ("specs/probata.toml", Some("files")),
        ("Rest of the project", None),
        ("ledger", Some("rest")),
    ]);
    assert_eq!(map.selected, "summary");
    for (id, open) in [("components", true), ("component:billing", true), ("decisions", true), ("spec:billing/refunds", false), ("spec:billing/partial-refunds", false), ("files", false), ("rest", false)] {
        assert_eq!(node(&map, id).open, open, "{id}");
    }
}

// spec: task-specs-screen/probata-map/summary
#[test]
fn a_probata_summary_says_the_stage_and_probata_counts() {
    for (lang, stage, summary) in [
        (Lang::En, "Plan waiting for approval", "Specs and scenarios: 3 new, 1 changed, 1 removed · Decisions: 1 new"),
        (Lang::Es, "Plan por aprobar", "Specs y escenarios: 3 nuevos, 1 cambiado, 1 eliminado · Decisiones: 1 nueva"),
    ] {
        let map = drawn(&waiting(), lang, "card:i-1");
        assert_eq!((map.stage.as_str(), map.summary.as_str()), (stage, summary), "{lang:?}");
    }
}

// spec: task-specs-screen/probata-map/marks
#[test]
fn a_probata_change_is_a_mark_and_a_word() {
    for (change, symbol, english, spanish) in [
        ("new", "+", "new", "nuevo"), ("changed", "~", "changed", "cambiado"), ("moved", "~", "moved", "movido"),
        ("renamed", "~", "renamed", "renombrado"), ("removed", "−", "removed", "eliminado"), ("unchanged", "·", "unchanged", "sin cambios"),
    ] {
        let mut rules = rules();
        rules[7]["change"] = change.into();
        let state = planned_with(proposal(Some(map_of(rules))));
        for (lang, word) in [(Lang::En, english), (Lang::Es, spanish)] {
            assert_eq!(mark(&drawn(&state, lang, "card:i-1"), &format!("scenario:{AT_ONCE}")), (symbol.to_owned(), word.to_owned()));
        }
    }
}

/// The mark of `id`, which the line leading to it in `line_in` says too.
fn worded(map: &SpecMap, id: &str, line_in: &str) -> (String, String) {
    let found = mark(map, id);
    let lines = node(map, line_in).blocks.iter().filter_map(|block| match block { MapBlock::Lines { lines, .. } => Some(lines), _ => None }).flatten();
    let line = lines.into_iter().find(|line| line.node.as_deref() == Some(id)).unwrap().mark.as_ref().unwrap();
    assert_eq!((line.symbol.clone(), line.word.clone()), found, "{id} in {line_in}");
    found
}

// spec: task-specs-screen/probata-map/spec-says-what-is-under-it
#[test]
fn a_probata_spec_says_what_changes_in_its_scenarios() {
    for (own, under, symbol, english, spanish) in [
        ("unchanged", ["changed", "removed"], "~", "1 changed, 1 removed", "1 cambiado, 1 eliminado"),
        ("unchanged", ["new", "new"], "~", "2 new", "2 nuevos"),
        ("unchanged", ["unchanged", "unchanged"], "·", "unchanged", "sin cambios"),
        ("changed", ["unchanged", "unchanged"], "~", "changed", "cambiada"),
        ("changed", ["new", "unchanged"], "~", "changed; inside: 1 new", "cambiada; dentro: 1 nuevo"),
        ("renamed", ["moved", "unchanged"], "~", "renamed; inside: 1 moved", "renombrada; dentro: 1 movido"),
        ("new", ["new", "new"], "+", "new", "nueva"),
        ("removed", ["removed", "removed"], "−", "removed", "eliminada"),
    ] {
        let mut rules = rules();
        rules[5]["change"] = own.into();
        rules[6]["change"] = under[0].into();
        rules[7]["change"] = under[1].into();
        let state = planned_with(proposal(Some(map_of(rules))));
        for (lang, word) in [(Lang::En, english), (Lang::Es, spanish)] {
            let map = drawn(&state, lang, "card:i-1");
            assert_eq!(worded(&map, "spec:billing/partial-refunds", "component:billing"), (symbol.to_owned(), word.to_owned()), "{own} {under:?}");
        }
    }
}

// spec: task-specs-screen/probata-map/component-says-what-is-under-it
#[test]
fn a_probata_component_says_what_changes_in_its_specs_and_scenarios() {
    let nothing = ["unchanged"; 8];
    for (own, under, symbol, english, spanish) in [
        ("unchanged", ["unchanged", "changed", "removed", "unchanged", "unchanged", "new", "new", "new"], "~",
            "3 new, 1 changed, 1 removed", "3 nuevos, 1 cambiado, 1 eliminado"),
        ("unchanged", nothing, "·", "unchanged", "sin cambios"),
        ("changed", nothing, "~", "changed", "cambiado"),
        ("changed", ["unchanged", "unchanged", "removed", "unchanged", "unchanged", "new", "new", "new"], "~",
            "changed; inside: 3 new, 1 removed", "cambiado; dentro: 3 nuevos, 1 eliminado"),
        ("new", ["unchanged", "unchanged", "unchanged", "unchanged", "unchanged", "new", "new", "unchanged"], "+",
            "new; inside: 2 new", "nuevo; dentro: 2 nuevos"),
    ] {
        let mut rules = rules();
        for (rule, change) in rules.iter_mut().zip(under) {
            rule["change"] = change.into();
        }
        let mut map = map_of(rules);
        map.views["components"][0]["change"] = own.into();
        let state = planned_with(proposal(Some(map)));
        for (lang, word) in [(Lang::En, english), (Lang::Es, spanish)] {
            let map = drawn(&state, lang, "card:i-1");
            assert_eq!(worded(&map, "component:billing", "summary"), (symbol.to_owned(), word.to_owned()), "{own} {under:?}");
        }
    }
}

/// The plan that also adds to "shipping" the spec "Parcels" with one scenario.
fn with_shipping() -> ProbataMap {
    let mut map = map();
    map.views["components"][0]["change"] = "unchanged".into();
    for (reference, title, parent) in [("shipping/parcels", "Parcels", None), ("shipping/parcels/one", "One parcel", Some("shipping/parcels"))] {
        let mut added = rule("billing/added", title, "new");
        (added["ref"], added["component"], added["parent"]) = (reference.into(), "shipping".into(), json!(parent));
        map.views["views"].as_array_mut().unwrap().push(added);
    }
    map.views["components"].as_array_mut().unwrap().push(json!({ "id": "shipping", "depends": [], "change": "unchanged" }));
    map.views["against"]["counts"]["rules"]["new"] = 5.into();
    map
}

// spec: task-specs-screen/probata-map/counts-agree
#[test]
fn the_components_of_a_probata_summary_add_up_to_the_whole_change() {
    let delivery = delivered_with(Some(ProbataMap { commit: Some(HEAD.into()), ..with_shipping() }));
    for (state, key) in [(planned_with(proposal(Some(with_shipping()))), "card:i-1"), (delivery, "card:i-3")] {
        let map = drawn(&state, Lang::Es, key);
        assert!(map.summary.starts_with("Specs y escenarios: 5 nuevos, 1 cambiado, 1 eliminado"), "{key}: {}", map.summary);
        for (component, word) in [("component:billing", "3 nuevos, 1 cambiado, 1 eliminado"), ("component:shipping", "2 nuevos")] {
            assert_eq!(worded(&map, component, "summary").1, word, "{key}");
        }
        for (spec, word) in [("spec:billing/refunds", "1 cambiado, 1 eliminado"), ("spec:billing/partial-refunds", "nueva"), ("spec:billing/receipts", "sin cambios")] {
            assert_eq!(worded(&map, spec, "component:billing").1, word, "{key}");
        }
    }
}

// spec: task-specs-screen/probata-map/component-node
#[test]
fn a_probata_component_shows_what_it_depends_on_and_its_specs() {
    let map = drawn(&waiting(), Lang::En, "card:i-1");
    let billing = node(&map, "component:billing");
    assert_eq!(facts(billing), [("Depends on", "ledger")]);
    assert_eq!(lines(billing, "Specs"), [("Refunds", Some("spec:billing/refunds")), ("Receipts", Some("spec:billing/receipts")), ("Partial refunds", Some("spec:billing/partial-refunds"))]);
    let MapBlock::Lines { lines, .. } = &billing.blocks[1] else { panic!("{billing:?}") };
    assert_eq!(lines.iter().map(|line| line.mark.as_ref().unwrap().word.as_str()).collect::<Vec<_>>(), ["1 changed, 1 removed", "unchanged", "new"]);
    let text = serde_json::to_string(billing).unwrap();
    assert!(!text.contains("src/") && !text.contains("suite"), "{text}");
}

// spec: task-specs-screen/probata-map/spec-node
#[test]
fn a_probata_spec_shows_what_it_rests_on_and_its_scenarios() {
    let map = drawn(&waiting(), Lang::En, "card:i-1");
    let spec = node(&map, "spec:billing/partial-refunds");
    assert_eq!((spec.title.as_str(), facts(spec)), ("Partial refunds", vec![("Reference", PARTIAL)]));
    assert_eq!(mark(&map, "spec:billing/partial-refunds"), ("+".into(), "new".into()));
    assert_eq!(lines(spec, "Rests on"), [("A refund never exceeds what is left", Some("decision:billing/never-exceeds"))]);
    assert_eq!(lines(spec, "Scenarios"), [("Part of an order", Some("scenario:billing/partial-refunds/part")), ("Two refunds at the same time", Some("scenario:billing/partial-refunds/at-once"))]);
}

// spec: task-specs-screen/probata-map/scenario-node
#[test]
fn a_probata_scenario_shows_its_steps_and_examples() {
    let map = drawn(&waiting(), Lang::Es, "card:i-1");
    let part = node(&map, "scenario:billing/partial-refunds/part");
    let found: Vec<(&str, Vec<&str>)> = lanes(part).iter().map(|lane| (lane.label.as_str(), said(&lane.steps))).collect();
    assert_eq!(found, [
        ("De fondo", vec!["the shop is open"]),
        ("Partiendo de", vec!["a paid order of 30 EUR", "nothing was refunded yet"]),
        ("Cuando", vec!["10 EUR are refunded"]),
        ("Entonces", vec!["the customer receives 10 EUR", "20 EUR are left"]),
    ]);
    assert_eq!(lanes(part)[1].steps[0].table, [["item", "price"], ["Lamp", "30"]]);
    let examples: Vec<&Vec<Vec<String>>> = part.blocks.iter().filter_map(|block| match block { MapBlock::Table { rows, .. } => Some(rows), _ => None }).collect();
    assert_eq!(examples.len(), 1);
    assert_eq!((examples[0][0].clone(), examples[0].len()), (vec!["paid".to_owned(), "refunded".into()], 4));
    assert!(facts(part).contains(&("Se verifica con", "unit, look")), "{part:?}");
}

// spec: task-specs-screen/probata-map/changed-scenario
#[test]
fn a_changed_probata_scenario_shows_before_and_now() {
    let map = drawn(&waiting(), Lang::Es, "card:i-1");
    let full = node(&map, "scenario:billing/refunds/full");
    let then = lanes(full).iter().find(|lane| lane.label == "Entonces").unwrap();
    let before = then.before.as_ref().unwrap();
    assert_eq!((before.label.as_str(), said(&before.steps), before.now.as_str(), said(&then.steps)),
        ("Antes", vec!["the customer receives 30 EUR"], "Ahora", vec!["the customer receives 30 EUR and a receipt"]));
    assert!(lanes(full).iter().filter(|lane| lane.label != "Entonces").all(|lane| lane.before.is_none()), "{full:?}");
    assert!(lanes(full).iter().flat_map(|lane| &lane.steps).all(|step| step.mark.is_none()));
}

// spec: task-specs-screen/probata-map/moved-scenario
#[test]
fn a_moved_or_renamed_probata_scenario_says_what_it_was() {
    for (change, was, value) in [
        ("renamed", json!({ "title": "Refund the whole order" }), "Refund the whole order"),
        ("moved", json!({ "ref": "orders/refund-all" }), "orders/refund-all"),
    ] {
        let mut rules = rules();
        rules[7]["change"] = change.into();
        rules[7]["was"] = was;
        let map = drawn(&planned_with(proposal(Some(map_of(rules)))), Lang::En, "card:i-1");
        assert!(facts(node(&map, &format!("scenario:{AT_ONCE}"))).contains(&("Before", value)), "{change}");
    }
}

// spec: task-specs-screen/probata-map/moved-decision
#[test]
fn a_moved_probata_decision_says_where_it_was() {
    let mut map = map_of(rules());
    let decision = map.views["views"].as_array_mut().unwrap().iter_mut().find(|view| view["view"] == "decision").unwrap();
    decision["change"] = "moved".into();
    decision["was"] = json!({ "ref": "orders/never-exceeds" });
    map.views["against"]["counts"]["decisions"] = json!({ "new": 0, "changed": 0, "moved": 1, "removed": 0, "unchanged": 0 });
    let state = planned_with(proposal(Some(map)));
    for (lang, word, was, counted) in [(Lang::En, "moved", ("Before", "orders/never-exceeds"), "Decisions: 1 moved"), (Lang::Es, "movida", ("Antes", "orders/never-exceeds"), "Decisiones: 1 movida")] {
        let map = drawn(&state, lang, "card:i-1");
        let id = format!("decision:{DECISION}");
        assert_eq!(mark(&map, &id), ("~".into(), word.into()));
        assert!(facts(node(&map, &id)).contains(&was));
        assert!(node(&map, &id).blocks.iter().any(|block| matches!(block, MapBlock::Text { .. })));
        assert!(map.summary.ends_with(counted), "{}", map.summary);
    }
}

// spec: task-specs-screen/probata-map/removed-scenario
#[test]
fn a_removed_probata_scenario_still_shows_what_it_said() {
    let map = drawn(&waiting(), Lang::En, "card:i-1");
    let id = "scenario:billing/refunds/in-part";
    assert_eq!(mark(&map, id), ("−".into(), "removed".into()));
    assert_eq!(said(&lanes(node(&map, id))[1].steps), ["10 EUR are asked back"]);
}

// spec: task-specs-screen/probata-map/assets
#[test]
fn the_assets_of_a_probata_scenario_are_part_of_its_node() {
    let map = drawn(&waiting(), Lang::En, "card:i-1");
    let part = node(&map, "scenario:billing/partial-refunds/part");
    assert!(part.blocks.iter().any(|block| matches!(block, MapBlock::Diagram { code, .. } if code.starts_with("flowchart"))), "{part:?}");
    assert!(part.blocks.iter().any(|block| matches!(block, MapBlock::Mockup { part } if part.picture.is_some() && part.name == "refund-sheet.png")), "{part:?}");
}

// spec: task-specs-screen/probata-map/decision-node
#[test]
fn a_probata_decision_reads_as_prose() {
    let map = drawn(&waiting(), Lang::En, "card:i-1");
    let found = node(&map, "decision:billing/never-exceeds");
    assert_eq!((found.title.as_str(), facts(found)), ("A refund never exceeds what is left", vec![("Status", "accepted")]));
    assert_eq!(mark(&map, "decision:billing/never-exceeds"), ("+".into(), "new".into()));
    assert!(found.blocks.iter().any(|block| matches!(block, MapBlock::Text { text, .. } if text == "An order **never** pays back more than it took.")));
    assert_eq!(lines(found, "What rests on it"), [("Partial refunds", Some("spec:billing/partial-refunds"))]);
    let spanish = drawn(&waiting(), Lang::Es, "card:i-1");
    assert_eq!(facts(node(&spanish, "decision:billing/never-exceeds")), vec![("Estado", "aceptada")]);
}

// spec: task-specs-screen/probata-map/files
#[test]
fn every_changed_file_of_a_probata_map_is_read() {
    let map = drawn(&waiting(), Lang::En, "card:i-1");
    let files: Vec<&MapNode> = map.nodes.iter().filter(|node| node.kind == MapKind::File).collect();
    assert_eq!(files.iter().map(|node| (node.title.as_str(), node.mark.as_ref().unwrap().word.as_str())).collect::<Vec<_>>(),
        [(PARTIAL_FILE, "new"), ("specs/billing/receipts.feature", "changed"), ("specs/probata.toml", "changed")]);
    let new = serde_json::to_string(files[0]).unwrap();
    assert!(new.contains("Feature: Partial refunds"), "a new file is whole: {new}");
    let receipts = serde_json::to_string(files[1]).unwrap();
    assert!(receipts.contains("-  Old words.\\n+  New words.\\n   one\\n   two\\n   three\\n⋯"), "{receipts}");
    assert!(!receipts.contains("far"), "{receipts}");
}

// spec: task-specs-screen/probata-map/delivery-states
#[test]
fn a_delivered_probata_scenario_says_its_state() {
    for (state, english, spanish) in [
        ("passed", "passed", "pasado"), ("failed", "failed", "fallado"), ("stale", "out of date", "caducado"),
        ("not verified", "not verified", "sin verificar"), ("manual", "manual", "manual"),
    ] {
        let delivered = delivered_state(state);
        for (lang, word) in [(Lang::En, english), (Lang::Es, spanish)] {
            let map = drawn(&delivered, lang, "card:i-3");
            assert_eq!(node(&map, &format!("scenario:{AT_ONCE}")).state.as_ref().map(|state| state.text.as_str()), Some(word));
            assert!(map.stage.ends_with("commit 0123456"), "{}", map.stage);
        }
    }
}

// spec: task-specs-screen/probata-map/delivery-reasons
#[test]
fn a_delivered_probata_scenario_says_why_and_where() {
    let map = drawn(&delivered_state("stale"), Lang::En, "card:i-3");
    let at_once = node(&map, &format!("scenario:{AT_ONCE}"));
    assert!(at_once.blocks.iter().any(|block| matches!(block, MapBlock::Notice { text, .. } if text == "the code changed since it was checked")), "{at_once:?}");
    let found = facts(at_once);
    assert!(found.contains(&("Tests", "tests/refund_test.rs")) && found.contains(&("Implemented in", "src/billing/refund.rs")), "{found:?}");
    let spec = node(&map, "spec:billing/partial-refunds");
    assert!(spec.open && spec.state.is_some(), "{spec:?}");
    assert!(node(&map, "scenario:billing/refunds/in-part").state.is_none());
}

// spec: task-specs-screen/probata-map/task-detail
#[test]
fn a_probata_task_detail_opens_the_same_map() {
    let planned = drawn(&waiting(), Lang::En, "task_specs:t-1");
    assert_eq!(planned.stage, "Plan waiting for approval");
    let mut approved = approved_with(Some(map()));
    assert_eq!(drawn(&approved, Lang::En, "task_specs:t-1").stage, "Plan approved");
    approved.tasks.get_mut(&"t-1".into()).unwrap().state = TaskState::Done;
    assert!(drawn(&approved, Lang::En, "task_specs:t-1").node("spec:billing/partial-refunds").is_some());
}

// spec: task-specs-screen/probata-map/read-only
#[test]
fn nothing_is_edited_from_a_probata_map() {
    let waiting = drawn(&waiting(), Lang::En, "task_specs:t-1");
    let labels: Vec<&str> = waiting.nodes.iter().flat_map(|node| &node.actions).map(|action| action.label.as_str()).collect();
    assert!(labels.iter().all(|label| !["Edit", "Add", "Take out of the plan"].iter().any(|banned| label.starts_with(banned))), "{labels:?}");
    assert!(node(&waiting, "summary").actions.iter().any(|action| action.label == "Change the level"));
    let approved = drawn(&approved_with(Some(map())), Lang::En, "task_specs:t-1");
    assert!(approved.nodes.iter().all(|node| node.actions.is_empty()), "{approved:?}");
}

// spec: task-specs-screen/probata-map/stored-before
#[test]
fn what_was_stored_without_a_probata_reading_shows_its_files_as_text() {
    let proposed = planned_with(proposal(None));
    let mut completed = approved_with(None);
    completed.tasks.get_mut(&"t-1".into()).unwrap().state = TaskState::Done;
    for (state, key) in [(proposed, "card:i-1"), (completed, "task_specs:t-1")] {
        let view = view(&state, Lang::En, key, "probata_map");
        no_map(&view);
        holds_the_file_as_text(&view);
    }
    let mut delivered = delivered_with(None);
    delivered.tasks.get_mut(&"t-1".into()).unwrap().specs.approved = approved_with(None).tasks[&"t-1".into()].specs.approved.clone();
    let view = view(&delivered, Lang::En, "card:i-3", "probata_map");
    no_map(&view);
    holds_the_file_as_text(&view);
}

// spec: task-specs-screen/probata-map/only-for-clients-that-draw-it
#[test]
fn a_client_without_the_probata_map_gets_the_files_as_text() {
    for capabilities in ["spec_fields", "spec_map"] {
        let view = view(&waiting(), Lang::En, "card:i-1", capabilities);
        no_map(&view);
        holds_the_file_as_text(&view);
    }
}

// spec: task-specs-screen/probata-map/previous-engine
#[test]
fn a_project_probata_does_not_read_keeps_its_cards() {
    let mut without = fixture();
    without.holds.insert("i-1".into(), Hold::Plan);
    for (state, has_specs) in [(planned(), true), (without, false)] {
        let view = |state: &DomainState, lang, key: &str, capabilities| {
            let mut view = render(state, &LiveSnapshot::default(), Client::Tui, lang, key, "");
            ClientCapabilities::parse(capabilities).unwrap().adapt_view(&mut view, lang);
            view
        };
        let drawn = view(&state, Lang::En, "card:i-1", "probata_map");
        no_map(&drawn);
        let before = view(&state, Lang::En, "card:i-1", "spec_fields");
        assert_eq!(serde_json::to_string(&drawn.sections).unwrap(), serde_json::to_string(&before.sections).unwrap());
        assert!(drawn.tabs.is_empty());
        let specs: Vec<&Section> = drawn.sections.iter().filter(|section| section.id == "specs").collect();
        let whole = serde_json::to_string(&drawn).unwrap();
        if has_specs {
            let [section] = specs[..] else { panic!("{specs:?}") };
            assert!(matches!(&section.items[..], [Item::Markdown(count)] if count.text.contains("spec")), "{section:?}");
            assert_eq!(whole.matches(r#""label":"Edit the specs""#).count(), 1, "{whole}");
            let card = serde_json::to_string(&drawn.sections[0]).unwrap();
            assert!(drawn.sections[0].id == "card" && card.contains(r#""label":"Edit the specs""#), "{card}");
        } else {
            assert!(specs.is_empty(), "{specs:?}");
            assert!(!whole.contains("the specs") && !whole.contains("task_specs:"), "{whole}");
        }
    }
}

fn asks(map: &SpecMap, label: &str) -> usize {
    map.nodes.iter().filter(|node| node.actions.iter().any(|action| action.label == label && action.key.as_deref() == Some("c"))).count()
}

// spec: task-specs-screen/requested-changes/action-on-every-node
#[test]
fn every_node_of_a_waiting_probata_map_takes_a_requested_change() {
    for (state, key) in [(waiting(), "card:i-1"), (delivered_state("passed"), "card:i-3")] {
        for (lang, label) in [(Lang::En, "Request a change"), (Lang::Es, "Pedir un cambio")] {
            let map = drawn(&state, lang, key);
            assert!(map.nodes.len() >= 12);
            assert_eq!(asks(&map, label), map.nodes.len(), "{key}");
        }
    }
}

// spec: task-specs-screen/requested-changes/none-once-answered
#[test]
fn an_approved_probata_map_takes_no_requested_change() {
    let map = drawn(&approved_with(Some(map())), Lang::En, "task_specs:t-1");
    assert_eq!(asks(&map, "Request a change"), 0);
}

// spec: task-specs-screen/requested-changes/shown-on-its-node
#[test]
fn a_requested_change_shows_on_its_probata_node() {
    let mut state = waiting();
    let element = format!("scenario:{AT_ONCE}");
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.requested.0 = vec![RequestedChange {
        id: "c1".into(), element: element.clone(), title: "Two refunds at the same time".into(), text: "What if a partial refund already exists?".into(), user_id: "u".into(), at: 1, orphaned: false,
    }];
    let map = drawn(&state, Lang::Es, "card:i-1");
    let found = node(&map, &element);
    assert!(found.blocks.iter().any(|block| matches!(block, MapBlock::Requested { .. })), "{found:?}");
    assert!(map.summary.ends_with("1 cambio pedido sin enviar · s lo envía"), "{}", map.summary);
    assert_eq!(lines(node(&map, "summary"), "Cambios pedidos"), [("Two refunds at the same time", Some(element.as_str()))]);
}

// spec: spec-map-apps/change-requests/no-key-on-the-iphone
#[test]
fn the_line_about_unsent_changes_names_the_key_that_sends_only_where_there_are_keys() {
    let mut state = waiting();
    let change = |id: &str| RequestedChange {
        id: id.into(), element: format!("scenario:{AT_ONCE}"), title: "Two refunds at the same time".into(), text: "And one cancelled halfway?".into(), user_id: "u".into(), at: 1, orphaned: false,
    };
    for (changes, lang, words, key) in [
        (vec![change("c1")], Lang::Es, "1 cambio pedido sin enviar", " · s lo envía"),
        (vec![change("c1")], Lang::En, "1 requested change not sent", " · s sends it"),
        (vec![change("c1"), change("c2")], Lang::Es, "2 cambios pedidos sin enviar", " · s los envía"),
        (vec![change("c1"), change("c2")], Lang::En, "2 requested changes not sent", " · s sends them"),
    ] {
        state.tasks.get_mut(&"t-1".into()).unwrap().specs.requested.0 = changes;
        for (client, ending) in [(Client::Ios, words.to_owned()), (Client::Mac, format!("{words}{key}")), (Client::Tui, format!("{words}{key}"))] {
            let built = |key: &str| {
                let mut view = render(&state, &LiveSnapshot::default(), client, lang, key, "");
                ClientCapabilities::parse("probata_map").unwrap().adapt_view(&mut view, lang);
                view
            };
            let summary = the_map(&built("task_specs:t-1")).summary;
            assert!(summary.ends_with(&format!(" · {ending}")), "{client:?}: {summary}");
            let card = built("card:i-1");
            let said: Vec<&str> = card.sections.iter().filter(|section| section.id == "requests").flat_map(|section| &section.items)
                .filter_map(|item| match item { Item::Notice(notice) => Some(notice.text.as_str()), _ => None }).collect();
            assert_eq!(said, [ending.as_str()], "{client:?}");
        }
    }
}

fn asked(id: &str, element: &str, title: &str, text: &str, orphaned: bool) -> RequestedChange {
    RequestedChange { id: id.into(), element: element.into(), title: title.into(), text: text.into(), user_id: "u".into(), at: 1, orphaned }
}

/// The delivery at its commit, with the state of each spec that Probata checked there.
fn delivered_with_states() -> DomainState {
    let mut map = whole(rules());
    map.commit = Some(HEAD.into());
    let mut passed = read_at_the_commit("billing/refunds", "passed");
    passed["change"] = json!("changed");
    passed["why"] = json!([]);
    map.graph = vec![passed, read_at_the_commit(PARTIAL, "stale"), read_at_the_commit(AT_ONCE, "stale")];
    delivered_with(Some(map))
}

const REFUNDS_FILE: &str = "specs/billing/refunds.feature";
const REFUNDS_BEFORE: &str = "@spec:billing.refunds
Feature: Refunds
  A customer gets back what they paid.

  @id:full @unit
  Scenario: Refund in full
    Given a paid order of 30 EUR
    When the order is refunded
    Then the customer receives 30 EUR

  @id:in-part @unit
  Scenario: Refund in part
    Given a paid order of 30 EUR
    When 10 EUR are asked back
    Then the refund is refused
";
const REFUNDS_NOW: &str = "@spec:billing.refunds
Feature: Refunds
  A customer gets back what they paid.

  @id:full @unit
  Scenario: Refund in full
    Given a paid order of 30 EUR
    When the order is refunded
    Then the customer receives 30 EUR and a receipt, by email and in the list of their orders
";

/// The reading of a whole project: the specs that change with their files, and the component the task does not touch.
fn whole(rules: Vec<Value>) -> ProbataMap {
    let spec = |id: &str, title: &str, scenarios| specs::KeptSpec { id: format!("shipping.{id}"), path: format!("specs/shipping/{id}.feature"), title: title.into(), scenarios };
    let source = |rule: Value| match rule["ref"].as_str() {
        Some("billing/refunds") => { let mut rule = rule; rule["source"] = json!({ "file": REFUNDS_FILE }); rule }
        Some(PARTIAL) => { let mut rule = rule; rule["source"] = json!({ "file": PARTIAL_FILE }); rule }
        _ => rule,
    };
    let mut read = map_of(rules.into_iter().map(source).collect());
    read.files.insert(1, file(REFUNDS_FILE, Some(REFUNDS_BEFORE), Some(REFUNDS_NOW)));
    read.rest = vec![specs::RestComponent { id: "shipping".into(), specs: vec![spec("parcels", "Parcels", 2), spec("returns", "Returns", 1)] }];
    read
}

fn summary(lang: Lang) -> SpecSummary {
    serde_json::from_value(match lang {
        Lang::Es => json!({
            "headline": "Un cliente puede recuperar parte de un pedido", "why": "Soporte devuelve esas partes a mano", "language": "es",
            "blocks": [{ "kind": "before_after", "rows": [{ "case": "Devolver 10 EUR de 30", "before": "Se rechaza", "after": "El cliente recibe 10 EUR" }] }],
        }),
        _ => json!({
            "headline": "A customer can get part of an order back", "why": "Support refunds those parts by hand", "language": "en",
            "blocks": [{ "kind": "before_after", "rows": [{ "case": "Refund 10 EUR of 30", "before": "It is refused", "after": "The customer receives 10 EUR" }] }],
        }),
    }).unwrap()
}

fn plan_with(changes: Vec<RequestedChange>, lang: Lang) -> DomainState {
    let mut state = planned_with(proposal(Some(whole(rules()))));
    let plan = state.interactions.get_mut(&"i-1".into()).unwrap();
    plan.card = CardSpec::derived(alondra_domain_model::CardKind::Review, "Partial refunds")
        .content(alondra_domain_model::ContentKind::Plan, "Customers get back part of what they paid.\n\nPoint 1: refund part of an order\n\nPoint 2: keep the ledger in sync");
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    task.specs.draft.as_mut().unwrap().summary = Some(summary(lang));
    task.specs.requested.0 = changes;
    state
}

fn asking(state: &mut DomainState, card: SpecCard) {
    let own = CardSpec { system: Some(SystemCard::SpecChange), ..card.card(&state.tasks[&"t-1".into()], Lang::En) };
    let shown = state.interactions.get_mut(&"i-2".into()).unwrap();
    shown.author = Author::System;
    shown.system_card = Some(SystemCard::SpecChange);
    shown.card = own;
    shown.payload = InteractionPayload::Question { options: card.options(Lang::En), answer: None };
    shown.body = card.to_body();
}

/// Task t-1 with a change to its approved specs waiting on card i-2.
fn changing(lang: Lang) -> DomainState {
    changing_to(whole(rules()), lang)
}

pub(super) fn changing_to(read: ProbataMap, lang: Lang) -> DomainState {
    let mut state = approved_with(Some(whole(rules())));
    let (files, check) = proposal(Some(read));
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.amended(SpecAmendment {
        id: "a1".into(), reason: "Refund in two steps".into(), state: AmendmentState::Proposed,
        files, before: check.before.clone(), check: Some(Box::new(check)), card: Some("i-2".into()), words: None, summary: Some(summary(lang)), by_user: None,
    });
    asking(&mut state, SpecCard::Amendment { task: "t-1".into(), id: "a1".into() });
    state
}

/// Task t-1 with a lasting decision, and nothing else, waiting on card i-2.
fn deciding(lang: Lang) -> DomainState {
    let mut state = approved_with(Some(whole(rules())));
    let unchanged = rules().into_iter().filter(|rule| rule["change"] != "removed").map(|mut rule| { rule["change"] = json!("unchanged"); rule["was"] = Value::Null; rule }).collect();
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.proposed_decisions.push(ProposedDecision {
        id: "never-exceeds".into(), title: "A refund never exceeds what is left".into(), card: "i-2".into(),
        files: [("specs/billing/adr/never-exceeds.md".to_owned(), Some(SpecContent::Text("An order **never** pays back more than it took.\n".into())))].into(), before: Default::default(),
        dirs: probata_dirs(), mode: specs::SpecMode::Committed, summary: Some(summary(lang)), probata: Some(map_of(unchanged).into()), probata_joined: None,
    });
    asking(&mut state, SpecCard::Decision { task: "t-1".into(), id: "never-exceeds".into() });
    state
}

/// The cards of a Probata project, and the map each one opens, as the iPhone receives them: the
/// goldens the Apple apps read.
#[test]
fn the_cards_of_a_probata_project_and_their_maps_are_goldens() {
    macro_rules! goldens {
        ($($state:expr, $key:literal, $name:literal;)*) => {
            [$(($state as fn(Lang) -> DomainState, Lang::En, $key, concat!($name, ".json"), include_str!(concat!("../../../fixtures/views/cards/", $name, ".json"))),
               ($state as fn(Lang) -> DomainState, Lang::Es, $key, concat!($name, "-es.json"), include_str!(concat!("../../../fixtures/views/cards/", $name, "-es.json"))),)*]
        };
    }
    fn plan(lang: Lang) -> DomainState {
        plan_with(vec![
            asked("c1", &format!("spec:{PARTIAL}"), "Partial refunds", "Say who can ask for one", false),
            asked("c2", &format!("decision:{DECISION}"), "A refund never exceeds what is left", "Name the fees too", false),
            asked("c3", "passage:Point 2: keep the ledger in sync", "Point 2: keep the ledger in sync", "Split this point in two", false),
            asked("c4", "scenario:billing/partial-refunds/halfway", "A refund cancelled halfway", "Cover this one again", true),
        ], lang)
    }
    for (state, lang, key, golden, expected) in goldens![
        plan, "card:i-1", "card-plan-spec-map";
        plan, "task_specs:t-1", "task-specs-spec-map-plan";
        |_| delivered_with_states(), "card:i-3", "card-delivery-spec-map";
        |_| delivered_with_states(), "task_specs:t-1:card:i-3", "task-specs-spec-map-delivery";
        changing, "card:i-2", "card-change-spec-map";
        changing, "task_specs:t-1:card:i-2", "task-specs-spec-map-change";
        deciding, "card:i-2", "card-decision-spec-map";
        deciding, "task_specs:t-1:card:i-2", "task-specs-spec-map-decision";
        |_| approved_with(Some(whole(rules()))), "task_specs:t-1", "task-specs-spec-map";
    ] {
        let mut view = render(&state(lang), &LiveSnapshot::default(), Client::Ios, lang, key, "2026-10-15T10:00:00Z");
        ClientCapabilities::parse("probata_map").unwrap().adapt_view(&mut view, lang);
        assert_golden(golden, &view, expected);
    }
}

// spec: task-specs-screen/map/rest-of-the-project
#[test]
fn a_probata_map_lists_the_components_the_task_does_not_touch_apart() {
    let mut read = map();
    read.rest = vec![alondra_domain_model::specs::RestComponent { id: "shipping".into(), specs: vec![alondra_domain_model::specs::KeptSpec {
        id: "shipping.parcels".into(), path: "specs/shipping/parcels.feature".into(), title: "Parcels".into(), scenarios: 2 }] }];
    let map = drawn(&planned_with(proposal(Some(read))), Lang::En, "task_specs:t-1");
    assert!(!node(&map, "rest").open && !node(&map, "component:shipping").open);
    assert_eq!(node(&map, "spec:shipping.parcels").note.as_deref(), Some("2 scenarios"));
}

// spec: task-specs-screen/requested-changes/asked-from-the-card
#[test]
fn a_waiting_card_asks_for_changes_and_sends_them_without_its_map() {
    for (mut state, key) in [(waiting(), "card:i-1"), (delivered_with(Some(map())), "card:i-3")] {
        state.tasks.get_mut(&"t-1".into()).unwrap().specs.requested.0 = ["c1", "c2"].map(|id| alondra_domain_model::RequestedChange {
            id: id.into(), element: format!("passage:{id}"), title: id.into(), text: "Split this".into(), user_id: "u".into(), at: 1, orphaned: false,
        }).into();
        let mut shown = render(&state, &LiveSnapshot::default(), Client::Tui, Lang::Es, key, "");
        ClientCapabilities::parse("probata_map").unwrap().adapt_view(&mut shown, Lang::Es);
        no_map(&shown);
        let text = serde_json::to_string(&shown).unwrap();
        for part in [r#""label":"Pedir un cambio""#, r#""label":"Enviar los cambios pedidos""#, r#""key":"c""#, r#""key":"s""#, "2 cambios pedidos sin enviar · s los envía"] {
            assert!(text.contains(part), "{key} lacks {part}: {text}");
        }
    }
}

fn with_components(components: Value) -> SpecMap {
    let mut map = map();
    map.views["components"] = components;
    drawn(&planned_with(proposal(Some(map))), Lang::En, "card:i-1")
}

fn dependency_diagram(map: &SpecMap, id: &str) -> Option<String> {
    node(map, id).blocks.iter().find_map(|block| match block {
        MapBlock::Diagram { title, code, .. } if title == "Dependencies" => Some(code.clone()),
        _ => None,
    })
}

// spec: task-specs-screen/probata-map/dependency-marks
#[test]
fn a_change_of_dependencies_is_drawn_and_marked() {
    let map = with_components(json!([{ "id": "billing", "depends": ["ledger", "payments"], "change": "changed", "was": { "depends": ["ledger", "orders"] } }]));
    for id in ["summary", "component:billing"] {
        let code = dependency_diagram(&map, id).unwrap();
        for line in ["billing --> ledger", "billing -- \"+\" --> payments", "billing -- \"−\" --> orders", "orders[\"orders\"]"] {
            assert!(code.contains(line), "{id}: {line} in {code}");
        }
        assert!(!code.contains(":::") && !code.lines().any(|line| line.trim_start().starts_with("class ")), "{code}");
    }
}

// spec: task-specs-screen/probata-map/dependency-marks-new-component
#[test]
fn a_new_components_dependencies_are_all_new() {
    let map = with_components(json!([
        { "id": "billing", "depends": ["ledger"], "change": "changed" },
        { "id": "shipping", "depends": ["ledger"], "change": "new" },
    ]));
    let added = with_components(json!([{ "id": "billing", "depends": ["ledger"], "change": "new" }]));
    let code = dependency_diagram(&added, "component:billing").unwrap();
    assert!(code.contains("billing -- \"+\" --> ledger") && code.matches("-->").count() == 1, "{code}");
    assert!(dependency_diagram(&map, "summary").unwrap().contains("shipping -- \"+\" --> ledger"));
}

// spec: task-specs-screen/probata-map/dependency-diagram-only-on-change
#[test]
fn without_a_change_of_dependencies_the_map_has_no_dependency_diagram() {
    let map = drawn(&waiting(), Lang::En, "card:i-1");
    assert!(map.nodes.iter().all(|node| dependency_diagram(&map, &node.id).is_none()));
    let billing = node(&map, "component:billing");
    assert!(billing.blocks.iter().any(|block| matches!(block, MapBlock::Facts { items } if items[0].value == "ledger")));
}

// spec: daemon-memory/spec-maps/a-map-saved-by-an-earlier-version-draws-the-same
#[test]
fn a_map_saved_by_an_earlier_version_draws_the_same() {
    for (state, card, read) in [(waiting(), "card:i-1", map()), (delivered_state("passed"), "card:i-3", map())] {
        let task = &state.tasks[&"t-1".into()];
        let (specs, validation) = (serde_json::to_value(&task.specs).unwrap(), serde_json::to_value(&task.validation).unwrap());
        // Earlier versions saved the map itself, as an object.
        let saved = specs["draft"]["check"]["probata"].as_object().or_else(|| specs["approved"]["probata"].as_object()).expect("a map saved as an object");
        assert_eq!(saved.keys().collect::<Vec<_>>(), serde_json::to_value(&read).unwrap().as_object().unwrap().keys().collect::<Vec<_>>());
        let mut opened = state.clone();
        let task = opened.tasks.get_mut(&"t-1".into()).unwrap();
        task.specs = serde_json::from_value(specs).unwrap();
        task.validation = serde_json::from_value(validation).unwrap();
        let map = drawn(&opened, Lang::En, card);
        assert_eq!(map, drawn(&state, Lang::En, card));
        node(&map, &format!("scenario:{AT_ONCE}"));
    }
}
