//! `alondra spec` and `alondra-spec` are the same commands: for the same repository their entry
//! points print the same report and end with the same exit code.

#[path = "../../test_support.rs"]
mod test_support;

use std::path::Path;

use alondra_cli::args::{Cmd, parse};
use alondra_cli::doctor::system::Real;
use alondra_cli::doctor::{Env, Fix, Selection, Status, diagnose, ledger_driver_check};
use alondra_spec_cli::{LedgerJudgment, RecordKind, RecordVerdict, record_at, record_in, run_in, standalone_in};

const SETTINGS: &str = "format = 1\n\n[specs]\nenabled = true\n";

const REFUNDS: &str = "@spec:billing.refunds
Feature: Refunds return the money

  @id:full
  Scenario: Full refund
    Given a paid order of 30 EUR
    When the order is refunded
    Then the customer receives 30 EUR

  @id:alone @boundary:dependencies
  Scenario: Billing uses no other component
    Given the billing crate
    When its dependencies are listed
    Then none is another component
";

/// A component whose only suite is this test binary asked for its list of tests: a command that
/// ends well and touches nothing.
fn boundary(extra: &str) -> String {
    let program = std::env::current_exe().unwrap().display().to_string();
    format!("id = \"billing\"\nowns = [\"crates/billing/**\"]\n{extra}\n[[suite]]\nid = \"unit\"\nrun = [{program:?}, \"--list\"]\ntests = [\"crates/billing/tests/*.rs\"]\n")
}

fn repository(boundary_toml: &str) -> test_support::Directory {
    let root = test_support::Directory::new();
    let files = [
        ("alondra.toml", SETTINGS),
        ("specs/billing/boundary.toml", boundary_toml),
        ("specs/billing/refunds.feature", REFUNDS),
        ("crates/billing/src/lib.rs", "pub fn refund() {}\n"),
        ("crates/billing/tests/full.rs", "// spec: billing.refunds/full\n#[test]\nfn refunds_in_full() {}\n\n// spec: billing.refunds/alone\n#[test]\nfn alone() {}\n"),
    ];
    for (path, content) in files {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }
    root
}

const PATHS: [&str; 5] = [
    "alondra.toml",
    "specs/billing/boundary.toml",
    "specs/billing/refunds.feature",
    "crates/billing/src/lib.rs",
    "crates/billing/tests/full.rs",
];

fn paths(root: &Path) -> Vec<String> {
    let mut paths: Vec<String> = PATHS.iter().map(|path| (*path).to_owned()).collect();
    paths.extend(ACCOUNTS.iter().map(|(path, _)| *path).filter(|path| root.join(path).is_file()).map(str::to_owned));
    for ledger in ["specs/ledger"] {
        let mut folders = vec![root.join(ledger)];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                match entry.path() {
                    path if path.is_dir() => folders.push(path),
                    path => paths.push(path.strip_prefix(root).unwrap().display().to_string()),
                }
            }
        }
    }
    paths
}

fn arguments(words: &[&str]) -> Vec<std::ffi::OsString> {
    words.iter().map(std::ffi::OsString::from).collect()
}

/// What `alondra-spec <words>` prints and its exit code.
fn alone(root: &Path, words: &[&str]) -> (i32, String) {
    let mut out = vec![];
    let mut args = vec!["alondra-spec"];
    args.extend(words);
    let code = standalone_in(arguments(&args), root, paths(root), &mut out).unwrap();
    (code, String::from_utf8(out).unwrap())
}

/// What `alondra spec <words>` prints and its exit code.
fn inside(root: &Path, words: &[&str]) -> (i32, String) {
    let mut out = vec![];
    let mut args = vec!["alondra", "spec"];
    args.extend(words);
    let cli = parse(arguments(&args));
    let Some(Cmd::Spec { command }) = cli.command else { panic!("`alondra spec` is not a spec command") };
    let code = run_in(root, paths(root), command, cli.json, &mut out).unwrap();
    (code, String::from_utf8(out).unwrap())
}

fn judgment(subject: &str, kind: RecordKind) -> LedgerJudgment {
    LedgerJudgment { subject: subject.to_owned(), kind, verdict: RecordVerdict::Met, evidence: vec![], reasoning: None, nearest_wrong: None }
}

/// What `record_validation` writes of a judgment: whether the ledger got it, and what it says.
fn recorded(root: &Path, judgment: &LedgerJudgment) -> (bool, String) {
    let mut out = vec![];
    let written = record_at(root, judgment, &mut out).unwrap();
    (written, String::from_utf8(out).unwrap())
}

fn assert_same(root: &Path, code: i32) {
    let (alone, inside) = (alone(root, &["validate"]), inside(root, &["validate"]));
    assert_eq!(alone.0, code, "{}", alone.1);
    assert_eq!(inside.0, code, "{}", inside.1);
    assert_eq!(alone.1, inside.1);
}

// spec: spec-cli/same-commands/validate-gives-the-same-report
#[test]
fn both_commands_print_the_same_report_and_end_with_the_same_code_when_everything_is_valid() {
    let root = repository(&boundary(""));
    assert_eq!(alone(&root, &["run", "billing"]).0, 0);
    for scenario in ["billing.refunds/full", "billing.refunds/alone"] {
        assert!(record_in(&root, paths(&root), &judgment(scenario, RecordKind::Adequate), &mut vec![]).unwrap());
    }

    assert_same(&root, 0);
}

// spec: spec-cli/same-commands/validate-gives-the-same-report
#[test]
fn both_commands_print_the_same_report_and_end_with_the_same_code_when_a_suite_is_not_recorded() {
    let root = repository(&boundary(""));

    assert_same(&root, 1);
}

// spec: spec-cli/same-commands/validate-gives-the-same-report
#[test]
fn both_commands_print_the_same_report_and_end_with_the_same_code_when_a_boundary_has_an_unknown_key() {
    let root = repository(&boundary("surprise = true\n"));

    assert_same(&root, 2);
}

const LEDGER_ENTRY: &str = "specs/ledger/billing/suites/unit.toml";

fn fingerprint(value: char) -> String {
    format!("sha256:{}", value.to_string().repeat(64))
}

fn suite_line(fingerprints: &[char]) -> String {
    let quoted: Vec<String> = fingerprints.iter().map(|value| format!("\"{}\"", fingerprint(*value))).collect();
    format!("inputs = [{}]\n", quoted.join(", "))
}

/// The settings of a checkout whose ledger keeps the last fingerprints, as the merge driver joins it.
const FORMAT_2_SETTINGS: &str = "format = 2\n\n[specs]\nenabled = true\n";

/// The common version, ours and theirs of a ledger entry, as files git would hand a merge driver
/// at the top of a checkout of format 2.
fn versions(theirs: &str) -> (test_support::Directory, [String; 3]) {
    versions_in(FORMAT_2_SETTINGS, suite_line(&['b']), theirs)
}

fn versions_in(settings: &str, ours: String, theirs: &str) -> (test_support::Directory, [String; 3]) {
    let folder = test_support::Directory::new();
    std::fs::create_dir_all(&*folder).unwrap();
    std::fs::write(folder.join("alondra.toml"), settings).unwrap();
    let mut paths = vec![];
    for (name, content) in [("common", suite_line(&['a'])), ("ours", ours), ("theirs", theirs.to_owned())] {
        let path = folder.join(name);
        std::fs::write(&path, content).unwrap();
        paths.push(path.display().to_string());
    }
    let [common, ours, theirs]: [String; 3] = paths.try_into().unwrap();
    (folder, [common, ours, theirs])
}

fn merge_ledger(run: fn(&Path, &[&str]) -> (i32, String), folder: &Path, [common, ours, theirs]: &[String; 3]) -> (i32, String) {
    run(folder, &["merge-ledger", common, ours, theirs, LEDGER_ENTRY])
}

// spec: spec-cli/merge-driver/driver-writes-the-joined-entry
#[test]
fn the_driver_writes_the_joined_entry_over_our_version() {
    let (folder, files) = versions(&suite_line(&['c']));

    let (code, out) = merge_ledger(inside, &folder, &files);

    assert_eq!(code, 0, "{out}");
    assert_eq!(std::fs::read_to_string(&files[1]).unwrap(), suite_line(&['b', 'c']));
}

// spec: spec-cli/merge-driver/driver-leaves-an-unreadable-side
#[test]
fn the_driver_refuses_a_side_it_cannot_read_and_leaves_our_version_as_it_was() {
    let (folder, files) = versions("inputs = [\n");

    let (code, out) = merge_ledger(inside, &folder, &files);

    assert_eq!(code, 1, "{out}");
    assert!(out.starts_with(&format!("invalid_ledger: {LEDGER_ENTRY}: their version: ")), "{out}");
    assert_eq!(std::fs::read_to_string(&files[1]).unwrap(), suite_line(&['b']));
}

// spec: spec-cli/merge-driver/same-from-both-commands
#[test]
fn both_commands_join_the_same_way() {
    let (folder, alone_files) = versions(&suite_line(&['c', 'a']));
    let (_inside_folder, inside_files) = versions(&suite_line(&['c', 'a']));

    let (alone_code, alone_out) = merge_ledger(alone, &folder, &alone_files);
    let (inside_code, inside_out) = merge_ledger(inside, &folder, &inside_files);

    assert_eq!((alone_code, inside_code), (0, 0), "{alone_out}{inside_out}");
    assert_eq!(std::fs::read(&alone_files[1]).unwrap(), std::fs::read(&inside_files[1]).unwrap());
    assert_eq!(std::fs::read_to_string(&alone_files[1]).unwrap(), suite_line(&['b', 'c', 'a']));
}

