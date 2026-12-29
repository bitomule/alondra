// implements: spec-summaries/plan
//! How a plan opens: before the first point of its checklist, a paragraph that says what changes, a
//! paragraph that says why and at least one block that shows it. Only the structure is read, never
//! the words.
use crate::checklist::task_text;
use crate::spec_summary::{MERMAID_KINDS, WHY_MAX};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    Paragraph(String),
    /// A block that shows the change: a table, a drawn Mermaid diagram or an image.
    Shown,
    /// A list, a quote or a block of code: it neither opens the plan nor shows the change.
    Other,
}

pub(crate) fn fix() -> String {
    format!("your plan does not open with what changes. Before the first point of the checklist write a paragraph that says what changes, a paragraph that says why, each of at most {WHY_MAX} characters, and at least one block that shows it: a table, a Mermaid diagram ({}), an image or a further short paragraph. Headings may stand between them", MERMAID_KINDS.join(", "))
}

pub(crate) fn opens(plan: &str) -> bool {
    let parts = parts_before_the_checklist(plan);
    let short = |part: &&Part| matches!(part, Part::Paragraph(text) if text.chars().count() <= WHY_MAX);
    let paragraphs: Vec<&Part> = parts.iter().filter(|part| matches!(part, Part::Paragraph(_))).collect();
    let [what, why, further @ ..] = paragraphs.as_slice() else { return false };
    parts.first() == Some(*what) && short(what) && short(why) && (parts.contains(&Part::Shown) || further.iter().any(short))
}

/// The first two paragraphs the plan opens with, before the first point of its checklist.
pub fn opening_paragraphs(plan: &str) -> Vec<String> {
    parts_before_the_checklist(plan).into_iter().filter_map(|part| match part {
        Part::Paragraph(text) if !text.starts_with(['<', '[', '|']) => Some(text),
        _ => None,
    }).take(2).collect()
}

fn parts_before_the_checklist(plan: &str) -> Vec<Part> {
    let mut parts = vec![];
    let mut paragraph: Vec<&str> = vec![];
    let (mut in_list, mut after_blank) = (false, false);
    let mut lines = plan.lines().peekable();
    while let Some(raw) = lines.next() {
        let line = raw.trim();
        if task_text(line).is_some() {
            break;
        }
        if line.is_empty() {
            close(&mut paragraph, &mut parts);
            after_blank = true;
            continue;
        }
        in_list &= !after_blank || raw.starts_with([' ', '\t']);
        after_blank = false;
        if let Some(marker) = ["```", "~~~"].into_iter().find(|marker| line.starts_with(marker)) {
            close(&mut paragraph, &mut parts);
            let language = line.trim_start_matches(['`', '~']).trim();
            let mut kind = None;
            for inner in lines.by_ref().map(str::trim).take_while(|inner| !inner.starts_with(marker)) {
                kind = kind.or_else(|| inner.split_whitespace().next());
            }
            let drawn = language == "mermaid" && kind.is_some_and(|kind| MERMAID_KINDS.contains(&kind));
            parts.push(if drawn { Part::Shown } else { Part::Other });
        } else if !paragraph.is_empty() && is_line_of(line, &['=', '-']) {
            paragraph.clear();
        } else if is_heading(line) || is_line_of(line, &['-', '*', '_']) {
            close(&mut paragraph, &mut parts);
            in_list = false;
        } else if line.contains('|') && lines.peek().is_some_and(|next| is_table_rule(next.trim())) {
            close(&mut paragraph, &mut parts);
            while lines.next_if(|row| row.contains('|')).is_some() {}
            parts.push(Part::Shown);
        } else if is_list_item(line) || line.starts_with('>') {
            close(&mut paragraph, &mut parts);
            parts.push(Part::Other);
            in_list = true;
        } else if !in_list {
            paragraph.push(line);
        }
    }
    close(&mut paragraph, &mut parts);
    parts
}

fn close(paragraph: &mut Vec<&str>, parts: &mut Vec<Part>) {
    if paragraph.is_empty() {
        return;
    }
    parts.push(if paragraph.iter().all(|line| is_image(line)) { Part::Shown } else { Part::Paragraph(paragraph.join(" ")) });
    paragraph.clear();
}

fn is_heading(line: &str) -> bool {
    let level = line.bytes().take_while(|byte| *byte == b'#').count();
    (1..=6).contains(&level) && (line.len() == level || line[level..].starts_with(' '))
}

/// Whether `line` is one of `marks` repeated: a rule, or the underline of a heading.
fn is_line_of(line: &str, marks: &[char]) -> bool {
    line.len() >= 3 && marks.iter().any(|mark| line.chars().all(|c| c == *mark))
}

fn is_table_rule(line: &str) -> bool {
    line.contains('|') && line.contains('-') && line.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

fn is_list_item(line: &str) -> bool {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let rest = if digits > 0 { line[digits..].strip_prefix(['.', ')']) } else { line.strip_prefix(['-', '*', '+']) };
    rest.is_some_and(|rest| rest.starts_with(' '))
}

fn is_image(line: &str) -> bool {
    line.strip_prefix("![").and_then(|rest| rest.split_once("](")).is_some_and(|(_, target)| target.len() > 1 && target.find(')') == Some(target.len() - 1))
}
