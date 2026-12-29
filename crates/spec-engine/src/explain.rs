// implements: spec-engine-lint
use std::collections::{BTreeMap, BTreeSet};

use crate::fingerprint::{self, Line, Origin};
use crate::{Change, InputChange, Kind, MergeReopened, MergeSide, Project, Reach, Reopened, Role};

type Key = (Role, String, Option<String>);

struct Diff<'a> {
    before: &'a Project,
    after: &'a Project,
    opened: &'a mut Opened,
    changes: Vec<InputChange>,
}

impl Diff<'_> {
    /// Compares two sets of lines. A component whose fingerprint differs is opened into its own
    /// lines; one reached from another component counts as a dependency of the validation.
    fn lines(&mut self, old: &[Line], new: &[Line], through: Option<&str>, dependency: bool) {
        let plain = |lines: &[Line]| {
            let mut found: BTreeMap<Key, Vec<String>> = BTreeMap::new();
            for line in lines {
                if let Origin::Input(role) = line.origin {
                    let role = match role {
                        Role::Owned | Role::Input | Role::Rest if dependency => Role::Dependency,
                        role => role,
                    };
                    found.entry((role, line.name.clone(), through.map(str::to_string))).or_default().push(line.digest.clone());
                }
            }
            for digests in found.values_mut() {
                digests.sort();
            }
            found
        };
        let components = |lines: &[Line]| -> BTreeMap<String, String> {
            lines
                .iter()
                .filter_map(|line| match &line.origin {
                    Origin::Component(id) => Some((id.clone(), line.digest.clone())),
                    Origin::Input(_) => None,
                })
                .collect()
        };
        let (old_plain, new_plain) = (plain(old), plain(new));
        let keys: BTreeSet<&Key> = old_plain.keys().chain(new_plain.keys()).collect();
        for key in keys {
            let change = match (old_plain.get(key), new_plain.get(key)) {
                (Some(_), None) => Change::Removed,
                (None, Some(_)) => Change::Added,
                (Some(old), Some(new)) if old != new => Change::Changed,
                _ => continue,
            };
            let (role, name, through) = key.clone();
            self.changes.push(InputChange { role, name, through, change });
        }
        let (old_components, new_components) = (components(old), components(new));
        let ids: BTreeSet<&String> = old_components.keys().chain(new_components.keys()).collect();
        for id in ids {
            let change = match (old_components.get(id), new_components.get(id)) {
                (Some(_), None) => Change::Removed,
                (None, Some(_)) => Change::Added,
                (Some(old), Some(new)) if old != new => {
                    let key = (id.clone(), dependency || through.is_some());
                    if !self.opened.contains_key(&key) {
                        self.opened.insert(key.clone(), Vec::new());
                        let old = fingerprint::component_inputs(self.before, id);
                        let new = fingerprint::component_inputs(self.after, id);
                        let mut inner = Diff { before: self.before, after: self.after, opened: &mut *self.opened, changes: Vec::new() };
                        inner.lines(&old, &new, Some(id), key.1);
                        let found = inner.changes;
                        self.opened.insert(key.clone(), found);
                    }
                    self.changes.extend(self.opened.get(&key).cloned().unwrap_or_default());
                    continue;
                }
                _ => continue,
            };
            self.changes.push(InputChange { role: Role::Dependency, name: id.clone(), through: None, change });
        }
    }
}

/// What changed inside each component between two versions, by component and whether it is
/// reached as a dependency, kept while one pair of versions is compared.
type Opened = BTreeMap<(String, bool), Vec<InputChange>>;

pub(crate) fn why(before: &Project, after: &Project, subject: &str, kind: Kind) -> Option<Vec<InputChange>> {
    why_with(before, after, subject, kind, &mut Opened::new())
}

fn why_with(before: &Project, after: &Project, subject: &str, kind: Kind, opened: &mut Opened) -> Option<Vec<InputChange>> {
    let old = fingerprint::inputs(before, subject, kind)?;
    let new = fingerprint::inputs(after, subject, kind)?;
    let mut diff = Diff { before, after, opened, changes: Vec::new() };
    diff.lines(&old, &new, None, false);
    let mut changes = diff.changes;
    changes.sort_by(|a, b| (a.role, &a.name, &a.through, a.change).cmp(&(b.role, &b.name, &b.through, b.change)));
    changes.dedup();
    Some(changes)
}

/// Whether a change of an input of this role changes what a validation of this kind is about.
pub(crate) fn is_direct(kind: Kind, role: Role) -> bool {
    match kind {
        Kind::Suite => matches!(role, Role::SuiteCommand | Role::SuitePattern | Role::SuiteTest),
        Kind::Adequate => matches!(role, Role::Scenario | Role::Background | Role::ScenarioPart | Role::TestFunction | Role::TestFile),
        Kind::Judged => matches!(role, Role::Scenario | Role::ScenarioPart | Role::Evidence),
        Kind::Reference => matches!(role, Role::SectionText | Role::Explained),
        Kind::Passes => false,
    }
}

pub(crate) fn reach(kind: Kind, changes: &[InputChange]) -> Reach {
    match changes.iter().any(|change| is_direct(kind, change.role)) {
        true => Reach::Direct,
        false => Reach::Collateral,
    }
}

