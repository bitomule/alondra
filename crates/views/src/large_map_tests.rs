//! The map of a very large change of specs: a thousand scenarios of three components moved to
//! twenty new ones in 158 files, one changed, one new and one removed.
use super::probata_map_tests::{delivered_with, probata_dirs, view};
use super::spec_map_tests::{node, planned_with, the_map};
use super::*;
use alondra_domain_model::specs;
use alondra_domain_model::{ProbataFile, ProbataMap, ReadIndex, SpecCheck, SpecContent, SpecFiles};
use serde_json::{Value, json};

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const MOVED: usize = 1000;
const SPECS: usize = 90;
const FILES: usize = 158;
const BUDGET: usize = 744 * 1024;
const CHANGED: &str = "quiet/pull-requests/quiet";
const ADDED: &str = "quiet/pull-requests/a-new-one";
const REMOVED: &str = "quiet/pull-requests/an-old-one";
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
    json!({ "view": "rule", "ref": reference, "id": id, "component": component, "title": title, "parent": parent, "rests_on": [], "background": [], "given": [], "examples": null, "properties": {}, "change": change, "source": { "file": format!("specs/{component}/{file}.feature") } })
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
    found["was"] = json!({ "ref": format!("task-flow/subject-{:02}/case-{n:04}-is-kept-as-it", n % SPECS) });
    found["rests_on"] = json!(["quiet/a-decision"]);
    found["examples"] = json!({ "columns": ["state"], "rows": [["waiting"], ["merged"]] });
    found
}

fn rules() -> Vec<Value> {
    let mut rules: Vec<Value> = (0..SPECS).map(|spec| {
        let reference = moved_ref(spec);
        let (parent, _) = reference.rsplit_once('/').unwrap();
        rule(parent, None, &format!("What subject {spec} promises to the person"), "moved")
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
            "views": rules.into_iter().chain([json!({ "view": "decision", "ref": "quiet/a-decision", "component": "quiet", "id": "a-decision", "status": "accepted", "title": "A wait is only kept by the domain", "body": "Why.", "change": "unchanged" })]).collect::<Vec<_>>(),
            "against": { "counts": { "rules": { "new": 1, "changed": 1, "moved": MOVED + SPECS, "renamed": 0, "removed": 1, "unchanged": 1 }, "decisions": { "new": 0, "changed": 0, "removed": 0 } } },
        }),
        graph: vec![],
        assets: vec![],
        files,
        commit: None,
        rest: vec![],
    }
}

fn waiting(map: ProbataMap) -> DomainState {
    let path = "specs/quiet/pull-requests.feature".to_owned();
    let files: SpecFiles = [(path.clone(), Some(SpecContent::Text("Feature: Quiet\n".into())))].into();
    let check = SpecCheck { mode: specs::SpecMode::Committed, before: [(path, None)].into(), dirs: probata_dirs(), probata: Some(Box::new(map)), ..SpecCheck::default() };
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
    actions.iter().filter(|action| matches!(action.key.as_deref(), Some("e" | "R" | "x"))).map(|action| (action.label.as_str(), action.key.as_deref())).collect()
}

/// A plan whose new scenario makes its map, whole and with its actions to edit, `padding` bytes
/// longer than with none.
fn padded(padding: usize) -> DomainState {
    let added = scenario(ADDED, "A new one", "new", &"a".repeat(padding));
    let rules = vec![rule("part-00/subject-00", None, "A subject", "unchanged"), moved(0), rule("quiet/pull-requests", None, "Quiet", "unchanged"), added];
    waiting(large(rules, vec![]))
}

