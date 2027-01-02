//! The installed programs are for people: an agent has tools. This reads the command tree, hidden
//! commands included, and every text an agent gets from Alondra, and finds the ones that send it to
//! the terminal.

#[path = "agent_texts/guide_rules.rs"]
mod guide_rules;
#[path = "support/tree.rs"]
mod tree;

use std::collections::BTreeSet;

use clap::{Command, CommandFactory};
use tree::{files, is_test, read, relative, root, spoken};

/// The crates that write what an agent reads: its messages, its missions and its refusals.
const DAEMON_CRATES: &[&str] = &["agent-", "alondrad", "command-runs", "core", "daemon-", "domain", "engine-", "provider-", "store"];

/// Texts of those crates only a person reads: a card, a setting, or the reason the service or a node did not start.
const FOR_A_PERSON: &[(&str, &str)] = &[
    ("crates/core/src/home_lock.rs", "alondra mac"),
    ("crates/core/src/program_updates/texts.rs", "alondra doctor"),
    ("crates/core/src/program_updates/texts.rs", "alondra update"),
    ("crates/domain-model/src/local_network_card.rs", "alondra doctor"),
    ("crates/domain-model/src/report_held_card.rs", "alondra report"),
    ("crates/engine-kernel-api/src/sdk_backend.rs", "alondra doctor"),
    ("crates/engine-kernel-api/src/sdk_backend.rs", "alondra update"),
    ("crates/engine-orchestrator/src/domain_orchestrator.rs", "alondra doctor"),
    ("crates/engine-sdk/src/launch_profile.rs", "alondra doctor"),
    ("crates/engine-sdk/src/provider_transition.rs", "alondra doctor"),
    ("crates/daemon-server/src/claude_check.rs", "alondra doctor"),
    ("crates/provider-antigravity/src/context.rs", "alondra update"),
];

struct Programs {
    alondra: BTreeSet<String>,
    spec: BTreeSet<String>,
}

impl Programs {
    fn of(root: &Command) -> Self {
        let below = |command: &Command| command.get_subcommands().map(|sub| sub.get_name().to_owned()).collect();
        Self { alondra: below(root), spec: below(root.find_subcommand("spec").expect("alondra spec")) }
    }

    /// Every command of the programs a text names, across line breaks and past the leading options.
    fn named_in(&self, text: &str) -> Vec<String> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let mut found = vec![];
        for (at, word) in words.iter().enumerate() {
            let program = word.rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).next().unwrap_or_default();
            let commands = match program {
                "alondra" => &self.alondra,
                "alondra-spec" => &self.spec,
                _ => continue,
            };
            let Some(next) = words[at + 1..].iter().find(|word| !word.starts_with("--")) else { continue };
            let command: String = next.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
            if commands.contains(&command) {
                found.push(format!("{program} {command}"));
            }
        }
        found
    }
}

fn guides() -> Vec<(String, String)> {
    ["plugin/skills", "plugin/evals", "plugin-orchestrator/skills"].iter()
        .flat_map(|folder| files(&root().join(folder), &["md"]))
        .map(|path| (relative(&path), read(&path)))
        .collect()
}

fn sources(of: impl Fn(&str) -> bool) -> Vec<(String, String)> {
    let mut found = vec![];
    for entry in std::fs::read_dir(root().join("crates")).expect("the crates") {
        let entry = entry.expect("a directory entry");
        let src = entry.path().join("src");
        if of(&entry.file_name().to_string_lossy()) && src.is_dir() {
            found.extend(files(&src, &["rs"]).into_iter().filter(|path| !is_test(path)).map(|path| (relative(&path), spoken(&read(&path)))));
        }
    }
    found
}

fn veto_refusals() -> Vec<(String, String)> {
    files(&root().join("agent-host"), &["ts"]).into_iter()
        .filter(|path| relative(path).ends_with("-veto.ts"))
        .map(|path| (relative(&path), read(&path).lines().filter(|line| line.contains("_REFUSAL =")).collect::<Vec<_>>().join("\n")))
        .collect()
}

// spec: node-calls/agent-texts/what-an-agent-reads-from-alondra-names-tools-and-no-command-of-alondra
#[test]
fn what_an_agent_reads_names_tools_and_no_command_of_alondra() {
    let programs = Programs::of(&alondra_cli::args::Cli::command());
    let texts = [
        ("the guides", guides(), 4),
        ("the tools", sources(|name| name == "cli-mcp"), 1),
        ("the refusals of the veto", veto_refusals(), 1),
        ("what the daemon writes", sources(|name| DAEMON_CRATES.iter().any(|start| name.starts_with(start))), 200),
    ];
    let mut left = vec![];
    let mut excused = BTreeSet::new();
    for (what, texts, at_least) in texts {
        assert!(texts.len() >= at_least, "{what}: the search reached only {} files", texts.len());
        for (file, text) in texts {
            for named in programs.named_in(&text) {
                match FOR_A_PERSON.iter().find(|(path, command)| *path == file && *command == named) {
                    Some(known) => drop(excused.insert(known)),
                    None => left.push(format!("{file}: {named}")),
                }
            }
        }
    }
    assert!(left.is_empty(), "texts that send an agent to the terminal:\n{}", left.join("\n"));
    let stale: Vec<_> = FOR_A_PERSON.iter().filter(|known| !excused.contains(known)).collect();
    assert!(stale.is_empty(), "exceptions nothing needs any more: {stale:?}");
}

#[test]
fn the_search_reads_real_commands_only() {
    let programs = Programs::of(&alondra_cli::args::Cli::command());
    for (text, found) in [
        ("then run `alondra spec run` again", vec!["alondra spec"]),
        ("run alondra\n  --json doctor.", vec!["alondra doctor"]),
        ("/opt/homebrew/bin/alondra-spec validate", vec!["alondra-spec validate"]),
        ("the `alondra` skill says how", vec![]),
        ("a checkout of alondra and its tasks", vec![]),
        ("call spec_run, then ready_for_validation", vec![]),
    ] {
        assert_eq!(programs.named_in(text), found, "{text}");
    }
}

#[test]
fn the_search_leaves_out_comments_tests_and_the_log() {
    let source = "/// `alondra spec run` a\nfn a() { say(\"one \\\n    two\"); }\nlog!(\"alondra doctor\");\n#[cfg(test)]\nmod tests {\n    fn b() {}\n}\nfn c() {}\n";
    assert_eq!(spoken(source), "fn a() { say(\"one \n    two\"); }\nfn c() {}\n");
}
