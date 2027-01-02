// implements: task-specs-screen
//! The user's edit of the specs on the screens: the line that says one waits, the commands of the
//! map's nodes and the preview of what the edit changes. The domain keeps the edit and Alondra read
//! it when it was saved; this only shows it.
use super::{
    action_id::{ActionId, Verb},
    common, probata_map, spec_diff,
    text::{t, tf},
    Action, ActionBar, ActionOption, BuildError, Confirm, Icon, Input, Item, Lang, Link, LocalLink, MapBlock, MapKind, MapNode, Notice,
    Presentation, RenderContext, Section, SpecMap, Style, Tone, View,
};
use alondra_domain_model::specs::{self, handle, UserSpecEdit};
use alondra_domain_model::{Hold, Interaction, InteractionPayload, KeptMap, ProbataMap, Scope, SpecEditBlock, Task, TaskId};
use alondra_spec_help::words;
use alondra_view_model::spec_editor::preview_key;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use alondra_view_model::{MapPlace, MAP_BYTES, SHORTENED_TARGET, SHORTENED_TITLE};

fn edit_action(task: &Task, verb: Verb, extra: Option<String>, label: &str, key: Option<&str>, style: Style) -> Option<Action> {
    let revision = task.specs.edit.as_ref().map_or(0, |edit| edit.version);
    let mut action = common::action(verb, &task.id.0, revision, label, style)?;
    action.id = ActionId::new(verb, &task.id.0, revision, extra).ok()?.to_string();
    action.key = key.map(str::to_owned);
    Some(action)
}

fn waiting_line(edit: &UserSpecEdit, lang: Lang) -> String {
    match edit.files.len() {
        1 => t!(lang, "You have an unapplied edit of the specs (1 file)", "Tienes una edición de las specs sin aplicar (1 fichero)").into(),
        n => tf!(lang, "You have an unapplied edit of the specs ({n} files)", "Tienes una edición de las specs sin aplicar ({n} ficheros)"),
    }
}

fn view_edit(task: &Task, lang: Lang) -> Action {
    let mut action = common::view_link(&preview_key(&task.id.0), t!(lang, "View your edit", "Ver tu edición"));
    action.key = Some("v".into());
    action
}

fn discard(task: &Task, label: &str, key: Option<&str>, lang: Lang) -> Option<Action> {
    let n = task.specs.edit.as_ref()?.files.len();
    let mut action = edit_action(task, Verb::SpecDiscard, None, label, key, Style::Destructive)?;
    action.confirm = Some(Confirm {
        title: match n {
            1 => t!(lang, "Discard your edit of 1 file? It cannot be recovered.", "¿Descartar tu edición de 1 fichero? No se puede recuperar.").into(),
            _ => tf!(lang, "Discard your edit of {n} files? It cannot be recovered.", "¿Descartar tu edición de {n} ficheros? No se puede recuperar."),
        },
        message: String::new(),
        button: t!(lang, "Discard", "Descartar").into(),
        cancel: None,
    });
    Some(action)
}

fn discard_the_edit(task: &Task, lang: Lang) -> Option<Action> {
    discard(task, t!(lang, "Discard the edit", "Descartar la edición"), None, lang)
}

/// The section of a plan's card or a final delivery's card while an edit waits.
pub(super) fn card_section(interaction: &Interaction, context: &RenderContext<'_>) -> Option<Section> {
    let Scope::Task { task_id } = &interaction.scope else { return None };
    let task = context.domain.tasks.get(task_id)?;
    let edit = task.specs.edit.as_ref()?;
    let plan = context.domain.holds.get(&interaction.id) == Some(&Hold::Plan)
        && matches!(interaction.payload, InteractionPayload::Question { answer: None, .. });
    let delivery = task.final_presentation.as_ref() == Some(&interaction.id) && waits(interaction);
    if !plan && !delivery {
        return None;
    }
    let lang = context.lang;
    let actions = std::iter::once(view_edit(task, lang)).chain(discard_the_edit(task, lang)).collect();
    Some(common::section("spec_edit", None, vec![
        Item::Notice(Notice { text: waiting_line(edit, lang), tone: Tone::Warning, action: None }),
        Item::Actions(ActionBar { actions }),
    ]))
}

