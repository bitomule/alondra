// implements: task-specs-screen
//! The specs of a task's plan: the section of the plan's card that shows them as specs a person
//! reads (an explanation, then the scenarios), never their raw syntax, and the screens where the
//! user adds, edits and removes them before approving the plan. Afterwards the same screen shows
//! the approved specs, read only.
use super::{
    spec_diff,
    Client,
    action_id::{ActionId, Verb},
    common,
    spec_sheet::{decision_sheet, spec_sheet, Editing, Source, Version},
    text::{t, tf},
    probata_map,
    spec_map::{self, Edit, Origin},
    spec_requests::Requests,
    Action, ActionOption, ActionBar, BuildError, Confirm, Field, FieldKind, Form, Icon, Input, Item, Lang, Markdown, Notice, Only, Presentation, RenderContext, Section, SheetPartKind, SpecSheet, Style, Tone, View,
};
use alondra_domain_model::specs::{self, AmendmentState, ApprovedSpecs, SpecContent, SpecDirs, SpecDraft, SpecFileKind, SpecFiles, SpecLevel, SpecMode};
use std::collections::{BTreeMap, BTreeSet};
use alondra_domain_model::spec_card::SpecCard;
use alondra_domain_model::spec_summary::SpecSummary;
use alondra_domain_model::{Hold, Interaction, InteractionId, InteractionPayload, KeptMap, ProbataMap, Scope, Task, TaskId};
use alondra_domain_model::specs::engine;
use serde_json::json;

pub(super) const EDITOR: &str = "task_specs";

/// The task whose plan this card is, while the card waits for the user.
fn plan_task<'a>(interaction: &Interaction, context: &'a RenderContext<'_>) -> Option<&'a Task> {
    if context.domain.holds.get(&interaction.id) != Some(&Hold::Plan) {
        return None;
    }
    let Scope::Task { task_id } = &interaction.scope else { return None };
    context.domain.tasks.get(task_id)
}

fn level_text(level: SpecLevel, context: &RenderContext<'_>) -> &'static str {
    match level {
        SpecLevel::None => t!(context.lang, "No new specs: the change does not alter behaviour", "Sin specs nuevas: el cambio no altera el comportamiento"),
        SpecLevel::Light => t!(context.lang, "Light: up to 5 scenarios and low risk", "Ligero: hasta 5 escenarios y riesgo bajo"),
        SpecLevel::Full => t!(context.lang, "Full: a new boundary, or a risk of concurrency, security or stored data", "Completo: frontera nueva, o riesgo de concurrencia, seguridad o datos guardados"),
    }
}

fn status_word(before: Option<&Option<SpecContent>>, after: &Option<SpecContent>, lang: Lang) -> &'static str {
    match (before.cloned().flatten(), after) {
        (None, Some(_)) => t!(lang, "new", "nueva"),
        (Some(_), None) => t!(lang, "removed", "eliminada"),
        _ => t!(lang, "changed", "cambiada"),
    }
}

/// Why the plan of `task` cannot be approved for its specs, in the reader's language.
pub(super) fn approval_block(task: &Task, context: &RenderContext<'_>) -> Option<String> {
    if let Some(problem) = &task.specs.settings {
        return Some(tf!(context.lang, "The project's alondra.toml cannot be read: {problem}", "No se puede leer el alondra.toml del proyecto: {problem}", problem = problem.located()));
    }
    let draft = task.specs.draft.as_ref()?;
    (!draft.check.clean()).then(|| tf!(context.lang, "Its specs cannot be read: {problems}", "Sus specs no se pueden leer: {problems}", problems = draft.check.summary()))
}

/// The button of a plan's card that opens the editor of its specs, while the plan waits.
pub(super) fn edit_link(interaction: &Interaction, context: &RenderContext<'_>) -> Option<Action> {
    let task = plan_task(interaction, context)?;
    task.specs.draft.as_ref().filter(|draft| !draft.files.is_empty())?;
    matches!(interaction.payload, InteractionPayload::Question { answer: None, .. })
        .then(|| common::view_link(&format!("{EDITOR}:{}", task.id), open_words(task, context)))
}

/// What opening the proposal of `task` lets the user do: the specs Probata reads are only read
/// there, and changed by asking for it on the plan's card.
fn open_words(task: &Task, context: &RenderContext<'_>) -> &'static str {
    match task.specs.draft.as_ref() {
        Some(draft) if !draft.check.dirs.probata => t!(context.lang, "Edit the specs", "Editar las specs"),
        _ => t!(context.lang, "See the specs", "Ver las specs"),
    }
}

/// The one button of a task's detail to its specs: it edits the proposal while its plan waits, and
/// otherwise shows the approved specs.
pub(super) fn task_link(task: &Task, context: &RenderContext<'_>) -> Option<Action> {
    let label = if task.specs.draft.is_some() && context.domain.open_plan_card(&task.id).is_some() {
        open_words(task, context)
    } else {
        task.specs.approved.as_ref()?;
        t!(context.lang, "See the specs", "Ver las specs")
    };
    let mut action = common::view_link(&format!("{EDITOR}:{}", task.id), label);
    action.key = Some("e".into());
    Some(action)
}

/// Why the plan on `interaction` cannot be approved for its specs, if it cannot.
pub(super) fn plan_block(interaction: &Interaction, context: &RenderContext<'_>) -> Option<String> {
    plan_task(interaction, context).and_then(|task| approval_block(task, context))
}

pub(super) fn commentable(text: String) -> Item {
    Item::Markdown(Markdown { text, truncated: false, more: None, commentable: true })
}

fn plain(text: String) -> Item {
    Item::Markdown(Markdown { text, truncated: false, more: None, commentable: false })
}

fn notice(text: String, tone: Tone) -> Item {
    Item::Notice(Notice { text, tone, action: None })
}

/// The author's summary of the specs a plan proposes.
pub(super) fn plan_summary<'a>(interaction: &Interaction, context: &'a RenderContext<'_>) -> Option<&'a SpecSummary> {
    plan_task(interaction, context)?.specs.opening()
}

/// What stands over that summary once the user edited the specs it was written for.
pub(super) fn edited_since_summary(interaction: &Interaction, context: &RenderContext<'_>) -> Option<Item> {
    let draft = plan_task(interaction, context)?.specs.draft.as_ref().filter(|draft| draft.edited)?;
    draft.summary.as_ref()?;
    Some(notice(t!(context.lang, "You edited these specs after this summary", "Has editado estas specs después de este resumen").into(), Tone::Info))
}

/// The section «Specs» of a plan's card: how much the specs change and the way to the specs
/// themselves while the plan waits.
pub(super) fn plan_section(interaction: &Interaction, context: &RenderContext<'_>) -> Option<Section> {
    let task = plan_task(interaction, context)?;
    let open = matches!(interaction.payload, InteractionPayload::Question { answer: None, .. });
    let draft = task.specs.draft.as_ref();
    let settings = task.specs.settings.as_ref();
    if draft.is_none() && settings.is_none() {
        return None;
    }
    let mut items = vec![];
    if let Some(block) = approval_block(task, context) {
        items.push(notice(tf!(context.lang, "Fix this before approving the plan. {block}", "Corrige esto antes de aprobar el plan. {block}"), Tone::Warning));
    }
    if let Some(draft) = draft {
        if draft.check.mode == SpecMode::Uncommitted {
            items.push(notice(t!(context.lang,
                "This project keeps its specs in Alondra only, never in the repository: nothing can be regenerated from them later.",
                "Este proyecto guarda sus specs solo en Alondra, nunca en el repositorio: después no se podrá regenerar nada a partir de ellas.").into(), Tone::Info));
        }
        if draft.files.is_empty() {
            items.push(plain(t!(context.lang, "This plan changes no spec.", "Este plan no cambia ninguna spec.").into()));
        } else {
            let count = match draft.check.probata.as_ref().map(KeptMap::read) {
                Some(map) => Some(draft_probata_map(task, draft, &map, false, context).summary),
                None => (!draft.check.dirs.probata).then(|| draft_map(task, draft, false, context).summary),
            };
            items.extend(count.map(plain));
            if open {
                items.push(Item::Actions(ActionBar { actions: vec![common::view_link(&format!("{EDITOR}:{}", task.id), open_words(task, context))] }));
            }
        }
    }
    Some(common::section("specs", Some("Specs".into()), items))
}

/// One set of spec changes over what the project had, as a card draws it: the plan's proposal or
/// an amendment.
pub(super) struct Changes<'a> {
    pub files: &'a SpecFiles,
    pub before: &'a SpecFiles,
    /// The cited parts the change does not touch.
    pub parts: &'a BTreeMap<String, SpecContent>,
    pub dirs: &'a SpecDirs,
    /// The title of each decision the specs may cite, by identifier.
    pub titles: BTreeMap<String, String>,
    /// Mark the steps a changed scenario adds and removes.
    pub step_marks: bool,
}

