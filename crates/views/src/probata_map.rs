// implements: task-specs-screen
//! The map of the specs of a project Probata reads, drawn from the reading Alondra kept with the
//! task. The tree, the marks, the counts and the states are Probata's: this puts them in the
//! reader's language and never works out what changed. Probata marks a component or a spec only for
//! what changes in itself, so the marks under each one are added up here.
use super::{
    probata_diagrams::{origin, Diagram, Shape},
    spec_diff,
    spec_edit,
    spec_map::{self, dependency_edges, dependency_list, flowchart, Dependency},
    spec_requests::Requests,
    spec_sheet::picture,
    text::{t, tf},
    Action, Icon, Lang, MapBefore, MapBlock, MapFact, MapKind, MapLane, MapLine, MapMark, MapNode, MapStep,
    SheetChange, SheetLaneKind, SheetLine, SheetPart, SheetPartKind, SpecMap, Tone,
};
use alondra_domain_model::{ProbataFile, ProbataImpact, ProbataMap, ReopenedCheck, ReopenedJudgment, SpecContent, Task};
use alondra_view_model::MAP_BYTES;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};

pub(super) struct Origin<'a> {
    pub map: &'a ProbataMap,
    /// Where the specs stand: «Plan waiting for approval».
    pub stage: String,
    /// What stops the plan from being approved, first in the summary.
    pub warning: Option<String>,
    /// What the author says the specs of a plan that waits change: the map opens on it.
    pub summary: Option<String>,
    /// What the summary allows besides asking for a change.
    pub summary_actions: Vec<Action>,
    /// The changes the user asks of the agent on the map, while its card waits.
    pub requests: Option<Requests<'a>>,
    /// The task whose specs the user can edit on the map.
    pub edit: Option<EditOn<'a>>,
}

pub(super) struct EditOn<'a> {
    pub task: &'a Task,
    /// Whether the map itself says that an edit waits.
    pub says_it_waits: bool,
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
    let Origin { map, stage, warning, summary: written, summary_actions, requests, edit } = origin;
    let (map, stage, warning, summary_actions) = (*map, stage.clone(), warning.clone(), summary_actions.clone());
    let builder = Builder::new(map, lang, short);
    let components = builder.components();
    let mut nodes = vec![builder.summary(&components, warning, written.clone(), summary_actions)];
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
        nodes.extend(map.files.iter().filter(|file| !builder.counted(file)).map(|file| builder.file(file)));
        nodes.extend(builder.removed_records());
    }
    let listed = components.iter().cloned().collect();
    nodes.extend(spec_map::rest_nodes(&map.rest, &listed, lang).into_iter().filter(|node| !short || node.kind != MapKind::Spec));
    let mut summary = builder.counts();
    let mut actions = vec![];
    let same = builder.nodes_without_their_own_actions();
    if let Some(requests) = &requests {
        requests.decorate(&mut summary, &mut nodes, &mut actions, &same, lang);
    }
    let stage = match &map.commit {
        Some(commit) => format!("{stage} · commit {}", commit.get(..7).unwrap_or(commit)),
        None => stage,
    };
    let selected = spec_map::open_on(&mut nodes, written.is_some(), |node| map.commit.is_some() && node.state.as_ref().is_some_and(|state| state.icon != Icon::Check));
    if let Some(edit) = edit {
        spec_edit::commands(edit.task, map, &mut nodes, &mut actions, &same, lang);
    }
    let mut built = SpecMap { stage, summary, nodes, selected, actions };
    if let Some(edit) = edit.as_ref().filter(|edit| edit.says_it_waits) {
        spec_edit::say_on_map(edit.task, &mut built, lang);
    }
    built
}

