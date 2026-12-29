// implements: task-specs-screen
//! The commands of the nodes of a Probata map: add, rename, take out and replace. Each changes the
//! text of the spec files it is given, only in the lines it is about, and says what to open next.
//! Nothing here reads a worktree.
use alondra_core::text::Lang;
use alondra_domain_model::specs::handle;
use alondra_view_model::spec_editor::SpecOpen;
use probata::model::{Model, Rule};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use toml::de::{DeTable, DeValue};
use toml::Spanned;

/// The files of a project's specs, by path, as the edit leaves them.
pub(crate) type Texts = BTreeMap<String, String>;

/// What a command writes: the new text of a file, or `None` to take it out.
pub(crate) type Changes = BTreeMap<String, Option<String>>;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    Taken,
    NoName,
    Gone,
}

impl Refused {
    pub(crate) fn message(&self, lang: Lang) -> &'static str {
        let es = lang == Lang::Es;
        match self {
            Self::Taken if es => "Ya hay otro aquí con ese nombre",
            Self::Taken => "Another one here already has that name",
            Self::NoName if es => "Un nombre necesita al menos una letra o un número",
            Self::NoName => "A name needs at least one letter or digit",
            Self::Gone if es => "Eso ya no está en tu edición: mira su vista previa",
            Self::Gone => "That is no longer in your edit: look at its preview",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Done {
    pub changes: Changes,
    pub open: SpecOpen,
}

enum Node<'a> {
    Components,
    Component(&'a str),
    Rule { component: &'a str, rule: &'a Rule },
    Decision { component: &'a str, id: &'a str, file: &'a str, title: &'a str },
}

struct Project<'a> {
    specs: &'a str,
    texts: &'a Texts,
    model: Model,
}

/// The handle a command is on: the one its action names, or that of the selected `element` for a
/// command a large map holds once.
pub(crate) fn target_of(target: &str, element: &str) -> String {
    if target == alondra_view_model::SHORTENED_TARGET { handle(element) } else { target.to_owned() }
}

/// `op` is `add`, `rename`, `out` or `replace`; `target` the handle of the node it is on.
pub(crate) fn run(specs_dir: &str, texts: &Texts, op: &str, target: &str, option: &str, title: &str) -> Result<Done, Refused> {
    let sources: Vec<(String, String)> = texts.iter().map(|(path, text)| (path.clone(), text.clone())).collect();
    let project = Project { specs: specs_dir.trim_end_matches('/'), texts, model: probata::analyze(&sources).0 };
    let node = project.node(target).ok_or(Refused::Gone)?;
    match (op, node) {
        ("add", node) => project.add(node, option, title.trim()),
        ("rename", node) => project.rename(node, title.trim()),
        ("out", node) => project.take_out(node),
        ("replace", Node::Decision { component, id, file, .. }) => project.decision(component, title.trim(), file, Some(id)),
        _ => Err(Refused::Gone),
    }
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn named(title: &str) -> Result<String, Refused> {
    let slug = probata::rules::slug(title);
    if slug.is_empty() || title.contains(['\n', '\r']) {
        return Err(Refused::NoName);
    }
    Ok(slug)
}

/// `text` with its line `line`, counted from 1, replaced by what `change` makes of it, its ending
/// kept.
fn with_line(text: &str, line: u32, change: impl Fn(&str) -> String) -> String {
    text.split_inclusive('\n').enumerate().map(|(at, whole)| {
        if at + 1 != line as usize {
            return whole.to_owned();
        }
        let content = whole.trim_end_matches(['\n', '\r']);
        format!("{}{}", change(content), &whole[content.len()..])
    }).collect()
}

fn retitled(text: &str, line: u32, title: &str) -> String {
    with_line(text, line, |old| old.find(':').map_or_else(|| old.to_owned(), |colon| format!("{} {title}", &old[..=colon])))
}

/// The line, counted from 1, of the title of the feature `text` is, in any language of Gherkin.
fn feature_line(text: &str) -> u32 {
    let above = text.lines().map(str::trim).take_while(|line| line.is_empty() || line.starts_with('@') || line.starts_with('#'));
    above.count() as u32 + 1
}

/// Whether the title at `line` has one of the tags `names` above it.
fn tagged(text: &str, line: u32, names: &[&str]) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    lines[..(line as usize).saturating_sub(1).min(lines.len())].iter().rev().map(|line| line.trim())
        .take_while(|line| line.is_empty() || line.starts_with('@') || line.starts_with('#'))
        .filter(|line| line.starts_with('@'))
        .any(|line| line.split_whitespace().any(|tag| names.iter().any(|name| tag.starts_with(name))))
}

fn starts_block(line: &str, keywords: &[&str]) -> bool {
    keywords.iter().any(|keyword| line.trim_start().starts_with(keyword))
}

/// The first line of what is above the title at `at`, both counted from 0: its tags and comments.
fn block_start(lines: &[&str], at: usize) -> usize {
    let above = lines[..at].iter().rev().take_while(|line| line.trim_start().starts_with(['@', '#'])).count();
    at - above
}

/// The lines of `rule`, one of `rules`, in `text`, counted from 0: its tags and comments, itself and
/// the rules inside it.
fn block_of(text: &str, rule: &Rule, rules: &[Rule]) -> Range<usize> {
    let lines: Vec<&str> = text.lines().collect();
    let at = (rule.loc.line as usize).saturating_sub(1).min(lines.len().saturating_sub(1));
    let inside = format!("{}/", rule.id);
    let keywords: &[&str] = if rule.has_children { &["Rule:"] } else { &["Scenario:", "Scenario Outline:", "Rule:"] };
    let written = (at + 1..lines.len()).find(|next| starts_block(lines[*next], keywords));
    let read = rules.iter().filter(|other| other.loc.file == rule.loc.file && !other.id.starts_with(&inside))
        .map(|other| (other.loc.line as usize).saturating_sub(1)).filter(|next| (at + 1..lines.len()).contains(next)).min();
    let end = written.into_iter().chain(read).min().map_or(lines.len(), |next| block_start(&lines, next));
    block_start(&lines, at)..end
}

/// `text` without its lines `block`.
fn without_block(text: &str, block: Range<usize>) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut kept: Vec<&str> = lines[..block.start].to_vec();
    if block.end == lines.len() {
        while kept.last().is_some_and(|line| line.trim().is_empty()) {
            kept.pop();
        }
    }
    kept.extend(&lines[block.end..]);
    kept.concat()
}