fn waits(interaction: &Interaction) -> bool {
    !interaction.withdrawn && matches!(&interaction.payload, InteractionPayload::Delivery { acceptance, .. } if !acceptance.as_ref().is_some_and(|acceptance| acceptance.valid))
}

/// The line of the map of the specs of a task with an edit that waits.
pub(super) fn say_on_map(task: &Task, map: &mut SpecMap, lang: Lang) {
    let Some(edit) = &task.specs.edit else { return };
    if let Some(summary) = map.nodes.iter_mut().find(|node| node.kind == MapKind::Summary) {
        summary.blocks.insert(0, MapBlock::Notice { text: waiting_line(edit, lang), tone: Tone::Warning, link: None });
    }
    map.actions.push(view_edit(task, lang));
    map.actions.extend(discard_the_edit(task, lang));
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// The line of the text of the edit that gives `title` to a feature, rule or scenario, when the
/// edit holds `path`; else the line Probata gave.
fn line_of(task: &Task, path: &str, title: &str, read: u32) -> u32 {
    let edited = task.specs.edit.as_ref().and_then(|edit| edit.files.get(path)).filter(|file| !file.removed);
    let found = edited.and_then(|file| file.text.lines().position(|line| {
        ["Feature:", "Rule:", "Scenario:", "Scenario Outline:"].iter().any(|keyword| line.trim().strip_prefix(keyword).is_some_and(|rest| rest.trim() == title))
    }));
    found.map_or(read, |line| line as u32 + 1)
}

/// The line of the table of the state machine `id`, in the text of the edit when it holds `path`.
fn table_of(task: &Task, path: &str, id: &str, read: u32) -> u32 {
    let edited = task.specs.edit.as_ref().and_then(|edit| edit.files.get(path)).filter(|file| !file.removed);
    let table = format!("[machine.{id}]");
    edited.and_then(|file| file.text.lines().position(|line| line.trim() == table)).map_or(read, |line| line as u32 + 1)
}

/// The files of a component the change touches: what declares it and its decisions.
fn files_of<'a>(map: &'a ProbataMap, component: &str) -> BTreeSet<&'a str> {
    let declared = map.views["components"].as_array().into_iter().flatten().filter(|found| found["id"] == component)
        .flat_map(|found| found["files"].as_array().into_iter().flatten().filter_map(Value::as_str));
    let decisions = map.decisions().filter(|decision| decision["component"] == component).filter_map(|decision| decision["source"]["file"].as_str());
    declared.chain(decisions).collect()
}

/// What a node of the map is, as its commands see it.
struct Target {
    /// The file and line the editor opens on.
    place: Option<(String, u32)>,
    title: String,
    adds: Vec<(&'static str, &'static str)>,
    rename: bool,
    /// The question to take it out.
    out: Option<String>,
    replace: bool,
}

