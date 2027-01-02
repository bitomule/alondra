//! What a person reads on the screens of the terminal, at 80 and at 160 columns: every text whole,
//! in its order and with the word and the colour that says how things are.
use super::screens::{app_on, card_screen, press};
use super::whole_text::{assert_keys, held, paragraphs, Drawn, WIDTHS};
use super::*;
use crate::i18n::Lang;
use alondra_view_model::{Item, MapBlock, MapNode, Row, SpecMap};
use ratatui::style::Color;
use serde_json::{json, Value};

const LANGS: [(Lang, &str); 2] = [(Lang::En, "en"), (Lang::Es, "es")];
/// Rows enough for any of these screens from its first line to its last.
const TALL: u16 = 400;
const MARKS: [Color; 3] = [Color::Green, Color::Yellow, Color::Red];
const HOW_IT_WRITES: [&str; 5] = ["flowchart", "stateDiagram", "-->", "classDef", "|---"];

pub(super) fn view_of(value: &Value) -> ViewDocument {
    serde_json::from_value(value.clone()).unwrap()
}

fn catalog(file: &str) -> Vec<Value> {
    let path = super::parity::views_fixtures("card-catalog").join(file);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The screen `name` as the daemon renders it for the terminal in `lang`.
pub(super) fn served(name: &str, lang: &str) -> Value {
    let mut screens = catalog("client-screens-tui.json");
    let at = screens.iter().position(|screen| screen["name"] == name && screen["lang"] == lang).unwrap_or_else(|| panic!("no screen «{name}» in {lang}"));
    screens.swap_remove(at)["view"].take()
}

fn card_fixture(name: &str, lang: &str) -> Value {
    super::parity::view_fixture(&format!("{name}{}.json", if lang == "es" { "-es" } else { "" }))
}

fn section<'a>(view: &'a Value, id: &str) -> &'a Value {
    view["sections"].as_array().unwrap().iter().find(|section| section["id"] == id).unwrap_or_else(|| panic!("no section {id}"))
}

/// The paragraphs a person reads in the section `id`.
fn read_in(view: &Value, id: &str) -> Vec<String> {
    held(&section(view, id)["items"], &["text"]).iter().flat_map(|text| paragraphs(text)).collect()
}

fn reading(view: &Value, lang: Lang) -> App {
    let mut app = card_screen(view_of(view), lang);
    app.open_reader();
    app
}

fn assert_drawn_as_a_diagram(moment: &str, drawn: &Drawn, boxes: &[&str]) {
    drawn.assert_whole(moment, boxes);
    let screen = drawn.text();
    assert!(screen.contains(['▼', '▶', '►', '→']), "{moment}: no arrow\n{screen}");
    for written in HOW_IT_WRITES {
        assert!(!screen.contains(written), "{moment}: «{written}» is Mermaid's text, not its drawing\n{screen}");
    }
}

// spec: github-reads/status-line/line-reads-well-in-the-terminal
#[test]
fn the_line_of_a_github_limit_takes_one_row_and_leaves_the_queue_in_view() {
    for (lang, code) in LANGS {
        for width in WIDTHS {
            let mut app = super::shots::github_limited(lang);
            let line = app.view_status.as_ref().unwrap().github_limit.as_ref().unwrap().text.clone();
            let drawn = Drawn::screen(&mut app, width, 24);
            assert_eq!(drawn.row(0).trim(), line, "{code} at {width}:\n{}", drawn.text());
            assert_eq!(drawn.rows_of(&line), [0], "{code} at {width}:\n{}", drawn.text());
            let first = super::parity::view_fixture("home-tui.json")["sections"][0]["items"][0]["title"].as_str().unwrap().to_owned();
            assert!(drawn.row_of(&first) > 0);
        }
    }
}

/// Opens `view` on its map and shows `see` every node, each with its detail on screen.
fn walk(view: &Value, lang: Lang, width: u16, mut see: impl FnMut(&MapNode, &mut App, &Drawn)) {
    let view = view_of(view);
    let map: SpecMap = spec_map::map_of(&view, None).expect("a map").clone();
    let mut app = card_screen(view.clone(), lang);
    app.open_shell(view);
    for node in &map.nodes {
        Drawn::screen(&mut app, width, TALL);
        let state = &mut app.shell.as_mut().unwrap().map;
        (state.selected, state.scroll, state.diff, state.reading) = (node.id.clone(), 0, false, !state.wide);
        state.settle(&map);
        let drawn = Drawn::screen(&mut app, width, TALL);
        see(node, &mut app, &drawn);
    }
}

fn marked(mark: &alondra_view_model::MapMark) -> String {
    format!("{} {}", mark.symbol, mark.word)
}

