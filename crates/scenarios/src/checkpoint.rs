// implements: antigravity
//! What a checkpoint records and how it is compared with what the case accepted: the views by
//! client and language, normalized so that nothing that changes from run to run is in them, and
//! the pushes sent since the last checkpoint. Instants stay as the daemon wrote them: the virtual
//! clock moves only when a step moves it, so each one is the same in every run.

pub use alondrad::push_transport::SentPush;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

pub type Files = BTreeMap<String, String>;

/// The pushes a phone is left with: every alert in the order sent, then the last retraction and
/// the last badge, which carry the whole queue. Whether a burst of cards leaving the queue settles
/// into one of those pushes or two, and which of the two goes last, depends on how the daemon's
/// threads race the paused clock; what the phone ends with does not. The alerts of cards leave
/// through the outbox and the notices about accounts through the usage pause, which race in the same
/// way when both speak at one instant: there, and only there, the cards are read first.
pub fn settled(sent: &[SentPush]) -> Vec<&SentPush> {
    let last_of = |delivery: &str| sent.iter().rev().find(|push| push.delivery == delivery);
    let mut alerts: Vec<&SentPush> = sent.iter().filter(|push| !matches!(push.delivery, "badge" | "background")).collect();
    for together in alerts.chunk_by_mut(|one, next| one.at == next.at) {
        together.sort_by_key(|push| push.payload.pointer("/alondra/card").is_none());
    }
    alerts.into_iter().chain(last_of("background")).chain(last_of("badge")).collect()
}

/// Keys whose values differ from run to run without meaning anything to a reader.
const VOLATILE: &[&str] = &["data_epoch", "version", "cursor"];

/// The ids the daemon draws at random (`sdk-` and sixteen hex digits, the node of a task) and the
/// revision that ends the id of a row (`@25`), with the 64 hex digits of the state stamp or the run
/// of the orchestrator an action carries after it: they differ from run to run and say nothing to a
/// reader.
fn mask_ids(text: &str) -> String {
    let mut masked = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['@', 's']) {
        masked.push_str(&rest[..at]);
        let tail = &rest[at..];
        let digits = tail.strip_prefix('@').map(|after| after.bytes().take_while(u8::is_ascii_digit).count()).unwrap_or(0);
        let hex = tail.strip_prefix("sdk-").map(|after| after.bytes().take_while(u8::is_ascii_hexdigit).count()).unwrap_or(0);
        if digits > 0 {
            masked.push_str("@<revision>");
            rest = &tail[1 + digits..];
            let stamp = rest.strip_prefix('~').map(|after| after.bytes().take_while(u8::is_ascii_hexdigit).count()).unwrap_or(0);
            if stamp == 64 {
                masked.push_str("~<stamp>");
                rest = &rest[1 + stamp..];
            } else if let Some(after) = rest.strip_prefix('~').filter(|after| starts_with_uuid(after)) {
                masked.push_str("~<run>");
                rest = &after[UUID_LENGTH..];
            }
        } else if hex >= 16 {
            masked.push_str("<node>");
            rest = &tail[4 + hex..];
        } else {
            masked.push_str(&tail[..1]);
            rest = &tail[1..];
        }
    }
    masked.push_str(rest);
    masked
}

const UUID_LENGTH: usize = 36;

fn starts_with_uuid(text: &str) -> bool {
    text.len() >= UUID_LENGTH
        && text.bytes().take(UUID_LENGTH).enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

/// A host-lost card ends its id with the revision the domain was at when it was put (`host-lost-t1-44`).
/// Under load other events come first and move it, so the revision is masked like the one of a row.
fn mask_host_lost_revision(text: &str) -> String {
    const PREFIX: &str = "host-lost-";
    let mut masked = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(PREFIX) {
        let id_start = at + PREFIX.len();
        let id_length = rest[id_start..].bytes().take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'-').count();
        let id = &rest[id_start..id_start + id_length];
        masked.push_str(&rest[..id_start]);
        match id.rsplit_once('-') {
            Some((task, revision)) if !revision.is_empty() && revision.bytes().all(|byte| byte.is_ascii_digit()) => {
                masked.push_str(task);
                masked.push_str("-<revision>");
            }
            _ => masked.push_str(id),
        }
        rest = &rest[id_start + id_length..];
    }
    masked.push_str(rest);
    masked
}

/// The folder a scenario runs in is new on every run, so the paths inside it keep only what follows it;
/// the program that plays the case, which a node's command runs again, is wherever the build put it.
pub fn normalize(value: &mut Value, scenario_folder: &str) {
    match value {
        Value::String(text) => {
            let unrooted = text.replace(scenario_folder, "<scenario>").replace(&crate::fake_command::program(), "<runner>");
            *text = mask_ids(&mask_host_lost_revision(&unrooted));
        }
        Value::Object(map) => {
            for (key, inner) in map.iter_mut() {
                if VOLATILE.contains(&key.as_str()) && inner.is_string() {
                    *inner = Value::String(format!("<{key}>"));
                } else {
                    normalize(inner, scenario_folder);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| normalize(item, scenario_folder)),
        _ => {}
    }
}

pub fn render(value: &Value) -> String {
    let mut text = serde_json::to_string_pretty(value).expect("a json value renders");
    text.push('\n');
    text
}

/// A line-by-line difference, readable in a terminal: removed lines with `-`, added ones with `+`.
pub fn diff(accepted: &str, found: &str) -> String {
    let accepted: Vec<&str> = accepted.lines().collect();
    let found: Vec<&str> = found.lines().collect();
    let mut out = String::new();
    let mut shown = 0;
    for index in 0..accepted.len().max(found.len()) {
        let (old, new) = (accepted.get(index), found.get(index));
        if old == new {
            continue;
        }
        if shown == 40 {
            out.push_str("… more differences\n");
            break;
        }
        shown += 1;
        out.push_str(&format!("line {}:\n", index + 1));
        if let Some(old) = old {
            out.push_str(&format!("- {old}\n"));
        }
        if let Some(new) = new {
            out.push_str(&format!("+ {new}\n"));
        }
    }
    out
}

/// The accepted files of one checkpoint, as they are in `cases/<case>/checkpoints/<name>/`.
pub fn accepted(case: &Path, name: &str) -> Files {
    let directory = case.join("checkpoints").join(name);
    let mut files = Files::new();
    if let Ok(entries) = std::fs::read_dir(directory) {
        for entry in entries.flatten() {
            if let Ok(text) = std::fs::read_to_string(entry.path()) {
                files.insert(entry.file_name().to_string_lossy().into_owned(), text);
            }
        }
    }
    files
}

pub fn compare(accepted: &Files, found: &Files) -> BTreeMap<String, String> {
    let mut differences = BTreeMap::new();
    for name in accepted.keys().chain(found.keys()) {
        let (old, new) = (accepted.get(name), found.get(name));
        if old != new {
            let text = match (old, new) {
                (Some(old), Some(new)) => diff(old, new),
                (None, Some(_)) => "not accepted yet; run `bazel run //crates/scenarios:accept -- <case>`".to_owned(),
                (Some(_), None) => "accepted, but no longer read".to_owned(),
                (None, None) => unreachable!("the name comes from one of the two"),
            };
            differences.insert(name.clone(), text);
        }
    }
    differences
}

pub fn write(case: &Path, name: &str, found: &Files) -> std::io::Result<()> {
    let directory = case.join("checkpoints").join(name);
    if directory.exists() {
        std::fs::remove_dir_all(&directory)?;
    }
    std::fs::create_dir_all(&directory)?;
    for (file, text) in found {
        std::fs::write(directory.join(file), text)?;
    }
    Ok(())
}
