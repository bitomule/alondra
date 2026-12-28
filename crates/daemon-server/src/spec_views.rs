// implements: spec-summaries
//! What the spec engine's views say about the specs of a task's worktree with the author's draft
//! laid over them, marked against what the worktree's commit holds. Nothing is written: the draft
//! and the commit are read from the request and from git's objects.
use crate::principal::Principal;
use alondra_domain_model::specs::{self, path_problem, Files, SpecDirs, SpecFile, SpecFileKind, SpecMode};
use alondra_domain_model::{AgentId, DomainError, TaskId};
use alondra_engine_ports::spec_sources::read_sources;
use alondra_engine_ports::Runtime;
use probata::changes::Baseline;
use probata::diag::Severity;
use serde::Deserialize;
use serde_json::{json, Value};

pub const SCHEMA: &str = probata::view::SCHEMA;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpecViewQuery {
    pub task_id: TaskId,
    /// The files of the draft, as `propose_amendment` takes them.
    #[serde(default)]
    pub files: Vec<SpecFile>,
    /// A component, spec or scenario to narrow the views to.
    #[serde(default, rename = "ref")]
    pub reference: Option<String>,
}

fn refusal(code: &str, message: impl Into<String>) -> DomainError {
    DomainError::new(code, message)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpecWorktreeQuery {
    pub task_id: TaskId,
    /// Another worktree registered for the task, instead of its own.
    #[serde(default)]
    pub worktree: Option<String>,
}

/// The folder `spec_validate` reads, for the node of that task.
pub fn worktree(domain: &dyn Runtime, bearer: &str, query: SpecWorktreeQuery) -> Result<Value, DomainError> {
    own_node(domain, bearer, &query.task_id)?;
    let state = domain.state();
    let port = domain.ports().spec_worktrees().ok_or_else(|| refusal("specs_off", "This project does not use specs"))?;
    let path = match &query.worktree {
        None => port.own(&state, &query.task_id).ok_or_else(|| refusal("specs_off", "This task has no worktree whose specs can be read"))?.display().to_string(),
        Some(named) => {
            let top = port.top_of(std::path::Path::new(named)).map(|top| top.display().to_string()).unwrap_or_else(|_| named.clone());
            state.tasks.get(&query.task_id).and_then(|task| task.held_worktree(&top)).ok_or_else(|| {
                let mut refused = refusal("unknown_worktree", format!("{named} is not a worktree of this task: leave worktree out for the task's own, or name one registered for it with register_pr"));
                refused.subject = Some("worktree".into());
                refused
            })?
        }
    };
    Ok(json!({ "path": path }))
}

fn own_node(domain: &dyn Runtime, bearer: &str, task_id: &TaskId) -> Result<(), DomainError> {
    let principal = domain.resolve_bearer(bearer).map_err(|_| refusal("forbidden", "A current node capability is required"))?;
    let Principal::Agent { session_id, task_binding, .. } = principal else {
        return Err(refusal("forbidden", "Only a task's own node reads the specs of its worktrees"));
    };
    let node = AgentId::from(session_id);
    let own = domain.read().index().task_of_node(&node) == Some(task_id);
    if task_binding.as_deref().is_some_and(|task| task != task_id.0) || !own {
        return Err(refusal("not_assigned", "This task belongs to another node"));
    }
    Ok(())
}

/// The views of the task's specs with the draft over them, for the node of that task.
pub fn read(domain: &dyn Runtime, bearer: &str, query: SpecViewQuery) -> Result<Value, DomainError> {
    own_node(domain, bearer, &query.task_id)?;
    let state = domain.state();
    let port = domain.ports().spec_worktrees().ok_or_else(|| refusal("specs_off", "This project does not use specs"))?;
    let root = port.own(&state, &query.task_id).ok_or_else(|| refusal("specs_off", "This task has no worktree whose specs can be read"))?;
    let unreadable = |error: String| refusal("worktree_unreadable", format!("Alondra could not read the task's worktree with git: {error}"));
    let head = port.head(&root).map_err(unreadable)?;
    let rev = port.head_commit(&root).map_err(unreadable)?;
    let only = query.reference.as_deref();
    let mut files = query.files;
    read_sources(Some((&*port, &root)), None, &mut files)?;
    views(&*head, &files, only, &rev, |draft| port.probata_views(&root, &rev, draft, only))
}

/// The views of the specs `head` holds with `draft` over them, marked against `head`. A project
/// whose specs Probata reads is answered by `probata`, which reads the whole worktree.
pub fn views(
    head: &dyn Files,
    draft: &[SpecFile],
    only: Option<&str>,
    rev: &str,
    probata: impl FnOnce(&[(String, Option<String>)]) -> Result<Value, String>,
) -> Result<Value, DomainError> {
    let dirs = match specs::mode(head) {
        Ok((SpecMode::Off, _)) => return Err(refusal("specs_off", "This project does not use specs: its alondra.toml does not enable them")),
        Ok((_, dirs)) => dirs,
        Err(problem) => return Err(refusal("spec_settings_unreadable", problem.located())),
    };
    if draft.len() > specs::MAX_SPEC_FILES {
        return Err(refusal("invalid_input", format!("A draft holds at most {} files", specs::MAX_SPEC_FILES)));
    }
    if let Some((index, why)) = draft.iter().enumerate().find_map(|(index, file)| path_problem(&file.path).map(|why| (index, why))) {
        let mut refused = refusal("invalid_input", why);
        refused.subject = Some(format!("files[{index}].path"));
        return Err(refused);
    }
    if let Some((index, file)) = draft.iter().enumerate().find(|(_, file)| file.source.is_some() && !specs::mockup_name(&file.path)) {
        let mut refused = refusal("invalid_input", format!("{} has both text and source: send one", file.path));
        refused.subject = Some(format!("files[{index}].source"));
        return Err(refused);
    }
    if dirs.probata {
        let texts: Vec<(String, Option<String>)> = draft.iter()
            .filter(|file| file.source.is_none() && file.mockup.is_none())
            .map(|file| (file.path.clone(), file.text.clone()))
            .collect();
        return probata(&texts).map_err(|error| refusal("worktree_unreadable", format!("Probata could not read the specs of the task's worktree: {error}")));
    }
    let committed = features(head, &dirs);
    let proposed = overlay(&committed, draft, &dirs);
    let problems = problems(&proposed, draft, &dirs);
    if !problems.is_empty() {
        return Ok(json!({ "schema": SCHEMA, "components": [], "views": [], "problems": problems }));
    }
    let baseline = Baseline::from_sources(rev, &committed);
    let (model, _) = probata::analyze(&proposed);
    let mut answer = probata::view::views_against(&model, only, Some(&baseline), None);
    answer["problems"] = json!([]);
    Ok(answer)
}

/// The `.feature` files `head` holds under the specs folder, as (path, text).
fn features(head: &dyn Files, dirs: &SpecDirs) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = head.paths().into_iter()
        .filter(|path| dirs.kind(path) == Some(SpecFileKind::Spec))
        .filter_map(|path| String::from_utf8(head.read(&path)?).ok().map(|text| (path, text)))
        .collect();
    found.sort();
    found
}

