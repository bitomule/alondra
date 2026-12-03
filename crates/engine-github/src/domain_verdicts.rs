//! Whether GitHub would let each PR the user can merge actually merge, kept in the domain so the
//! merge button says so before anyone presses it. GitHub answers per PR and head; Alondra records
//! the answer, and an answer it could not get stands as "unknown" until it can.
use crate::domain_github::execute_system;
use alondra_engine_ports::github::PrMerger;
use alondra_engine_ports::Runtime;
use crate::domain_store::StoreError;
use alondra_core::clock;
use alondra_core::clock::Instant;
use alondra_domain_model::{Command, DeliveryTarget, DomainState, InteractionPayload, MergeVerdict, PrId, PrState, PullRequest};
use anyhow::Result;
use std::collections::BTreeMap;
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

/// Records what GitHub says of merging `pr` at its head, unless the domain already holds it.
pub fn record(domain: &dyn alondra_engine_ports::Runtime, pr: &PullRequest, verdict: MergeVerdict) -> Result<()> {
    let state = domain.state();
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
    record(domain, pr, verdict.clone())?;
    Ok(verdict)
}

/// When each PR's verdict was last read, and until when each host's spent API limit holds the
/// reads of its pull requests.
#[derive(Default)]
pub struct Reads {
    read: BTreeMap<PrId, Instant>,
    limited: BTreeMap<String, Instant>,
}

impl Reads {
    /// The time left until the first spent limit resets, while one holds.
    fn held(&self) -> Option<Duration> {
        self.limited.values().filter_map(|until| until.checked_duration_since(clock::instant())).filter(|left| !left.is_zero()).min()
    }

    fn holds(&self, host: &str) -> bool {
        self.limited.get(host).is_some_and(|until| clock::instant() < *until)
    }
}

/// Reads the PRs of deliveries: every one when `all`, otherwise only those without an answer for
/// their head, and those GitHub answered "unknown" at most once every `every`: a change elsewhere in
/// the domain never costs a GitHub read of every PR, nor of one GitHub is still working out. All
/// are read together, and nothing is read while GitHub's API limit is spent.
pub async fn refresh(domain: &dyn Runtime, github: &impl PrMerger, all: bool, every: Duration, reads: &mut Reads) -> Result<()> {
    reads.limited.retain(|_, until| clock::instant() < *until);
    let state = domain.state();
    let watched = watched(&state);
    reads.read.retain(|id, _| watched.iter().any(|pr| pr.id == *id));
    let due: Vec<PullRequest> = watched.into_iter().filter(|pr| !reads.holds(&pr.host)).filter(|pr| {
        let observed = state.merge_verdicts.get(&pr.id).filter(|observed| observed.head == pr.head);
        let unknown_for = || reads.read.get(&pr.id).is_none_or(|read| clock::since(*read) >= every);
        all || match observed {
            None => true,
            Some(observed) if observed.verdict == MergeVerdict::Unknown => unknown_for(),
            Some(_) => false,
        }
    }).collect();
    if due.is_empty() {
        return Ok(());
    }
    let verdicts = github.verdicts(&due).await;
    for (pr, verdict) in due.iter().zip(verdicts) {
        reads.read.insert(pr.id.clone(), clock::instant());
        let verdict = match verdict {
            Ok(verdict) => verdict,
            Err(reason) => {
                if reason.rate_limited() {
                    let wait = reason.resets_at().map_or(every, |reset| Duration::from_secs(reset.saturating_sub(alondra_engine_ports::github::now_secs()) + 1));
                    reads.limited.insert(pr.host.clone(), clock::instant() + wait);
                }
                log!("cannot tell whether {} can merge: {reason}", pr.id);
                MergeVerdict::Unknown
            }
        };
        record(domain, pr, verdict)?;
    }
    Ok(())
}

pub async fn run(domain: Arc<dyn Runtime>, github: Arc<impl PrMerger>, every: Duration) {
    let mut changed = domain.subscribe();
    let mut all = true;
    let mut reads = Reads::default();
    loop {
        if let Err(error) = refresh(&*domain, &*github, all, every, &mut reads).await {
            log!("reading what GitHub says of merging failed: {error:#}");
        }
        let pause = reads.held().map_or(every, |held| held.min(every));
        all = tokio::select! {
            change = changed.changed() => { if change.is_err() { return } false }
            () = clock::sleep(pause) => true,
        };
    }
}

#[cfg(test)]
#[path = "domain_verdicts_tests.rs"]
mod tests;
