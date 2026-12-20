//! What a node may never do, whichever harness runs it. The Claude host refuses these calls itself
//! (`agent-host/node-veto.ts`); the daemon keeps this copy for the harnesses whose host does not yet,
//! and for hosts started by older releases. Both answer the cases in
//! `crates/core/fixtures/node-veto-cases.json`.
use serde_json::Value;

pub const USER_KEY_FILE: &str = "tui-key.pem";
pub const USER_ONLY_COMMANDS: &[&str] = &["answer", "send", "device", "orchestrator"];

/// Nodes share the user's account, so they could run the CLI that signs as the user. The veto
/// matches text: a determined node could still hide the command, which is why the phone and the
/// Mac app keep their keys in the Secure Enclave.
pub fn forbidden_for_nodes(tool: Option<&str>, input: Option<&Value>) -> Option<String> {
    let field = |k: &str| input.and_then(|i| i.get(k)).and_then(Value::as_str).unwrap_or("");
    let touches_key = |s: &str| s.contains(USER_KEY_FILE) || (s.contains("Application Support") && s.to_lowercase().contains("alondra"));
    match tool? {
        "Bash" | "Monitor" => {
            let command = field("command");
            let words: Vec<&str> = command.split(|c: char| c.is_whitespace() || matches!(c, ';' | '&' | '|' | '(' | ')' | '`')).filter(|w| !w.is_empty()).collect();
            // Global flags such as --no-input may come before the command.
            let runs_user_command = words.iter().enumerate()
                .filter(|(_, w)| **w == "alondra" || w.ends_with("/alondra"))
                .filter_map(|(at, _)| words[at + 1..].iter().find(|w| !w.starts_with('-')))
                .any(|command| USER_ONLY_COMMANDS.contains(command));
            if runs_user_command {
                return Some("Nodes cannot run `alondra answer`, `send`, `device` or `orchestrator`: they act as the user. Use your Alondra MCP tools (ask, present_result) instead.".into());
            }
            let opens_home_database = words.iter().any(|w| *w == "sqlite3" || w.ends_with("/sqlite3"))
                && words.iter().any(|w| w.contains(".alondra/"))
                && !words.iter().any(|w| *w == "-readonly" || *w == "--readonly" || w.contains("mode=ro"));
            if opens_home_database {
                return Some("Open Alondra's databases with `sqlite3 -readonly`: writing to them with sqlite3 skips the rules the daemon keeps its tasks and cards consistent with.".into());
            }
            if touches_key(command) {
                return Some("Nodes cannot touch the user's signing key.".into());
            }
            let commands = simple_commands(command);
            if commands.iter().flatten().any(|word| reads_app_data(word)) {
                return Some(APP_DATA_REFUSAL.into());
            }
            commands.iter().any(|words| walks_disk_or_home(words)).then(|| WALK_REFUSAL.into())
        }
        tool => {
            let paths = ["file_path", "path", "pattern", "notebook_path"].map(field);
            if paths.iter().any(|path| touches_key(path)) {
                return Some("Nodes cannot touch the user's signing key.".into());
            }
            let pattern_root = if tool == "Glob" { literal_directory(field("pattern")) } else { String::new() };
            if paths.iter().copied().chain([pattern_root.as_str()]).any(reads_app_data) {
                return Some(APP_DATA_REFUSAL.into());
            }
            let searches = matches!(tool, "Grep" | "Glob");
            (searches && [field("path"), pattern_root.as_str()].into_iter().any(is_walk_root)).then(|| WALK_REFUSAL.into())
        }
    }
}

const WALK_REFUSAL: &str = "Do not search or measure the whole disk or home folder: walking it makes macOS ask the user to let Alondra read other apps' data. Search your worktree or the exact folder (node_modules, Bazel's output base), find a file by name with `mdfind`, and check free space with `df`.";
const APP_DATA_REFUSAL: &str = "Nodes do not read other apps' data in ~/Library/Containers or ~/Library/Group Containers: macOS asks the user for permission every time.";
const APP_DATA: [&str; 2] = ["Library/Containers", "Library/Group Containers"];

