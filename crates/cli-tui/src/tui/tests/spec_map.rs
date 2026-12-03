//! The map of a task's specs in the terminal, the suite of the component `task-specs-screen`: how it
//! is drawn, how it is moved through, and what it asks of the daemon.
use super::screens::{card_screen, rendered};
use super::*;
use crate::i18n::Lang;
use alondra_view_model as views;
use serde_json::{json, Value};

pub(super) fn action(id: &str, label: &str, key: &str) -> Value {
    json!({"id": id, "label": label, "style": "secondary", "role": "neutral", "presentation": "button", "input": {"kind": "none"},
        "attachments": false, "enabled": true, "resolves_card": false, "key": key})
}

fn mark(change: &str, symbol: &str, word: &str) -> Value {
    json!({"change": change, "symbol": symbol, "word": word})
}

pub(super) fn node(id: &str, parent: Option<&str>, kind: &str, title: &str, mark: Value, note: &str) -> Value {
    json!({"id": id, "parent": parent, "kind": kind, "title": title, "mark": mark, "note": Some(note).filter(|note| !note.is_empty()), "open": matches!(kind, "summary" | "group" | "component"), "blocks": [], "actions": []})
}

fn with_blocks(mut node: Value, blocks: Value) -> Value {
    node["blocks"] = blocks;
    node
}

fn with_actions(mut node: Value, actions: Vec<Value>) -> Value {
    node["actions"] = Value::Array(actions);
    node
}

fn mermaid(code: &str) -> Value {
    json!([{"type": "diagram", "title": "Dependencies", "code": code}])
}

/// The map of a plan that touches billing and ledger: three specs and five scenarios.
pub(super) fn plan_map(lang: Lang) -> Value {
    let (es, summary_line, stage) = (lang == Lang::Es, "", "");
    let _ = (summary_line, stage);
    let new = if es { "nueva" } else { "new" };
    let changed = if es { "cambiado" } else { "changed" };
    let edit = |id: &str| action(id, if es { "Editar" } else { "Edit" }, "e");
    let take_out = |id: &str, title: &str| {
        let mut action = action(id, if es { "Quitar del plan" } else { "Take out of the plan" }, "x");
        action["confirm"] = json!({"title": if es { format!("¿Quitar “{title}” del plan?") } else { format!("Take “{title}” out of the plan?") },
            "message": "", "button": if es { "Quitar" } else { "Take out" }});
        action
    };
    let mut ask = action("requested_change:t-1@1~ask", if es { "Pedir un cambio" } else { "Request a change" }, "c");
    ask["input"] = json!({"kind": "text", "placeholder": if es { "¿Qué debería cambiar?" } else { "What should change?" }, "required": true, "multiline": true, "secret": false});
    let mut level = action("spec_edit:t-1@1~level", if es { "Cambiar el nivel" } else { "Change the level" }, "N");
    level["presentation"] = json!("menu");
    level["options"] = json!([{"id": "none", "label": if es { "Ninguno" } else { "None" }, "style": "plain", "input": {"kind": "none"}},
        {"id": "light", "label": if es { "Ligero" } else { "Light" }, "style": "plain", "description": if es { "Actual" } else { "Current" }, "input": {"kind": "none"}},
        {"id": "full", "label": if es { "Completo" } else { "Full" }, "style": "plain", "input": {"kind": "none"}}]);
    let mut add = action("", if es { "Añadir" } else { "Add" }, "a");
    add["presentation"] = json!("menu");
    add["options"] = json!([{"id": "choice-0", "label": if es { "Un escenario" } else { "A scenario" }, "style": "plain", "input": {"kind": "none"}},
        {"id": "choice-1", "label": if es { "Un diagrama" } else { "A diagram" }, "style": "plain", "input": {"kind": "none"}},
        {"id": "choice-2", "label": if es { "Un mockup" } else { "A mockup" }, "style": "plain", "input": {"kind": "none"}}]);
    let mut nodes = vec![
        with_actions(with_blocks(node("summary", None, "summary", if es { "Resumen" } else { "Summary" }, Value::Null, ""),
            mermaid("flowchart LR\n  billing --> ledger\n")), vec![level, ask.clone()]),
        node("components", None, "group", if es { "Componentes" } else { "Components" }, Value::Null, ""),
        node("component:billing", Some("components"), "component", "billing", mark("changed", "~", changed), if es { "2 specs" } else { "2 specs" }),
        node("spec:billing.partial", Some("component:billing"), "spec", "Partial refunds", mark("new", "+", new), if es { "3 escenarios" } else { "3 scenarios" }),
        node("scenario:billing.partial/part", Some("spec:billing.partial"), "scenario", "Part of an order", mark("new", "+", new), ""),
        node("scenario:billing.partial/two", Some("spec:billing.partial"), "scenario", "Two refunds at the same time", mark("changed", "~", changed), ""),
        node("scenario:billing.partial/rest", Some("spec:billing.partial"), "scenario", "The rest of an order", mark("new", "+", new), ""),
        node("spec:billing.refund", Some("component:billing"), "spec", "Refunds", mark("changed", "~", changed), if es { "2 escenarios" } else { "2 scenarios" }),
        node("scenario:billing.refund/full", Some("spec:billing.refund"), "scenario", "Full refund", mark("unchanged", "·", ""), ""),
        node("scenario:billing.refund/limit", Some("spec:billing.refund"), "scenario", "A refund has a limit", mark("new", "+", new), ""),
        node("component:ledger", Some("components"), "component", "ledger", mark("new", "+", new), if es { "1 spec" } else { "1 spec" }),
        node("spec:ledger.entries", Some("component:ledger"), "spec", "Ledger entries", mark("new", "+", new), if es { "1 escenario" } else { "1 scenario" }),
        node("scenario:ledger.entries/pair", Some("spec:ledger.entries"), "scenario", "Every refund leaves a pair of entries", mark("new", "+", new), ""),
        node("decisions", None, "group", if es { "Decisiones" } else { "Decisions" }, Value::Null, ""),
        node("decision:keep-ledger", Some("decisions"), "decision", "Keep the ledger", mark("new", "+", new), ""),
        node("reference", None, "group", if es { "Referencia" } else { "Reference" }, Value::Null, ""),
        node("reference:refunds", Some("reference"), "reference", "How refunds work", Value::Null, ""),
    ];
    for node in nodes.iter_mut().filter(|node| matches!(node["kind"].as_str(), Some("component" | "spec" | "scenario" | "decision"))) {
        let id = node["id"].as_str().unwrap().to_owned();
        let title = node["title"].as_str().unwrap().to_owned();
        let mut actions = vec![edit(&format!("spec_edit:t-1@1~{}", id.replace(['.', '/', ':'], "-"))), take_out(&format!("spec_edit:t-1@1~rm{}", id.replace(['.', '/', ':'], "-")), &title), ask.clone()];
        if id.starts_with("spec:") {
            actions.insert(1, add.clone());
        }
        node["actions"] = Value::Array(actions);
    }
    let mut send = action("requested_change:t-1@1~send", if es { "Enviar los cambios" } else { "Send the changes" }, "s");
    send["confirm"] = json!({"title": if es { "¿Enviar los cambios pedidos?" } else { "Send the requested changes?" }, "message": "", "button": if es { "Enviar" } else { "Send" }});
    json!({
        "stage": if es { "Plan por aprobar · Ligero" } else { "Plan waiting for approval · Light" },
        "summary": if es { "2 componentes · 3 specs · 5 escenarios: 4 nuevos, 1 cambiado · 1 decisión · 1 diagrama · 1 mockup" } else { "2 components · 3 specs · 5 scenarios: 4 new, 1 changed · 1 decision · 1 diagram · 1 mockup" },
        "nodes": nodes,
        "selected": "summary",
        "actions": [ask, send],
    })
}

