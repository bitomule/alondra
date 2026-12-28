use super::*;
use crate::test_support::Directory;
use std::process::Command;

const SETTINGS: &str = "format = 2\n\n[specs]\nenabled = true\nengine = 'probata'\nignore = ['Cargo.lock']\n";
const METHODS: &str = "[method.unit]\n\n[runner.unit]\npath = \"tools/runner.sh\"\ninputs = [\"state/\"]\n";
const BILLING: &str = "Feature: Billing\n\n  @unit\n  Scenario: Refund what is left\n    Given a paid order of 30 EUR\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n";
const REFUND_TWICE: &str = "\n  @unit\n  Scenario: Refund twice\n    When the rest is refunded\n    Then nothing is left\n";
const TEST_MARK: &str = concat!("// ", "spec: billing/refund-what-is-left [unit]\nfn refunds() {}\n");
const CODE_MARK: &str = concat!("// ", "implements: billing\nfn refund() {}\n");
const CHECK: &str = "billing/refund-what-is-left [unit]";
const ENTRY: &str = "billing/methods/refund-what-is-left/unit.json";
const LEDGER: &str = "refs/probata/ledger";
/// The worktree, commit and base a reading in a process of its own reads, set only by the test
/// that starts that process.
const CHILD_READS: [&str; 3] = ["PROBATA_READING_TEST_ROOT", "PROBATA_READING_TEST_COMMIT", "PROBATA_READING_TEST_BASE"];
/// The exit status of that process once its reading listed checks.
const READ_IN_A_CHILD: i32 = 3;
/// A runner of the methods protocol that passes the one check of the fixture.
const RUNNER: &str = r#"#!/bin/sh
read -r request
case "$request" in
  *'"request":"run"'*) echo '{"protocol":"probata.methods/1","results":[{"id":"billing/refund-what-is-left[unit]","passed":true,"detail":"passed"}]}' ;;
  *) echo '{"protocol":"probata.methods/1","tasks":[{"id":"all","satisfies":["billing/refund-what-is-left[unit]"],"inputs":["src/refund.rs"],"payload":{}}]}' ;;
esac
"#;

pub(crate) fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git").current_dir(dir).args(["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "-c", "maintenance.auto=false"]).args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().expect("git runs");
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

