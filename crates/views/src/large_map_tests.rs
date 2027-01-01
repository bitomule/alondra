//! The map of a very large change of specs: a thousand scenarios of three components moved to
//! twenty new ones with forty decisions in 158 files, one changed, one new and one removed.
use super::probata_map_tests::{delivered_with, probata_dirs, view};
use super::spec_map_tests::{node, planned_with, the_map};
use super::*;
use alondra_domain_model::specs;
use alondra_domain_model::{ProbataFile, ProbataMap, ReadIndex, SpecCheck, SpecContent, SpecFiles};
use serde_json::{Value, json};

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const MOVED: usize = 1000;
const SPECS: usize = 90;
const MOVED_DECISIONS: usize = 40;
const FILES: usize = 158;
const BUDGET: usize = 744 * 1024;
/// The moved scenario whose spec was not the one it is in now.
const ALONE: usize = 999;
const CHANGED: &str = "quiet/pull-requests/quiet";
const ADDED: &str = "quiet/pull-requests/a-new-one";
const REMOVED: &str = "quiet/pull-requests/an-old-one";
const DECISIONS_NOTICE: &str = "The text of the decisions that are unchanged or only moved is the same and is not shown";
const NOTICE: &str = "The steps of the scenarios that are unchanged or only moved are the same and are not shown";

/// As long as the titles of this repository's scenarios are on average, 55 bytes.
fn title(n: usize) -> String {
    format!("{:<55}", format!("What the person sees when case {n} happens to the task")).trim_end().to_owned()
}

fn moved_ref(n: usize) -> String {
    format!("part-{:02}/subject-{:02}/case-{n:04}-is-kept-as-it", n % SPECS % 20, n % SPECS)
}

fn rule(reference: &str, parent: Option<&str>, title: &str, change: &str) -> Value {
    let (_, id) = reference.rsplit_once('/').unwrap();
    let component = reference.split('/').next().unwrap();
    let file = parent.unwrap_or(reference).rsplit('/').next().unwrap();
    json!({ "view": "rule", "ref": reference, "id": id, "component": component, "title": title, "parent": parent, "rests_on": [], "background": [], "given": [], "examples": null, "properties": {}, "change": change, "source": { "file": format!("specs/{component}/{file}.feature"), "line": 3 } })
}

fn scenario(reference: &str, title: &str, change: &str, then: &str) -> Value {
    let mut found = rule(reference, Some(reference.rsplit_once('/').unwrap().0), title, change);
    found["given"] = json!([{ "text": "a task with a pull request that waits for its checks" }]);
    found["properties"] = json!({ "when": "Alondra reads GitHub", "then": then, "verify": "unit" });
    found
}

fn moved(n: usize) -> Value {
    let reference = moved_ref(n);
    let mut found = scenario(&reference, &title(n), "moved", "the task says what it waits for");
    found["was"] = json!({ "ref": format!("task-flow/{}/case-{n:04}-is-kept-as-it", if n == ALONE { "another-subject".into() } else { format!("subject-{:02}", n % SPECS) }) });
    found["rests_on"] = json!(["quiet/a-decision"]);
    found["source"]["line"] = json!(1000 + n);
    found["examples"] = json!({ "columns": ["state"], "rows": [["waiting"], ["merged"]] });
    found
}

fn rules() -> Vec<Value> {
    let mut rules: Vec<Value> = (0..SPECS).map(|spec| {
        let reference = moved_ref(spec);
        let (parent, _) = reference.rsplit_once('/').unwrap();
        let mut found = rule(parent, None, &format!("What subject {spec} promises to the person"), "moved");
        found["was"] = json!({ "ref": format!("task-flow/subject-{spec:02}") });
        found["rests_on"] = json!(["quiet/a-decision"]);
        found
    }).collect();
    rules.extend((0..MOVED).map(moved));
    rules.push(rule("quiet/pull-requests", None, "Quiet pull requests are read less often", "unchanged"));
    let mut changed = scenario(CHANGED, "Quiet pull requests", "changed", "it is read every 5 minutes");
    changed["was"] = json!({ "properties": { "given": "a task with a pull request that waits for its checks", "when": "Alondra reads GitHub", "then": "it is read every minute" } });
    rules.push(changed);
    rules.push(scenario(ADDED, "A new one", "new", "it is read at once"));
    rules.push(scenario(REMOVED, "An old one", "removed", "it is never read"));
    rules
}

