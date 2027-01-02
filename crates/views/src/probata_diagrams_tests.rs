//! The diagrams of a Probata map, compared box by box and arrow by arrow with the reading they are
//! drawn from.
use super::probata_map_tests::{HEAD, approved_with, changing_to, delivered_with, drawn, facts, file, map_of_views, proposal};
use super::spec_map_tests::{node, planned_with};
use super::*;
use alondra_domain_model::{ProbataAsset, ProbataImpact, ProbataMap, ReopenedCheck, ReopenedJudgment, SpecContent, TaskState};
use serde_json::{json, Value};

const TREE: &str = "Specs of “billing”";
const MACHINE: &str = "State machine “Order”";
const IMPACT: &str = "What has to be validated again";
const LINKS: &str = "Components and what they ask of each other";

fn rule(reference: &str, title: &str, change: &str) -> Value {
    let (parent, id) = reference.rsplit_once('/').unwrap();
    let component = reference.split('/').next().unwrap();
    json!({ "view": "rule", "ref": reference, "id": id, "component": component, "title": title, "parent": (parent != component).then_some(parent), "rests_on": [], "background": [],
        "given": [], "examples": null, "properties": {}, "change": change })
}

fn edge(event: &str, from: &str, to: &str, guard: Option<&str>, change: &str) -> Value {
    json!({ "event": event, "from": from, "to": to, "guard": guard, "change": change })
}

fn order(edges: Vec<Value>) -> Value {
    json!({ "view": "state-machine", "ref": "billing/Order", "id": "Order", "component": "billing", "edges": edges, "states": [
        { "id": "placed", "initial": true, "final": false }, { "id": "paid", "initial": false, "final": false }, { "id": "refunded", "initial": false, "final": true }] })
}

fn pay() -> Value {
    edge("pay", "placed", "paid", None, "unchanged")
}

fn refund() -> Value {
    edge("refund", "paid", "refunded", Some("money is left"), "unchanged")
}

fn rules() -> Vec<Value> {
    vec![
        rule("billing/refunds", "Refunds", "unchanged"),
        rule("billing/refunds/full", "Refund in full", "changed"),
        rule("billing/refunds/twice", "Refund twice", "unchanged"),
        rule("billing/refunds/in-part", "Refund in part", "removed"),
        rule("billing/receipts", "Receipts", "unchanged"),
        rule("billing/receipts/email", "Receipt by email", "unchanged"),
        rule("billing/receipts/paper", "Receipt on paper", "unchanged"),
        rule("billing/partial", "Partial refunds", "new"),
        rule("billing/partial/part", "Part of an order", "new"),
    ]
}

fn component(id: &str, depends: &[&str], boundaries: Value) -> Value {
    json!({ "id": id, "depends": depends, "change": "unchanged", "boundaries": boundaries })
}

fn crossed(names: &[&str]) -> Value {
    names.iter().map(|name| json!({ "name": name, "crossed_by": [] })).collect()
}

fn ledger() -> Value {
    component("ledger", &[], json!([{ "id": "entries", "title": "Entries", "provider": "ledger", "consumers": [{ "component": "billing" }],
        "operations": crossed(&["post"]), "events": crossed(&["posted"]), "data": crossed(&["entries"]) }]))
}

fn read_with(components: Vec<Value>, links: Vec<Value>, views: Vec<Value>, events: Value) -> ProbataMap {
    let mut read = map_of_views(json!({ "schema": "probata.views/0", "components": components, "views": views,
        "against": { "counts": { "rules": { "new": 2, "changed": 1, "removed": 1 }, "events": events, "decisions": {} } } }));
    read.links = links;
    read
}

fn billing_with(views: Vec<Value>, events: Value) -> ProbataMap {
    read_with(vec![component("billing", &["ledger"], json!([]))], vec![ledger()], views, events)
}

fn read() -> ProbataMap {
    let mut views = rules();
    views.push(order(vec![pay(), refund()]));
    billing_with(views, json!({}))
}

fn built(read: ProbataMap, lang: Lang) -> SpecMap {
    drawn(&planned_with(proposal(Some(read))), lang, "card:i-1")
}

