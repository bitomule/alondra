//! The commands a node hands Alondra with `run_command`, kept on its task until the node hears how
//! they ended.
use serde::{Deserialize, Serialize};

/// How many commands one call carries, and how many a task runs at once.
pub const MOST_COMMANDS: usize = 4;
pub const DEFAULT_MINUTES: u32 = 120;
pub const MOST_MINUTES: u32 = 240;
/// How much of the end of a command's output the node is told.
pub const TAIL_LINES: usize = 200;
pub const TAIL_BYTES: usize = 16 * 1024;
/// Where the whole output of each command is kept, under the task's worktree.
pub const RUNS_DIR: &str = ".scratch/runs";

/// A command as the node gives it: a program and its arguments, run without a shell.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandToRun {
    pub arguments: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_limit_minutes: Option<u32>,
}

/// One call of `run_command`, by the interaction id the node gave it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandRun {
    pub id: String,
    pub commands: Vec<RunCommand>,
    /// The node was told how every command of it ended.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub told: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunCommand {
    /// Where it runs, when not in the task's worktree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    pub arguments: Vec<String>,
    pub time_limit_minutes: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<CommandStart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<CommandEnd>,
}

/// Which run of the daemon started a command, and when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandStart {
    pub boot: String,
    pub at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CommandEnd {
    /// The command exited with `code`; a command ended by a signal exits with 128 plus its number.
    Exited { code: i32, millis: u64, tail: String, output: String },
    /// Alondra stopped it, and every process it started, at its time limit.
    TimedOut { millis: u64, tail: String, output: String },
    CannotStart { reason: String },
    /// A restart of Alondra cut it short.
    Cut,
}

impl CommandToRun {
    pub fn minutes(&self) -> u32 {
        self.time_limit_minutes.unwrap_or(DEFAULT_MINUTES)
    }
}

impl RunCommand {
    pub fn text(&self) -> String {
        self.arguments.join(" ")
    }
    /// What the agent called: the run of the specs by its tool, any other command by its text.
    fn told_as(&self) -> String {
        match self.arguments.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
            ["alondra", "spec", "run", component @ ..] => std::iter::once("spec_run").chain(component.iter().copied()).collect::<Vec<_>>().join(" "),
            _ => self.text(),
        }
    }
    pub fn running(&self) -> bool {
        self.end.is_none()
    }
    /// Alondra started it and it has not ended: it holds its task's slot.
    pub fn started_and_running(&self) -> bool {
        self.started.is_some() && self.end.is_none()
    }
    /// It waits to start: it starts once its task holds a slot.
    pub fn waits_to_start(&self) -> bool {
        self.started.is_none() && self.end.is_none()
    }
}

impl CommandRun {
    pub fn running(&self) -> usize {
        self.commands.iter().filter(|command| command.running()).count()
    }
    /// The file that keeps the whole output of command `index`, relative to the worktree.
    pub fn output_path(&self, index: usize) -> String {
        format!("{RUNS_DIR}/{}/{}.log", self.id, index + 1)
    }
}

/// What a call outside the limits is refused with, or none when it may start.
pub fn refusal(commands: &[CommandToRun], running: usize) -> Option<(&'static str, &'static str)> {
    if commands.is_empty() || commands.len() > MOST_COMMANDS {
        return Some(("commands", "commands holds 1 to 4 items"));
    }
    if commands.iter().any(|command| command.arguments.first().is_none_or(|program| program.trim().is_empty())) {
        return Some(("commands", "every command names its program first, then its arguments"));
    }
    if commands.iter().any(|command| command.time_limit_minutes.is_some_and(|minutes| minutes == 0 || minutes > MOST_MINUTES)) {
        return Some(("time_limit_minutes", "a time limit is 1 to 240 minutes"));
    }
    if running + commands.len() > MOST_COMMANDS {
        return Some(("commands", "a task runs at most 4 commands at once"));
    }
    None
}

/// What the node is told once every command it handed Alondra ended, in the order it gave them.
pub fn outcome_message<'a>(runs: impl IntoIterator<Item = &'a CommandRun>) -> String {
    let mut text = String::from("The commands you handed Alondra ended:\n");
    for run in runs {
        for (index, command) in run.commands.iter().enumerate() {
            text.push('\n');
            text.push_str(&outcome_line(&command.told_as(), command.time_limit_minutes, command.end.as_ref(), &run.output_path(index)));
        }
    }
    text
}

fn outcome_line(command: &str, minutes: u32, end: Option<&CommandEnd>, path: &str) -> String {
    match end {
        Some(CommandEnd::Exited { code, millis, tail, output }) => {
            format!("`{command}`: exit {code} after {}. Whole output: {}{}", duration(*millis), shown(output, path), last_lines(tail))
        }
        Some(CommandEnd::TimedOut { millis, tail, output }) => format!(
            "`{command}`: stopped at its time limit of {minutes} min, after {}. Whole output: {}{}",
            duration(*millis), shown(output, path), last_lines(tail)),
        Some(CommandEnd::CannotStart { reason }) => format!("`{command}`: could not start: {reason}.\n"),
        Some(CommandEnd::Cut) => format!("`{command}`: cut short by a restart of Alondra; run it again.\n"),
        None => format!("`{command}`: still running.\n"),
    }
}

fn shown<'a>(output: &'a str, path: &'a str) -> &'a str {
    if output.is_empty() { path } else { output }
}

fn last_lines(tail: &str) -> String {
    if tail.trim().is_empty() {
        return "\nIt printed nothing.\n".into();
    }
    let tail = tail.trim_end_matches('\n');
    format!("\nLast lines of its output:\n```\n{tail}\n```\n")
}

/// A duration as the node reads it: minutes from a minute on, seconds before.
pub fn duration(millis: u64) -> String {
    match millis / 1000 {
        seconds if seconds < 60 => format!("{seconds} s"),
        seconds => format!("{} min", (seconds + 30) / 60),
    }
}

/// The end of `output`: its last `TAIL_LINES` lines, cut to the last `TAIL_BYTES` bytes on a
/// character boundary.
pub fn tail(output: &[u8]) -> String {
    let text = String::from_utf8_lossy(output);
    let lines: Vec<&str> = text.lines().collect();
    let kept = lines[lines.len().saturating_sub(TAIL_LINES)..].join("\n");
    if kept.len() <= TAIL_BYTES {
        return kept;
    }
    let mut start = kept.len() - TAIL_BYTES;
    while !kept.is_char_boundary(start) {
        start += 1;
    }
    kept[start..].to_owned()
}
