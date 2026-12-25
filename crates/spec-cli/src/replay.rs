// implements: spec-cli
//! `alondra spec replay` and `alondra spec validate --why`: which validations a change re-opens and
//! which input made each stale, read from the versions git keeps.
use std::collections::BTreeMap;
use std::io::Write;

use alondra_spec_engine::{InputChange, Kind, MergeReopened, Project, Reach, Reopened, Report, Role, State, load, reopened, reopened_by_merge};
use anyhow::Result;

use crate::history::{Commit, History};

const KINDS: [Kind; 4] = [Kind::Suite, Kind::Adequate, Kind::Judged, Kind::Reference];
const COUNTED: [Kind; 5] = [Kind::Suite, Kind::Adequate, Kind::Judged, Kind::Reference, Kind::Passes];
const SHOWN_CHANGES: usize = 5;
const SEARCHED_COMMITS: usize = 20;
const SHORT: usize = 10;

fn short(id: &str) -> &str {
    &id[..id.len().min(SHORT)]
}

fn at(history: &dyn History, revision: &str) -> Option<Project> {
    let files = history.files(revision).ok()?;
    load(files.as_ref()).ok()
}

/// A string as JSON.
pub(crate) fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn changes_json(changes: &[InputChange]) -> String {
    let items: Vec<String> = changes
        .iter()
        .map(|change| {
            let through = change.through.as_deref().map_or("null".to_owned(), quoted);
            format!(
                "{{\"role\":{},\"name\":{},\"through\":{through},\"change\":{}}}",
                quoted(change.role.as_str()),
                quoted(&change.name),
                quoted(change.change.as_str())
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

fn described(change: &InputChange) -> String {
    let (role, name, what) = (change.role.as_str(), &change.name, change.change.as_str());
    match &change.through {
        Some(component) => trf!("{what} {role} {name} (through {component})", "{what} {role} {name} (a través de {component})"),
        None => format!("{what} {role} {name}"),
    }
}

/// Re-opened validations counted by kind and reach, and collateral ones by what changed.
#[derive(Default)]
struct Totals {
    by_kind: BTreeMap<(Kind, bool), usize>,
    causes: BTreeMap<Role, usize>,
}

impl Totals {
    fn add(&mut self, kind: Kind, reach: Reach, changes: &[InputChange]) {
        *self.by_kind.entry((kind, reach == Reach::Direct)).or_default() += 1;
        if reach == Reach::Collateral {
            let mut roles: Vec<Role> = changes.iter().map(|change| change.role).collect();
            roles.sort();
            roles.dedup();
            for role in roles {
                *self.causes.entry(role).or_default() += 1;
            }
        }
    }

    fn count(&self, kind: Option<Kind>, direct: bool) -> usize {
        self.by_kind.iter().filter(|((of, is_direct), _)| kind.is_none_or(|kind| kind == *of) && *is_direct == direct).map(|(_, count)| count).sum()
    }

    fn json(&self) -> String {
        let kinds: Vec<String> = COUNTED
            .iter()
            .map(|kind| format!("{}:{{\"direct\":{},\"collateral\":{}}}", quoted(kind.as_str()), self.count(Some(*kind), true), self.count(Some(*kind), false)))
            .collect();
        let causes: Vec<String> = self.causes.iter().map(|(role, count)| format!("{}:{count}", quoted(role.as_str()))).collect();
        format!(
            "{{\"direct\":{},\"collateral\":{},\"kinds\":{{{}}},\"collateral_causes\":{{{}}}}}",
            self.count(None, true),
            self.count(None, false),
            kinds.join(","),
            causes.join(",")
        )
    }

    fn write(&self, out: &mut dyn Write) -> Result<()> {
        let (direct, collateral) = (self.count(None, true), self.count(None, false));
        let all = direct + collateral;
        writeln!(out, "{}", trf!("Re-opened: {all} (direct {direct}, collateral {collateral})", "Reabiertas: {all} (directas {direct}, colaterales {collateral})"))?;
        for kind in COUNTED {
            let (direct, collateral) = (self.count(Some(kind), true), self.count(Some(kind), false));
            writeln!(out, "  {:<9}  {}", kind.as_str(), trf!("direct {direct}, collateral {collateral}", "directas {direct}, colaterales {collateral}"))?;
        }
        if !self.causes.is_empty() {
            writeln!(out, "{}", tr!("Collateral re-opens by what changed:", "Reaperturas colaterales por lo que cambió:"))?;
            let mut causes: Vec<(&Role, &usize)> = self.causes.iter().collect();
            causes.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
            for (role, count) in causes {
                writeln!(out, "  {:<14} {count}", role.as_str())?;
            }
        }
        Ok(())
    }
}

fn reopened_json(found: &[Reopened]) -> String {
    let items: Vec<String> = found
        .iter()
        .map(|item| {
            format!(
                "{{\"subject\":{},\"component\":{},\"kind\":{},\"reach\":{},\"changes\":{}}}",
                quoted(&item.subject),
                quoted(&item.component),
                quoted(item.kind.as_str()),
                quoted(item.reach.as_str()),
                changes_json(&item.changes)
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

/// For each commit of `range` on the line of first parents, the validations it re-opens against
/// its parent.
pub(crate) fn replay(history: &dyn History, range: &str, json: bool, out: &mut dyn Write) -> Result<i32> {
    let commits = history.first_parents(range)?;
    let mut previous: Option<(String, Option<Project>)> = None;
    let mut totals = Totals::default();
    let (mut read, mut unreadable) = (0, 0);
    let mut entries = Vec::new();
    for Commit { id, parent, title } in &commits {
        let before = match previous.take() {
            Some((previous_id, project)) if previous_id == *parent => project,
            _ => at(history, parent),
        };
        let after = at(history, id);
        let found = match (&before, &after) {
            (Some(before), Some(after)) => Some(reopened(before, after)),
            _ => None,
        };
        match &found {
            Some(found) => {
                read += 1;
                for item in found {
                    totals.add(item.kind, item.reach, &item.changes);
                }
                let direct = found.iter().filter(|item| item.reach == Reach::Direct).count();
                let collateral = found.len() - direct;
                if !json && !found.is_empty() {
                    writeln!(out, "{}  {}  {title}", short(id), trf!("direct {direct}, collateral {collateral}", "directas {direct}, colaterales {collateral}"))?;
                }
                entries.push(format!(
                    "{{\"commit\":{},\"parent\":{},\"title\":{},\"state\":\"read\",\"reopened\":{}}}",
                    quoted(id),
                    quoted(parent),
                    quoted(title),
                    reopened_json(found)
                ));
            }
            None => {
                unreadable += 1;
                if !json {
                    writeln!(out, "{}  {}  {title}", short(id), tr!("specs cannot be read here or in its parent", "las specs no se pueden leer aquí o en su padre"))?;
                }
                entries.push(format!(
                    "{{\"commit\":{},\"parent\":{},\"title\":{},\"state\":\"unreadable\",\"reopened\":[]}}",
                    quoted(id),
                    quoted(parent),
                    quoted(title)
                ));
            }
        }
        previous = Some((id.clone(), after));
    }
    if json {
        writeln!(
            out,
            "{{\"format\":1,\"range\":{},\"commits\":[{}],\"read\":{read},\"unreadable\":{unreadable},\"totals\":{}}}",
            quoted(range),
            entries.join(","),
            totals.json()
        )?;
    } else {
        let all = commits.len();
        writeln!(out, "{}", trf!("{all} commits: {read} read, {unreadable} whose specs cannot be read.", "{all} commits: {read} leídos, {unreadable} con specs que no se pueden leer."))?;
        totals.write(out)?;
    }
    Ok(crate::CLEAN)
}

fn side_json(side: Option<&alondra_spec_engine::MergeSide>) -> String {
    match side {
        None => "null".to_owned(),
        Some(side) => format!("{{\"reach\":{},\"changes\":{}}}", quoted(side.reach.as_str()), changes_json(&side.changes)),
    }
}

/// The validations a merge of `ours` and `theirs` re-opens against each side, and those no side's
/// validation covers.
pub(crate) fn replay_merge(history: &dyn History, ours: &str, theirs: &str, json: bool, out: &mut dyn Write) -> Result<i32> {
    let (ours, theirs) = (history.resolve(ours)?, history.resolve(theirs)?);
    let tree = history.merged(&ours, &theirs)?;
    let (Some(our_project), Some(their_project), Some(merged)) = (at(history, &ours), at(history, &theirs), at(history, &tree)) else {
        writeln!(out, "{}", tr!("The specs of a side or of the merge cannot be read.", "Las specs de un lado o de la mezcla no se pueden leer."))?;
        return Ok(crate::UNREADABLE);
    };
    let found = reopened_by_merge(&our_project, &their_project, &merged);
    let mut against_ours = Totals::default();
    let mut against_theirs = Totals::default();
    let mut neither = Totals::default();
    for item in &found {
        if let Some(side) = &item.ours {
            against_ours.add(item.kind, side.reach, &side.changes);
        }
        if let Some(side) = &item.theirs {
            against_theirs.add(item.kind, side.reach, &side.changes);
        }
        if item.reopened() {
            let changes: Vec<InputChange> = item.ours.iter().chain(item.theirs.iter()).flat_map(|side| side.changes.clone()).collect();
            neither.add(item.kind, item.reach(), &changes);
        }
    }
    if json {
        let items: Vec<String> = found
            .iter()
            .map(|item| {
                format!(
                    "{{\"subject\":{},\"component\":{},\"kind\":{},\"reopened\":{},\"reach\":{},\"ours\":{},\"theirs\":{}}}",
                    quoted(&item.subject),
                    quoted(&item.component),
                    quoted(item.kind.as_str()),
                    item.reopened(),
                    quoted(item.reach().as_str()),
                    side_json(item.ours.as_ref()),
                    side_json(item.theirs.as_ref())
                )
            })
            .collect();
        writeln!(
            out,
            "{{\"format\":1,\"ours\":{},\"theirs\":{},\"tree\":{},\"items\":[{}],\"against_ours\":{},\"against_theirs\":{},\"neither\":{}}}",
            quoted(&ours),
            quoted(&theirs),
            quoted(&tree),
            items.join(","),
            against_ours.json(),
            against_theirs.json(),
            neither.json()
        )?;
        return Ok(crate::CLEAN);
    }
    let (ours_short, theirs_short) = (short(&ours), short(&theirs));
    writeln!(out, "{}", trf!("Against {ours_short}:", "Frente a {ours_short}:"))?;
    against_ours.write(out)?;
    writeln!(out, "{}", trf!("Against {theirs_short}:", "Frente a {theirs_short}:"))?;
    against_theirs.write(out)?;
    writeln!(out, "{}", tr!("Covered by neither side's validations:", "Sin cubrir por las validaciones de ningún lado:"))?;
    neither.write(out)?;
    for item in found.iter().filter(|item| item.reopened()) {
        writeln!(out, "  {:<10} {:<10} {}", item.reach().as_str(), item.kind.as_str(), item.subject)?;
        write_merge_sides(item, out)?;
    }
    Ok(crate::CLEAN)
}

fn write_merge_sides(item: &MergeReopened, out: &mut dyn Write) -> Result<()> {
    for side in item.ours.iter().chain(item.theirs.iter()) {
        write_changes(&side.changes, "      ", out)?;
    }
    Ok(())
}

fn write_changes(changes: &[InputChange], indent: &str, out: &mut dyn Write) -> Result<()> {
    for change in changes.iter().take(SHOWN_CHANGES) {
        writeln!(out, "{indent}{}", described(change))?;
    }
    if changes.len() > SHOWN_CHANGES {
        let more = changes.len() - SHOWN_CHANGES;
        writeln!(out, "{indent}{}", trf!("and {more} more", "y {more} más"))?;
    }
    Ok(())
}

/// Why a stale validation is stale: the inputs that differ from the newest version of the
/// repository that holds a fingerprint the ledger recorded for it.
pub(crate) struct Why {
    pub subject: String,
    pub kind: Kind,
    /// The commit whose files gave a recorded fingerprint, or `None` when none of those searched did.
    pub baseline: Option<String>,
    pub changes: Vec<InputChange>,
}

/// Looks for each stale validation's recorded state in `HEAD` and in the commits that last
/// changed its ledger entry, and compares it with the current one.
pub(crate) fn explain(history: &dyn History, project: &Project, report: &Report) -> Vec<Why> {
    let mut loaded: BTreeMap<String, Option<Project>> = BTreeMap::new();
    let mut found = Vec::new();
    for item in report.items.iter().filter(|item| item.state == State::Stale && KINDS.contains(&item.kind)) {
        let recorded: Vec<String> = project.records(&item.subject, item.kind).into_iter().map(|record| record.inputs).collect();
        let mut candidates = vec!["HEAD".to_owned()];
        if let Some(path) = project.ledger_path(&item.subject, item.kind) {
            candidates.extend(history.changed(&path, SEARCHED_COMMITS).unwrap_or_default());
        }
        let mut why = Why { subject: item.subject.clone(), kind: item.kind, baseline: None, changes: Vec::new() };
        for candidate in candidates {
            let Some(before) = loaded.entry(candidate.clone()).or_insert_with(|| at(history, &candidate)) else { continue };
            let Some(fingerprint) = before.fingerprint(&item.subject, item.kind) else { continue };
            if recorded.contains(&fingerprint) {
                why.baseline = Some(history.resolve(&candidate).unwrap_or(candidate));
                why.changes = project.why(before, &item.subject, item.kind).unwrap_or_default();
                break;
            }
        }
        found.push(why);
    }
    found
}

pub(crate) fn why_json(found: &[Why]) -> String {
    let items: Vec<String> = found
        .iter()
        .map(|why| {
            format!(
                "{{\"subject\":{},\"kind\":{},\"baseline\":{},\"changes\":{}}}",
                quoted(&why.subject),
                quoted(why.kind.as_str()),
                why.baseline.as_deref().map_or("null".to_owned(), quoted),
                changes_json(&why.changes)
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

pub(crate) fn write_why(why: &Why, out: &mut dyn Write) -> Result<()> {
    match &why.baseline {
        None => writeln!(out, "    {}", tr!("why: no commit searched holds a fingerprint the ledger recorded", "por qué: ningún commit revisado tiene una huella que el ledger registró"))?,
        Some(_) if why.changes.is_empty() => writeln!(out, "    {}", tr!("why: nothing it rests on changed", "por qué: no cambió nada de lo que la sostiene"))?,
        Some(baseline) => {
            let baseline = short(baseline);
            writeln!(out, "    {}", trf!("why, since {baseline}:", "por qué, desde {baseline}:"))?;
            write_changes(&why.changes, "      ", out)?;
        }
    }
    Ok(())
}
