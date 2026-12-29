//! What Settings, the quiet line, `alondra update` and `alondra doctor` say of the programs.
// implements: program-updates
use super::{known_problem, CheckError, Next, Offer, Outcome, Program, Record};
use crate::model_catalog::Catalog;
use crate::text::{t, tf, Lang};
use crate::Millis;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Update,
    Cancel,
    /// Update again after one that failed.
    Retry,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub program: Program,
    pub version: String,
    pub text: String,
    /// The installed version's known problem and why the last check failed.
    pub notes: Vec<String>,
    pub action: Option<Action>,
    /// The versions `text` does not name: the installed one and the one offered or being installed.
    pub versions: Option<String>,
    /// When the update `text` tells the end of ended.
    pub finished_at: Option<Millis>,
}

/// The versions a row's text already names.
#[derive(Clone, Copy)]
enum Names {
    Neither,
    Installed,
    InstalledAndNext,
}

/// The row of an installed program. `next` is what [`Record::next`] says of it right now.
pub fn row(record: &Record, program: Program, installed: &str, known_install: bool, next: Next, catalog: &Catalog, lang: Lang) -> Row {
    let entry = record.program(program);
    let mut notes: Vec<String> = known_problem_line(program, installed, catalog, lang).into_iter().collect();
    if known_install && let Some(error) = entry.and_then(|entry| entry.error) {
        notes.push(check_failed(error, lang));
    }
    let to = match record.under_way(program) {
        Some(update) => update.to.clone(),
        None => match record.offer(program, installed, catalog) {
            Offer::Available { version, .. } if known_install => Some(version),
            _ => None,
        },
    };
    let row = |text: String, action, names: Names| {
        let versions = match (names, &to) {
            (Names::InstalledAndNext, _) => None,
            (_, Some(to)) => Some(format!("{installed} → {to}")),
            (Names::Neither, None) => (!installed.is_empty()).then(|| installed.to_owned()),
            (Names::Installed, None) => None,
        };
        Row { program, version: installed.to_owned(), text, notes: notes.clone(), action, versions, finished_at: None }
    };
    match next {
        Next::Turns(turns) => return row(updates_when_turns_end(turns, lang), Some(Action::Cancel), Names::Neither),
        Next::AfterProgram(other) => {
            return row(tf!(lang, "Updates after {other}", "Se actualiza después de {other}", other = other.name()), Some(Action::Cancel), Names::Neither);
        }
        Next::Installing if record.under_way(program).is_some_and(|update| update.updater.is_some()) => {
            return row(t!(lang, "Updating…", "Actualizando…").to_owned(), None, Names::Neither);
        }
        Next::Installing => {
            let cancel = record.under_way(program).is_some_and(|update| !update.launched).then_some(Action::Cancel);
            return row(preparing(lang).to_owned(), cancel, Names::Neither);
        }
        Next::Start | Next::AnotherWindow => return row(preparing(lang).to_owned(), Some(Action::Cancel), Names::Neither),
        Next::Nothing => {}
    }
    if !known_install {
        return row(unknown_install(lang), None, Names::Neither);
    }
    let offered = record.offer(program, installed, catalog);
    let update = matches!(offered, Offer::Available { .. }).then_some(Action::Update);
    let retry = update.map(|_| Action::Retry);
    if let Some(entry) = entry
        && let Some(last) = &entry.last
    {
        let newer_offer = matches!(&offered, Offer::Available { version, .. } if entry.failed.as_ref() != Some(version));
        let said = outcome_text(program, &last.outcome, lang);
        let ended = |text, action, names| Row { finished_at: Some(last.at), ..row(text, action, names) };
        match &last.outcome {
            Outcome::Updated { from, to } if !matches!(offered, Offer::Available { .. } | Offer::Failing { .. }) => {
                let names = if from == installed || to == installed { Names::Installed } else { Names::Neither };
                return ended(said, update, names);
            }
            Outcome::AnotherWindow | Outcome::NoAnswer => return ended(said, retry, Names::Neither),
            Outcome::Unchanged { .. } | Outcome::UpdaterFailed { .. } | Outcome::TimedOut | Outcome::CutOff if !newer_offer => {
                return ended(format!("{installed} · {said}"), retry, Names::Installed);
            }
            _ => {}
        }
    }
    let (text, names) = match offered {
        Offer::Unknown if entry.is_some_and(|entry| entry.checked_at.is_some()) => {
            (t!(lang, "Can't tell the newest version", "No se puede saber la última versión").to_owned(), Names::Neither)
        }
        Offer::Unknown => (installed.to_owned(), Names::Installed),
        Offer::UpToDate => (tf!(lang, "{installed} · up to date", "{installed} · al día", installed = installed), Names::Installed),
        Offer::Available { version, models } if models.is_empty() => (
            tf!(lang, "{installed} · {version} available", "{installed} · {version} disponible", installed = installed, version = version),
            Names::InstalledAndNext,
        ),
        Offer::Available { version, models } => (
            tf!(lang, "{installed} · {version} available, with {models}",
                "{installed} · {version} disponible, con {models}", installed = installed, version = version, models = listed(&models, lang)),
            Names::InstalledAndNext,
        ),
        Offer::Failing { version, reason } => (not_offered(&version, &reason, lang), Names::Neither),
    };
    row(text, update, names)
}

