use super::*;
use crate::launch_worktree::{isolate_with, Workplace};
use crate::test_support::Directory;
use std::path::PathBuf;
use std::process::Command;

const SPEC_SETTINGS: &str = "format = 2\n\n[specs]\nenabled = true\n";
const ENTRY: &str = "specs/ledger/billing/suites/unit.toml";
const DRIVER_LINE: &str = " spec merge-ledger %O %A %B %P";

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git").current_dir(dir).args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().expect("git runs");
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn configured(dir: &Path, key: &str) -> Option<String> {
    let output = Command::new("git").current_dir(dir).args(["config", "--get", key])
        .env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().expect("git runs");
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn commit(dir: &Path, message: &str, files: &[(&str, &str)]) {
    for (path, text) in files {
        let file = dir.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "--quiet", "-m", message]);
}

/// A repository with one commit, whose files are `files`.
fn repository(files: &[(&str, &str)]) -> (Directory, PathBuf) {
    let dir = Directory::new();
    std::fs::create_dir_all(&dir).unwrap();
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "--quiet", "-b", "main"]);
    git(&repo, &["config", "user.name", "Ana"]);
    git(&repo, &["config", "user.email", "ana@example.com"]);
    commit(&repo, "Base", files);
    (dir, repo)
}

/// A program that answers like the installed CLI: it registers itself as the driver of the
/// repository it runs in, and joins the two `inputs` lists of an entry when git runs it as the driver.
fn installed_cli(dir: &Path) -> PathBuf {
    let cli = dir.join("alondra");
    let script = r#"#!/bin/sh
case "$1 $2" in
  "spec register-merge-driver")
    [ "$3" = "$0" ] || exit 2
    git config merge.alondra-ledger.name "Join the entries of the specs ledger"
    git config merge.alondra-ledger.driver "$3 spec merge-ledger %O %A %B %P" ;;
  "spec merge-ledger")
    read -r ours < "$4"
    read -r theirs < "$5"
    ours=${ours#inputs = [}
    theirs=${theirs#inputs = [}
    printf 'inputs = [%s, %s\n' "${ours%]}" "$theirs" > "$4" ;;
  *) exit 2 ;;
esac
"#;
    std::fs::write(&cli, script).unwrap();
    make_executable(&cli);
    cli
}