fn git(root: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("/usr/bin/git")
        .arg("-C")
        .arg(root)
        .args(["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "git {args:?} failed: {said}");
    said
}

fn committed(root: &Path, files: &[(&str, String)], message: &str) {
    for (path, content) in files {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "-m", message]);
}

// spec: spec-cli/merge-driver/git-merge-does-not-stop-on-the-ledger
#[test]
fn two_branches_that_each_recorded_the_same_suite_merge_without_a_conflict() {
    let driver = spec_binary_path();
    let root = test_support::Directory::new();
    std::fs::create_dir_all(&*root).unwrap();
    git(&root, &["init", "--quiet", "--initial-branch=main"]);
    git(&root, &["config", "merge.alondra-ledger.name", "Join the entries of the specs ledger"]);
    git(&root, &["config", "merge.alondra-ledger.driver", &format!("'{}' merge-ledger %O %A %B %P", driver.display())]);
    committed(&root, &[("alondra.toml", FORMAT_2_SETTINGS.to_owned()), (".gitattributes", "specs/ledger/** merge=alondra-ledger\n".to_owned()), (LEDGER_ENTRY, suite_line(&['a']))], "Start");
    git(&root, &["branch", "two"]);
    git(&root, &["switch", "--quiet", "--create", "one"]);
    committed(&root, &[(LEDGER_ENTRY, suite_line(&['b', 'a'])), ("crates/billing/src/one.rs", "fn one() {}\n".to_owned())], "One");
    git(&root, &["switch", "--quiet", "two"]);
    committed(&root, &[(LEDGER_ENTRY, suite_line(&['c', 'a'])), ("crates/billing/src/two.rs", "fn two() {}\n".to_owned())], "Two");
    git(&root, &["switch", "--quiet", "one"]);

    git(&root, &["merge", "--no-edit", "two"]);

    assert_eq!(std::fs::read_to_string(root.join(LEDGER_ENTRY)).unwrap(), suite_line(&['b', 'c', 'a']));
    assert_eq!(git(&root, &["status", "--porcelain"]), "");
}

const DRIVER_KEY: &str = "merge.alondra-ledger.driver";

fn clone_with_git() -> test_support::Directory {
    let root = test_support::Directory::new();
    std::fs::create_dir_all(&*root).unwrap();
    git(&root, &["init", "--quiet", "--initial-branch=main"]);
    root
}

fn program(folder: &Path, name: &str, script: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = folder.join(name);
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn configured(root: &Path) -> String {
    let output = std::process::Command::new("/usr/bin/git").arg("-C").arg(root).args(["config", "--get", DRIVER_KEY]).output().unwrap();
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

// spec: spec-cli/merge-driver/register-writes-the-program-it-was-given
#[test]
fn registering_writes_the_program_it_was_given_into_the_clone_configuration() {
    // The test's own executable is the one program a test may run; its `--help` ends with 0 like `spec merge-ledger --help` does.
    let root = clone_with_git();
    let alondra = std::env::current_exe().unwrap();

    let (code, out) = inside(&root, &["register-merge-driver", &alondra.display().to_string()]);

    assert_eq!(code, 0, "{out}");
    assert_eq!(configured(&root), format!("{} spec merge-ledger %O %A %B %P", alondra.display()));
}

// spec: spec-cli/merge-driver/register-refuses-a-program-that-does-not-exist
#[test]
fn registering_refuses_a_program_that_does_not_exist_and_keeps_the_registered_driver() {
    let root = clone_with_git();
    git(&root, &["config", DRIVER_KEY, "/usr/bin/true spec merge-ledger %O %A %B %P"]);

    let (code, out) = inside(&root, &["register-merge-driver", "/nonexistent/alondra"]);

    assert_eq!(code, 1, "{out}");
    assert!(out.starts_with("invalid_driver: /nonexistent/alondra: "), "{out}");
    assert_eq!(configured(&root), "/usr/bin/true spec merge-ledger %O %A %B %P");
}

// spec: spec-cli/merge-driver/register-refuses-a-program-without-merge-ledger
#[test]
fn registering_refuses_a_program_that_cannot_join_ledger_entries() {
    let root = clone_with_git();
    let other = program(&root, "other", "#!/bin/sh\nexit 2\n");

    let (code, out) = inside(&root, &["register-merge-driver", &other.display().to_string()]);

    assert_eq!(code, 1, "{out}");
    assert!(out.starts_with(&format!("invalid_driver: {}: ", other.display())), "{out}");
    assert_eq!(configured(&root), "");
}

// spec: spec-cli/merge-driver/doctor-warns-of-a-driver-that-does-not-exist
#[test]
fn a_registered_ledger_driver_whose_program_does_not_exist_is_a_warning_with_its_repair() {
    let driver = "/nonexistent/alondra spec merge-ledger %O %A %B %P";

    let c = ledger_driver_check(Some(driver), |_| false).unwrap();

    assert_eq!((c.id, c.status), ("ledger-driver", Status::Warn));
    assert!(c.detail.contains("/nonexistent/alondra"), "{}", c.detail);
    assert!(matches!(&c.fix, Some(Fix::Manual(command)) if command == "make ledger-merge-driver"), "{:?}", c.fix);
    let quoted = ledger_driver_check(Some("'/Users/ana/my tools/alondra' spec merge-ledger %O %A %B %P"), |path| path != Path::new("/Users/ana/my tools/alondra")).unwrap();
    assert!(quoted.detail.contains("/Users/ana/my tools/alondra"), "{}", quoted.detail);
}

// spec: spec-cli/merge-driver/doctor-warns-of-a-driver-that-does-not-exist
#[test]
fn the_ledger_driver_check_is_absent_without_a_driver_or_when_its_program_exists() {
    assert!(ledger_driver_check(None, |_| false).is_none());
    assert!(ledger_driver_check(Some("/opt/alondra spec merge-ledger %O %A %B %P"), |_| true).is_none());
}

// spec: spec-cli/merge-driver/doctor-warns-of-a-driver-that-does-not-exist
#[test]
fn doctor_reads_the_driver_of_the_clone_it_runs_in() {
    let missing = clone_with_git();
    git(&missing, &["config", DRIVER_KEY, "/nonexistent/alondra spec merge-ledger %O %A %B %P"]);
    let without = clone_with_git();
    let diagnosis = |folder: &Path| {
        std::env::set_current_dir(folder).unwrap();
        let sys = Real::new();
        diagnose(&Env { sys: &sys, deep: false, first_run: false, yes: false, select: Selection::Only(vec!["ledger-driver".into()]) })
    };

    let warned = diagnosis(&missing);
    let silent = diagnosis(&without);

    assert_eq!(warned.iter().map(|c| (c.id, c.status)).collect::<Vec<_>>(), vec![("ledger-driver", Status::Warn)]);
    assert!(warned[0].detail.contains("/nonexistent/alondra"), "{}", warned[0].detail);
    assert!(silent.is_empty(), "{silent:?}");
}

/// A git checkout of `repository()`, whose `alondra.toml` has `format = 1`: a branch made before
/// format 2 existed.
fn checkout_of_format_1() -> test_support::Directory {
    let root = repository(&boundary(""));
    git(&root, &["init", "--quiet", "--initial-branch=main"]);
    git(&root, &["add", "--all"]);
    git(&root, &["commit", "--quiet", "-m", "Start"]);
    root
}

/// The state `alondra-spec validate --json` reports for `subject` and `kind`.
fn reported(root: &Path, subject: &str, kind: &str) -> String {
    let (_, out) = alone(root, &["--json", "validate"]);
    let report: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|_| panic!("{out}"));
    let item = report["items"].as_array().unwrap().iter().find(|item| item["subject"] == subject && item["kind"] == kind).unwrap_or_else(|| panic!("{out}"));
    item["state"].as_str().unwrap().to_owned()
}

/// Every file of the checkout's ledger, read by the reader of format 1 a branch made before format
/// 2 has.
fn read_by_format_1(root: &Path) -> Vec<(String, alondra_spec_format_1_reader::Read)> {
    paths(root)
        .into_iter()
        .filter(|path| path.starts_with("specs/ledger/"))
        .map(|path| {
            let bytes = std::fs::read(root.join(&path)).unwrap();
            let read = alondra_spec_format_1_reader::read_entry("specs", &path, &bytes).unwrap_or_else(|| panic!("{path} names nothing")).unwrap_or_else(|problem| panic!("{path}: {problem:?}"));
            (path, read)
        })
        .collect()
}

// spec: spec-cli/same-commands/neither-program-records-a-judgment
#[test]
fn the_standalone_program_records_no_judgment() {
    let clone = clone_with_a_judgment();

    let (code, out) = spec_binary(&clone, &["record", REVIEWED, "--kind", "judged", "--verdict", "met"], &inherited_path());

    assert_eq!(code, 2, "{out}");
    assert!(out.contains("unrecognized subcommand 'record'"), "{out}");
    assert!(!clone.join("specs/ledger").exists());
}

// spec: spec-cli/declared-format/run-on-a-checkout-of-format-1
#[test]
fn a_suite_run_on_a_branch_made_before_format_2_writes_format_1() {
    let root = checkout_of_format_1();

    let (code, out) = alone(&root, &["run", "billing", "--suite", "unit"]);

    assert_eq!(code, 0, "{out}");
    let entry = std::fs::read_to_string(root.join(LEDGER_ENTRY)).unwrap();
    let read = read_by_format_1(&root);
    assert_eq!(read.len(), 1, "{read:#?}");
    let inputs = read[0].1.suite.as_ref().unwrap().inputs.clone();
    assert_eq!(entry, format!("inputs = \"{inputs}\"\n"));
    assert_eq!(reported(&root, "billing/unit", "suite"), "valid");
}

// spec: spec-cli/declared-format/record-on-a-checkout-of-format-1
#[test]
fn a_judgment_recorded_on_a_branch_made_before_format_2_writes_one_table() {
    let root = checkout_of_format_1();

    let (written, out) = recorded(&root, &judgment("billing.refunds/full", RecordKind::Adequate));

    assert!(written, "{out}");
    let entry = std::fs::read_to_string(root.join("specs/ledger/billing/scenarios/billing.refunds/full.toml")).unwrap();
    assert_eq!(entry.matches("[adequate]").count(), 1, "{entry}");
    assert!(!entry.contains("[["), "{entry}");
    let read = read_by_format_1(&root);
    let adequate = read[0].1.adequate.clone().unwrap();
    assert_eq!(adequate.verdict.map(|verdict| verdict.as_str()), Some("met"));
    assert_eq!(entry, format!("[adequate]\ninputs = \"{}\"\nverdict = \"met\"\n", adequate.inputs));
    assert_eq!(reported(&root, "billing.refunds/full", "adequate"), "valid");
}

#[test]
fn a_recorded_judgment_keeps_the_entry_that_holds_both_kinds_readable() {
    let held = |kind: &str| ['a', 'b', 'c'].map(|digit| format!("[[{kind}]]\ninputs = \"{}\"\nverdict = \"met\"\n", fingerprint(digit))).join("\n");
    let path = "specs/ledger/billing/scenarios/billing.refunds/full.toml";
    for (settings, adequate) in [(SETTINGS.to_owned(), 0), (SETTINGS.replace("format = 1", "format = 2"), 4)] {
        let root = checkout_of_format_1();
        std::fs::write(root.join("alondra.toml"), settings).unwrap();
        std::fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
        std::fs::write(root.join(path), format!("{}\n{}", held("adequate"), held("judged"))).unwrap();

        let (written, out) = recorded(&root, &judgment("billing.refunds/full", RecordKind::Adequate));

        assert!(written, "{out}");
        let entry = std::fs::read_to_string(root.join(path)).unwrap();
        assert!(entry.ends_with(&held("judged")), "{entry}");
        assert_eq!(entry.matches("[[adequate]]").count(), adequate, "{entry}");
        assert_eq!(entry.matches("\n[adequate]").count() + usize::from(entry.starts_with("[adequate]")), usize::from(adequate == 0), "{entry}");
        assert_eq!(reported(&root, "billing.refunds/full", "adequate"), "valid");
    }
}

// spec: spec-cli/declared-format/merge-driver-on-a-checkout-of-format-1
#[test]
fn the_merge_driver_in_a_checkout_of_format_1_keeps_both_fingerprints() {
    let one = |value: char| format!("inputs = \"{}\"\n", fingerprint(value));
    let (folder, files) = versions_in(SETTINGS, one('b'), &one('c'));

    let (code, out) = merge_ledger(inside, &folder, &files);

    assert_eq!(code, 0, "{out}");
    assert_eq!(std::fs::read_to_string(&files[1]).unwrap(), suite_line(&['b', 'c']));
    let (folder, same) = versions_in(SETTINGS, one('b'), &one('b'));
    let (code, out) = merge_ledger(inside, &folder, &same);
    assert_eq!(code, 0, "{out}");
    assert_eq!(std::fs::read_to_string(&same[1]).unwrap(), one('b'));
}

// spec: spec-cli/declared-format/a-checkout-of-format-2-gets-its-entries-as-lists
#[test]
fn a_checkout_of_format_2_gets_its_entries_as_lists() {
    let root = checkout_of_format_1();
    committed(&root, &[("alondra.toml", FORMAT_2_SETTINGS.to_owned())], "Format 2");
    let between = |entry: &str, start: &str, end: &str| {
        let inputs = entry.strip_prefix(start).and_then(|rest| rest.strip_suffix(end)).unwrap_or_else(|| panic!("{entry}")).to_owned();
        assert!(inputs.len() == fingerprint('a').len() && inputs.starts_with("sha256:"), "{entry}");
    };

    let (code, out) = alone(&root, &["run", "billing", "--suite", "unit"]);
    assert_eq!(code, 0, "{out}");
    between(&std::fs::read_to_string(root.join(LEDGER_ENTRY)).unwrap(), "inputs = [\"", "\"]\n");
    assert_eq!(reported(&root, "billing/unit", "suite"), "valid");

    let (written, out) = recorded(&root, &judgment("billing.refunds/full", RecordKind::Adequate));
    assert!(written, "{out}");
    let entry = std::fs::read_to_string(root.join("specs/ledger/billing/scenarios/billing.refunds/full.toml")).unwrap();
    between(&entry, "[[adequate]]\ninputs = \"", "\"\nverdict = \"met\"\n");
    assert_eq!(reported(&root, "billing.refunds/full", "adequate"), "valid");

    let one = format!("inputs = \"{}\"\n", fingerprint('b'));
    let (folder, files) = versions_in(FORMAT_2_SETTINGS, one.clone(), &one);
    let (code, out) = merge_ledger(inside, &folder, &files);
    assert_eq!(code, 0, "{out}");
    assert_eq!(std::fs::read_to_string(&files[1]).unwrap(), suite_line(&['b']));
}

/// A shell script that writes its targets on one line of `calls` and fails on a target that
/// starts with `fail`.
const SUITE_SCRIPT: &str = "for t; do printf '%s ' \"$t\" >> calls; done; echo >> calls; for t; do case \"$t\" in fail*) echo \"target $t failed in $*\"; exit 1;; esac; done";

fn prefix() -> Vec<String> {
    ["/bin/sh", "-c", SUITE_SCRIPT, "sh"].map(str::to_owned).to_vec()
}

/// A component `billing` whose suites run the script with these targets, by suite id.
fn suites_boundary(suites: &[(&str, &[&str])]) -> String {
    let mut text = "id = \"billing\"\nowns = [\"crates/billing/**\"]\n".to_owned();
    for (id, targets) in suites {
        let run: Vec<String> = prefix().into_iter().chain(targets.iter().map(|target| (*target).to_owned())).map(|word| format!("{word:?}")).collect();
        text.push_str(&format!("\n[[suite]]\nid = \"{id}\"\nrun = [{}]\ntests = [\"crates/billing/tests/*.rs\"]\n", run.join(", ")));
    }
    text
}

fn calls(root: &Path) -> Vec<String> {
    std::fs::read_to_string(root.join("calls")).unwrap_or_default().lines().map(|line| line.trim_end().to_owned()).collect()
}

fn ledger_of(root: &Path, suite: &str) -> std::path::PathBuf {
    root.join(format!("specs/ledger/billing/suites/{suite}.toml"))
}

const ACCOUNTS: [(&str, &str); 3] = [
    ("specs/accounts/boundary.toml", ""),
    ("specs/accounts/core.feature", "@spec:accounts.core\nFeature: Accounts\n\n  @id:opens @boundary:dependencies\n  Scenario: An account opens\n    Given a customer\n    Then an account opens\n"),
    ("crates/accounts/tests/opens.rs", "// spec: accounts.core/opens\n#[test]\nfn opens() {}\n"),
];

/// A checkout whose `billing` has `unit` and `contract`, and whose `accounts` has `unit`, each
/// suite with these targets and time limit.
fn two_components(billing_unit: (&[&str], u32), billing_contract: &[&str], accounts_unit: (&[&str], u32)) -> test_support::Directory {
    let with_limit = |boundary: String, suite: &str, minutes: u32| boundary.replace(&format!("id = \"{suite}\"\n"), &format!("id = \"{suite}\"\ntimeout_minutes = {minutes}\n"));
    let billing = with_limit(suites_boundary(&[("unit", billing_unit.0), ("contract", billing_contract)]), "unit", billing_unit.1);
    let root = repository(&billing);
    let accounts = with_limit(suites_boundary(&[("unit", accounts_unit.0)]), "unit", accounts_unit.1)
        .replace("id = \"billing\"\nowns = [\"crates/billing/**\"]", "id = \"accounts\"\nowns = [\"crates/accounts/**\"]")
        .replace("crates/billing/tests/*.rs", "crates/accounts/tests/*.rs");
    for (path, content) in ACCOUNTS {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, if content.is_empty() { accounts.as_str() } else { content }).unwrap();
    }
    root
}

fn ledger_entry(root: &Path, component: &str, suite: &str) -> String {
    std::fs::read_to_string(root.join(format!("specs/ledger/{component}/suites/{suite}.toml"))).unwrap_or_else(|_| panic!("no entry for {component}/{suite}"))
}

// spec: spec-cli/run-pending/same-command-runs-once
#[test]
fn suites_with_exactly_the_same_command_share_one_run() {
    let root = two_components((&["shared"], 30), &["shared", "contract"], (&["shared"], 30));

    let (code, out) = inside(&root, &["run"]);

    assert_eq!(code, 0, "{out}");
    let mut ran = calls(&root);
    ran.sort();
    assert_eq!(ran, ["shared", "shared contract"]);
    for subject in ["accounts/unit", "billing/unit", "billing/contract"] {
        assert!(out.lines().any(|line| line == format!("{subject}: met")), "{out}");
        assert_eq!(reported(&root, subject, "suite"), "valid", "{subject}");
    }
    assert_ne!(ledger_entry(&root, "accounts", "unit"), ledger_entry(&root, "billing", "unit"), "each suite keeps its own fingerprint");
}

// spec: spec-cli/run-pending/shared-command-failure-printed-once
#[test]
fn a_shared_command_that_fails_is_reported_for_each_suite_and_printed_once() {
    let root = two_components((&["fail-shared"], 30), &["contract"], (&["fail-shared"], 30));

    let (code, out) = inside(&root, &["run"]);

    assert_eq!(code, 1, "{out}");
    assert_eq!(calls(&root).iter().filter(|call| *call == "fail-shared").count(), 1, "{out}");
    assert!(out.contains("accounts/unit: unmet\nbilling/unit: unmet\ntarget fail-shared failed in fail-shared\n"), "{out}");
    assert_eq!(out.matches("target fail-shared failed").count(), 1, "{out}");
    assert!(!root.join("specs/ledger/accounts/suites/unit.toml").exists());
    assert!(!ledger_of(&root, "unit").exists());
}

// spec: spec-cli/run-pending/runs-only-what-is-not-validated
#[test]
fn only_the_suites_not_validated_run() {
    let root = repository(&suites_boundary(&[("unit", &["unit"]), ("contract", &["contract"])]));
    inside(&root, &["run", "billing", "--suite", "unit"]);
    std::fs::remove_file(root.join("calls")).unwrap();

    let (code, out) = inside(&root, &["run"]);

    assert_eq!(code, 0, "{out}");
    assert_eq!(calls(&root), ["contract"]);
    assert_eq!(out, "billing/contract: met\n");
    assert!(ledger_of(&root, "contract").is_file());
    assert_eq!(reported(&root, "billing/contract", "suite"), "valid");
}

// spec: spec-cli/run-pending/stale-suite-runs
#[test]
fn a_suite_whose_entry_is_stale_runs_again() {
    let root = repository(&suites_boundary(&[("unit", &["unit"])]));
    inside(&root, &["run"]);
    let before = std::fs::read_to_string(ledger_of(&root, "unit")).unwrap();
    std::fs::remove_file(root.join("calls")).unwrap();
    std::fs::write(root.join("crates/billing/src/lib.rs"), "pub fn refund() { todo!() }\n").unwrap();
    assert_eq!(reported(&root, "billing/unit", "suite"), "stale");

    let (code, out) = inside(&root, &["run"]);

    assert_eq!(code, 0, "{out}");
    assert_eq!(calls(&root), ["unit"]);
    assert_eq!(out, "billing/unit: met\n");
    assert_ne!(std::fs::read_to_string(ledger_of(&root, "unit")).unwrap(), before);
    assert_eq!(reported(&root, "billing/unit", "suite"), "valid");
}

// spec: spec-cli/lint/reading-the-specs-runs-none-of-their-suites
#[test]
fn lint_runs_none_of_the_suites_it_reads() {
    let root = repository(&suites_boundary(&[("unit", &["unit"])]));

    let (code, out) = inside(&root, &["lint", "--max-owned-files", "1"]);

    assert_eq!(code, 0, "{out}");
    assert!(out.contains("catch_all_suite: billing/unit: "), "{out}");
    assert_eq!(calls(&root), Vec::<String>::new());
    assert!(!ledger_of(&root, "unit").exists());
    assert_eq!(inside(&root, &["run"]).0, 0);
    assert_eq!(calls(&root), ["unit"], "the suite leaves a line when it runs");
}

/// The bytes of every file of the checkout, and what git lists as changed or new.
fn state_of(root: &Path) -> (Vec<(String, Vec<u8>)>, String) {
    let listed = git(root, &["ls-files", "--cached", "--others"]);
    (listed.lines().map(|path| (path.to_owned(), std::fs::read(root.join(path)).unwrap())).collect(), git(root, &["status", "--porcelain", "--untracked-files=all", "--ignored"]))
}

// spec: spec-cli/replay/writes-no-file
#[test]
fn measuring_what_a_change_re_opens_writes_no_file() {
    let root = repository(&boundary(""));
    assert_eq!(inside(&root, &["run", "billing"]).0, 0);
    git(&root, &["init", "--quiet", "--initial-branch=main"]);
    committed(&root, &[], "c0");
    committed(&root, &[("crates/billing/src/lib.rs", "pub fn refund() { todo!() }\n".to_owned())], "c1");
    committed(&root, &[("crates/billing/src/tax.rs", "pub fn tax() {}\n".to_owned())], "c2");
    assert_eq!(reported(&root, "billing/unit", "suite"), "stale");
    let before = state_of(&root);

    for (words, code, printed) in [
        (vec!["replay", "HEAD~2..HEAD"], 0, "Re-opened: "),
        (vec!["replay", "--merge", "HEAD~1", "HEAD"], 0, "Covered by neither side's validations:"),
        (vec!["validate", "--why"], 1, "why"),
    ] {
        let (ended, out) = inside(&root, &words);

        assert_eq!(ended, code, "{words:?}: {out}");
        assert!(out.contains(printed), "{words:?}: {out}");
        assert_eq!(state_of(&root), before, "{words:?}");
    }
}

// spec: spec-cli/replay/a-merge-in-the-range-counts-once-against-its-first-parent
#[test]
fn a_replay_counts_a_merge_once_against_its_first_parent() {
    let root = repository(&boundary(""));
    let (code_file, test_file) = ("crates/billing/src/lib.rs", "crates/billing/tests/full.rs");
    let head = || git(&root, &["rev-parse", "HEAD"]).trim().to_owned();
    git(&root, &["init", "--quiet", "--initial-branch=main"]);
    committed(&root, &[], "c0");
    let c0 = head();
    git(&root, &["switch", "--quiet", "--create", "side"]);
    committed(&root, &[(code_file, "pub fn refund() { todo!() }\n".to_owned())], "s1");
    committed(&root, &[(code_file, "pub fn refund() { unimplemented!() }\n".to_owned())], "s2");
    git(&root, &["switch", "--quiet", "main"]);
    let test = std::fs::read_to_string(root.join(test_file)).unwrap();
    committed(&root, &[(test_file, test.replace("fn refunds_in_full() {}", "fn refunds_in_full() { assert_eq!(30, 30); }"))], "c1");
    let c1 = head();
    git(&root, &["merge", "--quiet", "--no-ff", "-m", "m1", "side"]);

    let (code, out) = inside(&root, &["replay", &format!("{c0}..HEAD"), "--json"]);

    assert_eq!(code, 0, "{out}");
    let replay: serde_json::Value = serde_json::from_str(&out).unwrap();
    let commits = replay["commits"].as_array().unwrap();
    let listed: Vec<_> = commits.iter().map(|commit| (commit["title"].as_str().unwrap(), commit["parent"].as_str().unwrap())).collect();
    assert_eq!(listed, [("c1", c0.as_str()), ("m1", c1.as_str())], "{out}");
    let suite = commits[1]["reopened"].as_array().unwrap().iter().find(|item| item["subject"] == "billing/unit").unwrap();
    let changed: Vec<_> = suite["changes"].as_array().unwrap().iter().map(|change| change["name"].as_str().unwrap()).collect();
    assert_eq!(changed, [code_file], "{out}");
}

// spec: spec-cli/migrate/writes-no-commit
#[test]
fn the_migration_leaves_its_changes_without_a_commit() {
    for (validated, words) in [(true, vec!["migrate"]), (false, vec!["migrate", "--branch"])] {
        let root = repository(&boundary(""));
        if validated {
            assert_eq!(inside(&root, &["run", "billing"]).0, 0);
            for scenario in ["billing.refunds/full", "billing.refunds/alone"] {
                assert!(record_in(&root, paths(&root), &judgment(scenario, RecordKind::Adequate), &mut vec![]).unwrap());
            }
        }
        assert_eq!(inside(&root, &["validate"]).0, if validated { 0 } else { 1 });
        git(&root, &["init", "--quiet", "--initial-branch=main"]);
        committed(&root, &[], "c1");
        let c1 = git(&root, &["rev-parse", "HEAD"]);

        let (code, out) = inside(&root, &words);

        assert_eq!(code, 0, "{words:?}: {out}");
        assert_eq!(git(&root, &["symbolic-ref", "--short", "HEAD"]).trim(), "main", "{words:?}");
        assert_eq!(git(&root, &["rev-parse", "main"]), c1, "{words:?}");
        assert!(git(&root, &["status", "--porcelain"]).lines().any(|line| line == " M alondra.toml"), "{words:?}");
    }
}

// spec: spec-cli/run-pending/each-suite-runs-its-own-command
#[test]
fn every_suite_not_validated_runs_its_own_command_one_after_another() {
    let root = repository(&suites_boundary(&[("one", &["a"]), ("two", &["fail-b"])]));

    let (code, out) = inside(&root, &["run"]);

    assert_eq!(code, 1, "{out}");
    assert_eq!(calls(&root), ["a", "fail-b"]);
    assert_eq!(out, "billing/one: met\nbilling/two: unmet\ntarget fail-b failed in fail-b\n");
    assert!(ledger_of(&root, "one").is_file());
    assert!(!ledger_of(&root, "two").exists());
}

/// A git checkout of a component with one suite not validated, on the branch `work`.
fn checkout_with_a_pending_suite() -> test_support::Directory {
    let root = repository(&suites_boundary(&[("unit", &["a"])]));
    git(&root, &["init", "--quiet", "--initial-branch=work"]);
    git(&root, &["config", "user.name", "Ana"]);
    git(&root, &["config", "user.email", "ana@example.com"]);
    std::fs::write(root.join(".gitignore"), "calls\n").unwrap();
    git(&root, &["add", "--all"]);
    git(&root, &["commit", "--quiet", "-m", "Start"]);
    root
}

// spec: spec-cli/run-pending/commit-holds-only-the-ledger
#[test]
fn committing_holds_only_the_ledger_entries_it_wrote() {
    let root = checkout_with_a_pending_suite();
    std::fs::write(root.join("crates/billing/src/lib.rs"), "pub fn refund() { todo!() }\n").unwrap();
    git(&root, &["add", "crates/billing/src/lib.rs"]);

    let (code, out) = inside(&root, &["run", "--commit"]);

    assert_eq!(code, 0, "{out}");
    assert_eq!(git(&root, &["show", "--name-only", "--format=%s", "HEAD"]).trim(), "Record a suite in the specs ledger\n\nspecs/ledger/billing/suites/unit.toml");
    assert_eq!(git(&root, &["status", "--porcelain"]).trim_end(), "M  crates/billing/src/lib.rs");
}

/// A bare repository next to the checkout, as its remote `origin`, holding its branch `work`.
fn with_origin(root: &Path, upstream: &str) -> std::path::PathBuf {
    let origin = root.join("origin.git");
    git(root, &["init", "--quiet", "--bare", "origin.git"]);
    git(root, &["remote", "add", "origin", &origin.display().to_string()]);
    git(root, &["push", "--quiet", "origin", &format!("HEAD:{upstream}")]);
    git(root, &["branch", "--quiet", &format!("--set-upstream-to=origin/{upstream}")]);
    origin
}

// spec: spec-cli/run-pending/commit-pushes-to-the-same-branch
#[test]
fn the_commit_is_pushed_to_an_upstream_of_the_same_name() {
    let root = checkout_with_a_pending_suite();
    let origin = with_origin(&root, "work");
    let before = git(&origin, &["rev-parse", "work"]);

    let (code, out) = inside(&root, &["run", "--commit"]);

    assert_eq!(code, 0, "{out}");
    let pushed = git(&origin, &["rev-parse", "work"]);
    assert_ne!(pushed, before, "{out}");
    assert_eq!(pushed, git(&root, &["rev-parse", "HEAD"]));
    assert_eq!(git(&origin, &["log", "-1", "--format=%s", "work"]).trim(), "Record a suite in the specs ledger");
}

// spec: spec-cli/run-pending/commit-pushes-to-the-same-branch
#[test]
fn the_commit_is_not_pushed_to_an_upstream_of_another_name() {
    let root = checkout_with_a_pending_suite();
    let origin = with_origin(&root, "main");
    let before = git(&origin, &["rev-parse", "main"]);

    let (code, out) = inside(&root, &["run", "--commit"]);

    assert_eq!(code, 0, "{out}");
    assert_ne!(git(&root, &["rev-parse", "HEAD"]), before);
    assert_eq!(git(&origin, &["rev-parse", "main"]), before);
    assert_eq!(git(&origin, &["branch", "--format=%(refname:short)"]).trim(), "main");
}

const REVIEW: &str = "@spec:review.code
Feature: The code is reviewed

  @id:read @judged @boundary:dependencies
  Scenario: The code reads well
    Given the review crate
    When a person reads it
    Then it reads well
";

const REVIEWED: &str = "review.code/read";
const BIG: &str = "crates/review/big.bin";

/// A git clone whose only validation is a judgment whose fingerprint covers `BIG`.
fn clone_with_a_judgment() -> test_support::Directory {
    let root = test_support::Directory::new();
    std::fs::create_dir_all(&*root).unwrap();
    git(&root, &["init", "--quiet", "--initial-branch=main"]);
    committed(
        &root,
        &[
            ("alondra.toml", SETTINGS.to_owned()),
            ("specs/review/boundary.toml", "id = \"review\"\nowns = [\"crates/review/**\"]\n".to_owned()),
            ("specs/review/code.feature", REVIEW.to_owned()),
            (BIG, "big bytes\n".to_owned()),
        ],
        "Start",
    );
    root
}

/// The absolute path of `alondra-spec` in the runfiles: another test changes the working directory.
fn spec_binary_path() -> std::path::PathBuf {
    let runfiles = std::path::PathBuf::from(std::env::var("TEST_SRCDIR").unwrap()).join(std::env::var("TEST_WORKSPACE").unwrap());
    runfiles.join(env!("ALONDRA_SPEC_BINARY"))
}

/// `alondra-spec <args>` run as its own process in `folder`, with `path` as its PATH.
fn spec_binary(folder: &Path, args: &[&str], path: &str) -> (i32, String) {
    let output = std::process::Command::new(spec_binary_path()).args(args).current_dir(folder).env("PATH", path).output().unwrap();
    (output.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)))
}