fn node(id: impl Into<String>, parent: Option<&str>, kind: MapKind, title: impl Into<String>) -> MapNode {
    MapNode { id: id.into(), parent: parent.map(str::to_owned), kind, title: title.into(), mark: None, note: None, state: None, open: false, blocks: vec![], actions: vec![], diff: None, shortened: None }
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

/// The states of a delivered scenario in the order they are counted: Probata's word, English and,
/// for one and for several, Spanish.
const STATES: [(&str, &str, [&str; 2]); 5] = [
    ("passed", "passed", ["pasado", "pasados"]),
    ("stale", "out of date", ["caducado", "caducados"]),
    ("failed", "failed", ["fallado", "fallados"]),
    ("not verified", "not verified", ["sin verificar", "sin verificar"]),
    ("manual", "manual", ["manual", "manuales"]),
];

/// An event of a state machine, with every transition it makes.
struct Event<'a> {
    name: &'a str,
    change: &'a str,
    transitions: Vec<String>,
    /// The transitions it made before the change, when they are others.
    before: Vec<String>,
}

fn guarded(said: &str, guard: &Value, opens: &str, closes: &str) -> String {
    match guard.as_str() {
        Some(guard) => format!("{said} {opens}{guard}{closes}"),
        None => said.to_owned(),
    }
}

/// The events of a machine in the order Probata lists its arrows, one arrow per state an event leaves.
fn events_of(machine: &Value) -> Vec<Event<'_>> {
    let mut found: Vec<Event<'_>> = vec![];
    let said = |from: &str, to: &Value, guard: &Value| guarded(&format!("{from} → {}", text(to)), guard, "(", ")");
    for edge in machine["edges"].as_array().into_iter().flatten() {
        let name = text(&edge["event"]);
        let transition = said(text(&edge["from"]), &edge["to"], &edge["guard"]);
        match found.iter_mut().find(|event| event.name == name) {
            Some(event) => event.transitions.push(transition),
            None => found.push(Event {
                name,
                change: edge["change"].as_str().unwrap_or("unchanged"),
                transitions: vec![transition],
                before: edge["was"]["transitions"].as_array().into_iter().flatten()
                    .flat_map(|was| texts(&was["from"]).into_iter().map(move |from| said(from, &was["to"], &was["guard"]))).collect(),
            }),
        }
    }
    found
}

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

/// The one node that counts the removed records of validation in a shortened map.
const RECORDS: &str = "files:records";

/// Which of how a rule is verified and what it rests on changed, when nothing it promises did.
enum Reworded {
    Verified,
    Rests,
    Both,
}

fn reworded(rule: &Value) -> Option<Reworded> {
    let was = rule["was"].as_object().filter(|_| rule["change"] == "changed")?;
    if was.keys().any(|key| key != "properties" && key != "rests_on") {
        return None;
    }
    let now = &rule["properties"];
    let mut rests = was.contains_key("rests_on");
    let mut verified = false;
    if let Some(old) = was.get("properties") {
        let given = written_steps(&old["given"]) == steps(&rule["given"]);
        let said = ["when", "then"].iter().all(|key| written_steps(&old[*key]) == written_steps(&now[*key]));
        let examples = old["examples"].as_str().and_then(table) == example_rows(rule);
        let others = old.as_object().into_iter().chain(now.as_object()).flat_map(|properties| properties.keys())
            .filter(|key| !["given", "when", "then", "examples", "verify", "rests on"].contains(&key.as_str()))
            .all(|key| old[key.as_str()] == now[key.as_str()]);
        if !(given && said && examples && others) {
            return None;
        }
        verified = texts(&old["verify"]) != texts(&now["verify"]);
        rests |= !old["rests on"].is_null() && texts(&old["rests on"]) != texts(&rule["rests_on"]);
    }
    match (verified, rests) {
        (true, true) => Some(Reworded::Both),
        (true, false) => Some(Reworded::Verified),
        (false, true) => Some(Reworded::Rests),
        (false, false) => None,
    }
}