struct Drawn {
    boxes: Vec<String>,
    /// From, what the arrow says and to.
    arrows: Vec<(String, String, String)>,
    list: Vec<String>,
    kind: String,
    /// The class of each marked box.
    classes: std::collections::BTreeMap<String, String>,
}

/// `text` with each code as its sign. A sign that is not written as its code breaks the diagram.
fn plain(text: &str) -> String {
    assert!(!text.contains(['"', ':', '|', '%', '<', '>', '[', ']', '{', '}', '\\', '&', '`']), "a sign is not written as its code: {text}");
    let mut out = text.to_owned();
    for code in 0x20..0x7F_u32 {
        out = out.replace(&format!("#{code};"), &char::from_u32(code).unwrap().to_string());
    }
    out
}

/// Reads back the Mermaid text of the diagram `title` of `node`.
fn diagram(node: &MapNode, title: &str) -> Drawn {
    let (code, list) = node.blocks.iter().find_map(|block| match block {
        MapBlock::Diagram { title: found, code, list, .. } if found == title => Some((code.clone(), list.clone())),
        _ => None,
    }).unwrap_or_else(|| panic!("no diagram {title} in {node:?}"));
    let mut lines = code.lines();
    let kind = lines.next().unwrap().to_owned();
    let (mut names, mut arrows) = (std::collections::BTreeMap::from([("[*]".to_owned(), "[*]".to_owned())]), vec![]);
    let mut boxes = vec![];
    let mut classes = std::collections::BTreeMap::new();
    for line in lines.map(str::trim).filter(|line| !line.starts_with("classDef ")) {
        if let Some((ids, class)) = line.strip_prefix("class ").and_then(|line| line.split_once(' ')) {
            classes.extend(ids.split(',').map(|id| (names[id].clone(), class.to_owned())));
            continue;
        }
        if let Some((from, rest)) = line.split_once(" -->") {
            let (says, to) = match rest.strip_prefix('|').and_then(|rest| rest.split_once("| ")) {
                Some((says, to)) => (says, to),
                None => rest.trim().split_once(" : ").map_or(("", rest.trim()), |(to, says)| (says, to)),
            };
            arrows.push((names[from].clone(), plain(says), names[to].clone()));
            continue;
        }
        let (id, text) = match line.strip_prefix("state \"") {
            Some(state) => state.split_once("\" as ").map(|(text, id)| (id, text)).unwrap(),
            None => line.trim_end_matches("\"]").split_once("[\"").unwrap(),
        };
        names.insert(id.to_owned(), plain(text));
        boxes.push(plain(text));
    }
    Drawn { boxes, arrows, list, kind, classes }
}

fn arrows(drawn: &Drawn) -> Vec<(&str, &str, &str)> {
    drawn.arrows.iter().map(|(from, says, to)| (from.as_str(), says.as_str(), to.as_str())).collect()
}

fn diagrams(map: &SpecMap) -> Vec<(&str, Option<&str>)> {
    map.nodes.iter().flat_map(|node| &node.blocks).filter_map(|block| match block { MapBlock::Diagram { title, origin, .. } => Some((title.as_str(), origin.as_deref())), _ => None }).collect()
}

fn event<'a>(map: &'a SpecMap, name: &str) -> &'a MapLine {
    node(map, "machine:billing/Order").blocks.iter().find_map(|block| match block { MapBlock::Lines { lines, .. } => lines.iter().find(|line| line.text == name), _ => None })
        .unwrap_or_else(|| panic!("no event {name}"))
}

fn word(map: &SpecMap, id: &str) -> String {
    node(map, id).mark.as_ref().unwrap().word.clone()
}

