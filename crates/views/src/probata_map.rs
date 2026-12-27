// implements: task-specs-screen
//! The map of the specs of a project Probata reads, drawn from the reading Alondra kept with the
//! task. The tree, the marks, the counts and the states are Probata's: this puts them in the
//! reader's language and never works out what changed. Probata marks a component or a spec only for
//! what changes in itself, so the marks under each one are added up here.
use super::{
    spec_diff,
    spec_map::{self, dependency_edges, flowchart, Dependency},
    spec_requests::Requests,
    spec_sheet::picture,
    text::{t, tf},
    Action, Icon, Lang, MapBefore, MapBlock, MapFact, MapKind, MapLane, MapLine, MapMark, MapNode, MapStep,
    SheetChange, SheetLaneKind, SheetLine, SheetPart, SheetPartKind, SpecMap, Tone,
};
use alondra_view_model::MAP_BYTES;
use alondra_domain_model::{ProbataFile, ProbataMap, SpecContent};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};

pub(super) struct Origin<'a> {
    pub map: &'a ProbataMap,
    /// Where the specs stand: «Plan waiting for approval».
    pub stage: String,
    /// What stops the plan from being approved, first in the summary.
    pub warning: Option<String>,
    /// What the summary allows besides asking for a change.
    pub summary_actions: Vec<Action>,
    /// The changes the user asks of the agent on the map, while its card waits.
    pub requests: Option<Requests<'a>>,
}

/// The map, with what stays the same shortened when the whole of it is too large for a screen.
pub(super) fn build(origin: Origin<'_>, lang: Lang) -> SpecMap {
    let whole = draw(&origin, false, lang);
    if bytes(&whole) <= MAP_BYTES { whole } else { draw(&origin, true, lang) }
}

pub(super) fn bytes(map: &SpecMap) -> usize {
    serde_json::to_vec(map).map_or(usize::MAX, |bytes| bytes.len())
}

fn draw(origin: &Origin<'_>, short: bool, lang: Lang) -> SpecMap {
    let Origin { map, stage, warning, summary_actions, requests } = origin;
    let (map, stage, warning, summary_actions) = (*map, stage.clone(), warning.clone(), summary_actions.clone());
    let builder = Builder::new(map, lang, short);
    let components = builder.components();
    let mut nodes = vec![builder.summary(&components, warning, summary_actions)];
    if !components.is_empty() {
        nodes.push(open(node("components", None, MapKind::Group, t!(lang, "Components", "Componentes"))));
        for component in &components {
            builder.component(component, &mut nodes);
        }
    }
    let decisions: Vec<&Value> = map.decisions().collect();
    if !decisions.is_empty() {
        let mut group = open(node("decisions", None, MapKind::Group, t!(lang, "Decisions", "Decisiones")));
        if decisions.iter().any(|decision| builder.stays(decision)) {
            group.blocks.push(MapBlock::Notice { text: t!(lang, "The text of the decisions that are unchanged or only moved is the same and is not shown", "El texto de las decisiones que no cambian o solo se mueven es el mismo y no se muestra").into(), tone: Tone::Info, link: None });
        }
        nodes.push(group);
        nodes.extend(decisions.iter().map(|decision| builder.decision(decision)));
    }
    if !map.files.is_empty() {
        nodes.push(node("files", None, MapKind::Group, t!(lang, "Files", "Archivos")));
        nodes.extend(map.files.iter().map(|file| builder.file(file)));
    }
    let listed = components.iter().cloned().collect();
    nodes.extend(spec_map::rest_nodes(&map.rest, &listed, lang).into_iter().filter(|node| !short || node.kind != MapKind::Spec));
    let mut summary = builder.counts();
    let mut actions = vec![];
    if let Some(requests) = &requests {
        let same = builder.nodes_without_their_own_action();
        requests.decorate(&mut summary, &mut nodes, &mut actions, &same, lang);
    }
    let stage = match &map.commit {
        Some(commit) => format!("{stage} · commit {}", commit.get(..7).unwrap_or(commit)),
        None => stage,
    };
    let selected = spec_map::open_on_change(&mut nodes, |node| map.commit.is_some() && node.state.as_ref().is_some_and(|state| state.icon != Icon::Check));
    SpecMap { stage, summary, nodes, selected, actions }
}