fn target(task: &Task, map: &ProbataMap, node: &MapNode, lang: Lang) -> Option<Target> {
    let mut found = Target { place: None, title: node.title.clone(), adds: vec![], rename: false, out: None, replace: false };
    let question = |title: &str| take_out_question(title, lang);
    let id = node.id.split_once(':').map_or("", |(_, id)| id);
    match node.kind {
        MapKind::Group if node.id == "components" => found.adds = vec![("component", t!(lang, "A component", "Un componente"))],
        MapKind::Component => {
            let files = files_of(map, id);
            let rest = map.rest.iter().find(|component| component.id == id);
            let first = files.iter().find(|file| file.ends_with(".feature")).or_else(|| files.iter().next()).map(|file| (*file).to_owned())
                .or_else(|| rest.and_then(|component| component.specs.first()).map(|spec| spec.path.clone()).filter(|path| !path.is_empty()));
            found.place = first.map(|path| (path, 1));
            found.adds = component_choices(lang).to_vec();
            found.rename = true;
            found.out = Some(match files.len() {
                0 => tf!(lang, "Take “{id}” and its files out of the specs?", "¿Quitar «{id}» y sus ficheros de las specs?"),
                1 => tf!(lang, "Take “{id}” and its file out of the specs?", "¿Quitar «{id}» y su fichero de las specs?"),
                n => tf!(lang, "Take “{id}” and its {n} files out of the specs?", "¿Quitar «{id}» y sus {n} ficheros de las specs?"),
            });
        }
        MapKind::Spec | MapKind::Scenario => {
            let rule = map.rules().find(|rule| rule["ref"] == id);
            found.place = match rule {
                Some(rule) => rule["source"]["file"].as_str().map(|path| {
                    let read = rule["source"]["line"].as_u64().unwrap_or(1) as u32;
                    (path.to_owned(), line_of(task, path, text(&rule["title"]), read))
                }),
                None => map.rest.iter().flat_map(|component| &component.specs).find(|spec| spec.id == id && !spec.path.is_empty())
                    .map(|spec| (spec.path.clone(), line_of(task, &spec.path, &spec.title, 1))),
            };
            if node.kind == MapKind::Spec {
                found.adds = vec![scenario_choice(lang)];
            }
            found.rename = true;
            found.out = Some(question(&node.title));
        }
        MapKind::Decision => {
            let decision = map.decisions().find(|decision| decision["ref"] == id)?;
            found.place = decision["source"]["file"].as_str().map(|path| (path.to_owned(), 1));
            if decision["change"] == "new" {
                found.rename = true;
                found.out = Some(question(&node.title));
            } else {
                found.replace = true;
            }
        }
        MapKind::Machine => {
            let machine = map.machines().find(|machine| machine["ref"] == id && machine["change"] != "removed")?;
            found.place = machine["source"]["file"].as_str().map(|path| {
                let read = machine["source"]["line"].as_u64().unwrap_or(1) as u32;
                (path.to_owned(), table_of(task, path, text(&machine["id"]), read))
            });
        }
        MapKind::File => found.place = Some((id.to_owned(), 1)),
        _ => return None,
    }
    Some(found)
}

fn title_input(lang: Lang) -> Input {
    Input::Text { placeholder: t!(lang, "Title", "Título").into(), required: true, multiline: false, secret: false }
}

/// Puts on each node of a map what edits the file it comes from.
/// The nodes a large map `shortened`, and the files, keep only where they are: the map holds their
/// commands once, for whichever of them is selected.
pub(super) fn commands(task: &Task, map: &ProbataMap, nodes: &mut [MapNode], map_actions: &mut Vec<Action>, shortened: &BTreeSet<String>, lang: Lang) {
    if !shortened.is_empty() {
        map_actions.extend(shared_commands(task, lang));
    }
    let mut places: HashMap<String, String> = HashMap::new();
    for node in nodes.iter_mut() {
        let Some(found) = target(task, map, node, lang) else { continue };
        if shortened.contains(&node.id) {
            let (path, line) = found.place.unwrap_or_default();
            let above = node.parent.as_ref().and_then(|parent| places.get(parent));
            let same = !path.is_empty() && above == Some(&path);
            places.insert(node.id.clone(), path.clone());
            node.shortened = Some(MapPlace { path: if same { String::new() } else { path }, line });
            continue;
        }
        let at = handle(&node.id);
        let extra = |op: &str| Some(format!("{op}-{at}"));
        let mut actions = vec![];
        if let Some((path, line)) = found.place {
            actions.push(open_editor(task, path, line, lang));
        }
        if !found.adds.is_empty()
            && let Some(add) = add_command(task, extra("add"), &found.adds, lang)
        {
            actions.push(add);
        }
        if found.rename
            && let Some(rename) = rename_command(task, extra("rename"), lang)
        {
            actions.push(rename);
        }
        if let Some(question) = found.out
            && let Some(out) = take_out_command(task, extra("out"), question, lang)
        {
            actions.push(out);
        }
        if found.replace
            && let Some(replace) = replace_command(task, extra("replace"), &found.title, lang)
        {
            actions.push(replace);
        }
        node.actions.extend(actions);
    }
}

fn open_editor(task: &Task, path: String, line: u32, lang: Lang) -> Action {
    let mut open = common::view_link("", t!(lang, "Edit", "Editar"));
    open.key = Some("e".into());
    open.link = Some(Link::Local { local: LocalLink::SpecEditor { task: task.id.0.clone(), path, line } });
    open
}

fn add_command(task: &Task, extra: Option<String>, adds: &[(&str, &str)], lang: Lang) -> Option<Action> {
    let mut add = edit_action(task, Verb::SpecText, extra, t!(lang, "Add", "Añadir"), Some("a"), Style::Secondary)?;
    add.presentation = Presentation::Menu;
    add.options = adds.iter().map(|(id, label)| ActionOption {
        id: (*id).into(), label: (*label).into(), description: None, style: Style::Plain, input: title_input(lang), key: None, link: None, then: None,
    }).collect();
    Some(add)
}