pub(crate) fn write(root: &Path, path: &str, text: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

pub(crate) fn commit(root: &Path, message: &str) -> String {
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", message]);
    git(root, &["rev-parse", "HEAD"])
}

/// A repository with an `origin` and, on its branch `work`, the worktree of a task.
pub(crate) struct Project {
    pub(crate) dir: Directory,
    pub(crate) root: PathBuf,
    base: String,
}

impl Project {
    fn new() -> Self {
        Self::with_runner(RUNNER)
    }

    pub(crate) fn with_runner(runner: &str) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let dir = Directory::new();
        std::fs::create_dir_all(dir.join("home")).unwrap();
        let repo = dir.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        for (path, text) in [
            ("alondra.toml", SETTINGS), ("specs/probata.toml", METHODS), ("specs/billing/billing.feature", BILLING), ("tests/refund_test.rs", TEST_MARK),
            ("src/refund.rs", CODE_MARK), ("state/rates.txt", "1.0\n"), ("README.md", "Refunds\n"), ("tools/runner.sh", runner),
        ] {
            write(&repo, path, text);
        }
        std::fs::set_permissions(repo.join("tools/runner.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let base = commit(&repo, "Refunds");
        git(&dir, &["clone", "-q", "--bare", "repo", "origin.git"]);
        git(&repo, &["remote", "add", "origin", dir.join("origin.git").to_str().unwrap()]);
        let root = dir.join("tree");
        git(&repo, &["worktree", "add", "-q", "-b", "work", root.to_str().unwrap()]);
        Self { dir, root, base }
    }

    pub(crate) fn head(&self) -> String {
        git(&self.root, &["rev-parse", "HEAD"])
    }

    fn read(&self) -> ProbataReading {
        read(&self.root, &self.head(), Some(&self.base)).expect("the commit is read")
    }

    fn check(&self) -> ProbataCheck {
        found(&self.read())
    }

    /// Records what `alondra spec run` does, through the runner of the project.
    fn run(&self) {
        let workspace = probata::read(&Source::Folder, &[self.root.join("specs")], &self.root).unwrap();
        let validated = workspace.validate(&self.root, probata::Validation::Run { all: false, component: None, report: None }).unwrap();
        assert!(validated.runs.iter().all(|run| run.passed), "{:?}", validated.runs.iter().map(|run| &run.detail).collect::<Vec<_>>());
        ledger::store::close(&self.root);
    }
}

fn found(reading: &ProbataReading) -> ProbataCheck {
    reading.checks.iter().find(|check| check.subject == CHECK).cloned().unwrap_or_else(|| panic!("{reading:?}"))
}

/// Records `verdict` for the check of the fixture in the clone at `root`, at its fingerprint there.
pub(crate) fn record(root: &Path, verdict: &str) {
    let workspace = probata::read(&Source::Folder, &[root.join("specs")], root).unwrap();
    let check = workspace.checks(root).unwrap().into_iter().find(|check| named(check) == CHECK).unwrap();
    let address = ledger::address(root, ENTRY);
    let mut entry = ledger::read_judged(&address).unwrap();
    ledger::add_judgement(&mut entry, ledger::Judgement { fingerprint: check.fingerprint.unwrap(), verdict: verdict.into(), evidence: vec![], inputs: check.inputs, model: None });
    ledger::write_entry(&address, &entry).unwrap();
    ledger::store::open(root).unwrap().save().unwrap();
}

/// Every file under `dir` with its bytes, git's own folders left out.
fn tree(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap().map(Result::unwrap).filter(|entry| entry.file_name() != ".git" && entry.file_name() != "origin.git") {
        match entry.file_type().unwrap().is_dir() {
            true => files.extend(tree(&entry.path())),
            false => drop(files.insert(entry.path(), std::fs::read(entry.path()).unwrap())),
        }
    }
    files
}

// spec: spec-reading/probata-commits/same-fingerprint-as-the-command [unit]
#[test]
fn the_service_reads_a_check_at_the_fingerprint_the_command_records() {
    let project = Project::new();
    project.run();

    let check = project.check();

    assert_eq!(check.state, ProbataState::Valid);
    assert_eq!(check.kind, ProbataKind::Test);
    let entry: serde_json::Value = serde_json::from_str(&git(&project.root, &["show", &format!("{LEDGER}:{ENTRY}")])).unwrap();
    assert_eq!(entry["entries"][0]["fingerprint"].as_str(), check.fingerprint.as_deref());
    assert!(check.fingerprint.is_some());
}

// spec: spec-reading/probata-commits/only-the-commit-of-the-worktree [unit]
#[test]
fn a_worktree_that_is_not_exactly_at_the_commit_is_not_read() {
    let project = Project::new();
    project.run();
    let second = project.head();
    for (path, text) in [("tests/refund_test.rs", "fn changed() {}\n"), ("src/extra.rs", "fn extra() {}\n")] {
        write(&project.root, path, text);
        assert_eq!(read(&project.root, &second, Some(&project.base)), Err(ProbataUnread::NotClean(vec![path.into()])));
        std::fs::remove_file(project.root.join(path)).unwrap();
        git(&project.root, &["checkout", "-q", "HEAD", "--", "tests"]);
    }
    write(&project.root, "README.md", "Refunds and more\n");
    let third = commit(&project.root, "Say more");
    assert_eq!(read(&project.root, &second, Some(&project.base)), Err(ProbataUnread::NotCheckedOut { head: third }));
}

// spec: spec-reading/probata-commits/changed-while-it-is-read [unit]
#[test]
fn a_worktree_that_changes_while_it_is_read_is_not_taken() {
    let project = Project::new();
    let read = read_then(&project.root, &project.head(), None, &|| write(&project.root, "tests/refund_test.rs", "fn changed() {}\n"));
    assert_eq!(read, Err(ProbataUnread::NotClean(vec!["tests/refund_test.rs".into()])));
}

// spec: spec-reading/probata-commits/no-other-copy [unit]
#[test]
fn reading_leaves_the_worktrees_and_every_file_as_they_were() {
    let project = Project::new();
    project.run();
    let (home, temporary) = (project.dir.join("home"), project.dir.join("temporary"));
    write(&home, ".alondra/config.toml", "[nodes]\n");
    write(&temporary, "kept.txt", "kept\n");
    let (worktrees, files) = (git(&project.root, &["worktree", "list"]), tree(&project.dir));

    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "probata_reading::tests::reads_in_a_process_of_its_own"])
        .env(CHILD_READS[0], &project.root).env(CHILD_READS[1], project.head()).env(CHILD_READS[2], &project.base)
        .env("HOME", &home).env("ALONDRA_HOME", home.join(".alondra")).env("TMPDIR", &temporary)
        .output().unwrap();

    assert_eq!(child.status.code(), Some(READ_IN_A_CHILD), "{}\n{}", String::from_utf8_lossy(&child.stdout), String::from_utf8_lossy(&child.stderr));
    assert_eq!(git(&project.root, &["worktree", "list"]), worktrees);
    assert_eq!(tree(&project.dir), files);
}

/// The reading of the test above, in a process whose home, Alondra's home and temporary folder are
/// the fixture's. Run on its own, it reads nothing.
#[test]
fn reads_in_a_process_of_its_own() {
    let [Some(root), Some(commit), Some(base)] = CHILD_READS.map(std::env::var_os) else { return };
    let reading = read(Path::new(&root), commit.to_str().unwrap(), base.to_str()).expect("the commit is read");
    assert!(!reading.checks.is_empty());
    std::process::exit(READ_IN_A_CHILD);
}

#[test]
fn a_changed_file_is_uncovered_when_the_project_says_nothing_of_it() {
    let project = Project::new();
    for (path, text) in [("tools/report.py", "print()\n"), ("Cargo.lock", "version = 4\n"), ("state/limits.txt", "30\n"), ("src/rest.rs", CODE_MARK), ("specs/billing/adr/whole.md", "---\ntitle: Whole refunds\n---\n\nText.\n")] {
        write(&project.root, path, text);
    }
    std::fs::remove_file(project.root.join("README.md")).unwrap();
    commit(&project.root, "Several files");
    let reading = project.read();
    assert_eq!(reading.problems, []);
    assert_eq!(reading.uncovered, ["tools/report.py"]);
}

// spec: spec-cli/changed-files/same-answer-as-the-delivery [unit]
#[test]
fn the_command_ci_runs_and_the_delivery_name_the_same_files() {
    let mut project = Project::new();
    write(&project.root, "tools/old.py", "print('old')\n");
    project.base = commit(&project.root, "A file no spec covers");
    for (path, text) in [("tools/old.py", "print('older')\n"), ("tools/report.py", "print()\n"), ("src/tax.rs", CODE_MARK), ("Cargo.lock", "version = 4\n"), ("state/limits.txt", "30\n")] {
        write(&project.root, path, text);
    }
    commit(&project.root, "Changes with and without a spec");

    let mut out = vec![];
    let command = ["alondra-spec", "validate", "--json", "--base", &project.base].map(std::ffi::OsString::from);
    let code = alondra_spec_cli::standalone_in(command, &project.root, vec![], &mut out).unwrap();
    ledger::store::close(&project.root);
    let report: serde_json::Value = serde_json::from_slice(&out).unwrap();
    let named: Vec<&str> = report["items"].as_array().unwrap().iter().filter(|item| item["kind"] == "file").map(|item| item["subject"].as_str().unwrap()).collect();

    assert_eq!((code, named), (1, vec!["tools/old.py", "tools/report.py"]));
    assert_eq!(project.read().uncovered, ["tools/old.py", "tools/report.py"]);
}