impl<'a> Changes<'a> {
    pub(super) fn of_draft(draft: &'a SpecDraft) -> Self {
        Self::new(&draft.files, &draft.check.before, &draft.check.parts, &draft.check.dirs, &draft.check.decisions)
    }

    pub(super) fn new(files: &'a SpecFiles, before: &'a SpecFiles, parts: &'a BTreeMap<String, SpecContent>, dirs: &'a SpecDirs, cited: &BTreeMap<String, String>) -> Self {
        let mut titles = cited.clone();
        titles.extend(specs::draft_decisions(files, dirs).into_iter().map(|(_, fields)| (fields.id, fields.title)));
        Self { files, before, parts, dirs, titles, step_marks: false }
    }

    fn after_part(&self, path: &str) -> Option<SpecContent> {
        match self.files.get(path) {
            Some(content) => content.clone(),
            None => self.parts.get(path).cloned(),
        }
    }

    fn before_part(&self, path: &str) -> Option<SpecContent> {
        match self.before.get(path) {
            Some(content) => content.clone(),
            None => self.parts.get(path).cloned(),
        }
    }

    /// The sheet of the spec at `path`.
    pub(super) fn sheet(&self, path: &str, editing: Option<&Editing<'_>>, lang: Lang) -> Result<SpecSheet, String> {
        let after = |part: &str| self.after_part(part);
        let before = |part: &str| self.before_part(part);
        let text = |files: &'a SpecFiles| files.get(path).and_then(Option::as_ref).and_then(SpecContent::text);
        spec_sheet(&Source {
            path,
            after: text(self.files).map(|text| Version { text, parts: &after }),
            before: text(self.before).map(|text| Version { text, parts: &before }),
            titles: &self.titles,
            step_marks: self.step_marks,
        }, editing, lang)
    }

    /// Every file of the change: specs and decisions as their sheets, boundaries as what they
    /// say, and any other file as it is written.
    pub(super) fn items(&self, editing: Option<&Editing<'_>>, lang: Lang) -> Vec<Item> {
        let mut items = vec![];
        if self.files.is_empty() {
            items.push(plain(t!(lang, "This plan changes no spec.", "Este plan no cambia ninguna spec.").into()));
        }
        let order = |path: &str| match self.dirs.kind(path) {
            Some(SpecFileKind::Spec) => 0,
            Some(SpecFileKind::Boundary) => 1,
            Some(SpecFileKind::Decision) => 2,
            Some(SpecFileKind::Reference) => 3,
            _ => 4,
        };
        let mut files: Vec<_> = self.files.iter().collect();
        files.sort_by_key(|(path, _)| (order(path), (*path).clone()));
        let mut drawn = BTreeSet::new();
        for (path, content) in files {
            let status = status_word(self.before.get(path), content, lang);
            let text = content.as_ref().and_then(SpecContent::text);
            match self.dirs.kind(path) {
                Some(SpecFileKind::Spec) => match self.sheet(path, editing, lang) {
                    Ok(sheet) => {
                        for version in [text, self.before.get(path).and_then(Option::as_ref).and_then(SpecContent::text)].into_iter().flatten() {
                            if let Ok(spec) = engine::read_spec(path, version.as_bytes()) {
                                drawn.extend(specs::citations(path, &spec));
                            }
                        }
                        items.push(Item::SpecSheet(Box::new(sheet)));
                    }
                    Err(why) => items.push(notice(why, Tone::Critical)),
                },
                Some(SpecFileKind::Decision) => {
                    let before = self.before.get(path).and_then(Option::as_ref).and_then(SpecContent::text);
                    items.extend(decision_sheet(path, text, before, editing, lang).map(|sheet| Item::DecisionSheet(Box::new(sheet))));
                }
                Some(SpecFileKind::Boundary) => {
                    items.push(commentable(format!("**{}** · `{path}` ({status})", t!(lang, "Boundary", "Frontera"))));
                    match content.as_ref().and_then(SpecContent::text).or_else(|| self.before.get(path).and_then(Option::as_ref).and_then(SpecContent::text)) {
                        Some(text) => items.push(boundary_item(text, lang)),
                        None => items.push(plain(format!("~~`{path}`~~"))),
                    }
                }
                kind => {
                    if drawn.contains(path) {
                        continue;
                    }
                    let what = match kind {
                        Some(SpecFileKind::Reference) => t!(lang, "reference", "referencia"),
                        Some(SpecFileKind::Settings) => t!(lang, "settings", "ajustes"),
                        _ => t!(lang, "file", "archivo"),
                    };
                    let body = match content {
                        Some(SpecContent::Mockup(image)) => format!("![{path}]({})", image.route()),
                        _ if self.dirs.probata => probata_text(text, self.before.get(path).and_then(Option::as_ref).and_then(SpecContent::text)),
                        Some(SpecContent::Text(text)) => fence(text),
                        None => String::new(),
                    };
                    items.push(commentable(format!("**`{path}`** ({what}, {status})\n\n{body}")));
                }
            }
        }
        items
    }
}

/// A file Probata reads as text: a new or removed one whole, a changed one by its changed lines.
fn probata_text(text: Option<&str>, before: Option<&str>) -> String {
    match (before, text) {
        (Some(before), Some(text)) if before != text => fence(&spec_diff::changed_lines(before, text)),
        _ => text.or(before).map(fence).unwrap_or_default(),
    }
}

/// A boundary as data: what it owns, what is regenerated and its suites.
fn boundary_item(text: &str, lang: Lang) -> Item {
    let facts = specs::boundary_facts(text);
    if facts.is_empty() {
        return plain(fence(text));
    }
    let label = |key: &str| match key {
        "owns" => t!(lang, "Owns", "Posee"),
        "regenerates" => t!(lang, "Regenerated", "Se regenera"),
        "inputs" => t!(lang, "Inputs", "Entradas"),
        "depends_on" => t!(lang, "Depends on", "Depende de"),
        "data" => t!(lang, "Stored data", "Datos guardados"),
        "surface" => t!(lang, "Public surface", "Superficie pública"),
        _ => t!(lang, "Suites", "Suites"),
    };
    Item::Facts(super::Facts { items: facts.into_iter().map(|(key, values)| super::Fact { kind: None, label: label(key).into(), value: values.join(", "), tone: None, link: None }).collect() })
}

fn fence(text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat((longest + 1).max(3));
    format!("{fence}\n{}\n{fence}", text.trim_end())
}