/// `committed` with each `.feature` file of the draft replacing or adding its path, or removing it.
fn overlay(committed: &[(String, String)], draft: &[SpecFile], dirs: &SpecDirs) -> Vec<(String, String)> {
    let mut files: std::collections::BTreeMap<String, String> = committed.iter().cloned().collect();
    for file in draft.iter().filter(|file| dirs.kind(&file.path) == Some(SpecFileKind::Spec)) {
        match &file.text {
            Some(text) => files.insert(file.path.clone(), text.clone()),
            None => files.remove(&file.path),
        };
    }
    files.into_iter().collect()
}

/// The folder of the specs of `component` in the commit `head` reads, if it is one: a component is
/// named after its file, not after its folder.
pub(crate) fn component_folder(head: &dyn Files, dirs: &SpecDirs, component: &str) -> Option<String> {
    let folder = format!("{}/", dirs.specs);
    let features: Vec<(String, String)> = head.paths().into_iter()
        .filter(|path| path.starts_with(&folder) && path.ends_with(".feature"))
        .filter_map(|path| String::from_utf8(head.read(&path)?).ok().map(|text| (path, text)))
        .collect();
    let (model, _) = probata::declarations(&features);
    let file = model.components.get(component)?.files.iter().find(|file| file.ends_with(".feature"))?;
    Some(std::path::Path::new(file).parent()?.display().to_string())
}

/// What the engine's reader finds wrong in the draft's own files, by file and line.
fn problems(proposed: &[(String, String)], draft: &[SpecFile], dirs: &SpecDirs) -> Vec<Value> {
    let (_, diagnostics) = probata::declarations(proposed);
    diagnostics.into_iter()
        .filter(|found| found.severity == Severity::Error)
        .filter(|found| draft.iter().any(|file| file.path == found.file && dirs.kind(&file.path) == Some(SpecFileKind::Spec)))
        .map(|found| json!({ "file": found.file, "line": found.pos.line, "code": found.code, "message": found.message }))
        .collect()
}