fn reason() -> String {
    format!("{}It ends here.", "Why it was decided so. ".repeat(240))
}

/// A decision of 5.5 KB, as long as the ones of this repository are.
fn decision(reference: &str, title: &str, change: &str) -> Value {
    let (component, id) = reference.split_once('/').unwrap();
    json!({ "view": "decision", "ref": reference, "component": component, "id": id, "status": "accepted", "title": title, "body": reason(), "rested_on_by": [CHANGED], "change": change,
        "source": { "file": format!("specs/{component}/adr/{id}.md"), "line": 1 } })
}

fn decisions() -> Vec<Value> {
    let mut decisions: Vec<Value> = (0..MOVED_DECISIONS).map(|n| {
        let mut found = decision(&format!("part-{:02}/decision-{n:02}", n % 20), &format!("What was decided about subject {n}"), "moved");
        found["was"] = json!({ "ref": format!("task-flow/decision-{n:02}") });
        found
    }).collect();
    decisions.push(decision("quiet/a-decision", "A wait is only kept by the domain", "unchanged"));
    decisions.push(decision("quiet/a-new-decision", "Quiet pull requests are read less often", "new"));
    decisions
}

fn files() -> Vec<ProbataFile> {
    let body = "  Scenario: a case of the subject\n    Then it holds\n".repeat(12);
    (0..FILES).map(|n| ProbataFile {
        path: format!("specs/part-{:02}/subject-{n:03}.feature", n % 20),
        before: Some(format!("@spec:task-flow.subject-{n}\nFeature: Subject {n}\n{body}")),
        text: Some(format!("@spec:part-{:02}.subject-{n}\nFeature: Subject {n}\n{body}", n % 20)),
    }).collect()
}

fn large(rules: Vec<Value>, files: Vec<ProbataFile>) -> ProbataMap {
    let mut components: Vec<String> = (0..20).map(|n| format!("part-{n:02}")).collect();
    components.push("quiet".into());
    ProbataMap {
        views: json!({
            "schema": "probata.views/0",
            "components": components.iter().map(|id| json!({ "id": id, "depends": [], "change": "new" })).collect::<Vec<_>>(),
            "views": rules.into_iter().chain(decisions()).collect::<Vec<_>>(),
            "against": { "counts": { "rules": { "new": 1, "changed": 1, "moved": MOVED + SPECS, "renamed": 0, "removed": 1, "unchanged": 1 }, "decisions": { "new": 1, "changed": 0, "moved": MOVED_DECISIONS, "removed": 0, "unchanged": 1 } } },
        }),
        graph: vec![],
        assets: vec![],
        files,
        rest: vec![],
        ..ProbataMap::default()
    }
}

fn waiting(map: ProbataMap) -> DomainState {
    let path = "specs/quiet/pull-requests.feature".to_owned();
    let files: SpecFiles = [(path.clone(), Some(SpecContent::Text("Feature: Quiet\n".into())))].into();
    let check = SpecCheck { mode: specs::SpecMode::Committed, before: [(path, None)].into(), dirs: probata_dirs(), probata: Some(map.into()), ..SpecCheck::default() };
    planned_with((files, check))
}

fn of_the_plan() -> DomainState {
    waiting(large(rules(), files()))
}

const EDITOR: &str = "probata_map,spec_editor";

fn drawn(state: &DomainState, lang: Lang) -> SpecMap {
    the_map(&view(state, lang, "card:i-1", "probata_map"))
}

fn drawn_to_edit(state: &DomainState, lang: Lang) -> SpecMap {
    the_map(&view(state, lang, "card:i-1", EDITOR))
}

fn edits(actions: &[Action]) -> Vec<(&str, Option<&str>)> {
    actions.iter().filter(|action| matches!(action.key.as_deref(), Some("e" | "a" | "R" | "x"))).map(|action| (action.label.as_str(), action.key.as_deref())).collect()
}

