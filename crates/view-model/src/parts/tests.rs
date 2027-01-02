//! How a screen of a card is divided, whatever it holds.
use super::*;
use crate::{Client, SheetScenario, screens};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const BUDGET: usize = 761_856;
/// The budget of the cases that need many pieces: dividing goes by its ratio to what is divided, so
/// a tenth of both takes the same paths for a tenth of the work.
const SMALL_BUDGET: usize = BUDGET / 10;

fn status() -> Value {
    json!({"version": "v0", "summary": "", "badge": 0, "counts": [], "gauges": [], "orchestrator": {"text": "", "tone": "neutral"}})
}

fn screen(key: &str, sections: Vec<Section>) -> View {
    let mut view: View = serde_json::from_value(json!({"protocol": 1, "data_epoch": "epoch", "view": key.split(':').next(), "key": key, "client": Client::Ios,
        "version": "", "cursor": "c1.x", "title": "Refund policy", "status": status(), "sections": []})).unwrap();
    view.sections = sections;
    view.version = screens::version(&view);
    view
}

fn section(id: &str, title: Option<&str>, items: Vec<Item>) -> Section {
    let mut section: Section = serde_json::from_value(json!({"id": id, "title": title, "collapsed": false, "items": []})).unwrap();
    section.items = items;
    section
}

fn item(value: Value) -> Item {
    serde_json::from_value(value).unwrap()
}

fn buttons() -> Item {
    item(json!({"type": "actions", "actions": [crate::button("reply:i-1@1".into(), "Accept", crate::Role::Advance)]}))
}

fn texts(view: &View, id: &str) -> Vec<String> {
    view.sections.iter().filter(|section| section.id == id).flat_map(|section| &section.items)
        .filter_map(|item| match item { Item::Markdown(markdown) => Some(markdown.text.clone()), _ => None }).collect()
}

fn links(view: &View) -> Vec<(String, String)> {
    view.sections.iter().filter(|section| section.id == DOCUMENTS).flat_map(|section| &section.items)
        .flat_map(|item| match item { Item::Facts(facts) => facts.items.clone(), _ => vec![] })
        .filter_map(|fact| match fact.link { Some(Link::View { key }) => Some((fact.value, key)), _ => None }).collect()
}

fn divided(view: View) -> Vec<View> {
    divided_within(view, BUDGET)
}

fn divided_within(view: View, budget: usize) -> Vec<View> {
    let parts = divide(view, budget, Lang::En);
    for part in &parts {
        assert!(weight(part) <= budget, "{} takes {}", part.key, weight(part));
        assert_eq!(part.version, screens::version(part), "{}", part.key);
    }
    parts
}

/// The text of the section, joined over the parts, without the lines that say where it goes on.
fn joined(parts: &[View], id: &str) -> Vec<String> {
    parts.iter().map(|part| {
        texts(part, id).into_iter().filter(|text| !text.starts_with("This is long and goes on in")).collect::<Vec<_>>().join("\n")
    }).collect()
}

fn lines(text: &str) -> Vec<&str> {
    text.lines().filter(|line| !line.trim().is_empty()).collect()
}

fn report(text: String) -> View {
    screen("card:i-1", vec![section("content", None, vec![cut::plain(text)]), section("actions", None, vec![buttons()])])
}

fn long(bytes: usize, line: impl Fn(usize) -> String) -> String {
    let mut text = String::new();
    for n in 0.. {
        let next = line(n);
        if text.len() + next.len() > bytes { break; }
        text.push_str(&next);
    }
    text
}

// spec: view-protocol/large-cards/one-part-when-it-fits
#[test]
fn a_screen_is_divided_only_when_it_does_not_fit() {
    let holder = weight(&report(String::new()));
    for (bytes, parts) in [(BUDGET, 1), (BUDGET + 1, 2)] {
        let view = report("a".repeat(bytes - holder));
        assert_eq!(weight(&view), bytes);
        let sent = divided(view.clone());
        assert_eq!(sent.len(), parts, "{bytes}");
        if parts == 1 { assert_eq!(sent[0], view, "a screen that fits is sent as it was"); }
    }
}

