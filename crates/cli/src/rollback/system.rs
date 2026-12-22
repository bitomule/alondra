// implements: rollback
//! The macOS tools rollback runs: `tar` and `codesign` from `/usr/bin`, the installed binaries and the
//! service repair of the release that was just restored.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use serde_json::Value;

use super::System;
use crate::client::Client;

const TEAM: &str = "658YBSK6MG";

pub(super) fn signed_by_release_team(said: &str) -> bool {
    said.contains(&format!("TeamIdentifier={TEAM}")) && said.contains("Authority=Developer ID Application:")
}

pub(super) struct Real {
    pub prefix: PathBuf,
}

fn succeeded(program: &str, args: &[&Path]) -> Result<std::process::Output> {
    let output = Command::new(program).args(args).output()?;
    if !output.status.success() {
        bail!("{program}: {}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(output)
}

impl System for Real {
    fn archive_entries(&self, archive: &Path) -> Result<Vec<String>> {
        let listing = succeeded("/usr/bin/tar", &[Path::new("-tzf"), archive])?;
        Ok(String::from_utf8_lossy(&listing.stdout).lines().map(str::to_owned).collect())
    }

    fn extract(&self, archive: &Path, into: &Path) -> Result<()> {
        succeeded("/usr/bin/tar", &[Path::new("-xzf"), archive, Path::new("-C"), into]).map(drop)
    }

    fn verify_signature(&self, binary: &Path) -> Result<()> {
        succeeded("/usr/bin/codesign", &[Path::new("--verify"), Path::new("--strict"), binary])?;
        let details = succeeded("/usr/bin/codesign", &[Path::new("--display"), Path::new("--verbose=4"), binary])?;
        let said = String::from_utf8_lossy(&details.stderr);
        if !signed_by_release_team(&said) {
            bail!("unexpected signing team");
        }
        Ok(())
    }

    fn reported_version(&self, binary: &Path) -> Result<String> {
        let output = succeeded(&binary.to_string_lossy(), &[Path::new("--version")])?;
        let said = String::from_utf8_lossy(&output.stdout);
        said.lines().next().and_then(|first| first.split_whitespace().nth(1)).map(str::to_owned)
            .ok_or_else(|| anyhow::anyhow!("{} reports no version", binary.display()))
    }

    fn preflight(&self, daemon: &Path) -> Result<(), String> {
        crate::update::preflight(daemon)
    }

    fn repair_service(&self, _cli: &Path) -> Result<(), Vec<String>> {
        crate::update::apply_service(&self.prefix)
    }

    fn restart_service(&self) -> Result<(), String> {
        crate::update::restart_old_daemon()
    }

    fn service_info(&self) -> Option<Value> {
        crate::update::daemon_info(&Client::new(Duration::from_secs(3)))
    }

    fn now(&self) -> Instant {
        Instant::now()
    }

    fn sleep(&self, time: Duration) {
        std::thread::sleep(time);
    }
}