// spec: task-specs-screen/diagrams/generated
#[test]
fn a_generated_diagram_says_where_it_comes_from_and_a_cited_one_does_not() {
    let mut read = read();
    let views = read.views["views"].as_array_mut().unwrap();
    views.iter_mut().find(|view| view["ref"] == "billing/partial/part").unwrap()["properties"] = json!({ "assets": ["specs/billing/refund-flow.mmd"] });
    read.assets = vec![ProbataAsset { path: "specs/billing/refund-flow.mmd".into(), content: SpecContent::Text("flowchart LR\n  a --> b".into()) }];
    read.impact = Some(ProbataImpact::Reopens { tests: vec!["tests/refund_test.rs".into()], judgments: vec![] });
    for (lang, line) in [(Lang::En, "Generated from the specs"), (Lang::Es, "Generado de las specs")] {
        let map = built(read.clone(), lang);
        let (cited, generated): (Vec<_>, Vec<_>) = diagrams(&map).into_iter().partition(|(title, _)| title.contains("refund-flow.mmd"));
        assert_eq!(cited.iter().map(|(_, origin)| *origin).collect::<Vec<_>>(), [None]);
        assert_eq!(generated.iter().map(|(_, origin)| *origin).collect::<Vec<_>>(), [Some(line); 5], "the links twice, the impact, the tree and the machine: {generated:?}");
    }
}

// spec: task-specs-screen/diagrams/spec-tree
#[test]
fn a_component_draws_its_specs_and_scenarios_with_what_changes() {
    let map = built(read(), Lang::En);
    let tree = diagram(node(&map, "component:billing"), TREE);
    assert_eq!(arrows(&tree), [
        ("billing", "", "~ Refunds"),
        ("~ Refunds", "", "~ Refund in full · changed"),
        ("~ Refunds", "", "− Refund in part · removed"),
        ("~ Refunds", "", "1 unchanged scenario"),
        ("billing", "", "· Receipts"),
        ("· Receipts", "", "2 unchanged scenarios"),
        ("billing", "", "+ Partial refunds"),
        ("+ Partial refunds", "", "+ Part of an order · new"),
    ]);
    assert_eq!(tree.boxes.len(), 9);
    let classes: Vec<(&str, &str)> = tree.classes.iter().map(|(text, class)| (text.as_str(), class.as_str())).collect();
    assert_eq!(classes, [("+ Part of an order · new", "added"), ("+ Partial refunds", "added"), ("~ Refund in full · changed", "changed"), ("~ Refunds", "changed"), ("− Refund in part · removed", "removed")]);
    assert_eq!(tree.list, [
        "billing", "└ ~ Refunds", "  └ ~ Refund in full · changed", "  └ − Refund in part · removed", "  └ 1 unchanged scenario",
        "└ · Receipts", "  └ 2 unchanged scenarios", "└ + Partial refunds", "  └ + Part of an order · new",
    ]);
}

// spec: task-specs-screen/diagrams/machine-node
#[test]
fn each_state_machine_is_a_node_of_its_component() {
    let map = built(read(), Lang::En);
    let under: Vec<&str> = map.nodes.iter().filter(|node| node.parent.as_deref() == Some("component:billing")).map(|node| node.title.as_str()).collect();
    assert_eq!(under, ["Refunds", "Receipts", "Partial refunds", "Order"]);
    let order = node(&map, "machine:billing/Order");
    assert_eq!((order.kind, word(&map, "machine:billing/Order").as_str()), (MapKind::Machine, "unchanged"));
    let machine = diagram(order, MACHINE);
    assert_eq!((machine.kind.as_str(), machine.boxes.as_slice()), ("stateDiagram-v2", ["placed", "paid", "refunded"].map(String::from).as_slice()));
    assert_eq!(arrows(&machine), [("[*]", "", "placed"), ("placed", "pay", "paid"), ("paid", "refund [money is left]", "refunded"), ("refunded", "", "[*]")]);
    assert_eq!(machine.list, ["placed (start)", "paid", "refunded (end)", "placed → paid: pay", "paid → refunded: refund [money is left]"]);
    assert_eq!(event(&map, "pay").detail.as_deref(), Some("placed → paid"));
    assert_eq!(event(&map, "refund").detail.as_deref(), Some("paid → refunded (money is left)"));
}