// spec: view-protocol/large-cards/nothing-is-lost
#[test]
fn a_text_breaks_between_its_paragraphs() {
    let text = long(1_000_000, |n| format!("Paragraph {n} says \"one\" thing.\nIt ends here {n}.\n\n"));
    let parts = joined(&divided(report(text.clone())), "content");
    assert_eq!(parts.len(), 2);
    assert_eq!(parts.iter().flat_map(|part| lines(part)).collect::<Vec<_>>(), lines(&text));
    for part in &parts { assert!(part.starts_with("Paragraph "), "{}", &part[..40]); }
}

// spec: view-protocol/large-cards/nothing-is-lost
#[test]
fn a_block_of_code_closes_and_opens_again_in_the_next_part() {
    let code = long(1_000_000, |n| format!("    let step_{n} = refund(order, {n});\n"));
    let parts = joined(&divided(report(format!("Read this:\n\n```rust\n{code}```"))), "content");
    assert_eq!(parts.len(), 2);
    let mut held = vec![];
    for part in &parts {
        let block = part.strip_prefix("Read this:\n\n").unwrap_or(part);
        let inside = block.strip_prefix("```rust\n").expect("the block opens marked as Rust").strip_suffix("```").expect("the block closes");
        held.extend(lines(inside));
    }
    assert_eq!(held, lines(&code));
}

// spec: view-protocol/large-cards/nothing-is-lost
#[test]
fn a_table_repeats_its_header_in_every_part() {
    let header = "| Order | Refund |\n| --- | ---: |\n";
    let rows = long(1_000_000, |n| format!("| {n} | {n} EUR |\n"));
    let parts = joined(&divided(report(format!("{header}{rows}"))), "content");
    assert!(parts.len() >= 2);
    let held: Vec<&str> = parts.iter().flat_map(|part| lines(part.strip_prefix(header).expect("the header row starts the part"))).collect();
    assert_eq!(held, lines(&rows));
}

// spec: view-protocol/large-cards/nothing-is-lost
#[test]
fn a_line_without_a_break_never_parts_a_letter() {
    let composed = "áéíóúñ".repeat(1_000_000 / 12);
    let decomposed = "a\u{301}e\u{301}n\u{303}".repeat(1_000_000 / 9);
    for text in [composed, decomposed] {
        let parts = joined(&divided(report(text.clone())), "content");
        assert_eq!(parts.len(), 2);
        assert_eq!(parts.concat(), text);
        assert!(!parts[1].starts_with(['\u{301}', '\u{303}']), "a letter keeps its accent");
    }
}

// spec: view-protocol/large-cards/several-long-sections
#[test]
fn several_long_sections_share_the_parts_under_their_titles() {
    let plan = long(700_000, |n| format!("Paragraph {n} of the plan.\n\n"));
    let points = long(300_000, |n| format!("Point {n} is done.\n\n"));
    let parts = divided(screen("card:i-1", vec![
        section("plan", Some("Plan"), vec![cut::plain(plan.clone())]),
        section("points", Some("Approved plan"), vec![cut::plain(points.clone())]),
        section("actions", None, vec![buttons()]),
    ]));
    let titles = BTreeMap::from([("plan", "Plan"), ("points", "Approved plan"), ("documents", "Documents")]);
    for (n, part) in parts.iter().enumerate() {
        for held in part.sections.iter().filter(|section| section.id != "actions") {
            assert_eq!(held.title.as_deref(), Some(titles[held.id.as_str()]));
        }
        let mut wanted: Vec<String> = (0..parts.len()).filter(|other| *other != n).map(|other| parts[other].key.clone()).collect();
        let mut linked: Vec<String> = links(part).into_iter().map(|(_, key)| key).collect();
        wanted.sort();
        linked.sort();
        assert_eq!(linked, wanted, "each part links the card and every other part");
        assert_eq!(part.sections.iter().any(|section| section.id == "actions"), n == 0, "the buttons stay on the card");
    }
    for (id, text) in [("plan", &plan), ("points", &points)] {
        assert_eq!(joined(&parts, id).iter().flat_map(|part| lines(part)).collect::<Vec<_>>(), lines(text));
    }
}

