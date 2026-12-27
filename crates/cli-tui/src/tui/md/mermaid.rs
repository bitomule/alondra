// implements: diagram-marks
use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use mmdflux::builtins::default_registry;
use mmdflux::payload::Diagram;
use mmdflux::{OutputFormat, RenderConfig, render_diagram, validate_diagram};

use ratatui::style::{Color, Style};
use ratatui::text::Span;

use super::marks::{self, Mark};
use super::str_width;

pub const MAX_NODES: usize = 100;
const CACHE_SIZE: usize = 64;

#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    Invalid {
        line: Option<usize>,
        column: Option<usize>,
    },
    Unsupported,
    TooWide,
    TooLarge,
}

impl Refusal {
    pub fn notice(&self) -> String {
        match self {
            Refusal::Invalid { line: Some(line), .. } => trf!(
                "This diagram has an error on line {line}; showing its code",
                "El diagrama tiene un error en la línea {line}; se muestra su código"
            ),
            Refusal::Invalid { line: None, .. } => tr!(
                "This diagram has an error; showing its code",
                "El diagrama tiene un error; se muestra su código"
            )
            .to_string(),
            Refusal::Unsupported => tr!(
                "This kind of diagram isn't drawn here yet",
                "Este tipo de diagrama aún no se dibuja aquí"
            )
            .to_string(),
            Refusal::TooWide => tr!(
                "The diagram doesn't fit this width; widen the window",
                "El diagrama no cabe en este ancho; amplía la ventana"
            )
            .to_string(),
            Refusal::TooLarge => tr!(
                "Diagram too large to draw here",
                "Diagrama demasiado grande para dibujarlo aquí"
            )
            .to_string(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    lines: Vec<String>,
    /// The texts of the marked boxes and arrows, as drawn.
    marked: Vec<(String, Mark)>,
}

impl Drawn {
    fn decoded(self) -> Self {
        Self {
            lines: self.lines.iter().map(|line| decoded(line)).collect(),
            marked: self.marked.into_iter().map(|(text, mark)| (decoded(&text), mark)).collect(),
        }
    }

    /// Each line in `style`, the marked texts in the colour of their mark.
    pub fn spans(self, style: Style) -> impl Iterator<Item = Vec<Span<'static>>> {
        let marked = self.marked;
        self.lines.into_iter().map(move |line| coloured(&line, &marked, style))
    }
}

fn coloured(line: &str, marked: &[(String, Mark)], style: Style) -> Vec<Span<'static>> {
    let joins = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let mut spans = vec![];
    let mut rest = 0;
    let mut from = 0;
    while from < line.len() {
        let found = marked.iter().find(|(text, _)| {
            line[from..].starts_with(text.as_str())
                && !joins(line[..from].chars().next_back())
                && !joins(line[from + text.len()..].chars().next())
        });
        let Some((text, mark)) = found else {
            from += line[from..].chars().next().map_or(1, char::len_utf8);
            continue;
        };
        let colour = match mark {
            Mark::Added => Color::Green,
            Mark::Changed => Color::Yellow,
            Mark::Removed => Color::Red,
        };
        if rest < from {
            spans.push(Span::styled(line[rest..from].to_string(), style));
        }
        spans.push(Span::styled(text.clone(), style.fg(colour)));
        from += text.len();
        rest = from;
    }
    if rest < line.len() || spans.is_empty() {
        spans.push(Span::styled(line[rest..].to_string(), style));
    }
    spans
}

type Drawing = Result<Drawn, Refusal>;

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(Cache::new(CACHE_SIZE));
}

pub fn draw(source: &str, width: usize) -> Drawing {
    let mut hasher = DefaultHasher::new();
    source.hash(&mut hasher);
    let key = (hasher.finish(), width);
    CACHE.with(|cache| cache.borrow_mut().get_or_insert(key, || draw_uncached(source, width)))
}

/// Where the signs a `#34;` code stands for wait while the source is parsed: one private character
/// each, as wide as the sign.
const CODED: u32 = 0xE000;

