// implements: task-specs-screen
//! The user's edits of a task's proposed specs on its plan's card: each one is made on the
//! proposal, read by the spec engine over the task's worktree, and kept only when the engine can
//! read the result; a problem goes back next to the field it is about.
const _: () = assert!(alondra_view_model::MAP_BYTES < super::VIEW_BUDGET_BYTES);

use super::actions::ActionRequest;
use alondra_core::text::Lang;
use alondra_domain_model::specs::{self, engine, DecisionFields, KeptImages as _, SavedSpecFile, SpecEdit, SpecEditError, SpecFile, SpecLevel, SpecProblem, StoredImage, MAX_MOCKUP_BYTES};
use alondra_domain_model::specs::engine::PartKind;
use alondra_engine_ports::kept_images::HomeImages;
use std::path::Path;
use alondra_domain_model::{Actor, Command, CommandEnvelope, DataEpoch, DomainError, DomainState, TaskId};
use alondra_view_model::action_id::{ActionId, Verb};
use alondra_view_model::probata_words;
use serde_json::{json, Value};

fn field<'a>(request: &'a ActionRequest, name: &str) -> &'a str {
    request.input.fields.get(name).and_then(Value::as_str).map(str::trim).unwrap_or_default()
}

fn raw<'a>(request: &'a ActionRequest, name: &str) -> &'a str {
    request.input.fields.get(name).and_then(Value::as_str).unwrap_or_default()
}

fn rejected(lang: Lang, field: &str, message: &str) -> Value {
    let lead = if lang == Lang::Es { "No se puede guardar" } else { "This cannot be saved" };
    json!({"protocol":alondra_view_model::VIEWS_PROTOCOL,"outcome":"rejected","field":field,"message":format!("{lead}: {message}")})
}

/// The file name a mockup takes from the image uploaded for it, as a tag can cite it.
fn part_file_name(uploaded: &str) -> String {
    uploaded.to_lowercase().replace(char::is_whitespace, "-")
}

/// The mockup the user sent with an edit: the file attached to it, kept as Alondra keeps mockups.
fn sent_mockup(home: &Path, request: &ActionRequest, lang: Lang) -> Result<Option<(String, StoredImage)>, SpecEditError> {
    let Some(id) = request.input.attachments.first() else { return Ok(None) };
    let refused = |en: &str, es: &str| SpecEditError { field: "image".into(), message: if lang == Lang::Es { es } else { en }.into() };
    if request.input.attachments.len() > 1 {
        return Err(refused("Attach one image", "Adjunta una sola imagen"));
    }
    let id = id.strip_prefix("att:").unwrap_or(id).to_owned();
    let stored = alondra_engine_ports::uploads::resolve(home, &[id]).ok().and_then(|found| found.into_iter().next());
    let path = stored.as_ref().and_then(|file| file.stored_path.clone()).ok_or_else(|| refused("The image is no longer available: attach it again", "La imagen ya no está disponible: adjúntala de nuevo"))?;
    let size = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(u64::MAX);
    if size > MAX_MOCKUP_BYTES as u64 {
        return Err(refused("A mockup is at most 2 MB", "Un mockup ocupa como mucho 2 MB"));
    }
    let name = stored.map(|file| file.name).unwrap_or_default();
    let image = std::fs::read(&path).ok().and_then(|bytes| HomeImages::new(home).keep(&bytes))
        .ok_or_else(|| refused("A mockup is a PNG or a JPEG image", "Un mockup es una imagen PNG o JPEG"))?;
    Ok(Some((name, image)))
}

/// The spec and scenario a part edit is about, from `s<spec handle>` or `c<scenario handle>`.
fn part_target(draft: &specs::SpecDraft, target: &str) -> Option<(String, Option<String>)> {
    match target.split_at_checked(1)? {
        ("s", h) => Some((specs::file_of(draft, h)?.to_owned(), None)),
        ("c", h) => specs::scenario_of(draft, h).map(|(path, id)| (path, Some(id))),
        _ => None,
    }
}