fn replace_command(task: &Task, extra: Option<String>, title: &str, lang: Lang) -> Option<Action> {
    let mut replace = edit_action(task, Verb::SpecText, extra, t!(lang, "Replace", "Sustituir"), Some("R"), Style::Secondary)?;
    replace.input = title_input(lang);
    replace.description = Some(tf!(lang, "A new decision that supersedes “{title}”", "Una decisión nueva que sustituye a «{title}»"));
    Some(replace)
}

fn rename_command(task: &Task, extra: Option<String>, lang: Lang) -> Option<Action> {
    let mut rename = edit_action(task, Verb::SpecText, extra, t!(lang, "Rename", "Renombrar"), Some("R"), Style::Secondary)?;
    rename.input = title_input(lang);
    Some(rename)
}

fn take_out_command(task: &Task, extra: Option<String>, question: String, lang: Lang) -> Option<Action> {
    let mut out = edit_action(task, Verb::SpecText, extra, t!(lang, "Take out", "Quitar"), Some("x"), Style::Destructive)?;
    out.confirm = Some(Confirm { title: question, message: String::new(), button: t!(lang, "Take out", "Quitar").into(), cancel: None });
    Some(out)
}

fn take_out_question(title: &str, lang: Lang) -> String {
    tf!(lang, "Take “{title}” out of the specs?", "¿Quitar «{title}» de las specs?")
}

fn scenario_choice(lang: Lang) -> (&'static str, &'static str) {
    ("scenario", t!(lang, "A scenario", "Un escenario"))
}

fn component_choices(lang: Lang) -> [(&'static str, &'static str); 2] {
    [("spec", t!(lang, "A spec", "Una spec")), ("decision", t!(lang, "A decision", "Una decisión"))]
}

/// The commands a large map holds once, where the client fills in the node selected and leaves out
/// what `MapKind::admits` says it does not take.
fn shared_commands(task: &Task, lang: Lang) -> impl Iterator<Item = Action> {
    let shared = |op: &str| Some(format!("{op}-{SHORTENED_TARGET}"));
    let [spec, decision] = component_choices(lang);
    std::iter::once(open_editor(task, String::new(), 0, lang))
        .chain(add_command(task, shared("add"), &[scenario_choice(lang), spec, decision], lang))
        .chain(rename_command(task, shared("rename"), lang))
        .chain(replace_command(task, shared("replace"), SHORTENED_TITLE, lang))
        .chain(take_out_command(task, shared("out"), take_out_question(SHORTENED_TITLE, lang), lang))
}

/// The files of the edit that are no longer the ones it started from, as far as the task's state
/// says what its specs hold of them.
fn stale(task: &Task, edit: &UserSpecEdit) -> Vec<String> {
    let held = |path: &str| {
        task.specs.draft.as_ref().and_then(|draft| draft.files.get(path))
            .or_else(|| task.specs.approved.as_ref().and_then(|approved| approved.files.get(path)))
    };
    edit.files.iter().filter(|(path, file)| held(path).is_some_and(|content| {
        specs::fingerprint(content.as_ref()) != file.from
    })).map(|(path, _)| path.clone()).collect()
}

/// Why the edit cannot be applied now, and the card to answer first when one holds it.
fn blocked(task: &Task, edit: &UserSpecEdit, context: &RenderContext<'_>) -> Option<(String, Option<String>)> {
    let lang = context.lang;
    let errors = edit.check.as_ref().map_or(0, |check| check.problems.len());
    if errors > 0 {
        return Some((match errors {
            1 => t!(lang, "Correct the error first", "Corrige antes el error").into(),
            n => tf!(lang, "Correct the {n} errors first", "Corrige antes los {n} errores"),
        }, None));
    }
    if let Some(block) = context.domain.spec_edit_block(&task.id) {
        return Some(match block {
            SpecEditBlock::ProposedChange(card) => (t!(lang, "Answer first the change of the specs the agent proposed", "Responde antes al cambio de specs que propone el agente").into(), card.map(|card| card.0)),
            SpecEditBlock::DraftingChange => (t!(lang, "The agent is preparing a change of these specs: answer it first", "El agente está preparando un cambio de estas specs: respóndelo antes").into(), None),
            SpecEditBlock::PlanChanging => (t!(lang, "The agent is changing the plan: apply your edit when the new one arrives", "El agente está cambiando el plan: aplícala cuando llegue el nuevo").into(), None),
            SpecEditBlock::Merging => (t!(lang, "A pull request of this task is being merged", "Se está haciendo merge de una PR de esta tarea").into(), None),
        });
    }
    let changed = stale(task, edit);
    (!changed.is_empty()).then(|| {
        let files = changed.join(", ");
        (tf!(lang, "{files} changed since your edit began. Your text is still saved", "{files} ha cambiado desde que empezaste. Tu texto sigue guardado"), None)
    })
}