fn said_by(node: &MapNode) -> Vec<String> {
    let mut texts: Vec<String> = [node.title.clone()].into_iter().chain(node.mark.as_ref().map(marked)).chain(node.note.clone()).chain(node.state.iter().map(|state| state.text.clone())).collect();
    for block in &node.blocks {
        let value = serde_json::to_value(block).unwrap();
        match block {
            MapBlock::Text { text, .. } => texts.extend(paragraphs(text)),
            MapBlock::Diagram { title, origin, mark, .. } => texts.extend([title.clone()].into_iter().chain(origin.clone()).chain(mark.as_ref().map(marked))),
            MapBlock::Mockup { part } => texts.push(part.title.clone()),
            MapBlock::Requested { label, text, .. } => texts.extend([label.clone(), text.clone()]),
            MapBlock::Table { label, rows } => texts.extend([label.clone()].into_iter().chain(rows.iter().flatten().cloned())),
            MapBlock::Facts { items } => texts.extend(items.iter().flat_map(|fact| [fact.label.clone(), fact.value.replace("**", "").replace('`', "")])),
            _ => texts.extend(held(&value, &["label", "now", "text", "detail", "word"])),
        }
    }
    texts.retain(|text| text.chars().any(char::is_alphanumeric));
    texts
}

fn unspaced(text: &str) -> String {
    text.split_whitespace().collect()
}

/// The lines of the diff on screen, each with its sign: a long one goes on in rows with the same
/// sign, each full to its last column.
fn diff_of(drawn: &Drawn, label: &str) -> Vec<(String, String)> {
    let rows: Vec<Vec<char>> = drawn.text().lines().map(|row| row.chars().collect()).collect();
    let last = rows.iter().map(Vec::len).max().unwrap() - 3;
    let tabs = rows.iter().position(|row| row.iter().collect::<String>().contains(&format!("   {label}"))).unwrap_or_else(|| panic!("no tab «{label}»:\n{}", drawn.text()));
    let from = rows[tabs][..last].iter().rposition(|c| *c == '│').unwrap() + 2;
    let mut lines: Vec<(String, String)> = vec![];
    let mut goes_on = false;
    for row in rows[tabs + 1..].iter().filter(|row| row.len() > last && row[from - 2] == '│') {
        let (sign, text) = (row[from].to_string(), row[from + 2..=last].iter().collect::<String>());
        match lines.last_mut() {
            Some((before, whole)) if goes_on && *before == sign => whole.push_str(&unspaced(&text)),
            _ => lines.push((sign, unspaced(&text))),
        }
        goes_on = row[last] != ' ';
    }
    lines
}

// spec: task-specs-screen/navigation/captures
#[test]
fn every_screen_of_the_map_is_drawn_whole() {
    for (lang, code) in LANGS {
        for width in WIDTHS {
            let card = card_fixture("card-plan-spec-map", code);
            let drawn = Drawn::screen(&mut reading(&card, lang), width, TALL);
            drawn.assert_whole("the card of the plan", ["summary", "content", "specs"].iter().flat_map(|id| read_in(&card, id)).chain([card["title"].as_str().unwrap().to_owned()]));

            for stage in ["plan", "change", "delivery"] {
                let view = card_fixture(&format!("task-specs-spec-map-{stage}"), code);
                let (mut changed, mut requested, mut diffs, mut rest) = (0, 0, 0, 0);
                walk(&view, lang, width, |node, app, drawn| {
                    let moment = format!("{} of the {stage} in {code}", node.id);
                    drawn.assert_whole(&moment, said_by(node));
                    let window = Drawn::screen(app, width, 45);
                    assert_keys(&moment, app, &window, width);
                    for (block, lane) in node.blocks.iter().filter_map(|block| match block { MapBlock::Steps { lanes } => Some(lanes), _ => None }).flatten().map(|lane| (&lane.before, lane)) {
                        let Some(before) = block else { continue };
                        changed += 1;
                        let was = before.steps.iter().map(|step| step.text.clone());
                        let is = lane.steps.iter().map(|step| step.text.clone());
                        drawn.assert_order(&moment, &[format!("{} · {}", lane.label, before.label)].into_iter().chain(was).chain([format!("{} · {}", lane.label, before.now)]).chain(is).collect::<Vec<_>>());
                    }
                    requested += node.blocks.iter().filter(|block| matches!(block, MapBlock::Requested { .. })).count();
                    rest += usize::from(node.title == "shipping");
                    if let Some(diff) = &node.diff {
                        diffs += 1;
                        app.shell.as_mut().unwrap().map.diff = true;
                        let drawn = Drawn::screen(app, width, TALL);
                        drawn.assert_whole(&moment, [&diff.label]);
                        let shown = diff_of(&drawn, &diff.label);
                        for line in diff.lines.iter().filter(|line| !line.text.trim().is_empty()) {
                            assert!(shown.contains(&(line.symbol.clone(), unspaced(&line.text))), "{moment}: «{}{}» is not whole\n{}", line.symbol, line.text, drawn.text());
                        }
                    }
                });
                assert!(changed > 0 && diffs > 0 && rest == 1, "{stage} shows a changed scenario, a diff and the rest of the project");
                assert_eq!(requested > 0, stage == "plan", "only the plan waits with requested changes");

                let mut app = card_screen(view_of(&view), lang);
                app.open_shell(view_of(&view));
                let map = spec_map::map_of(&view_of(&view), None).unwrap().clone();
                let drawn = Drawn::screen(&mut app, width, TALL);
                let shown = app.shell.as_ref().unwrap().map.rows(&map).into_iter().map(|(node, _)| node.title.clone());
                drawn.assert_whole(&format!("the tree of the {stage} in {code}"), shown.chain([map.stage.clone(), map.summary.clone(), view["title"].as_str().unwrap().to_owned()]));
            }
        }
    }
}