fn inherited_path() -> String {
    std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_owned())
}

fn judged_state(folder: &Path) -> String {
    let (_, out) = spec_binary(folder, &["--json", "validate"], &inherited_path());
    let report: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|_| panic!("{out}"));
    let item = report["items"].as_array().unwrap().iter().find(|item| item["subject"] == REVIEWED && item["kind"] == "judged").unwrap_or_else(|| panic!("{out}"));
    item["state"].as_str().unwrap().to_owned()
}

fn record_judgment(folder: &Path) -> (bool, String) {
    recorded(folder, &judgment(REVIEWED, RecordKind::Judged))
}

fn remembered(clone: &Path) -> std::path::PathBuf {
    clone.join(".git/alondra/sha256-by-object")
}

fn remember(clone: &Path, object: &str, bytes: &[u8]) {
    let file = remembered(clone);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, format!("{object} {}\n", alondra_spec_engine::content_digest(bytes))).unwrap();
}

fn object_of(folder: &Path, path: &str) -> String {
    git(folder, &["rev-parse", &format!("HEAD:{path}")]).trim().to_owned()
}

// spec: spec-cli/digest-cache/unchanged-file-takes-the-remembered-digest
#[test]
fn a_file_git_holds_unchanged_takes_the_remembered_digest_without_being_read() {
    let clone = clone_with_a_judgment();
    let worktrees = test_support::Directory::new();
    std::fs::create_dir_all(&*worktrees).unwrap();
    let linked = worktrees.join("linked");
    git(&clone, &["worktree", "add", "--quiet", &linked.display().to_string()]);
    remember(&clone, &object_of(&linked, BIG), b"other bytes\n");

    let (written, out) = record_judgment(&linked);

    assert!(written, "{out}");
    assert_eq!(judged_state(&linked), "valid");
    std::fs::remove_file(remembered(&clone)).unwrap();
    assert_eq!(judged_state(&linked), "stale");
}