#[test]
fn what_is_short_stays_on_the_card_after_a_long_text() {
    let mut sections = report("word ".repeat(400_000)).sections;
    sections.insert(1, section("documents", Some("Documents"), vec![item(json!({"type": "facts", "items": [{"label": "Report", "value": "Findings", "link": {"kind": "view", "key": "document:i-1.report"}}]}))]));
    sections.push(section("history", Some("History"), vec![cut::plain("Sent once".into())]));
    let parts = divided(screen("card:i-1", sections));
    assert_eq!(parts.len(), 3);
    assert_eq!(texts(&parts[0], "history"), ["Sent once"]);
    assert_eq!(links(&parts[0]).into_iter().map(|(value, _)| value).collect::<Vec<_>>(), ["Findings", "Part 2 of 3", "Part 3 of 3"]);
    assert_eq!(texts(&parts[0], "content")[1], "This is long and goes on in “Part 2 of 3”, under Documents.");
    assert_eq!(texts(&parts[1], "content")[1], "This is long and goes on in “Part 3 of 3”, under Documents.");
    assert_eq!(texts(&parts[2], "content").len(), 1, "the last part goes on nowhere");
}

fn scenario(id: usize, text: String) -> SheetScenario {
    serde_json::from_value(json!({"id": format!("billing/{id}"), "title": if id == 0 { "Two refunds at the same time".into() } else { format!("Case {id}") }, "kind": "test",
        "lanes": [{"kind": "then", "label": "Then", "steps": [{"text": text}]}]})).unwrap()
}

fn spec(scenarios: Vec<SheetScenario>, folded: Vec<SheetScenario>) -> View {
    let mut sheet: crate::SpecSheet = serde_json::from_value(json!({"id": "spec:billing", "spec": "billing", "title": "Refunds", "explanation": "What a refund does.", "scenarios": []})).unwrap();
    sheet.scenarios = scenarios;
    sheet.unchanged = (!folded.is_empty()).then(|| crate::SheetUnchanged { label: "Unchanged".into(), scenarios: folded });
    screen("delivery_spec:i-3:billing.refunds", vec![section("spec", None, vec![Item::SpecSheet(Box::new(sheet))])])
}

fn cases(parts: &[View]) -> Vec<String> {
    parts.iter().flat_map(|part| &part.sections).flat_map(|section| &section.items)
        .filter_map(|item| match item { Item::SpecSheet(sheet) => Some(sheet), _ => None }).flat_map(|sheet| sheet.all_scenarios()).map(|scenario| scenario.id.clone()).collect()
}

// spec: view-protocol/large-cards/other-screens-of-a-card
#[test]
fn a_spec_breaks_between_its_scenarios() {
    let text = |n: usize| format!("the refund {n} is paid. ").repeat(400);
    let parts = divided(spec((1..60).map(|n| scenario(n, text(n))).collect(), (60..100).map(|n| scenario(n, text(n))).collect()));
    assert!(parts.len() >= 2);
    assert_eq!(cases(&parts), (1..100).map(|n| format!("billing/{n}")).collect::<Vec<_>>());
}

// spec: view-protocol/large-cards/cannot-be-divided
#[test]
fn a_scenario_too_large_for_any_part_is_named_and_the_others_are_shown() {
    let holder = weight(&scenario(0, String::new()));
    let large = scenario(0, "a".repeat(900_000 - holder));
    assert_eq!(weight(&large), 900_000);
    let parts = divided(spec(vec![scenario(1, "paid".into()), large, scenario(2, "paid".into())], vec![]));
    assert_eq!(parts.len(), 1);
    assert_eq!(texts(&parts[0], "spec"), ["“Two refunds at the same time” takes 879 KB and cannot be shown here."]);
    assert_eq!(cases(&parts), ["billing/1", "billing/2"]);
    assert!(links(&parts[0]).is_empty(), "there is no other part to open");
}

fn element(n: usize, detail: usize) -> Value {
    json!({"id": format!("scenario:{n}"), "parent": "component", "kind": "scenario", "title": format!("Case {n}"), "mark": {"change": "new", "symbol": "+", "word": "new"},
        "state": {"icon": "check", "tone": "success", "text": "validated"}, "blocks": [{"type": "text", "text": format!("detail of {n} ").repeat(detail)}],
        "actions": [crate::button(format!("requested_change:t-1@1~{n}"), "Request a change", crate::Role::Neutral)]})
}

fn map(key: &str, elements: Vec<Value>) -> View {
    let heads = [json!({"id": "summary", "kind": "summary", "title": "Summary"}), json!({"id": "group", "parent": "summary", "kind": "group", "title": "Rules"}),
        json!({"id": "component", "parent": "group", "kind": "component", "title": "billing"})];
    let nodes: Vec<Value> = heads.into_iter().chain(elements).collect();
    screen(key, vec![section("spec_map", None, vec![item(json!({"type": "spec_map", "stage": "Plan waiting", "summary": "100 cases", "selected": "summary", "nodes": nodes}))])])
}