fn unescaped(text: &str) -> String {
    (0x20..0x7F_u8).fold(text.to_owned(), |text, code| text.replace(&format!("#{code};"), &char::from(code).to_string()))
}

/// What the boxes and the arrows of a diagram the daemon generates say.
fn labels(code: &str) -> Vec<String> {
    code.lines().map(str::trim).filter(|line| !line.starts_with("class")).filter_map(|line| {
        let quoted = || line.split_once('"').and_then(|(_, rest)| rest.split_once('"')).map(|(label, _)| label);
        let arrow = || line.split_once('|').and_then(|(_, rest)| rest.split_once('|')).map(|(label, _)| label).or_else(|| line.split_once(" : ").map(|(_, label)| label));
        if line.contains("-->") { arrow() } else { quoted() }
    }).map(unescaped).collect()
}

fn diagrams(node: &MapNode) -> impl Iterator<Item = (&String, &Option<String>, &Vec<String>)> {
    node.blocks.iter().filter_map(|block| match block { MapBlock::Diagram { code, origin, list, .. } => Some((code, origin, list)), _ => None })
}

// spec: task-specs-screen/diagrams/reads-well
#[test]
fn every_diagram_is_drawn_whole_and_says_where_it_comes_from() {
    let steps = 120;
    let too_large = format!("stateDiagram-v2\n{}{}", (0..steps).map(|n| format!("  state \"step {n}\" as n{n}\n")).collect::<String>(), (1..steps).map(|n| format!("  n{} --> n{n} : next\n", n - 1)).collect::<String>());
    let as_list: Vec<String> = (0..steps).map(|n| format!("step {n}")).chain((1..steps).map(|n| format!("step {} → step {n}: next", n - 1))).collect();
    for (lang, code) in LANGS {
        let [generated, agent, new, changed, removed, instead] = match lang {
            Lang::En => ["Generated from the specs", "The agent's explanation, not taken from the specs", "new", "changed", "removed", "The diagram doesn't fit here; this is what it shows"],
            Lang::Es => ["Generado de las specs", "Explicación del agente, no sale de las specs", "nuevo", "cambiado", "eliminado", "El diagrama no cabe aquí; esto es lo que muestra"],
        };
        let plan = card_fixture("task-specs-spec-map-plan", code);
        let mut listed = plan.clone();
        let summary = &mut listed["sections"][0]["items"][0]["nodes"][0]["blocks"];
        let drawing = summary.as_array_mut().unwrap().iter_mut().find(|block| block["type"] == "diagram").unwrap();
        (drawing["code"], drawing["list"]) = (json!(too_large), json!(as_list));
        for width in WIDTHS {
            for (name, view) in [("plan", &plan), ("delivery", &card_fixture("task-specs-spec-map-delivery", code)), ("changed machine", &served("specs with a changed machine", code)), ("list", &listed)] {
                let mut kinds = std::collections::BTreeSet::new();
                walk(view, lang, width, |node, _, drawn| {
                    let moment = format!("{} of the {name} in {code}", node.id);
                    let mut origins = 0;
                    for (source, origin, list) in diagrams(node) {
                        kinds.insert(node.kind_word());
                        let fits = !(name == "list" && node.id == "summary");
                        drawn.assert_whole(&moment, if fits { labels(source) } else { list.clone() });
                        assert!(fits || drawn.holds(instead), "{moment}:\n{}", drawn.text());
                        origins += usize::from(origin.as_deref() == Some(generated));
                    }
                    assert_eq!(drawn.rows_of(generated).len(), origins, "{moment}: each generated diagram says it once\n{}", drawn.text());
                    if node.id.starts_with("machine:") && name == "changed machine" {
                        for (label, colour) in [(format!("+ cancel · {new}"), Color::Green), (format!("~ pay · {changed}"), Color::Yellow), (format!("− refund · {removed}"), Color::Red)] {
                            assert_eq!(drawn.colours_of(drawn.row_of(&label), &label), [colour], "{moment}: {label}");
                        }
                    }
                    if node.id == "summary" && matches!(name, "plan" | "list") {
                        assert!(drawn.holds(agent), "{moment}:\n{}", drawn.text());
                    }
                });
                let wanted: &[&str] = if name == "changed machine" { &["component", "machine", "summary"] } else { &["component", "scenario", "summary"] };
                assert_eq!(kinds.into_iter().collect::<Vec<_>>(), wanted, "{name}");
            }
        }
    }
}

trait KindWord {
    fn kind_word(&self) -> &'static str;
}

impl KindWord for MapNode {
    fn kind_word(&self) -> &'static str {
        match self.kind {
            alondra_view_model::MapKind::Summary => "summary",
            alondra_view_model::MapKind::Component => "component",
            alondra_view_model::MapKind::Machine => "machine",
            alondra_view_model::MapKind::Scenario => "scenario",
            _ => "other",
        }
    }
}

