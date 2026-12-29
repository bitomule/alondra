// implements: spec-proposals
//! What Alondra reads of a task's worktrees before it takes a command about its specs or a final
//! delivery: the engine's reading of a proposal, and the spec files a branch changed without the
//! user's approval. Both read what the branch committed, from git's objects, never a file put on
//! the disk. The rules are the domain's; this only hands it the files.
use alondra_engine_ports::Runtime;
use std::collections::BTreeMap;
use alondra_view_model::MAP_BYTES;
use alondra_domain_model::specs::{self, DecisionFields, Files, KeptImages, Overlay, SpecCheck, SpecContent, SpecDirs, SpecFile, SpecFiles, SpecLevel, SpecMode, SpecProblem, MAX_MOCKUP_BYTES};
use alondra_engine_ports::kept_images::HomeImages;
use alondra_engine_ports::spec_reading::{commits_of_prs, merged_in, of_own_repository, ApprovedFiles};
use alondra_engine_ports::spec_sources::read_sources;
use alondra_engine_ports::spec_worktrees::SpecWorktrees;
use alondra_domain_model::spec_summary::{SpecSummary, SummaryBlock};
use alondra_engine_ports::probata_reading::{ProbataMapAsk, ProbataOver};
use alondra_domain_model::{ProbataAsset, ProbataFile, ProbataMap};
use alondra_domain_model::{Command, EditReading, Deliverer, DeliveryCheck, DomainError, DeliveredTree, DeliveryTarget, DomainState, PrState, PullRequest, Task, TaskId};

fn unreadable(error: impl std::fmt::Display) -> DomainError {
    DomainError::new("worktree_unreadable", format!(
        "Alondra could not read the task's worktree with git to check its specs: {error}. Fix what git says and send the same call again."))
}

/// What the engine reads of the task's own worktree with `changes` over it: its last commit, the
/// approved changes it lacks and no merged pull request brought to it, then `changes`. What each
/// file held before comes from where the branch leaves its base. Off where nothing reads worktrees
/// or the task has none.
pub(crate) fn read(domain: &dyn Runtime, state: &DomainState, task: &TaskId, changes: &SpecFiles) -> Result<SpecCheck, DomainError> {
    let Some(port) = domain.ports().spec_worktrees() else { return Ok(SpecCheck::default()) };
    read_with(&*port, &HomeImages::new(domain.home()), state, task, changes)
}

pub(crate) fn read_with(port: &dyn SpecWorktrees, images: &dyn KeptImages, state: &DomainState, task: &TaskId, changes: &SpecFiles) -> Result<SpecCheck, DomainError> {
    let Some(root) = port.own(state, task) else { return Ok(SpecCheck::default()) };
    let head = port.head(&root).map_err(unreadable)?;
    let approved = state.tasks.get(task).and_then(|task| Some((task, task.specs.approved.as_ref()?)));
    let mut over = approved.map(|(approving, approved)| approved.over(&*head, &commits_of_prs(port, state, approving, &root, |pr| pr == PrState::Merged), images)).unwrap_or_default();
    over.extend(changes.iter().map(|(path, content)| (path.clone(), content.clone())));
    let with_approved = Overlay { base: &*head, changes: &over, images };
    let approved_files = approved.map(|(_, approved)| approved.files.clone()).unwrap_or_default();
    let mut check = specs::check_with_approved(&with_approved, changes, &approved_files, images);
    if check.dirs.probata && check.mode != SpecMode::Off && check.problems.is_empty() {
        let found = port.probata_proposal(&root, &over).map_err(unreadable)?;
        check.problems = found.into_iter().map(|problem| SpecProblem { path: problem.path, line: problem.line, code: "probata".into(), message: problem.message }).collect();
    }
    if let Ok(base) = port.base(&root) {
        for (path, before) in check.before.iter_mut() {
            *before = specs::content_of(&*base, path, images);
        }
    }
    Ok(check)
}

/// What the map of a proposal marks its items against.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Compared {
    /// The commit where the task's branch left its base: a plan.
    WithTheBase,
    /// The specs the user had approved for the task: a change to them.
    WithTheApproved,
}

