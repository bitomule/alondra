// implements: diagram-marks
use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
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

fn draw_uncached(source: &str, width: usize) -> Drawing {
    let Some(read) = marks::read(source) else {
        let lines = fitted(source, width, &payload(source)?)?;
        return Ok(Drawn { lines, marked: vec![] });
    };
    let payload = payload(&read.source)?;
    let lines = fitted(&read.source, width, &payload)?;
    Ok(Drawn { lines, marked: marked_texts(&payload, &read.boxes) })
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

fn fitted(source: &str, width: usize, payload: &Diagram) -> Result<Vec<String>, Refusal> {
    if nodes(payload) > MAX_NODES {
        return Err(Refusal::TooLarge);
    }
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
