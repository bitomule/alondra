// implements: github-reads
//! Whether GitHub would let each PR the user can merge actually merge, kept in the domain so the
//! merge button says so before anyone presses it. GitHub answers per PR and head; Alondra records
//! the answer, and an answer it could not get stands as "unknown" until it can.
use crate::branch_refresh_flow::conflicts_only_in_derived_files;
use crate::domain_github::execute_system;
use alondra_engine_ports::domain_api::RemoteBranches;
use alondra_engine_ports::github::{GhFailure, PrMerger};
use alondra_engine_ports::github_limit::{Origin, RateLimit, counted_as};
use alondra_engine_ports::Runtime;
use crate::domain_store::StoreError;
use alondra_core::clock;
use alondra_domain_model::{Command, DeliveryTarget, DomainState, InteractionPayload, MergeVerdict, PrId, PrState, PullRequest};
use std::collections::BTreeMap;
use anyhow::Result;
use std::sync::Arc;
use std::time::Duration;

/// The open PRs of the current deliveries of tasks still running, at the head each presents.
pub fn watched(state: &DomainState) -> Vec<PullRequest> {
    let mut watched: Vec<PullRequest> = vec![];
    for task in state.tasks.values().filter(|task| !task.over()) {
        let Some(presentation) = task.final_presentation.as_ref().and_then(|id| state.interactions.get(id)) else { continue };
        let InteractionPayload::Delivery { targets, .. } = &presentation.payload else { continue };
        for target in targets {
            let DeliveryTarget::PullRequest { pr_id, head } = target else { continue };
            let Some(pr) = state.pull_requests.get(pr_id).filter(|pr| pr.state == PrState::Open && &pr.head == head) else { continue };
            if watched.iter().all(|seen| seen.id != pr.id) {
                watched.push(pr.clone());
            }
        }
    }
    watched
}

/// Records what GitHub says of merging `pr` at its head, unless the domain already holds it or
/// `pr` has another base by now, which the answer says nothing about.
pub fn record(domain: &dyn alondra_engine_ports::Runtime, pr: &PullRequest, verdict: MergeVerdict) -> Result<()> {
    let state = domain.state();
    if state.pull_requests.get(&pr.id).is_some_and(|now| now.base != pr.base) {
        log!("the merge verdict of {} was about {}, which is no longer its base", pr.id, pr.base);
        return Ok(());
    }
    let known = state.merge_verdicts.get(&pr.id).is_some_and(|observed| observed.head == pr.head && observed.verdict == verdict);
    if known {
        return Ok(());
    }
    match execute_system(domain, Command::ObserveMergeVerdict { pr_id: pr.id.clone(), head: pr.head.clone(), verdict }) {
        Ok(()) => Ok(()),
        Err(StoreError::Domain(error)) => {
            log!("merge verdict of {} refused: {error}", pr.id);
            Ok(())
        }
        Err(StoreError::Storage(error)) => Err(error),
    }
}

/// Asks GitHub about `pr` and records the answer; GitHub not answering records "unknown".
pub async fn read(domain: &dyn Runtime, github: &impl PrMerger, pr: &PullRequest) -> Result<MergeVerdict> {
    let verdict = match github.verdict(pr).await {
        Ok(verdict) => verdict,
        Err(reason) => {
            log!("cannot tell whether {} can merge: {reason}", pr.id);
            MergeVerdict::Unknown
        }
    };
    let verdict = for_the_user(domain, github, pr, verdict).await;
    record(domain, pr, verdict.clone())?;
    Ok(verdict)
}

/// GitHub's verdict as it counts for accepting `pr`: a conflict only in derived files does not stop
/// the user, because Alondra resolves it itself when it merges the pull request.
async fn for_the_user(domain: &dyn Runtime, github: &impl PrMerger, pr: &PullRequest, verdict: MergeVerdict) -> MergeVerdict {
    let branches = async { Some(RemoteBranches { head: github.status(pr).await.ok()?.head_ref, default: github.default_branch(pr).await.ok()? }) };
    if verdict.conflicts() && conflicts_only_in_derived_files(domain, pr, branches).await { MergeVerdict::mergeable() } else { verdict }
}