use alondra_domain_model::specs::{file_of, handle, scenario_handle, scenario_of};

fn edit_action(task: &TaskId, draft: &SpecDraft, extra: &str, label: &str, style: Style) -> Option<Action> {
    let mut action = common::action(Verb::SpecEdit, &task.0, draft.revision, label, style)?;
    action.id = ActionId::new(Verb::SpecEdit, &task.0, draft.revision, Some(extra.to_owned())).ok()?.to_string();
    Some(action)
}

pub(super) fn removal(task: &TaskId, draft: &SpecDraft, extra: &str, what: &str, context: &RenderContext<'_>) -> Option<Action> {
    let mut action = edit_action(task, draft, extra, t!(context.lang, "Remove", "Quitar"), Style::Destructive)?;
    action.confirm = Some(Confirm {
        title: tf!(context.lang, "Remove {what} from the plan?", "¿Quitar {what} del plan?"),
        message: t!(context.lang, "It leaves the specs you approve with this plan. You can add it again while the plan waits.",
            "Deja de estar en las specs que apruebas con este plan. Puedes volver a añadirlo mientras el plan espera.").into(),
        button: t!(context.lang, "Remove", "Quitar").into(),
        cancel: None,
    });
    Some(action)
}

/// The task, its proposal, and whether the user can still edit it.
fn editable<'a>(id: &str, context: &'a RenderContext<'_>) -> Result<(&'a Task, &'a SpecDraft, Option<String>), BuildError> {
    let task = context.domain.tasks.get(&TaskId::from(id)).ok_or(BuildError::NotFound)?;
    let draft = task.specs.draft.as_ref().ok_or(BuildError::NotFound)?;
    let closed = context.domain.open_plan_card(&task.id).is_none()
        .then(|| t!(context.lang, "The plan was already decided: its specs no longer change here", "El plan ya se decidió: sus specs ya no cambian aquí").to_owned());
    Ok((task, draft, closed))
}

fn guarded(mut action: Action, closed: &Option<String>) -> Action {
    if let Some(reason) = closed {
        action.enabled = false;
        action.disabled_reason = Some(reason.clone());
    }
    action
}

/// The screens of a task's proposed specs: `task_specs:<task>` lists them, and its longer keys
/// open the form of one spec, scenario, part or decision.
pub(super) fn build(tail: &str, context: &RenderContext<'_>) -> Result<View, BuildError> {
    let mut parts = tail.splitn(3, ':');
    let id = parts.next().filter(|id| !id.is_empty()).ok_or(BuildError::InvalidKey)?;
    match (parts.next(), parts.next()) {
        (None, _) => screen(id, context),
        (Some("card"), Some(card)) => card_screen(id, card, context),
        (Some("spec"), Some(h)) => spec_form(id, h, context),
        (Some("scenario"), Some(h)) => scenario_form(id, h, context),
        (Some("decision"), Some(h)) => decision_form(id, h, context),
        (Some("part"), Some(part)) => part_form(id, part, context),
        (Some("preview"), None) => super::spec_edit::preview(id, context),
        _ => Err(BuildError::InvalidKey),
    }
}

/// The editor of the proposal while its plan waits, the approved specs once it was decided, and
/// the closed editor of a proposal that was never approved.
fn screen(id: &str, context: &RenderContext<'_>) -> Result<View, BuildError> {
    let task = context.domain.tasks.get(&TaskId::from(id)).ok_or(BuildError::NotFound)?;
    match &task.specs.approved {
        Some(approved) if task.specs.draft.is_none() || context.domain.open_plan_card(&task.id).is_none() => Ok(approved_view(task, approved, context)),
        _ => editor(id, context),
    }
}

/// A notice for each change to the approved specs that waits for the user on its card.
fn pending_changes(task: &Task, context: &RenderContext<'_>) -> Vec<Item> {
    task.specs.amendments.iter()
        .filter(|amendment| amendment.state == AmendmentState::Proposed)
        .filter_map(|amendment| amendment.card.as_ref())
        .map(|card| Item::Notice(Notice {
            text: t!(context.lang, "A change to these specs waits for you", "Un cambio de estas specs te espera").into(),
            tone: Tone::YourTurn,
            action: Some(common::view_link(&format!("card:{card}"), t!(context.lang, "Open the card", "Abrir la tarjeta"))),
        }))
        .collect()
}

fn screen_title(task: &Task, context: &RenderContext<'_>) -> String {
    tf!(context.lang, "Specs of “{title}”", "Specs de «{title}»", title = task.title)
}

fn approved_view(task: &Task, approved: &ApprovedSpecs, context: &RenderContext<'_>) -> View {
    let mut sections = vec![];
    let waiting = pending_changes(task, context);
    if !waiting.is_empty() {
        sections.push(common::section("pending", None, waiting));
    }
    let changes = Changes::new(&approved.files, &approved.before, &approved.parts, &approved.dirs, &BTreeMap::new());
    let files = common::section("specs", Some("Specs".into()), changes.items(None, context.lang));
    if !approved.dirs.probata {
        sections.push(files.only(Only::NoSpecMap));
        sections.push(map_section(Drawn::Previous(approved_map(approved, context))));
    } else if let Some(map) = approved.probata.as_ref().map(KeptMap::read) {
        sections.push(files.only(Only::NoProbataMap));
        let stage = t!(context.lang, "Plan approved", "Plan aprobado").into();
        sections.push(map_section(Drawn::Probata(plain_probata_map(&map, stage, under_way(task), context))));
    } else {
        sections.push(files);
    }
    common::view(EDITOR, &format!("{EDITOR}:{}", task.id), Some(screen_title(task, context)), context, sections)
}