/// A plan whose new scenario makes its map, whole and with its actions to edit, `padding` bytes
/// longer than with none.
fn padded(padding: usize) -> DomainState {
    let added = scenario(ADDED, "A new one", "new", &"a".repeat(padding));
    let mut same = moved(0);
    same["change"] = json!("unchanged");
    let rules = vec![rule("part-00/subject-00", None, "A subject", "unchanged"), same, rule("quiet/pull-requests", None, "Quiet", "unchanged"), added];
    waiting(large(rules, vec![]))
}

/// The padding that makes the whole map take exactly the limit.
fn at_the_limit() -> usize {
    let base = 1000;
    base + MAP_BYTES - size(&drawn_to_edit(&padded(base), Lang::En))
}

fn facts(node: &MapNode) -> Vec<(&str, &str)> {
    node.blocks.iter().filter_map(|block| match block { MapBlock::Facts { items } => Some(items), _ => None }).flatten().map(|fact| (fact.label.as_str(), fact.value.as_str())).collect()
}

fn has_steps(node: &MapNode) -> bool {
    node.blocks.iter().any(|block| matches!(block, MapBlock::Steps { .. } | MapBlock::Table { .. } | MapBlock::Diagram { .. }))
}

fn size(map: &SpecMap) -> usize {
    serde_json::to_vec(map).unwrap().len()
}

fn word(node: &MapNode) -> Option<&str> {
    node.mark.as_ref().map(|mark| mark.word.as_str())
}

// spec: task-specs-screen/large-maps/opens-on-every-client
#[test]
fn the_specs_of_a_very_large_change_open_on_every_client() {
    let state = of_the_plan();
    let index = ReadIndex::build(&state);
    let live = LiveSnapshot::default();
    for (client, transport) in [(Client::Tui, Transport::Loopback), (Client::Mac, Transport::Loopback), (Client::Ios, Transport::Relay)] {
        let mut view = build("task_specs:t-1", RenderContext { domain: &state, index: &index, live: &live, client, lang: Lang::En, transport, cursor: "", rendered_at: "" }).unwrap();
        ClientCapabilities::parse("probata_map").unwrap().adapt_view(&mut view, Lang::En);
        let bytes = serde_json::to_vec(&view).unwrap().len();
        assert!(bytes <= BUDGET, "{client:?}: {bytes} bytes");
        let map = the_map(&view);
        for n in 0..MOVED {
            let found = node(&map, &format!("scenario:{}", moved_ref(n)));
            assert_eq!((found.title.as_str(), word(found)), (title(n).as_str(), Some("moved")));
        }
        for (reference, title, change) in [(CHANGED, "Quiet pull requests", "changed"), (ADDED, "A new one", "new"), (REMOVED, "An old one", "removed")] {
            let found = node(&map, &format!("scenario:{reference}"));
            assert_eq!((found.title.as_str(), word(found)), (title, Some(change)));
        }
    }
}

// spec: task-specs-screen/large-maps/what-is-shortened
#[test]
fn what_stays_the_same_keeps_its_title_and_where_it_was() {
    let map = drawn(&of_the_plan(), Lang::En);
    let found = node(&map, &format!("scenario:{}", moved_ref(7)));
    assert_eq!((found.title.as_str(), found.mark.as_ref().map(|mark| (mark.symbol.as_str(), mark.word.as_str()))), (title(7).as_str(), Some(("~", "moved"))));
    assert!(found.blocks.is_empty() && found.diff.is_none(), "its spec says where both were: {found:?}");
    let alone = node(&map, &format!("scenario:{}", moved_ref(ALONE)));
    assert_eq!(facts(alone), [("Before", "task-flow/another-subject/case-0999-is-kept-as-it")]);
    assert_eq!(alone.blocks.len(), 1, "{alone:?}");

    let spec = node(&map, "spec:part-07/subject-07");
    let notices: Vec<&str> = spec.blocks.iter().filter_map(|block| match block { MapBlock::Notice { text, .. } => Some(text.as_str()), _ => None }).collect();
    assert_eq!(notices, [NOTICE]);
    assert_eq!(facts(spec), [("Before", "task-flow/subject-07"), ("Reference", "part-07/subject-07")]);
    assert!(spec.diff.is_none());
    for found in [spec, node(&map, "component:part-07")] {
        assert!(found.blocks.iter().all(|block| !matches!(block, MapBlock::Lines { .. })), "{found:?}");
    }
    assert!(map.nodes.iter().any(|node| node.parent.as_deref() == Some("spec:part-07/subject-07")));
    let file = node(&map, "file:specs/part-07/subject-007.feature");
    assert_eq!(file.parent.as_deref(), Some("files"), "{file:?}");
}