fn section(id: &str, tab: Option<&str>, item: Value) -> Value {
    let mut section = json!({"id": id, "collapsed": false, "items": [item]});
    if let Some(tab) = tab {
        section["tab"] = json!(tab);
    }
    section
}

/// A plan card the daemon sent with its tabs: the card itself, the map on «Specs» and the text on «Plan».
pub(super) fn plan_view_with(map: Value, lang: Lang) -> views::View {
    plan_view_of(plan_value(map, lang))
}

fn plan_view_of(value: Value) -> views::View {
    serde_json::from_value(value).unwrap_or_else(|error| panic!("{error}"))
}

fn plan_value(map: Value, lang: Lang) -> Value {
    let mut value = super::parity::view_fixture("card-question.json");
    let card = value["sections"][0].clone();
    value["title"] = json!("Refund part of an order");
    value["tabs"] = json!([{"id": "specs", "title": "Specs"}, {"id": "plan", "title": "Plan"}]);
    let points = if lang == Lang::Es { "## Punto 1\n\nPermitir devoluciones parciales.\n\n## Punto 2\n\nLimitarlas al importe pagado." } else { "## Point 1\n\nAllow partial refunds.\n\n## Point 2\n\nLimit them to what was paid." };
    value["sections"] = json!([
        card,
        section("spec_map", Some("specs"), json!({"type": "spec_map", "stage": map["stage"], "summary": map["summary"], "nodes": map["nodes"], "selected": map["selected"], "actions": map["actions"]})),
        section("plan", Some("plan"), json!({"type": "markdown", "text": points, "truncated": false, "commentable": true})),
    ]);
    value
}

pub(super) fn plan_view(lang: Lang) -> views::View {
    plan_view_with(plan_map(lang), lang)
}

pub(super) fn opened(lang: Lang) -> App {
    let mut app = card_screen(plan_view(lang), lang);
    press(&mut app, KeyCode::Enter);
    app
}

pub(super) fn press(app: &mut App, code: KeyCode) {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
}

pub(super) fn type_text(app: &mut App, text: &str) {
    for character in text.chars() {
        press(app, KeyCode::Char(character));
    }
}

pub(super) fn selected(app: &App) -> String {
    app.shell.as_ref().map(|shell| shell.map.selected.clone()).unwrap_or_default()
}

fn requests(app: &App) -> usize {
    app.spawned.borrow().len() + app.posted.borrow().len()
}

fn lines_with<'a>(screen: &'a str, needle: &str) -> Vec<&'a str> {
    screen.lines().filter(|line| line.contains(needle)).collect()
}

// spec: task-specs-screen.navigation/announces-the-map
#[test]
fn the_terminal_announces_that_it_draws_the_map_when_the_daemon_supports_it() {
    let service: views::Service = serde_json::from_value(json!({"version": "1", "views_protocol": {"min": 1, "max": 1}, "capabilities": ["spec_map", "spec_fields", "something_newer"]})).unwrap();
    let announced = crate::client::announced_capabilities(Some(&service)).query();
    assert!(announced.split(',').any(|capability| capability == "spec_map"), "{announced}");
    assert!(!announced.contains("something_newer"), "only what the terminal draws: {announced}");
    let without = crate::client::announced_capabilities(None).query();
    assert!(!without.contains("spec_map"), "{without}");
}

// spec: task-specs-screen.navigation/layout
#[test]
fn the_map_at_160_columns_shows_its_header_summary_tree_and_the_detail_of_the_summary() {
    let mut app = opened(Lang::Es);
    let screen = rendered(&mut app, 160, 40);
    for wanted in ["Plan por aprobar · Ligero", "2 componentes · 3 specs · 5 escenarios: 4 nuevos, 1 cambiado · 1 decisión · 1 diagrama · 1 mockup", "COMPONENTES", "billing", "ledger", "DECISIONES", "REFERENCIA"] {
        assert!(screen.contains(wanted), "lacks «{wanted}»:\n{screen}");
    }
    let rows: Vec<&str> = screen.lines().collect();
    let at = |needle: &str| rows.iter().position(|row| row.contains(needle)).unwrap_or_else(|| panic!("lacks «{needle}»:\n{screen}"));
    assert!(at("Resumen") < at("COMPONENTES") && at("COMPONENTES") < at("billing") && at("billing") < at("ledger") && at("ledger") < at("DECISIONES") && at("DECISIONES") < at("REFERENCIA"), "{screen}");
    assert!(screen.contains("┌ Resumen"), "the detail on the right is the summary's:\n{screen}");
    let keys = draw::footer_keys(&app);
    for (key, label) in [("j/k", "mover"), ("Shift+N", "Cambiar el nivel"), ("c", "Pedir un cambio")] {
        assert!(keys.iter().any(|(k, l)| k == key && l == label), "the keys row lacks {key} {label}: {keys:?}");
    }
}

// spec: task-specs-screen.navigation/marks-with-words
#[test]
fn every_line_of_the_tree_says_how_its_node_changed_in_words_without_colours() {
    let mut app = opened(Lang::Es);
    go_to(&mut app, "Two refunds at the same time");
    let screen = rendered(&mut app, 160, 40);
    let spec = lines_with(&screen, "Partial refunds").into_iter().next().unwrap_or_else(|| panic!("{screen}"));
    for wanted in ["+", "nueva", "3 escenarios"] {
        assert!(spec.contains(wanted), "the spec's line lacks «{wanted}»: {spec}");
    }
    let changed = lines_with(&screen, "Two refunds at the same time").into_iter().next().unwrap_or_else(|| panic!("{screen}"));
    assert!(changed.contains('~') && changed.contains("cambiado"), "{changed}");
}

// spec: task-specs-screen.navigation/moving-asks-nothing
#[test]
fn moving_through_the_map_asks_the_daemon_for_nothing_and_the_detail_follows_the_selection() {
    let mut app = opened(Lang::Es);
    let before = requests(&app);
    for _ in 0..20 {
        press(&mut app, KeyCode::Char('j'));
        let id = selected(&app);
        let title = app.card_view.as_ref().and_then(|view| spec_map::map_of(view, Some("specs"))).and_then(|map| map.node(&id).map(|node| node.title.clone())).unwrap_or_default();
        let screen = rendered(&mut app, 160, 40);
        assert!(screen.contains(&format!("┌ {title}")), "the detail shows «{title}»:\n{screen}");
        press(&mut app, KeyCode::Char('l'));
    }
    for _ in 0..30 {
        press(&mut app, KeyCode::Char('k'));
        press(&mut app, KeyCode::Char('h'));
    }
    press(&mut app, KeyCode::Char('/'));
    type_text(&mut app, "refund");
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('n'));
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Tab);
    assert_eq!(requests(&app), before, "moving sent something");
    assert!(app.shell.is_some());
}