// spec: spec-cli/digest-cache/changed-file-is-read
#[test]
fn a_file_changed_since_git_stored_it_is_read_from_the_disk() {
    let clone = clone_with_a_judgment();
    remember(&clone, &object_of(&clone, BIG), b"other bytes\n");
    std::fs::write(clone.join(BIG), "changed bytes\n").unwrap();

    let (written, out) = record_judgment(&clone);

    assert!(written, "{out}");
    std::fs::remove_file(remembered(&clone)).unwrap();
    let (code, out) = spec_binary(&clone, &["validate"], &inherited_path());
    assert_eq!(code, 0, "{out}");
}

// spec: spec-cli/digest-cache/hashed-objects-are-remembered
#[test]
fn a_command_remembers_the_digest_of_each_unchanged_file_it_hashed() {
    let clone = clone_with_a_judgment();

    spec_binary(&clone, &["validate"], &inherited_path());

    let line = format!("{} {}", object_of(&clone, BIG), alondra_spec_engine::content_digest(b"big bytes\n"));
    let text = std::fs::read_to_string(remembered(&clone)).unwrap();
    assert!(text.lines().any(|remembered| remembered == line), "{text}");
}

// spec: spec-cli/digest-cache/record-runs-no-bazel
#[test]
fn recording_a_verdict_needs_no_bazel_on_path() {
    let clone = clone_with_a_judgment();

    let ended = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "records_the_judgment_of_the_clone_it_is_given", "--nocapture"])
        .env("PATH", "/usr/bin:/bin").env(RECORD_IN, &*clone).output().unwrap();

    assert!(ended.status.success(), "{ended:?}");
    assert!(clone.join("specs/ledger/review/scenarios/review.code/read.toml").is_file(), "{ended:?}");
    assert_eq!(judged_state(&clone), "valid");
}