/// The header and the rows of the examples of a rule.
fn example_rows(rule: &Value) -> Option<Vec<Vec<String>>> {
    (!rule["examples"].is_null()).then(|| {
        let columns: Vec<String> = serde_json::from_value(rule["examples"]["columns"].clone()).unwrap_or_default();
        let rows: Vec<Vec<String>> = serde_json::from_value(rule["examples"]["rows"].clone()).unwrap_or_default();
        std::iter::once(columns).chain(rows).collect()
    })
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
        for view in self.rules.iter().copied().chain(self.map.machines()).chain(self.map.decisions()) {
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
        let mark = self.with_under(self.change(&self.component_view(id)["change"], false), &under);
        let events: Vec<Event> = self.machines_of(id).flat_map(events_of).collect();
        let changed = self.event_changes(&events);
        if changed.is_empty() {
            return mark;
        }
        let events = format!("{}: {changed}", t!(self.lang, "events", "eventos"));
        match mark.change {
            SheetChange::Unchanged => MapMark::of(SheetChange::Changed, events),
            change => MapMark::of(change, format!("{}; {events}", mark.word)),
        }
    }

    fn machines_of<'b>(&'b self, component: &'b str) -> impl Iterator<Item = &'b Value> {
        self.map.machines().filter(move |machine| machine["component"] == component)
    }

    /// How many events change and how: «1 new, 2 removed», or nothing.
    fn event_changes(&self, events: &[Event]) -> String {
        self.tally(&RULE_CHANGES, |change| events.iter().filter(|event| event.change == change).count() as u64).join(", ")
    }

    fn machine_mark(&self, machine: &Value) -> MapMark {
        let own = self.change(&machine["change"], true);
        let inside = self.event_changes(&events_of(machine));
        if own.change != SheetChange::Unchanged || inside.is_empty() {
            return own;
        }
        MapMark::of(SheetChange::Changed, inside)
    }

    /// Probata's own count of what changed, no kind whose number is 0.
    fn counts(&self) -> String {
        let lang = self.lang;
        let counted = |kind: &str, changes: &[(&str, &str, [&str; 2])]| {
            self.tally(changes, |change| self.map.views["against"]["counts"][kind][change].as_u64().unwrap_or_default())
        };
        let rules = counted("rules", &RULE_CHANGES);
        let events = counted("events", &RULE_CHANGES);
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
        if !events.is_empty() {
            parts.push(format!("{}: {}", t!(lang, "Events", "Eventos"), events.join(", ")));
        }
        if !decisions.is_empty() {
            parts.push(format!("{}: {}", t!(lang, "Decisions", "Decisiones"), decisions.join(", ")));
        }
        if parts.is_empty() {
            return t!(lang, "No spec or decision changes", "No cambia ninguna spec ni decisión").into();
        }
        parts.join(" · ")
    }

    fn summary(&self, components: &[String], warning: Option<String>, written: Option<String>, actions: Vec<Action>) -> MapNode {
        let lang = self.lang;
        let mut summary = node("summary", None, MapKind::Summary, t!(lang, "Summary", "Resumen"));
        summary.blocks.extend(warning.map(|text| MapBlock::Notice { text, tone: Tone::Warning, link: None }));
        summary.blocks.extend(written.map(|text| MapBlock::Text { text, mark: None }));
        if !components.is_empty() {
            let lines = components.iter().map(|id| MapLine { text: id.clone(), detail: None, mark: Some(self.component_mark(id)), state: None, node: Some(format!("component:{id}")) }).collect();
            summary.blocks.push(MapBlock::Lines { label: Some(t!(lang, "Components", "Componentes").into()), lines });
        }
        let edges: Vec<Dependency> = self.map.views["components"].as_array().into_iter().flatten().flat_map(changed_dependencies).collect();
        summary.blocks.extend(self.dependencies(&edges));
        summary.blocks.extend(self.coverage_table(components));
        summary.blocks.extend(self.links(components));
        summary.blocks.extend(self.impact());
        summary.actions = actions;
        summary
    }

    fn dependencies(&self, edges: &[Dependency]) -> Option<MapBlock> {
        let lang = self.lang;
        (!edges.is_empty()).then(|| MapBlock::Diagram { title: t!(lang, "Dependencies", "Dependencias").into(), code: flowchart(edges, &BTreeSet::new()), mark: None, origin: Some(origin(lang)), list: dependency_list(edges) })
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
        let mut facts = vec![];
        if !depends.is_empty() {
            facts.push(MapFact { label: t!(lang, "Depends on", "Depende de").into(), value: depends.join(", "), mark: None, node: None });
        }
        facts.extend(self.coverage(id));
        if !facts.is_empty() {
            component.blocks.push(MapBlock::Facts { items: facts });
        }
        if !self.short {
            component.blocks.extend(self.dependencies(&changed_dependencies(found)));
        }
        let specs: Vec<&Value> = self.rules.iter().copied().filter(|rule| rule["component"] == id && rule["parent"].is_null()).collect();
        if !specs.is_empty() && !self.short {
            let lines = specs.iter().map(|spec| self.line(spec)).collect();
            component.blocks.push(MapBlock::Lines { label: Some("Specs".into()), lines });
            component.blocks.push(self.spec_tree(id, &specs));
        }
        if !self.short {
            component.blocks.extend(self.links(&[id.to_owned()]));
        }
        nodes.push(component);
        for spec in specs {
            self.rule(spec, &key, nodes);
        }
        nodes.extend(self.machines_of(id).map(|machine| self.machine(machine, &key)));
    }

    /// `text` with how it changed: «+ Partial refunds», and the word too when `worded`.
    fn boxed(&self, text: &str, mark: &MapMark, worded: bool) -> String {
        match worded {
            true => format!("{} {text} · {}", mark.symbol, mark.word),
            false => format!("{} {text}", mark.symbol),
        }
    }

    /// The specs of a component and, under each, what changes; what does not is one box that
    /// counts it.
    fn spec_tree(&self, id: &str, specs: &[&Value]) -> MapBlock {
        let lang = self.lang;
        let mut tree = Diagram::new(Shape::Tree);
        let root = tree.add(id);
        for spec in specs {
            let mark = self.rule_mark(spec);
            let at = tree.under(root, self.boxed(text(&spec["title"]), &mark, false));
            tree.paint(at, mark.change);
            self.branch(text(&spec["ref"]), at, &mut tree);
        }
        tree.block(tf!(lang, "Specs of “{id}”", "Specs de «{id}»"), lang)
    }

    fn branch(&self, reference: &str, at: usize, tree: &mut Diagram) {
        let lang = self.lang;
        let mut unchanged = 0;
        for child in self.children_of(reference) {
            let mark = self.rule_mark(child);
            if mark.change == SheetChange::Unchanged {
                unchanged += 1;
                continue;
            }
            let found = tree.under(at, self.boxed(text(&child["title"]), &mark, true));
            tree.paint(found, mark.change);
            self.branch(text(&child["ref"]), found, tree);
        }
        match unchanged {
            0 => {}
            1 => { tree.under(at, t!(lang, "1 unchanged scenario", "1 escenario sin cambios")); }
            n => { tree.under(at, tf!(lang, "{n} unchanged scenarios", "{n} escenarios sin cambios")); }
        }
    }

    /// The components `of` names, what each depends on and what they ask of each other, with
    /// every component an arrow joins to one of them.
    fn links(&self, of: &[String]) -> Option<MapBlock> {
        let lang = self.lang;
        let named: BTreeSet<&str> = of.iter().map(String::as_str).collect();
        let views: Vec<&Value> = self.map.views["components"].as_array().into_iter().flatten().chain(&self.map.links).collect();
        let mut drawn = Diagram::new(Shape::Graph);
        for id in of {
            drawn.named(id);
        }
        let depends = t!(lang, "depends on", "depende de");
        for view in &views {
            let id = text(&view["id"]);
            let (now, before) = (texts(&view["depends"]), &view["was"]["depends"]);
            let old = texts(before);
            let kept = now.iter().map(|on| (*on, if before.is_array() && !old.contains(on) { "new" } else { "unchanged" }));
            let gone = old.iter().filter(|on| !now.contains(on)).map(|on| (*on, "removed"));
            for (on, change) in kept.chain(gone).filter(|(on, _)| named.contains(id) || named.contains(on)) {
                let (from, to) = (drawn.named(id), drawn.named(on));
                match change {
                    "unchanged" => drawn.join(from, to, Some(depends.to_owned())),
                    _ => drawn.join_marked(from, to, self.boxed(depends, &self.change(&Value::from(change), true), true)),
                }
            }
        }
        for view in &views {
            let provider = text(&view["id"]);
            for boundary in view["boundaries"].as_array().into_iter().flatten() {
                let crossing: Vec<&str> = ["operations", "events", "data"].into_iter()
                    .flat_map(|kind| boundary[kind].as_array().into_iter().flatten()).map(|crossed| text(&crossed["name"])).collect();
                let title = boundary["title"].as_str().unwrap_or_else(|| text(&boundary["id"]));
                let says = if crossing.is_empty() { title.to_owned() } else { format!("{title}: {}", crossing.join(", ")) };
                for consumer in boundary["consumers"].as_array().into_iter().flatten() {
                    let inside = consumer["component"].as_str();
                    if !named.contains(provider) && !inside.is_some_and(|id| named.contains(id)) {
                        continue;
                    }
                    let outside = text(&consumer["outside"]);
                    let who = inside.map(str::to_owned).unwrap_or_else(|| tf!(lang, "{outside} (outside the project)", "{outside} (fuera del proyecto)"));
                    let (from, to) = (drawn.named(&who), drawn.named(provider));
                    drawn.join(from, to, Some(says.clone()));
                }
            }
        }
        drawn.has_arrows().then(|| drawn.block(t!(lang, "Components and what they ask of each other", "Componentes y qué se piden entre ellos").into(), lang))
    }

    /// What the change opens again in validation, by kind.
    fn impact(&self) -> Option<MapBlock> {
        let lang = self.lang;
        let (tests, judgments) = match self.map.impact.as_ref()? {
            ProbataImpact::Unread => return Some(MapBlock::Notice { text: t!(lang, "Probata could not say what this change validates again", "Probata no ha podido decir qué obliga a validar otra vez este cambio").into(), tone: Tone::Warning, link: None }),
            ProbataImpact::Reopens { tests, judgments } => (tests, judgments),
        };
        let judged = |by_a_person: bool| judgments.iter().filter_map(|judgment| match &judgment.asked {
            ReopenedCheck::Method { method, by_person, on } if *by_person == by_a_person => Some(match on {
                Some(on) => tf!(lang, "{title} · {method} · on “{on}”", "{title} · {method} · en «{on}»", title = judgment.title),
                None => format!("{} · {method}", judgment.title),
            }),
            _ => None,
        }).collect::<Vec<String>>();
        let composed = |judgment: &&ReopenedJudgment| judgment.asked == ReopenedCheck::Composition;
        let kinds = [
            (t!(lang, "Tests", "Tests"), tests.clone()),
            (t!(lang, "Specs to review against their scenarios", "Specs que revisar con sus escenarios"), judgments.iter().filter(composed).map(|judgment| judgment.title.clone()).collect()),
            (t!(lang, "Judgments of an agent", "Juicios de un agente"), judged(false)),
            (t!(lang, "Judgments of a person", "Juicios de una persona"), judged(true)),
        ];
        let mut drawn = Diagram::new(Shape::Tree);
        let change = drawn.add(t!(lang, "This change", "Este cambio"));
        for (kind, opened) in kinds.into_iter().filter(|(_, opened)| !opened.is_empty()) {
            let kind = drawn.under(change, kind);
            for one in opened {
                drawn.under(kind, one);
            }
        }
        Some(match drawn.has_arrows() {
            true => drawn.block(t!(lang, "What has to be validated again", "Lo que hay que validar otra vez").into(), lang),
            false => MapBlock::Text { text: t!(lang, "This change reopens no validation", "Este cambio no obliga a validar nada otra vez").into(), mark: None },
        })
    }

    /// The scenarios of a component in each state Probata gives, in the order of `STATES`.
    fn covered(&self, id: &str) -> [usize; STATES.len()] {
        let scenarios = self.rules.iter().filter(|rule| rule["component"] == id && self.children_of(text(&rule["ref"])).is_empty());
        let mut found = [0; STATES.len()];
        for read in scenarios.filter_map(|rule| self.read_of(rule)) {
            if let Some(at) = STATES.iter().position(|(state, ..)| read["state"] == *state) {
                found[at] += 1;
            }
        }
        found
    }

    fn state_word(&self, at: usize, n: usize) -> &'static str {
        let (_, english, spanish) = STATES[at];
        match self.lang {
            Lang::Es => spanish[usize::from(n != 1)],
            _ => english,
        }
    }

    fn coverage(&self, id: &str) -> Option<MapFact> {
        let lang = self.lang;
        let covered = self.map.commit.as_ref().map(|_| self.covered(id)).filter(|covered| covered.iter().any(|n| *n > 0))?;
        let total: usize = covered.iter().sum();
        let said: Vec<String> = covered.into_iter().enumerate().filter(|(_, n)| *n > 0).map(|(at, n)| format!("{n} {}", self.state_word(at, n))).collect();
        let said = said.join(", ");
        let value = match total {
            1 => tf!(lang, "{said} of 1 scenario", "{said} de 1 escenario"),
            _ => tf!(lang, "{said} of {total} scenarios", "{said} de {total} escenarios"),
        };
        Some(MapFact { label: t!(lang, "Coverage", "Cobertura").into(), value, mark: None, node: None })
    }

    fn coverage_table(&self, components: &[String]) -> Option<MapBlock> {
        let lang = self.lang;
        self.map.commit.as_ref()?;
        let rows: Vec<(&String, [usize; STATES.len()])> = components.iter().map(|id| (id, self.covered(id))).filter(|(_, covered)| covered.iter().any(|n| *n > 0)).collect();
        let shown: Vec<usize> = (0..STATES.len()).filter(|at| rows.iter().any(|(_, covered)| covered[*at] > 0)).collect();
        let header = std::iter::once(t!(lang, "Component", "Componente").to_owned()).chain(shown.iter().map(|at| self.state_word(*at, 2).to_owned())).collect();
        let rows: Vec<Vec<String>> = std::iter::once(header).chain(rows.iter().map(|(id, covered)| {
            std::iter::once((*id).clone()).chain(shown.iter().map(|at| covered[*at].to_string())).collect()
        })).collect();
        (rows.len() > 1).then(|| MapBlock::Table { label: t!(lang, "Coverage", "Cobertura").into(), rows })
    }

    fn machine(&self, machine: &Value, parent: &str) -> MapNode {
        let lang = self.lang;
        let id = text(&machine["id"]);
        let reference = text(&machine["ref"]);
        let mut found = node(format!("machine:{reference}"), Some(parent), MapKind::Machine, id);
        found.mark = Some(self.machine_mark(machine));
        let mut drawn = Diagram::new(Shape::States);
        let states: Vec<&str> = machine["states"].as_array().into_iter().flatten().map(|state| {
            drawn.state(text(&state["id"]), state["initial"] == true, state["final"] == true);
            text(&state["id"])
        }).collect();
        for edge in machine["edges"].as_array().into_iter().flatten() {
            let at = |name: &str, drawn: &mut Diagram| states.iter().position(|state| *state == name).unwrap_or_else(|| drawn.named(name));
            let (from, to) = (at(text(&edge["from"]), &mut drawn), at(text(&edge["to"]), &mut drawn));
            let event = guarded(text(&edge["event"]), &edge["guard"], "[", "]");
            let mark = self.change(&edge["change"], false);
            match mark.change {
                SheetChange::Unchanged => drawn.join(from, to, Some(event)),
                _ => drawn.join_marked(from, to, self.boxed(&event, &mark, true)),
            }
        }
        found.blocks.push(drawn.block(tf!(lang, "State machine “{id}”", "Máquina de estados «{id}»"), lang));
        let lines: Vec<MapLine> = events_of(machine).into_iter().map(|event| self.event(reference, event)).collect();
        if !lines.is_empty() {
            found.blocks.push(MapBlock::Lines { label: Some(t!(lang, "Events", "Eventos").into()), lines });
        }
        found
    }

    fn event(&self, machine: &str, event: Event) -> MapLine {
        let lang = self.lang;
        let reference = format!("{machine}/{}", event.name);
        let read = self.map.events.iter().find(|read| read["ref"] == reference.as_str() && read["change"] != "removed");
        let mut said = vec![event.transitions.join(", ")];
        if !event.before.is_empty() {
            said.push(format!("{}: {}", t!(lang, "Before", "Antes"), event.before.join(", ")));
        }
        let tests = read.map(|read| texts(&read["tests"])).unwrap_or_default();
        if !tests.is_empty() {
            said.push(format!("{}: {}", t!(lang, "Tests", "Tests"), tests.join(", ")));
        }
        MapLine {
            text: event.name.to_owned(),
            detail: Some(said.join(" · ")),
            mark: Some(self.change(&Value::from(event.change), false)),
            state: read.and_then(|read| self.stands(text(&read["state"]))),
            node: None,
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
        self.stands(text(&self.read_of(rule)?["state"]))
    }

    fn stands(&self, state: &str) -> Option<SheetLine> {
        let lang = self.lang;
        let (icon, tone, word) = match state {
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
    /// say: the map's own actions ask for a change on them and edit them.
    fn nodes_without_their_own_actions(&self) -> BTreeSet<String> {
        if !self.short {
            return BTreeSet::new();
        }
        let rules = self.rules.iter().filter(|rule| self.stays(rule)).map(|rule| Self::node_of(rule));
        let decisions = self.map.decisions().filter(|decision| self.stays(decision)).map(|decision| format!("decision:{}", text(&decision["ref"])));
        let rest = self.map.rest.iter().map(|component| format!("component:{}", component.id));
        let files = self.map.files.iter().map(|file| format!("file:{}", file.path));
        rules.chain(decisions).chain(rest).chain(files).chain([RECORDS.to_owned()]).collect()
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
        let reworded = reworded(rule).filter(|_| self.short);
        let same = self.shortened(rule) || reworded.is_some();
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
        found.blocks.extend(reworded.as_ref().map(|reworded| self.says_reworded(reworded)));
        if !rests.is_empty() && !self.stays(rule) && reworded.is_none() {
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

    fn says_reworded(&self, reworded: &Reworded) -> MapBlock {
        let lang = self.lang;
        let text = match reworded {
            Reworded::Verified => t!(lang, "Only how it is verified changes: it promises the same", "Solo cambia cómo se verifica: promete lo mismo"),
            Reworded::Rests => t!(lang, "Only what it rests on changes: it promises the same", "Solo cambia en qué se apoya: promete lo mismo"),
            Reworded::Both => t!(lang, "Only how it is verified and what it rests on change: it promises the same", "Solo cambian cómo se verifica y en qué se apoya: promete lo mismo"),
        };
        MapBlock::Notice { text: text.into(), tone: Tone::Info, link: None }
    }

    /// Whether a shortened map only counts `file`: a record of validation that is removed.
    fn counted(&self, file: &ProbataFile) -> bool {
        self.short && file.text.is_none() && file.path.contains("/ledger/") && file.path.ends_with(".toml")
    }

    fn removed_records(&self) -> Option<MapNode> {
        let lang = self.lang;
        let count = self.map.files.iter().filter(|file| self.counted(file)).count();
        let title = match count {
            0 => return None,
            1 => t!(lang, "1 record of validation is removed", "Se quita 1 registro de validación").into(),
            count => tf!(lang, "{count} records of validation are removed", "Se quitan {count} registros de validación"),
        };
        let mut found = node(RECORDS, Some("files"), MapKind::File, title);
        found.mark = Some(self.change(&Value::from("removed"), false));
        Some(found)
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
        let now = example_rows(rule);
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
            SpecContent::Text(code) => Some(MapBlock::Diagram { title: tf!(lang, "Diagram “{name}”", "Diagrama «{name}»"), code: code.clone(), mark: None, origin: None, list: vec![] }),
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
        if !resting.is_empty() && !self.short {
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
            (Some(_), Some(_)) if self.short && file.path.ends_with(".feature") => found.blocks.push(MapBlock::Notice { text: t!(lang, "Its specs and scenarios say what changes", "Lo que cambia lo dicen sus specs y escenarios").into(), tone: Tone::Info, link: None }),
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