// spec: task-specs-screen/from-task-detail/every-client-shows-it
#[test]
fn the_button_of_a_tasks_detail_opens_its_specs_with_their_scenarios_and_steps() {
    for (lang, code) in LANGS {
        let button = if lang == Lang::Es { "Ver las specs" } else { "See the specs" };
        for width in WIDTHS {
            let mut app = card_screen(view_of(&served("task with specs", code)), lang);
            press(&mut app, KeyCode::Enter);
            Drawn::screen(&mut app, width, TALL).assert_whole("the detail of the task", [button]);
            press(&mut app, KeyCode::Char('e'));
            assert_eq!(app.view_navigation.last().map(String::as_str), Some("task_specs:t-1"));

            let view = served("specs of the task", code);
            app.on_msg(Msg::ViewCard { key: "task_specs:t-1".into(), result: Ok(view_of(&view)) });
            app.open_reader();
            let sheets: Vec<Value> = section(&view, "specs")["items"].as_array().unwrap().iter().filter(|item| item["type"] == "spec_sheet").cloned().collect();
            assert_eq!(sheets.len(), 2, "both specs of the task");
            unfold(&mut app, &view);
            let drawn = Drawn::screen(&mut app, width, TALL);
            for sheet in &sheets {
                let title = sheet["title"].as_str().unwrap();
                drawn.assert_whole(title, [title].into_iter().chain(sheet["explanation"].as_str().filter(|text| !text.is_empty())));
                for scenario in scenarios(sheet) {
                    let name = scenario["title"].as_str().unwrap().to_owned();
                    let steps = held(&scenario["lanes"], &["text"]);
                    assert!(steps.len() >= 3, "{name} has its steps");
                    drawn.assert_order(title, &[name].into_iter().chain(steps).collect::<Vec<_>>());
                }
            }
            let screen = drawn.text();
            for written in ["@spec:", "@id:", "@unit", "Feature:", "Scenario:"] {
                assert!(!screen.contains(written), "{written} at {width} in {code}:\n{screen}");
            }
        }
    }
}

fn scenarios(sheet: &Value) -> Vec<Value> {
    sheet["scenarios"].as_array().into_iter().chain(sheet["unchanged"]["scenarios"].as_array()).flatten().cloned().collect()
}

/// Opens every scenario the reader draws closed.
fn unfold(app: &mut App, view: &Value) {
    let reader = app.reader.as_mut().expect("the specs are read");
    for sheet in section(view, "specs")["items"].as_array().unwrap().iter().filter(|item| item["type"] == "spec_sheet") {
        reader.folds.extend(sheet["unchanged"].is_object().then(|| format!("unchanged:{}", sheet["spec"].as_str().unwrap())));
        reader.folds.extend(scenarios(sheet).iter().filter(|scenario| scenario["collapsed"] == true).map(|scenario| scenario["id"].as_str().unwrap().to_owned()));
    }
    app.rebuild_reader();
}

// spec: delivery-card/captures/captures-in-every-client
#[test]
fn each_capture_of_a_delivery_is_drawn_whole_under_its_file_name() {
    for (lang, code) in LANGS {
        for width in WIDTHS {
            let (buffer, names) = super::shots::delivery_captures(lang, width);
            let (drawn, places) = (Drawn::of(&buffer), super::shots::image_cells(&buffer));
            assert_eq!((names.len(), places.len()), (8, 8), "{code} at {width}");
            let mut above = 0;
            for (name, place) in names.iter().zip(&places) {
                let rows = drawn.rows_of(name);
                assert!(rows.iter().any(|&row| above <= row && row < usize::from(place.y)), "{name} names its capture in {code} at {width}: {rows:?} {place:?}\n{}", drawn.text());
                above = usize::from(place.bottom());
                let png = std::fs::read(super::parity::views_fixtures("delivery-captures").join(name)).unwrap();
                let side = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
                let rows = (u32::from(place.width) * 10 * side(20)).div_ceil(side(16) * 20);
                assert!(rows.abs_diff(u32::from(place.height)) <= 1, "{name} keeps its shape in {code} at {width}: {place:?}");
            }
        }
    }
}