const RECORD_IN: &str = "ALONDRA_SPEC_COMMANDS_TEST_RECORD_IN";

/// The process `recording_a_verdict_needs_no_bazel_on_path` starts, whose PATH it chooses.
#[test]
fn records_the_judgment_of_the_clone_it_is_given() {
    let Some(clone) = std::env::var_os(RECORD_IN) else { return };
    let (written, out) = record_judgment(Path::new(&clone));
    assert!(written, "{out}");
}

const PROBATA_SETTINGS: &str = "format = 1\n\n[specs]\nenabled = true\nengine = 'probata'\n";

const PROBATA_METHODS: &str = r#"[runner.unit]
path = "probata-runner"
inputs = ["src/billing/refund.txt"]
"#;

const BILLING_FEATURE: &str = "Feature: Billing

  @unit
  Scenario: Refund what is left
    When a buyer asks for a refund after a partial refund
    Then only the amount not refunded yet is paid
";

const RUNNER_NAME: &str = "probata-runner";
/// Set in the first process of this test binary, so a copy it starts knows it is one.
const STARTED_BY_THIS_TEST: &str = "ALONDRA_SPEC_COMMANDS_TEST_STARTED";

/// Before the test harness: a copy of this binary that the test started with no argument answers
/// one request of `probata.methods/1` when Probata runs it as the runner of a fixture (Probata
/// resolves the `probata-runner` link, so the folder tells it, not the name), and otherwise ends at
/// once instead of running every test again.
/// Billing's check passes when `src/billing/refund.txt` holds `ok`, shipping's when `src/shipping/label.txt` does.
#[used]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
static PROBATA_RUNNER: extern "C" fn() = probata_runner;

extern "C" fn probata_runner() {
    if std::env::var_os(STARTED_BY_THIS_TEST).is_none() {
        // SAFETY: this runs before `main`, while the process has its only thread.
        unsafe { std::env::set_var(STARTED_BY_THIS_TEST, "1") };
        return;
    }
    if std::env::args_os().count() > 1 {
        return;
    }
    // Without arguments the harness would run every test again, and each would start this binary.
    if !std::env::current_dir().is_ok_and(|folder| folder.join(RUNNER_NAME).is_symlink()) {
        eprintln!("this test binary was started again with no arguments outside a Probata fixture: it runs nothing");
        std::process::exit(2);
    }
    let mut body = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut body).unwrap();
    let request: serde_json::Value = serde_json::from_str(&body).unwrap();
    let ids: Vec<&str> = request["checks"].as_array().into_iter().flatten().filter_map(|check| check["id"].as_str()).collect();
    let reply = match request["request"].as_str() {
        Some("resolve") => serde_json::json!({
            "protocol": "probata.methods/1",
            "tasks": [{ "id": "refund", "satisfies": ids, "inputs": ["src/billing/refund.txt"], "payload": {} }],
        }),
        _ => {
            let held = |file: &str| std::fs::read_to_string(file).unwrap_or_default().trim().to_owned();
            let results: Vec<_> = ids
                .iter()
                .map(|id| {
                    let (name, held) = match id.starts_with("shipping/") {
                        true => ("label.txt", held("src/shipping/label.txt")),
                        false => ("refund.txt", held("src/billing/refund.txt")),
                    };
                    serde_json::json!({ "id": id, "passed": held == "ok", "detail": format!("{name} holds {held}") })
                })
                .collect();
            serde_json::json!({ "protocol": "probata.methods/1", "results": results })
        }
    };
    print!("{reply}");
    std::process::exit(0);
}

/// The git checkout of every Probata scenario: billing's rule, its test and the runner, committed.
fn probata_repository(refund: &str) -> test_support::Directory {
    probata_repository_with(refund, PROBATA_METHODS, BILLING_FEATURE, &["refund-what-is-left"])
}

/// A Probata checkout with these `methods` and this billing `feature`, and a unit test marked for each of `tested`.
fn probata_repository_with(refund: &str, methods: &str, feature: &str, tested: &[&str]) -> test_support::Directory {
    let root = test_support::Directory::new();
    std::fs::create_dir_all(&*root).unwrap();
    git(&root, &["init", "--quiet", "--initial-branch=main"]);
    std::os::unix::fs::symlink(std::env::current_exe().unwrap(), root.join(RUNNER_NAME)).unwrap();
    let marks: String = tested.iter().enumerate().map(|(at, rule)| format!("// spe{}: billing/{rule}\n#[test]\nfn refunds_{at}() {{}}\n", "c")).collect();
    committed(
        &root,
        &[
            ("alondra.toml", PROBATA_SETTINGS.to_owned()),
            ("specs/probata.toml", methods.to_owned()),
            ("specs/billing/billing.feature", feature.to_owned()),
            ("src/billing/refund.txt", format!("{refund}\n")),
            ("src/billing/refund.rs", "// implements: billing/refund-what-is-left\npub fn refund() {}\n".to_owned()),
            ("tests/refund_test.rs", marks),
            ("notes.txt", "notes\n".to_owned()),
        ],
        "billing",
    );
    root
}

fn probata_report(root: &Path) -> (i32, serde_json::Value) {
    let (code, out) = inside(root, &["validate", "--json"]);
    (code, serde_json::from_str(&out).unwrap_or_else(|error| panic!("{error}: {out}")))
}

fn probata_items(report: &serde_json::Value) -> Vec<(String, String, String)> {
    let field = |item: &serde_json::Value, key: &str| item[key].as_str().unwrap_or_default().to_owned();
    report["items"].as_array().unwrap().iter().map(|item| (field(item, "kind"), field(item, "subject"), field(item, "state"))).collect()
}

const PROBATA_LEDGER: &str = "refs/probata/ledger";

/// The files of the Probata ledger of `root`: none when nothing was recorded.
fn probata_ledger(root: &Path) -> Vec<String> {
    if git(root, &["for-each-ref", PROBATA_LEDGER]).trim().is_empty() {
        return vec![];
    }
    git(root, &["ls-tree", "-r", "--name-only", PROBATA_LEDGER]).lines().map(str::to_owned).collect()
}

/// The components with a line in the Probata ledger of `root`: every test of each passed.
fn passed_components(root: &Path) -> Vec<String> {
    let lines = |file: &String| git(root, &["show", &format!("{PROBATA_LEDGER}:{file}")]);
    probata_ledger(root).iter().filter(|file| file.starts_with("_components-2/")).flat_map(|file| lines(file).lines().map(|line| line.split(' ').next().unwrap().to_owned()).collect::<Vec<_>>()).collect()
}

/// The version of Probata `Cargo.lock` pins.
fn locked_probata_version() -> String {
    let lock = include_str!("../../../Cargo.lock");
    let at = lock.find("name = \"probata\"\nversion = \"").unwrap() + "name = \"probata\"\nversion = \"".len();
    lock[at..].split('"').next().unwrap().to_owned()
}