/// The padding that makes the whole map take exactly the limit.
fn at_the_limit() -> usize {
    let base = 1000;
    base + MAP_BYTES - size(&drawn_to_edit(&padded(base), Lang::En))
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

// spec: task-specs-screen/large-maps/opens-on-every-client [unit]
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

// spec: task-specs-screen/large-maps/what-is-shortened [unit]
#[test]
fn what_stays_the_same_keeps_its_title_and_where_it_was() {
    let map = drawn(&of_the_plan(), Lang::En);
    let found = node(&map, &format!("scenario:{}", moved_ref(7)));
    assert_eq!((found.title.as_str(), found.mark.as_ref().map(|mark| (mark.symbol.as_str(), mark.word.as_str()))), (title(7).as_str(), Some(("~", "moved"))));
    let [MapBlock::Facts { items }] = &found.blocks[..] else { panic!("only where it was: {found:?}") };
    assert_eq!(items.iter().map(|fact| (fact.label.as_str(), fact.value.as_str())).collect::<Vec<_>>(), [("Before", "task-flow/subject-07/case-0007-is-kept-as-it")]);
    assert!(!has_steps(found) && found.diff.is_none());

    let spec = node(&map, "spec:part-07/subject-07");
    let notices: Vec<&str> = spec.blocks.iter().filter_map(|block| match block { MapBlock::Notice { text, .. } => Some(text.as_str()), _ => None }).collect();
    assert_eq!(notices, [NOTICE]);
    assert!(spec.diff.is_none());
    assert!(spec.blocks.iter().all(|block| !matches!(block, MapBlock::Lines { label: Some(label), .. } if label == "Scenarios")), "{spec:?}");
    assert!(map.nodes.iter().any(|node| node.parent.as_deref() == Some("spec:part-07/subject-07")));
    let file = node(&map, "file:specs/part-07/subject-007.feature");
    let [MapBlock::Text { text, .. }] = &file.blocks[..] else { panic!("{file:?}") };
    assert!(text.contains("-@spec:task-flow.subject-7\n+@spec:part-07.subject-7\n Feature: Subject 7"), "{text}");
}

// spec: task-specs-screen/large-maps/one-action-for-what-stays-the-same [unit]
#[test]
fn what_stays_the_same_does_not_repeat_the_action_that_asks_for_a_change() {
    let map = drawn(&of_the_plan(), Lang::En);
    let asks = |actions: &[Action]| actions.iter().filter(|action| action.label == "Request a change" && action.key.as_deref() == Some("c")).count();
    assert_eq!(asks(&map.actions), 1);
    let moved: std::collections::BTreeSet<String> = (0..MOVED).map(|n| format!("scenario:{}", moved_ref(n))).collect();
    for node in &map.nodes {
        assert_eq!(asks(&node.actions), usize::from(!moved.contains(&node.id)), "{}", node.id);
    }
}

// spec: task-specs-screen/large-maps/spanish-words [unit]
#[test]
fn the_notice_of_a_shortened_map_follows_the_users_language() {
    let map = drawn(&of_the_plan(), Lang::Es);
    let spec = node(&map, "spec:part-07/subject-07");
    assert!(spec.blocks.iter().any(|block| matches!(block, MapBlock::Notice { text, .. } if text == "Los pasos de los escenarios que no cambian o solo se mueven son los mismos y no se muestran")), "{spec:?}");
}

// spec: task-specs-screen/large-maps/changes-stay-whole [unit]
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

// spec: task-specs-screen/large-maps/small-maps-stay-whole [unit]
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

// spec: task-specs-screen/large-maps/too-large-is-refused [unit]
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
        let counted = Views.probata_map_bytes(task, &map, lang);
        let stage = if lang == Lang::En { "Plan waiting for approval" } else { "Plan por aprobar" };
        for client in [Client::Ios, Client::Mac, Client::Tui] {
            let requests = Some(spec_requests::Requests { task, client });
            let shown = probata_map::build(probata_map::Origin { map: &map, stage: stage.into(), warning: None, summary_actions: vec![], requests, edit: None }, lang);
            assert!(counted >= size(&shown), "{client:?} {lang:?}: {counted} counted, {} shown", size(&shown));
        }
    }
}

// spec: task-specs-screen/large-maps/delivery [unit]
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

// spec: task-specs-screen/large-maps/edit-actions-once [unit]
#[test]
fn what_stays_the_same_does_not_repeat_the_actions_that_edit() {
    let map = drawn_to_edit(&of_the_plan(), Lang::Es);
    assert_eq!(edits(&map.actions), [("Editar", Some("e")), ("Renombrar", Some("R")), ("Quitar", Some("x"))]);
    let moved: std::collections::BTreeSet<String> = (0..MOVED).map(|n| format!("scenario:{}", moved_ref(n))).collect();
    let whole = drawn_to_edit(&waiting(large(rules().into_iter().skip(SPECS + MOVED).chain([rule(moved_ref(0).rsplit_once('/').unwrap().0, None, "A subject", "moved"), self::moved(0)]).collect(), files())), Lang::Es);
    assert!(has_steps(node(&whole, &format!("scenario:{}", moved_ref(0)))), "a map shown whole");
    for found in &map.nodes {
        if moved.contains(&found.id) {
            assert!(edits(&found.actions).is_empty(), "{}", found.id);
            let place = found.shortened.as_ref().unwrap_or_else(|| panic!("{} says where it is", found.id));
            assert!(place.path.ends_with(".feature"), "{place:?}");
        } else {
            assert!(found.shortened.is_none(), "{}", found.id);
            if let Some(same) = whole.nodes.iter().find(|same| same.id == found.id) {
                assert_eq!(edits(&found.actions), edits(&same.actions), "{}", found.id);
            }
        }
    }
}

// spec: task-specs-screen/large-maps/same-map-with-and-without-the-editor [unit]
#[test]
fn the_size_counts_the_actions_to_edit_in_every_client() {
    let exact = at_the_limit();
    assert!(size(&drawn(&padded(exact), Lang::En)) < MAP_BYTES);
    for capabilities in [EDITOR, "probata_map"] {
        let map = the_map(&view(&padded(exact + 1), Lang::En, "card:i-1", capabilities));
        assert!(!has_steps(node(&map, &format!("scenario:{}", moved_ref(0)))), "{capabilities}");
    }
}