/// The edit of a diagram or mockup: `partadd-<kind>-<target>`, `part-<kind>-<target>-<part>` or
/// `rmpart-<kind>-<target>-<part>`.
fn part_edit(home: &Path, draft: &specs::SpecDraft, op: &str, rest: &str, request: &ActionRequest, lang: Lang) -> Result<SpecEdit, SpecEditError> {
    let unknown = || SpecEditError { field: "name".into(), message: "This part is no longer in the spec: look at it again".into() };
    let mut words = rest.splitn(3, '-');
    let kind = match words.next() {
        Some("diagram") => PartKind::Diagram,
        Some("mockup") => PartKind::Mockup,
        _ => return Err(unknown()),
    };
    let (path, scenario) = words.next().and_then(|target| part_target(draft, target)).ok_or_else(unknown)?;
    let part = match words.next() {
        Some(h) => Some(specs::part_of(draft, &path, scenario.as_deref(), kind, h).ok_or_else(unknown)?),
        None => None,
    };
    if op == "rmpart" {
        return Ok(SpecEdit::RemovePart { path, scenario, kind, part: part.ok_or_else(unknown)? });
    }
    let name = field(request, "name").to_owned();
    Ok(match kind {
        PartKind::Diagram => SpecEdit::PutDiagram { path, scenario, part, name, code: raw(request, "code").to_owned() },
        PartKind::Mockup => {
            let sent = sent_mockup(home, request, lang)?;
            let current = part.as_deref().and_then(|part| specs::part_content(draft, &engine::part_path(&path, part))).and_then(|content| content.image().cloned());
            let uploaded = sent.as_ref().map(|(name, _)| name.clone());
            let image = sent.map(|(_, image)| image).or(current).ok_or_else(|| SpecEditError {
                field: "image".into(), message: if lang == Lang::Es { "Adjunta la imagen del mockup" } else { "Attach the image of the mockup" }.into() })?;
            let name = if name.is_empty() { uploaded.as_deref().map(part_file_name).unwrap_or_default() } else { name };
            SpecEdit::PutMockup { path, scenario, part, name, image }
        }
    })
}

/// The edit an action asks for, from its `extra` and the form's fields.
fn edit_of(home: &Path, state: &DomainState, task: &TaskId, action: &ActionId, request: &ActionRequest, lang: Lang) -> Result<SpecEdit, SpecEditError> {
    let unknown = || SpecEditError { field: "path".into(), message: "This spec is no longer in the proposal: look at it again".into() };
    let draft = state.tasks.get(task).and_then(|task| task.specs.draft.as_ref()).ok_or_else(unknown)?;
    let extra = match action.extra.as_deref().unwrap_or_default() {
        "remove" => request.option_id.as_deref().unwrap_or_default(),
        extra => extra,
    };
    let file = |h: &str| specs::file_of(draft, h).map(str::to_owned).ok_or_else(unknown);
    let scenario = |h: &str| specs::scenario_of(draft, h).ok_or_else(unknown);
    let today = specs::date_of(alondra_core::now_millis());
    let decision = || DecisionFields {
        id: field(request, "id").to_owned(), title: field(request, "title").to_owned(), context: field(request, "context").to_owned(),
        decision: field(request, "decision").to_owned(), consequences: field(request, "consequences").to_owned(), confirmation: field(request, "confirmation").to_owned(),
        supersedes: field(request, "supersedes").split(',').map(str::trim).filter(|id| !id.is_empty()).map(str::to_owned).collect(),
    };
    Ok(match extra.split_once('-').map_or((extra, ""), |(op, rest)| (op, rest)) {
        (op @ ("part" | "partadd" | "rmpart"), rest) => part_edit(home, draft, op, rest, request, lang)?,
        ("level", _) => {
            let level = request.option_id.as_deref().and_then(SpecLevel::parse).ok_or_else(|| SpecEditError { field: "level".into(), message: "Choose a level".into() })?;
            SpecEdit::Level(level)
        }
        ("spec", "new") => SpecEdit::PutSpec { path: None, component: field(request, "component").to_owned(), id: field(request, "id").to_owned(),
            title: field(request, "title").to_owned(), explanation: raw(request, "explanation").to_owned() },
        ("spec", h) => {
            let path = file(h)?;
            SpecEdit::PutSpec { path: Some(path), component: String::new(), id: field(request, "id").to_owned(), title: field(request, "title").to_owned(), explanation: raw(request, "explanation").to_owned() }
        }
        ("rmsc" | "rmspec" | "rmdec", _) => specs::removal(draft, extra).ok_or_else(unknown)?,
        ("sc", rest) => {
            let (path, old) = match rest.strip_prefix("new-") {
                Some(spec) => (file(spec)?, None),
                None => {
                    let (path, id) = scenario(rest)?;
                    (path, Some(id))
                }
            };
            SpecEdit::PutScenario { path, scenario: old, id: field(request, "id").to_owned(), title: field(request, "title").to_owned(),
                steps: raw(request, "steps").to_owned(), judged: request.input.fields.get("judged").and_then(Value::as_bool).unwrap_or(false) }
        }
        ("dec", "new") => SpecEdit::PutDecision { path: None, fields: decision(), date: today },
        ("dec", h) => SpecEdit::PutDecision { path: Some(file(h)?), fields: decision(), date: today },
        _ => return Err(SpecEditError { field: "path".into(), message: "This edit is not known: update the app".into() }),
    })
}

