// implements: task-specs-screen
//! The specs of a task as one map: a summary, the components the specs touch with their boundary
//! and every spec they have, each spec with its scenarios, then the decisions and the reference
//! prose. The daemon decides every count, word, mark, state, order and action of a node; a client
//! only draws the map and moves through it.
use super::{
    action_id::{ActionId, Verb},
    common,
    spec_delivery,
    spec_diff,
    spec_sheet::{decision_sheet, mark as sheet_mark, Editing},
    specs::Changes,
    text::{t, tf},
    Action, ActionOption, Confirm, DecisionSheet, Icon, Lang, Link, MapBlock, MapFact, MapKind, MapLane, MapLine, MapMark, MapNode, MapStep, Presentation, RenderContext,
    spec_requests::Requests,
    SheetChange, SheetMark, SheetPart, SheetPartKind, SheetReference, SheetScenario, SpecMap, SpecSheet, Style, Tone,
};
use alondra_domain_model::specs::{self, KeptComponent, RestComponent, SpecContent, SpecFileKind};
use alondra_domain_model::{DeliveredValidation, SpecDraft, SpecLevel, Task};
use std::collections::{BTreeMap, BTreeSet};

/// What a map is drawn from.
pub(super) struct Origin<'a> {
    /// Where the specs stand: «Plan waiting for approval».
    pub stage: String,
    /// The level the stage names, when the specs have one.
    pub level: Option<SpecLevel>,
    /// What stops the plan from being approved, first in the summary.
    pub warning: Option<String>,
    /// What the author says the specs of a plan that waits change: the map opens on it.
    pub summary: Option<String>,
    pub changes: Changes<'a>,
    pub kept: &'a BTreeMap<String, KeptComponent>,
    /// The components the task does not touch.
    pub rest: &'a [RestComponent],
    /// The delivery the map shows the states of.
    pub delivered: Option<(&'a DeliveredValidation, &'a Task)>,
    /// What lets the user edit the specs from the map.
    pub edit: Option<Edit<'a>>,
    /// The changes the user asks of the agent on the map, while its card waits.
    pub requests: Option<Requests<'a>>,
}

pub(super) struct Edit<'a> {
    pub task: &'a Task,
    pub draft: &'a SpecDraft,
    /// The key of the editor: `task_specs:<task>`.
    pub editor: String,
}

/// The group of the components a task does not touch, closed and without their scenarios.
pub(super) fn rest_nodes(rest: &[RestComponent], listed: &BTreeSet<String>, lang: Lang) -> Vec<MapNode> {
    let rest: Vec<&RestComponent> = rest.iter().filter(|component| !listed.contains(&component.id)).collect();
    if rest.is_empty() {
        return vec![];
    }
    let unchanged = || Some(MapMark::of(SheetChange::Unchanged, t!(lang, "unchanged", "sin cambios")));
    let node = |id: String, parent: Option<String>, kind, title: String, mark, note| MapNode { id, parent, kind, title, mark, note, state: None, open: false, blocks: vec![], actions: vec![], diff: None, shortened: None };
    let mut nodes = vec![node("rest".into(), None, MapKind::Group, t!(lang, "Rest of the project", "Resto del proyecto").into(), None, None)];
    for component in rest {
        let key = format!("component:{}", component.id);
        let specs = count(component.specs.len(), "spec", "specs");
        nodes.push(node(key.clone(), Some("rest".into()), MapKind::Component, component.id.clone(), unchanged(), Some(specs)));
        nodes.extend(component.specs.iter().map(|spec| {
            let scenarios = count(spec.scenarios, t!(lang, "scenario", "escenario"), t!(lang, "scenarios", "escenarios"));
            node(format!("spec:{}", spec.id), Some(key.clone()), MapKind::Spec, spec.title.clone(), unchanged(), Some(scenarios))
        }));
    }
    nodes
}

/// Selects what the reader opens the map on, with everything above it open: the summary when its
/// author wrote one (`summarized`), else the first scenario that `unvalidated` picks, else the first
/// thing that changes, else the summary.
pub(super) fn open_on(nodes: &mut [MapNode], summarized: bool, unvalidated: impl Fn(&MapNode) -> bool) -> String {
    if summarized {
        return "summary".into();
    }
    let changes = |node: &MapNode, kind: MapKind| node.kind == kind && node.mark.as_ref().is_some_and(|mark| mark.change != SheetChange::Unchanged);
    let found = nodes.iter().find(|node| node.kind == MapKind::Scenario && unvalidated(node))
        .or_else(|| [MapKind::Scenario, MapKind::Spec, MapKind::Machine, MapKind::Decision].into_iter().find_map(|kind| nodes.iter().find(|node| changes(node, kind))));
    let Some((selected, mut above)) = found.map(|node| (node.id.clone(), node.parent.clone())) else { return "summary".into() };
    while let Some(id) = above {
        let Some(node) = nodes.iter_mut().find(|node| node.id == id) else { break };
        node.open = true;
        above = node.parent.clone();
    }
    selected
}

fn symbol_mark(mark: &SheetMark) -> MapMark {
    MapMark::of(mark.change, mark.label.clone())
}