// spec: task-specs-screen.navigation/open-and-close
#[test]
fn specs_open_and_close_in_the_tree_with_l_j_and_h() {
    let mut app = opened(Lang::Es);
    go_to(&mut app, "Partial refunds");
    press(&mut app, KeyCode::Char('l'));
    assert_eq!(selected(&app), "spec:billing.partial");
    let listed = rendered(&mut app, 160, 40);
    assert!(listed.contains("Part of an order") && listed.contains("The rest of an order"), "{listed}");
    press(&mut app, KeyCode::Char('j'));
    press(&mut app, KeyCode::Char('h'));
    assert_eq!(selected(&app), "spec:billing.partial");
    assert!(rendered(&mut app, 160, 40).contains("Part of an order"), "still open");
    press(&mut app, KeyCode::Char('h'));
    assert!(!rendered(&mut app, 160, 40).contains("Part of an order"), "closed");
}

fn without(ids: &[&str]) -> views::View {
    let mut map = plan_map(Lang::Es);
    map["nodes"].as_array_mut().unwrap().retain(|node| !ids.contains(&node["id"].as_str().unwrap()));
    plan_view_with(map, Lang::Es)
}

fn arrives(app: &mut App, view: views::View) {
    app.on_msg(Msg::ViewCard { key: view.key.clone(), result: Ok(view) });
}

fn on_the_scenario() -> App {
    let mut app = opened(Lang::Es);
    go_to(&mut app, "same time");
    app
}

/// Selects the first node whose title holds `title`, opening what is above it.
pub(super) fn go_to(app: &mut App, title: &str) {
    press(app, KeyCode::Char('/'));
    type_text(app, title);
    press(app, KeyCode::Enter);
    press(app, KeyCode::Esc);
}

// spec: task-specs-screen.navigation/selection-survives-a-new-map
#[test]
fn the_selection_survives_a_new_version_of_the_map() {
    for (gone, kept) in [
        (vec![], "scenario:billing.partial/two"),
        (vec!["scenario:billing.partial/two"], "spec:billing.partial"),
        (vec!["scenario:billing.partial/two", "scenario:billing.partial/part", "scenario:billing.partial/rest", "spec:billing.partial"], "component:billing"),
    ] {
        let mut app = on_the_scenario();
        assert_eq!(selected(&app), "scenario:billing.partial/two");
        arrives(&mut app, without(&gone));
        assert_eq!(selected(&app), kept, "after taking out {gone:?}");
        if !gone.contains(&"spec:billing.partial") {
            assert!(rendered(&mut app, 160, 40).contains("Part of an order"), "the spec the user opened is still open");
        }
    }
}

// spec: task-specs-screen.navigation/search
#[test]
fn slash_finds_a_node_by_its_title_n_goes_to_the_next_and_esc_keeps_the_selection() {
    let mut app = opened(Lang::Es);
    press(&mut app, KeyCode::Char('/'));
    type_text(&mut app, "same time");
    assert_eq!(selected(&app), "scenario:billing.partial/two");
    assert!(rendered(&mut app, 160, 40).contains("Two refunds at the same time"), "its spec is open");
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Esc);
    assert_eq!(selected(&app), "scenario:billing.partial/two", "Esc ends the search keeping the selection");
    press(&mut app, KeyCode::Char('/'));
    type_text(&mut app, "refund");
    assert_eq!(selected(&app), "spec:billing.partial", "typing selects the first node of the tree whose title holds the text");
    press(&mut app, KeyCode::Enter);
    let first = selected(&app);
    press(&mut app, KeyCode::Char('n'));
    assert_ne!(selected(&app), first, "n moves to the next node whose title holds the text");
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Char('/'));
    type_text(&mut app, "zzz");
    let kept = selected(&app);
    let screen = rendered(&mut app, 160, 40);
    assert!(screen.contains("Sin resultados para “zzz”"), "{screen}");
    assert_eq!(selected(&app), kept, "the selection does not move");
}

// spec: task-specs-screen.navigation/narrow
#[test]
fn below_100_columns_the_tree_and_the_detail_take_turns() {
    let mut app = opened(Lang::Es);
    go_to(&mut app, "Partial refunds");
    assert_eq!(selected(&app), "spec:billing.partial");
    let tree = rendered(&mut app, 80, 30);
    assert!(tree.contains("Partial refunds") && !tree.contains("┌ Partial refunds"), "only the tree is shown:\n{tree}");
    press(&mut app, KeyCode::Enter);
    let first = rendered(&mut app, 80, 30);
    assert!(!first.contains("COMPONENTES"), "the tree is not shown with the detail:\n{first}");
    assert!(first.contains("Partial refunds"), "{first}");
    press(&mut app, KeyCode::Enter);
    let detail = rendered(&mut app, 80, 30);
    assert!(detail.contains("billing › Partial refunds") && detail.contains("┌ Partial refunds"), "the detail is full width under its path:\n{detail}");
    press(&mut app, KeyCode::Esc);
    let back = rendered(&mut app, 80, 30);
    assert!(back.contains("COMPONENTES") && !back.contains("billing › Partial refunds"), "{back}");
    assert_eq!(selected(&app), "spec:billing.partial");
}

// spec: task-specs-screen.navigation/diagrams-drawn
#[test]
fn a_diagram_in_the_detail_is_drawn_as_boxes_and_an_arrow_not_as_mermaid_text() {
    let mut app = opened(Lang::Es);
    let screen = rendered(&mut app, 160, 40);
    let rows: Vec<&str> = screen.lines().collect();
    let at = rows.iter().position(|row| row.contains("│ billing │") && row.contains("│ ledger │")).unwrap_or_else(|| panic!("a box «billing» and a box «ledger» on one row:\n{screen}"));
    let between = rows[at].split("│ billing │").nth(1).and_then(|rest| rest.split("│ ledger │").next()).unwrap_or_default();
    assert!(between.contains(['▶', '►', '→', '>']), "an arrow joins the boxes: «{between}»\n{screen}");
    assert!(rows[at - 1].contains('┌') && rows[at + 1].contains('└'), "each name sits inside a box:\n{screen}");
    assert!(!screen.contains("flowchart LR") && !screen.contains("-->"), "no Mermaid text:\n{screen}");
}