fn node(id: impl Into<String>, parent: Option<&str>, kind: MapKind, title: impl Into<String>) -> MapNode {
    MapNode { id: id.into(), parent: parent.map(str::to_owned), kind, title: title.into(), mark: None, note: None, state: None, open: false, blocks: vec![], actions: vec![], diff: None }
}

fn open(node: MapNode) -> MapNode {
    MapNode { open: true, ..node }
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// The texts of a property written as one text or as a list of them.
fn texts(value: &Value) -> Vec<&str> {
    match value {
        Value::String(one) => vec![one],
        Value::Array(many) => many.iter().filter_map(Value::as_str).collect(),
        _ => vec![],
    }
}

/// The cells of a text written as a table, one row per line.
fn table(text: &str) -> Option<Vec<Vec<String>>> {
    let rows: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    if rows.is_empty() || !rows.iter().all(|row| row.len() >= 2 && row.starts_with('|') && row.ends_with('|')) {
        return None;
    }
    Some(rows.iter().map(|row| row[1..row.len() - 1].split('|').map(|cell| cell.trim().to_owned()).collect()).collect())
}

fn step(text: &str, table: Vec<Vec<String>>) -> MapStep {
    MapStep { text: text.to_owned(), mark: None, table }
}

/// The steps of a list as a view gives them, each with its table.
fn steps(value: &Value) -> Vec<MapStep> {
    value.as_array().into_iter().flatten().map(|found| {
        let rows = serde_json::from_value(found["table"].clone()).unwrap_or_default();
        step(text(&found["text"]), rows)
    }).collect()
}

/// The steps of a property as it was written, where a table is a text after its step.
fn written_steps(value: &Value) -> Vec<MapStep> {
    let mut out: Vec<MapStep> = vec![];
    for found in texts(value) {
        match (table(found), out.last_mut()) {
            (Some(rows), Some(last)) if last.table.is_empty() => last.table = rows,
            (Some(_), _) => {}
            (None, _) => out.push(step(found, vec![])),
        }
    }
    out
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// The changes of specs and scenarios in the order they are counted: English and, for one and for
/// several, Spanish.
const RULE_CHANGES: [(&str, &str, [&str; 2]); 5] = [
    ("new", "new", ["nuevo", "nuevos"]),
    ("changed", "changed", ["cambiado", "cambiados"]),
    ("moved", "moved", ["movido", "movidos"]),
    ("renamed", "renamed", ["renombrado", "renombrados"]),
    ("removed", "removed", ["eliminado", "eliminados"]),
];

struct Builder<'a> {
    map: &'a ProbataMap,
    lang: Lang,
    short: bool,
    /// The rules of the map and, by their reference, what is right under each one and what was read
    /// of it: a large map holds more than a thousand, too many to look through once per rule.
    rules: Vec<&'a Value>,
    children: HashMap<&'a str, Vec<&'a Value>>,
    reads: HashMap<&'a str, &'a Value>,
    named: HashMap<&'a str, &'a Value>,
}

/// The dependencies of a component Probata gives as changing them, none otherwise.
// implements: diagram-marks
fn changed_dependencies(component: &Value) -> Vec<Dependency> {
    let owned = |value: &Value| texts(value).into_iter().map(str::to_owned).collect::<Vec<_>>();
    let now = owned(&component["depends"]);
    let (before, now) = match component["change"].as_str() {
        Some("removed") => (now, vec![]),
        Some("new") => (vec![], now),
        _ if component["was"]["depends"].is_array() => (owned(&component["was"]["depends"]), now),
        _ => return vec![],
    };
    let same = before.iter().all(|to| now.contains(to)) && now.iter().all(|to| before.contains(to));
    if same {
        return vec![];
    }
    dependency_edges(component["id"].as_str().unwrap_or_default(), Some(&before), &now)
}

impl<'a> Builder<'a> {
    fn new(map: &'a ProbataMap, lang: Lang, short: bool) -> Self {
        let rules: Vec<&Value> = map.rules().collect();
        let mut children: HashMap<&str, Vec<&Value>> = HashMap::new();
        for &rule in &rules {
            if let Some(parent) = rule["parent"].as_str() {
                children.entry(parent).or_default().push(rule);
            }
        }
        let mut reads = HashMap::new();
        for read in map.graph.iter().filter(|read| read["change"] != "removed") {
            reads.entry(text(&read["ref"])).or_insert(read);
        }
        let named = rules.iter().filter(|rule| rule["change"] != "removed").map(|&rule| (text(&rule["ref"]), rule)).collect();
        Self { map, lang, short, rules, children, reads, named }
    }

    fn children_of(&self, reference: &str) -> &[&'a Value] {
        self.children.get(reference).map_or(&[], Vec::as_slice)
    }

    fn change(&self, value: &Value, feminine: bool) -> MapMark {
        let lang = self.lang;
        let word = |one: &str, other: &str| if feminine { other.to_owned() } else { one.to_owned() };
        let (change, english, spanish) = match text(value) {
            "new" => (SheetChange::New, "new", word("nuevo", "nueva")),
            "changed" => (SheetChange::Changed, "changed", word("cambiado", "cambiada")),
            "moved" => (SheetChange::Changed, "moved", word("movido", "movida")),
            "renamed" => (SheetChange::Changed, "renamed", word("renombrado", "renombrada")),
            "removed" => (SheetChange::Removed, "removed", word("eliminado", "eliminada")),
            _ => (SheetChange::Unchanged, "unchanged", "sin cambios".to_owned()),
        };
        MapMark::of(change, match lang {
            Lang::Es => spanish,
            _ => english.to_owned(),
        })
    }

    /// The components Probata lists, and those only a removed item names.
    fn components(&self) -> Vec<String> {
        let mut found: Vec<String> = self.map.views["components"].as_array().into_iter().flatten().map(|component| text(&component["id"]).to_owned()).collect();
        for view in self.rules.iter().copied().chain(self.map.decisions()) {
            let component = text(&view["component"]).to_owned();
            if !found.contains(&component) {
                found.push(component);
            }
        }
        found
    }

    /// One text per change that `number` counts at least once: «3 new», «1 removed».
    fn tally(&self, changes: &[(&str, &str, [&str; 2])], number: impl Fn(&str) -> u64) -> Vec<String> {
        changes.iter().filter_map(|(change, english, spanish)| {
            let n = Some(number(change)).filter(|n| *n > 0)?;
            Some(match self.lang {
                Lang::Es => format!("{n} {}", spanish[usize::from(n != 1)]),
                _ => format!("{n} {english}"),
            })
        }).collect()
    }

    /// `own`, the mark Probata gave a node, and the marks it gave to what is under it.
    fn with_under(&self, own: MapMark, under: &[&Value]) -> MapMark {
        let lang = self.lang;
        let inside = self.tally(&RULE_CHANGES, |change| under.iter().filter(|rule| rule["change"] == change).count() as u64).join(", ");
        if inside.is_empty() {
            own
        } else if own.change == SheetChange::Unchanged {
            MapMark::of(SheetChange::Changed, inside)
        } else {
            MapMark::of(own.change, format!("{}; {}: {inside}", own.word, t!(lang, "inside", "dentro")))
        }
    }

    fn descendants(&self, reference: &str) -> Vec<&'a Value> {
        self.children_of(reference).iter()
            .flat_map(|child| std::iter::once(*child).chain(self.descendants(text(&child["ref"])))).collect()
    }

    /// A spec or scenario that is new or removed as a whole says only that.
    fn rule_mark(&self, rule: &Value) -> MapMark {
        let own = self.change(&rule["change"], rule["parent"].is_null());
        if matches!(own.change, SheetChange::New | SheetChange::Removed) {
            return own;
        }
        self.with_under(own, &self.descendants(text(&rule["ref"])))
    }

    fn component_mark(&self, id: &str) -> MapMark {
        let under: Vec<&Value> = self.rules.iter().copied().filter(|rule| rule["component"] == id).collect();
        self.with_under(self.change(&self.component_view(id)["change"], false), &under)
    }

    /// Probata's own count of what changed, no kind whose number is 0.
    fn counts(&self) -> String {
        let lang = self.lang;
        let counted = |kind: &str, changes: &[(&str, &str, [&str; 2])]| {
            self.tally(changes, |change| self.map.views["against"]["counts"][kind][change].as_u64().unwrap_or_default())
        };
        let rules = counted("rules", &RULE_CHANGES);
        let decisions = counted("decisions", &[
            ("new", "new", ["nueva", "nuevas"]),
            ("changed", "changed", ["cambiada", "cambiadas"]),
            ("moved", "moved", ["movida", "movidas"]),
            ("removed", "removed", ["eliminada", "eliminadas"]),
        ]);
        let mut parts = vec![];
        if !rules.is_empty() {
            parts.push(format!("{}: {}", t!(lang, "Specs and scenarios", "Specs y escenarios"), rules.join(", ")));
        }
        if !decisions.is_empty() {
            parts.push(format!("{}: {}", t!(lang, "Decisions", "Decisiones"), decisions.join(", ")));
        }
        if parts.is_empty() {
            return t!(lang, "No spec or decision changes", "No cambia ninguna spec ni decisión").into();
        }
        parts.join(" · ")
    }

    fn summary(&self, components: &[String], warning: Option<String>, actions: Vec<Action>) -> MapNode {
        let lang = self.lang;
        let mut summary = node("summary", None, MapKind::Summary, t!(lang, "Summary", "Resumen"));
        summary.blocks.extend(warning.map(|text| MapBlock::Notice { text, tone: Tone::Warning, link: None }));
        if !components.is_empty() {
            let lines = components.iter().map(|id| MapLine { text: id.clone(), detail: None, mark: Some(self.component_mark(id)), state: None, node: Some(format!("component:{id}")) }).collect();
            summary.blocks.push(MapBlock::Lines { label: Some(t!(lang, "Components", "Componentes").into()), lines });
        }
        let edges: Vec<Dependency> = self.map.views["components"].as_array().into_iter().flatten().flat_map(changed_dependencies).collect();
        summary.blocks.extend(self.dependencies(&edges));
        summary.actions = actions;
        summary
    }

    fn dependencies(&self, edges: &[Dependency]) -> Option<MapBlock> {
        let lang = self.lang;
        (!edges.is_empty()).then(|| MapBlock::Diagram { title: t!(lang, "Dependencies", "Dependencias").into(), code: flowchart(edges, &BTreeSet::new()), mark: None })
    }

    fn component_view(&self, id: &str) -> &Value {
        self.map.views["components"].as_array().into_iter().flatten().find(|component| component["id"] == id).unwrap_or(&Value::Null)
    }

    fn component(&self, id: &str, nodes: &mut Vec<MapNode>) {
        let lang = self.lang;
        let found = self.component_view(id);
        let key = format!("component:{id}");
        let mut component = open(node(key.clone(), Some("components"), MapKind::Component, id));
        component.mark = Some(self.component_mark(id));
        let depends = texts(&found["depends"]);
        if !depends.is_empty() {
            component.blocks.push(MapBlock::Facts { items: vec![MapFact { label: t!(lang, "Depends on", "Depende de").into(), value: depends.join(", "), mark: None, node: None }] });
        }
        component.blocks.extend(self.dependencies(&changed_dependencies(found)));
        let specs: Vec<&Value> = self.rules.iter().copied().filter(|rule| rule["component"] == id && rule["parent"].is_null()).collect();
        if !specs.is_empty() && !self.short {
            let lines = specs.iter().map(|spec| self.line(spec)).collect();
            component.blocks.push(MapBlock::Lines { label: Some("Specs".into()), lines });
        }
        nodes.push(component);
        for spec in specs {
            self.rule(spec, &key, nodes);
        }
    }

    fn node_of(rule: &Value) -> String {
        let kind = if rule["parent"].is_null() { "spec" } else { "scenario" };
        format!("{kind}:{}", text(&rule["ref"]))
    }

    fn line(&self, rule: &Value) -> MapLine {
        MapLine {
            text: text(&rule["title"]).to_owned(),
            detail: None,
            mark: Some(self.rule_mark(rule)),
            state: self.state(rule),
            node: Some(Self::node_of(rule)),
        }
    }

    /// What Probata's graph says of `rule` at the delivered commit; a removed one has no state.
    fn read_of(&self, rule: &Value) -> Option<&Value> {
        if rule["change"] == "removed" {
            return None;
        }
        self.reads.get(text(&rule["ref"])).copied()
    }

    fn state(&self, rule: &Value) -> Option<SheetLine> {
        let lang = self.lang;
        let (icon, tone, word) = match text(&self.read_of(rule)?["state"]) {
            "passed" => (Icon::Check, Tone::Success, t!(lang, "passed", "pasado")),
            "failed" => (Icon::Warning, Tone::Critical, t!(lang, "failed", "fallado")),
            "stale" => (Icon::History, Tone::Warning, t!(lang, "out of date", "caducado")),
            "not verified" => (Icon::Question, Tone::Warning, t!(lang, "not verified", "sin verificar")),
            "manual" => (Icon::Notice, Tone::Info, "manual"),
            _ => return None,
        };
        Some(SheetLine { icon, tone, text: word.into(), detail: None })
    }

    /// Whether a shortened map holds `item`, a rule or a decision that says nothing new.
    fn stays(&self, item: &Value) -> bool {
        self.short && (item["change"] == "unchanged" || item["change"] == "moved")
    }

    /// A scenario that says nothing new, which a shortened map gives without its steps.
    fn shortened(&self, rule: &Value) -> bool {
        self.stays(rule) && !rule["parent"].is_null()
    }

    /// The nodes of a shortened map that say nothing new, and the files, whose lines the specs already
    /// say: the map's own action asks for a change on them.
    fn nodes_without_their_own_action(&self) -> BTreeSet<String> {
        if !self.short {
            return BTreeSet::new();
        }
        let rules = self.rules.iter().filter(|rule| self.stays(rule)).map(|rule| Self::node_of(rule));
        let decisions = self.map.decisions().filter(|decision| self.stays(decision)).map(|decision| format!("decision:{}", text(&decision["ref"])));
        let rest = self.map.rest.iter().map(|component| format!("component:{}", component.id));
        let files = self.map.files.iter().map(|file| format!("file:{}", file.path));
        rules.chain(decisions).chain(rest).chain(files).collect()
    }

    /// Whether `rule` only moved because the spec or rule it is in did, whose node says where it was.
    fn moved_with_its_parent(&self, rule: &Value) -> bool {
        let parent = text(&rule["parent"]);
        let Some(was) = self.named.get(parent).and_then(|parent| parent["was"]["ref"].as_str()) else { return false };
        text(&rule["was"]["ref"]).strip_prefix(was).is_some_and(|name| text(&rule["ref"]).strip_prefix(parent) == Some(name))
    }

    fn rule(&self, rule: &Value, parent: &str, nodes: &mut Vec<MapNode>) {
        let lang = self.lang;
        let reference = text(&rule["ref"]);
        let spec = rule["parent"].is_null();
        let children = self.children_of(reference);
        let mut found = node(Self::node_of(rule), Some(parent), if spec { MapKind::Spec } else { MapKind::Scenario }, text(&rule["title"]));
        found.mark = Some(self.rule_mark(rule));
        found.state = self.state(rule);
        found.open = found.state.as_ref().is_some_and(|state| state.icon != Icon::Check);
        let same = self.shortened(rule);
        if !(same && self.moved_with_its_parent(rule)) {
            found.blocks.extend(self.moved_from(rule));
        }
        if spec && self.descendants(reference).into_iter().any(|under| self.shortened(under)) {
            found.blocks.push(MapBlock::Notice { text: t!(lang, "The steps of the scenarios that are unchanged or only moved are the same and are not shown", "Los pasos de los escenarios que no cambian o solo se mueven son los mismos y no se muestran").into(), tone: Tone::Info, link: None });
        }
        if spec {
            let file = self.map.files.iter().find(|file| rule["source"]["file"] == file.path.as_str());
            found.diff = file.filter(|_| !self.short).and_then(|file| spec_diff::diff(file.before.as_deref(), file.text.as_deref(), lang));
            found.blocks.push(MapBlock::Facts { items: vec![MapFact { label: t!(lang, "Reference", "Referencia").into(), value: reference.to_owned(), mark: None, node: None }] });
        }
        let mut rested = texts(&rule["rests_on"]);
        // Probata hands a feature's decision to its scenarios, not to the spec itself.
        if spec && rested.is_empty() {
            if let Some((first, others)) = children.split_first() {
                rested = texts(&first["rests_on"]).into_iter().filter(|on| others.iter().all(|child| texts(&child["rests_on"]).contains(on))).collect();
            }
        }
        let rests: Vec<MapLine> = rested.into_iter().filter_map(|on| {
            let decision = self.map.decisions().find(|decision| decision["ref"] == on)?;
            Some(MapLine { text: text(&decision["title"]).to_owned(), detail: None, mark: None, state: None, node: Some(format!("decision:{on}")) })
        }).collect();
        if !rests.is_empty() && !self.stays(rule) {
            found.blocks.push(MapBlock::Lines { label: Some(t!(lang, "Rests on", "Se apoya en").into()), lines: rests });
        }
        if !same {
            found.blocks.extend(self.steps(rule));
            found.blocks.extend(self.examples(rule));
            let verify = texts(&rule["properties"]["verify"]);
            if !verify.is_empty() {
                found.blocks.push(MapBlock::Facts { items: vec![MapFact { label: t!(lang, "Verified by", "Se verifica con").into(), value: verify.join(", "), mark: None, node: None }] });
            }
            found.blocks.extend(self.assets(rule));
        }
        if !same || self.read_of(rule).is_some_and(|read| read["state"] != "passed") {
            found.blocks.extend(self.delivered(rule));
        }
        if !children.is_empty() && !self.short {
            let lines = children.iter().map(|child| self.line(child)).collect();
            found.blocks.push(MapBlock::Lines { label: Some(t!(lang, "Scenarios", "Escenarios").into()), lines });
        }
        let key = found.id.clone();
        nodes.push(found);
        for child in children {
            self.rule(child, &key, nodes);
        }
    }

    fn moved_from(&self, rule: &Value) -> Option<MapBlock> {
        if rule["change"] != "moved" && rule["change"] != "renamed" {
            return None;
        }
        let was = &rule["was"];
        let value = was["title"].as_str().or_else(|| was["ref"].as_str())?;
        Some(MapBlock::Facts { items: vec![MapFact { label: t!(self.lang, "Before", "Antes").into(), value: value.to_owned(), mark: None, node: None }] })
    }

    /// The background apart, then each lane with what it held before when Probata says it changed.
    fn steps(&self, rule: &Value) -> Option<MapBlock> {
        let lang = self.lang;
        let mut lanes = vec![];
        let background = steps(&rule["background"]);
        if !background.is_empty() {
            lanes.push(MapLane { kind: SheetLaneKind::Other, label: t!(lang, "Background", "De fondo").into(), steps: background, before: None });
        }
        let old = &rule["was"]["properties"];
        for (kind, key, label) in [
            (SheetLaneKind::Given, "given", t!(lang, "Given", "Partiendo de")),
            (SheetLaneKind::When, "when", t!(lang, "When", "Cuando")),
            (SheetLaneKind::Then, "then", t!(lang, "Then", "Entonces")),
        ] {
            let now = match kind {
                SheetLaneKind::Given => steps(&rule["given"]),
                _ => written_steps(&rule["properties"][key]),
            };
            let before = (!old.is_null()).then(|| written_steps(&old[key])).filter(|before| *before != now);
            if now.is_empty() && before.is_none() {
                continue;
            }
            let before = before.map(|steps| MapBefore { label: t!(lang, "Before", "Antes").into(), now: t!(lang, "Now", "Ahora").into(), steps });
            lanes.push(MapLane { kind, label: label.into(), steps: now, before });
        }
        (!lanes.is_empty()).then_some(MapBlock::Steps { lanes })
    }

    fn examples(&self, rule: &Value) -> Vec<MapBlock> {
        let lang = self.lang;
        let now: Option<Vec<Vec<String>>> = (!rule["examples"].is_null()).then(|| {
            let columns: Vec<String> = serde_json::from_value(rule["examples"]["columns"].clone()).unwrap_or_default();
            let rows: Vec<Vec<String>> = serde_json::from_value(rule["examples"]["rows"].clone()).unwrap_or_default();
            std::iter::once(columns).chain(rows).collect()
        });
        let old = &rule["was"]["properties"];
        let before = old["examples"].as_str().and_then(table);
        let block = |label: String, rows: Vec<Vec<String>>| MapBlock::Table { label, rows };
        let examples = t!(lang, "Examples", "Ejemplos");
        match (before, now) {
            (Some(before), Some(now)) if before != now => vec![
                block(format!("{examples} · {}", t!(lang, "Before", "Antes")), before),
                block(format!("{examples} · {}", t!(lang, "Now", "Ahora")), now),
            ],
            (_, Some(now)) => vec![block(examples.into(), now)],
            (_, None) => vec![],
        }
    }

    fn mockup(&self, path: &str) -> Option<MapBlock> {
        let lang = self.lang;
        let asset = self.map.assets.iter().find(|asset| asset.path == path)?;
        let name = file_name(path);
        match &asset.content {
            SpecContent::Text(code) => Some(MapBlock::Diagram { title: tf!(lang, "Diagram “{name}”", "Diagrama «{name}»"), code: code.clone(), mark: None }),
            SpecContent::Mockup(image) => {
                let title = tf!(lang, "Mockup “{name}”", "Mockup «{name}»");
                Some(MapBlock::Mockup { part: SheetPart {
                    id: path.to_owned(), kind: SheetPartKind::Mockup, name: name.to_owned(), title: title.clone(), alt: title,
                    mark: None, code: None, picture: Some(picture(image)), unavailable: None, anchor: None, edit: None,
                } })
            }
        }
    }

    fn assets(&self, rule: &Value) -> Vec<MapBlock> {
        texts(&rule["properties"]["assets"]).into_iter().filter_map(|path| self.mockup(path)).collect()
    }

    /// Why a delivered scenario stands as it does, its tests and the files that implement it.
    fn delivered(&self, rule: &Value) -> Vec<MapBlock> {
        let lang = self.lang;
        let Some(read) = self.read_of(rule) else { return vec![] };
        let mut blocks = vec![];
        let why = texts(&read["why"]).join(" · ");
        if !why.is_empty() {
            blocks.push(MapBlock::Notice { text: why, tone: Tone::Info, link: None });
        }
        let facts: Vec<MapFact> = [(t!(lang, "Tests", "Tests"), &read["tests"]), (t!(lang, "Implemented in", "Implementado en"), &read["implementation_files"])]
            .into_iter().flat_map(|(label, files)| texts(files).into_iter().map(move |file| MapFact { label: label.into(), value: file.to_owned(), mark: None, node: None })).collect();
        if !facts.is_empty() {
            blocks.push(MapBlock::Facts { items: facts });
        }
        blocks
    }

    fn status(&self, status: &str) -> String {
        let lang = self.lang;
        match status {
            "accepted" => t!(lang, "accepted", "aceptada").into(),
            "superseded" => t!(lang, "superseded", "sustituida").into(),
            other => other.to_owned(),
        }
    }

    fn decision(&self, decision: &Value) -> MapNode {
        let lang = self.lang;
        let reference = text(&decision["ref"]);
        let mut found = node(format!("decision:{reference}"), Some("decisions"), MapKind::Decision, text(&decision["title"]));
        found.mark = Some(self.change(&decision["change"], true));
        found.blocks.extend(self.moved_from(decision));
        found.blocks.push(MapBlock::Facts { items: vec![MapFact { label: t!(lang, "Status", "Estado").into(), value: self.status(text(&decision["status"])), mark: None, node: None }] });
        if self.stays(decision) {
            return found;
        }
        found.blocks.push(MapBlock::Text { text: text(&decision["body"]).to_owned(), mark: None });
        let resting: Vec<MapLine> = texts(&decision["rested_on_by"]).into_iter()
            .filter_map(|on| self.map.rules().find(|rule| rule["ref"] == on).map(|rule| self.line(rule))).collect();
        if !resting.is_empty() {
            found.blocks.push(MapBlock::Lines { label: Some(t!(lang, "What rests on it", "Lo que se apoya en ella").into()), lines: resting });
        }
        found
    }

    fn file(&self, file: &ProbataFile) -> MapNode {
        let lang = self.lang;
        let mut found = node(format!("file:{}", file.path), Some("files"), MapKind::File, file.path.clone());
        let change = match (&file.before, &file.text) {
            (None, Some(_)) => "new",
            (Some(_), None) => "removed",
            _ => "changed",
        };
        found.mark = Some(self.change(&Value::from(change), false));
        let fenced = |text: &str| format!("````\n{}\n````", text.trim_end());
        let whole = |label: &str, text: &str| MapBlock::Text { text: format!("**{label}**\n\n{}", fenced(text)), mark: None };
        match (file.before.as_deref(), file.text.as_deref()) {
            (Some(before), Some(text)) => found.blocks.push(MapBlock::Text { text: fenced(&spec_diff::changed_lines(before, text)), mark: None }),
            (before, text) => {
                found.blocks.extend(text.map(|text| whole(t!(lang, "Now", "Ahora"), text)));
                found.blocks.extend(before.map(|text| whole(t!(lang, "Before", "Antes"), text)));
            }
        }
        if file.text.is_none() && file.before.is_none() {
            found.blocks.extend(self.mockup(&file.path));
        }
        found
    }
}