// spec: delivery-card/scenario-state/folded-header-in-every-client
#[test]
fn a_delivery_opens_with_its_summary_and_each_folded_scenario_shows_its_title_and_state() {
    for (lang, code) in LANGS {
        let (card, spec) = (served("delivery", code), served("delivered spec", code));
        for width in WIDTHS {
            let drawn = Drawn::screen(&mut reading(&card, lang), width, TALL);
            let first = |id: &str| read_in(&card, id).first().unwrap().clone();
            drawn.assert_order("the card of the delivery", &[first("summary"), first("content"), section(&card, "specs")["title"].as_str().unwrap().to_owned()]);
            let summary = drawn.row_of(if lang == Lang::Es { "Qué cambia para ti" } else { "What changes for you" });
            for other in card["sections"].as_array().unwrap().iter().filter(|section| !["card", "summary", "content"].contains(&section["id"].as_str().unwrap())) {
                if let Some(title) = other["title"].as_str() {
                    assert!(summary < drawn.row_of(title), "«{title}» comes after the summary:\n{}", drawn.text());
                }
            }

            let drawn = Drawn::screen(&mut reading(&spec, lang), width, TALL);
            let sheet = spec["sections"].as_array().unwrap().iter().flat_map(|section| section["items"].as_array().unwrap()).find(|item| item["type"] == "spec_sheet").unwrap();
            let listed = scenarios(sheet);
            assert_eq!(listed.len(), 26);
            let mut states = std::collections::BTreeMap::new();
            for scenario in &listed {
                let (title, state) = (scenario["title"].as_str().unwrap(), &scenario["result"]["state"]);
                let word = state["text"].as_str().unwrap();
                *states.entry(word.to_owned()).or_insert(0) += 1;
                let (glyph, colour) = match state["tone"].as_str().unwrap() {
                    "success" => ("✓", Color::Green),
                    "warning" => ("!", Color::Yellow),
                    "info" => ("?", Color::Cyan),
                    other => panic!("{title} is {other}"),
                };
                let said = format!("{glyph} {word}");
                let from = drawn.row_of(&format!("▸ {title}"));
                let at = (from..from + 3).find(|&y| drawn.row(y).contains(&said)).unwrap_or_else(|| panic!("«{title}» lacks «{said}» in {code} at {width}:\n{}", drawn.text()));
                assert_eq!(drawn.colours_of(at, &said), [colour], "{title}");
                for step in held(&scenario["lanes"], &["text"]) {
                    assert!(!drawn.holds(&step), "«{step}» shows while «{title}» is folded:\n{}", drawn.text());
                }
            }
            let mut counts: Vec<i32> = states.into_values().collect();
            counts.sort_unstable();
            assert_eq!(counts, [2, 3, 21], "by judgment, not validated and validated");
        }
    }
}

// spec: delivery-card/stack-cards/stack-cards-in-every-client
#[test]
fn the_cards_of_a_stack_say_their_place_what_they_depend_on_and_offer_only_the_merges_left() {
    let cards: Vec<Value> = (1..=3).map(|n| super::parity::view_fixture(&format!("card-stack-{n}-es-tui.json"))).collect();
    for width in WIDTHS {
        let mut home = app_on(Screen::Inbox, view_of(&served("stack", "es")));
        let titles: Vec<&str> = cards.iter().map(|card| card["title"].as_str().unwrap()).collect();
        Drawn::screen(&mut home, width, 60).assert_order("the queue", &titles);

        for (n, (card, below)) in cards.iter().zip([None, Some("Depende de #2 · Add the parser"), Some("Depende de #3 · Use the parser")]).enumerate() {
            let moment = format!("card {} of the stack", n + 1);
            let accepted = n == 1;
            let mut app = card_screen(view_of(card), Lang::Es);
            if width == WIDTHS[0] {
                app.open_reader();
            }
            let drawn = Drawn::screen(&mut app, width, TALL);
            drawn.assert_whole(&moment, read_in(card, "context").into_iter().chain([titles[n].to_owned(), format!("{} de 3 en la pila", n + 1)]).chain(below.map(str::to_owned)));
            assert_eq!(drawn.text().contains("Depende de"), below.is_some(), "{moment}");
            assert_eq!(drawn.holds("En cola: se fusiona después de #2"), accepted, "{moment}:\n{}", drawn.text());
            let merge = ["Squash y merge", "", "Hacer merge después de #3"][n];
            if accepted {
                assert!(["Squash y merge", "Hacer merge"].iter().all(|label| !drawn.text().contains(label)), "{moment} offers no second merge:\n{}", drawn.text());
                continue;
            }
            drawn.assert_whole(&moment, [merge]);
            let mut app = card_screen(view_of(card), Lang::Es);
            press(&mut app, KeyCode::Char('1'));
            if app.modal.is_some() {
                press(&mut app, KeyCode::Enter);
            }
            let sent: Vec<Value> = app.posted.borrow().iter().map(|(_, request)| request["action_id"].clone()).collect();
            assert!(sent.len() == 1 && sent[0].as_str().unwrap().starts_with(&format!("merge:pr-{}@", n + 1)), "{moment} merges when pressed: {sent:?}");
        }
    }
}

// spec: delivery-card/own-decisions/reads-well
#[test]
fn the_agents_own_decisions_come_right_after_the_summary_with_the_one_that_departs_from_the_plan() {
    for (lang, code) in LANGS {
        let view = served("own decisions", code);
        let departs = if lang == Lang::Es { "Se aparta del plan" } else { "Departs from the plan" };
        let list = section(&view, "own_decisions");
        let title = list["title"].as_str().unwrap().to_owned();
        let said = read_in(&view, "own_decisions");
        assert_eq!(said.iter().filter(|text| text.contains(departs)).count(), 1, "{said:?}");
        for width in WIDTHS {
            let drawn = Drawn::screen(&mut reading(&view, lang), width, TALL);
            let summary = read_in(&view, "summary");
            drawn.assert_order(code, &summary.iter().take(1).chain([&title]).chain(&said).cloned().collect::<Vec<_>>());
            assert_eq!(drawn.text().matches(departs).count(), 1, "{code} at {width}:\n{}", drawn.text());
            let after: Vec<&str> = view["sections"].as_array().unwrap().iter().filter_map(|section| section["title"].as_str()).filter(|other| *other != title).collect();
            assert!(after.iter().filter(|other| drawn.holds(other)).all(|other| drawn.row_of(&title) < drawn.row_of(other)), "{code} at {width}:\n{}", drawn.text());
        }
    }
}