fn verdict(root: &Path, entry: &str) -> String {
    let entry: serde_json::Value = serde_json::from_str(&git(root, &["show", &format!("{PROBATA_LEDGER}:{entry}")])).unwrap();
    entry["entries"][0]["verdict"].as_str().unwrap().to_owned()
}

// spec: spec-cli/probata-projects/validate-lists-what-is-left
#[test]
fn validate_lists_what_is_left_of_a_probata_project() {
    let root = probata_repository("ok");

    let (code, report) = probata_report(&root);

    assert_eq!(code, 1, "{report}");
    assert_eq!(report["engine"]["name"], "probata");
    assert_eq!(report["engine"]["version"], locked_probata_version().as_str());
    assert_eq!(report["status"], "pending");
    let items = probata_items(&report);
    assert!(items.iter().any(|(kind, subject, state)| (kind.as_str(), subject.as_str(), state.as_str()) == ("test", "billing/refund-what-is-left", "missing")), "{report}");
}

// spec: spec-cli/probata-projects/run-records-a-pass
#[test]
fn run_records_the_pass_of_a_probata_check() {
    let root = probata_repository("ok");

    let (code, out) = inside(&root, &["run", "billing"]);

    assert_eq!(code, 0, "{out}");
    assert_eq!(passed_components(&root), ["billing"]);
    let (code, report) = probata_report(&root);
    assert_eq!((code, report["status"].as_str()), (0, Some("clean")), "{report}");
    assert!(probata_items(&report).is_empty(), "{report}");
    assert_eq!(git(&root, &["status", "--porcelain"]).trim(), "", "nothing of the ledger shows in the checkout");
}

const SHIPPING_FEATURE: &str = "Feature: Shipping

  @unit
  Scenario: Label carries address
    When a parcel leaves the warehouse
    Then its label carries the buyer's address
";

/// The Probata checkout of billing with a second component, shipping, whose check passes when `label` is `ok`.
fn probata_repository_with_shipping(label: &str) -> test_support::Directory {
    let root = probata_repository("ok");
    committed(
        &root,
        &[
            ("specs/shipping/shipping.feature", SHIPPING_FEATURE.to_owned()),
            ("src/shipping/label.txt", format!("{label}\n")),
            ("src/shipping/label.rs", "// implements: shipping/label-carries-address\npub fn label() {}\n".to_owned()),
            ("tests/label_test.rs", format!("// spe{}: shipping/label-carries-address\n#[test]\nfn labels() {{}}\n", "c")),
        ],
        "shipping",
    );
    root
}

// spec: spec-cli/probata-projects/run-one-component-runs-only-it
#[test]
fn running_one_probata_component_runs_only_that_component() {
    let root = probata_repository_with_shipping("ok");

    let (code, out) = inside(&root, &["run", "billing"]);

    assert_eq!(code, 0, "{out}");
    assert_eq!((passed_components(&root), probata_ledger(&root).len()), (vec!["billing".to_owned()], 1), "{out}");
    let (_, report) = probata_report(&root);
    let items = probata_items(&report);
    assert!(items.iter().any(|(kind, subject, _)| (kind.as_str(), subject.as_str()) == ("test", "shipping/label-carries-address")), "{report}");
    assert!(!items.iter().any(|(kind, subject, _)| (kind.as_str(), subject.as_str()) == ("test", "billing/refund-what-is-left")), "{report}");
}

// spec: spec-cli/probata-projects/run-one-component-ends-with-its-own-result
#[test]
fn another_probata_component_that_fails_does_not_change_the_exit_code() {
    let root = probata_repository_with_shipping("broken");

    let (code, out) = inside(&root, &["run", "billing"]);

    assert_eq!(code, 0, "{out}");
    assert_eq!((passed_components(&root), probata_ledger(&root).len()), (vec!["billing".to_owned()], 1), "{out}");
}

// spec: spec-cli/probata-projects/failed-run-is-recorded-unmet
#[test]
fn a_failed_probata_run_is_recorded_unmet() {
    let root = probata_repository("broken");

    let (code, out) = inside(&root, &["run", "billing"]);

    assert_eq!(code, 1, "{out}");
    assert!(out.contains("billing/refund-what-is-left") && out.contains("refund.txt holds broken"), "{out}");
    assert!(probata_ledger(&root).is_empty(), "a failure stays in its clone: {out}");
    let (code, report) = probata_report(&root);
    assert_eq!(code, 1, "{report}");
    assert!(probata_items(&report).iter().any(|(kind, subject, state)| (kind.as_str(), subject.as_str(), state.as_str()) == ("test", "billing/refund-what-is-left", "unmet")), "{report}");
}

fn reasoned(subject: &str, kind: RecordKind, reasoning: &str, nearest_wrong: Option<&str>) -> LedgerJudgment {
    LedgerJudgment { reasoning: Some(reasoning.to_owned()), nearest_wrong: nearest_wrong.map(str::to_owned), ..judgment(subject, kind) }
}

fn adequacy() -> LedgerJudgment {
    reasoned("billing/refund-what-is-left", RecordKind::Adequate, "The test refunds 12 of 12 EUR left", Some("Refunding 13 EUR"))
}

// spec: spec-cli/probata-projects/adequacy-is-answered-not-recorded
#[test]
fn the_adequacy_of_a_probata_rule_is_answered_and_not_recorded() {
    let root = probata_repository("ok");
    inside(&root, &["run", "billing"]);
    let ledger = git(&root, &["rev-parse", PROBATA_LEDGER]);

    for (verdict, given) in [("met", RecordVerdict::Met), ("unmet", RecordVerdict::Unmet)] {
        let (written, out) = recorded(&root, &LedgerJudgment { verdict: given, ..adequacy() });

        assert!(!written, "{out}");
        assert!(out.contains(&format!("billing/refund-what-is-left {verdict}")) && out.contains("not recorded"), "{out}");
    }
    assert_eq!(git(&root, &["rev-parse", PROBATA_LEDGER]), ledger);
    let (code, report) = probata_report(&root);
    assert_eq!((code, report["status"].as_str()), (0, Some("clean")), "{report}");
}

// spec: spec-cli/probata-projects/run-shares-the-ledger
#[test]
fn running_shares_the_pass_with_the_remote_and_leaves_the_branch_alone() {
    let remote = test_support::Directory::new();
    std::fs::create_dir_all(&*remote).unwrap();
    git(&remote, &["init", "--quiet", "--bare"]);
    let root = probata_repository("ok");
    git(&root, &["remote", "add", "origin", &remote.display().to_string()]);
    let head = git(&root, &["rev-parse", "HEAD"]);

    let (code, out) = inside(&root, &["run", "billing"]);

    assert_eq!(code, 0, "{out}");
    assert_eq!(passed_components(&remote), ["billing"]);
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), head);
}

// spec: spec-cli/probata-projects/the-standalone-program-reads-and-runs-a-probata-project-too
#[test]
fn the_standalone_program_reads_and_runs_a_probata_project() {
    let root = probata_repository("ok");

    let (code, out, error) = spec_binary_printing(&root, &["run", "billing"], &[]);

    assert_eq!(code, 0, "{out}{error}");
    assert_eq!(passed_components(&root), ["billing"]);
    let (code, out, error) = spec_binary_printing(&root, &["validate", "--json"], &[]);
    let report: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|why| panic!("{why}: {out}"));
    assert_eq!((code, &report["engine"]["name"], &report["status"]), (0, &"probata".into(), &"clean".into()), "{out}{error}");
    assert!(probata_items(&report).is_empty(), "{report}");
}

/// What `alondra-spec <args>` printed on its own and its exit code, with these variables added.
fn spec_binary_printing(folder: &Path, args: &[&str], envs: &[(&str, &str)]) -> (i32, String, String) {
    let output = std::process::Command::new(spec_binary_path()).args(args).current_dir(folder).env("PATH", inherited_path()).envs(envs.iter().copied()).output().unwrap();
    (output.status.code().unwrap_or(-1), String::from_utf8_lossy(&output.stdout).into_owned(), String::from_utf8_lossy(&output.stderr).into_owned())
}

/// A checkout as the pull request check sees it: a clone of what `producer` pushed to its remote,
/// which never fetched the ledger, while the remote holds what `recorded` made `producer` record.
struct ClonedLedger {
    clone: test_support::Directory,
    remote: test_support::Directory,
    _producer: test_support::Directory,
}

fn cloned_with_ledger_of(producer: test_support::Directory, recorded: &[&str]) -> ClonedLedger {
    let remote = test_support::Directory::new();
    std::fs::create_dir_all(&*remote).unwrap();
    git(&remote, &["init", "--quiet", "--bare", "--initial-branch=main"]);
    git(&producer, &["remote", "add", "origin", &remote.display().to_string()]);
    let (code, out) = inside(&producer, recorded);
    assert_eq!(code, 0, "{out}");
    git(&producer, &["push", "--quiet", "origin", "main"]);
    let clone = test_support::Directory::new();
    std::fs::create_dir_all(&*clone).unwrap();
    git(&producer, &["clone", "--quiet", &remote.display().to_string(), &clone.display().to_string()]);
    assert!(clone.join("alondra.toml").is_file(), "the clone has the checkout");
    assert_eq!(git(&clone, &["for-each-ref", "refs/probata"]).trim(), "", "a clone does not fetch the ledger");
    ClonedLedger { clone, remote, _producer: producer }
}

// spec: spec-cli/probata-projects/validate-brings-the-remote-ledger
#[test]
fn validating_a_clone_that_never_fetched_the_ledger_counts_what_the_remote_holds() {
    let cloned = cloned_with_ledger_of(probata_repository("ok"), &["run", "billing"]);
    let remote_ledger = git(&cloned.remote, &["rev-parse", PROBATA_LEDGER]);

    let (code, report) = probata_report(&cloned.clone);

    assert_eq!((code, report["status"].as_str()), (0, Some("clean")), "{report}");
    assert!(probata_items(&report).is_empty(), "{report}");
    assert!(!git(&cloned.clone, &["for-each-ref", "refs/probata/remotes/origin/ledger"]).trim().is_empty());
    assert_eq!(git(&cloned.clone, &["status", "--porcelain"]).trim(), "");
    assert_eq!(git(&cloned.remote, &["rev-parse", PROBATA_LEDGER]), remote_ledger, "validating never writes the remote");
}

// spec: spec-cli/probata-projects/validate-lists-a-missing-pass-of-the-remote
#[test]
fn validating_still_lists_the_pass_the_remote_ledger_lacks() {
    let cloned = cloned_with_ledger_of(probata_repository_with_shipping("ok"), &["run", "shipping"]);

    let (code, report) = probata_report(&cloned.clone);

    assert_eq!(code, 1, "{report}");
    let items = probata_items(&report);
    assert!(items.iter().any(|(kind, subject, state)| (kind.as_str(), subject.as_str(), state.as_str()) == ("test", "billing/refund-what-is-left", "missing")), "{report}");
    assert!(items.iter().all(|(_, subject, _)| !subject.starts_with("shipping/")), "what the remote holds counts: {report}");
}