/// What the loop remembers between rounds: the head and base of each pull request it asked GitHub about
/// since the last full round, a full round a rate limit cut short, and the limit that holds it.
#[derive(Default)]
pub struct Rounds {
    asked: BTreeMap<PrId, (String, String)>,
    owed_all: bool,
    held: Option<RateLimit>,
}

impl Rounds {
    /// The limit the loop still waits out, if it has not passed.
    pub fn held(&mut self) -> Option<&RateLimit> {
        if self.held.as_ref().is_some_and(|limit| limit.left().is_none()) {
            self.held = None;
        }
        self.held.as_ref()
    }
}

/// Reads the PRs of deliveries, one call per repository: every one when `all`, otherwise only
/// those without an answer for their head that were not already asked about at that head, and those
/// whose base changed since they were asked about, so a change elsewhere in the domain never costs a
/// GitHub read. A rate limit stops the round, keeps every verdict as it was and owes the next event
/// a full round; nothing is read while it holds.
pub async fn refresh(domain: &dyn Runtime, github: &impl PrMerger, all: bool, rounds: &mut Rounds) -> Result<()> {
    if rounds.held().is_some() {
        rounds.owed_all |= all;
        return Ok(());
    }
    let all = all || rounds.owed_all;
    if all {
        rounds.asked.clear();
    }
    let state = domain.state();
    let mut repositories: BTreeMap<(String, String), Vec<PullRequest>> = BTreeMap::new();
    for pr in watched(&state) {
        let answered = state.merge_verdicts.get(&pr.id).is_some_and(|observed| observed.head == pr.head && observed.verdict != MergeVerdict::Unknown);
        let asked = rounds.asked.get(&pr.id).filter(|(head, _)| head == &pr.head).map(|(_, base)| base == &pr.base);
        if all || asked == Some(false) || (!answered && asked.is_none()) {
            repositories.entry((pr.host.clone(), pr.repository.clone())).or_default().push(pr);
        }
    }
    for prs in repositories.values() {
        let verdicts = match github.verdicts(prs).await {
            Ok(verdicts) => verdicts,
            Err(GhFailure::RateLimited(limit)) => {
                log!("merge verdicts wait for GitHub's rate limit: {limit}");
                rounds.held = Some(limit);
                rounds.owed_all = true;
                return Ok(());
            }
            Err(reason) => prs.iter().map(|_| Err(reason.clone())).collect(),
        };
        for (pr, verdict) in prs.iter().zip(verdicts) {
            rounds.asked.insert(pr.id.clone(), (pr.head.clone(), pr.base.clone()));
            let verdict = verdict.unwrap_or_else(|reason| {
                log!("cannot tell whether {} can merge: {reason}", pr.id);
                MergeVerdict::Unknown
            });
            record(domain, pr, for_the_user(domain, github, pr, verdict).await)?;
        }
    }
    rounds.owed_all = false;
    Ok(())
}

/// The merge verdicts' loop, its calls to GitHub counted as its own.
pub async fn run(domain: Arc<dyn Runtime>, github: Arc<impl PrMerger>, every: Duration) {
    counted_as(Origin::Verdicts, verdicts(domain, github, every)).await
}

async fn verdicts(domain: Arc<dyn Runtime>, github: Arc<impl PrMerger>, every: Duration) {
    let mut changed = domain.subscribe();
    let mut rounds = Rounds::default();
    let mut all = true;
    let mut full_round = clock::instant();
    loop {
        if all {
            full_round = clock::instant() + every;
        }
        if let Err(error) = refresh(&*domain, &*github, all, &mut rounds).await {
            log!("reading what GitHub says of merging failed: {error:#}");
        }
        if watched(&domain.state()).is_empty() {
            // No timer exists while nothing is watched: a PR joining a delivery commits a new
            // domain revision, which wakes this receiver, and the full rounds start again from then.
            if changed.changed().await.is_err() {
                return;
            }
            full_round = clock::instant() + every;
            all = false;
            continue;
        }
        all = tokio::select! {
            change = changed.changed() => { if change.is_err() { return } false }
            () = clock::sleep_until(full_round) => true,
        };
    }
}
