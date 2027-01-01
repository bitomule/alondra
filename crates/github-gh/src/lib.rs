// implements: github-reads
//! GitHub through the Mac's `gh`: the adapter that implements the engine's `GitHub` port. Nothing
//! of the engine depends on it; the root registers it, and a scenario registers a GitHub of its own.
#[cfg(test)]
#[path = "../../test_support.rs"]
mod test_support;

/// Written by another process: a descriptor open for writing here is inherited by whatever another
/// test forks at that moment, and Linux refuses to run a program someone holds open for writing.
#[cfg(test)]
fn write_program(path: &std::path::Path, script: impl AsRef<[u8]>) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut writer = std::process::Command::new("/bin/sh")
        .args(["-c", "cat > \"$0\""])
        .arg(path)
        .env("PATH", "/bin")
        .stdin(std::process::Stdio::piped())
        .spawn()?;
    writer.stdin.take().expect("piped").write_all(script.as_ref())?;
    assert!(writer.wait()?.success(), "could not write {}", path.display());
    Ok(())
}

#[cfg(test)]
mod authentication_tests;
mod batch;
pub mod cli;
mod diff;
#[cfg(test)]
mod diff_tests;
mod images;
#[cfg(test)]
mod limit_tests;
mod merges;
pub mod prs;
mod rest;
#[cfg(test)]
mod pace_tests;
mod signal;
#[cfg(test)]
mod signal_tests;
pub mod verdict;

pub use cli::GhCli;

use alondra_engine_ports::Registry;
use alondra_engine_ports::github::GitHub;
use std::sync::Arc;

/// The whole of GitHub, through `gh`.
pub fn github() -> GitHub {
    GitHub::of(Arc::new(GhCli::new()))
}

/// Gives the registry GitHub through `gh`.
pub fn wire(registry: &Registry) {
    registry.provide(Arc::new(github()));
}