// spec: spec-reading/probata-commits/says-what-origin-lacks [unit]
#[test]
fn a_result_origin_does_not_hold_is_not_shared() {
    let project = Project::new();
    record(&project.root, "met");
    let check = project.check();
    assert_eq!((check.state, check.shared), (ProbataState::Valid, Some(false)));

    git(&project.root, &["push", "-q", "origin", &format!("{LEDGER}:{LEDGER}")]);
    assert_eq!(project.check().shared, Some(true));
}

// spec: spec-reading/probata-commits/the-two-ledgers-are-joined [unit]
#[test]
fn a_failure_recorded_in_another_clone_wins_over_a_pass_of_this_one() {
    let project = Project::new();
    let other = project.dir.join("other");
    git(&project.dir, &["clone", "-q", "origin.git", "other"]);
    record(&other, "unmet");
    git(&other, &["push", "-q", "origin", &format!("{LEDGER}:{LEDGER}")]);
    ledger::store::close(&other);
    record(&project.root, "met");

    assert_eq!(project.check().state, ProbataState::Unmet);
}

#[test]
fn a_ledger_origin_does_not_give_is_said_and_the_states_are_those_of_the_clone() {
    let project = Project::new();
    record(&project.root, "met");
    git(&project.root, &["remote", "set-url", "origin", project.dir.join("gone.git").to_str().unwrap()]);
    let reading = project.read();
    assert!(reading.ledger_unread.is_some());
    assert_eq!(found(&reading).state, ProbataState::Valid);
}

#[test]
fn an_origin_that_does_not_answer_leaves_the_ledger_unread_once_the_limit_passes() {
    use std::io::Read as _;
    let project = Project::new();
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("git://{}/project.git", silent.local_addr().unwrap());
    let (connected, asked) = std::sync::mpsc::channel();
    let listener = std::thread::spawn(move || {
        let (mut stream, _) = silent.accept().unwrap();
        connected.send(()).unwrap();
        let _ = stream.read_to_end(&mut vec![]);
    });
    git(&project.root, &["remote", "set-url", "origin", &url]);

    assert!(ask_remote(&project.root, Duration::from_millis(300)).is_err());
    asked.recv().unwrap();
    listener.join().unwrap();
}

