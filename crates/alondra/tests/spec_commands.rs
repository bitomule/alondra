//! `alondra spec` and `alondra-spec` are the same commands: for the same repository their entry
//! points print the same report and end with the same exit code.

#[path = "../../test_support.rs"]
mod test_support;

use std::path::Path;

use alondra_cli::args::{Cmd, parse};
use alondra_cli::doctor::system::Real;
use alondra_cli::doctor::{Env, Fix, Selection, Status, diagnose, ledger_driver_check};
use alondra_spec_cli::{run_in, standalone_in};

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

fn assert_same(root: &Path, code: i32) {
    let (alone, inside) = (alone(root, &["validate"]), inside(root, &["validate"]));
    assert_eq!(alone.0, code, "{}", alone.1);
    assert_eq!(inside.0, code, "{}", inside.1);
    assert_eq!(alone.1, inside.1);
}

// spec: spec-cli.same-commands/validate-gives-the-same-report
#[test]
fn both_commands_print_the_same_report_and_end_with_the_same_code_when_everything_is_valid() {
    let root = repository(&boundary(""));
    assert_eq!(alone(&root, &["run", "billing"]).0, 0);
    for scenario in ["billing.refunds/full", "billing.refunds/alone"] {
        assert_eq!(alone(&root, &["record", scenario, "--kind", "adequate", "--verdict", "met"]).0, 0);
    }

    assert_same(&root, 0);
}

// spec: spec-cli.same-commands/validate-gives-the-same-report
#[test]
fn both_commands_print_the_same_report_and_end_with_the_same_code_when_a_suite_is_not_recorded() {
    let root = repository(&boundary(""));

    assert_same(&root, 1);
}

// spec: spec-cli.same-commands/validate-gives-the-same-report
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

// spec: spec-cli.merge-driver/driver-writes-the-joined-entry
#[test]
fn the_driver_writes_the_joined_entry_over_our_version() {
    let (folder, files) = versions(&suite_line(&['c']));

    let (code, out) = merge_ledger(inside, &folder, &files);

    assert_eq!(code, 0, "{out}");
    assert_eq!(std::fs::read_to_string(&files[1]).unwrap(), suite_line(&['b', 'c']));
}

// spec: spec-cli.merge-driver/driver-leaves-an-unreadable-side
#[test]
fn the_driver_refuses_a_side_it_cannot_read_and_leaves_our_version_as_it_was() {
    let (folder, files) = versions("inputs = [\n");

    let (code, out) = merge_ledger(inside, &folder, &files);

    assert_eq!(code, 1, "{out}");
    assert!(out.starts_with(&format!("invalid_ledger: {LEDGER_ENTRY}: their version: ")), "{out}");
    assert_eq!(std::fs::read_to_string(&files[1]).unwrap(), suite_line(&['b']));
}

// spec: spec-cli.merge-driver/same-from-both-commands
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

// spec: spec-cli.merge-driver/git-merge-does-not-stop-on-the-ledger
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

// spec: spec-cli.merge-driver/register-writes-the-program-it-was-given
#[test]
fn registering_writes_the_program_it_was_given_into_the_clone_configuration() {
    // The test's own executable is the one program a test may run; its `--help` ends with 0 like `spec merge-ledger --help` does.
    let root = clone_with_git();
    let alondra = std::env::current_exe().unwrap();

    let (code, out) = inside(&root, &["register-merge-driver", &alondra.display().to_string()]);

    assert_eq!(code, 0, "{out}");
    assert_eq!(configured(&root), format!("{} spec merge-ledger %O %A %B %P", alondra.display()));
}

// spec: spec-cli.merge-driver/register-refuses-a-program-that-does-not-exist
#[test]
fn registering_refuses_a_program_that_does_not_exist_and_keeps_the_registered_driver() {
    let root = clone_with_git();
    git(&root, &["config", DRIVER_KEY, "/usr/bin/true spec merge-ledger %O %A %B %P"]);

    let (code, out) = inside(&root, &["register-merge-driver", "/nonexistent/alondra"]);

    assert_eq!(code, 1, "{out}");
    assert!(out.starts_with("invalid_driver: /nonexistent/alondra: "), "{out}");
    assert_eq!(configured(&root), "/usr/bin/true spec merge-ledger %O %A %B %P");
}