// spec: task-specs-screen/large-maps/a-large-map-draws-the-components-once-in-its-summary
#[test]
fn a_large_map_draws_the_components_once_in_its_summary() {
    let mut plan = large(rules(), files());
    let on = |n: usize| format!("part-{:02}", (n + 1) % 20);
    for n in 0..20 {
        plan.views["components"][n]["depends"] = json!([on(n)]);
        plan.views["components"][n]["was"] = json!({ "depends": [] });
    }
    let map = drawn(&waiting(plan), Lang::En);
    let diagrams = |id: &str| -> Vec<(String, Vec<String>)> {
        node(&map, id).blocks.iter().filter_map(|block| match block { MapBlock::Diagram { title, list, .. } => Some((title.clone(), list.clone())), _ => None }).collect()
    };
    let summary = diagrams("summary");
    assert_eq!(summary.iter().map(|(title, _)| title.as_str()).collect::<Vec<_>>(), ["Dependencies", "Components and what they ask of each other"]);
    for n in 0..20 {
        let id = format!("part-{n:02}");
        for (title, list) in &summary {
            assert!(list.iter().any(|line| line.contains(&format!("{id} → {}", on(n)))), "{title} lacks the arrow of {id}: {list:?}");
        }
        assert_eq!(diagrams(&format!("component:{id}")), []);
        assert_eq!(facts(node(&map, &format!("component:{id}"))), [("Depends on", on(n).as_str())]);
    }
}

// spec: task-specs-screen/large-maps/decisions-that-stay-the-same
#[test]
fn a_decision_that_stays_the_same_keeps_its_title_and_where_it_was() {
    let map = drawn(&of_the_plan(), Lang::En);
    let moved = node(&map, "decision:part-07/decision-07");
    assert_eq!((moved.title.as_str(), word(moved)), ("What was decided about subject 7", Some("moved")));
    assert_eq!(facts(moved), [("Before", "task-flow/decision-07"), ("Status", "accepted")]);
    let same = node(&map, "decision:quiet/a-decision");
    assert_eq!((word(same), facts(same)), (Some("unchanged"), vec![("Status", "accepted")]));
    for found in [moved, same] {
        assert!(found.blocks.iter().all(|block| matches!(block, MapBlock::Facts { .. })), "{found:?}");
    }
    let new = node(&map, "decision:quiet/a-new-decision");
    assert!(new.blocks.iter().any(|block| matches!(block, MapBlock::Text { text, .. } if *text == reason())), "{new:?}");
    for (lang, notice) in [(Lang::En, DECISIONS_NOTICE), (Lang::Es, "El texto de las decisiones que no cambian o solo se mueven es el mismo y no se muestra")] {
        let map = drawn(&of_the_plan(), lang);
        let said = map.nodes.iter().flat_map(|node| node.blocks.iter().map(move |block| (node.id.as_str(), block))).filter(|(_, block)| matches!(block, MapBlock::Notice { text, .. } if text == notice)).map(|(id, _)| id).collect::<Vec<_>>();
        assert_eq!(said, ["decisions"]);
    }
}

// spec: task-specs-screen/large-maps/one-action-for-what-stays-the-same
#[test]
fn what_stays_the_same_does_not_repeat_the_action_that_asks_for_a_change() {
    let own = [("quiet/a-new-subject", "new"), ("quiet/a-changed-subject", "changed")];
    let mut rules = rules();
    rules.extend(own.map(|(reference, change)| rule(reference, None, "A subject", change)));
    let mut map = large(rules, files());
    map.rest = vec![specs::RestComponent { id: "untouched".into(), specs: vec![] }];
    let map = drawn(&waiting(map), Lang::En);
    let asks = |actions: &[Action]| actions.iter().filter(|action| action.label == "Request a change" && action.key.as_deref() == Some("c")).count();
    assert_eq!(asks(&map.actions), 1);
    for node in &map.nodes {
        let stays = match node.kind {
            MapKind::File => true,
            MapKind::Spec => !own.iter().any(|(reference, _)| node.id == format!("spec:{reference}")),
            MapKind::Scenario | MapKind::Decision => matches!(word(node), Some("moved" | "unchanged")),
            _ => node.id == "component:untouched",
        };
        assert_eq!(asks(&node.actions), usize::from(!stays), "{}", node.id);
    }
    for id in ["component:untouched", "spec:quiet/a-new-subject", "spec:quiet/a-changed-subject"] {
        assert!(map.nodes.iter().any(|node| node.id == id), "{id}");
    }
}