/// Whether a map of the edit, its own or the task's specs with it in, fits no screen.
fn too_large(task: &Task, edit: &UserSpecEdit, lang: Lang) -> bool {
    edit.check.as_ref().is_some_and(|check| [&check.probata, &check.probata_joined].into_iter().flatten()
        .any(|map| super::specs::waiting_map_bytes(task, &map.read(), lang) > MAP_BYTES))
}

fn files_section(task: &Task, edit: &UserSpecEdit, lang: Lang) -> Section {
    let key = preview_key(&task.id.0);
    let items = edit.files.keys().enumerate().map(|(n, path)| {
        let mut row = common::row(&format!("file-{n}"), &key, Icon::Notice, path.clone(), None);
        row.link = Some(Link::Local { local: LocalLink::SpecEditor { task: task.id.0.clone(), path: path.clone(), line: 1 } });
        Item::Row(row)
    }).collect();
    common::section("files", Some(t!(lang, "Files", "Archivos").into()), items)
}

/// What applying does, asked before it is done.
fn question(task: &Task, context: &RenderContext<'_>) -> &'static str {
    let lang = context.lang;
    let domain = context.domain;
    if task.specs.draft.is_some() && domain.open_plan_card(&task.id).is_some() {
        return t!(lang, "Change the proposal with your edit? The plan will keep waiting for your approval.", "¿Cambiar la propuesta con tu edición? El plan seguirá esperando tu aprobación.");
    }
    if task.final_presentation.as_ref().and_then(|id| domain.interactions.get(id)).is_some_and(waits) {
        return t!(lang, "Apply your edit? The delivery is withdrawn and the work goes back to the agent.", "¿Aplicar tu edición? La entrega se retira y el trabajo vuelve al agente.");
    }
    if task.validation.exhausted.is_some() || task.validation.current().is_some_and(|round| round.state.open()) {
        return t!(lang, "Apply your edit? The validation stops and the work goes back to the agent.", "¿Aplicar tu edición? La validación se detiene y el trabajo vuelve al agente.");
    }
    t!(lang, "Apply your edit? It counts as approved and the agent will adjust the code.", "¿Aplicar tu edición? Cuenta como aprobada y el agente ajustará el código.")
}

/// The title of the element of the edit that holds the line.
fn named_at(edit: &UserSpecEdit, path: &str, line: u32) -> Option<String> {
    let file = edit.files.get(path).filter(|file| !file.removed && path.ends_with(".feature"))?;
    alondra_spec_sheet::feature::outline(&file.text).into_iter().rev().find(|(at, ..)| *at <= line).map(|(.., title)| title)
}

fn errors_section(task: &Task, edit: &UserSpecEdit, lang: Lang) -> Option<Section> {
    let problems = &edit.check.as_ref()?.problems;
    if problems.is_empty() {
        return None;
    }
    let items = problems.iter().enumerate().map(|(n, problem)| {
        let key = preview_key(&task.id.0);
        let said = words::plain(&problem.code, &problem.message, lang).unwrap_or_else(|| words::problem(&problem.code, &problem.message, lang));
        let named = named_at(edit, &problem.path, problem.line as u32);
        let place = format!("{}:{}", problem.path, problem.line);
        let (title, detail) = match named {
            Some(name) => (name, format!("{said} · {place}")),
            None => (place, said),
        };
        let mut row = common::row(&format!("error-{n}"), &key, Icon::Warning, title, Some(detail));
        row.link = Some(Link::Local { local: LocalLink::SpecEditor { task: task.id.0.clone(), path: problem.path.clone(), line: problem.line as u32 } });
        Item::Row(row)
    }).collect();
    Some(common::section("errors", Some(t!(lang, "Errors", "Errores").into()), items))
}

/// The preview of the edit of the specs of the task `id`: what it changes as a map, or the errors
/// that keep it from being read.
pub(super) fn preview(id: &str, context: &RenderContext<'_>) -> Result<View, BuildError> {
    let task = context.domain.tasks.get(&TaskId::from(id)).ok_or(BuildError::NotFound)?;
    let lang = context.lang;
    let key = preview_key(id);
    let title = tf!(lang, "Your edit of the specs of “{title}”", "Tu edición de las specs de «{title}»", title = task.title);
    let view = |sections| common::view(super::specs::EDITOR, &key, Some(title.clone()), context, sections);
    let Some(edit) = &task.specs.edit else {
        let none = t!(lang, "No edit of the specs waits", "No hay ninguna edición de las specs pendiente").into();
        return Ok(view(vec![common::section("spec_edit", None, vec![Item::Notice(Notice { text: none, tone: Tone::Info, action: None })])]));
    };
    let blocked = blocked(task, edit, context);
    let mut apply = edit_action(task, Verb::SpecText, Some("apply".into()), t!(lang, "Apply", "Aplicar"), Some("p"), Style::Primary);
    if let Some(apply) = &mut apply {
        match &blocked {
            Some((reason, _)) => {
                apply.enabled = false;
                apply.disabled_reason = Some(reason.clone());
            }
            None => apply.confirm = Some(Confirm { title: question(task, context).into(), message: String::new(), button: t!(lang, "Apply", "Aplicar").into(), cancel: None }),
        }
    }
    let actions: Vec<Action> = apply.into_iter().chain(discard(task, t!(lang, "Discard", "Descartar"), Some("X"), lang)).collect();
    let mut top = vec![];
    if let Some((reason, Some(card))) = &blocked {
        let open = common::view_link(&format!("card:{card}"), t!(lang, "Open the card", "Abrir la tarjeta"));
        top.push(Item::Notice(Notice { text: reason.clone(), tone: Tone::YourTurn, action: Some(open) }));
    }
    if too_large(task, edit, lang) {
        let text = t!(lang, "This edit is too large to be previewed: once applied, its map opens in parts", "Esta edición es demasiado grande para la vista previa: al aplicarla, su mapa se abre en partes").into();
        top.push(Item::Notice(Notice { text, tone: Tone::Info, action: None }));
        top.push(Item::Actions(ActionBar { actions }));
        return Ok(view(vec![common::section("spec_edit", None, top), files_section(task, edit, lang)]));
    }
    let read = edit.check.as_ref().filter(|check| check.problems.is_empty()).and_then(|check| check.probata.as_ref()).map(KeptMap::read);
    let Some(read) = read else {
        top.push(Item::Actions(ActionBar { actions }));
        let mut sections = vec![common::section("spec_edit", None, top)];
        sections.extend(errors_section(task, edit, lang));
        return Ok(view(sections));
    };
    let stage = t!(lang, "Your edit, not applied", "Tu edición, sin aplicar").into();
    let origin = probata_map::Origin { map: &read, stage, warning: None, summary: None, summary_actions: actions.clone(), requests: None, edit: Some(probata_map::EditOn { task, says_it_waits: false }) };
    let mut map = probata_map::build(origin, lang);
    for node in map.nodes.iter_mut().filter(|node| node.kind == MapKind::File) {
        let file = read.files.iter().find(|file| node.id.strip_prefix("file:") == Some(file.path.as_str()));
        node.diff = file.and_then(|file| spec_diff::diff(file.before.as_deref(), file.text.as_deref(), lang));
    }
    map.actions.extend(actions);
    if probata_map::bytes(&map) > MAP_BYTES {
        map.nodes.iter_mut().filter(|node| node.kind == MapKind::File).for_each(|node| node.diff = None);
    }
    let mut sections = vec![];
    if !top.is_empty() {
        sections.push(common::section("spec_edit", None, top));
    }
    sections.push(common::section("spec_map", None, vec![super::spec_map::item(map)]));
    Ok(view(sections))
}