fn preparing(lang: Lang) -> &'static str {
    t!(lang, "Preparing the update…", "Preparando la actualización…")
}

fn listed(names: &[String], lang: Lang) -> String {
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [first @ .., last] => format!("{} {} {last}", first.join(", "), t!(lang, "and", "y")),
    }
}

fn turns_end(turns: usize, lang: Lang) -> String {
    match turns {
        1 => t!(lang, "1 turn ends", "acabe 1 turno").to_owned(),
        _ => tf!(lang, "{turns} turns end", "acaben {turns} turnos", turns = turns),
    }
}

fn updates_when_turns_end(turns: usize, lang: Lang) -> String {
    tf!(lang, "Updates when {ends}", "Se actualiza cuando {ends}", ends = turns_end(turns, lang))
}

fn unknown_install(lang: Lang) -> String {
    t!(lang, "Alondra does not know how it was installed: update it where you installed it",
        "Alondra no sabe cómo se instaló: actualízalo donde lo instalaste").to_owned()
}

pub fn not_offered(version: &str, reason: &str, lang: Lang) -> String {
    tf!(lang, "{version} is not offered: {reason}", "La {version} no se ofrece: {reason}", version = version, reason = reason)
}

/// The warning of Settings and `alondra doctor` for a failing version that is already installed.
pub fn known_problem_line(program: Program, installed: &str, catalog: &Catalog, lang: Lang) -> Option<String> {
    let reason = known_problem(program, installed, catalog)?;
    Some(tf!(lang, "{version} has a known problem: {reason}", "La {version} tiene un problema conocido: {reason}",
        version = installed, reason = reason))
}

pub fn check_failed(error: CheckError, lang: Lang) -> String {
    let why = match error {
        CheckError::NoNetwork => t!(lang, "there is no network", "no hay red").to_owned(),
        CheckError::Server(status) => tf!(lang, "the server answered {status}", "el servidor respondió {status}", status = status),
        CheckError::NoVersion => t!(lang, "the answer holds no version", "la respuesta no trae ninguna versión").to_owned(),
        CheckError::TooLarge => t!(lang, "the answer is over 1 MiB", "la respuesta pasa de 1 MiB").to_owned(),
    };
    tf!(lang, "The last check failed: {why}", "La última comprobación falló: {why}", why = why)
}

fn failure_reason(outcome: &Outcome, lang: Lang) -> Option<String> {
    Some(match outcome {
        Outcome::Unchanged { version } => tf!(lang, "it is still {version}", "sigue la {version}", version = version),
        Outcome::UpdaterFailed { line } => line.clone(),
        Outcome::TimedOut => t!(lang, "it did not finish within 20 minutes", "no terminó en 20 minutos").to_owned(),
        _ => return None,
    })
}

pub fn outcome_text(program: Program, outcome: &Outcome, lang: Lang) -> String {
    let name = program.name();
    match outcome {
        Outcome::Updated { from, to } => tf!(lang, "Updated from {from} to {to}", "Actualizado de la {from} a la {to}", from = from, to = to),
        Outcome::Unchanged { .. } | Outcome::UpdaterFailed { .. } | Outcome::TimedOut => {
            let why = failure_reason(outcome, lang).unwrap_or_default();
            tf!(lang, "Not updated: {why}", "No se actualizó: {why}", why = why)
        }
        Outcome::NoAnswer => tf!(lang, "{name} does not answer after the update", "{name} no responde tras la actualización", name = name),
        Outcome::CutOff => t!(lang, "The update was cut off", "La actualización se cortó").to_owned(),
        Outcome::AnotherWindow => tf!(lang, "Another window is using {name}. Close it and press Retry",
            "Otra ventana está usando {name}. Ciérrala y pulsa Reintentar", name = name),
        Outcome::NotOffered { version, reason } => not_offered(version, reason, lang),
    }
}