fn editor(id: &str, context: &RenderContext<'_>) -> Result<View, BuildError> {
    let (task, draft, closed) = editable(id, context)?;
    let lang = context.lang;
    let key = format!("{EDITOR}:{id}");
    let mut sections = vec![];
    let mut top = vec![];
    if let Some(block) = approval_block(task, context) {
        top.push(notice(block, Tone::Warning));
    }
    if let Some(reason) = &closed {
        top.push(notice(reason.clone(), Tone::Info));
    }
    top.push(plain(tf!(lang, "**Level:** {level}", "**Nivel:** {level}", level = level_text(draft.level, context))));
    let mut bar = vec![];
    if let Some(mut level) = edit_action(&task.id, draft, "level", t!(lang, "Change the level", "Cambiar el nivel"), Style::Secondary) {
        level.presentation = Presentation::Menu;
        level.key = Some("Shift+N".into());
        level.options = SpecLevel::ALL.into_iter().filter(|option| *option != draft.level).map(|option| ActionOption {
            id: option.as_str().into(), label: level_text(option, context).into(), description: None, style: Style::Plain, input: Input::None, key: None, link: None, then: None }).collect();
        bar.push(guarded(level, &closed));
    }
    let dirs = &draft.check.dirs;
    if dirs.probata {
        top.push(Item::Actions(ActionBar { actions: bar }));
        sections.push(common::section("level", Some(t!(lang, "Specs of the plan", "Specs del plan").into()), top));
        sections.push(common::section("specs", Some("Specs".into()), Changes::of_draft(draft).items(None, lang)));
        if let Some(map) = draft.check.probata.as_ref().map(KeptMap::read) {
            sections.iter_mut().for_each(|section| section.only = Some(Only::NoProbataMap));
            if let Some(reason) = &closed {
                sections.push(common::section("closed", None, vec![notice(reason.clone(), Tone::Info)]).only(Only::ProbataMap));
            }
            sections.push(map_section(Drawn::Probata(draft_probata_map(task, draft, &map, closed.is_none(), context))));
        }
        return Ok(common::view(EDITOR, &key, Some(screen_title(task, context)), context, sections));
    }
    let editing = Editing { editor: &key };
    let changes = Changes::of_draft(draft);
    let mut specs_items = vec![];
    let mut decisions = vec![];
    let mut others = vec![];
    let mut links: Vec<super::Fact> = vec![];
    let mut removals: Vec<ActionOption> = vec![];
    let link = |label: String, value: String, to: String| super::Fact { kind: None, label, value, tone: None, link: Some(super::Link::View { key: to }) };
    let remove = |id: String, label: String| ActionOption { id, label, description: None, style: Style::Destructive, input: Input::None, key: None, link: None, then: None };
    for (path, content) in &draft.files {
        let h = handle(path);
        let text = content.as_ref().and_then(SpecContent::text);
        match (dirs.kind(path), text) {
            (Some(SpecFileKind::Spec), Some(text)) => {
                match changes.sheet(path, closed.is_none().then_some(&editing), lang) {
                    Ok(mut sheet) => {
                        sheet.actions = removal(&task.id, draft, &format!("rmspec-{h}"), t!(lang, "this spec", "esta spec"), context).map(|a| guarded(a, &closed)).into_iter().collect();
                        specs_items.push(Item::SpecSheet(Box::new(sheet)));
                    }
                    Err(why) => specs_items.push(notice(why, Tone::Critical)),
                }
                let Ok(spec) = engine::read_spec(path, text.as_bytes()) else { continue };
                links.push(link(t!(lang, "Spec", "Spec").into(), spec.title.clone(), format!("{key}:spec:{h}")));
                removals.push(remove(format!("rmspec-{h}"), tf!(lang, "The spec “{title}”", "La spec «{title}»", title = spec.title)));
                let parts_of = |target: String, scenario: Option<&engine::Scenario>, of: String, links: &mut Vec<super::Fact>, removals: &mut Vec<ActionOption>| {
                    let (diagrams, mockups) = scenario.map_or((&spec.diagrams, &spec.mockups), |scenario| (&scenario.diagrams, &scenario.mockups));
                    for (kind, file) in diagrams.iter().map(|file| (SheetPartKind::Diagram, file)).chain(mockups.iter().map(|file| (SheetPartKind::Mockup, file))) {
                        let part = handle(file);
                        let word = if kind == SheetPartKind::Diagram { t!(lang, "Diagram", "Diagrama") } else { "Mockup" };
                        links.push(link(word.into(), format!("{file} · {of}"), editing.part_key(kind, &target, &part)));
                        let kind = if kind == SheetPartKind::Diagram { "diagram" } else { "mockup" };
                        let removed = if kind == "diagram" {
                            tf!(lang, "The diagram {file} of “{of}”", "El diagrama {file} de «{of}»")
                        } else {
                            tf!(lang, "The mockup {file} of “{of}”", "El mockup {file} de «{of}»")
                        };
                        removals.push(remove(format!("rmpart-{kind}-{target}-{part}"), removed));
                    }
                };
                parts_of(format!("s{h}"), None, spec.title.clone(), &mut links, &mut removals);
                for scenario in &spec.scenarios {
                    let sh = scenario_handle(path, &scenario.id);
                    links.push(link(tf!(lang, "Scenario of “{spec}”", "Escenario de «{spec}»", spec = spec.title), scenario.title.clone(), format!("{key}:scenario:{sh}")));
                    removals.push(remove(format!("rmsc-{sh}"), tf!(lang, "The scenario “{title}”", "El escenario «{title}»", title = scenario.title)));
                    parts_of(format!("c{sh}"), Some(scenario), scenario.title.clone(), &mut links, &mut removals);
                }
                links.push(link(t!(lang, "New", "Nuevo").into(), tf!(lang, "A scenario of “{spec}”", "Un escenario de «{spec}»", spec = spec.title), format!("{key}:scenario:new-{h}")));
                links.push(link(t!(lang, "New", "Nuevo").into(), tf!(lang, "A diagram of “{spec}”", "Un diagrama de «{spec}»", spec = spec.title), editing.part_key(SheetPartKind::Diagram, &format!("s{h}"), "new")));
                links.push(link(t!(lang, "New", "Nuevo").into(), tf!(lang, "A mockup of “{spec}”", "Un mockup de «{spec}»", spec = spec.title), editing.part_key(SheetPartKind::Mockup, &format!("s{h}"), "new")));
            }
            (Some(SpecFileKind::Decision), Some(text)) => {
                let fields = specs::decision_fields(text);
                let before = draft.check.before.get(path).and_then(Option::as_ref).and_then(SpecContent::text);
                decisions.extend(decision_sheet(path, Some(text), before, closed.is_none().then_some(&editing), lang).map(|sheet| Item::DecisionSheet(Box::new(sheet))));
                links.push(link(t!(lang, "Decision", "Decisión").into(), fields.title.clone(), format!("{key}:decision:{h}")));
                removals.push(remove(format!("rmdec-{h}"), tf!(lang, "The decision “{title}”", "La decisión «{title}»", title = fields.title)));
            }
            (kind, _) => {
                if matches!(kind, Some(SpecFileKind::Other)) && draft.check.parts.contains_key(path) {
                    continue;
                }
                let mut row = common::row(&format!("file-{h}"), &key, Icon::Attachment, format!("`{path}`"), Some(status_word(draft.check.before.get(path), content, lang).into()));
                row.link = None;
                others.push(Item::Row(row));
            }
        }
    }
    links.push(link(t!(lang, "New", "Nueva").into(), t!(lang, "A spec", "Una spec").into(), format!("{key}:spec:new")));
    if dirs.decisions.is_some() {
        links.push(link(t!(lang, "New", "Nueva").into(), t!(lang, "A decision", "Una decisión").into(), format!("{key}:decision:new")));
    }
    if !removals.is_empty()
        && let Some(mut take_out) = edit_action(&task.id, draft, "remove", t!(lang, "Take out of the plan", "Quitar del plan"), Style::Destructive)
    {
        take_out.presentation = Presentation::Menu;
        take_out.key = Some("x".into());
        take_out.description = Some(t!(lang, "What you take out is not approved with the plan; a file the project already has stays as it is",
            "Lo que quitas no se aprueba con el plan; un archivo que el proyecto ya tiene se queda como está").into());
        take_out.options = removals;
        bar.push(guarded(take_out, &closed));
    }
    top.push(Item::Actions(ActionBar { actions: bar }));
    sections.push(common::section("level", Some(t!(lang, "Specs of the plan", "Specs del plan").into()), top));
    if closed.is_none() {
        sections.push(common::section(DOCUMENTS, Some(t!(lang, "Choose what to edit", "Elegir qué editar").into()), vec![Item::Facts(super::Facts { items: links })]));
    }
    if specs_items.is_empty() {
        specs_items.push(plain(t!(lang, "This plan changes no spec.", "Este plan no cambia ninguna spec.").into()));
    }
    sections.push(common::section("specs", Some("Specs".into()), specs_items));
    if dirs.decisions.is_some() && !decisions.is_empty() {
        sections.push(common::section("decisions", Some(t!(lang, "Decisions", "Decisiones").into()), decisions));
    }
    if !others.is_empty() {
        sections.push(common::section("files", Some(t!(lang, "Other files", "Otros archivos").into()), others));
    }
    sections.iter_mut().for_each(|section| section.only = Some(Only::NoSpecMap));
    if let Some(reason) = &closed {
        sections.push(common::section("closed", None, vec![notice(reason.clone(), Tone::Info)]).only(Only::SpecMap));
    }
    sections.push(map_section(Drawn::Previous(draft_map(task, draft, closed.is_none(), context))));
    Ok(common::view(EDITOR, &key, Some(screen_title(task, context)), context, sections))
}