/// The field a problem the engine found is shown next to, for the edit that caused it.
fn field_of(edit: &SpecEdit) -> &'static str {
    match edit {
        SpecEdit::Level(_) => "level",
        SpecEdit::PutSpec { .. } | SpecEdit::RemoveSpec { .. } => "explanation",
        SpecEdit::PutScenario { .. } | SpecEdit::RemoveScenario { .. } => "steps",
        SpecEdit::PutDecision { .. } | SpecEdit::RemoveDecision { .. } => "decision",
        SpecEdit::PutDiagram { .. } => "code",
        SpecEdit::PutMockup { .. } => "image",
        SpecEdit::RemovePart { .. } => "name",
    }
}

pub(crate) fn execute(
    domain: &dyn alondra_engine_ports::Runtime, state: &DomainState, action: &ActionId, request: &ActionRequest, user_id: &str, lang: Lang,
    authorize: &(dyn Fn() -> anyhow::Result<()> + Sync),
) -> anyhow::Result<Value> {
    let task_id = TaskId(action.subject.clone());
    let Some(draft) = state.tasks.get(&task_id).and_then(|task| task.specs.draft.clone()) else {
        return Ok(rejected(lang, "path", "this task has no proposed specs any more"));
    };
    if draft.revision != action.revision {
        return Ok(rejected(lang, "path", "the specs changed since you opened them: look at them again"));
    }
    let edit = match edit_of(domain.home(), state, &task_id, action, request, lang) {
        Ok(edit) => edit,
        Err(error) => return Ok(rejected(lang, &error.field, &error.message)),
    };
    let (level, files) = match specs::edited(&draft, &edit) {
        Ok(edited) => edited,
        Err(error) => return Ok(rejected(lang, &error.field, &error.message)),
    };
    let check = match crate::spec_checks::read(domain, state, &task_id, &files) {
        Ok(check) => check,
        Err(error) => return Ok(rejected(lang, field_of(&edit), &error.message)),
    };
    if !check.clean() && check.mode != specs::SpecMode::Off {
        return Ok(rejected(lang, field_of(&edit), &check.summary()));
    }
    let files: Vec<SpecFile> = files.into_iter().map(|(path, content)| SpecFile::of(path, content)).collect();
    let envelope = CommandEnvelope {
        protocol_version: 2, data_epoch: DataEpoch(request.data_epoch.clone()), command_id: request.command_id.clone().into(), expected_revision: state.revision,
        command: Command::ReviseSpecs { task_id, expected: draft.revision, level, files, check },
    };
    let actor = Actor::User { user_id: user_id.to_owned() };
    match domain.execute(&actor, &envelope, None, || authorize().map_err(|_| DomainError::new("forbidden", "device approval was revoked").into())) {
        Ok(outcome) => {
            let stamp = if lang == Lang::Es { "Specs actualizadas" } else { "Specs updated" };
            Ok(json!({"protocol":alondra_view_model::VIEWS_PROTOCOL,"outcome":"applied","stamp":stamp,"revision":outcome.revision}))
        }
        Err(alondra_engine_ports::journal::StoreError::Domain(error)) => Ok(rejected(lang, field_of(&edit), &error.message)),
        Err(alondra_engine_ports::journal::StoreError::Storage(error)) => Err(error),
    }
}

/// The identifier a requested change takes from the request that asks for it, so asking twice with
/// the same request keeps one.
fn change_id(request: &ActionRequest) -> String {
    let tail: String = request.command_id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(60).collect();
    format!("rc-{tail}")
}

