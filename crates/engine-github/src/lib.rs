// implements: github-reads
//! The engine's GitHub: reading pull requests with `gh`, merging them, the images and viewed
//! files of their descriptions, and the sweep that adopts open PRs left without a live owner. It
//! sits on `engine-kernel` and names no other engine subsystem; the server asks for it through the
//! part `PullRequestsApi` of `DomainApi`, which `wire` gives the registry.
#[cfg(test)]
#[path = "../../test_support.rs"]
mod test_support;

#[macro_use]
extern crate alondra_foundation;


use alondra_daemon_engine_model::options;
#[cfg(not(test))]
use alondra_engine_kernel_api::{domain_runtime, domain_store};
#[cfg(test)]
use alondra_engine_kernel::{domain_runtime, domain_store};

/// A runtime that tells no other subsystem of its commits: this crate's tests need none of them.
#[cfg(test)]
fn unwired(home: &std::path::Path) -> anyhow::Result<domain_runtime::DomainRuntime> {
    #[cfg(test)]
    {
        alondra_foundation::durability::relax();
        alondra_engine_kernel::TEST_JOURNAL.get_or_init(|| &alondra_store_sqlite::Sqlite(&alondra_domain_rules::Rules));
    }
    let runtime = domain_runtime::DomainRuntime::open_unwired_at(home, &alondra_engine_ports::journal::active_path(home))?;
    alondra_engine_doubles::machine::wire(runtime.ports(), alondra_daemon_support::watcher::claude_home);
    Ok(runtime)
}

pub mod api;
pub mod branch_refresh_flow;
#[cfg(test)]
mod branch_refresh_flow_tests;
pub mod domain_github;
pub mod domain_merges;
pub mod domain_verdicts;
pub mod github_calls;
pub mod github_world;
pub mod merge_queue;
#[cfg(test)]
mod merge_queue_tests;
pub mod open_pr_sweep;
pub mod pr_identity;
pub mod pr_snapshots;
#[cfg(test)]
mod github_reads_tests;
pub use alondra_engine_ports::pr_images;
#[cfg(test)]
mod pr_images_tests;
#[cfg(test)]
mod pr_identity_review_tests;

/// Gives the registry the pull requests the server asks for.
pub fn wire(registry: &alondra_engine_ports::Registry) {
    registry.provide::<dyn alondra_engine_ports::domain_api::PullRequestsApi>(std::sync::Arc::new(api::Api));
}