/// A map and which reading of the specs it draws: each is shown only to the clients that draw it.
enum Drawn {
    Previous(crate::SpecMap),
    Probata(crate::SpecMap),
}

impl Drawn {
    /// What shows the specs as text, and what shows the map instead.
    fn audiences(&self) -> (Only, Only) {
        match self {
            Self::Previous(_) => (Only::NoSpecMap, Only::SpecMap),
            Self::Probata(_) => (Only::NoProbataMap, Only::ProbataMap),
        }
    }
}

fn map_section(drawn: Drawn) -> Section {
    let only = drawn.audiences().1;
    let (Drawn::Previous(map) | Drawn::Probata(map)) = drawn;
    common::section("spec_map", None, vec![spec_map::item(map)]).only(only)
}

/// The task while its specs can still be edited.
fn under_way(task: &Task) -> Option<&Task> {
    (!task.over()).then_some(task)
}

fn editable_on_map(task: &Task) -> Option<probata_map::EditOn<'_>> {
    under_way(task).map(|task| probata_map::EditOn { task, says_it_waits: true })
}

/// A Probata map with no card waiting, whose files `edit` lets the user change.
fn plain_probata_map(map: &ProbataMap, stage: String, edit: Option<&Task>, context: &RenderContext<'_>) -> crate::SpecMap {
    let edit = edit.and_then(editable_on_map);
    probata_map::build(probata_map::Origin { map, stage, warning: None, summary: None, summary_actions: vec![], requests: None, edit }, context.lang)
}

/// The Probata map of the proposal of a plan that waits, with its level to change while `editable`.
fn draft_probata_map(task: &Task, draft: &SpecDraft, map: &ProbataMap, editable: bool, context: &RenderContext<'_>) -> crate::SpecMap {
    let lang = context.lang;
    let mut summary_actions = vec![];
    if editable && let Some(mut level) = edit_action(&task.id, draft, "level", t!(lang, "Change the level", "Cambiar el nivel"), Style::Secondary) {
        level.presentation = Presentation::Menu;
        level.key = Some("N".into());
        level.options = spec_map::level_options(Some(draft.level), lang);
        summary_actions.push(level);
    }
    probata_map::build(probata_map::Origin {
        map,
        stage: waiting_stage(task, context),
        warning: blocked_warning(task, context),
        summary: task.specs.opening().map(|summary| summary.explained(lang)),
        summary_actions,
        requests: editable.then_some(Requests { task, client: context.client }),
        edit: editable_on_map(task),
    }, lang)
}

/// The size of the map of `map` as the card of a waiting plan of `task` shows it, on the client
/// whose map takes the most.
pub(crate) fn waiting_map_bytes(task: &Task, map: &ProbataMap, lang: Lang) -> usize {
    let stage = t!(lang, "Plan waiting for approval", "Plan por aprobar").to_owned();
    probata_map::bytes(&probata_map::build(probata_map::Origin { map, stage, warning: None, summary: None, summary_actions: vec![], requests: Some(Requests { task, client: Client::Tui }), edit: editable_on_map(task) }, lang))
}

fn blocked_warning(task: &Task, context: &RenderContext<'_>) -> Option<String> {
    approval_block(task, context).map(|block| tf!(context.lang, "Fix this before approving the plan. {block}", "Corrige esto antes de aprobar el plan. {block}"))
}

fn waiting_stage(task: &Task, context: &RenderContext<'_>) -> String {
    let stage = t!(context.lang, "Plan waiting for approval", "Plan por aprobar");
    match approval_block(task, context) {
        Some(_) => format!("{stage} · {}", t!(context.lang, "cannot be approved yet", "aún no se puede aprobar")),
        None => stage.into(),
    }
}

/// The map of the proposal of a plan that waits, with the actions that edit it while `editable`.
pub(super) fn draft_map(task: &Task, draft: &SpecDraft, editable: bool, context: &RenderContext<'_>) -> crate::SpecMap {
    let mut changes = Changes::of_draft(draft);
    changes.step_marks = true;
    let blocked = approval_block(task, context).is_some();
    let origin = Origin {
        stage: waiting_stage(task, context),
        level: (!blocked).then_some(draft.level),
        warning: blocked_warning(task, context),
        summary: task.specs.opening().map(|summary| summary.explained(context.lang)),
        changes,
        kept: &draft.check.kept,
        rest: &draft.check.rest,
        delivered: None,
        edit: editable.then(|| Edit { task, draft, editor: format!("{EDITOR}:{}", task.id) }),
        requests: editable.then_some(Requests { task, client: context.client }),
    };
    spec_map::build(origin, context)
}

fn approved_map(approved: &ApprovedSpecs, context: &RenderContext<'_>) -> crate::SpecMap {
    let mut changes = Changes::new(&approved.files, &approved.before, &approved.parts, &approved.dirs, &BTreeMap::new());
    changes.step_marks = true;
    let stage = t!(context.lang, "Plan approved", "Plan aprobado").into();
    spec_map::build(Origin { stage, level: Some(approved.level), warning: None, summary: None, changes, kept: &approved.kept, rest: &approved.rest, delivered: None, edit: None, requests: None }, context)
}

/// The map of a final delivery: the approved specs with the state each scenario was validated in.
pub(super) fn delivery_map(task: &Task, approved: &ApprovedSpecs, delivered: &alondra_domain_model::DeliveredValidation, waiting: bool, context: &RenderContext<'_>) -> crate::SpecMap {
    let mut changes = Changes::new(&approved.files, &approved.before, &approved.parts, &approved.dirs, &BTreeMap::new());
    changes.step_marks = true;
    let stage = t!(context.lang, "Delivered", "Entregada").into();
    spec_map::build(Origin { stage, level: None, warning: None, summary: None, changes, kept: &approved.kept, rest: &approved.rest, delivered: Some((delivered, task)), edit: None, requests: waiting.then_some(Requests { task, client: context.client }) }, context)
}

/// The map of a change to the approved specs, marked against what is approved.
fn change_map(task: &Task, id: &str, context: &RenderContext<'_>) -> Option<Drawn> {
    let none = BTreeMap::new();
    let approved = task.specs.approved.as_ref();
    let approved_dirs = approved.map(|approved| approved.dirs.clone()).unwrap_or_default();
    let stage = t!(context.lang, "Change waiting for approval", "Cambio por aprobar").into();
    let amendment = task.specs.amendment(id)?;
    let (parts, dirs, kept, rest) = match amendment.check.as_deref() {
        Some(check) => (&check.parts, &check.dirs, &check.kept, &check.rest),
        None => (&none, &approved_dirs, approved.map_or(&EMPTY_KEPT, |approved| &approved.kept), approved.map_or(&EMPTY_REST, |approved| &approved.rest)),
    };
    if dirs.probata {
        let map = amendment.check.as_deref()?.probata.as_ref()?.read();
        return Some(Drawn::Probata(plain_probata_map(&map, stage, None, context)));
    }
    let titles = amendment.check.as_deref().map(|check| check.decisions.clone()).unwrap_or_default();
    let mut changes = Changes::new(&amendment.files, &amendment.before, parts, dirs, &titles);
    changes.step_marks = true;
    Some(Drawn::Previous(spec_map::build(Origin { stage, level: None, warning: None, summary: None, changes, kept, rest, delivered: None, edit: None, requests: None }, context)))
}

static EMPTY_KEPT: BTreeMap<String, specs::KeptComponent> = BTreeMap::new();
static EMPTY_REST: Vec<specs::RestComponent> = Vec::new();

