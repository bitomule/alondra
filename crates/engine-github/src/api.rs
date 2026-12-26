// implements: branch-update
//! The pull requests as the server asks for them, through the part `PullRequestsApi` of
//! `DomainApi`. What a task's worktrees still hold comes from the port `TaskWorktrees`.
use alondra_domain_model::{DeliveryTarget, DomainError, DomainState, MergeVerdict, PrId, PullRequest, Task, TaskId};
use alondra_engine_ports::Runtime;
use alondra_engine_ports::domain_api::{Pending, PullRequestsApi, RemoteBranches};
use alondra_engine_ports::github::{GitHub, PrFacts, PrMerger, PrObserver};

pub struct Api;

impl PullRequestsApi for Api {
    fn catch_up_task<'a>(&'a self, runtime: &'a dyn Runtime, github: &'a GitHub, source: &'a dyn PrObserver, task: &'a TaskId, is_final: bool)
        -> Pending<'a, anyhow::Result<()>> {
        Box::pin(crate::domain_github::catch_up_task_using(runtime, github, source, task, is_final))
    }

    fn observe(&self, runtime: &dyn Runtime, pr: &PrId, facts: &PrFacts) -> anyhow::Result<()> {
        crate::domain_github::observe(runtime, pr, facts)
    }

    fn record_verdict(&self, runtime: &dyn Runtime, pr: &PullRequest, verdict: MergeVerdict) -> anyhow::Result<()> {
        crate::domain_verdicts::record(runtime, pr, verdict)
    }

    fn conflicts_only_in_derived_files<'a>(&'a self, runtime: &'a dyn Runtime, pr: &'a PullRequest, branches: Pending<'a, Option<RemoteBranches>>) -> Pending<'a, bool> {
        Box::pin(crate::branch_refresh_flow::conflicts_only_in_derived_files(runtime, pr, branches))
    }

    fn draft_refusal<'a>(&'a self, state: &'a DomainState, targets: &'a [DeliveryTarget], merger: &'a dyn PrMerger) -> Pending<'a, Option<DomainError>> {
        Box::pin(crate::domain_merges::draft_refusal(state, targets, merger))
    }

    fn leftovers<'a>(&'a self, runtime: &'a dyn Runtime, task: &'a Task) -> Pending<'a, Vec<(String, String)>> {
        Box::pin(async move { alondra_engine_ports::task_worktrees::of(runtime.ports()).leftovers(runtime, task).await })
    }
}