// spec: task-specs-screen/diagrams/machine-changes
#[test]
fn a_state_machine_says_which_events_change() {
    let mut moved = edge("pay", "placed", "refunded", None, "changed");
    moved["was"] = json!({ "transitions": [{ "from": ["placed"], "to": "paid", "guard": null }] });
    let gone = edge("refund", "paid", "refunded", None, "removed");
    for (edges, name, symbol, said, detail, arrow) in [
        (vec![pay(), edge("cancel", "placed", "refunded", None, "new"), refund()], "cancel", "+", "new", "placed → refunded", ("placed", "+ cancel · new", "refunded")),
        (vec![moved, refund()], "pay", "~", "changed", "placed → refunded · Before: placed → paid", ("placed", "~ pay · changed", "refunded")),
        (vec![pay(), gone], "refund", "−", "removed", "paid → refunded", ("paid", "− refund · removed", "refunded")),
    ] {
        let mut views = rules();
        views.push(order(edges));
        let map = built(billing_with(views, json!({ said: 1 })), Lang::En);
        assert!(arrows(&diagram(node(&map, "machine:billing/Order"), MACHINE)).contains(&arrow), "{name}");
        let line = event(&map, name);
        let mark = line.mark.as_ref().unwrap();
        assert_eq!((mark.symbol.as_str(), mark.word.as_str(), line.detail.as_deref()), (symbol, said, Some(detail)));
        assert_eq!(word(&map, "machine:billing/Order"), format!("1 {said}"));
        assert!(word(&map, "component:billing").ends_with(&format!("; events: 1 {said}")), "{}", word(&map, "component:billing"));
        assert!(map.summary.contains(&format!("· Events: 1 {said}")), "{}", map.summary);
    }
}

/// A plan whose state machine gets an event, changes where another one goes and loses a third.
pub(super) fn changed_machine() -> DomainState {
    let mut moved = edge("pay", "placed", "paid", None, "changed");
    moved["was"] = json!({ "transitions": [{ "from": ["placed"], "to": "refunded", "guard": null }] });
    let mut views = rules();
    views.push(order(vec![moved, edge("cancel", "placed", "refunded", None, "new"), edge("refund", "paid", "refunded", None, "removed")]));
    planned_with(proposal(Some(billing_with(views, json!({ "new": 1, "changed": 1, "removed": 1 })))))
}

#[test]
fn a_component_where_only_an_event_changes_never_says_that_it_is_unchanged() {
    let views = vec![rule("billing/refunds", "Refunds", "unchanged"), order(vec![edge("pay", "placed", "paid", None, "new"), edge("pay", "paid", "paid", None, "new")])];
    let map = built(billing_with(views, json!({ "new": 1 })), Lang::Es);
    assert_eq!(word(&map, "component:billing"), "eventos: 1 nuevo");
    assert_eq!(map.selected, "machine:billing/Order");
    assert_eq!(event(&map, "pay").detail.as_deref(), Some("placed → paid, paid → paid"), "an event that leaves two states is one event");
}

fn delivered(mut read: ProbataMap) -> DomainState {
    read.commit = Some(HEAD.into());
    delivered_with(Some(read))
}

// spec: task-specs-screen/diagrams/machine-states
#[test]
fn in_a_delivery_each_event_says_the_state_probata_gives_it() {
    let mut read = read();
    read.events = vec![
        json!({ "ref": "billing/Order/pay", "change": "unchanged", "state": "passed", "tests": ["tests/order_test.rs"] }),
        json!({ "ref": "billing/Order/refund", "change": "unchanged", "state": "not verified", "tests": [] }),
    ];
    let map = drawn(&delivered(read), Lang::En, "card:i-3");
    let state = |name: &str| event(&map, name).state.as_ref().unwrap().text.clone();
    assert_eq!((state("pay").as_str(), state("refund").as_str()), ("passed", "not verified"));
    assert_eq!(event(&map, "pay").detail.as_deref(), Some("placed → paid · Tests: tests/order_test.rs"));
}