/// What the user does with the changes they ask of the agent on the map: ask for one, edit or
/// remove one, or send them all.
pub(crate) fn requested_change(
    domain: &dyn alondra_engine_ports::Runtime, state: &DomainState, action: &ActionId, request: &ActionRequest, user_id: &str, lang: Lang,
    authorize: &(dyn Fn() -> anyhow::Result<()> + Sync),
) -> anyhow::Result<Value> {
    use alondra_domain_model::requested_changes::{PASSAGE_CHARS, PASSAGE_PREFIX};
    let task_id = TaskId(action.subject.clone());
    let Some(task) = state.tasks.get(&task_id) else {
        return Ok(rejected(lang, "text", "this task is no longer listed"));
    };
    let text = request.input.text.clone().unwrap_or_default();
    let extra = action.extra.as_deref().unwrap_or_default();
    let command = match extra.split_once('-').map_or((extra, ""), |(op, id)| (op, id)) {
        ("ask", _) => {
            let element = field(request, "element");
            let element: String = if element.starts_with(PASSAGE_PREFIX) { element.chars().take(PASSAGE_PREFIX.len() + PASSAGE_CHARS).collect() } else { element.to_owned() };
            let title: String = field(request, "title").chars().take(PASSAGE_CHARS).collect();
            Command::AskRequestedChange { task_id: task_id.clone(), change_id: change_id(request), element, title, text, at: alondra_core::now_millis().max(0) as u64 }
        }
        ("edit", id) => Command::EditRequestedChange { task_id: task_id.clone(), change_id: id.to_owned(), text },
        ("rm", id) => Command::RemoveRequestedChange { task_id: task_id.clone(), change_id: id.to_owned() },
        ("send", _) => Command::SendRequestedChanges { task_id: task_id.clone(), change_ids: task.specs.requested.iter().map(|change| change.id.clone()).collect() },
        _ => return Ok(rejected(lang, "text", "this action is not known: update the app")),
    };
    let envelope = CommandEnvelope {
        protocol_version: 2, data_epoch: DataEpoch(request.data_epoch.clone()), command_id: request.command_id.clone().into(), expected_revision: state.revision, command,
    };
    let actor = Actor::User { user_id: user_id.to_owned() };
    match domain.execute(&actor, &envelope, None, || authorize().map_err(|_| DomainError::new("forbidden", "device approval was revoked").into())) {
        Ok(outcome) => {
            let stamp = match (extra.split_once('-').map_or(extra, |(op, _)| op), lang) {
                ("send", Lang::Es) => "Cambios enviados",
                ("send", _) => "Changes sent",
                (_, Lang::Es) => "Petición guardada",
                (_, _) => "Request saved",
            };
            Ok(json!({"protocol":alondra_view_model::VIEWS_PROTOCOL,"outcome":"applied","stamp":stamp,"revision":outcome.revision}))
        }
        Err(alondra_engine_ports::journal::StoreError::Domain(error)) => Ok(json!({"protocol":alondra_view_model::VIEWS_PROTOCOL,"outcome":"rejected","field":"text","message":error.message})),
        Err(alondra_engine_ports::journal::StoreError::Storage(error)) => Err(error.into()),
    }
}

fn refused(lang: Lang, code: &str, message: &str) -> Value {
    let message = if code == "stale_edit" && lang == Lang::Es { "Esta edición cambió en otra terminal" } else { message };
    json!({"protocol":alondra_view_model::VIEWS_PROTOCOL,"outcome":"rejected","field":"text","code":code,"message":message})
}

/// The refusal of an edit Probata cannot read: each error with its file and line, in the user's language.
fn unreadable_edit(problems: &[SpecProblem], lang: Lang) -> Value {
    let found = problems.iter().map(|problem| {
        let message = probata_words::problem(&problem.code, &problem.message, lang);
        format!("\n{}", SpecProblem { message, ..problem.clone() }.located())
    }).collect::<String>();
    let intro = if lang == Lang::Es { "Tu edición no se puede aplicar: Probata no puede leerla" } else { "Your edit cannot be applied: Probata cannot read it" };
    refused(lang, "specs_unreadable", &format!("{intro}{found}"))
}