// spec: task-specs-screen.navigation/every-node-reachable
#[test]
fn every_node_of_a_large_map_can_be_selected_in_the_order_of_the_tree_and_there_is_no_f() {
    let mut map = plan_map(Lang::Es);
    let nodes = map["nodes"].as_array_mut().unwrap();
    for component in 0..4 {
        for spec in 0..3 {
            nodes.push(node(&format!("spec:big{component}.{spec}"), Some("component:ledger"), "spec", &format!("Spec {component}.{spec}"), Value::Null, ""));
            for scenario in 0..5 {
                nodes.push(node(&format!("scenario:big{component}.{spec}/{scenario}"), Some(&format!("spec:big{component}.{spec}")), "scenario", &format!("Scenario {component}.{spec}.{scenario}"), Value::Null, ""));
            }
        }
    }
    let mut app = card_screen(plan_view_with(map, Lang::Es), Lang::Es);
    press(&mut app, KeyCode::Enter);
    let map = app.card_view.as_ref().and_then(|view| spec_map::map_of(view, Some("specs"))).cloned().unwrap();
    let mut seen = vec![selected(&app)];
    for _ in 0..map.nodes.len() * 2 {
        let before = selected(&app);
        let closed = app.shell.as_ref().is_some_and(|shell| shell.map.node(&map).is_some_and(|node| spec_map::expandable(&map, node) && !shell.map.is_open(node)));
        if closed {
            press(&mut app, KeyCode::Char('l'));
        }
        press(&mut app, KeyCode::Char('j'));
        if selected(&app) != before && !seen.contains(&selected(&app)) {
            seen.push(selected(&app));
        }
        if seen.len() == map.nodes.len() {
            break;
        }
    }
    let order: Vec<&str> = map.nodes.iter().map(|node| node.id.as_str()).collect();
    let visited: Vec<&str> = seen.iter().map(String::as_str).collect();
    let mut expected: Vec<&str> = order.clone();
    expected.retain(|id| visited.contains(id));
    assert_eq!(visited, expected, "the nodes were reached in the order of the tree");
    assert_eq!(seen.len(), map.nodes.len(), "every node was selected once");
    let screen = rendered(&mut app, 160, 40);
    assert!(!screen.contains("Elegir qué editar"), "{screen}");
    assert!(!draw::footer_keys(&app).iter().any(|(key, _)| key == "f"), "the keys row offers no f");
}

// spec: task-specs-screen.navigation/folded-in-the-card-pane
#[test]
fn the_inbox_shows_the_specs_of_a_plan_folded_and_says_enter_opens_them() {
    let mut app = card_screen(plan_view(Lang::Es), Lang::Es);
    let screen = rendered(&mut app, 160, 50);
    let detail: Vec<String> = screen.lines().filter_map(|row| row.split_once("││")).map(|(_, pane)| pane.trim_end_matches('│').split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    let at = |line: &str| detail.iter().position(|row| row == line).unwrap_or_else(|| panic!("the pane has no line «{line}»:\n{screen}"));
    let expected = [
        "Punto 1", "Permitir devoluciones parciales.", "Punto 2", "Limitarlas al importe pagado.", "Specs",
        "2 componentes · 3 specs · 5 escenarios: 4 nuevos, 1 cambiado · 1 decisión · 1 diagrama · 1 mockup",
        "billing ~ cambiado · 2 specs", "Partial refunds + nueva · 3 escenarios", "Refunds ~ cambiado · 2 escenarios",
        "ledger + nueva · 1 spec", "Ledger entries + nueva · 1 escenario", "⏎ abre las specs",
    ];
    let positions: Vec<usize> = expected.iter().map(|line| at(line)).collect();
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]), "the plan's text and points come first, then Specs, its summary, one line per component and spec, and the line that opens them: {positions:?}\n{screen}");
    for hidden in ["Two refunds at the same time", "Every refund leaves a pair of entries"] {
        assert!(!screen.contains(hidden), "the folded pane lists no scenario: {hidden}\n{screen}");
    }
    assert!(!screen.contains("Elegir qué editar"), "{screen}");
}

// spec: task-specs-screen.navigation/actions-from-nodes
#[test]
fn the_actions_of_a_node_work_from_the_map() {
    let mut app = on_the_scenario();
    press(&mut app, KeyCode::Char('x'));
    let modal = app.modal.as_ref().expect("the daemon's question is shown");
    assert_eq!(modal.title, "¿Quitar “Two refunds at the same time” del plan?");
    assert!(app.posted.borrow().is_empty(), "nothing is sent before it is confirmed");
    press(&mut app, KeyCode::Enter);
    let sent = app.posted.borrow().iter().filter(|(path, request)| path == "/actions" && request["action_id"].as_str().is_some_and(|id| id.contains("rmscenario-billing-partial-two"))).count();
    assert_eq!(sent, 1, "confirming sends the action once: {:?}", app.posted.borrow());

    let mut app = opened(Lang::Es);
    press(&mut app, KeyCode::Char('N'));
    let menu = app.card_menu.as_ref().expect("a menu offers the levels");
    let labels: Vec<&str> = menu.entries.iter().map(|(_, option)| option.as_ref().map_or("", |option| option.label.as_str())).collect();
    assert_eq!(labels, ["Ninguno", "Ligero", "Completo"]);
    let drawn: Vec<String> = view_render::menu_lines(menu, 20).iter().map(|line| line.spans.iter().map(|span| span.content.as_ref()).collect::<String>()).collect();
    let at = drawn.iter().position(|line| line.contains("Ligero")).expect("Ligero is listed");
    assert!(drawn[at + 1].contains("Actual"), "Ligero is marked as the current level: {drawn:?}");
    assert!(!drawn.iter().enumerate().any(|(index, line)| index != at + 1 && line.contains("Actual")), "only Ligero is marked: {drawn:?}");

    let mut app = opened(Lang::Es);
    go_to(&mut app, "Partial refunds");
    assert_eq!(selected(&app), "spec:billing.partial");
    press(&mut app, KeyCode::Char('a'));
    let menu = app.card_menu.as_ref().expect("a menu offers what to add");
    let labels: Vec<&str> = menu.entries.iter().map(|(_, option)| option.as_ref().map_or("", |option| option.label.as_str())).collect();
    assert_eq!(labels, ["Un escenario", "Un diagrama", "Un mockup"]);
}

// spec: task-specs-screen.navigation/read-only-once-approved
#[test]
fn once_the_plan_is_approved_the_keys_row_has_no_edit_keys() {
    let mut map = plan_map(Lang::Es);
    for node in map["nodes"].as_array_mut().unwrap() {
        node["actions"] = json!([]);
    }
    map["actions"] = json!([]);
    let mut app = card_screen(plan_view_with(map, Lang::Es), Lang::Es);
    press(&mut app, KeyCode::Enter);
    let keys = draw::footer_keys(&app);
    assert!(keys.iter().any(|(key, _)| key == "j/k"), "{keys:?}");
    for label in ["Editar", "Añadir", "Quitar del plan", "Cambiar el nivel"] {
        assert!(!keys.iter().any(|(_, l)| l == label), "{label} is offered: {keys:?}");
    }
}