// spec: task-specs-screen/diagrams/components
#[test]
fn the_summary_draws_the_components_and_what_they_ask_of_each_other() {
    let map = built(read(), Lang::En);
    for id in ["summary", "component:billing"] {
        let links = diagram(node(&map, id), LINKS);
        assert_eq!(links.boxes, ["billing", "ledger"], "{id}");
        assert_eq!(arrows(&links), [("billing", "depends on", "ledger"), ("billing", "Entries: post, posted, entries", "ledger")], "{id}");
        assert_eq!(links.list, ["billing", "ledger", "billing → ledger: depends on", "billing → ledger: Entries: post, posted, entries"]);
    }

    let touched = vec![component("billing", &["ledger"], json!([])), component("mail", &["queue"], json!([]))];
    let map = built(read_with(touched, vec![ledger(), component("queue", &[], json!([]))], rules(), json!({})), Lang::En);
    let own = [("billing", "depends on", "ledger"), ("billing", "Entries: post, posted, entries", "ledger")];
    assert_eq!(arrows(&diagram(node(&map, "component:billing"), LINKS)), own);
    assert_eq!(arrows(&diagram(node(&map, "component:mail"), LINKS)), [("mail", "depends on", "queue")]);
    assert_eq!(arrows(&diagram(node(&map, "summary"), LINKS)), [own[0], ("mail", "depends on", "queue"), own[1]]);
}

// spec: task-specs-screen/diagrams/boundary-and-state-without-mark
#[test]
fn a_boundary_or_a_state_that_changes_carries_no_mark_and_is_read_in_the_files() {
    let mut ledger = ledger();
    ledger["boundaries"][0]["operations"] = crossed(&["post", "close"]);
    let mut machine = order(vec![pay(), edge("cancel", "placed", "cancelled", None, "new"), refund()]);
    machine["states"].as_array_mut().unwrap().push(json!({ "id": "cancelled", "initial": false, "final": true }));
    let mut views = rules();
    views.push(machine);
    let mut read = read_with(vec![component("billing", &["ledger"], json!([])), ledger], vec![], views, json!({ "new": 1 }));
    let (entries, orders) = ("specs/ledger/entries.toml", "specs/billing/order.toml");
    read.files = vec![file(orders, Some("states = 3\n"), Some("states = 4\n")), file(entries, Some("operations = 1\n"), Some("operations = 2\n"))];
    let map = built(read, Lang::En);

    let links = diagram(node(&map, "summary"), LINKS);
    assert_eq!(links.boxes, ["billing", "ledger"]);
    assert_eq!(arrows(&links), [("billing", "depends on", "ledger"), ("billing", "Entries: post, close, posted, entries", "ledger")]);
    assert!(links.classes.is_empty(), "{:?}", links.classes);
    let machine = diagram(node(&map, "machine:billing/Order"), MACHINE);
    assert!(machine.boxes.contains(&"cancelled".to_owned()), "{:?}", machine.boxes);
    assert!(machine.classes.is_empty(), "{:?}", machine.classes);
    assert!(machine.list.contains(&"cancelled (end)".to_owned()), "{:?}", machine.list);
    for (path, before, now) in [(entries, "operations = 1", "operations = 2"), (orders, "states = 3", "states = 4")] {
        let changed = map.nodes.iter().find(|node| node.kind == MapKind::File && node.title == path).unwrap_or_else(|| panic!("{path} is not among the files"));
        assert_eq!(changed.parent.as_deref(), Some("files"));
        let text = serde_json::to_string(changed).unwrap();
        assert!(text.contains(&format!("-{before}\\n+{now}")), "{text}");
    }
}

// spec: task-specs-screen/diagrams/linked-components
#[test]
fn only_what_is_linked_to_a_touched_component_is_drawn() {
    let mut read = read();
    read.links[0]["boundaries"][0]["consumers"].as_array_mut().unwrap().push(json!({ "outside": "the accountant's program" }));
    read.links.push(component("shipping", &["billing", "search"], json!([])));
    let map = built(read, Lang::En);
    let links = diagram(node(&map, "summary"), LINKS);
    assert_eq!(links.boxes, ["billing", "ledger", "shipping"]);
    assert!(arrows(&links).contains(&("shipping", "depends on", "billing")));
}

