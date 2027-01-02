// implements: task-specs-screen
//! The sheet of a decision's file: its title and the text under each heading of its body.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub heading: String,
    /// The lines under the heading, without the blank lines around them.
    pub lines: Vec<String>,
    heading_raw: String,
    before: Vec<String>,
    after: Vec<String>,
    read: Vec<String>,
    raws: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub title: String,
    read_title: String,
    head: String,
    preamble: String,
    pub sections: Vec<Section>,
    eol: String,
}

/// The headings every decision is written under.
const USUAL: [&str; 2] = ["Context", "Decision"];

impl Section {
    /// A section the file does not hold yet.
    fn unwritten(heading: &str) -> Section {
        Section { heading: heading.to_owned(), lines: vec![], heading_raw: String::new(), before: vec![], after: vec![], read: vec![], raws: vec![] }
    }

    /// Writes the section at the end of `out`, a blank line apart from what is there.
    fn add(&self, eol: &str, out: &mut String) {
        if !out.ends_with(&format!("{eol}{eol}")) {
            out.push_str(eol);
        }
        out.push_str(&format!("## {}{eol}{eol}", self.heading));
        let end = self.lines.iter().rposition(|line| !line.is_empty()).map_or(0, |at| at + 1);
        for line in &self.lines[..end] {
            out.push_str(line);
            out.push_str(eol);
        }
    }
}

fn front_matter(text: &str) -> usize {
    let mut at = 0;
    let mut lines = text.split_inclusive('\n');
    let Some(fence) = lines.next().map(str::trim_end).filter(|line| matches!(*line, "---" | "+++")) else { return 0 };
    at += text.split_inclusive('\n').next().map_or(0, str::len);
    for line in lines {
        at += line.len();
        if line.trim_end() == fence {
            return at;
        }
    }
    0
}

fn title_of(head: &str) -> String {
    head.lines().skip(1).find_map(|line| {
        let rest = line.strip_prefix("title")?.trim_start();
        let value = rest.strip_prefix('=').or_else(|| rest.strip_prefix(':'))?.trim();
        Some(value.strip_prefix('"').and_then(|value| value.strip_suffix('"')).map_or_else(|| value.to_owned(), |value| value.replace("\\\"", "\"").replace("\\\\", "\\")))
    }).unwrap_or_default()
}

impl Decision {
    pub fn open(text: &str) -> Decision {
        let head_end = front_matter(text);
        let (head, body) = text.split_at(head_end);
        let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let mut preamble = String::new();
        let mut sections: Vec<Section> = vec![];
        let mut fenced = false;
        for line in body.split_inclusive('\n') {
            if line.trim_start().starts_with("```") {
                fenced = !fenced;
            }
            if let Some(heading) = line.strip_prefix("## ").filter(|_| !fenced) {
                sections.push(Section { heading: heading.trim().to_owned(), lines: vec![], heading_raw: line.to_owned(), before: vec![], after: vec![], read: vec![], raws: vec![] });
                continue;
            }
            match sections.last_mut() {
                Some(section) => section.raws.push(line.to_owned()),
                None => preamble.push_str(line),
            }
        }
        for section in &mut sections {
            let raws = std::mem::take(&mut section.raws);
            let blank = |line: &String| line.trim().is_empty();
            let start = raws.iter().position(|line| !blank(line)).unwrap_or(raws.len());
            let end = raws.iter().rposition(|line| !blank(line)).map_or(start, |at| at + 1);
            section.before = raws[..start].to_vec();
            section.after = raws[end..].to_vec();
            section.raws = raws[start..end].to_vec();
            section.lines = section.raws.iter().map(|line| line.trim_end_matches(['\r', '\n']).to_owned()).collect();
            section.read = section.lines.clone();
        }
        if head_end > 0 && preamble.trim().is_empty() && sections.iter().all(|section| USUAL.contains(&section.heading.as_str())) {
            for (at, heading) in USUAL.into_iter().enumerate() {
                if !sections.iter().any(|section| section.heading == heading) {
                    sections.insert(at.min(sections.len()), Section::unwritten(heading));
                }
            }
        }
        let title = title_of(head);
        Decision { read_title: title.clone(), title, head: head.to_owned(), preamble, sections, eol: eol.to_owned() }
    }

    pub fn render(&self) -> String {
        let mut out = if self.title == self.read_title { self.head.clone() } else { retitled(&self.head, &self.title) };
        out.push_str(&self.preamble);
        let eol = &self.eol;
        for (at, section) in self.sections.iter().enumerate() {
            let followed = self.sections[at + 1..].iter().any(|next| !next.heading_raw.is_empty());
            if section.heading_raw.is_empty() {
                if section.lines.iter().any(|line| !line.is_empty()) {
                    section.add(eol, &mut out);
                    if followed {
                        out.push_str(eol);
                    }
                }
                continue;
            }
            out.push_str(&section.heading_raw);
            section.before.iter().for_each(|line| out.push_str(line));
            if section.lines == section.read {
                section.raws.iter().for_each(|line| out.push_str(line));
            } else {
                if section.before.is_empty() {
                    out.push_str(eol);
                }
                let mut lines = section.lines.clone();
                while lines.last().is_some_and(|line| line.is_empty()) {
                    lines.pop();
                }
                for line in &lines {
                    out.push_str(line);
                    out.push_str(eol);
                }
                if section.after.is_empty() && followed {
                    out.push_str(eol);
                }
            }
            section.after.iter().for_each(|line| out.push_str(line));
        }
        out
    }
}

fn retitled(head: &str, title: &str) -> String {
    let mut done = false;
    head.split_inclusive('\n').enumerate().map(|(at, line)| {
        let content = line.trim_end_matches(['\r', '\n']);
        let end = &line[content.len()..];
        if done || at == 0 || !content.starts_with("title") {
            return line.to_owned();
        }
        done = true;
        match content.split_once('=') {
            Some((key, _)) if key.trim() == "title" => format!("title = \"{}\"{end}", title.replace('\\', "\\\\").replace('"', "\\\"")),
            _ => format!("title: {title}{end}"),
        }
    }).collect()
}