// spec: task-specs-screen.navigation/mockup-as-line
#[test]
fn without_graphics_a_mockup_is_a_line_that_o_opens() {
    let mut map = plan_map(Lang::Es);
    let nodes = map["nodes"].as_array_mut().unwrap();
    let scenario = nodes.iter_mut().find(|node| node["id"] == "scenario:billing.partial/part").unwrap();
    scenario["blocks"] = json!([{"type": "mockup", "part": {"id": "p", "kind": "mockup", "name": "refund-sheet.png", "title": "Mockup “Refund sheet”", "alt": "Mockup",
        "picture": {"url": "/files?path=files/images/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.png", "width": 1170, "height": 2532, "bytes": 9}}}]);
    let mut app = card_screen(plan_view_with(map, Lang::Es), Lang::Es);
    press(&mut app, KeyCode::Enter);
    go_to(&mut app, "Part of an order");
    let screen = rendered(&mut app, 160, 40);
    assert!(screen.contains("▣ Mockup “Refund sheet” 1170×2532 · o la abre"), "{screen}");
    let sent = app.spawned.borrow().len();
    press(&mut app, KeyCode::Char('o'));
    assert!(app.spawned.borrow().len() > sent, "o hands the mockup to the Mac's image viewer");
}

fn link_action(key: &str) -> Value {
    let mut edit = action("", "Editar", "e");
    edit["link"] = json!({"kind": "view", "key": key});
    edit
}

fn steps_block() -> Value {
    json!({"type": "steps", "lanes": [
        {"kind": "given", "label": "Partiendo de", "steps": [{"text": "a paid order of 30 EUR", "mark": null, "table": []}]},
        {"kind": "when", "label": "Cuando", "steps": [{"text": "the order is refunded", "mark": null, "table": []}]},
        {"kind": "then", "label": "Entonces", "steps": [{"text": "the customer receives 30 EUR", "mark": null, "table": []}]}]})
}

/// The map of a plan whose nodes open their editors: the way the daemon lays them out for a plan that waits.
fn editable_map() -> Value {
    let mut map = plan_map(Lang::Es);
    for node in map["nodes"].as_array_mut().unwrap() {
        let id = node["id"].as_str().unwrap().to_owned();
        match id.as_str() {
            "component:billing" => node["blocks"] = json!([{"type": "facts", "items": [{"label": "Posee", "value": "`src/billing/**`"}]}]),
            "spec:billing.partial" => {
                node["blocks"] = json!([{"type": "text", "text": "A customer can get back part of what they paid."}, {"type": "diagram", "title": "Refund flow", "code": "flowchart LR\n  order --> refund\n"}]);
                let mut edit = action("", "Editar", "e");
                edit["presentation"] = json!("menu");
                edit["options"] = json!([
                    {"id": "choice-0", "label": "La spec", "style": "plain", "input": {"kind": "none"}, "link": {"kind": "view", "key": "task_specs:t-1:spec:billing.partial"}},
                    {"id": "choice-1", "label": "Diagrama “Refund flow”", "style": "plain", "input": {"kind": "none"}, "link": {"kind": "view", "key": "task_specs:t-1:spec:billing.partial:diagram:refund-flow"}}]);
                node["actions"][0] = edit;
            }
            "scenario:billing.refund/full" => {
                node["blocks"] = json!([steps_block()]);
                node["actions"][0] = link_action("task_specs:t-1:scenario:billing.refund/full");
            }
            "scenario:billing.partial/two" => node["actions"][0] = link_action("task_specs:t-1:scenario:billing.partial/two"),
            "decision:keep-ledger" => {
                node["title"] = json!("A refund never exceeds what is left of its order");
                node["actions"][0] = link_action("task_specs:t-1:decision:keep-ledger");
            }
            _ => {}
        }
    }
    map
}

fn field(id: &str, label: &str, kind: &str, value: Value) -> Value {
    json!({"id": id, "label": label, "kind": {"kind": kind, "placeholder": null}, "value": value, "required": true, "reload_on_change": false})
}

fn form_view(key: &str, fields: Vec<Value>) -> views::View {
    let mut value = super::parity::view_fixture("card-question.json");
    let mut submit = action("spec_edit:t-1@1~save", "Guardar", "s");
    submit["stamp"] = json!("Guardado");
    value["key"] = json!(key);
    value["tabs"] = json!([]);
    value["title"] = json!("Editor");
    value["sections"] = json!([{"id": "form", "collapsed": false, "items": [{"type": "form", "id": "spec_edit", "fields": fields, "submit": submit}]}]);
    serde_json::from_value(value).unwrap_or_else(|error| panic!("{error}"))
}

fn scenario_form(key: &str, title: &str, steps: &str) -> views::View {
    form_view(key, vec![
        field("title", "Título", "text", json!(title)),
        field("id", "Identificador", "text", json!("full")),
        field("steps", "Pasos", "steps", json!(steps)),
        field("judged", "De juicio", "toggle", json!(false)),
    ])
}

const FULL_REFUND: &str = "Given a paid order of 30 EUR\nWhen the order is refunded\nThen the customer receives 30 EUR";

fn editor_app(width_node: &str) -> App {
    let mut app = card_screen(plan_view_with(editable_map(), Lang::Es), Lang::Es);
    press(&mut app, KeyCode::Enter);
    go_to(&mut app, width_node);
    app
}

fn edit_with(app: &mut App, form: views::View) {
    press(app, KeyCode::Char('e'));
    if app.card_menu.is_some() {
        press(app, KeyCode::Char('1'));
    }
    arrives(app, form);
}

fn editor_screen(app: &mut App) -> String {
    rendered(app, 160, 40)
}

// spec: task-specs-screen.editor/editor-in-the-map
#[test]
fn the_editor_opens_beside_the_tree_and_says_where_the_node_lives() {
    let cases = [
        ("same time", "task_specs:t-1:scenario:billing.partial/two", "billing · posee src/billing/** › Partial refunds › Two refunds at the same time", "A customer can get back part of what they paid."),
        ("Partial refunds", "task_specs:t-1:spec:billing.partial", "billing · posee src/billing/** › Partial refunds", "A customer can get back part of what they paid."),
        ("A refund never exceeds", "task_specs:t-1:decision:keep-ledger", "Decisiones › A refund never exceeds what is left of its order", ""),
    ];
    for (find, key, path, explanation) in cases {
        let mut app = editor_app(find);
        let form = if key.contains("scenario") { scenario_form(key, "Two refunds at the same time", FULL_REFUND) } else { form_view(key, vec![field("title", "Título", "text", json!("A title"))]) };
        edit_with(&mut app, form);
        let screen = editor_screen(&mut app);
        assert!(screen.contains(path), "the editor says where the node lives: {path}\n{screen}");
        assert!(screen.contains("COMPONENTES") || screen.contains("Componentes"), "the tree stays on the left:\n{screen}");
        assert!(explanation.is_empty() || screen.contains(explanation), "the explanation of the spec:\n{screen}");
        assert!(screen.contains("Título"), "the form's fields:\n{screen}");
        if key.contains("scenario") {
            assert!(screen.contains("Identificador") && screen.contains("De juicio") && screen.contains("Partiendo de") && screen.contains("Entonces"), "{screen}");
        }
    }
}

