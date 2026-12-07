//! The boundaries the generator writes for its example graph, kept in `fixtures/example` and
//! compared byte for byte by the generator's own tests, load in the spec engine.
use std::path::{Path, PathBuf};

use alondra_spec_engine::{Code, Files, load};

const EXAMPLE: &str = "tools/specs/tests/fixtures/example";

struct Example {
    root: PathBuf,
    paths: Vec<String>,
}

fn walk(root: &Path, folder: &Path, paths: &mut Vec<String>) {
    for entry in std::fs::read_dir(folder).expect("the example is in the runfiles") {
        let path = entry.expect("the example folder can be read").path();
        if path.is_dir() {
            walk(root, &path, paths);
        } else {
            paths.push(path.strip_prefix(root).expect("inside the example").to_string_lossy().into_owned());
        }
    }
}

impl Example {
    fn new() -> Example {
        let runfiles = PathBuf::from(std::env::var("TEST_SRCDIR").expect("run it with bazel test"));
        let root = runfiles.join(std::env::var("TEST_WORKSPACE").unwrap_or_else(|_| "_main".into())).join(EXAMPLE);
        let mut paths = Vec::new();
        walk(&root, &root, &mut paths);
        paths.sort();
        Example { root, paths }
    }
}

impl Files for Example {
    fn paths(&self) -> Vec<String> {
        self.paths.clone()
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        std::fs::read(self.root.join(path)).ok()
    }
}

// spec: spec-components.generator/the-result-loads
#[test]
fn the_generated_example_loads_with_no_problem_and_no_cycle() {
    let example = Example::new();
    assert!(example.paths.iter().any(|path| path == "specs/pkg-crates-billing/boundary.toml"), "{:#?}", example.paths);

    let project = match load(&example) {
        Ok(project) => project,
        Err(problems) => {
            assert!(problems.iter().all(|problem| problem.code != Code::DependencyCycle), "{problems:#?}");
            panic!("the example does not load: {problems:#?}");
        }
    };

    let mut ids: Vec<&str> = project.components().iter().map(|component| component.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["accounts", "legacy", "pkg-crates-billing", "pkg-crates-core", "pkg-crates-util", "pkg-tools", "pkg-tools-whole-repo"]);
}