/// `source` with every code of a sign (`#34;`) as one character the grammar reads as text.
fn coded(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(at) = rest.find('#') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let sign = rest.split_once(';').and_then(|(code, after)| {
            let code = code.parse::<u32>().ok().filter(|code| (0x20..0x7F).contains(code))?;
            Some((char::from_u32(CODED + code)?, after))
        });
        match sign {
            Some((sign, after)) => {
                out.push(sign);
                rest = after;
            }
            None => out.push('#'),
        }
    }
    out.push_str(rest);
    out
}

fn decoded(line: &str) -> String {
    line.chars().map(|found| match u32::from(found) {
        code @ CODED..0xE07F => char::from_u32(code - CODED).unwrap_or(found),
        _ => found,
    }).collect()
}

/// The widths a text too long for the drawing is folded at, the widest that fits first.
const FOLDS: [usize; 3] = [32, 22, 14];

/// The most rows of a drawing Alondra makes: past them nobody follows its arrows, and its list
/// reads better.
const MAX_ROWS: usize = 120;

/// A drawing of the text of a diagram Alondra writes. What is too wide is drawn again with its
/// texts folded in more lines, first in its own direction and then from top to bottom.
pub fn draw_folded(source: &str, width: usize) -> Drawing {
    let mut hasher = DefaultHasher::new();
    ("folded", source).hash(&mut hasher);
    let key = (hasher.finish(), width);
    CACHE.with(|cache| cache.borrow_mut().get_or_insert(key, || {
        let source = coded(source);
        let (source, boxes) = match marks::read(&source) {
            Some(read) => (read.source, read.boxes),
            None => (source, vec![]),
        };
        few_enough(&payload(&source)?)?;
        let (chart, boxes) = plainly(&source, boxes);
        for chart in std::iter::once(chart.clone()).chain(top_down(&chart)) {
            for source in std::iter::once(chart.clone()).chain(FOLDS.map(|fold| folded(&chart, fold))) {
                let lines = text(&source)?;
                if fits(&lines, width) {
                    if lines.len() > MAX_ROWS {
                        return Err(Refusal::TooLarge);
                    }
                    let marked = if boxes.is_empty() { vec![] } else { marked_texts(&payload(&source)?, &boxes) };
                    return Ok(Drawn { lines, marked }.decoded());
                }
            }
        }
        Err(Refusal::TooWide)
    }))
}

/// An arrow of a diagram Alondra writes: `[*]` is where a state diagram starts or ends.
struct Arrow<'a> {
    from: &'a str,
    to: &'a str,
    says: Option<&'a str>,
}

impl<'a> Arrow<'a> {
    fn read(line: &'a str) -> Option<Self> {
        let (from, rest) = line.split_once(" -->")?;
        if let Some((from, says)) = from.split_once(" -- \"") {
            return Some(Self { from, to: rest.trim(), says: says.strip_suffix('"') });
        }
        let (says, to) = match rest.strip_prefix('|').and_then(|rest| rest.split_once("| ")) {
            Some((says, to)) => (Some(says), to),
            None => match rest.trim().split_once(" : ") {
                Some((to, says)) => (Some(says), to),
                None => (None, rest.trim()),
            },
        };
        Some(Self { from, to, says })
    }
}

/// The arrows that go back to a box one of the way there already left, or to their own.
fn going_back(arrows: &[Arrow]) -> HashSet<usize> {
    let mut back = HashSet::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for first in arrows.iter().map(|arrow| arrow.from) {
        if !seen.insert(first) {
            continue;
        }
        let mut way = vec![(first, 0)];
        while let Some((at, next)) = way.last_mut() {
            let from = *at;
            let Some(n) = (*next..arrows.len()).find(|n| arrows[*n].from == from) else {
                way.pop();
                continue;
            };
            *next = n + 1;
            let to = arrows[n].to;
            if to != "[*]" && way.iter().any(|(left, _)| *left == to) {
                back.insert(n);
            } else if to != "[*]" && seen.insert(to) {
                way.push((to, 0));
            }
        }
    }
    back
}