/// Every `[[reference]]` `rewrite` renames.
fn rewrite_references(text: &str, rewrite: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find("[[") {
        out.push_str(&rest[..open + 2]);
        rest = &rest[open + 2..];
        let Some(close) = rest.find("]]") else { break };
        let name = rest[..close].trim();
        out.push_str(&rewrite(name).map_or_else(|| rest[..close].to_owned(), |new| rest[..close].replacen(name, &new, 1)));
        rest = &rest[close..];
    }
    out.push_str(rest);
    out
}

/// `name` or `name/…` with `name` replaced by `to`.
fn renamed(name: &str, from: &str, to: &str) -> Option<String> {
    match name.strip_prefix(from) {
        Some("") => Some(to.to_owned()),
        Some(rest) if rest.starts_with('/') || rest.starts_with('.') => Some(format!("{to}{rest}")),
        _ => None,
    }
}

/// Every word of `line` that `rewrite` renames; a word ends at a space, a comma or a quote.
fn rewrite_words(line: &str, rewrite: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(line.len());
    let mut word = String::new();
    for c in line.chars().map(Some).chain([None]) {
        match c {
            Some(c) if !c.is_whitespace() && !matches!(c, ',' | '"' | '\'' | '[' | ']') => word.push(c),
            _ => {
                out.push_str(&rewrite(&word).unwrap_or_else(|| word.clone()));
                word.clear();
                out.extend(c);
            }
        }
    }
    out
}