// spec: task-specs-screen/large-maps/spanish-words
#[test]
fn the_notice_of_a_shortened_map_follows_the_users_language() {
    let map = drawn(&of_the_plan(), Lang::Es);
    let spec = node(&map, "spec:part-07/subject-07");
    assert!(spec.blocks.iter().any(|block| matches!(block, MapBlock::Notice { text, .. } if text == "Los pasos de los escenarios que no cambian o solo se mueven son los mismos y no se muestran")), "{spec:?}");
}

/// The scenario `name` as Probata gives it after a move to another engine: its earlier form is how
/// it was written, run by `bazel`.
fn reworded(name: &str, then: &str, runner: &str, rested: Option<&str>) -> Value {
    let mut found = scenario(&format!("quiet/pull-requests/{name}"), name, "changed", "it is read every minute");
    found["rests_on"] = json!(["quiet/a-decision"]);
    found["was"] = json!({ "properties": { "given": "a task with a pull request that waits for its checks", "when": "Alondra reads GitHub", "then": then, "verify": [runner] } });
    if let Some(on) = rested {
        found["was"]["rests_on"] = json!([on]);
    }
    found
}

// spec: task-specs-screen/large-maps/only-the-way-it-is-checked
#[test]
fn a_scenario_that_only_changes_how_it_is_checked_is_shortened() {
    let same = "it is read every minute";
    let mut all = rules();
    all.extend([
        reworded("verified", same, "bazel", None),
        reworded("rests", same, "unit", Some("billing.keep")),
        reworded("both", same, "bazel", Some("billing.keep")),
        reworded("promise", "it is read every hour", "bazel", Some("billing.keep")),
    ]);
    let map = drawn(&waiting(large(all, files())), Lang::En);
    for (name, notice) in [
        ("verified", "Only how it is verified changes: it promises the same"),
        ("rests", "Only what it rests on changes: it promises the same"),
        ("both", "Only how it is verified and what it rests on change: it promises the same"),
    ] {
        let found = node(&map, &format!("scenario:quiet/pull-requests/{name}"));
        assert_eq!(word(found), Some("changed"));
        assert!(matches!(&found.blocks[..], [MapBlock::Notice { text, .. }] if text == notice), "{name}: {found:?}");
    }
    let whole = node(&map, "scenario:quiet/pull-requests/promise");
    assert!(has_steps(whole) && serde_json::to_string(&whole.blocks).unwrap().contains("it is read every hour"), "{whole:?}");
}

/// The scenario "Quiet pull requests are remembered" as Probata gives it when only what `was` holds
/// was another before.
fn remembered(change: &str, was: Value) -> Value {
    let mut found = scenario("quiet/pull-requests/remembered", "Quiet pull requests are remembered", change, "it is read every hour");
    found["examples"] = json!({ "columns": ["state"], "rows": [["waiting"], ["merged"]] });
    found["properties"]["criteria"] = json!(["the reader sees when it was read"]);
    found["properties"]["evidence"] = json!(["specs/quiet/read.png"]);
    found["was"] = was;
    found
}