// spec: diagram-marks/apps/captures
#[test]
fn the_marks_of_a_diagram_are_drawn_with_their_symbols_and_their_colours() {
    let source = "flowchart LR\n    A[Orders] --> B[\"~ Payments\"]:::changed\n    B -- \"+\" --> C[\"+ Refunds\"]:::added\n    B -- \"−\" --> D[\"− Old log\"]:::removed\n    classDef added fill:#d7f5dd,stroke:#1a7f37,color:#0b3d1a\n    classDef changed fill:#fff0c2,stroke:#9a6700,color:#4d3300\n    classDef removed fill:#ffdcd9,stroke:#cf222e,color:#67060c";
    let mut view = super::parity::view_fixture("card-question.json");
    let card = &mut view["sections"][0]["items"][0];
    card["body"] = json!({"text": format!("Above it\n\n```mermaid\n{source}\n```\n\nBelow it"), "truncated": false, "commentable": true});
    for width in WIDTHS {
        let drawn = Drawn::screen(&mut reading(&view, Lang::En), width, TALL);
        let (from, to) = (drawn.row_of("Above it") + 1, drawn.row_of("Below it"));
        let place = |label: &str| drawn.rows_of(label).into_iter().find(|y| (from..to).contains(y)).unwrap_or_else(|| panic!("no «{label}» at {width}:\n{}", drawn.text()));
        for (label, colour) in [("~ Payments", Color::Yellow), ("+ Refunds", Color::Green), ("− Old log", Color::Red)] {
            assert_eq!(drawn.colours_of(place(label), label), [colour], "{label}");
        }
        let unmarked = drawn.colours_of(place("Orders"), "Orders");
        assert!(unmarked.iter().all(|colour| !MARKS.contains(colour)), "{unmarked:?}");

        let mut words: Vec<String> = (from..to).flat_map(|y| drawn.row(y).split(|c: char| c.is_whitespace() || "│┃▌╭╮╰╯─┌┐└┘├┤┬┴┼━▼▶►▲◀◄".contains(c)).filter(|word| !word.is_empty()).map(str::to_owned).collect::<Vec<_>>()).collect();
        words.sort_unstable();
        let mut wanted: Vec<&str> = "Orders ~ Payments + Refunds − Old log + −".split(' ').collect();
        wanted.sort_unstable();
        assert_eq!(words, wanted, "at {width}:\n{}", drawn.text());
        for (sign, colour) in [("+", Color::Green), ("−", Color::Red)] {
            let coloured = (from..to).filter(|&y| drawn.row(y).split_whitespace().any(|word| word.trim_matches(|c| "│┃─".contains(c)) == sign)).filter(|&y| drawn.colours_of(y, sign) == [colour]).count();
            assert!(coloured >= 1, "the arrow «{sign}» has its colour at {width}:\n{}", drawn.text());
        }
    }
}

/// The screen of Settings `detail` once `view` arrives.
fn settings(view: &Value, detail: mcp_servers::Detail, lang: Lang) -> App {
    let mut app = app_on(Screen::Inbox, view_of(&super::parity::view_fixture("home-tui.json")));
    crate::i18n::set_for_this_thread(lang);
    app.open_mcp_servers(Some(detail));
    app.on_msg(Msg::ViewCard { key: view["key"].as_str().unwrap().into(), result: Ok(view_of(view)) });
    app
}

fn rows(view: &Value) -> Vec<Row> {
    view_of(view).sections.into_iter().flat_map(|section| section.items).filter_map(|item| match item { Item::Row(row) => Some(row), _ => None }).collect()
}

fn said_by_row(row: &Row) -> Vec<String> {
    let trailing = match &row.trailing { Some(alondra_view_model::Trailing::Text { text }) => Some(text.clone()), _ => None };
    [row.title.clone()].into_iter().chain(row.subtitle.iter().flat_map(|text| text.lines()).map(str::to_owned)).chain(row.badges.iter().map(|badge| badge.text.clone())).chain(trailing)
        .chain(buttons(row)).filter(|text| !text.is_empty()).collect()
}

fn buttons(row: &Row) -> Vec<String> {
    row.actions.iter().filter(|action| action.enabled).map(|action| mcp_servers::button_label(row, action).to_owned()).collect()
}