fn changed(change: SheetChange, lang: Lang, feminine: bool) -> MapMark {
    symbol_mark(&sheet_mark(change, lang, feminine))
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// How many of something, in the reader's language: «1 scenario», «3 scenarios».
fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Standing {
    NotValidated,
    Unavailable,
    Validating,
    ByJudgment,
    Validated,
}

fn standing(scenario: &SheetScenario) -> Option<Standing> {
    Some(match scenario.result.as_ref()?.state.icon {
        Icon::Check => Standing::Validated,
        Icon::Question => Standing::ByJudgment,
        Icon::Notice => Standing::Unavailable,
        Icon::History => Standing::Validating,
        _ => Standing::NotValidated,
    })
}

fn standing_words(counts: &BTreeMap<Standing, usize>, lang: Lang) -> Vec<String> {
    [Standing::Validated, Standing::ByJudgment, Standing::NotValidated, Standing::Unavailable, Standing::Validating].into_iter().filter_map(|standing| {
        let n = *counts.get(&standing).filter(|n| **n > 0)?;
        Some(match standing {
            Standing::Validated => format!("{n} {}", if n == 1 { t!(lang, "validated", "validado") } else { t!(lang, "validated", "validados") }),
            Standing::ByJudgment => format!("{n} {}", t!(lang, "by judgment", "por juicio")),
            Standing::NotValidated => format!("{n} {}", t!(lang, "not validated", "sin validar")),
            Standing::Unavailable => format!("{n} {}", t!(lang, "evidence not available", "evidencia no disponible")),
            Standing::Validating => format!("{n} {}", t!(lang, "validating", "validando")),
        })
    }).collect()
}

fn tally<'a>(scenarios: impl IntoIterator<Item = &'a SheetScenario>) -> BTreeMap<Standing, usize> {
    let mut counts = BTreeMap::new();
    for standing in scenarios.into_iter().filter_map(standing) {
        *counts.entry(standing).or_insert(0) += 1;
    }
    counts
}

fn worst_state(counts: &BTreeMap<Standing, usize>, lang: Lang) -> Option<super::SheetLine> {
    let worst = *counts.keys().next()?;
    let (icon, tone, text) = match worst {
        Standing::NotValidated => (Icon::Warning, Tone::Warning, t!(lang, "Not validated", "Sin validar")),
        Standing::Unavailable => (Icon::Notice, Tone::Warning, t!(lang, "Evidence not available", "Evidencia no disponible")),
        Standing::Validating => (Icon::History, Tone::Info, t!(lang, "Validating now", "Validando ahora")),
        Standing::ByJudgment => (Icon::Question, Tone::Info, t!(lang, "By judgment", "Por juicio")),
        Standing::Validated => (Icon::Check, Tone::Success, t!(lang, "Validated", "Validado")),
    };
    Some(super::SheetLine { icon, tone, text: text.into(), detail: None })
}

/// A spec the change touches, with the file it comes from.
struct Touched {
    path: String,
    component: String,
    sheet: SpecSheet,
}

/// A section of reference prose the change adds, changes or removes.
struct Prose {
    id: String,
    title: String,
    text: String,
    explains: Vec<String>,
    mark: MapMark,
}

fn sections_of(text: &str) -> Vec<(String, String, Vec<String>, String)> {
    let lines: Vec<&str> = text.lines().collect();
    let heads: Vec<usize> = (0..lines.len()).filter(|at| lines[*at].split_whitespace().next() == Some("##")).collect();
    heads.iter().enumerate().filter_map(|(n, start)| {
        let end = heads.get(n + 1).copied().unwrap_or(lines.len());
        let anchor = lines.get(start + 1)?.trim();
        let words: Vec<&str> = anchor.split_whitespace().collect();
        let ["<!--", "section:", id, "explains:", rest @ .., "-->"] = words.as_slice() else { return None };
        let explains = rest.join(" ").split(',').map(|target| target.trim().to_owned()).filter(|target| !target.is_empty()).collect();
        let heading = lines[*start].trim_start_matches('#').trim().to_owned();
        let body = lines[start + 2..end].join("\n").trim().to_owned();
        Some(((*id).to_owned(), heading, explains, body))
    }).collect()
}

fn prose_of(changes: &Changes<'_>, lang: Lang) -> Vec<Prose> {
    let mut found = vec![];
    for (path, content) in changes.files.iter().filter(|(path, _)| changes.dirs.kind(path) == Some(SpecFileKind::Reference)) {
        let now = content.as_ref().and_then(SpecContent::text).map(sections_of).unwrap_or_default();
        let was = changes.before.get(path).and_then(Option::as_ref).and_then(SpecContent::text).map(sections_of).unwrap_or_default();
        for (id, title, explains, text) in &now {
            let change = match was.iter().find(|(known, ..)| known == id) {
                None => SheetChange::New,
                Some((.., before)) if before == text => continue,
                Some(_) => SheetChange::Changed,
            };
            found.push(Prose { id: id.clone(), title: title.clone(), text: text.clone(), explains: explains.clone(), mark: changed(change, lang, true) });
        }
        for (id, title, explains, text) in was.iter().filter(|(id, ..)| !now.iter().any(|(known, ..)| known == id)) {
            found.push(Prose { id: id.clone(), title: title.clone(), text: text.clone(), explains: explains.clone(), mark: changed(SheetChange::Removed, lang, true) });
        }
    }
    found
}

fn boundary_value(text: &str) -> Vec<(&'static str, Vec<String>)> {
    specs::boundary_facts(text)
}

fn boundary_label(key: &str, lang: Lang) -> &'static str {
    match key {
        "owns" => t!(lang, "Owns", "Posee"),
        "regenerates" => t!(lang, "Regenerates", "Regenera"),
        "inputs" => t!(lang, "Inputs", "Entradas"),
        "depends_on" => t!(lang, "Depends on", "Depende de"),
        "data" => t!(lang, "Stored data", "Datos guardados"),
        "surface" => t!(lang, "Public surface", "Superficie pública"),
        _ => t!(lang, "Suites", "Suites"),
    }
}

fn dependencies(text: &str) -> Vec<String> {
    boundary_value(text).into_iter().find(|(key, _)| *key == "depends_on").map(|(_, values)| values).unwrap_or_default()
}

/// A dependency of a component, and whether the change adds or removes it.
pub(super) type Dependency = (String, String, Option<SheetChange>);

/// The dependencies of `id` now and the ones the change removes; `before` is `None` when what it
/// depended on is not known to change.
pub(super) fn dependency_edges(id: &str, before: Option<&[String]>, now: &[String]) -> Vec<Dependency> {
    let added = |to: &String| before.is_some_and(|before| !before.contains(to)).then_some(SheetChange::New);
    let kept = now.iter().map(|to| (id.to_owned(), to.clone(), added(to)));
    let removed = before.into_iter().flatten().filter(|to| !now.contains(to)).map(|to| (id.to_owned(), to.clone(), Some(SheetChange::Removed)));
    kept.chain(removed).collect()
}