// spec: task-specs-screen/large-maps/a-scenario-that-changes-in-any-part-of-what-it-promises-is-shown-whole
#[test]
fn a_scenario_that_changes_in_any_part_of_what_it_promises_is_shown_whole() {
    let before = |part: &str, value: Value| {
        let mut old = json!({
            "given": "a task with a pull request that waits for its checks", "when": "Alondra reads GitHub", "then": "it is read every hour", "verify": "unit",
            "examples": "| state |\n| waiting |\n| merged |", "criteria": ["the reader sees when it was read"], "evidence": ["specs/quiet/read.png"],
        });
        old[part] = value;
        json!({ "properties": old })
    };
    for (part, change, was) in [
        ("title", "renamed", json!({ "title": "Quiet pull requests are kept" })),
        ("title", "changed", json!({ "title": "Quiet pull requests are kept" })),
        ("steps", "changed", before("then", json!("it is read every minute"))),
        ("examples", "changed", before("examples", json!("| state |\n| waiting |"))),
        ("criteria", "changed", before("criteria", json!(["the reader sees nothing"]))),
        ("evidence", "changed", before("evidence", json!(["specs/quiet/older.png"]))),
    ] {
        let found = remembered(change, was);
        let mut all = rules();
        all.push(found.clone());
        let short = drawn(&waiting(large(all, files())), Lang::En);
        assert!(!has_steps(node(&short, &format!("scenario:{}", moved_ref(0)))), "the map is shortened");
        let whole = drawn(&waiting(large(vec![rule("part-00/subject-00", None, "A subject", "moved"), moved(0), rule("quiet/pull-requests", None, "Quiet", "unchanged"), found], vec![])), Lang::En);
        assert!(has_steps(node(&whole, &format!("scenario:{}", moved_ref(0)))), "the map is whole");
        let [shown, wanted] = [&short, &whole].map(|map| node(map, "scenario:quiet/pull-requests/remembered"));
        assert_eq!((shown.title.as_str(), &shown.mark, &shown.blocks), (wanted.title.as_str(), &wanted.mark, &wanted.blocks), "{part}, {change}");
        assert!(shown.blocks.iter().any(|block| matches!(block, MapBlock::Steps { .. })) && shown.blocks.iter().any(|block| matches!(block, MapBlock::Table { .. })), "{part}: {shown:?}");
        assert!(!serde_json::to_string(&shown.blocks).unwrap().contains("it promises the same"), "{part}: {shown:?}");
    }
}

// spec: task-specs-screen/large-maps/files-the-specs-already-say
#[test]
fn a_large_map_does_not_repeat_the_lines_of_the_spec_files() {
    let mut all = files();
    all.extend((0..844).map(|n| ProbataFile { path: format!("specs/ledger/quiet/scenarios/{n}.toml"), before: Some("passed = true\n".into()), text: None }));
    let map = drawn(&waiting(large(rules(), all)), Lang::En);
    let changed = node(&map, "file:specs/part-07/subject-007.feature");
    assert!(changed.diff.is_none() && matches!(&changed.blocks[..], [MapBlock::Notice { text, .. }] if text == "Its specs and scenarios say what changes"), "{changed:?}");
    assert_eq!(node(&map, "files:records").title, "844 records of validation are removed");
    assert!(map.nodes.iter().all(|node| !node.id.starts_with("file:specs/ledger/")));
    let decided = node(&map, "decision:quiet/a-new-decision");
    assert!(decided.blocks.iter().any(|block| matches!(block, MapBlock::Text { .. })) && !decided.blocks.iter().any(|block| matches!(block, MapBlock::Lines { .. })), "{decided:?}");
}

// spec: task-specs-screen/large-maps/too-large-goes-on-in-parts
#[test]
fn a_change_whose_map_does_not_fit_even_shortened_opens_in_parts() {
    let added: Vec<Value> = (0..1500).map(|n| scenario(&format!("quiet/pull-requests/case-{n}"), &title(n), "new", &"it is read at once ".repeat(20))).collect();
    let mut all = vec![rule("quiet/pull-requests", None, "Quiet", "unchanged")];
    all.extend(added);
    let parts = alondra_view_model::parts::divide(view(&waiting(large(all, vec![])), Lang::En, "card:i-1", "probata_map"), BUDGET, Lang::En);
    assert!(parts.len() > 1);
    let mut shown = std::collections::BTreeSet::new();
    for part in &parts {
        assert!(alondra_view_model::parts::weight(part) <= BUDGET);
        shown.extend(the_map(part).nodes.iter().filter(|node| node.id.contains("/case-") && has_steps(node)).map(|node| node.id.clone()));
    }
    assert_eq!(shown.len(), 1500);
}

