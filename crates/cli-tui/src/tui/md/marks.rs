// implements: diagram-marks
//! What a diagram adds, changes and removes: the `added`, `changed` and `removed` classes and the
//! symbol each marked text carries. The terminal library draws neither for every kind of diagram,
//! so the styling is read here, taken out of the source and the missing symbols written into it.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Added,
    Changed,
    Removed,
}

impl Mark {
    fn named(name: &str) -> Option<Mark> {
        match name {
            "added" => Some(Mark::Added),
            "changed" => Some(Mark::Changed),
            "removed" => Some(Mark::Removed),
            _ => None,
        }
    }

    fn symbol(self) -> &'static str {
        match self {
            Mark::Added => "+",
            Mark::Changed => "~",
            Mark::Removed => "−",
        }
    }

    /// The mark a label starts with: the symbol alone or followed by a space.
    pub fn of_label(label: &str) -> Option<Mark> {
        [("+", Mark::Added), ("~", Mark::Changed), ("−", Mark::Removed), ("-", Mark::Removed)]
            .into_iter()
            .find(|(symbol, _)| {
                label
                    .strip_prefix(symbol)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
            })
            .map(|(_, mark)| mark)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Flowchart,
    State,
    Class,
}

pub struct Marked {
    /// The source without its styling, every marked box carrying its symbol.
    pub source: String,
    pub boxes: Vec<(String, Mark)>,
}

fn kind(source: &str) -> Option<Kind> {
    let mut front_matter = false;
    for line in source.lines().map(str::trim) {
        if line == "---" {
            front_matter = !front_matter;
        } else if !front_matter && !line.is_empty() && !line.starts_with("%%") {
            return match line.split_whitespace().next()? {
                "flowchart" | "graph" => Some(Kind::Flowchart),
                "stateDiagram" | "stateDiagram-v2" => Some(Kind::State),
                "classDiagram" => Some(Kind::Class),
                _ => None,
            };
        }
    }
    None
}

fn words(line: &str) -> Vec<&str> {
    line.split(|c: char| c.is_whitespace() || c == ';')
        .filter(|word| !word.is_empty())
        .collect()
}

fn declares_a_mark(source: &str) -> bool {
    source.lines().map(words).any(|words| {
        words.first() == Some(&"classDef")
            && words
                .get(1)
                .is_some_and(|names| names.split(',').any(|name| Mark::named(name).is_some()))
    })
}

fn is_id(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The identifier a `:::` follows, past the shape or label written between them.
fn id_before(text: &str) -> Option<&str> {
    let mut text = text.trim_end();
    if text.ends_with([']', ')', '}']) {
        let open = text.rfind(['[', '(', '{'])?;
        text = text[..open].trim_end_matches(['[', '(', '{']);
    }
    let start = text
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_id(*c))
        .last()?
        .0;
    Some(&text[start..])
}

/// Takes the `:::name` annotations out of a line.
fn strip_annotations(line: &str, assigned: &mut Vec<(String, Mark)>) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find(":::") {
        out.push_str(&rest[..at]);
        rest = &rest[at + 3..];
        let end = rest.find(|c: char| !(is_id(c) || c == '-')).unwrap_or(rest.len());
        let (name, after) = rest.split_at(end);
        if let (Some(mark), Some(id)) = (Mark::named(name), id_before(&out)) {
            assigned.push((id.to_string(), mark));
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Whether `line` is a styling statement, after recording the marks it gives.
fn styling(line: &str, kind: Kind, assigned: &mut Vec<(String, Mark)>) -> bool {
    let words = words(line);
    match words.first() {
        Some(&("classDef" | "style" | "linkStyle")) => true,
        Some(&keyword) if keyword == "cssClass" || keyword == "class" && kind != Kind::Class => {
            if let Some(mark) = words.last().and_then(|name| Mark::named(name)) {
                for id in words[1..words.len() - 1].join("").split(',') {
                    let id = id.trim_matches(['"', '`']);
                    assigned.push((id.to_string(), mark));
                }
            }
            true
        }
        _ => false,
    }
}

/// Where the text of the box `id` is written on `line`, as a byte offset.
fn label_at(line: &str, id: &str, kind: Kind) -> Option<usize> {
    let opening = |from: usize| {
        let rest = &line[from..];
        let open = rest.len() - rest.trim_start_matches(['[', '(', '{']).len();
        (open > 0).then(|| from + open + usize::from(rest[open..].starts_with('"')))
    };
    if kind == Kind::State {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        if let Some(rest) = trimmed.strip_prefix("state \"") {
            let (_, name) = rest.split_once("\" as ")?;
            return (name.trim() == id).then_some(indent + "state \"".len());
        }
        let rest = trimmed.strip_prefix(id)?.trim_start();
        let text = rest.strip_prefix(':')?.trim_start();
        return Some(line.len() - text.len());
    }
    line.match_indices(id).find_map(|(at, _)| {
        let starts = !line[..at].chars().next_back().is_some_and(is_id);
        starts.then(|| opening(at + id.len())).flatten()
    })
}

fn is_group(source: &str, id: &str) -> bool {
    source.lines().map(str::trim).any(|line| {
        let words = words(line);
        match words.as_slice() {
            ["subgraph", name, ..] => name.split('[').next() == Some(id),
            ["state", name, "{"] => *name == id,
            _ => false,
        }
    })
}

/// Writes the symbol of `mark` before the text of the box `id`, unless it is there.
fn label(lines: &mut Vec<String>, id: &str, mark: Mark, kind: Kind) {
    let symbol = mark.symbol();
    for line in lines.iter_mut() {
        let Some(at) = label_at(line, id, kind) else {
            continue;
        };
        let text = &line[at..];
        if text.starts_with(symbol) {
            return;
        }
        let dash = mark == Mark::Removed && text.starts_with('-');
        let end = if dash {
            at + 1 + text[1..].len() - text[1..].trim_start().len()
        } else {
            at
        };
        line.replace_range(at..end, &format!("{symbol} "));
        return;
    }
    lines.push(match kind {
        Kind::Flowchart => format!("{id}[\"{symbol} {id}\"]"),
        Kind::State => format!("state \"{symbol} {id}\" as {id}"),
        Kind::Class => format!("class {id}[\"{symbol} {id}\"]"),
    });
}

/// `None` for a diagram that marks nothing, which is drawn as it is written.
pub fn read(source: &str) -> Option<Marked> {
    let kind = kind(source)?;
    if !declares_a_mark(source) {
        return None;
    }
    let mut assigned = vec![];
    let mut lines: Vec<String> = source
        .lines()
        .filter(|line| !styling(line.trim(), kind, &mut assigned))
        .map(str::to_string)
        .collect();
    for line in &mut lines {
        *line = strip_annotations(line, &mut assigned);
    }
    let mut boxes: Vec<(String, Mark)> = vec![];
    for (id, mark) in assigned {
        boxes.retain(|(other, _)| *other != id);
        boxes.push((id, mark));
    }
    boxes.retain(|(id, _)| !is_group(source, id));
    for (id, mark) in &boxes {
        label(&mut lines, id, *mark, kind);
    }
    Some(Marked {
        source: lines.join("\n"),
        boxes,
    })
}
