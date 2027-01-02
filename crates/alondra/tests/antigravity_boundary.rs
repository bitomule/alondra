//! Alondra reaches Google only through `agy`: this lists what the Antigravity code starts and calls.

#[path = "support/tree.rs"]
mod tree;

use std::collections::BTreeSet;

use tree::{files, is_test, read, relative, root, spoken};

const HOST: &str = "agent-host/antigravity-main.ts";

/// What starts a program, as a bare call.
const RUST_STARTS: &[&str] = &["Command::new(", "fork(", "posix_spawn(", "posix_spawnp(", "execv(", "execve(", "execvp("];
const NODE_STARTS: &[&str] = &["spawn(", "spawnSync(", "exec(", "execSync(", "execFile(", "execFileSync(", "fork("];

/// What opens a connection or names an address.
const REACHES: &[&str] = &[
    "fetch(", "connect(", "createConnection(", "WebSocket", "EventSource", "XMLHttpRequest", "reqwest", "ureq", "hyper::", "TcpStream", "UdpSocket",
    "node:http", "node:https", "node:http2", "node:tls", "node:dgram", "node:dns", "undici", "http://", "https://",
];

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Where `code` holds `token` on its own: neither the end of a longer name, a method nor a function it defines.
fn bare(code: &str, token: &str) -> Vec<usize> {
    code.match_indices(token)
        .filter(|(at, _)| !code[..*at].ends_with(|c: char| is_word(c) || c == '.'))
        .filter(|(at, _)| !["fn ", "function "].iter().any(|defines| code[..*at].ends_with(defines)))
        .map(|(at, _)| at)
        .collect()
}

fn code_of(path: &str) -> String {
    spoken(&read(&root().join(path))).lines().filter(|line| !line.trim_start().starts_with("/*") && !line.trim_start().starts_with("* ")).collect::<Vec<_>>().join("\n")
}

/// The host's entry file and every file it imports.
fn host_files() -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut left = vec![HOST.to_owned()];
    while let Some(path) = left.pop() {
        let text = read(&root().join(&path));
        left.extend(text.split("from './").skip(1).filter_map(|rest| rest.split_once(".js'")).map(|(name, _)| format!("agent-host/{name}.ts")).filter(|path| !found.contains(path)));
        found.insert(path);
    }
    found
}

fn component_marks(text: &str) -> Vec<&str> {
    text.lines().filter_map(|line| line.trim_start().strip_prefix("// implements: ")).collect()
}

/// A file named after Antigravity, or whose every mark is one of its components.
fn is_of_the_integration(path: &str, text: &str) -> bool {
    let marks = component_marks(text);
    path.contains("antigravity") || (!marks.is_empty() && marks.iter().all(|mark| mark.starts_with("antigravity")))
}

fn shipped_rust() -> Vec<(String, String)> {
    let mut found = vec![];
    for entry in std::fs::read_dir(root().join("crates")).expect("the crates") {
        let entry = entry.expect("a directory entry");
        let src = entry.path().join("src");
        if src.is_dir() && !["scenarios", "provider-conformance"].contains(&entry.file_name().to_str().expect("a crate name")) {
            found.extend(files(&src, &["rs"]).into_iter()
                .filter(|path| !is_test(path) && !path.file_stem().is_some_and(|name| name.to_string_lossy().ends_with("fixtures")))
                .map(|path| (relative(&path), read(&path))));
        }
    }
    found
}

fn integration() -> Vec<String> {
    host_files().into_iter().chain(shipped_rust().into_iter().filter(|(path, text)| is_of_the_integration(path, text)).map(|(path, _)| path)).collect()
}

/// The literals a call passes to the program first: `--version`, `acp`, or `-p /usage`.
fn first_arguments(after: &str) -> String {
    let after = after.split(".env_clear").next().unwrap_or_default();
    let words: Vec<&str> = after.split('"').skip(1).step_by(2).collect();
    words.iter().take(if words.first() == Some(&"-p") { 2 } else { 1 }).copied().collect::<Vec<_>>().join(" ")
}