// spec: settings-screen/models-and-prices/looks-right-everywhere
#[test]
fn models_and_prices_is_drawn_whole_and_a_task_says_that_its_cost_is_estimated() {
    for (lang, code) in LANGS {
        let (view, task) = (served("model prices", code), served("estimated cost", code));
        let titles: Vec<String> = view["sections"].as_array().unwrap().iter().filter_map(|section| section["title"].as_str()).map(str::to_owned).collect();
        let (estimated, price) = if lang == Lang::Es { ("3,80 $ · estimado", "2,00 $") } else { ("$3.80 · estimated", "$2.00") };
        let update = if lang == Lang::Es { "Actualizar ahora" } else { "Update now" };
        for width in WIDTHS {
            let mut app = settings(&view, mcp_servers::Detail::Models, lang);
            let drawn = Drawn::screen(&mut app, width, TALL);
            let listed = rows(&view);
            drawn.assert_whole(code, titles.iter().cloned().chain(listed.iter().flat_map(|row| said_by_row(row).into_iter().filter(|text| !buttons(row).contains(text)))));
            let mut shown = vec![];
            for row in &listed {
                let drawn = Drawn::screen(&mut app, width, TALL);
                drawn.assert_whole(&format!("{} marked", row.title), buttons(row));
                shown.extend(buttons(row));
                press(&mut app, KeyCode::Down);
            }
            assert!(shown.iter().any(|label| label == update) && shown.len() == 2, "the switch and «{update}»: {shown:?}");
            let nova = rows(&view).into_iter().find(|row| row.id == "codex/gpt-9-nova").expect("the invented model");
            drawn.assert_order(code, &[nova.title.clone(), nova.subtitle.clone().unwrap()]);
            assert!(nova.subtitle.unwrap().contains(price), "its price");

            let mut app = card_screen(view_of(&task), lang);
            press(&mut app, KeyCode::Enter);
            Drawn::screen(&mut app, width, TALL).assert_whole("the detail of the task", [estimated]);
        }
    }
}

// spec: settings-screen/programs/looks-right-everywhere
#[test]
fn every_state_of_a_program_is_drawn_with_its_version_and_its_button() {
    for (lang, code) in LANGS {
        let [update, cancel, retry] = if lang == Lang::Es { ["Actualizar", "Cancelar", "Reintentar"] } else { ["Update", "Cancel", "Retry"] };
        let from_to = if lang == Lang::Es { "de la 2.1.350 a la 2.1.358" } else { "from 2.1.350 to 2.1.358" };
        let states: [(&str, [(&str, &str, Option<&str>); 3]); 2] = [
            ("programs to update", [("Claude Code", "2.1.350 → 2.1.358", Some(cancel)), ("Codex", "0.180.0", Some(update)), ("Antigravity", "1.6.2 → 1.6.4", Some(cancel))]),
            ("programs updated", [("Claude Code", from_to, None), ("Codex", "No space left on the disk", Some(retry)), ("Antigravity", "1.6.2 → 1.6.4", None)]),
        ];
        for width in WIDTHS {
            for (name, programs) in &states {
                let view = served(name, code);
                let drawn = Drawn::screen(&mut settings(&view, mcp_servers::Detail::Programs, lang), width, TALL);
                drawn.assert_whole(name, rows(&view).iter().flat_map(said_by_row));
                for (title, version, button) in programs {
                    let row = rows(&view).into_iter().find(|row| row.title.starts_with(title)).unwrap_or_else(|| panic!("no {title} in {name}"));
                    assert!(said_by_row(&row).iter().any(|text| text.contains(version)), "{title} says {version}: {row:?}");
                    assert_eq!(buttons(&row), button.iter().map(|label| (*label).to_owned()).collect::<Vec<_>>(), "{title} in {name}");
                }
            }

            let home = served("programs line", code);
            let line = home["status"]["programs"]["text"].as_str().expect("the quiet line").to_owned();
            let mut app = app_on(Screen::Tasks, view_of(&home));
            crate::i18n::set_for_this_thread(lang);
            assert_eq!(Drawn::screen(&mut app, width, 24).rows_of(&line), [0], "the header holds the line in {code} at {width}");
        }
    }
}

// spec: spec-summaries/captures/reads-well
#[test]
fn a_summary_comes_first_with_its_table_and_its_diagram_drawn() {
    let views: std::collections::BTreeMap<String, Value> = catalog("visual-summaries-tui.json").into_iter().map(|entry| (entry["name"].as_str().unwrap().to_owned(), entry["view"].clone())).collect();
    let summarized = ["Se puede devolver una parte de un pedido", "Devolver 10 € de 30 €", "¿Queda bastante?", "Hoy hay que devolver el pedido entero y volver a cobrar el resto"];
    for width in WIDTHS {
        for name in ["plan con specs", "resultado"] {
            let view = &views[name];
            let drawn = Drawn::screen(&mut reading(view, Lang::Es), width, TALL);
            drawn.assert_order(name, &summarized);
            drawn.assert_whole(name, view["sections"].as_array().unwrap().iter().filter(|section| section["id"] != "card" && section["id"] != "requests").flat_map(|section| read_in(view, section["id"].as_str().unwrap())));
            assert_drawn_as_a_diagram(name, &drawn, &["Pide devolver 10 €", "¿Queda bastante?", "Devuelve 10 €", "Dice cuánto queda"]);
            let next = if name == "resultado" { "Lo que se ha hecho" } else { "Puntos" };
            assert!(drawn.row_of(summarized[3]) < drawn.row_of(next), "{name} opens with its summary:\n{}", drawn.text());
        }
        let mut opened = false;
        walk(&views["specs del plan"], Lang::Es, width, |node, _, drawn| {
            if node.id == "summary" {
                opened = true;
                drawn.assert_order("the specs of the plan", &summarized);
                drawn.assert_whole("the specs of the plan", said_by(node));
                assert_drawn_as_a_diagram("the specs of the plan", drawn, &["Pide devolver 10 €", "¿Queda bastante?"]);
            }
        });
        assert!(opened);

        let view = &views["plan sin specs"];
        let drawn = Drawn::screen(&mut reading(view, Lang::Es), width, TALL);
        drawn.assert_order("the plan without specs", &["Quien compra recibirá un correo en cuanto su pedido salga del almacén.", "Hoy solo se entera si entra a mirarlo, y soporte responde esa pregunta a mano.", "El pedido sale", "Puntos"]);
        drawn.assert_whole("the plan without specs", ["content", "plan_work"].iter().flat_map(|id| read_in(view, id)));
        assert_drawn_as_a_diagram("the plan without specs", &drawn, &["El pedido sale", "¿Tiene correo?", "Recibe el aviso", "Lo ve en la web"]);
    }
}

