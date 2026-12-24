// implements: branch-update
//! Registers the installed CLI as the merge driver of the spec ledger in a repository with specs,
//! so a merge git runs on this Mac joins the entries both sides changed. The configuration is the
//! repository's, shared by all its worktrees; a registration that fails never stops a task.
use alondra_core::clock;
use alondra_domain_model::specs::{self, SpecMode};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use alondra_foundation::outside::AsyncCommand as Command;

const DRIVER_KEY: &str = "merge.alondra-ledger.driver";
const LIMIT: Duration = Duration::from_secs(30);

/// Registers `cli` as the ledger merge driver of the repository at `top` when the specs of
/// `worktree` are on, with their ledger in the branch, and the configuration has no driver or one
/// whose program does not exist. The error says why a registration that was needed failed and with which CLI.
pub async fn register(top: &Path, worktree: &Path, cli: Option<&Path>) -> Result<(), String> {
    let folder = worktree.to_path_buf();
    let checked = clock::spawn_blocking(move || crate::spec_worktree::Checkout::of(&folder).is_ok_and(|files| {
        matches!(specs::mode(&files), Ok((mode, _)) if mode != SpecMode::Off) && !specs::read_by_probata(&files)
    }));
    if !checked.await.unwrap_or(false) || works(top).await {
        return Ok(());
    }
    let Some(cli) = cli else {
        return Err(format!("the ledger merge driver was not registered in {}: the installed alondra CLI is not known", top.display()));
    };
    run(top, cli).await.map_err(|why| format!("the ledger merge driver was not registered in {} with {}: {why}", top.display(), cli.display()))
}

/// The configuration registers a driver whose program exists.
async fn works(top: &Path) -> bool {
    let read = Command::new("git").arg("-C").arg(top).args(["config", "--get", DRIVER_KEY]).stdin(Stdio::null()).kill_on_drop(true).output();
    let Ok(Ok(read)) = clock::timeout(LIMIT, read).await else { return false };
    let driver = String::from_utf8_lossy(&read.stdout);
    read.status.success() && alondra_host::ledger_driver::program(&driver).is_some_and(|program| Path::new(&program).exists())
}

async fn run(top: &Path, cli: &Path) -> Result<(), String> {
    let registered = Command::new(cli).args(["spec", "register-merge-driver"]).arg(cli).current_dir(top)
        .stdin(Stdio::null()).kill_on_drop(true).output();
    let output = clock::timeout(LIMIT, registered).await.map_err(|_| format!("it did not finish within {} seconds", LIMIT.as_secs()))?
        .map_err(|why| format!("it could not run: {why}"))?;
    if output.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(if output.stdout.is_empty() { &output.stderr } else { &output.stdout });
    Err(said.trim().to_owned())
}

#[cfg(test)]
#[path = "ledger_driver_tests.rs"]
mod ledger_driver_tests;