/// The button of a card about a change to the specs or a lasting decision that opens its own map.
pub(super) fn card_link(interaction: &Interaction, context: &RenderContext<'_>) -> Option<Action> {
    let card = super::spec_summary::change_card(interaction)?;
    let Scope::Task { task_id } = &interaction.scope else { return None };
    let task = context.domain.tasks.get(task_id)?;
    let has_specs = match &card {
        SpecCard::Amendment { id, .. } => task.specs.amendment(id).is_some_and(|amendment| !amendment.files.is_empty()),
        SpecCard::Decision { .. } => true,
        _ => false,
    };
    has_specs.then(|| see_specs(task, interaction, context))
}

pub(super) fn see_specs(task: &Task, interaction: &Interaction, context: &RenderContext<'_>) -> Action {
    common::view_link(&format!("{EDITOR}:{}:card:{}", task.id, interaction.id.0), t!(context.lang, "See the specs", "Ver las specs"))
}

/// The changes asked for on a plan or a delivery that waits, asked for and sent from its card.
pub(super) fn request_section(interaction: &Interaction, context: &RenderContext<'_>) -> Option<Section> {
    let (task, probata) = match plan_task(interaction, context) {
        Some(task) => {
            let draft = task.specs.draft.as_ref().filter(|draft| !draft.files.is_empty())?;
            matches!(interaction.payload, InteractionPayload::Question { answer: None, .. }).then_some((task, draft.check.dirs.probata))?
        }
        None => {
            let (task, _) = super::spec_delivery::delivery_task_of(interaction, context)?;
            let approved = task.specs.approved.as_ref()?;
            waiting_delivery(interaction).then_some((task, approved.dirs.probata))?
        }
    };
    let only = if probata { Only::ProbataMap } else { Only::SpecMap };
    Some(common::section("requests", None, Requests { task, client: context.client }.card_items(context.lang)).only(only))
}

fn waiting_delivery(interaction: &Interaction) -> bool {
    !interaction.withdrawn && matches!(&interaction.payload, InteractionPayload::Delivery { acceptance, .. } if !acceptance.as_ref().is_some_and(|acceptance| acceptance.valid))
}

/// The map of what one card is about, opened from it, also after it was answered.
fn card_screen(id: &str, card: &str, context: &RenderContext<'_>) -> Result<View, BuildError> {
    let task = context.domain.tasks.get(&TaskId::from(id)).ok_or(BuildError::NotFound)?;
    let interaction = context.domain.interactions.get(&InteractionId(card.into()))
        .filter(|interaction| matches!(&interaction.scope, Scope::Task { task_id } if *task_id == task.id))
        .ok_or(BuildError::NotFound)?;
    let lang = context.lang;
    let (items, drawn) = match super::spec_summary::change_card(interaction) {
        Some(SpecCard::Amendment { id, .. }) => {
            let amendment = task.specs.amendment(&id).ok_or(BuildError::NotFound)?;
            let approved = task.specs.approved.as_ref();
            let none = BTreeMap::new();
            let dirs = amendment.check.as_deref().map(|check| check.dirs.clone())
                .or_else(|| approved.map(|approved| approved.dirs.clone()))
                .unwrap_or_default();
            let parts = amendment.check.as_deref().map_or(&none, |check| &check.parts);
            let titles = amendment.check.as_deref().map(|check| check.decisions.clone()).unwrap_or_default();
            let items = Changes::new(&amendment.files, &amendment.before, parts, &dirs, &titles).items(None, lang);
            (items, change_map(task, &amendment.id, context))
        }
        Some(SpecCard::Decision { id, .. }) => decision_specs(task, &id, interaction, context)?,
        _ => {
            let approved = task.specs.approved.as_ref().ok_or(BuildError::NotFound)?;
            let items = Changes::new(&approved.files, &approved.before, &approved.parts, &approved.dirs, &BTreeMap::new()).items(None, lang);
            super::spec_delivery::delivery_task_of(interaction, context).ok_or(BuildError::NotFound)?;
            (items, delivery_card_map(interaction, context))
        }
    };
    let files = common::section("specs", Some("Specs".into()), items);
    let sections = match drawn {
        Some(drawn) => vec![files.only(drawn.audiences().0), map_section(drawn)],
        None => vec![files],
    };
    Ok(common::view(EDITOR, &format!("{EDITOR}:{id}:card:{card}"), Some(screen_title(task, context)), context, sections))
}

fn decision_specs(task: &Task, id: &str, card: &Interaction, context: &RenderContext<'_>) -> Result<(Vec<Item>, Option<Drawn>), BuildError> {
    let none = BTreeMap::new();
    let approved = task.specs.approved.as_ref();
    let stage = t!(context.lang, "Lasting decision", "Decisión duradera").to_owned();
    if let Some(proposed) = task.specs.proposed_decisions.iter().find(|decision| decision.id == id && decision.card == card.id) {
        let changes = Changes::new(&proposed.files, &proposed.before, &none, &proposed.dirs, &BTreeMap::new());
        let items = changes.items(None, context.lang);
        let drawn = match proposed.probata.as_ref().map(KeptMap::read) {
            Some(map) => Some(Drawn::Probata(plain_probata_map(&map, stage, None, context))),
            None => (!proposed.dirs.probata).then(|| Drawn::Previous(spec_map::build(Origin {
                stage, level: None, warning: None, summary: None, changes, kept: &EMPTY_KEPT, rest: &[], delivered: None, edit: None, requests: None,
            }, context))),
        };
        return Ok((items, drawn));
    }
    let answer = task.specs.decisions.iter().find(|answer| answer.id == id && answer.card == card.id).ok_or(BuildError::NotFound)?;
    if let Some(map) = answer.probata.as_ref().map(KeptMap::read) {
        let items = map.files.iter().map(|file| commentable(format!("**`{}`**\n\n{}", file.path, probata_text(file.text.as_deref(), file.before.as_deref())))).collect();
        return Ok((items, Some(Drawn::Probata(plain_probata_map(&map, stage, None, context)))));
    }
    let approved = approved.ok_or(BuildError::NotFound)?;
    let items = Changes::new(&approved.files, &approved.before, &approved.parts, &approved.dirs, &BTreeMap::new()).items(None, context.lang);
    Ok((items, (!approved.dirs.probata).then(|| Drawn::Previous(approved_map(approved, context)))))
}

fn delivery_card_map(interaction: &Interaction, context: &RenderContext<'_>) -> Option<Drawn> {
    let (task, delivered) = super::spec_delivery::delivery_task_of(interaction, context)?;
    let approved = task.specs.approved.as_ref()?;
    let waiting = waiting_delivery(interaction);
    if !approved.dirs.probata {
        return Some(Drawn::Previous(delivery_map(task, approved, delivered, waiting, context)));
    }
    let map = delivered.probata.as_ref()?.read();
    let stage = t!(context.lang, "Delivered", "Entregada").into();
    let requests = waiting.then_some(Requests { task, client: context.client });
    let edit = under_way(task).map(|task| probata_map::EditOn { task, says_it_waits: false });
    Some(Drawn::Probata(probata_map::build(probata_map::Origin { map: &map, stage, warning: None, summary: None, summary_actions: vec![], requests, edit }, context.lang)))
}