/// What `flowchart` draws, a line for each box and each arrow.
pub(super) fn dependency_list(edges: &[Dependency]) -> Vec<String> {
    let boxes: BTreeSet<&String> = edges.iter().flat_map(|(from, to, _)| [from, to]).collect();
    let arrows = edges.iter().map(|(from, to, change)| match change {
        Some(SheetChange::New) => format!("{from} → {to}: +"),
        Some(SheetChange::Removed) => format!("{from} → {to}: −"),
        _ => format!("{from} → {to}"),
    });
    boxes.into_iter().cloned().chain(arrows).collect()
}

// implements: diagram-marks
pub(super) fn flowchart(edges: &[Dependency], boxes: &BTreeSet<String>) -> String {
    let id = |name: &str| name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect::<String>();
    let mut boxes = boxes.clone();
    boxes.extend(edges.iter().flat_map(|(from, to, _)| [from.clone(), to.clone()]));
    let mut lines = vec!["flowchart LR".to_owned()];
    lines.extend(boxes.iter().map(|name| format!("    {}[\"{name}\"]", id(name))));
    let mut links = vec![];
    for (index, (from, to, change)) in edges.iter().enumerate() {
        let marked = match change {
            Some(SheetChange::New) => Some(("+", "#1a7f37")),
            Some(SheetChange::Removed) => Some(("−", "#cf222e")),
            _ => None,
        };
        match marked {
            Some((symbol, colour)) => {
                lines.push(format!("    {} -- \"{symbol}\" --> {}", id(from), id(to)));
                links.push(format!("    linkStyle {index} stroke:{colour}"));
            }
            None => lines.push(format!("    {} --> {}", id(from), id(to))),
        }
    }
    if !links.is_empty() {
        lines.push("    classDef added fill:#d7f5dd,stroke:#1a7f37,color:#0b3d1a".to_owned());
        lines.push("    classDef removed fill:#ffdcd9,stroke:#cf222e,color:#67060c".to_owned());
        lines.extend(links);
    }
    lines.join("\n")
}

pub(super) fn level_options(current: Option<SpecLevel>, lang: Lang) -> Vec<ActionOption> {
    SpecLevel::ALL.into_iter().map(|level| ActionOption {
        id: level.as_str().into(),
        label: level_name(level, lang).into(),
        description: Some(if Some(level) == current { format!("{} · {}", t!(lang, "Current", "Actual"), level_detail(level, lang)) } else { level_detail(level, lang).into() }),
        style: Style::Plain,
        input: super::Input::None,
        key: None,
        link: None,
        then: None,
    }).collect()
}

fn level_name(level: SpecLevel, lang: Lang) -> &'static str {
    match level {
        SpecLevel::None => t!(lang, "None", "Ninguno"),
        SpecLevel::Light => t!(lang, "Light", "Ligero"),
        SpecLevel::Full => t!(lang, "Full", "Completo"),
    }
}

fn level_detail(level: SpecLevel, lang: Lang) -> &'static str {
    match level {
        SpecLevel::None => t!(lang, "No new specs: the change does not alter behaviour", "Sin specs nuevas: el cambio no altera el comportamiento"),
        SpecLevel::Light => t!(lang, "Light: up to 5 scenarios and low risk", "Ligero: hasta 5 escenarios y riesgo bajo"),
        SpecLevel::Full => t!(lang, "Full: a new boundary, or a risk of concurrency, security or stored data", "Completo: frontera nueva, o riesgo de concurrencia, seguridad o datos guardados"),
    }
}

/// The stage line: «Plan waiting for approval · Light».
pub(super) fn stage_line(stage: &str, level: Option<SpecLevel>, lang: Lang) -> String {
    match level {
        Some(level) => format!("{stage} · {}", level_name(level, lang)),
        None => stage.to_owned(),
    }
}

struct Builder<'a, 'c> {
    origin: Origin<'a>,
    context: &'c RenderContext<'c>,
    lang: Lang,
    nodes: Vec<MapNode>,
}

pub(super) fn build(origin: Origin<'_>, context: &RenderContext<'_>) -> SpecMap {
    let lang = context.lang;
    let mut builder = Builder { origin, context, lang, nodes: vec![] };
    builder.run()
}