// spec: task-specs-screen/large-maps/changes-stay-whole
#[test]
fn what_changes_is_never_shortened() {
    let map = drawn(&of_the_plan(), Lang::En);
    for (reference, wanted) in [
        (CHANGED, &["it is read every minute", "it is read every 5 minutes", "Alondra reads GitHub"][..]),
        (ADDED, &["a task with a pull request that waits for its checks", "Alondra reads GitHub", "it is read at once"][..]),
        (REMOVED, &["it is never read"][..]),
    ] {
        let text = serde_json::to_string(&node(&map, &format!("scenario:{reference}")).blocks).unwrap();
        assert!(wanted.iter().all(|wanted| text.contains(wanted)), "{reference}: {text}");
    }
    let counts = format!("Specs and scenarios: 1 new, 1 changed, {} moved, 1 removed", MOVED + SPECS);
    assert!(map.summary.starts_with(&counts), "{}", map.summary);
}

// spec: task-specs-screen/large-maps/small-maps-stay-whole
#[test]
fn only_a_map_over_the_limit_is_shortened() {
    let exact = at_the_limit();
    for (padding, bytes, shown) in [(exact, MAP_BYTES, true), (exact + 1, MAP_BYTES + 1, false)] {
        let map = drawn_to_edit(&padded(padding), Lang::En);
        assert_eq!(has_steps(node(&map, &format!("scenario:{}", moved_ref(0)))), shown, "a map of {bytes} bytes");
        if shown {
            assert_eq!(size(&map), bytes);
        }
    }
}

// spec: task-specs-screen/large-maps/small-maps-stay-whole
#[test]
fn the_limit_counts_the_client_whose_map_takes_the_most() {
    let change = alondra_domain_model::RequestedChange { id: "r-1".into(), element: format!("scenario:{ADDED}"), title: "A new one".into(), text: "Read it later".into(), user_id: "u".into(), at: 1, orphaned: false };
    let mut state = of_the_plan();
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.requested.0 = vec![change];
    let index = ReadIndex::build(&state);
    let live = LiveSnapshot::default();
    let map = large(rules(), files());
    for lang in [Lang::En, Lang::Es] {
        let drawn = [Client::Ios, Client::Mac, Client::Tui].map(|client| {
            let mut view = build("task_specs:t-1", RenderContext { domain: &state, index: &index, live: &live, client, lang, transport: Transport::Loopback, cursor: "", rendered_at: "" }).unwrap();
            ClientCapabilities::parse("probata_map").unwrap().adapt_view(&mut view, lang);
            the_map(&view).summary.len()
        });
        assert!(drawn[0] < drawn[2], "the terminal also says which key sends: {drawn:?}");
        let task = &state.tasks[&"t-1".into()];
        let counted = super::specs::waiting_map_bytes(task, &map, lang);
        let stage = if lang == Lang::En { "Plan waiting for approval" } else { "Plan por aprobar" };
        for client in [Client::Ios, Client::Mac, Client::Tui] {
            let requests = Some(spec_requests::Requests { task, client });
            let shown = probata_map::build(probata_map::Origin { map: &map, stage: stage.into(), warning: None, summary: None, summary_actions: vec![], requests, edit: None }, lang);
            assert!(counted >= size(&shown), "{client:?} {lang:?}: {counted} counted, {} shown", size(&shown));
        }
    }
}

// spec: task-specs-screen/large-maps/delivery
#[test]
fn the_delivery_of_a_very_large_change_opens_too() {
    let failed = moved_ref(3);
    let mut map = large(rules(), files());
    map.commit = Some(HEAD.into());
    map.graph = map.rules().map(|rule| {
        let reference = rule["ref"].as_str().unwrap().to_owned();
        let state = if reference == failed { "failed" } else { "passed" };
        json!({ "ref": reference, "change": "moved", "state": state, "why": if state == "failed" { vec!["the test failed"] } else { vec![] },
            "tests": [format!("crates/daemon-server/src/{reference}_tests.rs")],
            "implementation_files": (0..5).map(|n| format!("crates/daemon-server/src/module_{n}/{reference}.rs")).collect::<Vec<_>>() })
    }).collect();
    let view = view(&delivered_with(Some(map)), Lang::En, "card:i-3", "probata_map");
    let bytes = serde_json::to_vec(&view).unwrap().len();
    assert!(bytes <= BUDGET, "{bytes} bytes");
    let shown = the_map(&view);
    for n in 0..MOVED {
        let reference = moved_ref(n);
        let found = node(&shown, &format!("scenario:{reference}"));
        assert!(found.state.is_some(), "{found:?}");
        let text = serde_json::to_string(&found.blocks).unwrap();
        assert_eq!((text.contains("_tests.rs"), text.contains("module_4"), text.contains("the test failed")), (reference == failed, reference == failed, reference == failed), "{reference}: {text}");
    }
}

