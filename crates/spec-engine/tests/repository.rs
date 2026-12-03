//! The specs of this repository, validated: every scenario is declared by a test or is a judgment,
//! and the ledger holds the current fingerprint of everything. It fails when a component with specs
//! changes and `alondra spec run` or a verdict is missing (`docs/architecture/specs.md`).
use std::path::PathBuf;

use alondra_spec_engine::{Coverage, Files, ReportStatus, State, load, matches};

/// The components whose files are most of the repository, and those that depend on one of them:
/// Bazel hands this test only the files the other components list, so their records are checked on
/// the whole tree by `alondra-spec validate` in the pull request check.
const CHECKED_ON_THE_WHOLE_TREE: [&str; 4] = ["legacy", "state-machines", "mac-inventory", "tui-shell"];

fn of_a_component_checked_on_the_whole_tree(subject: &str) -> bool {
    let component = subject.split(['.', '/']).next().unwrap_or_default();
    CHECKED_ON_THE_WHOLE_TREE.contains(&component)
}

/// The source files Bazel hands this test, read from its runfiles.
struct Runfiles {
    root: PathBuf,
    paths: Vec<String>,
}

impl Runfiles {
    fn new() -> Runfiles {
        let root = PathBuf::from(std::env::var("TEST_SRCDIR").expect("run it with bazel test")).join(std::env::var("TEST_WORKSPACE").unwrap_or_else(|_| "_main".into()));
        let list = std::fs::read_to_string(root.join(env!("REPOSITORY_FILES"))).expect("the list of repository files is not in the runfiles");
        let paths = list.split_whitespace().map(str::to_owned).collect();
        Runfiles { root, paths }
    }
}

impl Files for Runfiles {
    fn paths(&self) -> Vec<String> {
        self.paths.clone()
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        std::fs::read(self.root.join(path)).ok()
    }
}

#[test]
fn the_specs_of_this_repository_are_validated() {
    let project = match load(&Runfiles::new()) {
        Ok(project) => project,
        Err(problems) => panic!("the specs of this repository do not load: {problems:#?}"),
    };
    assert!(project.settings().specs.enabled, "alondra.toml does not turn specs on");
    assert!(!project.specs().is_empty(), "no spec was found: the runfiles are missing the specs folder");

    let report = project.report(None);

    let pending: Vec<String> = report.items.iter().filter(|item| item.state != State::Valid && !of_a_component_checked_on_the_whole_tree(&item.subject)).map(|item| format!("{} {} {}", item.state.as_str(), item.kind.as_str(), item.subject)).collect();
    assert!(pending.is_empty(), "not validated (alondra spec validate):\n{}", pending.join("\n"));
    assert!(matches!(report.status, ReportStatus::Clean | ReportStatus::Pending));
    assert_eq!(report.leftover, Vec::<String>::new(), "ledger files of subjects that no longer exist");
}

#[test]
fn the_files_tools_generate_and_git_versions_are_ignored_by_the_specs() {
    let project = load(&Runfiles::new()).expect("the specs of this repository load");
    let generated = [
        ".musts/ledger/root%2Fcrate-alondra",
        "Cargo.lock",
        "MODULE.bazel.lock",
        "Package.resolved",
        "agent-host/pnpm-lock.yaml",
        "web/package-lock.json",
    ];
    let named_by_a_component = |path: &str| project.components().iter().any(|component| component.inputs.iter().any(|pattern| matches(pattern, path)));
    let not_ignored: Vec<&str> = generated.into_iter().filter(|path| project.classify(path) != Coverage::Ignored && !named_by_a_component(path)).collect();
    assert_eq!(not_ignored, Vec::<&str>::new(), "a delivery whose commit changes these is refused as uncovered");
}