// spec: spec-summaries/card/reads-well
#[test]
fn a_change_card_shows_what_changes_why_each_case_and_the_technical_note() {
    for (lang, code) in LANGS {
        let view = served("change card", code);
        let (headline, why, technical, case, before, after, drawing) = match lang {
            Lang::En => ("Alondra reads GitHub more often when many pull requests are open", "With 4 calls an hour a merged pull request stayed up to 15 minutes in the inbox", "The reads of each repository go together in one request",
                ["40 quiet pull requests", "A pull request that changes"], ["4 calls an hour", "Every 15 minutes"], ["8 calls an hour", "As soon as it changes"], ["Changes", "Calls left?", "Read now", "Wait"]),
            Lang::Es => ("Alondra lee GitHub más a menudo cuando hay muchas pull requests abiertas", "Con 4 llamadas por hora, una pull request fusionada seguía hasta 15 minutos en la bandeja", "Las lecturas de cada repositorio se juntan en una sola petición",
                ["40 pull requests quietas", "Una pull request con cambios"], ["4 llamadas por hora", "Cada 15 minutos"], ["8 llamadas por hora", "En cuanto cambia"], ["Cambia", "¿Queda cupo?", "Lee ya", "Espera"]),
        };
        for width in WIDTHS {
            let drawn = Drawn::screen(&mut reading(&view, lang), width, TALL);
            drawn.assert_whole(code, [headline, why, technical].into_iter().chain(case).chain(before).chain(after));
            assert_drawn_as_a_diagram(code, &drawn, &drawing);
        }
    }
}

// spec: task-lists/finished-sections/clients-show-both-groups
#[test]
fn tasks_shows_delivered_and_cancelled_with_their_counts_and_the_last_one_to_end_first() {
    for (lang, code) in LANGS {
        let groups = if lang == Lang::Es { [("Entregadas", 3), ("Canceladas", 2)] } else { [("Delivered", 3), ("Cancelled", 2)] };
        for width in WIDTHS {
            let mut app = app_on(Screen::Tasks, view_of(&served("ended groups", code)));
            crate::i18n::set_for_this_thread(lang);
            let drawn = Drawn::screen(&mut app, width, 40);
            for (title, count) in groups {
                let row = drawn.row(drawn.row_of(title));
                let after = row.to_lowercase().split_once(&title.to_lowercase()).unwrap().1.trim_start_matches([' ', '·', '(']).to_owned();
                assert!(after.starts_with(&count.to_string()), "«{title}» counts {count} in {code} at {width}: {row}");
            }

            let page = served("delivered", code);
            app.sel = Some(Key("section:finished".into()));
            press(&mut app, KeyCode::Enter);
            let key = app.asked_views.borrow().iter().find(|key| key.starts_with("tasks?section=finished")).expect("opening the group asks for its page").clone();
            app.on_msg(Msg::ViewSection { section: "finished".into(), key, result: Ok(view_of(&page)) });
            let drawn = Drawn::screen(&mut app, width, 40);
            let mut finished = page.clone();
            finished["sections"] = json!([section(&page, "finished")]);
            let listed = rows(&finished);
            assert_eq!(listed[0].title, "Refund part of an order");
            let at: Vec<usize> = listed.iter().map(|row| drawn.row_of(&row.title)).collect();
            assert!(drawn.row_of(groups[0].0) < at[0] && at.is_sorted(), "the last one to end goes first in {code} at {width}:\n{}", drawn.text());
            let Some(alondra_view_model::Trailing::Time { at: ended, format }) = &listed[0].trailing else { panic!("no end time: {:?}", listed[0]) };
            assert_eq!(ended, "2026-11-30T07:00:00Z");
            let time = view_render::format_time(ended, *format);
            assert!((at[0]..at[1]).any(|y| drawn.row(y).contains(&time)), "«{time}» goes with the first one in {code} at {width}:\n{}", drawn.text());
        }
    }
}