/// A settings file with the component `from` named `to` where Probata reads a component: `depends`,
/// and the `consumers` and `writers` of a boundary. A path that looks like it stays.
fn rename_in_settings(text: &str, from: &str, to: &str) -> String {
    let (table, _) = DeTable::parse_recoverable(text);
    let table = table.get_ref();
    let boundaries = table.get("boundary").and_then(|value| value.get_ref().as_table()).into_iter()
        .flat_map(|entries| entries.values()).filter_map(|entry| entry.get_ref().as_table());
    let lists = table.get("depends").into_iter()
        .chain(boundaries.flat_map(|entry| ["consumers", "writers"].into_iter().filter_map(move |key| entry.get(key))));
    let items = lists.filter_map(|list| list.get_ref().as_array()).flat_map(|items| items.iter());
    rewrite_strings(text, items, &|name| (name == from).then(|| to.to_owned()))
}

/// `text`, a TOML, with each of its strings `items` that `rewrite` renames, its quotes kept.
fn rewrite_strings<'t>(text: &str, items: impl Iterator<Item = &'t Spanned<DeValue<'t>>>, rewrite: &dyn Fn(&str) -> Option<String>) -> String {
    let mut found: Vec<_> = items.filter_map(|item| {
        let name = item.get_ref().as_str()?;
        Some((item.span(), text[item.span()].replacen(name, &rewrite(name)?, 1)))
    }).collect();
    found.sort_by_key(|(span, _)| span.start);
    let mut out = text.to_owned();
    for (span, new) in found.into_iter().rev() {
        out.replace_range(span, &new);
    }
    out
}

/// A decision's file with the names `rewrite` renames in the value of `key` of its front matter: a
/// text, or in TOML also a list.
fn rewrite_front_matter(text: &str, key: &str, rewrite: &dyn Fn(&str) -> Option<String>) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let Some(closing) = front_matter_end(text) else { return text.to_owned() };
    let (open, header, rest) = (lines[0], lines[1..closing].concat(), lines[closing..].concat());
    let header = if open.starts_with("+++") {
        let (table, _) = DeTable::parse_recoverable(&header);
        let value = table.get_ref().get(key);
        let items = value.and_then(|value| value.get_ref().as_array()).into_iter().flat_map(|items| items.iter());
        rewrite_strings(&header, value.into_iter().chain(items), rewrite)
    } else {
        header.split_inclusive('\n').map(|line| match line.split_once(':') {
            Some((name, value)) if name.trim() == key => format!("{name}:{}", rewrite_words(value, rewrite)),
            _ => line.to_owned(),
        }).collect()
    };
    format!("{open}{header}{rest}")
}

/// The key of a `Key: value` line of a feature's description, as Probata reads it: in any case and
/// with any spaces.
fn description_key(line: &str) -> Option<String> {
    let (key, _) = line.split_once(':')?;
    Some(key.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase())
}

/// The line, counted from 0, that closes the front matter of a decision's file.
fn front_matter_end(text: &str) -> Option<usize> {
    let mut lines = text.lines().map(str::trim_end);
    let fence = lines.next().filter(|line| matches!(*line, "---" | "+++"))?;
    lines.position(|line| line == fence).map(|at| at + 1)
}

/// The citations of decisions in the spec file `path`, rewritten: the `@decision:` tags, `Rests on:`
/// and `Applies to:` lines of a feature, the `supersedes` of a decision and every `[[reference]]`.
fn rewrite_citations(path: &str, text: &str, rewrite: &dyn Fn(&str) -> Option<String>) -> String {
    let cited = if path.ends_with(".feature") {
        text.split_inclusive('\n').map(|line| {
            if line.trim_start().starts_with('@') {
                rewrite_words(line, &|word| word.strip_prefix("@decision:").and_then(rewrite).map(|new| format!("@decision:{new}")))
            } else if matches!(description_key(line).as_deref(), Some("rests on" | "applies to")) {
                rewrite_words(line, rewrite)
            } else {
                line.to_owned()
            }
        }).collect()
    } else {
        rewrite_front_matter(text, "supersedes", rewrite)
    };
    rewrite_references(&cited, rewrite)
}

fn front_matter_title(text: &str, title: &str) -> String {
    let at = text.lines().skip(1).position(|line| line.starts_with("title"));
    let Some(at) = at else { return text.to_owned() };
    with_line(text, at as u32 + 2, |old| match old.split_once('=') {
        Some((key, _)) if key.trim() == "title" => format!("title = {}", toml_text(title)),
        _ => format!("title: {title}"),
    })
}