/// What the user does with their edit of a task's specs: save a file of it, run a command of a map
/// node on it, apply it or discard it. A command says what to open next.
pub(crate) fn edit(
    domain: &dyn alondra_engine_ports::Runtime, state: &DomainState, action: &ActionId, request: &ActionRequest, user_id: &str, lang: Lang,
    authorize: &(dyn Fn() -> anyhow::Result<()> + Sync),
) -> anyhow::Result<Value> {
    let task_id = TaskId(action.subject.clone());
    let Some(task) = state.tasks.get(&task_id) else { return Ok(refused(lang, "not_found", "This task is no longer listed")) };
    let held = task.specs.edit.as_ref().map(|edit| edit.version);
    let expected = (action.revision != 0).then_some(action.revision);
    let elsewhere = || refused(lang, "stale_edit", "This edit changed in another terminal");
    let extra = action.extra.as_deref().unwrap_or_default();
    let (op, target) = extra.split_once('-').unwrap_or((extra, ""));
    let saving = |files: Vec<SavedSpecFile>| Command::SaveSpecEdit {
        task_id: task_id.clone(), expected, files, at: alondra_core::now_millis().max(0) as u64, reading: Default::default(),
    };
    let mut open = None;
    let mut command = match (action.verb, op) {
        (Verb::SpecDiscard, _) if held != expected => return Ok(elsewhere()),
        (Verb::SpecDiscard, _) => Command::DiscardSpecEdit { task_id: task_id.clone() },
        (_, "save") => saving(vec![SavedSpecFile {
            path: field(request, "path").to_owned(),
            text: raw(request, "text").to_owned(),
            from: request.input.fields.get("from").and_then(Value::as_str).map(str::to_owned),
            removed: request.input.fields.get("removed").and_then(Value::as_bool).unwrap_or(false),
        }]),
        (_, "apply") => Command::ApplySpecEdit { task_id: task_id.clone(), expected: action.revision, reading: Default::default() },
        _ if held != expected => return Ok(elsewhere()),
        _ => {
            let Some(port) = domain.ports().spec_worktrees() else { return Ok(refused(lang, "no_specs", "This task has no specs to edit")) };
            let images = HomeImages::new(domain.home());
            let (dirs, files) = match crate::spec_editor::current(&*port, &images, state, &task_id) {
                Ok(current) => current,
                Err(error) => return Ok(refused(lang, &error.code, &error.message)),
            };
            let texts = files.into_iter().filter(|file| !file.removed).map(|file| (file.path, file.text)).collect();
            let title = request.input.text.as_deref().unwrap_or_default();
            let target = crate::spec_commands::target_of(target, field(request, "element"));
            let done = match crate::spec_commands::run(&dirs.specs, &texts, op, &target, request.option_id.as_deref().unwrap_or_default(), title) {
                Ok(done) => done,
                Err(why) => return Ok(refused(lang, "invalid_input", why.message(lang))),
            };
            open = Some(done.open);
            saving(done.changes.into_iter().map(|(path, text)| SavedSpecFile { path, removed: text.is_none(), text: text.unwrap_or_default(), from: None }).collect())
        }
    };
    if let Err(error) = crate::spec_checks::stamp(domain, &mut command) {
        return Ok(refused(lang, &error.code, &error.message));
    }
    let problems = match &command {
        Command::ApplySpecEdit { reading, .. } => reading.check.problems.clone(),
        _ => vec![],
    };
    let envelope = CommandEnvelope {
        protocol_version: 2, data_epoch: DataEpoch(request.data_epoch.clone()), command_id: request.command_id.clone().into(), expected_revision: state.revision, command,
    };
    let actor = Actor::User { user_id: user_id.to_owned() };
    match domain.execute(&actor, &envelope, None, || authorize().map_err(|_| DomainError::new("forbidden", "device approval was revoked").into())) {
        Ok(outcome) => {
            let version = domain.state().tasks.get(&task_id).and_then(|task| task.specs.edit.as_ref()).map(|edit| edit.version);
            let stamp = match (action.verb, op, lang) {
                (Verb::SpecDiscard, _, Lang::Es) => "Edición descartada",
                (Verb::SpecDiscard, _, _) => "Edit discarded",
                (_, "apply", Lang::Es) => "Edición aplicada",
                (_, "apply", _) => "Edit applied",
                (_, _, Lang::Es) => "Edición guardada",
                (_, _, _) => "Edit saved",
            };
            Ok(json!({"protocol":alondra_view_model::VIEWS_PROTOCOL,"outcome":"applied","stamp":stamp,"revision":outcome.revision,"edit_version":version,"open":open}))
        }
        Err(alondra_engine_ports::journal::StoreError::Domain(error)) if error.code == "specs_unreadable" && !problems.is_empty() => Ok(unreadable_edit(&problems, lang)),
        Err(alondra_engine_ports::journal::StoreError::Domain(error)) => Ok(super::actions::domain_refusal_value(&error, lang)),
        Err(alondra_engine_ports::journal::StoreError::Storage(error)) => Err(error.into()),
    }
}