// spec: spec-cli.merge-driver/register-refuses-a-program-without-merge-ledger
#[test]
fn registering_refuses_a_program_that_cannot_join_ledger_entries() {
    let root = clone_with_git();
    let other = program(&root, "other", "#!/bin/sh\nexit 2\n");

    let (code, out) = inside(&root, &["register-merge-driver", &other.display().to_string()]);

    assert_eq!(code, 1, "{out}");
    assert!(out.starts_with(&format!("invalid_driver: {}: ", other.display())), "{out}");
    assert_eq!(configured(&root), "");
}

// spec: spec-cli.merge-driver/doctor-warns-of-a-driver-that-does-not-exist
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

// spec: spec-cli.merge-driver/doctor-warns-of-a-driver-that-does-not-exist
#[test]
fn the_ledger_driver_check_is_absent_without_a_driver_or_when_its_program_exists() {
    assert!(ledger_driver_check(None, |_| false).is_none());
    assert!(ledger_driver_check(Some("/opt/alondra spec merge-ledger %O %A %B %P"), |_| true).is_none());
}

// spec: spec-cli.merge-driver/doctor-warns-of-a-driver-that-does-not-exist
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

// spec: spec-cli.declared-format/run-on-a-checkout-of-format-1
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

// spec: spec-cli.declared-format/record-on-a-checkout-of-format-1
#[test]
fn a_judgment_recorded_on_a_branch_made_before_format_2_writes_one_table() {
    let root = checkout_of_format_1();

    let (code, out) = alone(&root, &["record", "billing.refunds/full", "--kind", "adequate", "--verdict", "met"]);

    assert_eq!(code, 0, "{out}");
    let entry = std::fs::read_to_string(root.join("specs/ledger/billing/scenarios/billing.refunds/full.toml")).unwrap();
    assert_eq!(entry.matches("[adequate]").count(), 1, "{entry}");
    assert!(!entry.contains("[["), "{entry}");
    let read = read_by_format_1(&root);
    let adequate = read[0].1.adequate.clone().unwrap();
    assert_eq!(adequate.verdict.map(|verdict| verdict.as_str()), Some("met"));
    assert_eq!(entry, format!("[adequate]\ninputs = \"{}\"\nverdict = \"met\"\n", adequate.inputs));
    assert_eq!(reported(&root, "billing.refunds/full", "adequate"), "valid");
}