/// Every validation a project records, as subject, component and kind.
fn validations(project: &Project) -> Vec<(String, String, Kind)> {
    let mut found = Vec::new();
    for component in &project.components {
        for suite in &component.suites {
            found.push((format!("{}/{}", component.id, suite.id), component.id.clone(), Kind::Suite));
        }
    }
    let declared: BTreeSet<&str> = project.markers.iter().map(|marker| marker.scenario.as_str()).collect();
    for loaded in &project.specs {
        for scenario in &loaded.spec.scenarios {
            let subject = format!("{}/{}", loaded.spec.id, scenario.id);
            if declared.contains(subject.as_str()) {
                found.push((subject.clone(), loaded.component.clone(), Kind::Adequate));
            }
            if scenario.judgment.is_some() {
                found.push((subject, loaded.component.clone(), Kind::Judged));
            }
        }
    }
    for section in &project.sections {
        found.push((section.id.clone(), String::new(), Kind::Reference));
    }
    found
}

fn side(before: &Project, after: &Project, subject: &str, kind: Kind, opened: &mut Opened) -> MergeSide {
    let changes = why_with(before, after, subject, kind, opened).unwrap_or_default();
    MergeSide { reach: reach(kind, &changes), changes }
}

pub(crate) fn reopened(before: &Project, after: &Project) -> Vec<Reopened> {
    let mut found = Vec::new();
    let mut opened = Opened::new();
    for (subject, component, kind) in validations(after) {
        let (Some(old), Some(new)) = (before.fingerprint(&subject, kind), after.fingerprint(&subject, kind)) else { continue };
        if old == new {
            continue;
        }
        let MergeSide { reach, changes } = side(before, after, &subject, kind, &mut opened);
        found.push(Reopened { subject, component, kind, reach, changes });
    }
    let suites: BTreeMap<String, Reach> = found.iter().filter(|item| item.kind == Kind::Suite).map(|item| (item.subject.clone(), item.reach)).collect();
    for (subject, component, reach) in passes(after, &suites) {
        found.push(Reopened { subject, component, kind: Kind::Passes, reach, changes: Vec::new() });
    }
    found
}

/// The scenarios whose tests a re-opened suite holds, so that whether they pass is open again:
/// direct when one of those suites was re-opened directly.
fn passes(project: &Project, reopened_suites: &BTreeMap<String, Reach>) -> Vec<(String, String, Reach)> {
    let mut found = Vec::new();
    for loaded in &project.specs {
        for scenario in &loaded.spec.scenarios {
            let subject = format!("{}/{}", loaded.spec.id, scenario.id);
            let paths: Vec<&str> = project.markers.iter().filter(|marker| marker.scenario == subject).map(|marker| marker.path.as_str()).collect();
            let mut reaches = project.components.iter().flat_map(|component| {
                component
                    .suites
                    .iter()
                    .filter(|suite| paths.iter().any(|path| suite.tests.iter().any(|pattern| crate::pattern::matches(pattern, path))))
                    .filter_map(|suite| reopened_suites.get(&format!("{}/{}", component.id, suite.id)).copied())
            });
            let Some(first) = reaches.next() else { continue };
            let reach = if first == Reach::Direct || reaches.any(|reach| reach == Reach::Direct) { Reach::Direct } else { Reach::Collateral };
            found.push((subject, loaded.component.clone(), reach));
        }
    }
    found
}

pub(crate) fn reopened_by_merge(ours: &Project, theirs: &Project, merged: &Project) -> Vec<MergeReopened> {
    let mut found = Vec::new();
    let (mut opened_ours, mut opened_theirs) = (Opened::new(), Opened::new());
    for (subject, component, kind) in validations(merged) {
        let Some(now) = merged.fingerprint(&subject, kind) else { continue };
        let against = |side_project: &Project, opened: &mut Opened| match side_project.fingerprint(&subject, kind) {
            Some(fingerprint) if fingerprint != now => Some(side(side_project, merged, &subject, kind, opened)),
            _ => None,
        };
        let (against_ours, against_theirs) = (against(ours, &mut opened_ours), against(theirs, &mut opened_theirs));
        if against_ours.is_none() && against_theirs.is_none() {
            continue;
        }
        let (in_ours, in_theirs) = (ours.fingerprint(&subject, kind).is_some(), theirs.fingerprint(&subject, kind).is_some());
        found.push(MergeReopened { subject, component, kind, ours: against_ours, theirs: against_theirs, in_ours, in_theirs });
    }
    let against = |pick: fn(&MergeReopened) -> Option<&MergeSide>| -> BTreeMap<String, Reach> {
        found.iter().filter(|item| item.kind == Kind::Suite).filter_map(|item| pick(item).map(|side| (item.subject.clone(), side.reach))).collect()
    };
    let (against_ours, against_theirs) = (against(|item| item.ours.as_ref()), against(|item| item.theirs.as_ref()));
    let derived = |suites: &BTreeMap<String, Reach>| -> BTreeMap<String, (String, Reach)> {
        passes(merged, suites).into_iter().map(|(subject, component, reach)| (subject, (component, reach))).collect()
    };
    let (by_ours, by_theirs) = (derived(&against_ours), derived(&against_theirs));
    let subjects: BTreeSet<&String> = by_ours.keys().chain(by_theirs.keys()).collect();
    let mut derived_items = Vec::new();
    for subject in subjects {
        let side = |by: &BTreeMap<String, (String, Reach)>| by.get(subject).map(|(_, reach)| MergeSide { reach: *reach, changes: Vec::new() });
        let component = by_ours.get(subject).or_else(|| by_theirs.get(subject)).map(|(component, _)| component.clone()).unwrap_or_default();
        derived_items.push(MergeReopened {
            subject: subject.clone(),
            component,
            kind: Kind::Passes,
            ours: side(&by_ours),
            theirs: side(&by_theirs),
            in_ours: ours.markers.iter().any(|marker| marker.scenario == *subject),
            in_theirs: theirs.markers.iter().any(|marker| marker.scenario == *subject),
        });
    }
    found.extend(derived_items);
    found
}