fn make_executable(program: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn driver(cli: &Path) -> String {
    format!("{}{DRIVER_LINE}", cli.display())
}

async fn made(repo: &Path, cli: &Path) -> PathBuf {
    match isolate_with(repo, "t-ledger", None, None, None, Some(cli)).await.expect("the worktree is made") {
        Workplace::Made(dir) => dir,
        other => panic!("the worktree was not made: {other:?}"),
    }
}

// spec: branch-update/ledger-driver/registers-a-missing-driver [unit]
#[tokio::test]
async fn a_repository_with_specs_and_no_driver_gets_the_installed_cli_registered() {
    let (dir, repo) = repository(&[("alondra.toml", SPEC_SETTINGS)]);
    let cli = installed_cli(&dir);

    let worktree = made(&repo, &cli).await;

    assert_eq!(configured(&repo, "merge.alondra-ledger.driver"), Some(driver(&cli)));
    assert_eq!(git(&worktree, &["branch", "--show-current"]), "worktree-t-ledger");
}

// spec: branch-update/ledger-driver/replaces-a-driver-whose-program-is-gone [unit]
#[tokio::test]
async fn a_driver_whose_program_no_longer_exists_is_replaced_by_the_installed_cli() {
    let (dir, repo) = repository(&[("alondra.toml", SPEC_SETTINGS)]);
    git(&repo, &["config", "merge.alondra-ledger.driver", "/nonexistent/alondra spec merge-ledger %O %A %B %P"]);
    let cli = installed_cli(&dir);

    made(&repo, &cli).await;

    assert_eq!(configured(&repo, "merge.alondra-ledger.driver"), Some(driver(&cli)));
}

// spec: branch-update/ledger-driver/keeps-a-working-driver [unit]
#[tokio::test]
async fn a_driver_whose_program_exists_is_left_as_it_is() {
    let (dir, repo) = repository(&[("alondra.toml", SPEC_SETTINGS)]);
    let own = dir.join("alondra-dev");
    std::fs::write(&own, "#!/bin/sh\n").unwrap();
    let registered = format!("{}{DRIVER_LINE}", own.display());
    git(&repo, &["config", "merge.alondra-ledger.driver", &registered]);
    let cli = installed_cli(&dir);

    made(&repo, &cli).await;

    assert_eq!(configured(&repo, "merge.alondra-ledger.driver"), Some(registered));
}

// spec: branch-update/ledger-driver/no-specs-no-driver [unit]
#[tokio::test]
async fn a_repository_without_specs_is_not_touched() {
    let (dir, repo) = repository(&[("README.md", "Billing\n")]);
    let cli = installed_cli(&dir);

    made(&repo, &cli).await;

    assert_eq!(configured(&repo, "merge.alondra-ledger.driver"), None);
    assert_eq!(configured(&repo, "merge.alondra-ledger.name"), None);
}

// spec: branch-update/ledger-driver/probata-project-no-driver [unit]
#[tokio::test]
async fn a_repository_whose_specs_probata_reads_is_not_touched() {
    let (dir, repo) = repository(&[("alondra.toml", "format = 2\n\n[specs]\nenabled = true\nengine = 'probata'\n")]);
    let cli = installed_cli(&dir);

    let worktree = made(&repo, &cli).await;

    assert_eq!(configured(&repo, "merge.alondra-ledger.driver"), None);
    assert_eq!(configured(&repo, "merge.alondra-ledger.name"), None);
    assert_eq!(git(&worktree, &["branch", "--show-current"]), "worktree-t-ledger");
    let logged = std::cell::RefCell::new(Vec::new());
    crate::launch_worktree::register_ledger_driver(&repo, &worktree, None, |line| logged.borrow_mut().push(line.to_owned())).await;
    assert!(logged.into_inner().is_empty());
}

// spec: branch-update/ledger-driver/failed-registration-does-not-stop-the-task [unit]
#[tokio::test]
async fn a_registration_that_fails_leaves_the_task_starting_without_the_driver() {
    let (dir, repo) = repository(&[("alondra.toml", SPEC_SETTINGS)]);
    let silent = dir.join("silent-alondra");
    std::fs::write(&silent, "#!/bin/sh\nexit 1\n").unwrap();
    make_executable(&silent);

    let worktree = made(&repo, &silent).await;

    assert_eq!(git(&worktree, &["branch", "--show-current"]), "worktree-t-ledger");
    assert_eq!(configured(&repo, "merge.alondra-ledger.driver"), None);
    let why = register(&repo, &worktree, Some(&silent)).await.unwrap_err();
    assert!(why.contains(&silent.display().to_string()), "{why}");
    let unknown = register(&repo, &worktree, None).await.unwrap_err();
    assert!(unknown.contains("not registered"), "{unknown}");

    let logged = std::cell::RefCell::new(Vec::new());
    crate::launch_worktree::register_ledger_driver(&repo, &worktree, Some(&silent), |line| logged.borrow_mut().push(line.to_owned())).await;
    let logged = logged.into_inner();
    assert_eq!(logged.len(), 1, "{logged:?}");
    assert!(logged[0].contains("not registered") && logged[0].contains(&silent.display().to_string()), "{logged:?}");
}

// spec: branch-update/ledger-driver/merge-in-the-new-worktree-joins [unit]
#[tokio::test]
async fn a_local_merge_in_the_prepared_worktree_joins_the_ledger_without_stopping() {
    let (dir, repo) = repository(&[("alondra.toml", SPEC_SETTINGS), (".gitattributes", "specs/ledger/** merge=alondra-ledger\n"), (ENTRY, "inputs = [\"f\"]\n")]);
    let cli = installed_cli(&dir);
    let worktree = made(&repo, &cli).await;
    git(&worktree, &["checkout", "--quiet", "-b", "two"]);
    commit(&worktree, "Record on two", &[(ENTRY, "inputs = [\"b\", \"f\"]\n")]);
    git(&worktree, &["checkout", "--quiet", "worktree-t-ledger"]);
    commit(&worktree, "Record on one", &[(ENTRY, "inputs = [\"a\", \"f\"]\n")]);

    git(&worktree, &["merge", "--quiet", "--no-edit", "two"]);

    assert_eq!(std::fs::read_to_string(worktree.join(ENTRY)).unwrap(), "inputs = [\"a\", \"f\", \"b\", \"f\"]\n");
    assert_eq!(git(&worktree, &["ls-files", "--unmerged"]), "");
}