fn toml_text(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

impl<'a> Project<'a> {
    fn node<'b>(&'b self, target: &str) -> Option<Node<'b>> {
        if handle("components") == target {
            return Some(Node::Components);
        }
        for (id, component) in &self.model.components {
            if handle(&format!("component:{id}")) == target {
                return Some(Node::Component(id));
            }
            for rule in &component.rules {
                let kind = if rule.parent.is_none() { "spec" } else { "scenario" };
                if handle(&format!("{kind}:{id}/{}", rule.id)) == target {
                    return Some(Node::Rule { component: id, rule });
                }
            }
            if let Some(decision) = component.decisions.iter().find(|decision| handle(&format!("decision:{id}/{}", decision.id)) == target) {
                return Some(Node::Decision { component: id, id: &decision.id, file: &decision.loc.file, title: &decision.title });
            }
        }
        None
    }

    fn text(&self, path: &str) -> &str {
        self.texts.get(path).map(String::as_str).unwrap_or_default()
    }

    /// Whether `rule` is the whole feature of its file, not a scenario or a `Rule` of a feature that
    /// is a component.
    fn is_file(&self, rule: &Rule) -> bool {
        rule.loc.line == feature_line(self.text(&rule.loc.file))
    }

    /// The files of the component `id`: what declares it and its decisions.
    fn files_of(&self, id: &str) -> BTreeSet<String> {
        let Some(component) = self.model.components.get(id) else { return BTreeSet::new() };
        component.files.iter().cloned().chain(component.decisions.iter().map(|decision| decision.loc.file.clone())).collect()
    }

    fn folder_of(&self, id: &str) -> Option<String> {
        let files = self.files_of(id);
        files.iter().find(|file| file.ends_with(".feature")).map(|file| parent(file).to_owned())
    }

    fn create(&self, path: String, text: String, line: u32) -> Result<Done, Refused> {
        if self.texts.contains_key(&path) {
            return Err(Refused::Taken);
        }
        Ok(Done { changes: [(path.clone(), Some(text))].into(), open: SpecOpen::Editor { path, line } })
    }

    fn add(&self, node: Node<'_>, option: &str, title: &str) -> Result<Done, Refused> {
        let slug = named(title)?;
        match (node, option) {
            (Node::Components, "component") => {
                if self.model.components.contains_key(&slug) {
                    return Err(Refused::Taken);
                }
                self.create(format!("{}/{slug}/{slug}.feature", self.specs), format!("@spec:{slug}.{slug}\nFeature: {title}\n  \n"), 3)
            }
            (Node::Component(id), "spec") => {
                let folder = self.folder_of(id).ok_or(Refused::Gone)?;
                if self.model.components[id].rules.iter().any(|rule| rule.id == slug) {
                    return Err(Refused::Taken);
                }
                self.create(format!("{folder}/{slug}.feature"), format!("@spec:{id}.{slug}\nFeature: {title}\n  \n"), 3)
            }
            (Node::Component(id), "decision") => {
                let folder = self.folder_of(id).ok_or(Refused::Gone)?;
                self.decision(id, title, &format!("{folder}/adr/any.md"), None)
            }
            (Node::Rule { component, rule }, "scenario") => {
                let rules = &self.model.components[component].rules;
                let id = if self.is_file(rule) || rule.has_children { format!("{}/{slug}", rule.id) } else { slug };
                if rules.iter().any(|other| other.id == id) {
                    return Err(Refused::Taken);
                }
                let path = rule.loc.file.clone();
                let mut text = self.text(&path).to_owned();
                let end = block_of(&text, rule, rules).end;
                if !self.is_file(rule) && end < text.lines().count() {
                    let (above, below): (Vec<_>, Vec<_>) = text.split_inclusive('\n').enumerate().partition(|(at, _)| *at < end);
                    let join = |lines: Vec<(usize, &str)>| lines.into_iter().map(|(_, line)| line).collect::<String>();
                    let text = format!("{}  Scenario: {title}\n    When\n    Then\n\n{}", join(above), join(below));
                    return Ok(Done { changes: [(path.clone(), Some(text))].into(), open: SpecOpen::Editor { path, line: end as u32 + 2 } });
                }
                if !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push_str(&format!("\n  Scenario: {title}\n    When\n    Then\n"));
                let line = text.lines().count() as u32 - 1;
                Ok(Done { changes: [(path.clone(), Some(text))].into(), open: SpecOpen::Editor { path, line } })
            }
            _ => Err(Refused::Gone),
        }
    }

    /// A new decision of `component` beside `beside`, which supersedes `old` when it replaces one.
    fn decision(&self, component: &str, title: &str, beside: &str, old: Option<&str>) -> Result<Done, Refused> {
        let slug = named(title)?;
        let toml = self.texts.iter().any(|(path, text)| path.ends_with(".md") && text.starts_with("+++"));
        let mut text = if toml {
            format!("+++\ntitle = {}\ncomponent = {}\n", toml_text(title), toml_text(component))
        } else {
            format!("---\ntitle: {title}\ncomponent: {component}\n")
        };
        if let Some(old) = old {
            text.push_str(&if toml { format!("supersedes = {}\n", toml_text(old)) } else { format!("supersedes: {old}\n") });
        }
        text.push_str(if toml { "+++\n\n" } else { "---\n\n" });
        let line = text.lines().count() as u32;
        self.create(format!("{}/{slug}.md", parent(beside)), text, line)
    }

    fn rename(&self, node: Node<'_>, title: &str) -> Result<Done, Refused> {
        let slug = named(title)?;
        match node {
            Node::Rule { component, rule } => self.rename_rule(component, rule, title, &slug),
            Node::Decision { component, id, file, .. } => self.rename_decision(component, id, file, title, &slug),
            Node::Component(id) => self.rename_component(id, title, &slug),
            Node::Components => Err(Refused::Gone),
        }
    }

    fn rename_rule(&self, component: &str, rule: &Rule, title: &str, slug: &str) -> Result<Done, Refused> {
        let rules = &self.model.components[component].rules;
        if rules.iter().any(|other| other.id != rule.id && other.parent == rule.parent && (other.title == title || probata::rules::slug(&other.title) == slug)) {
            return Err(Refused::Taken);
        }
        let path = rule.loc.file.clone();
        let kind = if rule.parent.is_none() { "spec" } else { "scenario" };
        let mut changes = Changes::new();
        let text = retitled(self.text(&path), rule.loc.line, title);
        let id = if tagged(self.text(&path), rule.loc.line, &["@id:", "@spec:"]) {
            rule.id.clone()
        } else {
            rule.id.rsplit_once('/').map_or_else(|| slug.to_owned(), |(above, _)| format!("{above}/{slug}"))
        };
        changes.insert(path.clone(), Some(text));
        if id != rule.id {
            let (from, to) = (format!("{component}/{}", rule.id), format!("{component}/{id}"));
            for file in self.texts.keys() {
                let current = changes.get(file).cloned().flatten().unwrap_or_else(|| self.text(file).to_owned());
                let here = self.model.components[component].files.contains(file);
                let new = rewrite_references(&current, |name| {
                    renamed(name, &from, &to).or_else(|| here.then(|| renamed(name, &rule.id, &id)).flatten())
                });
                if new != self.text(file) {
                    changes.insert(file.clone(), Some(new));
                }
            }
        }
        Ok(Done { changes, open: SpecOpen::Preview { node: format!("{kind}:{component}/{id}") } })
    }

    fn rename_decision(&self, component: &str, id: &str, file: &str, title: &str, slug: &str) -> Result<Done, Refused> {
        let to = format!("{}/{slug}.md", parent(file));
        if to != file && self.texts.contains_key(&to) {
            return Err(Refused::Taken);
        }
        let mut changes = Changes::new();
        let (from_full, to_full) = (format!("{component}/{id}"), format!("{component}/{slug}"));
        let own = self.files_of(component);
        for path in self.texts.keys() {
            let old = self.text(path);
            let here = own.contains(path);
            let mut new = if slug == id {
                old.to_owned()
            } else {
                rewrite_citations(path, old, &|name| renamed(name, &from_full, &to_full).or_else(|| (here && name == id).then(|| slug.to_owned())))
            };
            if path == file {
                new = front_matter_title(&new, title);
                if to != file {
                    changes.insert(path.clone(), None);
                }
                changes.insert(to.clone(), Some(new));
            } else if new != old {
                changes.insert(path.clone(), Some(new));
            }
        }
        Ok(Done { changes, open: SpecOpen::Preview { node: format!("decision:{to_full}") } })
    }

    /// The component is named by the `@spec:` tag of its features, or by the title of one without it.
    fn rename_component(&self, from: &str, title: &str, to: &str) -> Result<Done, Refused> {
        if from != to && self.model.components.contains_key(to) {
            return Err(Refused::Taken);
        }
        let moved = self.files_of(from);
        let folder = format!("{}/{from}", self.specs);
        let new_path = |path: &str| -> String {
            match path.strip_prefix(&folder) {
                Some(rest) if moved.contains(path) && (rest.starts_with('/') || rest.starts_with('.')) => format!("{}/{to}{rest}", self.specs),
                _ => path.to_owned(),
            }
        };
        let rewrite = |name: &str| renamed(name, from, to);
        let mut changes = Changes::new();
        for (path, old) in self.texts {
            let named = if path.ends_with(".toml") {
                rename_in_settings(old, from, to)
            } else if moved.contains(path) && path.ends_with(".md") {
                rewrite_front_matter(old, "component", &rewrite)
            } else {
                old.clone()
            };
            let feature = path.ends_with(".feature");
            let titled = feature_line(&named);
            let named = if feature && moved.contains(path) && !tagged(&named, titled, &["@spec:"]) { retitled(&named, titled, title) } else { named };
            let lines: String = named.split_inclusive('\n').map(|line| {
                if feature && line.trim_start().starts_with('@') {
                    rewrite_words(line, &|word| word.strip_prefix("@spec:").and_then(rewrite).map(|new| format!("@spec:{new}")))
                } else if feature && description_key(line).as_deref() == Some("crosses") {
                    // A crossing of two parts names a boundary of its own component.
                    rewrite_words(line, &|name| name.split_once('/').filter(|(_, crossing)| crossing.contains('/')).and_then(|_| rewrite(name)))
                } else {
                    line.to_owned()
                }
            }).collect();
            let new = rewrite_citations(path, &lines, &|name| name.strip_prefix(&format!("{from}/")).map(|rest| format!("{to}/{rest}")));
            let at = new_path(path);
            if at != *path {
                changes.insert(path.clone(), None);
                changes.insert(at, Some(new));
            } else if new != *old {
                changes.insert(path.clone(), Some(new));
            }
        }
        Ok(Done { changes, open: SpecOpen::Preview { node: format!("component:{to}") } })
    }

    fn take_out(&self, node: Node<'_>) -> Result<Done, Refused> {
        let gone = |paths: BTreeSet<String>| paths.into_iter().map(|path| (path, None)).collect::<Changes>();
        let (changes, node) = match node {
            Node::Component(id) => (gone(self.files_of(id)), format!("component:{id}")),
            Node::Decision { component, id, file, .. } => (gone([file.to_owned()].into()), format!("decision:{component}/{id}")),
            Node::Rule { component, rule } if self.is_file(rule) => {
                let file = rule.loc.file.clone();
                let beside = format!("{}.toml", file.trim_end_matches(".feature"));
                let paths = [file, beside].into_iter().filter(|path| self.texts.contains_key(path)).collect();
                (gone(paths), format!("spec:{component}/{}", rule.id))
            }
            Node::Rule { component, rule } => {
                let path = rule.loc.file.clone();
                let text = self.text(&path);
                let text = without_block(text, block_of(text, rule, &self.model.components[component].rules));
                let kind = if rule.parent.is_none() { "spec" } else { "scenario" };
                ([(path, Some(text))].into(), format!("{kind}:{component}/{}", rule.id))
            }
            Node::Components => return Err(Refused::Gone),
        };
        Ok(Done { changes, open: SpecOpen::Preview { node } })
    }
}
