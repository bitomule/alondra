// implements: spec-reading
// implements: merge-queue/queue
//! The components a commit of a Probata project changes, by which the merge queue tells which
//! changes clash. Everything is read from git: nothing is checked out or written.
use crate::git_run::{failure, run_git};
use crate::probata_reading::settings;
use crate::spec_worktree::{Commit, GitSpecWorktrees};
use alondra_domain_model::specs::{engine, Files};
use alondra_engine_ports::probata_reading::{ProbataChanges, ProbataUnread};
use alondra_engine_ports::spec_worktrees::SpecWorktrees;
use alondra_spec_cli::changed_files::marks;
use probata::model::{Component, Model};
use probata::{rules, Source};
use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

const GREP_LIMIT: Duration = Duration::from_secs(30);

/// The components of the files `commit` changed since it left `base`: those their marks name,
/// before or after the change; else the one of their specs folder; else those whose checks read
/// them.
pub(crate) fn changes(root: &Path, commit: &str, base: &str) -> Result<ProbataChanges, ProbataUnread> {
    changes_of(root, commit, base).map_err(ProbataUnread::Failed)
}

fn model_at(root: &Path, commit: &str, dir: &str) -> Result<Model, String> {
    let workspace = probata::read(&Source::Commit(commit), &[root.join(dir)], root)?;
    let wrong = workspace.errors().next().map(|error| format!("the specs cannot be read: {}", error.message));
    match wrong {
        Some(wrong) => Err(wrong),
        None => Ok(workspace.model),
    }
}

fn changes_of(root: &Path, commit: &str, base: &str) -> Result<ProbataChanges, String> {
    let fork = GitSpecWorktrees.merge_base(root, commit, base)?;
    let (before, after) = (Commit::of(root, &fork)?, Commit::of(root, commit)?);
    let settings = settings(&after)?;
    let models = [model_at(root, &fork, &settings.specs.dir)?, model_at(root, commit, &settings.specs.dir)?];
    let mut found = ProbataChanges::default();
    for model in &models {
        for component in model.components.values() {
            let rests = rests_on(model, component);
            if !rests.is_empty() {
                found.rests.entry(component.id.clone()).or_default().extend(rests);
            }
        }
    }
    let specs = format!("{}/", settings.specs.dir.trim_end_matches('/'));
    for path in GitSpecWorktrees.changed(root, &fork, commit)? {
        if settings.specs.ignore.iter().any(|pattern| engine::matches(pattern, &path)) {
            continue;
        }
        let inside = path.strip_prefix(&specs);
        if inside == Some("probata.toml") || models.iter().any(|model| model.global.iter().any(|pattern| named_by(pattern, &path))) {
            found.everything = Some(path);
            continue;
        }
        if let Some(inside) = inside {
            if let Some((folder, _)) = inside.split_once('/') && (models.iter().any(|model| model.components.contains_key(folder)) || after.read(&path).is_none()) {
                found.changed.insert(folder.to_owned());
                continue;
            }
        } else {
            let marked: Vec<String> = [before.read(&path), after.read(&path)].into_iter()
                .flat_map(|bytes| marks(&path, bytes)).map(|(reference, _)| component_of(&reference)).collect();
            if !marked.is_empty() {
                found.changed.extend(marked);
                continue;
            }
        }
        for model in &models {
            for component in model.components.values() {
                if names(model, component, &path) || runs_with(model, component, &path) && tested(root, commit, &specs, &component.id)? {
                    found.changed.insert(component.id.clone());
                }
            }
        }
    }
    Ok(found)
}

fn component_of(reference: &str) -> String {
    reference.split('/').next().unwrap_or(reference).to_owned()
}

fn named_by(pattern: &str, path: &str) -> bool {
    probata::coverage::path_matches(pattern, path)
}

/// The other components a judgment of `component` rests on: those it depends on, for the
/// composition of a parent rule; those of the rules a judged convention is checked on; and those of
/// the decisions its judged rules rest on.
fn rests_on(model: &Model, component: &Component) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for rule in &component.rules {
        if rule.has_children {
            found.extend(component.depends.iter().map(|on| on.component.clone()));
        }
        let judged: Vec<_> = rule.methods().into_iter().flatten().filter_map(|method| model.judged.get(method)).collect();
        if judged.is_empty() {
            continue;
        }
        found.extend(rule.rests_on.iter().map(|link| component_of(&link.path)));
        if judged.iter().any(|judging| !judging.looks_at_files()) {
            found.extend(probata::conventions::subjects(model, component, rule).into_iter().map(|(subject, _)| subject.id.clone()));
        }
    }
    found.remove(&component.id);
    found
}

/// Whether the specs of `component` name `path`: an asset or evidence of a rule, a contract of
/// what it depends on, or the instructions of one of its judges.
fn names(model: &Model, component: &Component, path: &str) -> bool {
    let listed = component.rules.iter().flat_map(|rule| ["assets", "evidence"].into_iter().flat_map(move |name| rules::texts(rule, name)));
    let contracts = component.depends.iter().filter_map(|on| model.components.get(&on.component))
        .flat_map(|on| &on.boundaries).filter_map(probata::boundaries::contract);
    listed.chain(contracts).any(|pattern| named_by(&pattern, path))
        || methods(component).any(|method| model.judged.get(method).is_some_and(|judging| judging.instructions.as_deref() == Some(path)))
}

/// Whether what runs the tests of `component` reads `path`: its program or one of its inputs.
fn runs_with(model: &Model, component: &Component, path: &str) -> bool {
    methods(component).filter_map(|method| model.runners.get(method))
        .any(|runner| runner.path == path || inputs(&runner.settings).any(|pattern| named_by(pattern, path)))
}

fn methods(component: &Component) -> impl Iterator<Item = &str> {
    component.rules.iter().flat_map(|rule| rule.methods().into_iter().flatten())
        .chain(component.machines.iter().flat_map(|machine| machine.methods()))
}

/// Whether a test of `commit` names `component`: what runs the tests reads nothing for one without.
fn tested(root: &Path, commit: &str, specs: &str, component: &str) -> Result<bool, String> {
    let mark = format!("{}: {component}/", "spec");
    let outside = format!(":(exclude){specs}");
    let found = run_git(root, &["grep", "--quiet", "--fixed-strings", "-e", &mark, commit, "--", ".", &outside], &[], GREP_LIMIT)?;
    match found.code {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(failure("grep", &found)),
    }
}

fn inputs(settings: &[rules::Prop]) -> impl Iterator<Item = &str> {
    settings.iter().filter(|prop| matches!(prop.name.as_str(), "inputs" | "selectors")).flat_map(|prop| match &prop.value {
        rules::PValue::List(items) => items.as_slice(),
        _ => &[],
    }).filter_map(|item| match item {
        rules::PValue::Text(text) => Some(text.as_str()),
        _ => None,
    })
}