fn programs_started_by(path: &str, code: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for token in if path.ends_with(".rs") { RUST_STARTS } else { NODE_STARTS } {
        for at in bare(code, token) {
            let after = &code[at + token.len()..];
            let program = after.split([',', ')']).next().unwrap_or_default();
            match program {
                "&probe.executable" => drop(found.insert(format!("agy {}", first_arguments(&after[program.len()..])))),
                "this.config.executable" => found.extend(native_arguments(code)),
                other => drop(found.insert(format!("{path}: {token}{other}"))),
            }
        }
    }
    if code.contains("[process.execPath") {
        found.insert("the Antigravity host".to_owned());
    }
    found
}

/// The host starts agy in one function: the first argument of every list its callers pass.
fn native_arguments(code: &str) -> BTreeSet<String> {
    code.split("this.spawnNative(").skip(1)
        .flat_map(|call| call.split(';').next().unwrap_or_default().split('[').skip(1))
        .map(|list| format!("agy {}", list.split('\'').nth(1).unwrap_or(list)))
        .collect()
}

fn addresses_called_by(path: &str, code: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for token in REACHES {
        for at in bare(code, token) {
            let line = code[code[..at].rfind('\n').map_or(0, |end| end + 1)..].lines().next().unwrap_or_default().trim();
            found.insert(format!("{path}: {line}"));
        }
    }
    found
}

fn owned(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

// spec: antigravity/boundary/reaches-google-only-through-agy
#[test]
fn the_integration_starts_only_agy_and_its_host_and_calls_only_the_daemon() {
    let integration = integration();
    for known in [HOST, "agent-host/antigravity-session.ts", "agent-host/edit-notice.ts", "crates/system/src/antigravity_account.rs", "crates/provider-antigravity/src/lib.rs", "crates/engine-live/src/antigravity_live.rs"] {
        assert!(integration.iter().any(|path| path == known), "the search does not reach {known}: {integration:?}");
    }
    let code: Vec<(String, String)> = integration.into_iter().map(|path| (code_of(&path), path)).map(|(code, path)| (path, code)).collect();

    let programs: BTreeSet<String> = code.iter().flat_map(|(path, code)| programs_started_by(path, code)).collect();
    assert_eq!(programs, owned(&["agy --version", "agy acp", "agy -p /usage", "the Antigravity host"]));

    let addresses: BTreeSet<String> = code.iter().flat_map(|(path, code)| addresses_called_by(path, code)).collect();
    assert_eq!(addresses, owned(&["agent-host/edit-notice.ts: const answer = await fetch(`http://127.0.0.1:${port(env)}/agents/edit-notice`, {"]));
}

// spec: antigravity/boundary/reaches-google-only-through-agy
#[test]
fn no_shared_code_the_integration_runs_on_names_an_address_of_google() {
    let hosts = files(&root().join("agent-host"), &["ts"]).into_iter().map(|path| (relative(&path), read(&path)));
    let named: Vec<String> = shipped_rust().into_iter().chain(hosts)
        .flat_map(|(path, text)| text.lines().filter(|line| line.split("://").skip(1).any(|address| address.split(['/', '"', '\'', '`', ' ']).next().is_some_and(|host| host.contains("google")))).map(|line| format!("{path}: {}", line.trim())).collect::<Vec<_>>())
        .collect();
    assert_eq!(named, Vec::<String>::new());
}

#[test]
fn the_search_finds_a_new_program_and_a_new_address() {
    let started = |code: &str| programs_started_by(if code.contains("Command") { "a.rs" } else { "a.ts" }, code);
    assert_eq!(started("Command::new(\"curl\").arg(\"-s\")"), owned(&["a.rs: Command::new(\"curl\""]));
    assert_eq!(started("Command::new(&probe.executable);\n command.arg(\"login\").env_clear()"), owned(&["agy login"]));
    assert_eq!(started("spawn(this.config.executable, args); this.spawnNative(env, x ? ['acp'] : ['update']);"), owned(&["agy acp", "agy update"]));
    assert_eq!(started("database.exec('PRAGMA'); /^a/.exec(b); child.spawn()"), owned(&[]));
    assert_eq!(addresses_called_by("a.ts", "x;\nfetch('https://example.com');"), owned(&["a.ts: fetch('https://example.com');"]));
    assert_eq!(addresses_called_by("a.rs", "pub fn connect(provider: Provider) {\nconnect(address);"), owned(&["a.rs: connect(address);"]));
}