// spec: spec-reading/probata-commits/reading-only-reads [unit]
#[test]
fn reading_starts_no_runner_and_moves_no_reference() {
    let project = Project::with_runner("#!/bin/sh\n: > ran.txt\n");
    let (origin, other) = (project.dir.join("origin.git"), project.dir.join("other"));
    git(&project.dir, &["clone", "-q", "origin.git", "other"]);
    record(&other, "unmet");
    git(&other, &["push", "-q", "origin", &format!("{LEDGER}:{LEDGER}")]);
    ledger::store::close(&other);
    record(&project.root, "met");
    write(&project.root, "tests/refund_test.rs", &format!("{TEST_MARK}fn more() {{}}\n"));
    commit(&project.root, "Test more");
    let references = |dir: &Path| git(dir, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads", LEDGER]);
    let before = (references(project.root.as_path()), references(origin.as_path()));
    assert_ne!(git(&project.root, &["rev-parse", LEDGER]), git(&origin, &["rev-parse", LEDGER]), "the two ledgers differ");

    assert_eq!(project.check().state, ProbataState::Pending);

    assert!(!tree(&project.dir).keys().any(|path| path.ends_with("ran.txt")));
    assert_eq!((references(project.root.as_path()), references(origin.as_path())), before);
}

// spec: spec-reading/probata-commits/each-reading-sees-the-ledger-of-now [unit]
#[test]
fn a_result_recorded_after_a_reading_is_seen_by_the_next_one() {
    let project = Project::new();
    assert_eq!(project.check().state, ProbataState::Pending);
    project.run();
    assert_eq!(project.check().state, ProbataState::Valid);
}

#[test]
fn specs_probata_cannot_read_list_every_error_by_file_and_line() {
    let project = Project::new();
    write(&project.root, "specs/billing/billing.feature", &BILLING.replace("    Then the customer receives 10 EUR\n", ""));
    commit(&project.root, "Half a rule");
    let reading = project.read();
    assert_eq!(reading.checks, []);
    assert!(!reading.problems.is_empty());
    assert!(reading.problems.iter().all(|problem| problem.path == "specs/billing/billing.feature" && problem.line > 0), "{:?}", reading.problems);
}

#[test]
fn a_rule_is_read_with_its_steps_and_the_tests_that_name_it() {
    let rules = Project::new().read().rules;
    assert_eq!(rules, [ProbataRule {
        id: "billing/refund-what-is-left".into(),
        path: "specs/billing/billing.feature".into(),
        title: "Refund what is left".into(),
        steps: vec!["Given a paid order of 30 EUR".into(), "When 10 EUR are refunded".into(), "Then the customer receives 10 EUR".into()],
        criteria: None,
        tests: vec![("tests/refund_test.rs".into(), 1)],
    }]);
}

#[test]
fn a_proposal_is_read_over_the_commit_and_nothing_is_written() {
    let project = Project::new();
    let propose = |files: &[(&str, &str)]| {
        let changes: SpecFiles = files.iter().map(|(path, text)| ((*path).to_owned(), Some((*text).into()))).collect();
        proposal(&project.root, &changes).unwrap()
    };
    let files = tree(&project.dir);
    let returns = "Feature: Returns\n\n  @unit\n  Scenario: Return a parcel\n    When a parcel comes back\n    Then its order is refunded\n";
    let depends = ("specs/returns/returns.toml", "depends = ['billing']\n");
    assert_eq!(propose(&[("specs/returns/returns.feature", returns), depends]), []);
    assert_eq!(propose(&[("specs/returns/returns.feature", returns), ("specs/returns/returns.toml", "depends = ['shipping']\n")]).iter().map(|problem| problem.path.as_str()).collect::<Vec<_>>(), ["specs/returns/returns.toml"]);
    assert_eq!(propose(&[("specs/notes.txt", "notes")]).iter().map(|problem| problem.path.as_str()).collect::<Vec<_>>(), ["specs/notes.txt"]);
    let drawn = returns.replace("  Scenario: Return a parcel\n", "  Scenario: Return a parcel\n    Assets: specs/returns/flow.mmd\n\n");
    let flow = ("specs/returns/flow.mmd", "flowchart LR\n  Parcel --> Refund\n");
    assert_eq!(propose(&[("specs/returns/returns.feature", &drawn), depends, flow]), [], "a diagram a scenario cites is part of the proposal");
    assert_eq!(tree(&project.dir), files);
}

// spec: spec-summaries/spec-view/marked-views [unit]
// spec: spec-summaries/spec-view/problems [unit]
#[test]
fn the_views_of_a_draft_come_marked_against_the_commit_and_name_its_errors() {
    let project = Project::new();
    let rev = project.head();
    let views_of = |text: &str| views(&project.root, &rev, &[("specs/billing/billing.feature".to_owned(), Some(text.to_owned()))], Some("billing")).unwrap();
    let files = tree(&project.dir);

    let answer = views_of(&BILLING.replace("receives 10 EUR", "receives 9 EUR"));
    assert_eq!(answer["problems"], serde_json::json!([]), "{answer}");
    let refund = answer["views"].as_array().unwrap().iter()
        .find(|view| view["ref"].as_str().is_some_and(|reference| reference.ends_with("refund-what-is-left")))
        .unwrap_or_else(|| panic!("{answer}"));
    assert_eq!(refund["change"], "changed", "{refund}");
    assert!(refund["was"].to_string().contains("receives 10 EUR"), "{refund}");
    assert!(!answer.to_string().contains(&project.root.display().to_string()), "files are named from the worktree: {answer}");

    let broken = views_of(&BILLING.replace("    Then the customer receives 10 EUR\n", ""));
    assert_eq!(broken["views"], serde_json::json!([]), "{broken}");
    assert!(broken["problems"].as_array().unwrap().iter().any(|problem| problem["file"] == "specs/billing/billing.feature" && problem["line"].as_u64() > Some(0)), "{broken}");
    assert_eq!(tree(&project.dir), files);
}

// spec: spec-proposals/probata-proposals/a-proposal-probata-reads [unit]
#[test]
fn a_diagram_no_rule_lists_is_part_of_a_proposal() {
    let project = Project::new();
    write(&project.root, "specs/billing/levels.mmd", "flowchart LR\n  A --> B\n");
    commit(&project.root, "Levels");
    let changes: SpecFiles = [("specs/billing/levels.mmd", "flowchart LR\n  A --> C\n"), ("specs/billing/flow.mmd", "flowchart LR\n  Order --> Refund\n")]
        .iter().map(|(path, text)| ((*path).to_owned(), Some((*text).into()))).collect();
    assert_eq!(proposal(&project.root, &changes).unwrap(), []);
}

// spec: spec-summaries/spec-view/problems [unit]
#[test]
fn a_narrowed_view_of_a_refused_draft_names_its_problems() {
    let project = Project::new();
    let returns = "Feature: Returns\n\n  @unit\n  Scenario: Return a parcel\n    Rests on: billing/refund-what-is-left\n    When a parcel comes back\n    Then its order is refunded\n";
    let draft = [
        ("specs/returns/returns.feature".to_owned(), Some(returns.to_owned())),
        ("specs/returns/flow.mmd".to_owned(), Some("flowchart LR\n  Parcel --> Refund\n".to_owned())),
    ];
    for only in ["returns", "billing"] {
        let answer = views(&project.root, &project.head(), &draft, Some(only)).unwrap();
        let codes: Vec<&str> = answer["problems"].as_array().unwrap().iter().filter_map(|problem| problem["code"].as_str()).collect();
        assert_eq!(codes, ["P096", "P091"], "{answer}");
    }
}

const OLD_DECISION: &str = "+++\ntitle = \"Refund everything\"\ncomponent = \"billing\"\n+++\n\n## Context\n\nOrders are small.\n\n## Decision\n\nA refund gives everything back.\n\n## Consequences\n\nNo partial refunds.\n\n## Confirmation\n\nA test.\n";

// spec: spec-proposals/probata-proposals/a-decision-is-an-adr [unit]
#[test]
fn the_record_of_a_decision_is_one_probata_reads() {
    let project = Project::new();
    write(&project.root, "specs/billing/adr/refund-everything.md", OLD_DECISION);
    let head = commit(&project.root, "Decide on refunds");
    let decision = specs::DecisionFields {
        id: "billing/refund-in-parts".into(), title: "Refund \"what is left\"".into(), context: "Orders grew.".into(), decision: "A refund gives back what is left.".into(),
        consequences: "Partial refunds exist.".into(), confirmation: "A test refunds twice.".into(), supersedes: vec!["billing/refund-everything".into()],
    };
    let written = specs::decision_record_files(&decision, Some("specs/billing"), &Commit::of(&project.root, "HEAD").unwrap()).unwrap();
    assert_eq!(written.keys().collect::<Vec<_>>(), ["specs/billing/adr/refund-in-parts.md"]);

    assert_eq!(proposal(&project.root, &written).unwrap(), []);
    let proposed = written.iter().map(|(path, content)| (path.clone(), content.as_ref().and_then(SpecContent::text).map(str::to_owned))).collect();
    let read = map(&project.root, &ProbataMapAsk { head: head.clone(), proposed, base: head, base_over: vec![], states: false }).unwrap();

    let shown = read.views["views"].as_array().unwrap().iter()
        .find(|view| view["view"] == "decision" && view["ref"].as_str().is_some_and(|reference| reference.ends_with("refund-in-parts")))
        .unwrap_or_else(|| panic!("{}", read.views)).to_string();
    for wanted in ["Refund \\\"what is left\\\"", "\"new\"", "refund-everything", "Orders grew.", "A refund gives back what is left.", "Partial refunds exist.", "A test refunds twice."] {
        assert!(shown.contains(wanted), "it lacks «{wanted}»: {shown}");
    }
}

// spec: task-specs-screen/diagrams/linked-components [unit]
// spec: task-specs-screen/diagrams/machine-states [unit]
#[test]
fn a_map_keeps_the_state_machines_their_events_and_the_components_linked_to_a_touched_one() {
    let project = Project::new();
    let other = |title: &str| format!("Feature: {title}\n\n  @unit\n  Scenario: Keep {title}\n    When it is asked\n    Then it answers\n");
    for (path, text) in [
        ("specs/billing/billing.toml", "depends = [\"ledger\"]\n\n[machine.Order]\nverify = [\"unit\"]\nstates = [\"placed*\", \"paid!\"]\ntransitions = [{ event = \"pay\", from = \"placed\", to = \"paid\" }]\n".to_owned()),
        ("specs/ledger/ledger.feature", other("Ledger")),
        ("specs/shipping/shipping.feature", other("Shipping")), ("specs/shipping/shipping.toml", "depends = [\"billing\"]\n".to_owned()),
        ("specs/search/search.feature", other("Search")),
    ] {
        write(&project.root, path, &text);
    }
    let base = commit(&project.root, "Add the components");
    write(&project.root, "specs/billing/billing.feature", &BILLING.replace("receives 10 EUR", "receives 9 EUR"));
    let head = commit(&project.root, "Change a refund");
    let ask = |states| ProbataMapAsk { head: head.clone(), base: base.clone(), states, ..Default::default() };
    let read = map(&project.root, &ask(true)).unwrap();
    let machine = read.views["views"].as_array().unwrap().iter().find(|view| view["view"] == "state-machine").unwrap_or_else(|| panic!("{}", read.views));
    assert_eq!((&machine["ref"], &machine["edges"][0]["change"]), (&json!("billing/Order"), &json!("unchanged")));
    assert_eq!(read.events.iter().map(|event| (&event["ref"], event["state"].is_string())).collect::<Vec<_>>(), [(&json!("billing/Order/pay"), true)]);
    assert_eq!(read.links.iter().map(|component| &component["id"]).collect::<Vec<_>>(), [&json!("ledger"), &json!("shipping")]);
    assert!(map(&project.root, &ask(false)).unwrap().events.is_empty());
}

const JUDGED: &str = "[method.unit]\n\n[runner.unit]\npath = \"tools/runner.sh\"\ninputs = [\"state/\"]\n\n[method.tone]\njudged = \"agent\"\n\n[method.look]\njudged = \"capture\"\nby = \"person\"\n";
const PARTS: &str = "@spec:billing.parts\nFeature: Refunds in parts\n\n  @unit @tone @id:part\n  Scenario: Part of an order\n    Criteria: it is polite\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n\n  @look @id:sheet\n  Scenario: The refund sheet\n    Criteria: the total shows\n    Evidence: shots/sheet.png\n    When 10 EUR are refunded\n    Then the sheet shows 10 EUR\n";

// spec: task-specs-screen/diagrams/impact [unit]
// spec: task-specs-screen/diagrams/impact-unread [unit]
#[test]
fn a_map_keeps_what_the_change_opens_again_and_says_when_it_could_not_be_read() {
    let project = Project::new();
    write(&project.root, "specs/probata.toml", JUDGED);
    write(&project.root, "specs/billing/parts.feature", PARTS);
    write(&project.root, "tests/parts_test.rs", concat!("// ", "spec: billing/parts/part [unit]\nfn part() {}\n"));
    let base = commit(&project.root, "Refunds in parts");
    let changed = PARTS.replace("10 EUR", "9 EUR");
    let proposed = vec![("specs/billing/parts.feature".to_owned(), Some(changed.clone()))];
    let plan = ProbataMapAsk { head: base.clone(), proposed, base: base.clone(), ..Default::default() };
    let judgment = |reference: &str, title: &str, asked| ReopenedJudgment { reference: reference.into(), title: title.into(), asked };
    let by = |method: &str, by_person| ReopenedCheck::Method { method: method.into(), by_person, on: None };
    let opened = Some(ProbataImpact::Reopens {
        tests: vec!["tests/parts_test.rs".into()],
        judgments: vec![
            judgment("billing/parts", "Refunds in parts", ReopenedCheck::Composition),
            judgment("billing/parts/part", "Part of an order", by("tone", false)),
            judgment("billing/parts/sheet", "The refund sheet", by("look", true)),
        ],
    });
    assert_eq!(map(&project.root, &plan).unwrap().impact, opened);
    let same = ProbataMapAsk { head: base.clone(), base: base.clone(), ..Default::default() };
    assert_eq!(map(&project.root, &same).unwrap().impact, Some(ProbataImpact::Reopens { tests: vec![], judgments: vec![] }));

    write(&project.root, "src/orphan.rs", concat!("// ", "implements: gone\n"));
    assert_eq!(map(&project.root, &plan).unwrap().impact, Some(ProbataImpact::Unread));
    std::fs::remove_file(project.root.join("src/orphan.rs")).unwrap();

    write(&project.root, "specs/billing/parts.feature", &changed);
    let head = commit(&project.root, "Refund less");
    assert_eq!(map(&project.root, &ProbataMapAsk { head, base, states: true, ..Default::default() }).unwrap().impact, opened);
}

// spec: task-specs-screen/diagrams/removed-machine [unit]
#[test]
fn a_map_keeps_a_removed_state_machine_whole() {
    let project = Project::new();
    write(&project.root, "specs/billing/billing.toml", "[machine.Order]\nverify = [\"unit\"]\nstates = [\"placed*\", \"paid!\"]\ntransitions = [{ event = \"pay\", from = \"placed\", to = \"paid\" }]\n");
    let base = commit(&project.root, "Add the machine");
    let proposed = vec![("specs/billing/billing.toml".to_owned(), None)];
    let read = map(&project.root, &ProbataMapAsk { head: base.clone(), proposed, base, ..Default::default() }).unwrap();
    let machine = read.views["views"].as_array().unwrap().iter().find(|view| view["view"] == "state-machine").unwrap_or_else(|| panic!("{}", read.views));
    assert_eq!((&machine["change"], machine["states"].as_array().map(Vec::len), &machine["edges"][0]["change"]), (&json!("removed"), Some(2), &json!("removed")));
}

#[test]
fn an_updated_branch_gives_back_the_checks_the_base_reopened() {
    use alondra_engine_ports::branch_refresh::BranchRefresher as _;
    let project = Project::new();
    project.run();
    let expired = || crate::branch_refresh::GitBranchRefresher.expired(&project.root, &project.head()).unwrap();
    assert_eq!(expired(), Default::default());
    write(&project.root, "src/refund.rs", &format!("{CODE_MARK}fn rates() {{}}\n"));
    commit(&project.root, "What the base changed");
    assert_eq!(expired().tests, [CHECK]);
}

fn computed_for(root: &Path) -> usize {
    COMPUTED.lock().unwrap().iter().filter(|computed| *computed == root).count()
}

#[test]
fn the_same_commit_base_and_ledger_are_read_once() {
    let project = Project::new();

    let first = project.read();
    let second = project.read();

    assert_eq!(first, second);
    assert_eq!(computed_for(&project.root), 1, "the second reading is the first one");
}

#[test]
fn a_result_recorded_between_two_readings_makes_the_second_read_again() {
    let project = Project::new();
    assert_eq!(project.check().state, ProbataState::Pending);

    project.run();

    assert_eq!(project.check().state, ProbataState::Valid);
    assert_eq!(computed_for(&project.root), 2);
}

#[test]
fn a_call_that_comes_while_a_reading_is_under_way_waits_for_it_instead_of_reading_again() {
    let project = Project::new();
    let (listed, reading) = (std::sync::mpsc::channel::<()>(), std::sync::mpsc::channel::<()>());
    let (root, commit, base) = (project.root.clone(), project.head(), project.base.clone());
    let slow = std::thread::spawn(move || {
        read_then(&root, &commit, Some(&base), &|| {
            listed.0.send(()).unwrap();
            reading.1.recv().unwrap();
        })
    });
    listed.1.recv().unwrap();

    let (root, commit, base) = (project.root.clone(), project.head(), project.base.clone());
    let retry = std::thread::spawn(move || read(&root, &commit, Some(&base)));
    reading.0.send(()).unwrap();

    let (slow, retry) = (slow.join().unwrap().unwrap(), retry.join().unwrap().unwrap());
    assert_eq!(slow, retry);
    assert_eq!(computed_for(&project.root), 1, "the retry used the reading that was under way");
}

#[test]
fn a_reading_against_no_base_comes_from_the_one_against_the_base() {
    let project = Project::new();
    write(&project.root, "src/unchecked.rs", "fn unchecked() {}\n");
    commit(&project.root, "A file no check reads");
    let against_base = read(&project.root, &project.head(), Some(&project.base)).unwrap();
    assert_eq!(against_base.uncovered, ["src/unchecked.rs"]);

    let alone = read(&project.root, &project.head(), None).unwrap();

    assert_eq!(computed_for(&project.root), 1, "the commit was read once");
    assert_eq!(alone, of_folder(&project.root, &project.head(), None).unwrap());
}

#[test]
fn a_reading_is_still_kept_after_those_of_other_tasks() {
    let key = |commit: usize| Key { root: PathBuf::from("/kept-among-other-tasks"), commit: commit.to_string(), base: Some("base".into()), ledger: String::new() };
    for commit in (0..=16).chain([0]) {
        kept(key(commit), || Ok(ProbataReading::default()), &|| {}).unwrap();
    }

    assert_eq!(computed_for(Path::new("/kept-among-other-tasks")), 17, "the first one was not read again");
}

/// The command of each git process that starts while a process of its own reads `project`.
fn git_commands(project: &Project) -> Vec<String> {
    let trace = project.dir.join("trace");
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "probata_reading::tests::reads_in_a_process_of_its_own"])
        .env(CHILD_READS[0], &project.root).env(CHILD_READS[1], project.head()).env(CHILD_READS[2], &project.base)
        .env("GIT_TRACE2", &trace)
        .output().unwrap();

    assert_eq!(child.status.code(), Some(READ_IN_A_CHILD), "{}\n{}", String::from_utf8_lossy(&child.stdout), String::from_utf8_lossy(&child.stderr));
    let traced = std::fs::read_to_string(&trace).unwrap();
    std::fs::remove_file(trace).unwrap();
    traced.lines().filter_map(|line| Some(line.split_once(" start ")?.1.to_owned())).collect()
}