/// `check` with what Probata reads of the components `changes` touch, in a project it reads.
// implements: spec-proposals
pub(crate) fn with_probata_map(port: &dyn SpecWorktrees, images: &dyn KeptImages, state: &DomainState, task: &TaskId, changes: &SpecFiles, compared: Compared, mut check: SpecCheck) -> Result<SpecCheck, DomainError> {
    if !check.dirs.probata || check.mode == SpecMode::Off || !check.problems.is_empty() {
        return Ok(check);
    }
    let Some(root) = port.own(state, task) else { return Ok(check) };
    let head = port.head_commit(&root).map_err(unreadable)?;
    let base = port.base_commit(&root, &head).map_err(unreadable)?;
    let approved = match state.tasks.get(task).and_then(|task| Some((task, task.specs.approved.as_ref()?))) {
        Some((approving, approved)) => {
            let files = port.head(&root).map_err(unreadable)?;
            approved.over(&*files, &commits_of_prs(port, state, approving, &root, |pr| pr == PrState::Merged), images)
        }
        None => SpecFiles::new(),
    };
    let mut proposed = approved.clone();
    proposed.extend(changes.iter().map(|(path, content)| (path.clone(), content.clone())));
    let against_base = ProbataMapAsk { head: head.clone(), proposed: texts_of(&proposed), base: base.clone(), base_over: vec![], states: false };
    let joined = read_map(port, images, &root, &against_base, &proposed, changes)?;
    if compared == Compared::WithTheApproved {
        let against_approved = ProbataMapAsk { base: head, base_over: texts_of(&approved), ..against_base };
        check.probata = Some(Box::new(read_map(port, images, &root, &against_approved, &proposed, changes)?));
        check.probata_joined = Some(Box::new(joined));
    } else {
        check.probata = Some(Box::new(joined));
    }
    Ok(check)
}

fn texts_of(files: &SpecFiles) -> ProbataOver {
    files.iter().filter_map(|(path, content)| match content {
        Some(SpecContent::Text(text)) => Some((path.clone(), Some(text.clone()))),
        Some(SpecContent::Mockup(_)) => None,
        None => Some((path.clone(), None)),
    }).collect()
}