// spec: task-specs-screen/diagrams/outside-consumer
#[test]
fn a_consumer_outside_the_project_is_drawn_as_outside() {
    let requests = json!([{ "id": "requests", "title": "Refund requests", "consumers": [{ "outside": "any shop" }], "operations": crossed(&["ask"]), "events": [], "data": [] }]);
    let map = built(read_with(vec![component("billing", &[], requests)], vec![], rules(), json!({})), Lang::En);
    let links = diagram(node(&map, "component:billing"), LINKS);
    assert_eq!(arrows(&links), [("any shop (outside the project)", "Refund requests: ask", "billing")]);
}

// spec: task-specs-screen/diagrams/changed-dependency
#[test]
fn a_dependency_the_plan_adds_or_removes_is_marked() {
    let mut billing = component("billing", &["mail"], json!([]));
    billing["change"] = json!("changed");
    billing["was"] = json!({ "depends": ["ledger"] });
    let map = built(read_with(vec![billing], vec![component("ledger", &[], json!([])), component("mail", &[], json!([]))], rules(), json!({})), Lang::En);
    let links = diagram(node(&map, "component:billing"), LINKS);
    assert_eq!(arrows(&links), [("billing", "+ depends on · new", "mail"), ("billing", "− depends on · removed", "ledger")]);
}

fn state_of(reference: &str, state: &str) -> Value {
    json!({ "ref": reference, "change": "unchanged", "state": state })
}

fn covered() -> ProbataMap {
    let views = vec![
        rule("billing/refunds", "Refunds", "unchanged"),
        rule("billing/refunds/a", "A", "new"), rule("billing/refunds/b", "B", "new"), rule("billing/refunds/c", "C", "new"),
        rule("billing/refunds/d", "D", "new"), rule("billing/refunds/e", "E", "new"), rule("billing/refunds/gone", "Gone", "removed"),
        rule("ledger/balance", "Balance", "unchanged"),
        rule("ledger/balance/a", "A", "new"), rule("ledger/balance/b", "B", "new"), rule("ledger/balance/c", "C", "new"),
    ];
    let mut read = read_with(vec![component("billing", &[], json!([])), component("ledger", &[], json!([]))], vec![], views, json!({}));
    read.graph = vec![
        state_of("billing/refunds", "stale"), state_of("billing/refunds/a", "passed"), state_of("billing/refunds/b", "passed"), state_of("billing/refunds/c", "passed"),
        state_of("billing/refunds/d", "stale"), state_of("billing/refunds/e", "not verified"), state_of("billing/refunds/gone", "failed"),
        state_of("ledger/balance", "passed"), state_of("ledger/balance/a", "passed"), state_of("ledger/balance/b", "passed"), state_of("ledger/balance/c", "manual"),
    ];
    read
}

// spec: task-specs-screen/diagrams/coverage
#[test]
fn a_delivery_says_how_many_scenarios_of_each_component_are_validated() {
    let state = delivered(covered());
    let table = |lang, label: &str| node(&drawn(&state, lang, "card:i-3"), "summary").blocks.iter().find_map(|block| match block {
        MapBlock::Table { label: found, rows } if found == label => Some(rows.clone()),
        _ => None,
    }).unwrap();
    assert_eq!(table(Lang::En, "Coverage"), [
        vec!["Component", "passed", "out of date", "not verified", "manual"], vec!["billing", "3", "1", "1", "0"], vec!["ledger", "2", "0", "0", "1"],
    ]);
    assert_eq!(table(Lang::Es, "Cobertura")[0], ["Componente", "pasados", "caducados", "sin verificar", "manuales"]);
    let map = drawn(&state, Lang::En, "card:i-3");
    assert!(facts(node(&map, "component:billing")).contains(&("Coverage", "3 passed, 1 out of date, 1 not verified of 5 scenarios")));
    let map = drawn(&state, Lang::Es, "card:i-3");
    assert!(facts(node(&map, "component:ledger")).contains(&("Cobertura", "2 pasados, 1 manual de 3 escenarios")));
}