// spec: task-specs-screen/large-maps/edit-actions-once
#[test]
fn what_stays_the_same_does_not_repeat_the_actions_that_edit() {
    let own = [("quiet/a-new-subject", "new"), ("quiet/a-changed-subject", "changed")].map(|(reference, change)| rule(reference, None, "A subject", change));
    let with = |rules: Vec<Value>| {
        let mut map = large(rules.into_iter().chain(own.clone()).collect(), files());
        map.rest = vec![specs::RestComponent { id: "untouched".into(), specs: vec![specs::KeptSpec { id: "untouched/entries".into(), path: "specs/untouched/entries.feature".into(), title: "Entries".into(), scenarios: 1 }] }];
        drawn_to_edit(&waiting(map), Lang::Es)
    };
    let map = with(rules());
    assert_eq!(edits(&map.actions), [("Editar", Some("e")), ("Añadir", Some("a")), ("Renombrar", Some("R")), ("Sustituir", Some("R")), ("Quitar", Some("x"))]);
    let few = [rule(moved_ref(0).rsplit_once('/').unwrap().0, None, "A subject", "moved"), moved(0)];
    let whole = with(rules().into_iter().skip(SPECS + MOVED).chain(few).collect());
    assert!(has_steps(node(&whole, &format!("scenario:{}", moved_ref(0)))), "a map shown whole");
    for found in &map.nodes {
        let stays = match found.kind {
            MapKind::File => true,
            MapKind::Spec | MapKind::Scenario | MapKind::Decision => found.id == "spec:quiet/pull-requests" || word(found).is_some_and(|word| word.starts_with("movid") || word == "sin cambios"),
            _ => found.id == "component:untouched",
        };
        assert_eq!(found.shortened.is_some(), stays, "{}", found.id);
        if stays {
            assert!(edits(&found.actions).is_empty(), "{}", found.id);
        } else if let Some(same) = whole.nodes.iter().find(|same| same.id == found.id) {
            assert_eq!(edits(&found.actions), edits(&same.actions), "{}", found.id);
        }
    }
    for (id, path, line) in [
        (format!("scenario:{}", moved_ref(7)), "specs/part-07/subject-07.feature", 1007),
        ("spec:part-07/subject-07".into(), "specs/part-07/subject-07.feature", 3),
        ("decision:part-07/decision-07".into(), "specs/part-07/adr/decision-07.md", 1),
        ("file:specs/part-07/subject-007.feature".into(), "specs/part-07/subject-007.feature", 1),
        ("component:untouched".into(), "specs/untouched/entries.feature", 1),
    ] {
        assert_eq!(map.place(node(&map, &id)), Some((path.to_owned(), line).into()), "{id}");
    }
}

// spec: task-specs-screen/large-maps/room-of-the-actions-to-edit
#[test]
fn editing_takes_little_room_in_a_shortened_map() {
    let state = of_the_plan();
    let (editing, reading) = (size(&drawn_to_edit(&state, Lang::En)), size(&drawn(&state, Lang::En)));
    assert!(editing > reading && editing - reading <= 60 * 1024, "{editing} bytes with the editor and {reading} without");
}

// spec: task-specs-screen/large-maps/same-map-with-and-without-the-editor
#[test]
fn the_size_counts_the_actions_to_edit_in_every_client() {
    let exact = at_the_limit();
    assert!(size(&drawn(&padded(exact), Lang::En)) < MAP_BYTES);
    for capabilities in [EDITOR, "probata_map"] {
        let map = the_map(&view(&padded(exact + 1), Lang::En, "card:i-1", capabilities));
        assert!(!has_steps(node(&map, &format!("scenario:{}", moved_ref(0)))), "{capabilities}");
    }
}
