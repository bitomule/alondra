//! The spec commands use no crate of the workspace but the spec engine, in Cargo and in Bazel.

use std::path::Path;

fn manifest_dependencies(manifest: &str) -> Vec<String> {
    let mut section = "";
    let mut found = vec![];
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            section = line;
        } else if section.ends_with("dependencies]") {
            if let Some((name, _)) = line.split_once(['=', '.']).filter(|(name, _)| name.starts_with("alondra-")) {
                found.push(name.trim().to_owned());
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

fn labels_of_other_crates(build: &str) -> Vec<String> {
    let mut found: Vec<String> = build
        .split('"')
        .filter(|text| text.starts_with("//crates/") && !text.starts_with("//crates/spec-cli") && text.contains(':') && !text.ends_with("__pkg__"))
        .map(str::to_owned)
        .collect();
    found.sort();
    found.dedup();
    found
}

fn read(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

// spec: spec-cli/boundary/depends-only-on-the-spec-engine [unit]
#[test]
fn the_spec_engine_is_the_only_crate_of_the_workspace_it_uses() {
    assert_eq!(manifest_dependencies(&read("Cargo.toml")), ["alondra-spec-engine"]);
    assert_eq!(labels_of_other_crates(&read("BUILD.bazel")), ["//crates/spec-engine:spec_engine"]);
}

#[test]
fn a_manifest_that_names_another_crate_is_reported() {
    let manifest = "[dependencies]\nalondra-spec-engine.workspace = true\nalondra-core = { path = \"../core\" }\nclap.workspace = true\n[dev-dependencies]\nalondra-views.workspace = true\n";
    assert_eq!(manifest_dependencies(manifest), ["alondra-core", "alondra-spec-engine", "alondra-views"]);
}