/// Reads the map `ask` names and keeps its diagrams and mockups: the ones `proposed` adds are
/// already kept, and `changed` are the files of the change itself.
pub(crate) fn read_map(port: &dyn SpecWorktrees, images: &dyn KeptImages, root: &std::path::Path, ask: &ProbataMapAsk, proposed: &SpecFiles, changed: &SpecFiles) -> Result<ProbataMap, DomainError> {
    let read = port.probata_map(root, ask).map_err(unreadable)?;
    let mut assets: std::collections::BTreeMap<String, SpecContent> = read.assets.into_iter().filter_map(|(path, bytes)| {
        let bytes = bytes?;
        let content = match path.ends_with(".mmd") {
            true => SpecContent::Text(String::from_utf8(bytes).ok()?),
            false => SpecContent::Mockup(images.keep(&bytes)?),
        };
        Some((path, content))
    }).collect();
    let mut files = read.files;
    for (path, content) in proposed {
        if let Some(mockup @ SpecContent::Mockup(_)) = content {
            assets.insert(path.clone(), mockup.clone());
            if changed.contains_key(path) && !files.iter().any(|file| &file.path == path) {
                files.push(ProbataFile { path: path.clone(), text: None, before: None });
            }
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(ProbataMap {
        views: read.views,
        graph: read.graph,
        events: read.events,
        links: read.links,
        impact: read.impact,
        assets: assets.into_iter().map(|(path, content)| ProbataAsset { path, content }).collect(),
        files,
        rest: read.rest,
        commit: ask.states.then(|| ask.head.clone()),
    })
}

/// Keeps what each file of a change holds: what its `source` names in the worktree for an agent's
/// proposal, and the mockup Alondra already keeps for the user's edit.
fn keep_sources(domain: &dyn Runtime, state: &DomainState, task: &TaskId, files: &mut [SpecFile], from_agent: bool) -> Result<(), DomainError> {
    let images = HomeImages::new(domain.home());
    if from_agent {
        let port = domain.ports().spec_worktrees();
        let root = port.as_ref().and_then(|port| port.own(state, task));
        return read_sources(port.as_deref().zip(root.as_deref()), Some(&images), files);
    }
    for (index, file) in files.iter_mut().enumerate() {
        if let Some(sent) = file.mockup.take() {
            let kept = images.read(&sent).and_then(|bytes| images.keep(&bytes)).ok_or_else(|| {
                let mut refused = DomainError::new("invalid_input", format!("Alondra keeps no copy of the mockup of {}", file.path));
                refused.subject = Some(format!("files[{index}].mockup"));
                refused
            })?;
            file.mockup = Some(kept);
        }
    }
    Ok(())
}

/// Keeps the copy of each image block of a summary from the worktree file its `source` names: what
/// the author says of the copy itself is never taken as it is.
fn keep_summary_images(domain: &dyn Runtime, state: &DomainState, task: &TaskId, summary: Option<&mut SpecSummary>) -> Result<(), DomainError> {
    let port = domain.ports().spec_worktrees();
    let root = port.as_ref().and_then(|port| port.own(state, task));
    let (Some(port), Some(root)) = (port, root) else { return Ok(()) };
    keep_images(summary, &HomeImages::new(domain.home()), &|source| port.file(&root, source, MAX_MOCKUP_BYTES + 1))
}

/// `keep_summary_images` over whatever reads a file of the worktree.
pub(crate) fn keep_images(summary: Option<&mut SpecSummary>, images: &dyn specs::KeptImages, read: &dyn Fn(&str) -> Result<Vec<u8>, String>) -> Result<(), DomainError> {
    let Some(summary) = summary else { return Ok(()) };
    for (index, block) in summary.blocks.iter_mut().enumerate() {
        let SummaryBlock::Image { source, image, .. } = block else { continue };
        *image = None;
        let refused = |message: String| {
            let mut refused = DomainError::new("summary_invalid", message);
            refused.subject = Some(format!("summary.blocks[{index}].source"));
            refused
        };
        let bytes = read(source).map_err(|why| refused(format!("Alondra could not read the image: {why}")))?;
        if bytes.len() > MAX_MOCKUP_BYTES {
            return Err(refused(format!("{source} is larger than {MAX_MOCKUP_BYTES} bytes")));
        }
        *image = Some(images.keep(&bytes).ok_or_else(|| refused(format!("{source} is not a PNG or JPEG image Alondra can read")))?);
    }
    Ok(())
}

/// The files a lasting decision writes over the commit `head` reads: a record of its component in a
/// project Probata reads, and the project's own decision file elsewhere.
pub(crate) fn decision_files(head: &dyn Files, dirs: &SpecDirs, decision: &DecisionFields) -> Result<SpecFiles, DomainError> {
    let written = if dirs.probata {
        let folder = specs::decision_component(&decision.id).and_then(|(component, _)| crate::spec_views::component_folder(head, dirs, component));
        specs::decision_record_files(decision, folder.as_deref(), head)
    } else {
        specs::decision_files(decision, &specs::date_of(alondra_core::now_millis()), dirs, head)
    };
    written.map_err(|(field, message)| {
        let mut refused = DomainError::new("invalid_input", message);
        refused.subject = Some(field);
        refused
    })
}

/// What the task's specs hold of each of `paths` now: its commit, with the approved changes it
/// lacks and the waiting proposal over it. Empty where nothing reads worktrees or the task has none.
pub(crate) fn held_by_the_specs<'a>(port: &dyn SpecWorktrees, images: &dyn KeptImages, state: &DomainState, task_id: &TaskId, paths: impl IntoIterator<Item = &'a String>)
    -> Result<BTreeMap<String, Option<String>>, DomainError> {
    let Some((task, root)) = state.tasks.get(task_id).zip(port.own(state, task_id)) else { return Ok(BTreeMap::new()) };
    let head = port.head(&root).map_err(unreadable)?;
    let over = over_the_commit(port, images, state, task, &root, &*head);
    let files = Overlay { base: &*head, changes: &over, images };
    Ok(paths.into_iter().map(|path| (path.clone(), files.read(path).and_then(|bytes| String::from_utf8(bytes).ok()))).collect())
}

/// Every file the task's specs hold differently from its commit: the approved changes it lacks and
/// the waiting proposal.
fn over_the_commit(port: &dyn SpecWorktrees, images: &dyn KeptImages, state: &DomainState, task: &Task, root: &std::path::Path, head: &dyn Files) -> SpecFiles {
    let mut over = match &task.specs.approved {
        Some(approved) if approved.mode == SpecMode::Committed => approved.over(head, &commits_of_prs(port, state, task, root, |pr| pr == PrState::Merged), images),
        Some(approved) => approved.files.clone(),
        None => SpecFiles::new(),
    };
    if let Some(draft) = &task.specs.draft {
        over.extend(draft.files.iter().map(|(path, content)| (path.clone(), content.clone())));
    }
    over
}

/// What the preview of the edit `changes` draws: the errors Probata finds with it over the task's
/// specs, or the map of what it changes, marked against the specs as they are now.
pub(crate) fn preview_check(domain: &dyn Runtime, state: &DomainState, task_id: &TaskId, changes: &SpecFiles) -> Result<SpecCheck, DomainError> {
    let Some(port) = domain.ports().spec_worktrees() else { return Ok(SpecCheck::default()) };
    preview_check_with(&*port, &HomeImages::new(domain.home()), state, task_id, changes)
}

pub(crate) fn preview_check_with(port: &dyn SpecWorktrees, images: &dyn KeptImages, state: &DomainState, task_id: &TaskId, changes: &SpecFiles) -> Result<SpecCheck, DomainError> {
    let Some((task, root)) = state.tasks.get(task_id).zip(port.own(state, task_id)) else { return Ok(SpecCheck::default()) };
    let mut over_approved = task.specs.draft.as_ref().map(|draft| draft.files.clone()).unwrap_or_default();
    over_approved.extend(changes.iter().map(|(path, content)| (path.clone(), content.clone())));
    let mut check = read_with(port, images, state, task_id, &over_approved)?;
    if !check.dirs.probata || check.mode == SpecMode::Off || !check.problems.is_empty() {
        return Ok(check);
    }
    let head = port.head_commit(&root).map_err(unreadable)?;
    let files = port.head(&root).map_err(unreadable)?;
    let current = over_the_commit(port, images, state, task, &root, &*files);
    let mut proposed = current.clone();
    proposed.extend(changes.iter().map(|(path, content)| (path.clone(), content.clone())));
    let ask = ProbataMapAsk { head: head.clone(), proposed: texts_of(&proposed), base: head, base_over: texts_of(&current), states: false };
    check.probata = Some(Box::new(read_map(port, images, &root, &ask, &proposed, changes)?));
    Ok(check)
}

/// Fills in a command on the user's edit what Alondra reads of the worktree: what the task's specs
/// hold of its files and, to apply it, the reading of the specs with the edit over them.
fn stamp_edit(domain: &dyn Runtime, state: &DomainState, command: &mut Command) -> Result<(), DomainError> {
    let images = HomeImages::new(domain.home());
    let port = domain.ports().spec_worktrees();
    match command {
        Command::SaveSpecEdit { task_id, files, reading, .. } => {
            *reading = EditReading::default();
            let Some(port) = port else { return Ok(()) };
            let kept = state.tasks.get(task_id).and_then(|task| task.specs.edit.as_ref()).map(|edit| edit.files.clone()).unwrap_or_default();
            reading.held = held_by_the_specs(&*port, &images, state, task_id, files.iter().map(|file| &file.path).chain(kept.keys()))?;
            let mut changes: SpecFiles = kept.into_iter().map(|(path, file)| (path, (!file.removed).then(|| SpecContent::Text(file.text)))).collect();
            for file in files.iter() {
                let held = reading.held.get(&file.path).cloned().flatten();
                let same = if file.removed { held.is_none() } else { held.as_deref() == Some(file.text.as_str()) };
                if same {
                    changes.remove(&file.path);
                } else {
                    changes.insert(file.path.clone(), (!file.removed).then(|| SpecContent::Text(file.text.clone())));
                }
            }
            // An edit is kept even when nothing can be read for its preview.
            if !changes.is_empty() {
                reading.check = preview_check_with(&*port, &images, state, task_id, &changes).unwrap_or_default();
            }
        }
        Command::ApplySpecEdit { task_id, reading, .. } => {
            *reading = EditReading::default();
            let Some(port) = port else { return Ok(()) };
            let Some(task) = state.tasks.get(task_id) else { return Ok(()) };
            let Some(edit) = &task.specs.edit else { return Ok(()) };
            reading.held = held_by_the_specs(&*port, &images, state, task_id, edit.files.keys())?;
            let proposal = task.specs.draft.as_ref().filter(|_| state.open_plan_card(task_id).is_some());
            let mut changes = proposal.map(|draft| draft.files.clone()).unwrap_or_default();
            changes.extend(edit.changes());
            let compared = if proposal.is_some() { Compared::WithTheBase } else { Compared::WithTheApproved };
            let check = read(domain, state, task_id, &changes)?;
            reading.check = with_probata_map(&*port, &images, state, task_id, &changes, compared, check)?;
            if let Some(size) = size_over_a_screen(task, &reading.check) {
                let limit = MAP_BYTES / 1024;
                let message = match alondra_core::user_language::current() {
                    alondra_core::text::Lang::Es => format!("Esta edición es demasiado grande para mostrarla: su mapa ocupa {size} KB y el límite son {limit} KB. Deshaz antes una parte"),
                    _ => format!("This edit is too large to be shown: its map takes {size} KB and the limit is {limit} KB. Undo part of it first"),
                };
                return Err(DomainError::new("specs_too_large", message));
            }
        }
        _ => {}
    }
    Ok(())
}

/// Fills in a spec command what Alondra reads of the worktree, in place of whatever its sender
/// put there: an agent's proposal as a device's edit.
pub(crate) fn stamp(domain: &dyn Runtime, command: &mut Command) -> Result<(), DomainError> {
    let state = domain.state();
    stamp_edit(domain, &state, command)?;
    match command {
        Command::ProposeSpecs { task_id, summary, .. } | Command::ProposeAmendment { task_id, summary, .. } | Command::ProposeDecision { task_id, summary, .. } => keep_summary_images(domain, &state, task_id, summary.as_mut())?,
        Command::PresentResult { task_id, card, .. } => keep_summary_images(domain, &state, task_id, card.summary.as_deref_mut())?,
        _ => {}
    }
    match command {
        Command::ProposeSpecs { task_id, files, .. } | Command::ProposeAmendment { task_id, files, .. } => keep_sources(domain, &state, task_id, files, true)?,
        Command::ReviseSpecs { task_id, files, .. } => keep_sources(domain, &state, task_id, files, false)?,
        _ => {}
    }
    let mapped = |task_id: &TaskId, changes: &SpecFiles, compared| -> Result<SpecCheck, DomainError> {
        let check = read(domain, &state, task_id, changes)?;
        let Some(port) = domain.ports().spec_worktrees() else { return Ok(check) };
        with_probata_map(&*port, &HomeImages::new(domain.home()), &state, task_id, changes, compared, check)
    };
    match command {
        Command::ProposeSpecs { task_id, level, files, check, .. } | Command::ReviseSpecs { task_id, level, files, check, .. } => {
            *check = match specs::proposal(*level, files) {
                Ok(changes) => mapped(task_id, &changes, Compared::WithTheBase)?,
                Err(_) => SpecCheck::default(),
            };
        }
        Command::ProposeAmendment { task_id, files, check, .. } => {
            *check = match specs::proposal(SpecLevel::Light, files) {
                Ok(changes) => mapped(task_id, &changes, Compared::WithTheApproved)?,
                Err(_) => SpecCheck::default(),
            };
        }
        Command::ProposeDecision { task_id, decision, files, check, .. } => {
            files.clear();
            *check = SpecCheck::default();
            let Some(port) = domain.ports().spec_worktrees() else { return Ok(()) };
            let Some(root) = port.own(&state, task_id) else { return Ok(()) };
            let head = port.head(&root).map_err(unreadable)?;
            let dirs = match specs::mode(&*head) {
                Ok((SpecMode::Off, _)) => return Ok(()),
                Ok((_, dirs)) => dirs,
                Err(problem) => {
                    *check = SpecCheck::unreadable(problem);
                    return Ok(());
                }
            };
            *files = decision_files(&*head, &dirs, decision)?;
            *check = mapped(task_id, files, Compared::WithTheApproved)?;
        }
        _ => {}
    }
    if let Command::ProposeSpecs { task_id, check, .. } | Command::ProposeAmendment { task_id, check, .. } = command
        && let Some(task) = state.tasks.get(task_id)
    {
        fits_a_screen(task, check)?;
    }
    Ok(())
}

/// Refuses a change whose map no screen could open, as it is proposed or as the task would keep it.
pub(crate) fn fits_a_screen(task: &Task, check: &SpecCheck) -> Result<(), DomainError> {
    let Some(size) = size_over_a_screen(task, check) else { return Ok(()) };
    Err(DomainError::new("specs_too_large", format!(
        "The map of this change takes {size} KB even with what stays the same shortened, and the limit is {} KB. Propose the change in parts.",
        MAP_BYTES / 1024)))
}

/// The size in KB of the largest map of `check`, when no screen could open it.
fn size_over_a_screen(task: &Task, check: &SpecCheck) -> Option<usize> {
    let lang = alondra_core::user_language::current();
    let largest = [&check.probata, &check.probata_joined].into_iter().flatten()
        .map(|map| crate::screens::get().probata_map_bytes(task, map, lang)).max()?;
    (largest > MAP_BYTES).then(|| largest.div_ceil(1024))
}

pub(crate) fn delivery_refusal(domain: &dyn Runtime, state: &DomainState, task_id: &TaskId, targets: &[DeliveryTarget]) -> Option<DomainError> {
    delivery_refusal_with(domain.ports().spec_worktrees()?.as_ref(), state, task_id, targets)
}

/// Why the final delivery of `task` cannot be taken for its specs, if it cannot: a decision about
/// its specs still waits, which the domain says first; or, in any worktree of the task, the
/// settings cannot be read, the branch changed a spec, boundary or decision the user never
/// approved, or holds an approved one otherwise than approved. A worktree git cannot read is
/// refused too, unless what it committed shows a project without specs. Only the worktrees of the
/// task's own repository are read: a worktree of another one holds that repository's specs, and
/// one at a pull request the delivery of `targets` leaves out waits for its own. One at a commit a
/// pull request of the task already merged holds nothing left to deliver.
pub(crate) fn delivery_refusal_with(port: &dyn SpecWorktrees, state: &DomainState, task_id: &TaskId, targets: &[DeliveryTarget]) -> Option<DomainError> {
    let task = state.tasks.get(task_id)?;
    if task.spec_change_open() {
        return DeliveryCheck::SpecChangeOpen.refusal_to(Deliverer::of(task));
    }
    let roots = own_repository_worktrees(port, state, task_id);
    let nothing_approved = state.allowed_specs(task).is_empty();
    let left_out = state.left_out_prs(task_id, targets);
    let trees = roots.into_iter().filter_map(|root| {
        let pull_request = pull_request_at(port, state, task, &root);
        if pull_request.is_some_and(|pr| left_out.contains(&pr.id)) {
            return None;
        }
        if port.head_commit(&root).is_ok_and(|head| merged_in(port, state, task, &root, &head).is_some()) {
            return None;
        }
        let head = match port.head(&root) {
            Ok(head) => head,
            Err(error) => return Some(Err(unreadable(error))),
        };
        match port.base(&root) {
            Ok(base) => Some(Ok(DeliveredTree { head, base, pull_request: pull_request.map(|pr| format!("{}#{}", pr.repository, pr.number)) })),
            Err(_) if nothing_approved && matches!(specs::mode(&*head), Ok((SpecMode::Off, _))) => None,
            Err(error) => Some(Err(unreadable(error))),
        }
    });
    let approved = port.own(state, task_id).map(|root| ApprovedFiles::new(port, state, task, &root));
    state.specs_delivery_refusal(task, trees, &|path, base| approved.as_ref().is_none_or(|approved| approved.owed(path, base)))
}

/// The open pull request of `task` whose branch or commit the worktree at `root` has checked out.
fn pull_request_at<'a>(port: &dyn SpecWorktrees, state: &'a DomainState, task: &Task, root: &std::path::Path) -> Option<&'a PullRequest> {
    let (branch, head) = (port.checked_out_branch(root), port.head_commit(root).ok());
    let open = || state.open_prs(task).filter(|pr| of_own_repository(port, root, pr));
    open().find(|pr| branch.is_some() && pr.branch == branch).or_else(|| open().find(|pr| Some(&pr.head) == head.as_ref()))
}

/// The worktrees of `task` in the repository of its own worktree, all of them while either origin
/// is unknown.
fn own_repository_worktrees(port: &dyn SpecWorktrees, state: &DomainState, task: &TaskId) -> Vec<std::path::PathBuf> {
    let normalized = |origin: String| alondra_domain_model::normalize_pr_repository(&origin);
    let home = port.own(state, task).and_then(|own| port.origin(&own)).map(normalized);
    port.all(state, task).into_iter()
        .filter(|root| match (&home, port.origin(root).map(normalized)) {
            (Some(home), Some(origin)) => *home == origin,
            _ => true,
        })
        .collect()
}
