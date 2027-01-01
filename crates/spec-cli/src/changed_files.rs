// implements: spec-cli/changed-files
//! The changed files of a Probata project that no spec covers: one answer for `alondra spec
//! validate`, which continuous integration and releases run, and for Alondra's delivery.
use std::collections::BTreeSet;
use std::path::Path;
use std::process::{Command, Stdio};

use alondra_spec_engine::{Settings, matches};
use probata::{Workspace, coverage, impact, verify};

use crate::SETTINGS_PATH;

/// The roles of a fingerprint's inputs whose id is the path of a file.
const FILE_ROLES: &[&str] = &["test", "implementation", "runner-input", "runner", "package", "selector", "contract", "evidence", "code"];

/// The files a check reads.
pub fn files_of(check: &verify::Check) -> impl Iterator<Item = &str> {
    check.inputs.iter().filter(|input| FILE_ROLES.contains(&input.role.as_str())).map(|input| input.id.as_str())
}

/// What the marks of a file name: a rule and its method for a test, a component or a rule for code.
pub fn marks(path: &str, bytes: Option<Vec<u8>>) -> Vec<(String, Option<String>)> {
    let Some(text) = bytes.and_then(|bytes| String::from_utf8(bytes).ok()) else { return vec![] };
    let tests = coverage::scan_marks(path, &text).0.into_iter().map(|mark| (mark.reference, mark.method));
    tests.chain(impact::scan(path, &text).into_iter().map(|mark| (mark.reference, None))).collect()
}

/// The files of `changed`, as they are in the folder `root`, that no spec covers, in path order.
/// `checks` gives the checks of the project, and is asked only when a file could be left uncovered.
pub fn uncovered(root: &Path, workspace: &Workspace, settings: &Settings, changed: &BTreeSet<String>, checks: impl FnOnce() -> Result<BTreeSet<String>, String>) -> Result<Vec<String>, String> {
    let unnamed: Vec<&String> = changed.iter().filter(|path| !named(root, workspace, settings, path)).collect();
    if unnamed.is_empty() {
        return Ok(vec![]);
    }
    let read = checks()?;
    Ok(unnamed.into_iter().filter(|path| !read.contains(*path)).cloned().collect())
}

/// Whether the project says what `path` is: a spec, a file that carries a mark, one a component
/// exempts, or one the settings ignore. A file that is gone needs no one to say it.
fn named(root: &Path, workspace: &Workspace, settings: &Settings, path: &str) -> bool {
    path == SETTINGS_PATH
        || path.starts_with(&format!("{}/", settings.specs.dir))
        || [&settings.decisions, &settings.reference].into_iter().any(|folder| folder.enabled && path.starts_with(&format!("{}/", folder.dir)))
        || settings.specs.ignore.iter().any(|pattern| matches(pattern, path))
        || workspace.model.components.values().flat_map(|component| &component.exempt).any(|exempt| coverage::path_matches(&exempt.path, path))
        || read_by_a_runner(&workspace.model, path)
        || std::fs::read(root.join(path)).map_or(true, |bytes| !marks(path, Some(bytes)).is_empty())
}

/// Whether what runs the tests reads `path`: a runner, a file one of its `inputs` or `selectors`
/// names, a file of the package that runs it, or a `global` file: the complete run of Probata 0.14
/// rests on them without a check naming them.
fn read_by_a_runner(model: &probata::model::Model, path: &str) -> bool {
    let named = |prop: &probata::rules::Prop| match (&prop.name[..], &prop.value) {
        ("inputs" | "selectors", probata::rules::PValue::List(items)) => items.iter().any(|item| matches!(item, probata::rules::PValue::Text(pattern) if coverage::path_matches(pattern, path))),
        _ => false,
    };
    model.global.iter().any(|pattern| coverage::path_matches(pattern, path))
        || model.runners.values().any(|runner| runner.path == path || runner.settings.iter().any(named))
        || model.packages.values().any(|package| package.files().iter().any(|file| file.as_str() == path))
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git").arg("-C").arg(root).args(args).stdin(Stdio::null()).output().map_err(|error| format!("git did not run: {error}"))?;
    match output.status.success() {
        true => Ok(String::from_utf8_lossy(&output.stdout).into_owned()),
        false => Err(format!("git {}: {}", args[0], String::from_utf8_lossy(&output.stderr).trim())),
    }
}

/// The commit where the checkout at `root` leaves `base`, or the default branch of `origin` when
/// there is none; `None` when the checkout has nothing to be compared with.
pub(crate) fn compared_with(root: &Path, base: Option<&str>) -> Result<Option<String>, String> {
    let commit = |name: &str| git(root, &["rev-parse", "--verify", "--quiet", "--end-of-options", &format!("{name}^{{commit}}")]).map(|id| id.trim().to_owned());
    let base = match base {
        Some(name) => commit(name).map_err(|_| format!("git finds no commit `{name}`"))?,
        None => match ["refs/remotes/origin/HEAD", "refs/remotes/origin/main", "refs/remotes/origin/master"].into_iter().find_map(|name| commit(name).ok()) {
            Some(found) => found,
            None => return Ok(None),
        },
    };
    match git(root, &["merge-base", "HEAD", &base]) {
        Ok(fork) => Ok(Some(fork.trim().to_owned())),
        Err(why) => Err(format!("this checkout shares no commit with `{base}`: {why}")),
    }
}

/// The files of the folder `root` git tracks, and the new ones it does not ignore.
pub(crate) fn in_checkout(root: &Path) -> Result<BTreeSet<String>, String> {
    let listed = git(root, &["ls-files", "-z", "--cached", "--others", "--exclude-standard"])?;
    Ok(listed.split('\0').filter(|path| !path.is_empty()).map(str::to_owned).collect())
}

/// The paths that differ between the commit `from` and the files at `root` now, new files git does
/// not ignore included.
pub(crate) fn since(root: &Path, from: &str) -> Result<BTreeSet<String>, String> {
    let tracked = git(root, &["diff", "--name-only", "-z", "--no-renames", "--no-ext-diff", from, "--"])?;
    let new = git(root, &["ls-files", "-z", "--others", "--exclude-standard"])?;
    Ok(tracked.split('\0').chain(new.split('\0')).filter(|path| !path.is_empty()).map(str::to_owned).collect())
}
