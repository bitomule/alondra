//! The reading of specs uses no code of the parts of the service that read specs through it.
use std::collections::{BTreeMap, BTreeSet};

const OWNER_MARK: &str = concat!("// ", "implements: spec-reading");
const TESTS_START: &str = "\n#[cfg(test)]\n#[path";
const SHARED: [&str; 5] = ["alondra_core", "alondra_domain_model", "alondra_engine_ports", "alondra_foundation", "alondra_spec_cli"];

/// The production sources of this crate, by their path without its extension.
fn sources() -> BTreeMap<String, String> {
    let root = match std::env::var("TEST_SRCDIR") {
        Ok(runfiles) => std::path::PathBuf::from(runfiles).join("_main/crates/system/src"),
        Err(_) => std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src"),
    };
    let (mut folders, mut found) = (vec![root.clone()], BTreeMap::new());
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap_or_else(|error| panic!("{}: {error}", folder.display())) {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let module = path.strip_prefix(&root).unwrap().with_extension("").to_str().unwrap().to_owned();
                if !module.ends_with("_tests") {
                    found.insert(module, std::fs::read_to_string(&path).unwrap());
                }
            }
        }
    }
    found
}

fn owned(source: &str) -> bool {
    source.lines().next().is_some_and(|line| line == OWNER_MARK || line.strip_prefix(OWNER_MARK).is_some_and(|rest| rest.starts_with('/')))
}

/// The code of a source, without its comments nor the test modules at its end.
fn production(source: &str) -> String {
    source.split(TESTS_START).next().unwrap().lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>().join("\n")
}

fn name_at(text: &str) -> String {
    text.trim_start().chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect()
}

/// The first name of each path a `{...}` group lists, `text` starting after its opening brace.
fn names_in_group(text: &str) -> Vec<String> {
    let (mut depth, mut item, mut items) = (0, String::new(), vec![]);
    for c in text.chars() {
        match c {
            '{' => depth += 1,
            '}' if depth == 0 => break,
            '}' => depth -= 1,
            ',' if depth == 0 => items.push(std::mem::take(&mut item)),
            _ => {}
        }
        item.push(c);
    }
    items.push(item);
    items.iter().map(|item| name_at(item.trim_start_matches(','))).filter(|name| !name.is_empty()).collect()
}

/// The modules of its own crate and the crates of the workspace some code names.
fn used(code: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut modules = BTreeSet::new();
    for root in ["crate::", "super::"] {
        for (at, _) in code.match_indices(root) {
            let rest = code[at + root.len()..].trim_start();
            match rest.strip_prefix('{') {
                Some(group) => modules.extend(names_in_group(group)),
                None => { modules.insert(name_at(rest)); }
            }
        }
    }
    let crates = code.match_indices("alondra_")
        .filter(|(at, _)| !code[..*at].ends_with(|c: char| c.is_alphanumeric() || c == '_'))
        .map(|(at, _)| (at, name_at(&code[at..])))
        .filter(|(at, name)| code[at + name.len()..].starts_with("::"))
        .map(|(_, name)| name).collect();
    (modules, crates)
}

// spec: spec-reading/boundary/uses-no-code-of-the-parts-that-read-through-it
#[test]
fn reading_specs_uses_no_code_of_the_parts_that_read_through_it() {
    let sources = sources();
    let reading: BTreeMap<_, _> = sources.iter().filter(|(_, source)| owned(source)).collect();
    for module in ["git_run", "probata_changes", "probata_merge", "probata_reading", "spec_worktree"] {
        assert!(reading.contains_key(&module.to_owned()), "{module} is part of the reading of specs");
    }
    let mut crates = BTreeSet::new();
    for (module, source) in &reading {
        let (modules, named) = used(&production(source));
        for other in modules {
            let file = if sources.contains_key(&other) { other } else { "lib".to_owned() };
            assert!(owned(&sources[&file]), "{module} uses {file}, which is not part of the reading of specs");
        }
        crates.extend(named);
    }
    assert_eq!(crates.iter().map(String::as_str).collect::<Vec<_>>(), SHARED);
}

#[test]
fn every_way_of_naming_other_code_is_found() {
    let code = "use crate::{disk::Space, plugins::{self, Plugin}, worktree};\nuse super::machine::Mac;\nfn f() { crate::branch_refresh::run_git(); alondra_store::open(); my_alondra_thing::x(); }\n";
    let (modules, crates) = used(code);
    assert_eq!(modules.iter().map(String::as_str).collect::<Vec<_>>(), ["branch_refresh", "disk", "machine", "plugins", "worktree"]);
    assert_eq!(crates.iter().map(String::as_str).collect::<Vec<_>>(), ["alondra_store"]);
}
