//! The map of a task's specs in the terminal, the suite of the component `task-specs-screen`: how it
//! is drawn, how it is moved through, and what it asks of the daemon.
use super::screens::{card_screen, rendered};
use super::*;
use crate::i18n::Lang;
use alondra_view_model as views;
use ratatui::style::Color;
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
    let mut ask = action("requested_change:t-1@1~ask", if es { "Pedir un cambio" } else { "Request a change" }, "c");
    ask["input"] = json!({"kind": "text", "placeholder": if es { "¿Qué debería cambiar?" } else { "What should change?" }, "required": true, "multiline": true, "secret": false});
    let mut level = action("spec_edit:t-1@1~level", if es { "Cambiar el nivel" } else { "Change the level" }, "N");
    level["presentation"] = json!("menu");
    level["options"] = json!([{"id": "none", "label": if es { "Ninguno" } else { "None" }, "style": "plain", "input": {"kind": "none"}},
        {"id": "light", "label": if es { "Ligero" } else { "Light" }, "style": "plain", "description": if es { "Actual" } else { "Current" }, "input": {"kind": "none"}},
        {"id": "full", "label": if es { "Completo" } else { "Full" }, "style": "plain", "input": {"kind": "none"}}]);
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
        node("files", None, "group", if es { "Archivos" } else { "Files" }, Value::Null, ""),
        node("file:specs/billing/partial.feature", Some("files"), "file", "specs/billing/partial.feature", mark("new", "+", new), ""),
    ];
    for node in nodes.iter_mut().filter(|node| node["kind"] != "summary" && node["kind"] != "group") {
        node["actions"] = json!([ask]);
    }
    for node in nodes.iter_mut().filter(|node| node["id"] == "files") {
        node["open"] = json!(false);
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

pub(super) fn plan_view_of(value: Value) -> views::View {
    serde_json::from_value(value).unwrap_or_else(|error| panic!("{error}"))
}

pub(super) fn plan_value(map: Value, lang: Lang) -> Value {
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

// spec: task-specs-screen/navigation/announces-the-map [unit]
#[test]
fn the_terminal_announces_that_it_draws_the_map_when_the_daemon_supports_it() {
    let service: views::Service = serde_json::from_value(json!({"version": "1", "views_protocol": {"min": 1, "max": 1}, "capabilities": ["probata_map", "spec_fields", "something_newer"]})).unwrap();
    let announced = crate::client::announced_capabilities(Some(&service)).query();
    assert!(announced.split(',').any(|capability| capability == "probata_map"), "{announced}");
    assert!(!announced.split(',').any(|capability| capability == "spec_map"), "{announced}");
    assert!(!announced.contains("something_newer"), "only what the terminal draws: {announced}");
    let without = crate::client::announced_capabilities(None).query();
    assert!(!without.contains("probata_map"), "{without}");
}

// spec: task-specs-screen/navigation/layout [unit]
#[test]
fn the_map_at_160_columns_shows_its_header_summary_tree_and_the_detail_of_the_summary() {
    let mut app = opened(Lang::Es);
    let screen = rendered(&mut app, 160, 40);
    for wanted in ["Plan por aprobar · Ligero", "2 componentes · 3 specs · 5 escenarios: 4 nuevos, 1 cambiado · 1 decisión · 1 diagrama · 1 mockup", "COMPONENTES", "billing", "ledger", "DECISIONES", "ARCHIVOS"] {
        assert!(screen.contains(wanted), "lacks «{wanted}»:\n{screen}");
    }
    let rows: Vec<&str> = screen.lines().collect();
    let at = |needle: &str| rows.iter().position(|row| row.contains(needle)).unwrap_or_else(|| panic!("lacks «{needle}»:\n{screen}"));
    assert!(at("Resumen") < at("COMPONENTES") && at("COMPONENTES") < at("billing") && at("billing") < at("ledger") && at("ledger") < at("DECISIONES") && at("DECISIONES") < at("ARCHIVOS"), "{screen}");
    assert!(screen.contains("┌ Resumen"), "the detail on the right is the summary's:\n{screen}");
    let keys = draw::footer_keys(&app);
    for (key, label) in [("j/k", "mover"), ("Shift+N", "Cambiar el nivel"), ("c", "Pedir un cambio")] {
        assert!(keys.iter().any(|(k, l)| k == key && l == label), "the keys row lacks {key} {label}: {keys:?}");
    }
}

#[test]
fn the_keys_row_at_80_columns_keeps_the_keys_that_ask_for_changes_and_send_them() {
    let mut map = plan_map(Lang::Es);
    map["actions"][1]["label"] = json!("Enviar los cambios pedidos");
    let mut app = card_screen(plan_view_with(map, Lang::Es), Lang::Es);
    press(&mut app, KeyCode::Enter);
    let row: String = draw::foot_lines(&app, 80).iter().flat_map(|line| line.spans.iter().map(|span| span.content.as_ref())).collect();
    assert!(row.contains("s Enviar los cambios pedidos"), "{row}");
    assert!(row.contains("c Pedir un cambio"), "{row}");
}

// spec: task-specs-screen/navigation/marks-with-words [unit]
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

// spec: task-specs-screen/navigation/moving-asks-nothing [unit]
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

// spec: task-specs-screen/navigation/open-and-close [unit]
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

pub(super) fn arrives(app: &mut App, view: views::View) {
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

// spec: task-specs-screen/navigation/selection-survives-a-new-map [unit]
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

// spec: task-specs-screen/navigation/search [unit]
// spec: task-specs-screen/navigation/search-without-results [unit]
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

// spec: task-specs-screen/navigation/narrow [unit]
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

// spec: task-specs-screen/navigation/diagrams-drawn [unit]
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

/// The map with a generated diagram on its summary, drawn at `columns`.
fn with_generated(code: &str, list: &[String], columns: u16) -> String {
    let mut map = plan_map(Lang::Es);
    map["nodes"][0]["blocks"] = json!([{"type": "diagram", "title": "Specs", "code": code, "origin": "Generado de las specs", "list": list}]);
    let mut app = card_screen(plan_view_with(map, Lang::Es), Lang::Es);
    press(&mut app, KeyCode::Enter);
    rendered(&mut app, columns, 400);
    if columns < 100 {
        press(&mut app, KeyCode::Enter);
    }
    rendered(&mut app, columns, 400)
}

/// `screen` as one line of words, so a text wrapped in two rows is still found whole.
fn unwrapped(screen: &str) -> String {
    let detail = screen.lines().map(|row| row.rsplit('│').find(|cell| !cell.trim().is_empty()).unwrap_or_default());
    detail.flat_map(str::split_whitespace).collect::<Vec<_>>().join(" ")
}

// spec: task-specs-screen/diagrams/too-large [unit]
#[test]
fn a_diagram_that_does_not_fit_is_read_as_a_list() {
    let boxes = |n: usize| (0..n).map(|i| format!("  n{i}[\"~ The refund of order number {i} · changed\"]\n")).collect::<String>();
    let specs: String = (1..=40).map(|i| format!("  n0 --> n{i}\n  n{i} --> n{}\n", i + 40)).collect();
    let tree = (format!("flowchart LR\n{}{specs}", boxes(81)), (0..=80).map(|i| format!("{}~ The refund of order number {i} · changed", if i == 0 { "" } else { "└ " })).collect::<Vec<_>>(), 160);
    let states: String = (0..120).map(|i| format!("  state \"step {i}\" as n{i}\n")).chain((0..119).map(|i| format!("  n{i} --> n{} : next\n", i + 1))).collect();
    let machine = (format!("stateDiagram-v2\n{states}"), (0..120).map(|i| format!("step {i}")).chain((0..119).map(|i| format!("step {i} → step {}: next", i + 1))).collect(), 160);
    let links: String = (0..12).flat_map(|i| (i + 1..12).map(move |j| (i, j))).map(|(i, j)| format!("  n{i} -->|depends on| n{j}\n")).collect();
    let named: String = (0..12).map(|i| format!("  n{i}[\"component-number-{i}\"]\n")).collect();
    let said = (0..12).map(|i| format!("component-number-{i}")).chain((0..12).flat_map(|i| (i + 1..12).map(move |j| format!("component-number-{i} → component-number-{j}: depends on")))).collect();
    for (code, list, columns) in [tree, machine, (format!("flowchart LR\n{named}{links}"), said, 80)] {
        let screen = with_generated(&code, &list, columns);
        let words = unwrapped(&screen);
        assert!(words.contains("El diagrama no cabe aquí; esto es lo que muestra"), "{screen}");
        assert!(words.contains("Generado de las specs"), "{screen}");
        for line in &list {
            assert!(words.contains(line.as_str()), "lacks «{line}»:\n{screen}");
        }
        assert!(!["flowchart LR", "stateDiagram", "-->"].iter().any(|mermaid| screen.contains(mermaid)), "{screen}");
    }
}

// spec: task-specs-screen/diagrams/signs-in-titles [unit]
#[test]
fn a_title_with_signs_is_drawn_as_it_is_written_and_the_diagram_has_no_error() {
    let title = "Refund \"in full\" [EUR] | 100 %; end -> {a} & (b)";
    let code = "flowchart LR\n  n0[\"billing\"]\n  n1[\"+ Refund #34;in full#34; #91;EUR#93; #124; 100 #37;#59; end -#62; #123;a#125; #38; (b)\"]\n  n0 --> n1";
    let list = ["billing".to_owned(), format!("└ + {title}")];
    let screen = with_generated(code, &list, 160);
    assert!(screen.contains(&format!("+ {title}")) && screen.contains('┌'), "it is drawn:\n{screen}");
    assert!(!screen.contains("error") && !screen.contains("no cabe"), "{screen}");
}

// spec: task-specs-screen/navigation/every-node-reachable [unit]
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

// spec: task-specs-screen/navigation/folded-in-the-card-pane [unit]
#[test]
fn the_inbox_shows_the_specs_of_a_plan_folded_and_says_enter_opens_them() {
    let mut value = plan_value(plan_map(Lang::Es), Lang::Es);
    value["sections"].as_array_mut().unwrap().insert(1, summary_section());
    let mut app = card_screen(plan_view_of(value), Lang::Es);
    let screen = rendered(&mut app, 160, 50);
    let detail: Vec<String> = screen.lines().filter_map(|row| row.split_once("││")).map(|(_, pane)| pane.trim_end_matches('│').split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    let at = |line: &str| detail.iter().position(|row| row == line).unwrap_or_else(|| panic!("the pane has no line «{line}»:\n{screen}"));
    let expected = [
        "Se puede devolver parte de un pedido", "Punto 1", "Permitir devoluciones parciales.", "Punto 2", "Limitarlas al importe pagado.", "Specs",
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

// spec: task-specs-screen/probata-map/read-only [unit]
#[test]
fn the_level_is_the_one_thing_the_summary_changes() {
    let mut app = opened(Lang::Es);
    press(&mut app, KeyCode::Char('N'));
    let menu = app.card_menu.as_ref().expect("a menu offers the levels");
    let labels: Vec<&str> = menu.entries.iter().map(|(_, option)| option.as_ref().map_or("", |option| option.label.as_str())).collect();
    assert_eq!(labels, ["Ninguno", "Ligero", "Completo"]);
    let drawn: Vec<String> = view_render::menu_lines(menu, 20).iter().map(|line| line.spans.iter().map(|span| span.content.as_ref()).collect::<String>()).collect();
    let at = drawn.iter().position(|line| line.contains("Ligero")).expect("Ligero is listed");
    assert!(drawn[at + 1].contains("Actual"), "Ligero is marked as the current level: {drawn:?}");
    assert!(!drawn.iter().enumerate().any(|(index, line)| index != at + 1 && line.contains("Actual")), "only Ligero is marked: {drawn:?}");

    let mut map = plan_map(Lang::Es);
    for node in map["nodes"].as_array_mut().unwrap() {
        node["actions"] = json!([]);
    }
    map["actions"] = json!([]);
    let mut approved = card_screen(plan_view_with(map, Lang::Es), Lang::Es);
    press(&mut approved, KeyCode::Enter);
    let keys = draw::footer_keys(&approved);
    assert!(keys.iter().any(|(key, _)| key == "j/k"), "{keys:?}");
    for label in ["Editar", "Añadir", "Quitar del plan", "Cambiar el nivel", "Pedir un cambio"] {
        assert!(!keys.iter().any(|(_, l)| l == label), "{label} is offered: {keys:?}");
    }
}

// spec: task-specs-screen/navigation/before-and-now [unit]
#[test]
fn a_changed_scenario_reads_as_before_above_now_at_every_width() {
    let mut map = plan_map(Lang::Es);
    let scenario = map["nodes"].as_array_mut().unwrap().iter_mut().find(|node| node["id"] == "scenario:billing.partial/two").unwrap();
    let step = |text: &str| json!({"text": text, "mark": null, "table": []});
    scenario["blocks"] = json!([{"type": "steps", "lanes": [{"kind": "then", "label": "Entonces", "steps": [step("the customer receives 30 EUR and a receipt by email")],
        "before": {"label": "Antes", "now": "Ahora", "steps": [step("the customer receives 30 EUR")]}}]},
        {"type": "table", "label": "Ejemplos", "rows": [["paid", "refunded"], ["30", "10"]]}]);
    for width in [160, 80] {
        let mut app = card_screen(plan_view_with(map.clone(), Lang::Es), Lang::Es);
        press(&mut app, KeyCode::Enter);
        rendered(&mut app, width, 40);
        go_to(&mut app, "Two refunds at the same time");
        rendered(&mut app, width, 40);
        if width < 100 {
            press(&mut app, KeyCode::Enter);
        }
        let screen = rendered(&mut app, width, 40);
        let rows: Vec<&str> = screen.lines().collect();
        let at = |needle: &str| rows.iter().position(|row| row.contains(needle)).unwrap_or_else(|| panic!("lacks «{needle}» at {width}:\n{screen}"));
        assert!(at("Antes") < at("the customer receives 30 EUR") && at("the customer receives 30 EUR") < at("Ahora") && at("Ahora") < at("and a receipt"), "{screen}");
        assert!(at("Ejemplos") < at("refunded"), "{screen}");
    }
}

// spec: task-specs-screen/navigation/mockup-as-line [unit]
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

pub(super) fn link_action(key: &str) -> Value {
    let mut edit = action("", "Editar", "e");
    edit["link"] = json!({"kind": "view", "key": key});
    edit
}

fn delivery_map() -> Value {
    let mut map = plan_map(Lang::Es);
    map["stage"] = json!("Entregada · commit 0123456");
    let nodes = map["nodes"].as_array_mut().unwrap();
    let limit = nodes.iter_mut().find(|node| node["id"] == "scenario:billing.refund/limit").unwrap();
    limit["state"] = json!({"icon": "question", "tone": "warning", "text": "sin verificar"});
    limit["blocks"] = json!([{"type": "facts", "items": [
        {"label": "Tests", "value": "tests/refund_limit_test.rs"},
        {"label": "Implementado en", "value": "src/billing/refund.rs"}]}]);
    let full = nodes.iter_mut().find(|node| node["id"] == "scenario:billing.refund/full").unwrap();
    full["state"] = json!({"icon": "check", "tone": "success", "text": "pasado"});
    full["mark"]["word"] = json!("sin cambios");
    map
}

// spec: task-specs-screen/navigation/delivery-states [unit]
#[test]
fn a_deliverys_map_says_each_state_in_words_and_holds_its_files_and_tests() {
    let mut app = card_screen(plan_view_with(delivery_map(), Lang::Es), Lang::Es);
    press(&mut app, KeyCode::Enter);
    go_to(&mut app, "A refund has a limit");
    let screen = rendered(&mut app, 160, 40);
    assert!(lines_with(&screen, "A refund has a limit").iter().any(|row| row.contains("sin verificar")), "{screen}");
    for word in ["Tests", "tests/refund_limit_test.rs", "Implementado en", "src/billing/refund.rs"] {
        assert!(screen.contains(word), "{word}:\n{screen}");
    }
    let unchanged = lines_with(&screen, "Full refund").into_iter().next().unwrap_or_else(|| panic!("{screen}"));
    assert!(unchanged.contains("pasado  · sin cambios"), "the state and the mark of what did not change are not doubled by a separator: {unchanged}");
}

// spec: task-specs-screen/navigation/mockup-as-image [unit]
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

// spec: task-specs-screen/probata-map/task-detail [unit]
#[test]
fn a_button_to_the_tasks_specs_opens_the_map_with_the_summary_selected() {
    let mut view = plan_view(Lang::Es);
    let mut value = serde_json::to_value(&view).unwrap();
    let mut button = link_action("task_specs:t-1");
    button["label"] = json!("Ver las specs");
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

// spec: task-specs-screen/requested-changes/approve-asks-first [unit]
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

// spec: task-specs-screen/requested-changes/approve-asks-first [unit]
#[test]
fn the_approve_menu_is_drawn_below_the_map_with_its_question_and_both_options() {
    let mut app = approve_asks_first(Lang::Es);
    press(&mut app, KeyCode::Char('1'));
    let screen = rendered(&mut app, 100, 40);
    for text in ["TIENES 3 CAMBIOS PEDIDOS SIN ENVIAR", "Enviarlos en vez de aprobar", "Aprobar y descartarlos", "COMPONENTES"] {
        assert!(screen.contains(text), "{text}:\n{screen}");
    }
}

/// The map at 160 columns with `component:billing` selected and marked with `word`.
fn billing_marked(word: &str) -> String {
    let mut map = plan_map(Lang::Es);
    let nodes = map["nodes"].as_array_mut().unwrap();
    nodes.iter_mut().find(|node| node["id"] == "component:billing").unwrap()["mark"] = mark("changed", "~", word);
    let mut app = card_screen(plan_view_with(map, Lang::Es), Lang::Es);
    press(&mut app, KeyCode::Enter);
    go_to(&mut app, "billing");
    rendered(&mut app, 160, 40)
}

#[test]
fn a_mark_too_long_for_its_row_says_how_it_changed_in_the_tree_and_its_counts_under_the_title() {
    let counts = "10 nuevos, 12 cambiados, 13 eliminados; eventos: 11 nuevos, 14 cambiados";
    let screen = billing_marked(counts);
    let rows: Vec<&str> = screen.lines().collect();
    let tree = rows.iter().find(|row| row.contains("▾ billing")).unwrap_or_else(|| panic!("the name is whole:\n{screen}"));
    assert!(tree.split('│').any(|cell| cell.contains("▾ billing") && cell.contains("~ cambiado")), "{screen}");
    let title = rows.iter().position(|row| row.contains("┌ billing")).unwrap_or_else(|| panic!("no detail:\n{screen}"));
    assert!(rows[title].contains("~ cambiado") && !rows[title].contains("eventos"), "{screen}");
    assert!(rows[title + 1].contains(&format!("~ {counts}")), "{screen}");
}

#[test]
fn a_mark_with_room_is_whole_in_the_tree_and_beside_the_title() {
    let screen = billing_marked("1 nuevo, 1 cambiado");
    assert_eq!(screen.matches("~ 1 nuevo, 1 cambiado").count(), 2, "{screen}");
}

// spec: task-specs-screen/requested-changes/shown-on-its-node [unit]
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

// spec: task-specs-screen/requested-changes/shown-on-its-node [unit]
// spec: task-specs-screen/requested-changes/marked-in-the-tree [unit]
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
    assert_eq!(screen.matches('✎').count(), 2, "the tree marks that line and no other; the second pencil heads its detail:\n{screen}");
    assert!(screen.contains("✎ Tu petición") && screen.contains("What if a partial refund already exists?"), "the detail holds the request:\n{screen}");
}

#[test]
fn a_changed_card_on_its_tabs_is_the_one_the_next_poll_asks_about() {
    let mut app = opened(Lang::En);
    let mut card = app.card_view.clone().unwrap();
    card.version = "v-after".into();
    app.on_msg(Msg::ViewCard { key: card.key.clone(), result: Ok(card.clone()) });
    assert!(app.shell.is_some());
    assert_eq!(app.open_views.lock().unwrap().get(&card.key), Some(&card.version));
}

/// A map whose spec «Refunds» changed, with a group of the components the task does not touch.
fn changed_map() -> Value {
    let mut map = plan_map(Lang::Es);
    let nodes = map["nodes"].as_array_mut().unwrap();
    let refunds = nodes.iter_mut().find(|node| node["id"] == "spec:billing.refund").unwrap();
    let long = format!("    Then the refund is refused with {}end of the line", "a long reason ".repeat(12));
    refunds["diff"] = json!({"label": "Diff", "lines": [
        {"kind": "context", "symbol": " ", "text": "  Scenario: A refund has a limit"},
        {"kind": "removed", "symbol": "−", "text": "    When 40 EUR are refunded"},
        {"kind": "added", "symbol": "+", "text": "    When 20 EUR are refunded"},
        {"kind": "gap", "symbol": "⋯", "text": ""},
        {"kind": "added", "symbol": "+", "text": long},
    ]});
    let unchanged = json!({"change": "unchanged", "symbol": "·", "word": "sin cambios"});
    nodes.push(json!({"id": "rest", "kind": "group", "title": "Resto del proyecto", "open": false, "blocks": []}));
    nodes.push(json!({"id": "component:shipping", "parent": "rest", "kind": "component", "title": "shipping", "mark": unchanged, "note": "1 spec", "open": false, "blocks": []}));
    nodes.push(json!({"id": "spec:shipping.parcels", "parent": "component:shipping", "kind": "spec", "title": "Parcels", "mark": unchanged, "note": "2 escenarios", "open": false, "blocks": []}));
    map
}

/// The specs of a task as the terminal opens them: a view of its own, with no tabs.
fn specs_screen(map: Value) -> App {
    let mut view = plan_view_with(map, Lang::Es);
    view.key = "task_specs:t-1".into();
    view.tabs.clear();
    view.sections.retain(|section| section.id == "spec_map");
    for section in &mut view.sections {
        section.tab = None;
    }
    let mut app = card_screen(view.clone(), Lang::Es);
    app.open_shell(view);
    app
}

const PART: &str = "document:i-1:part-2";

fn going_on(mut view: views::View) -> views::View {
    view.sections.push(serde_json::from_value(section("documents", None, json!({"type": "facts", "items": [
        {"label": "Continued", "value": "Part 2 of 2", "link": {"kind": "view", "key": PART}},
    ]}))).unwrap());
    view.sections.last_mut().unwrap().title = Some("Documents".into());
    view
}

/// Presses f, picks the part and lets it arrive: what the terminal shows then.
fn part_opened_with_f(app: &mut App) -> String {
    let before = rendered(app, 160, 40);
    assert!(draw::footer_keys(app).iter().any(|(key, label)| key == "f" && label == "documents"), "{before}");
    press(app, KeyCode::Char('f'));
    let menu = rendered(app, 160, 40);
    assert!(menu.contains("Part 2 of 2"), "{menu}");
    press(app, KeyCode::Char('1'));
    assert_eq!(app.view_navigation.last().map(String::as_str), Some(PART));
    let mut part = plan_view_with(plan_map(Lang::En), Lang::En);
    part.key = PART.into();
    part.tabs.clear();
    part.sections.retain(|section| section.id == "plan");
    part.sections[0].tab = None;
    app.card_view = Some(part);
    app.shell_view_arrived();
    rendered(app, 160, 40)
}

// spec: view-protocol/large-cards/terminal-opens-parts-of-a-map [unit]
#[test]
fn f_opens_the_parts_of_a_map_that_goes_on() {
    let mut view = plan_view_with(plan_map(Lang::En), Lang::En);
    view.key = "task_specs:t-1".into();
    view.tabs.clear();
    view.sections.retain(|section| section.id == "spec_map");
    view.sections[0].tab = None;
    let view = going_on(view);
    let mut app = card_screen(view.clone(), Lang::En);
    app.open_shell(view);
    let part = part_opened_with_f(&mut app);
    assert!(part.contains("Limit them to what was paid."), "{part}");
}

#[test]
fn f_opens_the_parts_of_a_card_read_on_the_whole_screen() {
    let mut view = plan_view_with(plan_map(Lang::En), Lang::En);
    view.tabs.clear();
    view.sections.retain(|section| section.id != "spec_map" && section.id != "plan");
    let mut app = card_screen(going_on(view), Lang::En);
    app.open_reader();
    assert!(app.reader.is_some());
    let part = part_opened_with_f(&mut app);
    assert!(part.contains("Limit them to what was paid."), "{part}");
}

fn tab_hint(app: &App) -> Option<String> {
    draw::footer_keys(app).into_iter().find(|(key, _)| key == "Tab").map(|(_, label)| label)
}

/// The text of the detail pane, on the right of the tree.
fn detail_pane(screen: &str) -> String {
    screen.lines().filter_map(|line| line.split_once('│').and_then(|(_, rest)| rest.split_once('│')).map(|(_, detail)| detail.to_owned())).collect::<Vec<_>>().join("\n")
}

/// «Partial refunds» also holds the word, so the spec is reached from one of its scenarios.
fn go_to_refunds(app: &mut App) {
    go_to(app, "A refund has a limit");
    press(app, KeyCode::Char('h'));
    assert_eq!(selected(app), "spec:billing.refund");
}

// spec: task-specs-screen/navigation/diff-tab [unit]
#[test]
fn a_changed_spec_has_a_diff_tab_beside_its_detail() {
    let mut app = specs_screen(changed_map());
    let _ = rendered(&mut app, 160, 40);
    assert_eq!(tab_hint(&app), None, "the summary has no diff");
    go_to_refunds(&mut app);
    let spec = detail_pane(&rendered(&mut app, 160, 40));
    assert!(spec.find("Spec   Diff").zip(spec.find("┌ Refunds")).is_some_and(|(tabs, detail)| tabs < detail), "{spec}");
    assert_eq!(tab_hint(&app).as_deref(), Some("ver el diff"));
    let before = requests(&app);
    press(&mut app, KeyCode::Tab);
    let diff = detail_pane(&rendered(&mut app, 160, 40));
    assert!(!diff.contains("┌ Refunds"), "{diff}");
    for wanted in ["   Scenario: A refund has a limit", " −     When 40 EUR are refunded", " +     When 20 EUR are refunded", " ⋯"] {
        assert!(diff.contains(wanted), "lacks «{wanted}»:\n{diff}");
    }
    let tail = diff.lines().find(|line| line.contains("end of the line")).unwrap_or_else(|| panic!("{diff}"));
    assert!(tail.starts_with(" + ") && !tail.contains("Then the refund"), "a wrapped row repeats its symbol: {tail}");
    assert_eq!(tab_hint(&app).as_deref(), Some("ver la spec"));
    press(&mut app, KeyCode::Tab);
    assert!(detail_pane(&rendered(&mut app, 160, 40)).contains("┌ Refunds"));
    assert_eq!(requests(&app), before, "the tabs sent something");
}

// spec: task-specs-screen/navigation/diff-tab [unit]
#[test]
fn below_100_columns_the_diff_tabs_come_with_the_detail() {
    let mut app = specs_screen(changed_map());
    let _ = rendered(&mut app, 80, 40);
    go_to_refunds(&mut app);
    let tree = rendered(&mut app, 80, 40);
    assert!(!tree.contains("Spec   Diff") && tab_hint(&app).is_none(), "{tree}");
    press(&mut app, KeyCode::Enter);
    let detail = rendered(&mut app, 80, 40);
    assert!(detail.contains("Spec   Diff"), "{detail}");
    press(&mut app, KeyCode::Tab);
    let diff = rendered(&mut app, 80, 40);
    assert!(diff.contains("+     When 20 EUR are refunded"), "{diff}");
}

// spec: task-specs-screen/navigation/walks-the-rest-of-the-project [unit]
#[test]
fn the_rest_of_the_project_is_walked_like_the_rest_of_the_map() {
    let mut app = specs_screen(changed_map());
    let closed = rendered(&mut app, 160, 40);
    assert!(closed.contains("RESTO DEL PROYECTO") && !closed.contains("shipping"), "{closed}");
    for _ in 0..30 {
        press(&mut app, KeyCode::Char('j'));
    }
    assert_eq!(selected(&app), "rest");
    for id in ["component:shipping", "spec:shipping.parcels"] {
        press(&mut app, KeyCode::Char('l'));
        press(&mut app, KeyCode::Char('l'));
        assert_eq!(selected(&app), id);
    }
    let screen = rendered(&mut app, 160, 40);
    let parcels = lines_with(&screen, "Parcels").into_iter().next().unwrap_or_else(|| panic!("{screen}"));
    assert!(parcels.contains("sin cambios") && parcels.contains("2 escenarios"), "{parcels}");
    press(&mut app, KeyCode::Char('j'));
    assert_eq!(selected(&app), "spec:shipping.parcels", "no scenario under it");
}

/// The summary of the proposed specs, which opens a plan card before the plan.
fn summary_section() -> Value {
    json!({"id": "summary", "title": null, "collapsed": false, "items": [{"type": "markdown", "truncated": false, "commentable": true,
        "text": "**Se puede devolver parte de un pedido**\n\n| Caso | Antes | Después |\n|---|---|---|\n| Un artículo mal | 30 € | 10 € |\n\n**Por qué**\n\nHoy solo se devuelve entero"}]})
}

/// The plan card as the daemon sends it, titled with the name of its task.
fn plan_card(change: impl FnOnce(&mut Value)) -> views::View {
    let mut value = super::parity::view_fixture("card-plan-specs-es.json");
    let card = &mut value["sections"][0]["items"][0];
    card["title"] = json!("Build a feature");
    change(card);
    value["sections"].as_array_mut().unwrap().insert(1, summary_section());
    serde_json::from_value(value).unwrap()
}

// spec: task-specs-screen/navigation/plan-card-in-terminal [unit]
#[test]
fn a_plan_card_says_its_plan_above_its_buttons_and_names_its_task_once() {
    let view = plan_card(|card| {
        card["state"] = json!({"text": "Bloquea a Build a feature", "tone": "warning"});
        card.as_object_mut().unwrap().retain(|field, _| field != "why" && field != "subtitle");
    });
    let mut app = card_screen(view, Lang::Es);
    let pane = rendered(&mut app, 160, 60);
    press(&mut app, KeyCode::Enter);
    let opened = rendered(&mut app, 160, 60);
    for screen in [&pane, &opened] {
        let order = ["Se puede devolver parte", "Antes", "Hoy solo se devuelve entero", "Split the lexer", "Add tests", "1 componente · 1 spec", "Editar las specs"];
        let lines: Vec<&str> = screen.lines().collect();
        let positions: Vec<usize> = order.iter().map(|wanted| lines.iter().position(|row| row.contains(wanted))
            .unwrap_or_else(|| panic!("lacks «{wanted}»:\n{screen}"))).collect();
        assert!(positions.windows(2).all(|pair| pair[0] < pair[1]), "{positions:?}\n{screen}");
        assert!(!screen.contains("Bloquea a"), "{screen}");
        let rows: Vec<&str> = screen.lines().collect();
        let title = rows.iter().position(|row| row.contains("Build a feature")).unwrap_or_else(|| panic!("{screen}"));
        assert!(!rows[title + 1].contains("Build a feature"), "the line under the title repeats it:\n{screen}");
    }
}

// spec: task-specs-screen/navigation/no-blind-approval-in-terminal [unit]
#[test]
fn a_plan_card_with_no_approval_cannot_be_approved_from_the_terminal() {
    let view = plan_card(|card| {
        card["actions"].as_array_mut().unwrap().retain(|action| action["label"] != "Aprobar");
    });
    let mut app = card_screen(view, Lang::Es);
    for enter in [false, true] {
        if enter {
            press(&mut app, KeyCode::Enter);
        }
        let screen = rendered(&mut app, 160, 60);
        let keys = draw::footer_keys(&app);
        assert!(!screen.contains("Aprobar") && keys.iter().all(|(_, label)| label != "Aprobar"), "{keys:?}\n{screen}");
        press(&mut app, KeyCode::Char('1'));
        assert!(app.posted.borrow().iter().all(|(_, body)| !body["action_id"].as_str().is_some_and(|id| id.starts_with("accept:"))));
    }
}

#[test]
fn the_selected_row_never_leaves_its_text_to_the_terminal_over_its_own_background() {
    let mut app = opened(Lang::Es);
    for node in ["summary", "components"] {
        app.shell.as_mut().unwrap().map.selected = node.into();
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 40)).unwrap();
        terminal.draw(|frame| draw::draw(frame, &mut app)).unwrap();
        let painted: Vec<_> = terminal.backend().buffer().content().iter().filter(|cell| cell.bg == Color::Indexed(236)).collect();
        assert!(painted.iter().any(|cell| cell.symbol() != " "), "{node}: no selected row");
        assert!(painted.iter().all(|cell| cell.fg != Color::Reset), "{node}: unreadable on a light terminal");
    }
}