// spec: spec-cli/probata-projects/validate-without-the-remote-keeps-going
#[test]
fn validating_without_the_remote_lists_what_the_clone_holds_and_says_so_once() {
    let cloned = cloned_with_ledger_of(probata_repository("ok"), &["run", "billing"]);
    git(&cloned.clone, &["remote", "set-url", "origin", "/nonexistent/remote.git"]);

    let (code, out, error) = spec_binary_printing(&cloned.clone, &["--json", "validate"], &[]);

    let report: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|why| panic!("{why}: {out}"));
    assert_eq!((code, report["status"].as_str()), (1, Some("pending")), "{out}{error}");
    assert_eq!(error.matches("could not read the ledger").count(), 1, "{error}");
}

// spec: spec-cli/probata-projects/validate-without-the-remote-keeps-going
#[test]
fn validating_offline_makes_no_call_to_the_remote() {
    let cloned = cloned_with_ledger_of(probata_repository("ok"), &["run", "billing"]);

    let (code, out, error) = spec_binary_printing(&cloned.clone, &["--json", "validate"], &[("PROBATA_OFFLINE", "1")]);

    let report: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|why| panic!("{why}: {out}"));
    assert_eq!((code, report["status"].as_str()), (1, Some("pending")), "{out}{error}");
    assert_eq!(error.trim(), "", "offline says nothing");
    assert_eq!(git(&cloned.clone, &["for-each-ref", "refs/probata"]).trim(), "", "no fetch was made");
}

const REFUNDS_PARENT: &str = "
  Rule: Refunds

    @unit
    Scenario: Refund what is left
      When a buyer asks for a refund after a partial refund
      Then only the amount not refunded yet is paid

    @unit
    Scenario: Refund in full
      When a buyer asks for a refund of an order not refunded yet
      Then the whole amount is paid
";

/// Billing's rule asking for a judgment too, by `by`: an agent or a person.
fn repository_reviewed_by(by: &str) -> test_support::Directory {
    let feature = BILLING_FEATURE.replace("@unit\n", &format!("@unit @{by}\n")).replace("    When a buyer", "    Criteria: the refund screen shows what is left\n    When a buyer");
    probata_repository_with("ok", PROBATA_METHODS, &feature, &["refund-what-is-left"])
}

const PROBATA_REVIEW_ENTRY: &str = "billing/methods/refund-what-is-left/agent.json";

fn record_review(root: &Path, judge: &str) -> (bool, String) {
    recorded(root, &reasoned(&format!("billing/refund-what-is-left [{judge}]"), RecordKind::Judged, "The refund screen shows what is left", None))
}

// spec: spec-cli/probata-projects/record-composition-cleans-the-parent
#[test]
fn recording_the_composition_of_a_probata_parent_rule_cleans_it() {
    let root = probata_repository_with("ok", PROBATA_METHODS, &format!("{BILLING_FEATURE}{REFUNDS_PARENT}"), &["refund-what-is-left", "refunds/refund-what-is-left", "refunds/refund-in-full"]);
    let (code, out) = inside(&root, &["run", "billing"]);
    assert_eq!(code, 0, "{out}");
    let (_, report) = probata_report(&root);
    assert_eq!(probata_items(&report), [("composition".to_owned(), "billing/refunds".to_owned(), "missing".to_owned())], "{report}");

    let (written, out) = recorded(&root, &reasoned("billing/refunds", RecordKind::Composition, "Both refunds together cover what was paid", Some("Refunding twice")));

    assert!(written, "{out}");
    assert_eq!(verdict(&root, "billing/composition/refunds.json"), "met");
    let (code, report) = probata_report(&root);
    assert_eq!((code, report["status"].as_str()), (0, Some("clean")), "{report}");
    assert!(!probata_items(&report).iter().any(|(_, subject, _)| subject == "billing/refunds"), "{report}");
}

// spec: node-calls/validation-batch/probata-judgments-are-written-to-the-ledger
#[test]
fn a_validation_call_writes_a_probata_judgment_and_composition_that_validate_stops_listing() {
    let reviewed = BILLING_FEATURE.replace("@unit\n", "@unit @agent\n").replace("    When a buyer", "    Criteria: the refund screen shows what is left\n    When a buyer");
    let root = probata_repository_with("ok", PROBATA_METHODS, &format!("{reviewed}{REFUNDS_PARENT}"), &["refund-what-is-left", "refunds/refund-what-is-left", "refunds/refund-in-full"]);
    let (code, out) = inside(&root, &["run", "billing"]);
    assert_eq!(code, 0, "{out}");
    let (_, report) = probata_report(&root);
    assert_eq!(probata_items(&report).len(), 2, "{report}");
    let judged = |subject: &str, kind, nearest_wrong: Option<&str>| reasoned(subject, kind, "Both refunds cover what was paid", nearest_wrong);

    for judgment in [judged("billing/refund-what-is-left [agent]", RecordKind::Judged, None), judged("billing/refunds", RecordKind::Composition, Some("Refunding twice"))] {
        let (written, out) = recorded(&root, &judgment);
        assert!(written, "{}: {out}", judgment.subject);
    }

    assert_eq!(verdict(&root, PROBATA_REVIEW_ENTRY), "met");
    assert_eq!(verdict(&root, "billing/composition/refunds.json"), "met");
    let (code, report) = probata_report(&root);
    assert_eq!((code, report["status"].as_str()), (0, Some("clean")), "{report}");
}

// spec: spec-cli/probata-projects/record-a-judged-method
#[test]
fn recording_the_judgment_of_a_method_an_agent_judges() {
    let root = repository_reviewed_by("agent");
    let (code, out) = inside(&root, &["run", "billing"]);
    assert_eq!(code, 0, "{out}");
    let (_, report) = probata_report(&root);
    assert_eq!(probata_items(&report), [("judgment".to_owned(), "billing/refund-what-is-left".to_owned(), "missing".to_owned())], "{report}");

    let (written, out) = record_review(&root, "agent");

    assert!(written, "{out}");
    assert_eq!(verdict(&root, PROBATA_REVIEW_ENTRY), "met");
    let (code, report) = probata_report(&root);
    assert_eq!((code, report["status"].as_str()), (0, Some("clean")), "{report}");
}

// spec: spec-cli/probata-projects/record-refuses-the-wrong-judge
#[test]
fn an_agents_judgment_of_a_method_a_person_judges_is_not_written() {
    let root = repository_reviewed_by("person");

    let (written, out) = record_review(&root, "person");

    assert!(!written, "{out}");
    assert!(out.contains("judged by person"), "{out}");
    assert!(probata_ledger(&root).is_empty(), "{out}");
}

// spec: spec-cli/probata-projects/run-commit-has-nothing-to-commit
#[test]
fn run_commit_on_a_probata_project_records_and_commits_nothing() {
    let root = probata_repository("ok");
    std::fs::write(root.join("notes.txt"), "changed notes\n").unwrap();
    let head = git(&root, &["rev-parse", "HEAD"]);

    let (code, out) = inside(&root, &["run", "billing", "--commit"]);

    assert_eq!(code, 0, "{out}");
    assert!(out.contains("Nothing to commit") && out.contains(PROBATA_LEDGER), "{out}");
    assert_eq!(passed_components(&root), ["billing"]);
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&root, &["status", "--porcelain"]).trim(), "M notes.txt");
}

// spec: spec-cli/probata-projects/unreadable-spec
#[test]
fn a_probata_spec_that_does_not_read_is_unreadable() {
    let root = probata_repository("ok");
    std::fs::write(root.join("specs/billing/billing.feature"), format!("{BILLING_FEATURE}\n  Scenario: Refunds are recorded\n    When a refund is paid\n")).unwrap();

    let (code, report) = probata_report(&root);

    assert_eq!(code, 2, "{report}");
    assert_eq!(report["status"], "unreadable");
    let problem = &report["problems"][0];
    assert_eq!(problem["path"], "specs/billing/billing.feature", "{report}");
    assert_eq!(problem["line"], BILLING_FEATURE.lines().count() + 2, "{report}");
}

// spec: spec-cli/probata-projects/built-in-only-commands-say-so
#[test]
fn the_commands_of_the_built_in_engine_say_so_on_a_probata_project() {
    let root = probata_repository("ok");
    for (command, words) in [("lint", vec!["lint"]), ("replay", vec!["replay", "HEAD~1..HEAD"]), ("packet", vec!["packet", "billing"]), ("merge-ledger", vec!["merge-ledger", "common", "ours", "theirs", "entry.json"]), ("register-merge-driver", vec!["register-merge-driver", "alondra"])] {
        let (code, out) = inside(&root, &words);

        assert_eq!(code, 2, "{command}: {out}");
        assert!(out.contains("not_available_for_engine") && out.contains(&format!("`{command}`")) && out.contains("probata"), "{command}: {out}");
    }
    assert_eq!(configured(&root), "", "no merge driver is registered");
}

/// A validated Probata checkout whose commit `b1` holds `tools/old.py`, which no spec covers, with
/// the branch `work` checked out: the scenarios of `changed-files` start here.
fn changed_files_repository() -> (test_support::Directory, String) {
    let root = probata_repository("ok");
    committed(
        &root,
        &[
            ("alondra.toml", format!("{PROBATA_SETTINGS}ignore = ['Cargo.lock']\n\n[reference]\nenabled = true\n")),
            ("specs/probata.toml", PROBATA_METHODS.replace("refund.txt\"]", "refund.txt\", \"fixtures/rates.json\"]")),
            ("fixtures/rates.json", "{}\n".to_owned()),
            ("docs/reference/billing.md", "# Billing\n".to_owned()),
            ("specs/billing/billing.toml", "exempt = [\"fixtures/order.json\"]\n".to_owned()),
            ("fixtures/order.json", "{}\n".to_owned()),
            ("Cargo.lock", "version = 3\n".to_owned()),
            ("tools/old.py", "print('old')\n".to_owned()),
        ],
        "b1",
    );
    let (code, out) = inside(&root, &["run", "billing"]);
    assert_eq!(code, 0, "{out}");
    let base = git(&root, &["rev-parse", "HEAD"]).trim().to_owned();
    git(&root, &["switch", "--quiet", "-c", "work"]);
    (root, base)
}