impl Builder<'_, '_> {
    fn editor(&self) -> Option<&Edit<'_>> {
        self.origin.edit.as_ref()
    }

    fn touched(&self) -> Vec<Touched> {
        let changes = &self.origin.changes;
        let sheets: Vec<(String, SpecSheet)> = match self.origin.delivered {
            Some((delivered, task)) => delivered.specs.iter()
                .map(|spec| (spec.path.clone(), spec_delivery::delivered_sheet(spec, delivered, task, true, self.context))).collect(),
            None => changes.files.iter().filter(|(path, _)| changes.dirs.kind(path) == Some(SpecFileKind::Spec))
                .filter_map(|(path, _)| {
                    let editing = self.editor().map(|edit| Editing { editor: &edit.editor });
                    changes.sheet(path, editing.as_ref(), self.lang).ok().map(|sheet| (path.clone(), sheet))
                }).collect(),
        };
        let mut touched: Vec<Touched> = sheets.into_iter().map(|(path, sheet)| {
            let component = self.origin.kept.iter().find(|(_, kept)| parent(&kept.path) == parent(&path)).map(|(id, _)| id.clone())
                .unwrap_or_else(|| sheet.spec.split('.').next().unwrap_or(&sheet.spec).to_owned());
            Touched { path, component, sheet }
        }).collect();
        touched.sort_by(|a, b| (&a.component, &a.sheet.spec).cmp(&(&b.component, &b.sheet.spec)));
        touched
    }

    fn decisions(&self) -> Vec<(String, DecisionSheet)> {
        let changes = &self.origin.changes;
        let editing = self.editor().map(|edit| Editing { editor: &edit.editor });
        changes.files.iter().filter(|(path, _)| changes.dirs.kind(path) == Some(SpecFileKind::Decision)).filter_map(|(path, content)| {
            let after = content.as_ref().and_then(SpecContent::text);
            let before = changes.before.get(path).and_then(Option::as_ref).and_then(SpecContent::text);
            decision_sheet(path, after, before, editing.as_ref(), self.lang).map(|sheet| (path.clone(), sheet))
        }).collect()
    }

    fn push(&mut self, node: MapNode) {
        self.nodes.push(node);
    }

    fn node(&self, id: impl Into<String>, parent: Option<&str>, kind: MapKind, title: impl Into<String>) -> MapNode {
        MapNode { id: id.into(), parent: parent.map(str::to_owned), kind, title: title.into(), mark: None, note: None, state: None, open: false, blocks: vec![], actions: vec![], diff: None, shortened: None }
    }

    fn run(&mut self) -> SpecMap {
        let lang = self.lang;
        let touched = self.touched();
        let decisions = self.decisions();
        let prose = prose_of(&self.origin.changes, lang);
        let mut components: BTreeSet<String> = touched.iter().map(|spec| spec.component.clone()).collect();
        components.extend(self.origin.kept.keys().cloned());
        let summary = self.summary_line(&touched, &decisions, &components);
        let stage = stage_line(&self.origin.stage, self.origin.level, lang);
        self.summary_node(&touched, &components);
        if !components.is_empty() {
            let mut group = self.node("components", None, MapKind::Group, t!(lang, "Components", "Componentes"));
            group.open = true;
            group.actions = self.add_action(t!(lang, "A spec in a new component", "Una spec en un componente nuevo"), "spec:new");
            self.push(group);
        }
        for component in &components {
            self.component_node(component, &touched, &decisions, &prose);
        }
        if !decisions.is_empty() {
            let mut group = self.node("decisions", None, MapKind::Group, t!(lang, "Decisions", "Decisiones"));
            group.open = true;
            group.actions = self.add_decision();
            self.push(group);
            for (path, sheet) in &decisions {
                self.decision_node(path, sheet);
            }
        }
        if !prose.is_empty() {
            let mut group = self.node("reference", None, MapKind::Group, t!(lang, "Reference", "Referencia"));
            group.open = true;
            self.push(group);
            for section in &prose {
                self.reference_node(section, &touched);
            }
        }
        let listed = components;
        self.nodes.extend(rest_nodes(self.origin.rest, &listed, lang));
        let mut summary = summary;
        let mut actions = vec![];
        if let Some(requests) = self.origin.requests.take() {
            requests.decorate(&mut summary, &mut self.nodes, &mut actions, &Default::default(), lang);
        }
        let selected = open_on(&mut self.nodes, self.origin.summary.is_some(), |node| node.state.as_ref().is_some_and(|state| matches!(state.icon, Icon::Warning | Icon::Notice | Icon::History)));
        SpecMap { stage, summary, nodes: std::mem::take(&mut self.nodes), selected, actions }
    }

    fn summary_line(&self, touched: &[Touched], decisions: &[(String, DecisionSheet)], components: &BTreeSet<String>) -> String {
        let lang = self.lang;
        if self.origin.delivered.is_some() {
            let all: Vec<&SheetScenario> = touched.iter().flat_map(|spec| spec.sheet.all_scenarios()).collect();
            let words = standing_words(&tally(all.iter().copied()), lang).join(" · ");
            let head = self.origin.delivered.map(|(delivered, _)| delivered.head.chars().take(7).collect::<String>()).unwrap_or_default();
            let scenarios = count(all.len(), t!(lang, "scenario", "escenario"), t!(lang, "scenarios", "escenarios"));
            return tf!(lang, "{scenarios}: {words} · on the commit {head}", "{scenarios}: {words} · en el commit {head}");
        }
        let scenarios: Vec<&SheetScenario> = touched.iter().flat_map(|spec| &spec.sheet.scenarios).collect();
        let of = |change: SheetChange| scenarios.iter().filter(|scenario| scenario.mark.as_ref().is_some_and(|mark| mark.change == change)).count();
        let (new, changed, removed) = (of(SheetChange::New), of(SheetChange::Changed), of(SheetChange::Removed));
        let mut kinds = vec![];
        if new > 0 { kinds.push(format!("{new} {}", if new == 1 { t!(lang, "new", "nuevo") } else { t!(lang, "new", "nuevos") })); }
        if changed > 0 { kinds.push(format!("{changed} {}", if changed == 1 { t!(lang, "changed", "cambiado") } else { t!(lang, "changed", "cambiados") })); }
        if removed > 0 { kinds.push(format!("{removed} {}", if removed == 1 { t!(lang, "removed", "eliminado") } else { t!(lang, "removed", "eliminados") })); }
        let mut parts = vec![
            count(components.len(), t!(lang, "component", "componente"), t!(lang, "components", "componentes")),
            count(touched.len(), "spec", "specs"),
            format!("{}{}", count(scenarios.len(), t!(lang, "scenario", "escenario"), t!(lang, "scenarios", "escenarios")), if kinds.is_empty() { String::new() } else { format!(": {}", kinds.join(", ")) }),
        ];
        if !decisions.is_empty() {
            parts.push(count(decisions.len(), t!(lang, "decision", "decisión"), t!(lang, "decisions", "decisiones")));
        }
        let parts_of = |kind: SheetPartKind| touched.iter().flat_map(|spec| {
            let spec_new = spec.sheet.mark.as_ref().is_some_and(|mark| mark.change == SheetChange::New);
            spec.sheet.parts.iter().chain(spec.sheet.all_scenarios().flat_map(|scenario| &scenario.parts)).filter(move |part| {
                part.kind == kind && match &part.mark { Some(mark) => mark.change != SheetChange::Unchanged, None => spec_new }
            })
        }).count();
        let (diagrams, mockups) = (parts_of(SheetPartKind::Diagram), parts_of(SheetPartKind::Mockup));
        if diagrams > 0 { parts.push(count(diagrams, t!(lang, "diagram", "diagrama"), t!(lang, "diagrams", "diagramas"))); }
        if mockups > 0 { parts.push(count(mockups, "mockup", "mockups")); }
        let first = parts.remove(0);
        let rest = parts.join(" · ");
        [first, rest].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ").replacen(" · ", " · ", 1)
    }

    fn summary_node(&mut self, touched: &[Touched], components: &BTreeSet<String>) {
        let lang = self.lang;
        let mut node = self.node("summary", None, MapKind::Summary, t!(lang, "Summary", "Resumen"));
        node.open = true;
        if let Some(warning) = self.origin.warning.clone() {
            node.blocks.push(MapBlock::Notice { text: warning, tone: Tone::Warning, link: None });
        }
        node.blocks.extend(self.origin.summary.clone().map(|text| MapBlock::Text { text, mark: None }));
        if let Some(level) = self.origin.level {
            node.blocks.push(MapBlock::Facts { items: vec![MapFact { label: t!(lang, "Level", "Nivel").into(), value: level_detail(level, lang).into(), mark: None, node: None }] });
        }
        let lines: Vec<MapLine> = components.iter().map(|id| {
            let kept = self.origin.kept.get(id);
            let changes = touched.iter().filter(|spec| spec.component == *id).count();
            let total = self.component_total(id, touched);
            let owns = kept.and_then(|kept| boundary_value(&kept.boundary).into_iter().find(|(key, _)| *key == "owns")).map(|(_, values)| values.join(", "));
            let changing = if changes == 1 && total == 1 {
                t!(lang, "its only spec changes", "cambia su única spec").to_owned()
            } else if changes == 1 {
                tf!(lang, "{changes} of its {total} specs change", "cambia {changes} de sus {total} specs")
            } else {
                tf!(lang, "{changes} of its {total} specs change", "cambian {changes} de sus {total} specs")
            };
            let detail = [owns, Some(changing)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            MapLine { text: id.clone(), detail: Some(detail), mark: None, state: None, node: Some(format!("component:{id}")) }
        }).collect();
        if !lines.is_empty() {
            node.blocks.push(MapBlock::Lines { label: Some(t!(lang, "Components it touches", "Componentes que toca").into()), lines });
        }
        let edges: Vec<Dependency> = components.iter().flat_map(|id| self.component_dependencies(id)).collect();
        if !edges.is_empty() {
            node.blocks.push(MapBlock::Diagram { title: t!(lang, "Dependencies", "Dependencias").into(), code: flowchart(&edges, components), mark: None, origin: None, list: vec![] });
        }
        if let Some(edit) = self.editor() {
            if self.origin.level.is_some() {
                node.actions = self.level_action(edit);
            }
        }
        self.push(node);
    }

    fn component_dependencies(&self, id: &str) -> Vec<Dependency> {
        let Some(kept) = self.origin.kept.get(id) else { return vec![] };
        let changes = &self.origin.changes;
        let before = changes.files.contains_key(&kept.path).then(|| changes.before.get(&kept.path)).flatten().map(|before| before.as_ref().and_then(SpecContent::text).map(dependencies).unwrap_or_default());
        dependency_edges(id, before.as_deref(), &dependencies(&kept.boundary))
    }

    fn component_total(&self, id: &str, touched: &[Touched]) -> usize {
        let changed = touched.iter().filter(|spec| spec.component == id).count();
        self.origin.kept.get(id).map_or(changed, |kept| changed + kept.specs.len() + kept.more)
    }

    fn component_node(&mut self, id: &str, touched: &[Touched], decisions: &[(String, DecisionSheet)], prose: &[Prose]) {
        let lang = self.lang;
        let kept = self.origin.kept.get(id);
        let mine: Vec<&Touched> = touched.iter().filter(|spec| spec.component == id).collect();
        let mut node = self.node(format!("component:{id}"), Some("components"), MapKind::Component, id);
        node.open = true;
        let total = self.component_total(id, touched);
        node.note = Some(tf!(lang, "{n} of {total} specs", "{n} de {total} specs", n = mine.len()));
        let counts = tally(mine.iter().flat_map(|spec| spec.sheet.all_scenarios()));
        if self.origin.delivered.is_some() {
            node.state = worst_state(&counts, lang);
            let words = standing_words(&counts, lang);
            if !words.is_empty() {
                node.note = Some(words.join(" · "));
            }
        }
        match kept {
            None => node.blocks.push(MapBlock::Notice { text: t!(lang, "This task did not keep this component's boundary", "Esta tarea no guardó la frontera de este componente").into(), tone: Tone::Info, link: None }),
            Some(kept) => {
                let before = self.origin.changes.before.get(&kept.path).and_then(Option::as_ref).and_then(SpecContent::text);
                let boundary_changed = self.origin.changes.files.contains_key(&kept.path) && before != Some(kept.boundary.as_str());
                let was: BTreeMap<&str, Vec<String>> = before.map(boundary_value).unwrap_or_default().into_iter().collect();
                let mut facts = vec![];
                for (key, values) in boundary_value(&kept.boundary) {
                    let old = was.get(key).cloned().unwrap_or_default();
                    let (added, same): (Vec<String>, Vec<String>) = values.iter().cloned().partition(|value| boundary_changed && before.is_some() && !old.contains(value));
                    let show = |value: String| if key == "suites" { value.replacen(": ", " · ", 1) } else { value };
                    let label = boundary_label(key, lang);
                    if !same.is_empty() {
                        facts.push(MapFact { label: label.into(), value: same.into_iter().map(show).collect::<Vec<_>>().join(", "), mark: None, node: None });
                    }
                    if !added.is_empty() {
                        facts.push(MapFact { label: label.into(), value: added.into_iter().map(show).collect::<Vec<_>>().join(", "), mark: Some(MapMark::of(SheetChange::New, t!(lang, "added", "añadido"))), node: None });
                    }
                }
                node.blocks.push(MapBlock::Facts { items: facts });
                node.blocks.push(MapBlock::Text {
                    text: if boundary_changed { t!(lang, "boundary changed", "frontera cambiada").into() } else { t!(lang, "boundary unchanged", "frontera sin cambios").into() },
                    mark: Some(changed(if boundary_changed { SheetChange::Changed } else { SheetChange::Unchanged }, lang, true)),
                });
                let edges = self.component_dependencies(id);
                if !edges.is_empty() {
                    node.blocks.push(MapBlock::Diagram { title: t!(lang, "Dependencies", "Dependencias").into(), code: flowchart(&edges, &BTreeSet::new()), mark: None, origin: None, list: vec![] });
                }
            }
        }
        let mut lines: Vec<MapLine> = mine.iter().map(|spec| {
            let scenarios = spec.sheet.all_scenarios().count();
            MapLine {
                text: spec.sheet.title.clone(),
                detail: Some(count(scenarios, t!(lang, "scenario", "escenario"), t!(lang, "scenarios", "escenarios"))),
                mark: spec.sheet.mark.as_ref().map(symbol_mark),
                state: self.origin.delivered.and_then(|_| worst_state(&tally(spec.sheet.all_scenarios()), lang)),
                node: Some(format!("spec:{}", spec.sheet.spec)),
            }
        }).collect();
        if let Some(kept) = kept {
            for other in &kept.specs {
                lines.push(MapLine {
                    text: other.title.clone(),
                    detail: Some(count(other.scenarios, t!(lang, "scenario", "escenario"), t!(lang, "scenarios", "escenarios"))),
                    mark: Some(changed(SheetChange::Unchanged, lang, true)),
                    state: None,
                    node: None,
                });
            }
            if kept.more > 0 {
                lines.push(MapLine { text: tf!(lang, "and {n} more specs", "y {n} specs más", n = kept.more), detail: None, mark: None, state: None, node: None });
            }
        }
        if !lines.is_empty() {
            node.blocks.push(MapBlock::Lines { label: Some(t!(lang, "Specs", "Specs").into()), lines });
        }
        node.actions = self.add_action(t!(lang, "A spec", "Una spec"), "spec:new");
        self.push(node);
        let mut specs: Vec<&Touched> = mine;
        if self.origin.delivered.is_some() {
            specs.sort_by_key(|spec| *tally(spec.sheet.all_scenarios()).keys().next().unwrap_or(&Standing::Validated));
        }
        for spec in specs {
            self.spec_node(id, spec, decisions, prose);
        }
    }

    fn spec_node(&mut self, component: &str, spec: &Touched, decisions: &[(String, DecisionSheet)], prose: &[Prose]) {
        let lang = self.lang;
        let sheet = &spec.sheet;
        let id = format!("spec:{}", sheet.spec);
        let mut node = self.node(id.clone(), Some(&format!("component:{component}")), MapKind::Spec, sheet.title.clone());
        node.mark = sheet.mark.as_ref().map(symbol_mark);
        let scenarios: Vec<&SheetScenario> = sheet.all_scenarios().collect();
        let counts = tally(scenarios.iter().copied());
        node.note = Some(count(scenarios.len(), t!(lang, "scenario", "escenario"), t!(lang, "scenarios", "escenarios")));
        if self.origin.delivered.is_some() {
            node.state = worst_state(&counts, lang);
            node.open = counts.contains_key(&Standing::NotValidated) || counts.contains_key(&Standing::Unavailable);
            let words = standing_words(&counts, lang);
            if !words.is_empty() {
                node.note = Some(words.join(" · "));
            }
        }
        node.blocks.push(MapBlock::Facts { items: vec![MapFact { label: t!(lang, "Spec", "Spec").into(), value: sheet.spec.clone(), mark: None, node: None }] });
        if !sheet.explanation.is_empty() {
            node.blocks.push(MapBlock::Text { text: sheet.explanation.clone(), mark: None });
        }
        if let Some(cited) = &sheet.decisions {
            let lines = cited.items.iter().map(|item| {
                let found = decisions.iter().find(|(_, decision)| decision.title == item.title);
                MapLine {
                    text: item.title.clone(),
                    detail: found.map(|(_, decision)| decision.status.clone()),
                    mark: None,
                    state: None,
                    node: found.map(|(_, decision)| format!("decision:{}", decision.decision)),
                }
            }).collect();
            node.blocks.push(MapBlock::Lines { label: Some(cited.label.clone()), lines });
        }
        let explaining: Vec<MapLine> = prose.iter().filter(|section| section.explains.contains(&sheet.spec)).map(|section| MapLine {
            text: section.title.clone(), detail: None, mark: Some(section.mark.clone()), state: None, node: Some(format!("reference:{}", section.id)),
        }).collect();
        if !explaining.is_empty() {
            node.blocks.push(MapBlock::Lines { label: Some(t!(lang, "Explained in", "Se explica en").into()), lines: explaining });
        }
        let spec_new = sheet.mark.as_ref().is_some_and(|mark| mark.change == SheetChange::New);
        node.blocks.extend(part_blocks(&sheet.parts, spec_new, lang));
        let mut lines: Vec<(Option<Standing>, MapLine)> = scenarios.iter().map(|scenario| {
            let mockups = scenario.parts.iter().filter(|part| part.kind == SheetPartKind::Mockup).count();
            let mut detail = scenario.kind.clone();
            if mockups > 0 {
                detail = format!("{detail} · {}", count(mockups, "mockup", "mockups"));
            }
            (standing(scenario), MapLine {
                text: scenario.title.clone(),
                detail: Some(detail),
                mark: scenario.mark.as_ref().map(symbol_mark).or_else(|| Some(changed(SheetChange::Unchanged, lang, false))),
                state: scenario.result.as_ref().map(|result| result.state.clone()),
                node: Some(format!("scenario:{}", scenario.id)),
            })
        }).collect();
        if self.origin.delivered.is_some() {
            lines.sort_by_key(|(standing, _)| *standing);
        }
        node.blocks.push(MapBlock::Lines { label: Some(t!(lang, "Scenarios", "Escenarios").into()), lines: lines.into_iter().map(|(_, line)| line).collect() });
        node.diff = self.origin.changes.files.iter().find(|(path, _)| **path == spec.path)
            .and_then(|(path, after)| spec_diff::diff(self.origin.changes.before.get(path).and_then(Option::as_ref).and_then(SpecContent::text), after.as_ref().and_then(SpecContent::text), lang));
        node.actions = self.spec_actions(spec);
        self.push(node);
        for scenario in scenarios {
            self.scenario_node(&id, spec, scenario);
        }
    }

    fn scenario_node(&mut self, parent_id: &str, spec: &Touched, scenario: &SheetScenario) {
        let lang = self.lang;
        let sheet = &spec.sheet;
        let mut node = self.node(format!("scenario:{}", scenario.id), Some(parent_id), MapKind::Scenario, scenario.title.clone());
        node.mark = scenario.mark.as_ref().map(symbol_mark).or_else(|| Some(changed(SheetChange::Unchanged, lang, false)));
        node.state = scenario.result.as_ref().map(|result| result.state.clone());
        node.blocks.push(MapBlock::Facts { items: vec![
            MapFact { label: t!(lang, "Kind", "Tipo").into(), value: scenario.kind.clone(), mark: None, node: None },
            MapFact { label: t!(lang, "In the spec", "En la spec").into(), value: sheet.title.clone(), mark: None, node: Some(parent_id.to_owned()) },
        ] });
        node.blocks.push(MapBlock::Steps { lanes: scenario.lanes.iter().map(|lane| MapLane {
            kind: lane.kind,
            label: lane.label.clone(),
            steps: lane.steps.iter().map(|step| MapStep { text: step.text.clone(), mark: step.mark.as_ref().map(symbol_mark), table: step.table.clone() }).collect(),
            before: None,
        }).collect() });
        if let Some(examples) = &scenario.examples {
            let mut rows = examples.rows.iter().map(|row| format!("| {} |", row.join(" | ")));
            let header = rows.next().unwrap_or_default();
            let rule = format!("|{}", " --- |".repeat(examples.rows.first().map_or(1, Vec::len)));
            node.blocks.push(MapBlock::Text { text: format!("**{}**\n\n{header}\n{rule}\n{}", examples.label, rows.collect::<Vec<_>>().join("\n")), mark: None });
        }
        let spec_new = sheet.mark.as_ref().is_some_and(|mark| mark.change == SheetChange::New);
        node.blocks.extend(part_blocks(&scenario.parts, spec_new, lang));
        if let Some(result) = &scenario.result {
            node.blocks.push(MapBlock::Result { result: result.clone() });
        }
        node.actions = self.scenario_actions(spec, scenario);
        self.push(node);
    }

    fn decision_node(&mut self, path: &str, sheet: &DecisionSheet) {
        let lang = self.lang;
        let mut node = self.node(format!("decision:{}", sheet.decision), Some("decisions"), MapKind::Decision, sheet.title.clone());
        node.mark = sheet.mark.as_ref().map(symbol_mark);
        node.note = Some(sheet.status.clone());
        node.blocks.push(MapBlock::Facts { items: vec![
            MapFact { label: t!(lang, "Decision", "Decisión").into(), value: sheet.decision.clone(), mark: None, node: None },
            MapFact { label: t!(lang, "Status", "Estado").into(), value: sheet.status.clone(), mark: None, node: None },
        ] });
        for section in &sheet.sections {
            node.blocks.push(MapBlock::Text { text: format!("**{}**\n\n{}", section.label, section.text), mark: None });
        }
        node.actions = self.decision_actions(path, sheet);
        self.push(node);
    }

    fn reference_node(&mut self, section: &Prose, touched: &[Touched]) {
        let lang = self.lang;
        let mut node = self.node(format!("reference:{}", section.id), Some("reference"), MapKind::Reference, section.title.clone());
        node.mark = Some(section.mark.clone());
        node.blocks.push(MapBlock::Text { text: section.text.clone(), mark: Some(section.mark.clone()) });
        let lines: Vec<MapLine> = section.explains.iter().filter_map(|target| {
            let spec = touched.iter().find(|spec| spec.sheet.spec == *target)?;
            Some(MapLine { text: spec.sheet.title.clone(), detail: None, mark: spec.sheet.mark.as_ref().map(symbol_mark), state: None, node: Some(format!("spec:{}", spec.sheet.spec)) })
        }).collect();
        if !lines.is_empty() {
            node.blocks.push(MapBlock::Lines { label: Some(t!(lang, "Explains", "Explica").into()), lines });
        }
        self.push(node);
    }

    fn action(&self, edit: &Edit<'_>, extra: &str, label: &str, key: &str, style: Style) -> Option<Action> {
        let mut action = common::action(Verb::SpecEdit, &edit.task.id.0, edit.draft.revision, label, style)?;
        action.id = ActionId::new(Verb::SpecEdit, &edit.task.id.0, edit.draft.revision, Some(extra.to_owned())).ok()?.to_string();
        action.key = Some(key.into());
        Some(action)
    }

    fn menu(&self, label: &str, key: &str, choices: Vec<(String, Link)>) -> Vec<Action> {
        let Some(_) = self.editor() else { return vec![] };
        if choices.is_empty() {
            return vec![];
        }
        let mut action = common::view_link("", label);
        action.key = Some(key.into());
        action.link = None;
        action.presentation = Presentation::Menu;
        action.options = choices.into_iter().enumerate().map(|(n, (label, link))| ActionOption {
            id: format!("choice-{n}"), label, description: None, style: Style::Plain, input: super::Input::None, key: None, link: Some(link),
            then: None,
        }).collect();
        vec![action]
    }

    fn view(&self, tail: &str) -> Link {
        Link::View { key: format!("{}:{tail}", self.editor().map(|edit| edit.editor.as_str()).unwrap_or_default()) }
    }

    fn add_action(&self, label: &str, tail: &str) -> Vec<Action> {
        self.menu(t!(self.lang, "Add", "Añadir"), "a", vec![(label.into(), self.view(tail))])
    }

    fn add_decision(&self) -> Vec<Action> {
        match self.editor() {
            Some(edit) if edit.draft.check.dirs.decisions.is_some() => self.add_action(t!(self.lang, "A decision", "Una decisión"), "decision:new"),
            _ => vec![],
        }
    }

    fn level_action(&self, edit: &Edit<'_>) -> Vec<Action> {
        let lang = self.lang;
        let Some(mut action) = self.action(edit, "level", t!(lang, "Change the level", "Cambiar el nivel"), "N", Style::Secondary) else { return vec![] };
        action.presentation = Presentation::Menu;
        action.options = level_options(self.origin.level, lang);
        vec![action]
    }

    fn take_out(&self, extra: &str, title: &str) -> Option<Action> {
        let edit = self.editor()?;
        let lang = self.lang;
        let mut action = self.action(edit, extra, t!(lang, "Take out of the plan", "Quitar del plan"), "x", Style::Destructive)?;
        action.confirm = Some(Confirm {
            title: tf!(lang, "Take “{title}” out of the plan?", "¿Quitar “{title}” del plan?"),
            message: t!(lang, "It leaves the specs you approve with this plan. You can add it again while the plan waits.",
                "Deja de estar en las specs que apruebas con este plan. Puedes volver a añadirlo mientras el plan espera.").into(),
            button: t!(lang, "Take out", "Quitar").into(),
            cancel: None,
        });
        Some(action)
    }

    fn edit_choices(&self, first: (&str, Option<Link>), parts: &[SheetPart]) -> Vec<Action> {
        let Some(link) = first.1 else { return vec![] };
        let mut choices = vec![(first.0.to_owned(), link)];
        choices.extend(parts.iter().filter_map(|part| Some((part.title.clone(), part.edit.clone()?))));
        let lang = self.lang;
        if choices.len() == 1 {
            let mut action = common::view_link("", t!(lang, "Edit", "Editar"));
            let (_, link) = choices.remove(0);
            action.link = Some(link);
            action.key = Some("e".into());
            return vec![action];
        }
        self.menu(t!(lang, "Edit", "Editar"), "e", choices)
    }

    fn spec_actions(&self, spec: &Touched) -> Vec<Action> {
        if self.editor().is_none() {
            return vec![];
        }
        let lang = self.lang;
        let sheet = &spec.sheet;
        let mut actions = self.edit_choices((t!(lang, "The spec", "La spec"), sheet.edit.clone()), &sheet.parts);
        let kinds = [t!(lang, "A scenario", "Un escenario"), t!(lang, "A diagram", "Un diagrama"), t!(lang, "A mockup", "Un mockup")];
        let choices: Vec<(String, Link)> = sheet.add.iter().zip(kinds).filter_map(|(reference, label): (&SheetReference, &str)| Some((label.to_owned(), reference.link.clone()?))).collect();
        actions.extend(self.menu(t!(lang, "Add", "Añadir"), "a", choices));
        actions.extend(self.take_out(&format!("rmspec-{}", specs::handle(&spec.path)), &sheet.title));
        actions
    }

    fn scenario_actions(&self, spec: &Touched, scenario: &SheetScenario) -> Vec<Action> {
        let Some(_) = self.editor() else { return vec![] };
        let lang = self.lang;
        let mut actions = self.edit_choices((t!(lang, "The scenario", "El escenario"), scenario.edit.clone()), &scenario.parts);
        let kinds = [t!(lang, "A diagram", "Un diagrama"), t!(lang, "A mockup", "Un mockup")];
        let choices: Vec<(String, Link)> = scenario.add.iter().zip(kinds).filter_map(|(reference, label): (&SheetReference, &str)| Some((label.to_owned(), reference.link.clone()?))).collect();
        actions.extend(self.menu(t!(lang, "Add", "Añadir"), "a", choices));
        let raw = scenario.id.rsplit('/').next().unwrap_or_default();
        actions.extend(self.take_out(&format!("rmsc-{}", specs::scenario_handle(&spec.path, raw)), &scenario.title));
        actions
    }

    fn decision_actions(&self, path: &str, sheet: &DecisionSheet) -> Vec<Action> {
        let Some(_) = self.editor() else { return vec![] };
        let mut actions = vec![];
        if let Some(link) = sheet.edit.clone() {
            let mut edit = common::view_link("", t!(self.lang, "Edit", "Editar"));
            edit.link = Some(link);
            edit.key = Some("e".into());
            actions.push(edit);
        }
        actions.extend(self.take_out(&format!("rmdec-{}", specs::handle(path)), &sheet.title));
        actions
    }
}

fn part_blocks(parts: &[SheetPart], spec_new: bool, lang: Lang) -> Vec<MapBlock> {
    parts.iter().filter_map(|part| {
        let mark = part.mark.as_ref().map(symbol_mark).or_else(|| spec_new.then(|| changed(SheetChange::New, lang, false)));
        match (&part.code, part.kind) {
            (Some(code), SheetPartKind::Diagram) => Some(MapBlock::Diagram { title: part.title.clone(), code: code.clone(), mark, origin: None, list: vec![] }),
            (_, SheetPartKind::Mockup) => Some(MapBlock::Mockup { part: part.clone() }),
            _ => None,
        }
    }).collect()
}

pub(super) fn item(map: SpecMap) -> super::Item {
    super::Item::SpecMap(Box::new(map))
}