/// How many git processes start while a project with `rules` rules whose results are looked up in
/// the ledger is read.
fn git_processes(rules: usize) -> usize {
    let project = Project::new();
    let pages: String = (0..rules).map(|i| format!("\n  @look\n  Scenario: Page {i}\n    Criteria: The page reads well\n    Evidence: shots/*.png\n    When a buyer opens page {i}\n    Then it reads well\n")).collect();
    write(&project.root, "specs/probata.toml", &format!("{METHODS}\n[method.look]\njudged = \"capture\"\n"));
    write(&project.root, "specs/pages/pages.feature", &format!("Feature: Pages\n{pages}"));
    write(&project.root, "shots/page.png", "a page");
    commit(&project.root, "Pages");
    git_commands(&project).len()
}

#[test]
fn a_reading_starts_as_many_git_processes_for_many_checks_as_for_one() {
    let one = git_processes(1);
    assert!(one > 0, "git was traced");
    assert_eq!(git_processes(8), one);
}

#[test]
fn a_ledger_the_clone_already_holds_is_not_fetched_again() {
    let project = Project::new();
    record(&project.root, "met");
    git(&project.root, &["push", "-q", "origin", &format!("{LEDGER}:{LEDGER}")]);
    let fetches = || git_commands(&project).iter().filter(|command| command.contains(" fetch ")).count();
    assert_eq!(fetches(), 1, "the clone does not hold what origin has yet");
    assert_eq!(fetches(), 0);
}