fn put(root: &Path, path: &str, text: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

/// The exit code and the items of `validate --json` against `base`.
fn against(root: &Path, base: &str) -> (i32, Vec<(String, String, String)>) {
    let (code, out) = inside(root, &["validate", "--json", "--base", base]);
    let report = serde_json::from_str(&out).unwrap_or_else(|error| panic!("{error}: {out}"));
    (code, probata_items(&report))
}

fn without_spec(path: &str) -> (String, String, String) {
    ("file".to_owned(), path.to_owned(), "uncovered".to_owned())
}

// spec: spec-cli/changed-files/uncovered-is-listed
// spec: spec-cli/changed-files/text-says-how-to-go-on
#[test]
fn a_changed_file_no_spec_covers_is_left_to_validate() {
    let (root, base) = changed_files_repository();
    committed(&root, &[("tools/report.py", "print(1)\n".to_owned())], "report");

    let (code, out) = inside(&root, &["validate", "--json", "--base", &base]);
    let report: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!((code, &report["status"], &report["base"]), (1, &"pending".into(), &base.as_str().into()));
    assert_eq!(probata_items(&report), [without_spec("tools/report.py")]);

    let (code, text) = inside(&root, &["validate", "--base", &base]);
    assert_eq!(code, 1);
    assert!(text.lines().any(|line| line.split_whitespace().eq(["uncovered", "file", "tools/report.py"])), "{text}");
    assert!(text.contains(concat!("`implem", "ents: <component>`")) && text.contains(concat!("`sp", "ec: <component>/<rule>`")), "{text}");
    assert!(!text.contains("clean"), "{text}");
}

// spec: spec-cli/changed-files/covered-files-pass
// spec: spec-cli/changed-files/only-what-changes
#[test]
fn a_changed_file_the_project_answers_for_is_not_listed() {
    let mark = concat!("// implem", "ents: billing\npub fn tax() {}\n");
    let settings = format!("{PROBATA_SETTINGS}ignore = ['Cargo.lock', 'generated/**']\n\n[reference]\nenabled = true\n");
    let rule = concat!("// implem", "ents: billing/refund-what-is-left\npub fn round() {}\n");
    let tested = concat!("// sp", "ec: billing/refund-what-is-left\n#[test]\nfn full() {}\n");
    let changes = [
        ("src/tax.rs", Some(mark)),
        ("src/round.rs", Some(rule)),
        ("tests/full.rs", Some(tested)),
        ("fixtures/rates.json", Some("[]\n")),
        ("specs/billing/billing.toml", Some("exempt = [\"fixtures/order.json\", \"notes.txt\"]\n")),
        ("specs/billing/adr/round-up.md", Some("+++\ntitle = \"Round up\"\ncomponent = \"billing\"\n+++\n\n## Context\n\nHalf cents.\n")),
        ("docs/reference/billing.md", Some("# Billing, again\n")),
        ("fixtures/order.json", Some("[]\n")),
        ("Cargo.lock", Some("version = 4\n")),
        ("alondra.toml", Some(&settings)),
        ("tools/old.py", None),
    ];
    let (root, base) = changed_files_repository();
    for (at, (path, text)) in changes.into_iter().enumerate() {
        git(&root, &["switch", "--quiet", "-c", &format!("change-{at}"), &base]);
        match text {
            Some(text) => put(&root, path, text),
            None => std::fs::remove_file(root.join(path)).unwrap(),
        }
        git(&root, &["add", "--all"]);
        git(&root, &["commit", "--quiet", "-m", "change"]);
        assert_eq!(git(&root, &["diff", "--name-only", &base, "HEAD"]).trim(), path);

        let (_, items) = against(&root, &base);

        assert!(items.iter().all(|(kind, subject, _)| kind != "file" && subject != "tools/old.py"), "{path}: {items:?}");
    }
}

// spec: spec-cli/changed-files/touching-asks-for-its-spec
// spec: spec-cli/changed-files/work-not-committed-counts
#[test]
fn touching_a_file_without_a_spec_asks_for_one_committed_or_not() {
    let (root, base) = changed_files_repository();
    committed(&root, &[("tools/old.py", "print('older')\n".to_owned())], "touch");
    assert_eq!(against(&root, &base), (1, vec![without_spec("tools/old.py")]));

    put(&root, "tools/report.py", "print(1)\n");
    assert_eq!(against(&root, &base), (1, vec![without_spec("tools/old.py"), without_spec("tools/report.py")]));
}

// spec: spec-cli/changed-files/base-moved-on
#[test]
fn what_the_base_gained_later_is_not_the_branchs() {
    let (root, _) = changed_files_repository();
    git(&root, &["switch", "--quiet", "main"]);
    committed(&root, &[("tools/old.py", "print('main')\n".to_owned())], "b2");
    git(&root, &["switch", "--quiet", "work"]);

    assert_eq!(against(&root, "main"), (0, vec![]));
}

// spec: spec-cli/changed-files/default-base
// spec: spec-cli/changed-files/nothing-to-compare-with
#[test]
fn without_a_base_it_compares_with_the_default_branch_of_origin_or_says_it_has_none() {
    let (root, base) = changed_files_repository();
    committed(&root, &[("tools/report.py", "print(1)\n".to_owned())], "report");

    let (code, text) = inside(&root, &["validate"]);
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("Changed files were not compared with any base"), "{text}");
    let (_, report) = probata_report(&root);
    assert!(report.as_object().unwrap().contains_key("base") && report["base"].is_null(), "{report}");

    git(&root, &["update-ref", "refs/remotes/origin/main", &base]);
    let (code, report) = probata_report(&root);
    assert_eq!((code, probata_items(&report)), (1, vec![without_spec("tools/report.py")]), "{report}");
}

// spec: spec-cli/changed-files/unknown-base
#[test]
fn a_base_git_cannot_find_is_an_error() {
    let (root, _) = changed_files_repository();
    let missing = "0000000000000000000000000000000000000009";

    let (code, out) = inside(&root, &["validate", "--json", "--base", missing]);

    assert_eq!(code, 2, "{out}");
    let report: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(report["problems"][0]["code"], "unreadable_base");
    assert!(report["problems"][0]["message"].as_str().unwrap().contains(missing), "{out}");
}

#[test]
fn a_base_is_refused_in_a_project_of_the_other_engine() {
    let root = repository(&boundary(""));
    let (code, out) = inside(&root, &["validate", "--base", "HEAD"]);
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("`validate --base` needs"), "{out}");
}

const LEGACY_IMPLEMENTS: &str = concat!("// implem", "ents: billing/refund-what-is-left\n");
const LEGACY_TESTS: &str = concat!("// sp", "ec: billing/refund-what-is-left\n#[test]\nfn legacy() {}\n");

/// The Probata checkout of billing and shipping where `component` exempts `file`, which holds `text`.
fn probata_repository_exempting(component: &str, file: &str, text: &str) -> test_support::Directory {
    let root = probata_repository("ok");
    let settings = format!("specs/{component}/{component}.toml");
    committed(
        &root,
        &[("specs/shipping/shipping.feature", SHIPPING_FEATURE.to_owned()), (settings.as_str(), format!("exempt = [\"{file}\"]\n")), (file, text.to_owned())],
        "exempt",
    );
    root
}

// spec: spec-cli/exempt-marks/refused-with-file-component-and-rule
#[test]
fn an_exempt_file_that_carries_a_mark_is_refused() {
    let examples = [("billing", "src/billing/legacy.rs", LEGACY_IMPLEMENTS), ("shipping", "src/billing/legacy.rs", LEGACY_IMPLEMENTS), ("billing", "tests/legacy_test.rs", LEGACY_TESTS)];
    for (component, file, mark) in examples {
        let root = probata_repository_exempting(component, file, mark);

        let (code, report) = probata_report(&root);

        assert_eq!((code, report["status"].as_str()), (2, Some("unreadable")), "{report}");
        let message = format!("{file} is exempt in the component `{component}`, so its marks count for no component: billing/refund-what-is-left. Take it out of `exempt` or remove the mark");
        let problems = report["problems"].as_array().unwrap();
        assert!(problems.iter().any(|problem| problem["code"] == "exempt_mark" && problem["path"] == file && problem["message"] == message.as_str()), "{report}");
    }
}

// spec: spec-cli/exempt-marks/a-file-gives-one-problem-for-each-component-that-exempts-it
#[test]
fn a_file_gives_one_problem_for_each_component_that_exempts_it() {
    let file = "src/billing/legacy.rs";
    let marks = format!("{LEGACY_IMPLEMENTS}{}", concat!("// implem", "ents: shipping/label-carries-address\n"));
    let root = probata_repository_exempting("billing", file, &marks);
    committed(&root, &[("specs/shipping/shipping.toml", format!("exempt = [\"{file}\"]\n"))], "exempt in shipping too");

    let (code, report) = probata_report(&root);

    assert_eq!(code, 2, "{report}");
    let mut problems: Vec<_> = report["problems"].as_array().unwrap().iter().map(|problem| ["code", "path", "message"].map(|key| problem[key].as_str().unwrap().to_owned())).collect();
    problems.sort();
    let expected = ["billing", "shipping"].map(|component| {
        let message = format!("{file} is exempt in the component `{component}`, so its marks count for no component: billing/refund-what-is-left, shipping/label-carries-address. Take it out of `exempt` or remove the mark");
        ["exempt_mark".to_owned(), file.to_owned(), message]
    });
    assert_eq!(problems, expected, "{report}");
}

// spec: spec-cli/exempt-marks/run-and-record-refuse-too
#[test]
fn what_writes_the_ledger_refuses_an_exempt_mark_too() {
    let writers: [fn(&Path) -> (bool, String); 2] = [
        |root| {
            let (code, out) = inside(root, &["run", "billing"]);
            (code != 2, out)
        },
        |root| recorded(root, &adequacy()),
    ];
    for writer in writers {
        let root = probata_repository_exempting("shipping", "src/billing/legacy.rs", LEGACY_IMPLEMENTS);

        let (accepted, out) = writer(&root);

        assert!(!accepted, "{out}");
        assert!(out.contains("exempt_mark") && out.contains("src/billing/legacy.rs"), "{out}");
        assert!(probata_ledger(&root).is_empty(), "{out}");
    }
}

// spec: spec-cli/exempt-marks/exempt-file-without-marks
#[test]
fn an_exempt_file_without_marks_is_left_as_it_was() {
    let root = probata_repository_exempting("billing", "docs/billing.md", "# Billing\n");

    let (code, report) = probata_report(&root);

    assert_eq!(code, 1, "{report}");
    assert!(probata_items(&report).iter().any(|(kind, subject, state)| (kind.as_str(), subject.as_str(), state.as_str()) == ("test", "billing/refund-what-is-left", "missing")), "{report}");
    assert!(!report.to_string().contains("exempt_mark"), "{report}");
}