/// The form of a diagram or a mockup: `<kind>:<target>:<part>`, where `new` adds one.
fn part_form(id: &str, tail: &str, context: &RenderContext<'_>) -> Result<View, BuildError> {
    let (task, draft, closed) = editable(id, context)?;
    let lang = context.lang;
    let key = format!("{EDITOR}:{id}:part:{tail}");
    let mut words = tail.splitn(3, ':');
    let (Some(kind), Some(target), Some(part)) = (words.next(), words.next(), words.next()) else { return Err(BuildError::InvalidKey) };
    let kind = match kind {
        "diagram" => engine::PartKind::Diagram,
        "mockup" => engine::PartKind::Mockup,
        _ => return Err(BuildError::InvalidKey),
    };
    let (path, scenario) = match target.split_at_checked(1) {
        Some(("s", h)) => (file_of(draft, h).ok_or(BuildError::NotFound)?.to_owned(), None),
        Some(("c", h)) => scenario_of(draft, h).map(|(path, id)| (path, Some(id))).ok_or(BuildError::NotFound)?,
        _ => return Err(BuildError::InvalidKey),
    };
    let current = match part {
        "new" => None,
        h => Some(specs::part_of(draft, &path, scenario.as_deref(), kind, h).ok_or(BuildError::NotFound)?),
    };
    let content = current.as_deref().and_then(|file| specs::part_content(draft, &engine::part_path(&path, file)));
    let word = kind.as_str();
    let extra = match &current {
        Some(_) => format!("part-{word}-{target}-{part}"),
        None => format!("partadd-{word}-{target}"),
    };
    let (title, save) = match (kind, &current) {
        (engine::PartKind::Diagram, Some(file)) => (tf!(lang, "Diagram {file}", "Diagrama {file}"), t!(lang, "Save the diagram", "Guardar el diagrama")),
        (engine::PartKind::Diagram, None) => (t!(lang, "New diagram", "Diagrama nuevo").into(), t!(lang, "Add the diagram", "Añadir el diagrama")),
        (engine::PartKind::Mockup, Some(file)) => (tf!(lang, "Mockup {file}", "Mockup {file}"), t!(lang, "Save the mockup", "Guardar el mockup")),
        (engine::PartKind::Mockup, None) => (t!(lang, "New mockup", "Mockup nuevo").into(), t!(lang, "Add the mockup", "Añadir el mockup")),
    };
    let submit = guarded(edit_action(&task.id, draft, &extra, save, Style::Primary).ok_or(BuildError::InvalidActionId)?, &closed);
    let mut submit = submit;
    let name_value = json!(current.clone().unwrap_or_default());
    let mut name = field("name", t!(lang, "File name", "Nombre del archivo"), text_kind(), name_value, kind == engine::PartKind::Diagram);
    let fields = match kind {
        engine::PartKind::Diagram => {
            name.help = Some(t!(lang, "Next to the spec file, such as refund-flow.mmd", "Junto al archivo de la spec, como refund-flow.mmd").into());
            let code = content.and_then(SpecContent::text).map_or_else(|| "flowchart LR\n".to_owned(), str::to_owned);
            let mut code = field("code", t!(lang, "Mermaid code", "Código Mermaid"), FieldKind::Mermaid { placeholder: Some("flowchart LR\n  A --> B".into()) }, json!(code.trim_end()), true);
            code.help = Some(t!(lang, "A flowchart, sequence, state or class diagram", "Un diagrama de flujo, de secuencia, de estados o de clases").into());
            vec![name, code]
        }
        engine::PartKind::Mockup => {
            submit.attachments = true;
            name.help = Some(t!(lang, "Empty takes the name of the image", "Si lo dejas vacío, toma el nombre de la imagen").into());
            let mut image = field("image", t!(lang, "Image", "Imagen"), FieldKind::Attachments, json!([]), current.is_none());
            image.help = Some(match content.and_then(SpecContent::image) {
                Some(kept) => tf!(lang, "Now {width}×{height}. Attach a PNG or JPEG to replace it", "Ahora {width}×{height}. Adjunta un PNG o JPEG para sustituirlo", width = kept.width, height = kept.height),
                None => t!(lang, "A PNG or JPEG of at most 2 MB", "Un PNG o JPEG de 2 MB como mucho").into(),
            });
            if context.client == Client::Tui {
                let held = image.help.take().unwrap_or_default();
                image.help = Some(tf!(lang, "{held}. Paste the path of the file or drop it on the form", "{held}. Pega la ruta del archivo o suéltalo en el formulario"));
            }
            vec![image, name]
        }
    };
    Ok(form_view(&format!("part-{target}-{part}"), &key, title, fields, submit, context))
}

/// The section of a screen whose links a client lists to open one: the terminal's «f».
const DOCUMENTS: &str = "documents";

fn draft_file<'a>(draft: &'a SpecDraft, path: &str) -> Option<&'a str> {
    draft.files.get(path)?.as_ref()?.text()
}

fn field(id: &str, label: &str, kind: FieldKind, value: serde_json::Value, required: bool) -> Field {
    Field { id: id.into(), label: label.into(), kind, value, required, help: None, visible_when: None, reload_on_change: false }
}

fn text_kind() -> FieldKind {
    FieldKind::Text { placeholder: None }
}

fn long_kind(placeholder: Option<String>) -> FieldKind {
    FieldKind::Multiline { placeholder }
}

fn form_view(id: &str, key: &str, title: String, fields: Vec<Field>, submit: Action, context: &RenderContext<'_>) -> View {
    common::view(EDITOR, key, Some(title), context, vec![common::section("form", None, vec![Item::Form(Form { substitution_was_edited: None, id: format!("{EDITOR}-{id}"), fields, submit })])])
}

fn spec_form(id: &str, h: &str, context: &RenderContext<'_>) -> Result<View, BuildError> {
    let (task, draft, closed) = editable(id, context)?;
    let key = format!("{EDITOR}:{id}:spec:{h}");
    let save = t!(context.lang, "Save the spec", "Guardar la spec");
    if h == "new" {
        let submit = guarded(edit_action(&task.id, draft, "spec-new", save, Style::Primary).ok_or(BuildError::InvalidActionId)?, &closed);
        let mut component = field("component", t!(context.lang, "Component", "Componente"), text_kind(), json!(""), true);
        component.help = Some(tf!(context.lang, "The folder of its boundary under {dir}/", "La carpeta de su frontera dentro de {dir}/", dir = draft.check.dirs.specs));
        let fields = vec![component,
            field("id", t!(context.lang, "Identifier", "Identificador"), text_kind(), json!(""), true),
            field("title", t!(context.lang, "Title", "Título"), text_kind(), json!(""), true),
            field("explanation", t!(context.lang, "Explanation", "Explicación"), long_kind(Some(t!(context.lang, "What it does and why, in plain words", "Qué hace y por qué, en palabras llanas").into())), json!(""), false)];
        return Ok(form_view(id, &key, t!(context.lang, "New spec", "Spec nueva").into(), fields, submit, context));
    }
    let path = file_of(draft, h).ok_or(BuildError::NotFound)?;
    let text = draft_file(draft, path).ok_or(BuildError::NotFound)?;
    let spec = engine::read_spec(path, text.as_bytes()).map_err(|_| BuildError::NotFound)?;
    let submit = guarded(edit_action(&task.id, draft, &format!("spec-{h}"), save, Style::Primary).ok_or(BuildError::InvalidActionId)?, &closed);
    let fields = vec![
        field("id", t!(context.lang, "Identifier", "Identificador"), text_kind(), json!(spec.id), true),
        field("title", t!(context.lang, "Title", "Título"), text_kind(), json!(spec.title), true),
        field("explanation", t!(context.lang, "Explanation", "Explicación"), long_kind(None), json!(spec.description.join("\n")), false),
    ];
    Ok(form_view(id, &key, spec.title.clone(), fields, submit, context))
}