#[test]
fn a_reading_lists_the_checks_of_its_commit_and_never_those_of_its_base() {
    for (path, text) in [
        ("tests/refund_test.rs", format!("{TEST_MARK}fn more() {{}}\n")),
        ("specs/billing/billing.feature", format!("{BILLING}{REFUND_TWICE}")),
    ] {
        let project = Project::new();
        write(&project.root, path, &text);
        commit(&project.root, "Change");
        project.read();
        let listed = LISTED.lock().unwrap().iter().filter(|listed| **listed == project.root).count();
        assert_eq!(listed, 1, "{path}");
    }
}

// spec: merge-queue/queue/component-of-a-changed-file [unit]
#[test]
fn the_component_of_a_changed_file_comes_from_what_the_project_says_of_it() {
    let project = Project::new();
    let code = |reference: &str| format!("// {}{reference}\nfn code() {{}}\n", "implements: ");
    for (path, text) in [
        ("specs/shipping/shipping.feature", "Feature: Shipping\n\n  @unit\n  Scenario: Label carries the address\n    When the label is printed\n    Then it carries the address\n".to_owned()),
        ("specs/invoices/invoices.feature", "Feature: Invoices\n\n  @unit\n  Scenario: Totals add up\n    When the invoice is totalled\n    Then the lines add up\n".to_owned()),
        ("src/old.rs", code("billing")),
    ] {
        write(&project.root, path, &text);
    }
    let base = commit(&project.root, "Three components");
    let label_test = format!("// {}shipping/label-carries-the-address [unit]\nfn label() {{}}\n", "spec: ");
    let cases: [(&str, Option<String>, &[&str], bool); 8] = [
        ("src/tax.rs", Some(code("billing/refund-what-is-left")), &["billing"], false),
        ("tests/label_test.rs", Some(label_test), &["shipping"], false),
        ("src/old.rs", None, &["billing"], false),
        ("specs/invoices/totals.md", Some("Totals\n".into()), &["invoices"], false),
        ("state/rates.txt", Some("2.0\n".into()), &["billing"], false),
        ("Cargo.lock", Some("version = 4\n".into()), &[], false),
        ("specs/probata.toml", Some(format!("{METHODS}\n")), &[], true),
        ("tools/report.py", Some("print()\n".into()), &[], true),
    ];
    for (path, text, components, unplaced) in cases {
        git(&project.root, &["reset", "-q", "--hard", &base]);
        match text {
            Some(text) => write(&project.root, path, &text),
            None => std::fs::remove_file(project.root.join(path)).unwrap(),
        }
        let head = commit(&project.root, path);
        let found = changes(&project.root, &head, &base).expect("the changes are read");
        assert_eq!((found.changed.iter().map(String::as_str).collect::<Vec<_>>(), found.unplaced), (components.to_vec(), unplaced), "{path}");
    }
}

