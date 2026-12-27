//! The repository's own tools (`tools/`, the Makefile) run `alondra` with subcommands; one that was
//! removed from the command line leaves the tool failing only when someone runs it. This reads the
//! command tree, hidden commands included, and every `alondra <command> [<subcommand>]` the tools
//! write.

use std::collections::BTreeSet;
use std::path::Path;

use clap::{Command, CommandFactory};

fn commands_below(command: &Command) -> BTreeSet<String> {
    command.get_subcommands().map(|sub| sub.get_name().to_owned()).collect()
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).filter(|word| !word.is_empty())
}

fn is_command_word(word: &str) -> bool {
    word.chars().next().is_some_and(|first| first.is_ascii_lowercase()) && !word.starts_with('-')
}

/// What the line passes to `alondra` as its first words: after a backticked `alondra `, after
/// `alondra` in a shell command, or as the leading strings of a Python argument list that starts
/// with the binary.
fn invocations(line: &str, file: &str) -> Vec<Vec<String>> {
    let mut found = vec![];
    let shell = file.ends_with(".sh") || file == "Makefile";
    if shell && line.trim_start().starts_with('#') {
        return found;
    }
    for opener in ["`alondra ", "$(ALONDRA) ", "bin/alondra "] {
        for (at, _) in line.match_indices(opener) {
            found.push(words(&line[at + opener.len()..]).take(2).map(str::to_owned).collect());
        }
    }
    if shell {
        let code = line.trim_start();
        for (at, _) in code.match_indices("alondra ") {
            let before = code[..at].chars().last();
            let is_cargo_package = code[..at].ends_with("-p ");
            if !is_cargo_package && before.is_none_or(|c| c.is_whitespace() || matches!(c, '(' | '"' | '`')) {
                found.push(words(&code[at + "alondra ".len()..]).take(2).map(str::to_owned).collect());
            }
        }
    }
    if file.ends_with(".py") {
        for binary in ["self.alondra", "sandbox.alondra", "cli", "alondra", "node.alondra"] {
            let opener = format!("[{binary}, \"");
            for (at, _) in line.match_indices(&opener) {
                let rest = &line[at + opener.len() - 1..];
                let strings: Vec<String> = rest.split('"').skip(1).step_by(2).take(2).map(str::to_owned).collect();
                found.push(strings);
            }
        }
    }
    found
}

fn unknown(root: &Command, call: &[String]) -> Option<String> {
    let first = call.first().filter(|word| is_command_word(word))?;
    if !commands_below(root).contains(first) && first != "help" {
        return Some(first.clone());
    }
    let command = root.find_subcommand(first)?;
    let below = commands_below(command);
    let second = call.get(1).filter(|word| is_command_word(word))?;
    (!below.is_empty() && !below.contains(second) && second != "help" && command.get_positionals().next().is_none())
        .then(|| format!("{first} {second}"))
}

fn files(root: &Path) -> Vec<(String, String)> {
    let mut found = vec![("Makefile".to_owned(), std::fs::read_to_string(root.join("Makefile")).expect("the Makefile"))];
    let mut folders = vec![root.join("tools")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap_or_else(|e| panic!("reading {}: {e}", folder.display())) {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|extension| extension == "py" || extension == "sh") {
                let name = path.strip_prefix(root).expect("below the root").display().to_string();
                found.push((name, std::fs::read_to_string(&path).unwrap_or_default()));
            }
        }
    }
    found
}

#[test]
fn the_tools_only_run_commands_alondra_has() {
    let root = alondra_cli::args::Cli::command();
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut missing = vec![];
    for (file, text) in files(&repository) {
        for (number, line) in text.lines().enumerate() {
            for call in invocations(line, &file) {
                if let Some(command) = unknown(&root, &call) {
                    missing.push(format!("{file}:{}: `alondra {command}` is not a command", number + 1));
                }
            }
        }
    }
    assert!(missing.is_empty(), "tools run commands alondra no longer has:\n{}", missing.join("\n"));
}

#[test]
fn a_removed_command_is_found() {
    let root = alondra_cli::args::Cli::command();
    let call = invocations("subprocess.Popen([self.alondra, \"node\", \"connect\"], env=self.env)", "tools/e2e_cards.py");
    assert_eq!(call, vec![vec!["node".to_owned(), "connect".to_owned()]]);
    assert_eq!(unknown(&root, &call[0]).as_deref(), Some("node"));
    let kept = invocations("run([cli, \"mcp-node\"])", "tools/x.py");
    assert_eq!(unknown(&root, &kept[0]), None);
}