fn scenario_form(id: &str, h: &str, context: &RenderContext<'_>) -> Result<View, BuildError> {
    let (task, draft, closed) = editable(id, context)?;
    let key = format!("{EDITOR}:{id}:scenario:{h}");
    let save = t!(context.lang, "Save the scenario", "Guardar el escenario");
    let steps_help = t!(context.lang, "One step per line: Given, When, Then, And or But. Tables between | and an Examples: table work as in Gherkin.",
        "Un paso por línea: Given, When, Then, And o But. Las tablas entre | y una tabla Examples: funcionan como en Gherkin.");
    let (extra, values, title) = match h.strip_prefix("new-") {
        Some(spec) => {
            file_of(draft, spec).ok_or(BuildError::NotFound)?;
            (format!("sc-new-{spec}"), ("".to_owned(), "".to_owned(), "".to_owned(), false), t!(context.lang, "New scenario", "Escenario nuevo").to_owned())
        }
        None => {
            let (path, scenario_id) = scenario_of(draft, h).ok_or(BuildError::NotFound)?;
            let text = draft_file(draft, &path).ok_or(BuildError::NotFound)?;
            let spec = engine::read_spec(&path, text.as_bytes()).map_err(|_| BuildError::NotFound)?;
            let scenario = spec.scenarios.iter().find(|scenario| scenario.id == scenario_id).ok_or(BuildError::NotFound)?;
            (format!("sc-{h}"), (scenario.id.clone(), scenario.title.clone(), specs::scenario_body(scenario), scenario.judgment.is_some()), scenario.title.clone())
        }
    };
    let submit = guarded(edit_action(&task.id, draft, &extra, save, Style::Primary).ok_or(BuildError::InvalidActionId)?, &closed);
    let mut steps = field("steps", t!(context.lang, "Steps", "Pasos"), FieldKind::Steps { placeholder: Some("Given …\nWhen …\nThen …".into()) }, json!(values.2), true);
    steps.help = Some(steps_help.into());
    let mut judged = field("judged", t!(context.lang, "Judged", "De juicio"), FieldKind::Toggle, json!(values.3), false);
    judged.help = Some(t!(context.lang, "An agent checks it by running it or on captures, instead of a test", "Lo comprueba un agente ejecutándolo o sobre capturas, en vez de un test").into());
    let fields = vec![
        field("id", t!(context.lang, "Identifier", "Identificador"), text_kind(), json!(values.0), true),
        field("title", t!(context.lang, "Title", "Título"), text_kind(), json!(values.1), true),
        steps, judged,
    ];
    Ok(form_view(id, &key, title, fields, submit, context))
}

fn decision_form(id: &str, h: &str, context: &RenderContext<'_>) -> Result<View, BuildError> {
    let (task, draft, closed) = editable(id, context)?;
    let key = format!("{EDITOR}:{id}:decision:{h}");
    let save = t!(context.lang, "Save the decision", "Guardar la decisión");
    let (extra, fields_of, title) = if h == "new" {
        ("dec-new".to_owned(), specs::DecisionFields::default(), t!(context.lang, "New decision", "Decisión nueva").to_owned())
    } else {
        let path = file_of(draft, h).ok_or(BuildError::NotFound)?;
        let text = draft_file(draft, path).ok_or(BuildError::NotFound)?;
        let fields = specs::decision_fields(text);
        let title = fields.title.clone();
        (format!("dec-{h}"), fields, title)
    };
    let submit = guarded(edit_action(&task.id, draft, &extra, save, Style::Primary).ok_or(BuildError::InvalidActionId)?, &closed);
    let fields = vec![
        field("id", t!(context.lang, "Identifier", "Identificador"), text_kind(), json!(fields_of.id), true),
        field("title", t!(context.lang, "Title", "Título"), text_kind(), json!(fields_of.title), true),
        field("context", t!(context.lang, "Context", "Contexto"), long_kind(None), json!(fields_of.context), true),
        field("decision", t!(context.lang, "Decision", "Decisión"), long_kind(None), json!(fields_of.decision), true),
        field("consequences", t!(context.lang, "Consequences", "Consecuencias"), long_kind(None), json!(fields_of.consequences), true),
        field("confirmation", t!(context.lang, "How it is checked", "Cómo se comprueba"), long_kind(None), json!(fields_of.confirmation), true),
        field("supersedes", t!(context.lang, "Replaces decisions", "Sustituye a las decisiones"), text_kind(), json!(fields_of.supersedes.join(", ")), false),
    ];
    Ok(form_view(id, &key, title, fields, submit, context))
}

/// What the task's detail says of its specs: whether the settings can be read, the proposal, what
/// is approved and written, and each change or decision that waits for the user.
pub(super) fn task_facts(task: &Task, context: &RenderContext<'_>) -> Vec<super::Fact> {
    use alondra_domain_model::AmendmentState;
    let lang = context.lang;
    let specs = &task.specs;
    let fact = |label: &str, value: String, tone: Option<Tone>| super::Fact { kind: None, label: label.into(), value, tone, link: None };
    let mut facts = vec![];
    if let Some(problem) = &specs.settings {
        facts.push(fact(t!(lang, "Settings", "Ajustes"), tf!(lang, "alondra.toml cannot be read: {problem}. No plan is approved nor result delivered until it is fixed.",
            "alondra.toml no se puede leer: {problem}. No se aprueba ningún plan ni se entrega ningún resultado hasta corregirlo.", problem = problem.located()), Some(Tone::Warning)));
    }
    if let Some(draft) = &specs.draft {
        facts.push(fact(t!(lang, "Proposed", "Propuestas"), tf!(lang, "{n} files with the plan · {level}", "{n} archivos con el plan · {level}", n = draft.files.len(), level = level_text(draft.level, context)), None));
    }
    if let Some(approved) = &specs.approved {
        let state = match (approved.mode, approved.unwritten.is_empty()) {
            (SpecMode::Uncommitted, _) => t!(lang, "kept in Alondra, never in the repository", "guardadas en Alondra, nunca en el repositorio"),
            (_, true) => t!(lang, "written in the worktree", "escritas en el worktree"),
            (_, false) => t!(lang, "written once no agent works", "se escriben cuando ningún agente trabaje"),
        };
        facts.push(fact(t!(lang, "Approved", "Aprobadas"), tf!(lang, "{n} files · {state}", "{n} archivos · {state}", n = approved.files.len()), None));
    }
    for amendment in &specs.amendments {
        let state = match amendment.state {
            AmendmentState::Requested => t!(lang, "asked for, the author drafts it", "pedido, lo redacta el autor"),
            AmendmentState::Proposed => t!(lang, "waits for you", "te espera"),
            AmendmentState::Approved => t!(lang, "approved", "aprobado"),
            AmendmentState::Rejected => t!(lang, "rejected", "rechazado"),
        };
        let tone = (amendment.state == AmendmentState::Proposed).then_some(Tone::YourTurn);
        facts.push(fact(t!(lang, "Change", "Cambio"), format!("{} · {state}", alondra_domain_model::clip(&amendment.reason, 120)), tone));
    }
    for proposed in &specs.proposed_decisions {
        facts.push(fact(t!(lang, "Decision", "Decisión"), tf!(lang, "{title} · waits for you", "{title} · te espera", title = proposed.title), Some(Tone::YourTurn)));
    }
    for answer in &specs.decisions {
        let verdict = match answer.verdict {
            alondra_domain_model::DecisionVerdict::Accepted => t!(lang, "accepted", "aceptada"),
            alondra_domain_model::DecisionVerdict::Rejected => t!(lang, "rejected", "rechazada"),
        };
        let words = answer.words.as_deref().map(|words| format!(" · «{words}»")).unwrap_or_default();
        facts.push(fact(t!(lang, "Decision", "Decisión"), format!("`{}` · {verdict}{words}", answer.id), None));
    }
    facts
}