/// The one line of the terminal's header and of the "Settings" row, when there is something to
/// update. An Alondra release takes the terminal's line.
pub fn quiet_line(available: &[(Program, String)], alondra: Option<&str>, terminal: bool, lang: Lang) -> Option<String> {
    if let Some(release) = alondra.filter(|_| terminal) {
        return Some(format!("↑ {release} · alondra update"));
    }
    match available {
        [] => None,
        [(program, version)] => Some(tf!(lang, "{name} {version} available", "{name} {version} disponible",
            name = program.name(), version = version)),
        many => Some(tf!(lang, "{count} programs can be updated", "{count} programas por actualizar", count = many.len())),
    }
}

/// Why a turn of a program that is being updated has not started.
pub fn held_turn(program: Program, lang: Lang) -> String {
    tf!(lang, "waits for {name} to be updated", "espera a que se actualice {name}", name = program.name())
}

/// How one program ended in `alondra update`.
#[derive(Clone, Copy, Debug)]
pub enum CommandResult<'a> {
    UpToDate { version: &'a str },
    /// `--check`, with a newer one.
    Available { installed: &'a str, version: &'a str },
    WaitsForTurns { version: &'a str, turns: usize },
    WaitsForProgram { version: &'a str, other: Program },
    Ended(&'a Outcome),
    NotOffered { version: &'a str, reason: &'a str },
    /// The newest version cannot be known and never was.
    UnknownNewest { version: &'a str },
    UnknownInstall,
}

pub fn command_line(program: Program, result: CommandResult<'_>, lang: Lang) -> String {
    let said = match result {
        CommandResult::UpToDate { version } => tf!(lang, "{version} is up to date", "la {version} está al día", version = version),
        CommandResult::Available { installed, version } => tf!(lang, "{installed}; {version} is available",
            "{installed}; la {version} está disponible", installed = installed, version = version),
        CommandResult::WaitsForTurns { version, turns } => tf!(lang, "{version} will be installed when {ends}",
            "la {version} se instalará cuando {ends}", version = version, ends = turns_end(turns, lang)),
        CommandResult::WaitsForProgram { version, other } => tf!(lang, "{version} will be installed after {other}",
            "la {version} se instalará después de {other}", version = version, other = other.name()),
        CommandResult::Ended(Outcome::Updated { from, to }) => tf!(lang, "updated from {from} to {to}",
            "actualizado de la {from} a la {to}", from = from, to = to),
        CommandResult::Ended(outcome) => match failure_reason(outcome, lang) {
            Some(why) => tf!(lang, "not updated: {why}", "no se actualizó: {why}", why = why),
            None => outcome_text(program, outcome, lang),
        },
        CommandResult::NotOffered { version, reason } => not_offered(version, reason, lang),
        CommandResult::UnknownNewest { version } => tf!(lang, "{version}; can't tell the newest version",
            "{version}; no se puede saber la última versión", version = version),
        CommandResult::UnknownInstall => unknown_install(lang),
    };
    format!("{}: {said}", program.name())
}

pub fn command_without_service(lang: Lang) -> &'static str {
    t!(lang, "The programs were not updated because Alondra's service does not answer: run \"alondra doctor\"",
        "Los programas no se actualizaron porque el servicio de Alondra no responde: ejecuta \"alondra doctor\"")
}

pub fn update_button(lang: Lang) -> &'static str {
    t!(lang, "Update", "Actualizar")
}

pub fn retry_button(lang: Lang) -> &'static str {
    t!(lang, "Retry", "Reintentar")
}

pub fn cancel_button(lang: Lang) -> &'static str {
    t!(lang, "Cancel", "Cancelar")
}

pub fn check_now_button(lang: Lang) -> &'static str {
    t!(lang, "Check now", "Comprobar ahora")
}

pub fn checked_ago(minutes: i64, lang: Lang) -> String {
    match minutes {
        ..1 => t!(lang, "Checked just now", "Comprobado ahora mismo").to_owned(),
        1 => t!(lang, "Checked 1 minute ago", "Comprobado hace 1 minuto").to_owned(),
        2..60 => tf!(lang, "Checked {minutes} minutes ago", "Comprobado hace {minutes} minutos", minutes = minutes),
        60..120 => t!(lang, "Checked 1 hour ago", "Comprobado hace 1 hora").to_owned(),
        _ => tf!(lang, "Checked {hours} hours ago", "Comprobado hace {hours} horas", hours = minutes / 60),
    }
}

pub fn automatic_switch(lang: Lang) -> &'static str {
    t!(lang, "Update programs automatically", "Actualizar los programas automáticamente")
}

pub fn automatic_footer(lang: Lang) -> &'static str {
    t!(lang, "A new version is installed 24 hours after this Mac first sees it, and never cuts a turn. Alondra's own updates are a separate switch.",
        "Una versión nueva se instala 24 horas después de que este Mac la vea, y nunca corta un turno. Las actualizaciones de Alondra van en otro interruptor.")
}