// spec: task-specs-screen/diagrams/coverage-only-delivered
#[test]
fn a_plan_does_not_say_its_coverage() {
    for (state, key) in [
        (planned_with(proposal(Some(covered()))), "card:i-1"),
        (approved_with(Some(covered())), "task_specs:t-1"),
        (changing_to(covered(), Lang::En), "card:i-2"),
    ] {
        let shown = serde_json::to_string(&drawn(&state, Lang::En, key)).unwrap();
        assert!(!shown.contains("Coverage"), "{shown}");
    }
}

fn judgment(title: &str, asked: ReopenedCheck) -> ReopenedJudgment {
    ReopenedJudgment { reference: String::new(), title: title.into(), asked }
}

fn with_impact(tests: &[&str], judgments: Vec<ReopenedJudgment>) -> ProbataMap {
    ProbataMap { impact: Some(ProbataImpact::Reopens { tests: tests.iter().map(|test| (*test).to_owned()).collect(), judgments }), ..read() }
}

fn method(name: &str, by_person: bool, on: Option<&str>) -> ReopenedCheck {
    ReopenedCheck::Method { method: name.into(), by_person, on: on.map(str::to_owned) }
}

// spec: task-specs-screen/diagrams/impact
#[test]
fn the_summary_says_what_the_change_validates_again() {
    let opened = || with_impact(&["tests/refund_test.rs", "tests/order_test.rs"], vec![
        judgment("Refunds", ReopenedCheck::Composition),
        judgment("Refund in full", method("tone", false, None)),
        judgment("Part of an order", method("look", true, None)),
    ]);
    for map in [
        built(opened(), Lang::En),
        drawn(&changing_to(opened(), Lang::En), Lang::En, "card:i-2"),
        drawn(&delivered(opened()), Lang::En, "card:i-3"),
    ] {
        let impact = diagram(node(&map, "summary"), IMPACT);
        assert_eq!(arrows(&impact), [
            ("This change", "", "Tests"),
            ("Tests", "", "tests/refund_test.rs"),
            ("Tests", "", "tests/order_test.rs"),
            ("This change", "", "Specs to review against their scenarios"),
            ("Specs to review against their scenarios", "", "Refunds"),
            ("This change", "", "Judgments of an agent"),
            ("Judgments of an agent", "", "Refund in full · tone"),
            ("This change", "", "Judgments of a person"),
            ("Judgments of a person", "", "Part of an order · look"),
        ]);
        assert_eq!(impact.list.len(), impact.boxes.len());
    }
}

#[test]
fn a_convention_judged_again_on_a_rule_names_both() {
    let map = built(with_impact(&[], vec![judgment("Logged", method("read", false, Some("Refund in full")))]), Lang::En);
    assert_eq!(diagram(node(&map, "summary"), IMPACT).boxes, ["This change", "Judgments of an agent", "Logged · read · on “Refund in full”"]);
}

// spec: task-specs-screen/diagrams/impact-part
#[test]
fn the_impact_names_only_the_kinds_the_change_reopens() {
    let map = built(with_impact(&["tests/refund_test.rs"], vec![]), Lang::En);
    assert_eq!(diagram(node(&map, "summary"), IMPACT).boxes, ["This change", "Tests", "tests/refund_test.rs"]);
}

// spec: task-specs-screen/diagrams/impact-none
#[test]
fn a_change_that_reopens_nothing_says_so() {
    for (lang, said, title) in [(Lang::En, "This change reopens no validation", IMPACT), (Lang::Es, "Este cambio no obliga a validar nada otra vez", "Lo que hay que validar otra vez")] {
        let map = built(with_impact(&[], vec![]), lang);
        assert!(node(&map, "summary").blocks.iter().any(|block| matches!(block, MapBlock::Text { text, .. } if text == said)));
        assert!(diagrams(&map).iter().all(|(found, _)| *found != title));
    }
}

// spec: task-specs-screen/diagrams/impact-unread
#[test]
fn an_impact_probata_could_not_read_is_never_shown_as_empty() {
    let map = built(ProbataMap { impact: Some(ProbataImpact::Unread), ..read() }, Lang::En);
    let warned = |block: &MapBlock| matches!(block, MapBlock::Notice { text, tone: Tone::Warning, .. } if text == "Probata could not say what this change validates again");
    assert_eq!(node(&map, "summary").blocks.iter().filter(|block| warned(block)).count(), 1);
    let whole = built(read(), Lang::En);
    let rest = |map: &SpecMap| map.nodes.iter().map(|node| (node.id.clone(), node.blocks.iter().filter(|block| !warned(block)).cloned().collect::<Vec<_>>())).collect::<Vec<_>>();
    assert_eq!(rest(&map), rest(&whole));
}

