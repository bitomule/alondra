//! The programs' part of `alondra update`: it asks the daemon, which runs each updater, and prints
//! one line for each program. It waits for an updater that runs, never for a turn.
// implements: program-updates
use std::time::Duration;

use alondra_core::program_updates::{command_line, command_without_service, CommandResult, Outcome, Program};
use alondra_core::text::Lang;
use serde::Deserialize;
use serde_json::{json, Value};

const LOOK_EVERY: Duration = Duration::from_secs(1);
/// Past the 20 minutes an updater has.
const LOOKS: u32 = 25 * 60;

#[derive(Deserialize)]
struct Answer {
    programs: Status,
}

#[derive(Deserialize)]
struct Status {
    programs: Vec<Row>,
}

#[derive(Clone, Deserialize)]
struct Row {
    program: Program,
    /// Empty when the program does not answer.
    version: String,
    state: State,
    available: Option<String>,
    reason: Option<String>,
    turns: Option<usize>,
    after: Option<Program>,
    outcome: Option<Outcome>,
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum State {
    UpToDate,
    Available,
    NotOffered,
    UnknownNewest,
    UnknownInstall,
    Waiting,
    Installing,
}

/// The daemon as this command sees it: `ask` posts an action to `/programs`, `pause` lets time pass
/// before looking again.
pub(super) struct Daemon<A: FnMut(Value) -> Option<Value>, P: FnMut(Duration)> {
    pub ask: A,
    pub pause: P,
}

impl<A: FnMut(Value) -> Option<Value>, P: FnMut(Duration)> Daemon<A, P> {
    fn rows(&mut self, action: Value) -> Option<Vec<Row>> {
        let answer: Answer = serde_json::from_value((self.ask)(action)?).ok()?;
        Some(answer.programs.programs)
    }

    /// Updates every installed program that can be, or with `check` only says how each stands.
    pub fn bring(&mut self, check: bool, lang: Lang, say: &mut dyn FnMut(String)) {
        let Some(rows) = self.rows(json!({"action": "check_now"})) else {
            return say(command_without_service(lang).to_owned());
        };
        for row in rows {
            let program = row.program;
            let pressed = !check && matches!(row.state, State::Available | State::Waiting | State::Installing);
            let row = if pressed {
                match self.update(program) {
                    Some(row) => row,
                    None => return say(command_without_service(lang).to_owned()),
                }
            } else {
                row
            };
            say(command_line(program, result(&row, pressed), lang));
        }
    }

    /// Presses Update and looks until it ended or only waits for turns.
    fn update(&mut self, program: Program) -> Option<Row> {
        let of = |rows: Vec<Row>| rows.into_iter().find(|row| row.program == program);
        let mut row = of(self.rows(json!({"action": "update", "program": program}))?)?;
        for _ in 0..LOOKS {
            let under_way = matches!(row.state, State::Waiting | State::Installing);
            if !under_way || row.turns.is_some() {
                break;
            }
            (self.pause)(LOOK_EVERY);
            row = of(self.rows(json!({"action": "status"}))?)?;
        }
        Some(row)
    }
}

fn result(row: &Row, pressed: bool) -> CommandResult<'_> {
    let version = row.version.as_str();
    let available = row.available.as_deref().unwrap_or_default();
    match (row.state, &row.outcome) {
        (State::Waiting | State::Installing, _) => match (row.turns, row.after) {
            (Some(turns), _) => CommandResult::WaitsForTurns { version: available, turns },
            (None, Some(other)) => CommandResult::WaitsForProgram { version: available, other },
            (None, None) => CommandResult::Available { installed: version, version: available },
        },
        (_, Some(outcome)) if pressed => CommandResult::Ended(outcome),
        _ if version.is_empty() => CommandResult::Ended(&Outcome::NoAnswer),
        (State::UpToDate, _) => CommandResult::UpToDate { version },
        (State::Available, _) => CommandResult::Available { installed: version, version: available },
        (State::NotOffered, _) => CommandResult::NotOffered { version: available, reason: row.reason.as_deref().unwrap_or_default() },
        (State::UnknownNewest, _) => CommandResult::UnknownNewest { version },
        (State::UnknownInstall, _) => CommandResult::UnknownInstall,
    }
}

#[cfg(test)]
#[path = "programs_tests.rs"]
mod tests;