fn map_of(view: &View) -> &crate::SpecMap {
    view.sections.iter().flat_map(|section| &section.items).find_map(|item| match item { Item::SpecMap(map) => Some(&**map), _ => None }).expect("a map")
}

fn notice(node: &crate::MapNode) -> Option<(&str, &str)> {
    node.blocks.iter().find_map(|block| match block { MapBlock::Notice { text, link: Some(Link::View { key }), .. } => Some((text.as_str(), key.as_str())), _ => None })
}

// spec: view-protocol/large-cards/elements-of-a-map
// spec: view-protocol/large-cards/other-screens-of-a-card
#[test]
fn a_map_keeps_every_element_and_says_where_the_detail_of_the_heaviest_went() {
    let view = map("task_specs:t-1", (0..100).map(|n| element(n, if n % 10 == 0 { 4500 } else { 300 })).collect());
    assert!((900_000..1_000_000).contains(&weight(&view)), "{}", weight(&view));
    let whole = map_of(&view).clone();
    let parts = divided(view);
    assert_eq!(parts.len(), 2);
    let first = map_of(&parts[0]);
    let shown = |map: &crate::SpecMap| map.nodes.iter().map(|node| (node.id.clone(), node.title.clone(), node.mark.clone(), node.state.clone(), node.actions.clone())).collect::<Vec<_>>();
    assert_eq!(shown(first), shown(&whole));
    let second = map_of(&parts[1]);
    let moved: Vec<&crate::MapNode> = first.nodes.iter().filter(|node| notice(node).is_some()).collect();
    assert!(!moved.is_empty());
    for node in &moved {
        assert_eq!(notice(node), Some(("The detail of this element is in “Part 2 of 2”.", "delivery_spec:task_specs:t-1:part-2")));
    }
    let mut wanted = vec!["summary", "group", "component"];
    wanted.extend(moved.iter().map(|node| node.id.as_str()));
    assert_eq!(second.nodes.iter().map(|node| node.id.as_str()).collect::<Vec<_>>(), wanted);
    for node in whole.nodes.iter().filter(|node| !node.blocks.is_empty()) {
        let held = [first, second].iter().filter(|map| map.node(&node.id).is_some_and(|kept| kept.blocks == node.blocks)).count();
        assert_eq!(held, 1, "{} is told once", node.id);
    }
    assert_eq!(second.selected, "summary");
}

/// An app starts from the summary of a map and goes down from it.
fn reached(map: &crate::SpecMap) -> bool {
    let ids: BTreeSet<&str> = map.nodes.iter().map(|node| node.id.as_str()).collect();
    map.nodes.iter().filter(|node| node.kind == MapKind::Summary).count() == 1
        && map.nodes.iter().all(|node| node.kind == MapKind::Summary || node.parent.as_deref().is_some_and(|parent| ids.contains(parent)))
        && ids.contains(map.selected.as_str())
}

// spec: view-protocol/large-cards/elements-of-a-map
#[test]
fn every_part_of_a_map_is_reached_from_its_summary() {
    let ids = |n: usize| format!("scenario:{n}");
    for (count, detail) in [(1_200, 0), (300, 60), (4, 9_000)] {
        let parts = divided_within(map("task_specs:t-1", (0..count).map(|n| element(n, detail)).collect()), SMALL_BUDGET);
        assert!(parts.len() >= 3, "{count} elements in {}", parts.len());
        for part in &parts { assert!(reached(map_of(part)), "{count} elements: {}", part.key); }
        let shown: Vec<BTreeSet<&str>> = parts.iter().map(|part| map_of(part).nodes.iter().map(|node| node.id.as_str()).collect()).collect();
        assert!((0..count).all(|n| shown.iter().any(|part| part.contains(ids(n).as_str()))));
        for (at, part) in parts.iter().enumerate() {
            let next = (at + 1..parts.len()).find(|later| !shown[*later].is_subset(&shown[at]));
            let told = map_of(part).node("summary").and_then(notice);
            assert_eq!(told.map(|(_, key)| key), next.map(|next| parts[next].key.as_str()), "{count} elements: {}", part.key);
        }
    }
}