// spec: task-specs-screen/diagrams/removed-machine
#[test]
fn a_state_machine_the_plan_removes_is_still_drawn_whole() {
    let gone = |mut event: Value| { event["change"] = json!("removed"); event };
    let mut machine = order(vec![gone(pay()), gone(refund())]);
    machine["change"] = json!("removed");
    let mut views = rules();
    views.push(machine);
    let map = built(billing_with(views, json!({ "removed": 2 })), Lang::En);
    let node = node(&map, "machine:billing/Order");
    let mark = node.mark.as_ref().unwrap();
    assert_eq!((mark.symbol.as_str(), mark.word.as_str()), ("−", "removed"));
    let machine = diagram(node, MACHINE);
    assert_eq!(machine.boxes, ["placed", "paid", "refunded"]);
    assert_eq!(arrows(&machine)[1..3], [("placed", "− pay · removed", "paid"), ("paid", "− refund [money is left] · removed", "refunded")]);
    for name in ["pay", "refund"] {
        assert_eq!(event(&map, name).mark.as_ref().unwrap().word, "removed");
    }
}

// spec: task-specs-screen/diagrams/signs-in-titles
#[test]
fn a_title_with_signs_the_diagrams_use_is_written_with_their_codes() {
    let title = "Refund \"in full\" [EUR] | 100 %; end -> {a} & (b)";
    let mut views = rules();
    views.push(rule("billing/partial/signs", title, "new"));
    let map = built(billing_with(views, json!({})), Lang::En);
    let tree = diagram(node(&map, "component:billing"), TREE);
    let said = format!("+ {title} · new");
    assert!(tree.boxes.contains(&said), "{:?}", tree.boxes);
    assert!(tree.list.contains(&format!("  └ {said}")), "{:?}", tree.list);
}

// spec: task-specs-screen/diagrams/kept-with-the-task
#[test]
fn the_diagrams_are_drawn_from_what_the_task_kept() {
    let waiting = built(read(), Lang::En);
    let kept: ProbataMap = serde_json::from_value(serde_json::to_value(read()).unwrap()).unwrap();
    let mut ended = approved_with(Some(kept));
    ended.tasks.get_mut(&"t-1".into()).unwrap().state = TaskState::Done;
    let ended = drawn(&ended, Lang::En, "task_specs:t-1");
    assert_eq!(diagrams(&waiting).len(), 4);
    for id in ["summary", "component:billing", "machine:billing/Order"] {
        let of = |map: &SpecMap| node(map, id).blocks.iter().filter(|block| matches!(block, MapBlock::Diagram { .. })).cloned().collect::<Vec<_>>();
        assert_eq!(of(&waiting), of(&ended), "{id}");
    }
}

// spec: task-specs-screen/diagrams/stored-before
#[test]
fn a_map_kept_before_the_diagrams_shows_those_it_has_data_for() {
    let stored = json!({ "views": { "schema": "probata.views/0", "views": rules(), "components": [component("billing", &["ledger"], json!([]))],
        "against": { "counts": { "rules": { "new": 2 }, "events": { "new": 0 }, "decisions": {} }, "reopens": { "tests": [], "judgements": [] } } } });
    let map = built(serde_json::from_value(stored).unwrap(), Lang::En);
    let billing = node(&map, "component:billing");
    assert_eq!(diagram(billing, TREE).boxes.len(), 9);
    assert_eq!(arrows(&diagram(billing, LINKS)), [("billing", "depends on", "ledger")]);
    assert!(map.nodes.iter().all(|node| node.kind != MapKind::Machine));
    assert!(node(&map, "summary").blocks.iter().all(|block| !matches!(block, MapBlock::Notice { .. } | MapBlock::Text { .. })));
}