// spec: spec-cli.declared-format/merge-driver-on-a-checkout-of-format-1
#[test]
fn the_merge_driver_in_a_checkout_of_format_1_keeps_our_fingerprint() {
    let one = |value: char| format!("inputs = \"{}\"\n", fingerprint(value));
    let (folder, files) = versions_in(SETTINGS, one('b'), &one('c'));

    let (code, out) = merge_ledger(inside, &folder, &files);

    assert_eq!(code, 0, "{out}");
    assert_eq!(std::fs::read_to_string(&files[1]).unwrap(), one('b'));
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

// spec: spec-cli.run-pending/same-command-runs-once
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

// spec: spec-cli.run-pending/shared-command-failure-printed-once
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

// spec: spec-cli.run-pending/runs-only-what-is-not-validated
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

// spec: spec-cli.run-pending/each-suite-runs-its-own-command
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

// spec: spec-cli.run-pending/commit-holds-only-the-ledger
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

// spec: spec-cli.run-pending/commit-pushes-to-the-same-branch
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

// spec: spec-cli.run-pending/commit-pushes-to-the-same-branch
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

fn record_judgment(folder: &Path, path: &str) -> (i32, String) {
    spec_binary(folder, &["record", REVIEWED, "--kind", "judged", "--verdict", "met"], path)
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

// spec: spec-cli.digest-cache/unchanged-file-takes-the-remembered-digest
#[test]
fn a_file_git_holds_unchanged_takes_the_remembered_digest_without_being_read() {
    let clone = clone_with_a_judgment();
    let worktrees = test_support::Directory::new();
    std::fs::create_dir_all(&*worktrees).unwrap();
    let linked = worktrees.join("linked");
    git(&clone, &["worktree", "add", "--quiet", &linked.display().to_string()]);
    remember(&clone, &object_of(&linked, BIG), b"other bytes\n");

    let (code, out) = record_judgment(&linked, &inherited_path());

    assert_eq!(code, 0, "{out}");
    assert_eq!(judged_state(&linked), "valid");
    std::fs::remove_file(remembered(&clone)).unwrap();
    assert_eq!(judged_state(&linked), "stale");
}

// spec: spec-cli.digest-cache/changed-file-is-read
#[test]
fn a_file_changed_since_git_stored_it_is_read_from_the_disk() {
    let clone = clone_with_a_judgment();
    remember(&clone, &object_of(&clone, BIG), b"other bytes\n");
    std::fs::write(clone.join(BIG), "changed bytes\n").unwrap();

    let (code, out) = record_judgment(&clone, &inherited_path());

    assert_eq!(code, 0, "{out}");
    std::fs::remove_file(remembered(&clone)).unwrap();
    let (code, out) = spec_binary(&clone, &["validate"], &inherited_path());
    assert_eq!(code, 0, "{out}");
}

// spec: spec-cli.digest-cache/hashed-objects-are-remembered
#[test]
fn a_command_remembers_the_digest_of_each_unchanged_file_it_hashed() {
    let clone = clone_with_a_judgment();

    spec_binary(&clone, &["validate"], &inherited_path());

    let line = format!("{} {}", object_of(&clone, BIG), alondra_spec_engine::content_digest(b"big bytes\n"));
    let text = std::fs::read_to_string(remembered(&clone)).unwrap();
    assert!(text.lines().any(|remembered| remembered == line), "{text}");
}

// spec: spec-cli.digest-cache/record-runs-no-bazel
#[test]
fn recording_a_verdict_needs_no_bazel_on_path() {
    let clone = clone_with_a_judgment();

    let (code, out) = record_judgment(&clone, "/usr/bin:/bin");

    assert_eq!(code, 0, "{out}");
    let entry = out.lines().find(|line| line.starts_with("specs/ledger/")).unwrap_or_else(|| panic!("{out}"));
    assert!(clone.join(entry).is_file(), "{out}");
}

const PROBATA_SETTINGS: &str = "format = 1\n\n[specs]\nenabled = true\nengine = 'probata'\n";

const BILLING_PROBATA: &str = r#"component billing;

method unit;

runner unit "probata-runner" {
  inputs: ["src/billing/refund.txt"]
}

rule "Refund what is left" {
  when: "a buyer asks for a refund after a partial refund"
  then: "only the amount not refunded yet is paid"
  verify: [unit]
}
"#;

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
    probata_repository_with(refund, BILLING_PROBATA, &["refund-what-is-left"])
}

/// A Probata checkout whose billing specs are `spec`, with a unit test marked for each of `tested`.
fn probata_repository_with(refund: &str, spec: &str, tested: &[&str]) -> test_support::Directory {
    let root = test_support::Directory::new();
    std::fs::create_dir_all(&*root).unwrap();
    git(&root, &["init", "--quiet", "--initial-branch=main"]);
    std::os::unix::fs::symlink(std::env::current_exe().unwrap(), root.join(RUNNER_NAME)).unwrap();
    let marks: String = tested.iter().enumerate().map(|(at, rule)| format!("// spe{}: billing/{rule} [unit]\n#[test]\nfn refunds_{at}() {{}}\n", "c")).collect();
    committed(
        &root,
        &[
            ("alondra.toml", PROBATA_SETTINGS.to_owned()),
            ("specs/billing.probata", spec.to_owned()),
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

const PROBATA_UNIT_ENTRY: &str = ".probata/ledger/billing/methods/refund-what-is-left/unit.json";
const PROBATA_ADEQUATE_ENTRY: &str = ".probata/ledger/billing/adequate/refund-what-is-left.json";

/// The version of Probata `Cargo.lock` pins.
fn locked_probata_version() -> String {
    let lock = include_str!("../../../Cargo.lock");
    let at = lock.find("name = \"probata\"\nversion = \"").unwrap() + "name = \"probata\"\nversion = \"".len();
    lock[at..].split('"').next().unwrap().to_owned()
}

fn verdict(root: &Path, entry: &str) -> String {
    let entry: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(root.join(entry)).unwrap()).unwrap();
    entry["entries"][0]["verdict"].as_str().unwrap().to_owned()
}

// spec: spec-cli.probata-projects/validate-lists-what-is-left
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

// spec: spec-cli.probata-projects/run-records-a-pass
#[test]
fn run_records_the_pass_of_a_probata_check() {
    let root = probata_repository("ok");

    let (code, out) = inside(&root, &["run", "billing"]);

    assert_eq!(code, 0, "{out}");
    assert_eq!(verdict(&root, PROBATA_UNIT_ENTRY), "met");
    let (_, report) = probata_report(&root);
    assert_eq!(probata_items(&report), [("adequate".to_owned(), "billing/refund-what-is-left".to_owned(), "missing".to_owned())], "{report}");
}

const SHIPPING_PROBATA: &str = r#"component shipping;

rule "Label carries address" {
  when: "a parcel leaves the warehouse"
  then: "its label carries the buyer's address"
  verify: [unit]
}
"#;

/// The Probata checkout of billing with a second component, shipping, whose check passes when `label` is `ok`.
fn probata_repository_with_shipping(label: &str) -> test_support::Directory {
    let root = probata_repository("ok");
    committed(
        &root,
        &[
            ("specs/shipping.probata", SHIPPING_PROBATA.to_owned()),
            ("src/shipping/label.txt", format!("{label}\n")),
            ("src/shipping/label.rs", "// implements: shipping/label-carries-address\npub fn label() {}\n".to_owned()),
            ("tests/label_test.rs", format!("// spe{}: shipping/label-carries-address [unit]\n#[test]\nfn labels() {{}}\n", "c")),
        ],
        "shipping",
    );
    root
}

// spec: spec-cli.probata-projects/run-one-component-runs-only-it
#[test]
fn running_one_probata_component_runs_only_that_component() {
    let root = probata_repository_with_shipping("ok");

    let (code, out) = inside(&root, &["run", "billing"]);

    assert_eq!(code, 0, "{out}");
    assert_eq!(verdict(&root, PROBATA_UNIT_ENTRY), "met");
    assert!(!root.join(".probata/ledger/shipping").exists(), "{out}");
    let (_, report) = probata_report(&root);
    let items = probata_items(&report);
    assert!(items.iter().any(|(kind, subject, _)| (kind.as_str(), subject.as_str()) == ("test", "shipping/label-carries-address")), "{report}");
    assert!(!items.iter().any(|(kind, subject, _)| (kind.as_str(), subject.as_str()) == ("test", "billing/refund-what-is-left")), "{report}");
}

// spec: spec-cli.probata-projects/run-one-component-ends-with-its-own-result
#[test]
fn another_probata_component_that_fails_does_not_change_the_exit_code() {
    let root = probata_repository_with_shipping("broken");

    let (code, out) = inside(&root, &["run", "billing"]);

    assert_eq!(code, 0, "{out}");
    assert!(!root.join(".probata/ledger/shipping").exists(), "{out}");
}

// spec: spec-cli.probata-projects/failed-run-is-recorded-unmet
#[test]
fn a_failed_probata_run_is_recorded_unmet() {
    let root = probata_repository("broken");

    let (code, out) = inside(&root, &["run", "billing"]);

    assert_eq!(code, 1, "{out}");
    assert!(out.contains("billing/refund-what-is-left") && out.contains("refund.txt holds broken"), "{out}");
    assert_eq!(verdict(&root, PROBATA_UNIT_ENTRY), "unmet");
    let (code, report) = probata_report(&root);
    assert_eq!(code, 1, "{report}");
    assert!(probata_items(&report).iter().any(|(kind, subject, state)| (kind.as_str(), subject.as_str(), state.as_str()) == ("test", "billing/refund-what-is-left", "unmet")), "{report}");
}

// spec: spec-cli.probata-projects/record-adequacy-cleans-the-report
#[test]
fn recording_the_adequacy_of_a_probata_rule_cleans_the_report() {
    let root = probata_repository("ok");
    inside(&root, &["run", "billing"]);

    let (code, out) = inside(&root, &["record", "billing/refund-what-is-left", "--kind", "adequate", "--verdict", "met", "--reasoning", "The test refunds 12 of 12 EUR left", "--nearest-wrong", "Refunding 13 EUR"]);

    assert_eq!(code, 0, "{out}");
    assert_eq!(verdict(&root, PROBATA_ADEQUATE_ENTRY), "met");
    let (code, report) = probata_report(&root);
    assert_eq!((code, report["status"].as_str()), (0, Some("clean")), "{report}");
    assert!(probata_items(&report).is_empty(), "{report}");
}

const REFUNDS_PARENT: &str = r#"
rule "Refunds" {
  rule "Refund what is left" {
    when: "a buyer asks for a refund after a partial refund"
    then: "only the amount not refunded yet is paid"
    verify: [unit]
  }

  rule "Refund in full" {
    when: "a buyer asks for a refund of an order not refunded yet"
    then: "the whole amount is paid"
    verify: [unit]
  }
}
"#;

fn record_adequacy(root: &Path, rule: &str) {
    let subject = format!("billing/{rule}");
    let (code, out) = inside(root, &["record", &subject, "--kind", "adequate", "--verdict", "met", "--reasoning", "The test refunds 12 of 12 EUR left", "--nearest-wrong", "Refunding 13 EUR"]);
    assert_eq!(code, 0, "{subject}: {out}");
}

/// Billing's rule asking for the judgment method `review`, judged by `by`.
fn reviewed_billing(by: &str) -> String {
    BILLING_PROBATA.replace("method unit;\n", &format!("method unit;\nmethod review judged {by};\n")).replace("verify: [unit]", "verify: [unit, review]\n  criteria: [\"the refund screen shows what is left\"]")
}

const PROBATA_REVIEW_ENTRY: &str = ".probata/ledger/billing/methods/refund-what-is-left/review.json";

fn record_review(root: &Path, by: &str) -> (i32, String) {
    inside(root, &["record", "billing/refund-what-is-left", "--kind", "judged", "--method", "review", "--by", by, "--verdict", "met", "--reasoning", "The refund screen shows what is left"])
}

// spec: spec-cli.probata-projects/record-composition-cleans-the-parent
#[test]
fn recording_the_composition_of_a_probata_parent_rule_cleans_it() {
    let root = probata_repository_with("ok", &format!("{BILLING_PROBATA}{REFUNDS_PARENT}"), &["refund-what-is-left", "refunds/refund-what-is-left", "refunds/refund-in-full"]);
    let (code, out) = inside(&root, &["run", "billing"]);
    assert_eq!(code, 0, "{out}");
    for rule in ["refund-what-is-left", "refunds/refund-what-is-left", "refunds/refund-in-full"] {
        record_adequacy(&root, rule);
    }
    let (_, report) = probata_report(&root);
    assert_eq!(probata_items(&report), [("composition".to_owned(), "billing/refunds".to_owned(), "missing".to_owned())], "{report}");

    let (code, out) = inside(&root, &["record", "billing/refunds", "--kind", "composition", "--verdict", "met", "--reasoning", "Both refunds together cover what was paid", "--nearest-wrong", "Refunding twice"]);

    assert_eq!(code, 0, "{out}");
    assert_eq!(verdict(&root, ".probata/ledger/billing/composition/refunds.json"), "met");
    let (code, report) = probata_report(&root);
    assert_eq!((code, report["status"].as_str()), (0, Some("clean")), "{report}");
    assert!(!probata_items(&report).iter().any(|(_, subject, _)| subject == "billing/refunds"), "{report}");
}

// spec: spec-cli.probata-projects/record-a-judged-method
#[test]
fn recording_the_judgment_of_a_method_an_agent_or_a_person_judges() {
    for by in ["agent", "person"] {
        let root = probata_repository_with("ok", &reviewed_billing(by), &["refund-what-is-left"]);
        let (code, out) = inside(&root, &["run", "billing"]);
        assert_eq!(code, 0, "{by}: {out}");
        record_adequacy(&root, "refund-what-is-left");
        let (_, report) = probata_report(&root);
        assert_eq!(probata_items(&report), [("judgment".to_owned(), "billing/refund-what-is-left".to_owned(), "missing".to_owned())], "{by}: {report}");

        let (code, out) = record_review(&root, by);

        assert_eq!(code, 0, "{by}: {out}");
        assert_eq!(verdict(&root, PROBATA_REVIEW_ENTRY), "met", "{by}");
        let (code, report) = probata_report(&root);
        assert_eq!((code, report["status"].as_str()), (0, Some("clean")), "{by}: {report}");
    }
}

// spec: spec-cli.probata-projects/record-refuses-the-wrong-judge
#[test]
fn recording_a_judged_method_with_another_judge_is_refused() {
    let root = probata_repository_with("ok", &reviewed_billing("agent"), &["refund-what-is-left"]);

    let (code, out) = record_review(&root, "person");

    assert_eq!(code, 2, "{out}");
    assert!(out.contains("judged by agent") && out.contains("--by agent"), "{out}");
    assert!(!root.join(PROBATA_REVIEW_ENTRY).exists(), "{out}");
}

// spec: spec-cli.probata-projects/record-refuses-hand-written-evidence
#[test]
fn recording_with_evidence_given_by_hand_is_refused_on_a_probata_project() {
    let root = probata_repository("ok");

    let (code, out) = inside(&root, &["record", "billing/refund-what-is-left", "--kind", "adequate", "--verdict", "met", "--reasoning", "The test refunds 12 of 12 EUR left", "--nearest-wrong", "Refunding 13 EUR", "--evidence", "tests/refund_test.rs"]);

    assert_eq!(code, 2, "{out}");
    assert!(out.contains("Probata takes the evidence") && out.contains("`evidence:`"), "{out}");
    assert!(!root.join(".probata/ledger").exists(), "{out}");
}

// spec: spec-cli.probata-projects/register-merge-driver-for-probata-ledger
#[test]
fn registering_the_merge_driver_in_a_probata_project_declares_its_ledger() {
    // The test's own executable is the one program a test may run; its `--help` ends with 0 like `spec merge-ledger --help` does.
    let root = probata_repository("ok");
    let alondra = std::env::current_exe().unwrap();

    let (code, out) = inside(&root, &["register-merge-driver", &alondra.display().to_string()]);

    assert_eq!(code, 0, "{out}");
    assert_eq!(configured(&root), format!("{} spec merge-ledger %O %A %B %P", alondra.display()));
    let attributes = std::fs::read_to_string(root.join(".gitattributes")).unwrap();
    assert_eq!(attributes.lines().filter(|line| *line == ".probata/ledger/** merge=alondra-ledger").count(), 1, "{attributes}");
}

// spec: spec-cli.probata-projects/run-commit-commits-only-the-ledger
#[test]
fn run_commit_on_a_probata_project_commits_only_the_ledger() {
    let root = probata_repository("ok");
    std::fs::write(root.join("notes.txt"), "changed notes\n").unwrap();

    let (code, out) = inside(&root, &["run", "billing", "--commit"]);

    assert_eq!(code, 0, "{out}");
    assert_eq!(git(&root, &["show", "--name-only", "--format=", "HEAD"]).trim(), PROBATA_UNIT_ENTRY);
    assert_eq!(git(&root, &["status", "--porcelain", "--", "notes.txt"]).trim(), "M notes.txt");
}

// spec: spec-cli.probata-projects/unreadable-spec
#[test]
fn a_probata_spec_that_does_not_read_is_unreadable() {
    let root = probata_repository("ok");
    let broken = format!("{}rule \"Refunds are recorded\" {{\n  when: \"a refund is paid\"\n", BILLING_PROBATA);
    std::fs::write(root.join("specs/billing.probata"), &broken).unwrap();

    let (code, report) = probata_report(&root);

    assert_eq!(code, 2, "{report}");
    assert_eq!(report["status"], "unreadable");
    let problem = report["problems"].as_array().unwrap().iter().find(|problem| problem["code"] == "P004").expect("the unclosed block");
    assert_eq!(problem["path"], "specs/billing.probata", "{report}");
    let unclosed_rule_line = BILLING_PROBATA.lines().count() + 1;
    assert_eq!(problem["line"], unclosed_rule_line, "{report}");
}

// spec: spec-cli.probata-projects/merge-driver-joins-probata-entries
#[test]
fn the_merge_driver_joins_two_versions_of_a_probata_entry() {
    let root = probata_repository("ok");
    let side = |fingerprint: &str| format!("{{\"format\": 1, \"entries\": [{{\"fingerprint\": \"{fingerprint}\", \"verdict\": \"met\", \"evidence\": []}}]}}\n");
    let files = ["common", "ours", "theirs"].map(|name| root.join(name).display().to_string());
    std::fs::write(&files[0], side("A")).unwrap();
    std::fs::write(&files[1], side("B")).unwrap();
    std::fs::write(&files[2], side("C")).unwrap();

    let (code, out) = inside(&root, &["merge-ledger", &files[0], &files[1], &files[2], PROBATA_ADEQUATE_ENTRY]);

    assert_eq!(code, 0, "{out}");
    let joined: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&files[1]).unwrap()).unwrap();
    let fingerprints: Vec<&str> = joined["entries"].as_array().unwrap().iter().map(|entry| entry["fingerprint"].as_str().unwrap()).collect();
    assert_eq!(fingerprints, ["B", "C"], "{joined}");
}

// spec: spec-cli.probata-projects/built-in-only-commands-say-so
#[test]
fn the_commands_of_the_built_in_engine_say_so_on_a_probata_project() {
    let root = probata_repository("ok");
    for (command, words) in [("lint", vec!["lint"]), ("replay", vec!["replay", "HEAD~1..HEAD"]), ("packet", vec!["packet", "billing"])] {
        let (code, out) = inside(&root, &words);

        assert_eq!(code, 2, "{command}: {out}");
        assert!(out.contains("not_available_for_engine") && out.contains(&format!("`{command}`")) && out.contains("probata"), "{command}: {out}");
    }
}