// spec: task-specs-screen.editor/step-lanes
#[test]
fn steps_are_rows_in_their_lanes_and_never_show_a_keyword() {
    let mut app = editor_app("Full refund");
    edit_with(&mut app, scenario_form("task_specs:t-1:scenario:billing.refund/full", "Full refund", FULL_REFUND));
    let screen = editor_screen(&mut app);
    for lane in ["Partiendo de", "Cuando", "Entonces"] {
        assert!(screen.contains(lane), "{lane}:\n{screen}");
    }
    let editor_side: String = screen.lines().map(|row| row.chars().skip(52).collect::<String>()).collect::<Vec<_>>().join("\n");
    for keyword in ["Given ", "When ", "Then ", "And "] {
        assert!(!editor_side.contains(keyword), "{keyword} is typed in a row:\n{editor_side}");
    }
    for _ in 0..4 {
        press(&mut app, KeyCode::Char('j'));
    }
    press(&mut app, KeyCode::Char('a'));
    type_text(&mut app, "nothing is left to refund");
    press(&mut app, KeyCode::Enter);
    let editor = app.shell.as_ref().and_then(|shell| shell.editor.as_ref()).expect("the editor is open");
    let values = editor.values();
    assert_eq!(values["steps"], "Given a paid order of 30 EUR\nWhen the order is refunded\nThen the customer receives 30 EUR\nAnd nothing is left to refund", "{values:?}");
    press(&mut app, KeyCode::Char('K'));
    let values = app.shell.as_ref().and_then(|shell| shell.editor.as_ref()).unwrap().values();
    assert_eq!(values["steps"], "Given a paid order of 30 EUR\nWhen the order is refunded\nThen nothing is left to refund\nAnd the customer receives 30 EUR", "{values:?}");
    press(&mut app, KeyCode::Char('x'));
    let values = app.shell.as_ref().and_then(|shell| shell.editor.as_ref()).unwrap().values();
    assert_eq!(values["steps"], "Given a paid order of 30 EUR\nWhen the order is refunded\nThen the customer receives 30 EUR", "{values:?}");
}

fn saved_full_refund() -> App {
    let mut app = editor_app("Full refund");
    edit_with(&mut app, scenario_form("task_specs:t-1:scenario:billing.refund/full", "Full refund", FULL_REFUND));
    for _ in 0..4 {
        press(&mut app, KeyCode::Char('j'));
    }
    press(&mut app, KeyCode::Char('a'));
    type_text(&mut app, "nothing is left to refund");
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('s'));
    app
}

fn save_request(app: &App) -> Value {
    let sent = app.posted.borrow().iter().filter(|(_, body)| body["action_id"].as_str().is_some_and(|id| id.contains("~save"))).cloned().collect::<Vec<_>>();
    assert_eq!(sent.len(), 1, "{sent:?}");
    sent[0].1.clone()
}

// spec: task-specs-screen.editor/saved-as-the-daemon-reads-them
#[test]
fn saving_sends_the_steps_in_order_one_per_line_and_shows_them_marked_as_saving() {
    let mut app = saved_full_refund();
    let request = save_request(&app);
    assert_eq!(request["input"]["fields"]["steps"], "Given a paid order of 30 EUR\nWhen the order is refunded\nThen the customer receives 30 EUR\nAnd nothing is left to refund", "{request}");
    let screen = rendered(&mut app, 160, 40);
    assert!(screen.contains("nothing is left to refund") && screen.contains("guardando"), "the new steps at once, marked:\n{screen}");
    assert!(app.shell.as_ref().is_some_and(|shell| shell.editor.is_none()), "the editor gave way to the detail");
}

// spec: task-specs-screen.editor/refusal-keeps-the-typing
#[test]
fn a_refused_save_opens_the_editor_again_with_everything_typed_and_the_message_by_the_field() {
    let mut app = saved_full_refund();
    let request = save_request(&app);
    let reply = view_action_result(json!({"outcome": "rejected", "field": "steps", "message": "A scenario needs a Then step"})).ok().unwrap();
    app.on_msg(Msg::ViewAction { request, result: Ok(reply) });
    let editor = app.shell.as_ref().and_then(|shell| shell.editor.as_ref()).expect("the editor is open again");
    assert!(editor.values()["steps"].as_str().unwrap().ends_with("And nothing is left to refund"));
    let screen = rendered(&mut app, 160, 40);
    assert!(screen.contains("nothing is left to refund") && screen.contains("A scenario needs a Then step"), "{screen}");
    let message_row = screen.lines().position(|row| row.contains("A scenario needs a Then step")).unwrap();
    let steps_row = screen.lines().position(|row| row.contains("nothing is left to refund")).unwrap();
    assert!(message_row > steps_row, "the message is under the steps:\n{screen}");
}

// spec: task-specs-screen.editor/leave-the-editor
#[test]
fn esc_leaves_a_clean_editor_at_once_and_asks_before_discarding_a_changed_one() {
    let mut app = editor_app("same time");
    edit_with(&mut app, scenario_form("task_specs:t-1:scenario:billing.partial/two", "Two refunds at the same time", FULL_REFUND));
    press(&mut app, KeyCode::Esc);
    assert!(app.shell.as_ref().is_some_and(|shell| shell.editor.is_none()) && app.modal.is_none(), "nothing changed, nothing asked");
    assert!(rendered(&mut app, 160, 40).contains("Two refunds at the same time"));

    edit_with(&mut app, scenario_form("task_specs:t-1:scenario:billing.partial/two", "Two refunds at the same time", FULL_REFUND));
    press(&mut app, KeyCode::Char('e'));
    for _ in 0..4 {
        press(&mut app, KeyCode::Backspace);
    }
    type_text(&mut app, "Two refunds");
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Esc);
    let modal = app.modal.as_ref().expect("it asks first");
    assert_eq!(modal.title, "¿Descartar los cambios de “Two refunds at the same time”?");
    assert!(app.shell.as_ref().is_some_and(|shell| shell.editor.is_some()), "still the editor");
    press(&mut app, KeyCode::Enter);
    assert!(app.shell.as_ref().is_some_and(|shell| shell.editor.is_none()), "confirming shows the detail");
}

// spec: task-specs-screen.editor/diagram-editor
#[test]
fn a_diagram_is_edited_with_its_text_and_its_drawing_under_it() {
    let mut app = editor_app("Partial refunds");
    let form = form_view("task_specs:t-1:spec:billing.partial:diagram:refund-flow", vec![field("code", "Mermaid", "mermaid", json!("flowchart LR\n  order --> refund\n"))]);
    press(&mut app, KeyCode::Char('e'));
    let menu = app.card_menu.as_ref().expect("a menu offers the spec and its diagram");
    assert_eq!(menu.entries.len(), 2);
    press(&mut app, KeyCode::Char('2'));
    arrives(&mut app, form);
    let screen = editor_screen(&mut app);
    assert!(screen.contains("billing · posee src/billing/**") && screen.contains("Diagrama “Refund flow”"), "{screen}");
    assert!(screen.contains("flowchart LR") && screen.contains("order --> refund"), "the Mermaid text:\n{screen}");
    let under_the_text = screen.split("order --> refund").nth(1).expect("the Mermaid text is shown");
    assert!(under_the_text.contains('┌') && under_the_text.contains("refund"), "the drawing under it:\n{screen}");
}