const SCREEN: &str = "billing/refund-screen [look]";
const SCREEN_ENTRY: &str = "billing/methods/refund-screen/look.json";

/// The fixture with one more rule, which a person judges from a capture.
fn with_a_screen() -> Project {
    let project = Project::new();
    write(&project.root, "specs/probata.toml", &format!("{METHODS}\n[method.look]\njudged = \"capture\"\nby = \"person\"\n"));
    write(&project.root, "specs/billing/billing.feature",
        &format!("{BILLING}\n  @look\n  Scenario: Refund screen\n    Criteria: The total is whole\n    Evidence: captures/*.png\n    When the refund is shown\n    Then it shows 12 EUR\n"));
    write(&project.root, "captures/refund.png", "the first capture");
    commit(&project.root, "A screen");
    project
}

fn judged_by_a_person(project: &Project, met: bool) -> PersonJudgment {
    let workspace = probata::read(&Source::Folder, &[project.root.join("specs")], &project.root).unwrap();
    let check = workspace.checks(&project.root).unwrap().into_iter().find(|check| named(check) == SCREEN).unwrap();
    PersonJudgment { subject: SCREEN.into(), inputs: check.fingerprint.unwrap(), met, reasoning: "The total is cut".into() }
}

fn in_origin(project: &Project) -> String {
    git(&project.dir.join("origin.git"), &["for-each-ref", "--format=%(refname)", LEDGER])
        .lines().next().map(|_| git(&project.dir.join("origin.git"), &["show", &format!("{LEDGER}:{SCREEN_ENTRY}")])).unwrap_or_default()
}