/// `source`, a flowchart or a state diagram, as a flowchart the library draws without a doubt:
/// what an arrow says is a stop on its way, because it puts the text of an arrow beside another
/// one when two run together, and an arrow that goes back ends at the name of its box, because
/// it draws the way back over the other arrows. `boxes` comes back with the marked stops.
fn plainly(source: &str, mut boxes: Vec<(String, Mark)>) -> (String, Vec<(String, Mark)>) {
    let (mut lines, mut arrows, mut names) = (vec!["flowchart LR".to_owned()], vec![], HashMap::new());
    for line in source.lines().skip(1).map(str::trim) {
        if let Some(arrow) = Arrow::read(line) {
            arrows.push(arrow);
            continue;
        }
        let state = line.strip_prefix("state \"").and_then(|state| state.split_once("\" as "));
        if let Some((text, id)) = state {
            names.insert(id, text);
            lines.push(format!("  {id}(\"{text}\")"));
            continue;
        }
        if let Some((id, text)) = line.strip_suffix("\"]").and_then(|found| found.split_once("[\"")) {
            names.insert(id, text);
        }
        lines.push(format!("  {line}"));
    }
    let back = going_back(&arrows);
    for (n, Arrow { from, to, says }) in arrows.iter().enumerate() {
        let from = if *from == "[*]" {
            lines.push(format!("  start{n}@{{ shape: sm-circ }}"));
            format!("start{n}")
        } else {
            (*from).to_owned()
        };
        let to = if *to == "[*]" {
            lines.push(format!("  end{n}@{{ shape: fr-circ }}"));
            format!("end{n}")
        } else if back.contains(&n) {
            lines.push(format!("  back{n}@{{ shape: text, label: \"↩ {}\" }}", names.get(to).unwrap_or(to)));
            format!("back{n}")
        } else {
            (*to).to_owned()
        };
        boxes.extend(says.and_then(Mark::of_label).map(|mark| (format!("said{n}"), mark)));
        match says {
            Some(says) => lines.push(format!("  said{n}@{{ shape: text, label: \"{says}\" }}\n  {from} --- said{n}\n  said{n} --> {to}")),
            None => lines.push(format!("  {from} --> {to}")),
        }
    }
    (lines.join("\n"), boxes)
}