/// The words of each simple command, without quotes or escapes: `~/Library/'Group Containers'`
/// is one word.
fn simple_commands(command: &str) -> Vec<Vec<String>> {
    let (mut commands, mut words, mut word) = (vec![], vec![], String::new());
    let mut quote = None;
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (Some('"'), '\\') | (None, '\\') => word.extend(chars.next()),
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => quote = Some(c),
            (None, c) if c.is_whitespace() || matches!(c, ';' | '&' | '|' | '(' | ')' | '`' | '<' | '>') => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                let ends_command = c == '\n' || !(c.is_whitespace() || matches!(c, '<' | '>'));
                if ends_command && !words.is_empty() {
                    commands.push(std::mem::take(&mut words));
                }
            }
            (None, c) => word.push(c),
        }
    }
    words.extend((!word.is_empty()).then_some(word));
    commands.extend((!words.is_empty()).then_some(words));
    commands
}

/// A recursive search or size of `/`, the home folder, everything in it or its whole Library.
fn walks_disk_or_home(words: &[String]) -> bool {
    words.iter().enumerate().any(|(at, word)| {
        let arguments = &words[at + 1..];
        let short_flag = |letters: &[char]| arguments.iter().any(|a| a.starts_with('-') && !a.starts_with("--") && a.contains(letters));
        let recursive = match word.rsplit('/').next().unwrap_or(word) {
            "find" | "bfs" | "fd" | "du" | "rg" | "tree" => true,
            "grep" => short_flag(&['r', 'R']) || arguments.iter().any(|a| a.starts_with("--recursive") || a.starts_with("--dereference-recursive")),
            "ls" => short_flag(&['R']),
            _ => false,
        };
        recursive && arguments.iter().any(|argument| is_walk_root(argument))
    })
}

fn is_walk_root(path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    let path = path.trim_end_matches('/');
    if ["", "/Users", "/System/Volumes/Data", "/*"].contains(&path) {
        return true;
    }
    home_relative(path).is_some_and(|rest| rest.is_empty() || rest == "Library" || (!rest.contains('/') && rest.contains(['*', '?', '['])))
}

fn reads_app_data(path: &str) -> bool {
    home_relative(path.trim_end_matches('/'))
        .is_some_and(|rest| APP_DATA.iter().any(|dir| rest.strip_prefix(dir).is_some_and(|tail| tail.is_empty() || tail.starts_with('/'))))
}

/// The path after the home folder, empty for the home folder itself.
fn home_relative(path: &str) -> Option<&str> {
    for home in ["~", "$HOME", "${HOME}"] {
        if let Some(rest) = path.strip_prefix(home) {
            return if rest.is_empty() { Some("") } else { rest.strip_prefix('/') };
        }
    }
    let in_users = path.strip_prefix("/Users/")?;
    let (user, rest) = in_users.split_once('/').unwrap_or((in_users, ""));
    (!user.is_empty() && user != "Shared").then_some(rest)
}

/// The folder a glob pattern starts from: `/Users/x/**/a.ts` starts from `/Users/x`.
fn literal_directory(pattern: &str) -> String {
    let Some(wildcard) = pattern.find(['*', '?', '[', '{']) else { return String::new() };
    let literal = &pattern[..wildcard];
    match literal.rfind('/') {
        Some(0) => "/".into(),
        Some(end) => literal[..end].into(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: node-veto/refusals/same-answers [unit]
    #[test]
    fn the_daemon_answers_every_shared_case_as_the_host_does() {
        let cases: Vec<Value> = serde_json::from_str(include_str!("../fixtures/node-veto-cases.json")).unwrap();
        assert!(cases.len() > 40, "{}", cases.len());
        for case in &cases {
            let expected = case["refusal"].as_str().map(str::to_owned);
            assert_eq!(forbidden_for_nodes(case["tool"].as_str(), Some(&case["input"])), expected, "{case}");
        }
    }

    // spec: node-veto/boundary/depends-on-no-component [unit]
    #[test]
    fn the_node_veto_depends_on_no_other_component() {
        let boundary = include_str!("../../../specs/node-veto/boundary.toml");
        let listed: Vec<&str> = boundary.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
        assert_eq!(listed, ["[]"]);
    }
}