// spec: validation-verdicts/person-judgment/alondra-writes-the-answer-to-the-ledger [unit]
#[test]
fn the_judgment_of_the_user_reaches_the_ledger_of_origin_as_a_persons() {
    for (met, verdict) in [(true, "met"), (false, "unmet")] {
        let project = with_a_screen();
        let judgment = judged_by_a_person(&project, met);

        judge_person(&project.root, &judgment).unwrap();

        let here = git(&project.root, &["show", &format!("{LEDGER}:{SCREEN_ENTRY}")]);
        for entry in [here, in_origin(&project)] {
            assert!(entry.contains(&format!("\"verdict\": \"{verdict}\"")) && entry.contains(&judgment.inputs), "{entry}");
        }
        let judged = std::fs::read_to_string(project.root.join(".probata/runs/judgements.jsonl")).unwrap();
        let judged: serde_json::Value = serde_json::from_str(judged.trim()).unwrap();
        assert_eq!(["verdict", "fingerprint", "by", "reasoning"].map(|field| judged[field].as_str()),
            [Some(verdict), Some(judgment.inputs.as_str()), Some("person"), Some("The total is cut")], "{judged}");
    }
}

// spec: validation-verdicts/person-judgment/a-judgment-that-could-not-be-written-is-written-the-next-time-it-is-needed [unit]
#[test]
fn a_judgment_origin_did_not_take_is_shared_once_when_written_again() {
    let project = with_a_screen();
    let judgment = judged_by_a_person(&project, true);
    let (origin, away) = (project.dir.join("origin.git"), project.dir.join("away.git"));
    std::fs::rename(&origin, &away).unwrap();

    let why = judge_person(&project.root, &judgment).unwrap_err();
    assert!(why.contains("origin"), "{why}");
    std::fs::rename(&away, &origin).unwrap();
    judge_person(&project.root, &judgment).unwrap();

    assert_eq!(in_origin(&project).matches("\"verdict\": \"met\"").count(), 1);
}

// spec: validation-verdicts/person-judgment/a-judgment-is-not-written-over-files-the-user-did-not-see [unit]
#[test]
fn a_judgment_is_not_written_once_the_files_the_card_showed_changed() {
    let project = with_a_screen();
    let judgment = judged_by_a_person(&project, true);
    write(&project.root, "captures/refund.png", "another capture");

    let why = judge_person(&project.root, &judgment).unwrap_err();

    assert!(why.contains("not the ones the card showed"), "{why}");
    assert_eq!(in_origin(&project), "");
}

// spec: node-calls/spec-tools/spec-validate-lists-what-is-left [unit]
// spec: node-calls/spec-tools/spec-validate-on-a-worktree-with-everything-validated [unit]
#[test]
fn what_the_tool_validates_lists_what_is_left_and_writes_nothing() {
    let project = Project::new();
    let before = tree(&project.dir);

    let report = alondra_spec_cli::validate_at(&project.root, None).unwrap();

    assert_eq!((report["status"].as_str(), report["total"].as_u64()), (Some("pending"), Some(1)), "{report}");
    let item = &report["items"][0];
    assert_eq!((item["subject"].as_str(), item["method"].as_str(), item["state"].as_str()), (Some("billing/refund-what-is-left"), Some("unit"), Some("missing")), "{report}");
    assert_eq!(tree(&project.dir), before);

    project.run();
    let report = alondra_spec_cli::validate_at(&project.root, None).unwrap();
    assert_eq!((report["status"].as_str(), report["total"].as_u64()), (Some("clean"), Some(0)), "{report}");
    assert_eq!(report["items"], serde_json::json!([]));
}

// spec: node-calls/spec-tools/spec-validate-names-what-it-cannot-read [unit]
#[test]
fn what_the_tool_cannot_read_is_named_by_file_and_line() {
    let project = Project::new();
    write(&project.root, "specs/billing/billing.feature", "Feature: Billing\n\n  @unit\n  Scenario: Refund what is left\n    When 10 EUR are refunded\n");

    let report = alondra_spec_cli::validate_at(&project.root, None).unwrap();

    assert_eq!(report["status"], "unreadable", "{report}");
    let problem = &report["problems"][0];
    assert_eq!((problem["path"].as_str(), problem["line"].as_u64()), (Some("specs/billing/billing.feature"), Some(4)), "{report}");
}

// spec: node-calls/spec-tools/spec-validate-carries-the-warnings-of-alondra-s-own-engine [unit]
#[test]
fn what_the_tool_validates_in_a_project_of_alondras_engine_carries_the_lint_warnings() {
    let dir = Directory::new();
    std::fs::create_dir_all(&*dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    write(&dir, "alondra.toml", "format = 1\n\n[specs]\nenabled = true\n");
    write(&dir, "specs/billing/boundary.toml", "id = \"billing\"\nowns = [\"src/**\"]\n");
    write(&dir, "specs/billing/refunds.feature", "@spec:billing.refunds\nFeature: Refunds return the money\n\n  @id:full @boundary:dependencies\n  Scenario: Full refund\n    Given a paid order of 30 EUR\n    When the order is refunded (src/refunds.rs:12)\n    Then the customer receives 30 EUR (src/refunds.rs:20)\n");
    commit(&dir, "Billing");

    let report = alondra_spec_cli::validate_at(&dir, None).unwrap();

    let warned: Vec<_> = report["lint"].as_array().into_iter().flatten().map(|finding| finding["subject"].as_str()).collect();
    assert_eq!(warned, [Some("src/refunds.rs:12"), Some("src/refunds.rs:20")], "{report}");
}