#[test]
fn the_detail_of_one_element_larger_than_a_part_goes_on_in_the_next() {
    let mut huge = element(0, 100);
    let lines: Vec<Value> = (0..40_000).map(|n| json!({"kind": "added", "symbol": "+", "text": format!("line {n} of the file")})).collect();
    huge["diff"] = json!({"label": "Diff", "lines": lines});
    let parts = divided(map("task_specs:t-1", vec![huge, element(1, 10)]));
    assert!(parts.len() >= 3);
    let held: Vec<String> = parts.iter().filter_map(|part| map_of(part).node("scenario:0").and_then(|node| node.diff.as_ref())).flat_map(|diff| &diff.lines).map(|line| line.text.clone()).collect();
    assert_eq!(held, (0..40_000).map(|n| format!("line {n} of the file")).collect::<Vec<_>>());
    for (n, part) in parts.iter().enumerate().take(parts.len() - 1) {
        assert_eq!(notice(map_of(part).node("scenario:0").unwrap()).map(|(_, key)| key), Some(parts[n + 1].key.as_str()));
    }
}

/// Every kind of item that can be long, alone and after a text that leaves it no room.
#[test]
fn every_long_item_is_divided_without_losing_a_piece() {
    let piece = |n: usize| format!("piece-{n:05} {}", "of what it says ".repeat(4));
    let row = |id: &str, title: String, children: Vec<Value>| json!({"id": id, "icon": "check", "title": title, "depth": 0, "struck": false, "children": children});
    let pieces = 1_400;
    let kinds: Vec<(&str, Vec<Item>)> = vec![
        ("facts", vec![item(json!({"type": "facts", "items": (0..pieces).map(|n| json!({"label": "Point", "value": piece(n)})).collect::<Vec<_>>()}))]),
        ("checks", vec![item(json!({"type": "checks", "items": (0..pieces).map(|n| json!({"name": piece(n), "state": "pass"})).collect::<Vec<_>>()}))]),
        ("timeline", vec![item(json!({"type": "timeline", "entries": (0..pieces).map(|n| json!({"at": "now", "title": piece(n)})).collect::<Vec<_>>()}))]),
        ("rows", (0..pieces).map(|n| { let mut value = row(&format!("r-{n}"), piece(n), vec![]); value["type"] = json!("row"); item(value) }).collect()),
        ("children", vec![item({ let mut value = row("r", "All".into(), (0..pieces).map(|n| row(&format!("r-{n}"), piece(n), vec![])).collect()); value["type"] = json!("row"); value })]),
        ("decision", vec![item(json!({"type": "decision_sheet", "id": "d", "decision": "d", "title": "Decision", "status": "accepted",
            "sections": [{"label": "Context", "text": (0..pieces).map(piece).collect::<Vec<_>>().join("\n\n")}, {"label": "Decision", "text": "Refund it"}]}))]),
    ];
    for (kind, items) in kinds {
        for before in [0, 76_000, 150_000] {
            let sections = vec![section("content", None, vec![cut::plain("a ".repeat(before / 2))]), section("long", Some("Long"), items.clone())];
            let parts = divided_within(screen("card:i-1", sections), SMALL_BUDGET);
            assert!(parts.len() >= 2, "{kind}");
            let said: Vec<String> = parts.iter().map(|part| serde_json::to_string(&part.sections).unwrap()).collect();
            let held: Vec<usize> = said.iter().flat_map(|text| text.match_indices("piece-").map(|(at, _)| text[at + 6..at + 11].parse::<usize>().unwrap())).collect();
            assert_eq!(held, (0..pieces).collect::<Vec<_>>(), "{kind} after {before}");
        }
    }
}

// spec: view-protocol/large-cards/cannot-be-divided
#[test]
fn a_letter_larger_than_a_part_keeps_what_follows_it() {
    let letter = report(format!("a{}\n\nThe end.", "\u{301}".repeat(500_000)));
    assert!(joined(&divided(letter), "content").concat().ends_with("The end."));
}

// spec: view-protocol/large-cards/cannot-be-divided
#[test]
fn a_table_whose_columns_leave_no_room_for_a_row_keeps_what_follows_it() {
    let mut table = element(0, 0);
    let cell = |n: usize| format!("{n} {}", "wide ".repeat(90_000));
    table["blocks"] = json!([{"type": "table", "label": "Refunds", "rows": [[cell(0)], [cell(1)], ["2 paid"]]}, {"type": "text", "text": "The end."}]);
    let said = serde_json::to_string(&divided(map("task_specs:t-1", vec![table, element(1, 1)]))).unwrap();
    for piece in ["2 paid", "The end.", "detail of 1"] { assert!(said.contains(piece), "{piece}"); }
    assert!(said.contains("cannot be shown here"));
}