/// The path line of the editor, joined back when it wraps: from its component to its scenario.
fn path_line(screen: &str) -> String {
    let rows: Vec<&str> = screen.lines().collect();
    let first = rows.iter().position(|row| row.contains("billing · posee")).unwrap_or_else(|| panic!("no path line:\n{screen}"));
    let from = |row: &str| row.split_once("billing · posee").map_or(row.to_owned(), |(_, rest)| format!("billing · posee{rest}"));
    let body = |row: &str| row.trim_matches(|character| character == '│' || character == ' ').to_owned();
    let mut line = body(&from(rows[first]));
    let mut next = first + 1;
    while !line.ends_with("same time") && next < rows.len() {
        line = format!("{line} {}", body(rows[next]));
        next += 1;
    }
    line
}

// spec: task-specs-screen.editor/narrow-editor
#[test]
fn below_100_columns_the_editor_takes_the_width_and_esc_returns_to_the_tree() {
    let mut app = editor_app("same time");
    edit_with(&mut app, scenario_form("task_specs:t-1:scenario:billing.partial/two", "Two refunds at the same time", FULL_REFUND));
    let screen = rendered(&mut app, 80, 30);
    let narrow = path_line(&screen);
    assert_eq!(narrow, "billing · posee src/billing/** › Partial refunds › Two refunds at the same time", "{screen}");
    assert!(screen.lines().any(|row| row.starts_with("│▌Two refunds at the same time")), "the editor starts at the left edge:\n{screen}");
    let mut wide = editor_app("same time");
    edit_with(&mut wide, scenario_form("task_specs:t-1:scenario:billing.partial/two", "Two refunds at the same time", FULL_REFUND));
    assert_eq!(path_line(&rendered(&mut wide, 160, 30)), narrow, "the same path line at full width");
    assert!(screen.contains("Título") && screen.contains("Entonces"), "{screen}");
    assert!(!screen.contains("COMPONENTES"), "the tree gave way:\n{screen}");
    press(&mut app, KeyCode::Esc);
    assert_eq!(selected(&app), "scenario:billing.partial/two");
    assert!(app.shell.as_ref().is_some_and(|shell| shell.editor.is_none()));
}

fn delivery_map() -> Value {
    let mut map = plan_map(Lang::Es);
    map["stage"] = json!("Entrega · 6 escenarios validados");
    let nodes = map["nodes"].as_array_mut().unwrap();
    let limit = nodes.iter().position(|node| node["id"] == "scenario:billing.refund/limit").unwrap();
    let full = nodes.iter().position(|node| node["id"] == "scenario:billing.refund/full").unwrap();
    nodes[limit]["state"] = json!({"icon": "warning", "tone": "warning", "text": "sin validar"});
    nodes[limit]["mark"] = json!({"change": "new", "symbol": "!", "word": "sin validar"});
    nodes[limit]["blocks"] = json!([
        {"type": "lines", "label": "Comprobaciones", "lines": [{"text": "A refund over the limit is refused", "state": {"icon": "warning", "tone": "warning", "text": "sin validar"}}]},
        {"type": "lines", "label": "Tests", "lines": [{"text": "refund_limit_test", "state": {"icon": "check", "tone": "success", "text": "pasa"}}]},
        {"type": "lines", "label": "Juicios", "lines": [{"text": "The message says how much is left", "detail": "juicio"}]}]);
    nodes[full]["state"] = json!({"icon": "check", "tone": "success", "text": "validado"});
    let node = nodes.remove(limit);
    nodes.insert(full, node);
    map
}

// spec: task-specs-screen.navigation/delivery-states
#[test]
fn a_deliverys_map_says_in_words_which_scenario_was_not_validated_and_holds_its_checks() {
    let mut app = card_screen(plan_view_with(delivery_map(), Lang::Es), Lang::Es);
    press(&mut app, KeyCode::Enter);
    go_to(&mut app, "A refund has a limit");
    let screen = rendered(&mut app, 160, 40);
    let rows: Vec<&str> = screen.lines().collect();
    let limit = rows.iter().position(|row| row.contains("A refund has a limit") && row.contains("sin validar") && row.contains('!')).unwrap_or_else(|| panic!("the unvalidated scenario's line:\n{screen}"));
    let full = rows.iter().position(|row| row.contains("Full refund") && row.contains("validado")).unwrap_or_else(|| panic!("{screen}"));
    assert!(limit < full, "it comes first in its spec:\n{screen}");
    for word in ["Comprobaciones", "Tests", "refund_limit_test", "Juicios", "juicio"] {
        assert!(screen.contains(word), "{word}:\n{screen}");
    }
}

// spec: task-specs-screen.navigation/mockup-as-image
#[test]
fn with_graphics_a_mockup_is_its_line_followed_by_the_image_drawn_whole() {
    const ROUTE: &str = "/files?path=files/images/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.png";
    let mut map = plan_map(Lang::Es);
    let scenario = map["nodes"].as_array_mut().unwrap().iter_mut().find(|node| node["id"] == "scenario:billing.partial/part").unwrap();
    scenario["blocks"] = json!([{"type": "mockup", "part": {"id": "p", "kind": "mockup", "name": "refund-sheet.png", "title": "Mockup “Refund sheet”", "alt": "Mockup",
        "picture": {"url": ROUTE, "width": 1170, "height": 2532, "bytes": 9}}}]);
    let mut app = card_screen(plan_view_with(map, Lang::Es), Lang::Es);
    app.pictures.picker.as_mut().unwrap().set_protocol_type(ratatui_image::picker::ProtocolType::Kitty);
    press(&mut app, KeyCode::Enter);
    go_to(&mut app, "Part of an order");
    rendered(&mut app, 160, 50);
    let load = app.pictures.loader();
    app.on_msg(Msg::File { route: ROUTE.into(), result: Ok(load(files::png(1170, 2532))) });
    let screen = rendered(&mut app, 160, 50);
    assert!(screen.contains("▣ Mockup “Refund sheet” 1170×2532") && !screen.contains("o la abre"), "{screen}");
    assert!(screen.contains("\x1b_G"), "the image goes out as graphics through the terminal's one piece for images: {screen:?}");
    const PLACEHOLDER: char = '\u{10EEEE}';
    let rows: Vec<&str> = screen.lines().collect();
    let line = rows.iter().position(|row| row.contains("▣ Mockup “Refund sheet” 1170×2532")).expect("the mockup's line");
    let drawn: Vec<usize> = rows.iter().enumerate().filter(|(_, row)| row.contains(PLACEHOLDER)).map(|(at, _)| at).collect();
    let (first, last) = (*drawn.first().expect("the image takes rows"), *drawn.last().unwrap());
    assert!(first > line, "the image follows its line: line {line}, image from {first}");
    assert!(rows[line + 1..first].iter().all(|row| !row.contains('\x1b')), "nothing is drawn between the line and the image");
    assert_eq!(drawn, (first..=last).collect::<Vec<_>>(), "the image fills the rows reserved for it with no gap");
    assert!(drawn.len() >= 2 && last < rows.len() - 3, "the image is drawn whole inside the pane: rows {first}..={last} of {}", rows.len());
    let widths: Vec<usize> = drawn.iter().map(|at| rows[*at].chars().filter(|character| *character == PLACEHOLDER).count()).collect();
    assert!(widths[0] > 0 && widths.iter().all(|width| *width == widths[0]), "every reserved row holds the whole width of the image: {widths:?}");
    let font = app.pictures.picker.as_ref().unwrap().font_size();
    let (drawn_width, drawn_height) = (widths[0] as f64 * f64::from(font.width), drawn.len() as f64 * f64::from(font.height));
    let whole = (drawn_width / drawn_height) / (1170.0 / 2532.0);
    assert!((0.95..=1.05).contains(&whole), "the reserved rows keep the proportions of the whole image: {} columns by {} rows", widths[0], drawn.len());
    assert_eq!(rows.iter().map(|row| row.matches("\x1b_G").count()).filter(|count| *count > 0).count(), 1, "one graphics command starts the image, on its first row");
    assert!(rows[first].contains("\x1b_G"), "the command is on the first row of the image");
}

