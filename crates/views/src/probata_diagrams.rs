// implements: task-specs-screen
//! The diagrams of a Probata map, each written twice from the same boxes and arrows: as Mermaid
//! text, and as the list a client reads where the drawing does not fit.
use super::{
    text::t,
    Lang, MapBlock, SheetChange,
};

/// The mark classes a diagram declares, with the colours they have where the reader paints none.
const MARKS: [(SheetChange, &str, &str); 3] = [
    (SheetChange::New, "added", "fill:#d7f5dd,stroke:#1a7f37,color:#0b3d1a"),
    (SheetChange::Changed, "changed", "fill:#fff0c2,stroke:#9a6700,color:#4d3300"),
    (SheetChange::Removed, "removed", "fill:#ffdcd9,stroke:#cf222e,color:#67060c"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Shape {
    /// Every box but the first hangs from one other.
    Tree,
    /// Boxes joined by arrows that say something.
    Graph,
    /// States joined by events.
    States,
}

struct Box {
    text: String,
    starts: bool,
    ends: bool,
    change: SheetChange,
}

struct Arrow {
    from: usize,
    to: usize,
    says: Option<String>,
    marked: bool,
}

pub(super) struct Diagram {
    shape: Shape,
    boxes: Vec<Box>,
    arrows: Vec<Arrow>,
}

/// Where a diagram Alondra draws comes from.
pub(super) fn origin(lang: Lang) -> String {
    t!(lang, "Generated from the specs", "Generado de las specs").into()
}

/// The signs Mermaid reads as its own, written as the codes it draws them from.
fn escaped(text: &str) -> String {
    text.chars().map(|sign| match sign {
        '"' | '#' | ';' | ':' | '|' | '%' | '<' | '>' | '[' | ']' | '{' | '}' | '\\' | '&' | '`' => format!("#{};", u32::from(sign)),
        '\n' | '\r' | '\t' => " ".into(),
        other => other.into(),
    }).collect()
}

impl Diagram {
    pub fn new(shape: Shape) -> Self {
        Self { shape, boxes: vec![], arrows: vec![] }
    }

    pub fn add(&mut self, text: impl Into<String>) -> usize {
        self.state(text, false, false)
    }

    pub fn state(&mut self, text: impl Into<String>, starts: bool, ends: bool) -> usize {
        self.boxes.push(Box { text: text.into(), starts, ends, change: SheetChange::Unchanged });
        self.boxes.len() - 1
    }

    /// The box that says `text`, added when there is none.
    pub fn named(&mut self, text: &str) -> usize {
        self.boxes.iter().position(|found| found.text == text).unwrap_or_else(|| self.add(text))
    }

    pub fn join(&mut self, from: usize, to: usize, says: Option<String>) {
        self.arrows.push(Arrow { from, to, says, marked: false });
    }

    /// An arrow whose text starts with the sign of what changes it.
    pub fn join_marked(&mut self, from: usize, to: usize, says: String) {
        self.arrows.push(Arrow { from, to, says: Some(says), marked: true });
    }

    /// Paints a box whose text starts with the sign of `change`.
    pub fn paint(&mut self, at: usize, change: SheetChange) {
        self.boxes[at].change = change;
    }

    /// A box that hangs from `parent`.
    pub fn under(&mut self, parent: usize, text: impl Into<String>) -> usize {
        let child = self.add(text);
        self.join(parent, child, None);
        child
    }

    pub fn has_arrows(&self) -> bool {
        !self.arrows.is_empty()
    }

    pub fn block(&self, title: String, lang: Lang) -> MapBlock {
        MapBlock::Diagram {
            title,
            code: self.mermaid(),
            mark: None,
            origin: Some(origin(lang)),
            list: self.list(lang),
        }
    }

    fn mermaid(&self) -> String {
        let states = self.shape == Shape::States;
        let mut lines = vec![if states { "stateDiagram-v2" } else { "flowchart LR" }.to_owned()];
        lines.extend(self.boxes.iter().enumerate().map(|(n, found)| match states {
            true => format!("  state \"{}\" as n{n}", escaped(&found.text)),
            false => format!("  n{n}[\"{}\"]", escaped(&found.text)),
        }));
        lines.extend(self.boxes.iter().enumerate().filter(|(_, found)| found.starts).map(|(n, _)| format!("  [*] --> n{n}")));
        lines.extend(self.arrows.iter().map(|Arrow { from, to, says, .. }| match (says, states) {
            (None, _) => format!("  n{from} --> n{to}"),
            (Some(says), true) => format!("  n{from} --> n{to} : {}", escaped(says)),
            (Some(says), false) => format!("  n{from} -->|{}| n{to}", escaped(says)),
        }));
        lines.extend(self.boxes.iter().enumerate().filter(|(_, found)| found.ends).map(|(n, _)| format!("  n{n} --> [*]")));
        lines.extend(self.marks());
        lines.join("\n")
    }

    /// The class of each box the change marks. An arrow has none: its text is enough, once the
    /// diagram declares the classes.
    fn marks(&self) -> Vec<String> {
        let of = |change: SheetChange| self.boxes.iter().enumerate().filter(move |(_, found)| found.change == change).map(|(n, _)| format!("n{n}")).collect::<Vec<_>>();
        if !self.arrows.iter().any(|arrow| arrow.marked) && MARKS.iter().all(|(change, ..)| of(*change).is_empty()) {
            return vec![];
        }
        let declared = MARKS.iter().map(|(_, name, colours)| format!("  classDef {name} {colours}"));
        let given = MARKS.iter().map(|(change, name, _)| (of(*change), name)).filter(|(boxes, _)| !boxes.is_empty()).map(|(boxes, name)| format!("  class {} {name}", boxes.join(",")));
        declared.chain(given).collect()
    }

    fn list(&self, lang: Lang) -> Vec<String> {
        let mut lines = vec![];
        if self.shape == Shape::Tree {
            self.branch(0, 0, &mut lines);
            return lines;
        }
        lines.extend(self.boxes.iter().map(|found| {
            let ends = match (found.starts, found.ends) {
                (true, true) => format!(" ({})", t!(lang, "start and end", "inicio y final")),
                (true, false) => format!(" ({})", t!(lang, "start", "inicio")),
                (false, true) => format!(" ({})", t!(lang, "end", "final")),
                (false, false) => String::new(),
            };
            format!("{}{ends}", found.text)
        }));
        lines.extend(self.arrows.iter().map(|arrow| {
            let says = arrow.says.as_ref().map(|says| format!(": {says}")).unwrap_or_default();
            format!("{} → {}{says}", self.boxes[arrow.from].text, self.boxes[arrow.to].text)
        }));
        lines
    }

    fn branch(&self, at: usize, depth: usize, lines: &mut Vec<String>) {
        let Some(found) = self.boxes.get(at) else { return };
        lines.push(match depth {
            0 => found.text.clone(),
            _ => format!("{}└ {}", "  ".repeat(depth - 1), found.text),
        });
        for arrow in self.arrows.iter().filter(|arrow| arrow.from == at) {
            self.branch(arrow.to, depth + 1, lines);
        }
    }
}