#[test]
fn a_title_too_long_to_repeat_heads_only_the_first_part() {
    let mut view = spec((1..60).map(|n| scenario(n, "the refund is paid. ".repeat(800))).collect(), vec![]);
    let Item::SpecSheet(sheet) = &mut view.sections[0].items[0] else { panic!("a spec") };
    sheet.title = "Refunds ".repeat(80_000);
    let parts = divided(view);
    assert_eq!(cases(&parts), (1..60).map(|n| format!("billing/{n}")).collect::<Vec<_>>());
    assert!(parts.len() <= 4, "{} parts, each headed by the whole title", parts.len());
    let child = |n: usize| json!({"id": format!("r-{n}"), "icon": "check", "title": format!("piece-{n:05}"), "depth": 0, "struck": false});
    let row = item(json!({"type": "row", "id": "r", "icon": "check", "title": "All ".repeat(170_000), "depth": 0, "struck": false, "children": (0..14_000).map(child).collect::<Vec<_>>()}));
    let parts = divided(screen("card:i-1", vec![section("long", Some("Long"), vec![row])]));
    assert_eq!(serde_json::to_string(&parts).unwrap().matches("piece-").count(), 14_000);
    assert!(parts.len() <= 4, "{} parts, each headed by the whole title", parts.len());
}

#[test]
fn a_button_explained_at_length_keeps_its_label_and_its_text_goes_to_the_parts() {
    let mut accept = crate::button("ans:i-1@1".into(), "Pay it back", crate::Role::Advance);
    accept.description = Some("It is paid back today. ".repeat(50_000));
    let card = item(json!({"type": "card", "id": "i-1", "icon": "question", "title": "Refund policy", "detail": "included", "actions": [accept]}));
    let parts = divided(screen("card:i-1", vec![section("card", None, vec![card])]));
    let Some(Item::Card(card)) = parts[0].sections[0].items.first() else { panic!("the card stays first") };
    assert_eq!((card.actions[0].id.as_str(), card.actions[0].label.as_str()), ("ans:i-1@1", "Pay it back"));
    let said = joined(&parts, "content").concat();
    assert!(said.starts_with("**Pay it back**"));
    assert_eq!(said.matches("It is paid back today.").count(), 50_000);
}

// spec: view-protocol/large-cards/spanish-words
#[test]
fn the_parts_speak_the_language_of_the_reader() {
    let parts = divide(report("palabra ".repeat(125_000)), BUDGET, Lang::Es);
    assert_eq!(texts(&parts[0], "content").last().unwrap(), "Es largo y sigue en «Parte 2 de 2», en Documentos.");
    let documents = parts[0].sections.iter().find(|section| section.id == DOCUMENTS).unwrap();
    assert_eq!(documents.title.as_deref(), Some("Documentos"));
    assert_eq!(links(&parts[0]), [("Parte 2 de 2".to_owned(), "delivery_spec:card:i-1:part-2".to_owned())]);
    assert_eq!(parts[1].title.as_deref(), Some("Parte 2 de 2 · Refund policy"));
}

#[test]
fn a_part_key_names_the_screen_it_goes_on_from() {
    for whole in ["card:i-1", "card:github.com/ana/shop#12", "document:i-1.report", "document:i-1.file-2", "delivery_spec:i-3:billing.refunds", "task_specs:t-1", "task_specs:t-1:card:i-1"] {
        let key = PartKey { whole: whole.into(), number: 2 }.key().expect(whole);
        assert_eq!(PartKey::parse(&key), Some(PartKey { whole: whole.into(), number: 2 }));
        assert_eq!(PartKey::parse(whole), None);
    }
    for whole in ["home", "task:t-1", "tasks", "document:rev-1", "task_specs:t-1:scenario:c1", "delivery_spec:card:i-1:part-2"] {
        assert_eq!(PartKey { whole: whole.into(), number: 2 }.key(), None, "{whole}");
    }
    for key in ["delivery_spec:card:i-1:part-1", "delivery_spec:card:i-1:part-02", "delivery_spec:card:i-1:part-x", "delivery_spec:i-3:part-2", "card:i-1:part-2"] {
        assert_eq!(PartKey::parse(key), None, "{key}");
    }
}