/// `source` with every text in quotes broken between words at `fold` columns.
fn folded(source: &str, fold: usize) -> String {
    let between = |line: &str, opens: &str, closes: &str| -> Option<String> {
        let (before, rest) = line.split_once(opens)?;
        let (text, after) = rest.rsplit_once(closes)?;
        Some(format!("{before}{opens}{}{closes}{after}", broken(text, fold)))
    };
    let lines = source.lines().map(|line| {
        between(line, "\"", "\"").unwrap_or_else(|| line.to_owned())
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn broken(text: &str, fold: usize) -> String {
    let mut lines: Vec<String> = vec![];
    for word in text.split(' ') {
        match lines.last_mut() {
            Some(line) if str_width(line) + 1 + str_width(word) <= fold => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines.join("<br>")
}

fn draw_uncached(source: &str, width: usize) -> Drawing {
    let source = coded(source);
    let Some(read) = marks::read(&source) else {
        let lines = fitted(&source, width, &payload(&source)?)?;
        return Ok(Drawn { lines, marked: vec![] }.decoded());
    };
    let payload = payload(&read.source)?;
    let lines = fitted(&read.source, width, &payload)?;
    Ok(Drawn { lines, marked: marked_texts(&payload, &read.boxes) }.decoded())
}

fn payload(source: &str) -> Result<Diagram, Refusal> {
    let registry = default_registry();
    let id = registry.detect(source).ok_or(Refusal::Unsupported)?;
    let instance = registry.create(id).ok_or(Refusal::Unsupported)?;
    instance
        .parse(source)
        .map_err(|_| invalid(source))?
        .into_payload()
        .map_err(|_| invalid(source))
}

fn marked_texts(payload: &Diagram, boxes: &[(String, Mark)]) -> Vec<(String, Mark)> {
    let (Diagram::Flowchart(graph) | Diagram::Class(graph) | Diagram::State(graph)) = payload else {
        return vec![];
    };
    let first = |label: &str| label.lines().next().unwrap_or_default().to_string();
    let boxes = boxes
        .iter()
        .filter_map(|(id, mark)| Some((first(&graph.nodes.get(id)?.label), *mark)));
    let arrows = graph.edges.iter().filter_map(|edge| {
        let text = first(edge.label.as_deref()?);
        let mark = Mark::of_label(&text)?;
        Some((text, mark))
    });
    let mut texts: Vec<_> = boxes.chain(arrows).filter(|(text, _)| !text.is_empty()).collect();
    texts.sort_by_key(|(text, _)| std::cmp::Reverse(text.len()));
    texts
}

fn few_enough(payload: &Diagram) -> Result<(), Refusal> {
    if nodes(payload) > MAX_NODES { Err(Refusal::TooLarge) } else { Ok(()) }
}

fn fitted(source: &str, width: usize, payload: &Diagram) -> Result<Vec<String>, Refusal> {
    few_enough(payload)?;
    let lines = text(source)?;
    if fits(&lines, width) {
        return Ok(lines);
    }
    let lines = top_down(source)
        .map(|source| text(&source))
        .transpose()?
        .ok_or(Refusal::TooWide)?;
    if fits(&lines, width) {
        Ok(lines)
    } else {
        Err(Refusal::TooWide)
    }
}

fn nodes(payload: &Diagram) -> usize {
    match payload {
        Diagram::Flowchart(graph) | Diagram::Class(graph) | Diagram::State(graph) => {
            graph.nodes.len()
        }
        Diagram::Sequence(sequence) => sequence.participants.len(),
    }
}

fn text(source: &str) -> Result<Vec<String>, Refusal> {
    let drawn = render_diagram(source, OutputFormat::Text, &RenderConfig::default())
        .map_err(|_| invalid(source))?;
    let mut lines: Vec<String> = drawn.lines().map(|l| l.trim_end().to_string()).collect();
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    Ok(lines)
}

fn fits(lines: &[String], width: usize) -> bool {
    lines.iter().all(|l| str_width(l) <= width)
}

fn invalid(source: &str) -> Refusal {
    let report: serde_json::Value =
        serde_json::from_str(&validate_diagram(source)).unwrap_or_default();
    let at = |field: &str| {
        report["diagnostics"][0][field]
            .as_u64()
            .map(|n| n as usize)
    };
    Refusal::Invalid {
        line: at("line"),
        column: at("column"),
    }
}

fn top_down(source: &str) -> Option<String> {
    let mut changed = false;
    let lines: Vec<String> = source
        .lines()
        .map(|line| {
            let mut words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
            let horizontal = |w: &str| matches!(w.trim_end_matches(';'), "LR" | "RL");
            let turned = match words.as_mut_slice() {
                [kind, dir, ..] if (kind == "flowchart" || kind == "graph") && horizontal(dir) => {
                    *dir = format!("TD{}", &dir[2..]);
                    true
                }
                [kind, dir] if kind == "direction" && horizontal(dir) => {
                    *dir = "TB".to_string();
                    true
                }
                _ => false,
            };
            if !turned {
                return line.to_string();
            }
            changed = true;
            let indent = &line[..line.len() - line.trim_start().len()];
            format!("{indent}{}", words.join(" "))
        })
        .collect();
    changed.then(|| lines.join("\n"))
}

struct Cache {
    capacity: usize,
    entries: Vec<((u64, usize), Drawing)>,
}

impl Cache {
    fn new(capacity: usize) -> Self {
        Self {
            capacity,
            entries: Vec::with_capacity(capacity),
        }
    }

    fn get_or_insert(&mut self, key: (u64, usize), draw: impl FnOnce() -> Drawing) -> Drawing {
        if let Some(i) = self.entries.iter().position(|(k, _)| *k == key) {
            let entry = self.entries.remove(i);
            self.entries.push(entry);
        } else {
            if self.entries.len() == self.capacity {
                self.entries.drain(..1);
            }
            self.entries.push((key, draw()));
        }
        self.entries.last().map(|(_, d)| d.clone()).expect("just pushed")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_left_to_right_header_and_direction_lines_turn_top_down() {
        assert_eq!(
            top_down("%% c\n  flowchart LR\n  A --> B\n  subgraph S\n    direction RL\n  end").as_deref(),
            Some("%% c\n  flowchart TD\n  A --> B\n  subgraph S\n    direction TB\n  end")
        );
        assert_eq!(top_down("graph LR;\nA-->B").as_deref(), Some("graph TD;\nA-->B"));
        assert_eq!(top_down("graph RL\nA-->B").as_deref(), Some("graph TD\nA-->B"));
        assert_eq!(top_down("flowchart TD\nA-->B"), None);
    }

    #[test]
    fn the_cache_draws_once_per_key_and_forgets_the_oldest_beyond_its_size() {
        let mut cache = Cache::new(2);
        let mut calls = 0;
        let mut get = |cache: &mut Cache, key| {
            cache.get_or_insert(key, || {
                calls += 1;
                Ok(Drawn { lines: vec![format!("{key:?}")], marked: vec![] })
            })
        };
        let keys = [(1, 80), (1, 80), (1, 60), (1, 80), (2, 80), (1, 80), (1, 60)];
        let drawn: Vec<Drawing> = keys.iter().map(|&key| get(&mut cache, key)).collect();
        let expected: Vec<Drawing> = keys.iter().map(|key| Ok(Drawn { lines: vec![format!("{key:?}")], marked: vec![] })).collect();
        assert_eq!(drawn, expected);
        assert_eq!(calls, 4);
    }

    #[test]
    fn more_than_a_hundred_nodes_is_too_large() {
        let mut source = String::from("flowchart TD\n");
        for i in 0..=MAX_NODES {
            source.push_str(&format!("  N{i}\n"));
        }
        assert_eq!(draw_uncached(&source, 10_000), Err(Refusal::TooLarge));
        let at_limit: String = source.lines().take(MAX_NODES + 1).collect::<Vec<_>>().join("\n");
        assert!(draw_uncached(&at_limit, 10_000).is_ok());
    }

    #[test]
    fn invalid_syntax_reports_its_line_and_column() {
        assert_eq!(
            draw_uncached("flowchart TD\n  A --> \n  B[[[ --> ", 80),
            Err(Refusal::Invalid {
                line: Some(2),
                column: Some(9)
            })
        );
    }

    // spec: task-specs-screen/diagrams/signs-in-titles [unit]
    #[test]
    fn a_code_is_drawn_as_the_sign_it_stands_for() {
        let drawn = draw_uncached("flowchart LR\n  n0[\"Refund #34;in full#34; #91;EUR#93; #124; 100 #37;#59; end\"] -->|a #58; b| n1[\"#1 of 2\"]", 200).unwrap().lines.join("\n");
        for said in ["Refund \"in full\" [EUR] | 100 %; end", "a : b", "#1 of 2"] {
            assert!(drawn.contains(said), "{said}:\n{drawn}");
        }
        let states = draw_uncached("stateDiagram-v2\n  state \"on #34;hold#34;\" as n0\n  [*] --> n0\n  n0 --> n0 : retry #91;fails#93;", 200).unwrap().lines.join("\n");
        assert!(states.contains("on \"hold\"") && states.contains("retry [fails]"), "{states}");
    }

    // spec: task-specs-screen/diagrams/components [unit]
    #[test]
    fn what_an_arrow_says_is_on_it_and_not_beside_another() {
        let links = "flowchart LR\n  n0[\"billing\"]\n  n1[\"ledger\"]\n  n0 -->|depends on| n1\n  n0 -->|Entries#58; post, posted, entries| n1";
        for width in [200, 60] {
            let drawn = draw_folded(links, width).unwrap().lines.join("\n");
            assert!(drawn.contains("─depends on─") && drawn.contains("─Entries: post,"), "{drawn}");
        }
    }

    // spec: task-specs-screen/diagrams/machine-node [unit]
    #[test]
    fn an_arrow_that_goes_back_ends_at_the_name_of_its_state() {
        let machine = "stateDiagram-v2\n  state \"placed\" as n0\n  state \"paid\" as n1\n  state \"sent\" as n2\n  [*] --> n0\n  n0 --> n1 : pay\n  n1 --> n1 : refund-part #91;money is left#93;\n  n1 --> n2 : send\n  n2 --> n0 : return\n  n2 --> [*]";
        for width in [200, 90, 60] {
            let drawn = draw_folded(machine, width).unwrap().lines.join("\n");
            for said in ["↩ paid", "↩ placed", "●", "◉", "pay", "send", "return", "refund-part"] {
                assert_eq!(drawn.matches(said).count(), 1, "{said} at {width}:\n{drawn}");
            }
        }
    }

    // spec: task-specs-screen/diagrams/too-large [unit]
    #[test]
    fn a_text_too_long_for_the_width_is_folded_inside_its_box() {
        let tree = "flowchart LR\n  n0[\"billing\"]\n  n1[\"+ Partial refunds\"]\n  n2[\"+ The refund sheet #34;always#34; shows what is left of the order · new\"]\n  n0 --> n1\n  n1 --> n2";
        assert_eq!(draw_uncached(tree, 60), Err(Refusal::TooWide));
        let drawn = draw_folded(tree, 60).unwrap();
        let shown = drawn.lines.join("\n");
        assert!(fits(&drawn.lines, 60) && !shown.contains("<br>"), "{shown}");
        for word in "+ The refund sheet \"always\" shows what is left of the order · new".split(' ') {
            assert!(shown.contains(word), "{word}:\n{shown}");
        }
        assert!(draw_folded(tree, 200).unwrap().lines.iter().any(|line| line.contains("always\" shows what is left of the order · new")), "what fits is not folded");
        assert_eq!(draw_folded(tree, 12), Err(Refusal::TooWide));
        let long = format!("flowchart LR\n{}", (1..60).map(|n| format!("  n0 --> n{n}\n")).collect::<String>());
        assert_eq!((draw_uncached(&long, 200).is_ok(), draw_folded(&long, 200)), (true, Err(Refusal::TooLarge)));
    }

    // spec: diagram-marks/terminal/colour-only-reinforces [unit]
    #[test]
    fn a_folded_diagram_paints_its_marked_boxes_and_arrows() {
        let marks = "\n  classDef added fill:#fff\n  classDef changed fill:#fff\n  classDef removed fill:#fff";
        let tree = format!("flowchart LR\n  n0[\"billing\"]\n  n1[\"+ Refund #34;a part#34;\"]\n  n0 --> n1\n  n0 -->|~ depends on · changed| n1{marks}\n  class n1 added");
        let machine = format!("stateDiagram-v2\n  state \"placed\" as n0\n  state \"paid\" as n1\n  [*] --> n0\n  n0 --> n1 : − pay · removed{marks}");
        let dependencies = format!("flowchart LR\n    billing[\"billing\"]\n    mail[\"mail\"]\n    billing -- \"+\" --> mail{marks}\n    linkStyle 0 stroke:#1a7f37");
        for (source, painted) in [
            (tree, vec![("+ Refund \"a part\"", Color::Green), ("~ depends on · changed", Color::Yellow)]),
            (machine, vec![("− pay · removed", Color::Red)]),
            (dependencies, vec![("+", Color::Green)]),
        ] {
            let drawn = draw_folded(&source, 200).unwrap();
            let text = drawn.lines.join("\n");
            assert!(!text.contains("classDef") && !text.contains("linkStyle") && !text.contains("--> "), "{text}");
            let spans: Vec<_> = drawn.spans(Style::new()).flatten().filter_map(|span| Some((span.content.to_string(), span.style.fg?))).collect();
            for (said, colour) in painted {
                assert!(spans.contains(&(said.to_owned(), colour)), "{said} in {spans:?}\n{text}");
            }
        }
    }

    #[test]
    fn other_kinds_are_unsupported() {
        for source in ["pie\n  \"a\": 1", "gantt\n  title x", "erDiagram\n  A ||--o{ B : has"] {
            assert_eq!(draw_uncached(source, 80), Err(Refusal::Unsupported), "{source}");
        }
    }

    fn drawn(source: &str) -> (String, Vec<(String, Color)>) {
        let drawn = draw_uncached(source, 200).unwrap_or_else(|refusal| panic!("{source}: {refusal:?}"));
        let text = drawn.lines.join("\n");
        let coloured = drawn
            .spans(Style::new())
            .flatten()
            .filter_map(|span| Some((span.content.to_string(), span.style.fg?)))
            .collect();
        (text, coloured)
    }

    // spec: diagram-marks/terminal/symbols [unit]
    #[test]
    fn a_marked_diagram_of_each_kind_is_drawn_with_its_symbols() {
        let classes = "classDef added fill:#fff\nclassDef changed fill:#fff\nclassDef removed fill:#fff\n";
        for source in [
            format!("flowchart TD\n{classes}A[Alpha]:::added --> B[Beta]\nC --> B\nclass B changed\nclass C removed"),
            format!("stateDiagram-v2\n{classes}Alpha:::added --> Beta\nC --> Beta\nclass Beta changed\nclass C removed"),
            format!("classDiagram\n{classes}class Alpha:::added\nclass Beta\nclass C\ncssClass \"Beta\" changed\nC:::removed\nAlpha --> Beta\nC --> Beta"),
        ] {
            let (text, _) = drawn(&source);
            for name in ["+ Alpha", "~ Beta", "− C"] {
                assert!(text.contains(name), "{name} in\n{text}");
            }
            assert!(!text.contains("classDef") && !text.contains(":::"), "{text}");
        }
    }

    // spec: diagram-marks/terminal/arrow-symbols [unit]
    #[test]
    fn a_marked_arrow_shows_its_symbol() {
        let (text, coloured) = drawn("flowchart TD\nclassDef removed fill:#fff\nA -->|−| B\nlinkStyle 0 stroke:#f00");
        assert!(text.contains('−') && !text.contains("linkStyle"), "{text}");
        assert_eq!(coloured, vec![("−".to_string(), Color::Red)]);
    }

    // spec: diagram-marks/terminal/colour-only-reinforces [unit]
    #[test]
    fn colour_only_reinforces_the_symbols() {
        let source = "flowchart TD\nclassDef added fill:#fff\nA[+ Alpha]:::added --> B[~ Beta]:::changed\nB --> C[- Gamma]:::removed";
        let lines = draw_uncached(source, 200).unwrap();
        let plain: Vec<String> = lines.clone().spans(Style::new()).map(|spans| spans.iter().map(|s| s.content.as_ref()).collect()).collect();
        assert_eq!(plain, lines.lines);
        let (_, coloured) = drawn(source);
        let expected = [("+ Alpha", Color::Green), ("~ Beta", Color::Yellow), ("− Gamma", Color::Red)];
        assert_eq!(coloured, expected.map(|(text, colour)| (text.to_string(), colour)).to_vec());
    }

    // spec: diagram-marks/terminal/unmarked-as-before [unit]
    #[test]
    fn a_diagram_without_marks_is_drawn_as_before() {
        let source = "flowchart TD\nclassDef warning fill:#f00\nA:::warning -->|+ 1 retry| B";
        let drawn = draw_uncached(source, 200).unwrap();
        assert_eq!(drawn.lines, text(source).unwrap());
        assert!(drawn.marked.is_empty());
    }
}