// spec: task-specs-screen.navigation/edit-button-opens-the-map
#[test]
fn the_edit_the_specs_button_of_a_plan_card_opens_the_map_with_the_summary_selected() {
    let mut view = plan_view(Lang::Es);
    let mut value = serde_json::to_value(&view).unwrap();
    let mut button = link_action("task_specs:t-1");
    button["label"] = json!("Editar las specs");
    button["key"] = json!("3");
    value["sections"][0]["items"][0]["actions"].as_array_mut().unwrap().push(button);
    view = serde_json::from_value(value).unwrap();
    let mut app = card_screen(view, Lang::Es);
    press(&mut app, KeyCode::Char('3'));
    let mut editor = plan_view_with(plan_map(Lang::Es), Lang::Es);
    editor.key = "task_specs:t-1".into();
    editor.tabs.clear();
    editor.sections.retain(|section| section.id == "spec_map");
    for section in &mut editor.sections {
        section.tab = None;
    }
    arrives(&mut app, editor);
    assert!(app.shell.is_some(), "the map opened");
    assert_eq!(selected(&app), "summary");
    let screen = rendered(&mut app, 160, 40);
    assert!(screen.contains("Resumen") && screen.contains("COMPONENTES"), "{screen}");
}

fn approve_asks_first(lang: Lang) -> App {
    let mut value = plan_value(plan_map(lang), lang);
    let approve = &mut value["sections"][0]["items"][0]["actions"][0];
    approve.as_object_mut().unwrap().remove("option_id");
    approve["presentation"] = json!("menu");
    approve["description"] = json!("Tienes 3 cambios pedidos sin enviar");
    approve["options"] = json!([
        {"id": "send", "label": "Enviarlos en vez de aprobar", "style": "plain", "input": {"kind": "none"}},
        {"id": "drop", "label": "Aprobar y descartarlos", "style": "plain", "input": {"kind": "none"}}]);
    let mut app = card_screen(plan_view_of(value), lang);
    press(&mut app, KeyCode::Enter);
    app
}

// spec: task-specs-screen.requested-changes/approve-asks-first
#[test]
fn esc_on_the_approve_menu_sends_nothing_and_each_choice_sends_its_own_option() {
    let mut app = approve_asks_first(Lang::Es);
    press(&mut app, KeyCode::Char('1'));
    let menu = app.card_menu.as_ref().expect("approving with unsent changes opens a menu");
    assert_eq!(menu.title, "Tienes 3 cambios pedidos sin enviar");
    let labels: Vec<&str> = menu.entries.iter().map(|(_, option)| option.as_ref().map_or("", |option| option.label.as_str())).collect();
    assert_eq!(labels, ["Enviarlos en vez de aprobar", "Aprobar y descartarlos"]);
    press(&mut app, KeyCode::Esc);
    assert!(app.card_menu.is_none(), "Esc closes the menu");
    assert!(app.posted.borrow().is_empty(), "nothing is sent: {:?}", app.posted.borrow());

    for (key, option) in [('1', "send"), ('2', "drop")] {
        let mut app = approve_asks_first(Lang::Es);
        press(&mut app, KeyCode::Char('1'));
        press(&mut app, KeyCode::Char(key));
        let sent = app.posted.borrow().clone();
        assert_eq!(sent.len(), 1, "{option}: {sent:?}");
        assert_eq!(sent[0].1["option_id"], option);
    }
}

// spec: task-specs-screen.requested-changes/approve-asks-first
#[test]
fn the_approve_menu_is_drawn_below_the_map_with_its_question_and_both_options() {
    let mut app = approve_asks_first(Lang::Es);
    press(&mut app, KeyCode::Char('1'));
    let screen = rendered(&mut app, 100, 40);
    for text in ["TIENES 3 CAMBIOS PEDIDOS SIN ENVIAR", "Enviarlos en vez de aprobar", "Aprobar y descartarlos", "COMPONENTES"] {
        assert!(screen.contains(text), "{text}:\n{screen}");
    }
}

// spec: task-specs-screen.requested-changes/shown-on-its-node
#[test]
fn on_a_narrow_tree_the_notes_give_way_before_the_title_of_a_node_with_a_requested_change_is_cut() {
    let mut map = plan_map(Lang::Es);
    let nodes = map["nodes"].as_array_mut().unwrap();
    let scenario = nodes.iter_mut().find(|node| node["id"] == "scenario:billing.partial/two").unwrap();
    scenario["blocks"] = json!([{"type": "requested", "label": "Tu petición", "text": "What if a partial refund already exists?", "actions": []}]);
    scenario["state"] = json!({"icon": "check", "tone": "success", "text": "validado por un agente"});
    let mut app = card_screen(plan_view_with(map, Lang::Es), Lang::Es);
    press(&mut app, KeyCode::Enter);
    go_to(&mut app, "same time");
    let screen = rendered(&mut app, 70, 40);
    let line = lines_with(&screen, "Two refunds at the same time");
    assert!(line.iter().any(|line| line.contains("✎ pedido") && !line.contains("validado por")), "the state gives way, the title and the pencil stay:\n{screen}");
}

// spec: task-specs-screen.requested-changes/shown-on-its-node
#[test]
fn the_tree_line_of_a_node_with_a_requested_change_holds_the_pencil_and_its_word() {
    let mut map = plan_map(Lang::Es);
    let nodes = map["nodes"].as_array_mut().unwrap();
    let scenario = nodes.iter_mut().find(|node| node["id"] == "scenario:billing.partial/two").unwrap();
    scenario["blocks"] = json!([{"type": "requested", "label": "Tu petición", "text": "What if a partial refund already exists?", "actions": []}]);
    let mut app = card_screen(plan_view_with(map, Lang::Es), Lang::Es);
    press(&mut app, KeyCode::Enter);
    go_to(&mut app, "same time");
    let screen = rendered(&mut app, 160, 40);
    let marked = lines_with(&screen, "Two refunds at the same time");
    assert!(marked.iter().any(|line| line.contains("✎ pedido")), "the scenario's tree line holds the pencil:\n{screen}");
    assert!(!lines_with(&screen, "Part of an order").iter().any(|line| line.contains('✎')), "only the node with a request holds it:\n{screen}");
    assert!(screen.contains("✎ Tu petición") && screen.contains("What if a partial refund already exists?"), "the detail holds the request:\n{screen}");
}
