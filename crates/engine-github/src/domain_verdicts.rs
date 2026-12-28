// implements: github-reads
//! Whether GitHub would let each PR the user can merge actually merge, kept in the domain so the
//! merge button says so before anyone presses it. GitHub answers per PR and head; Alondra records
//! the answer, and an answer it could not get stands as "unknown" until it can.
use crate::branch_refresh_flow::conflicts_only_in_derived_files;
use crate::domain_github::execute_system;
use alondra_engine_ports::domain_api::RemoteBranches;
use alondra_engine_ports::github::{GhFailure, PrMerger};
use alondra_engine_ports::github_limit::{Origin, RateLimit, counted_as};
use alondra_engine_ports::github_reads;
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
    /// The changes of each repository when it was last read.
    changes: BTreeMap<(String, String), u64>,
    series: BTreeMap<(String, String), Series>,
}

/// How long after each answer GitHub is asked again while it works out whether pull requests merge.
const SERIES: [Duration; 5] = [Duration::from_secs(2), Duration::from_secs(4), Duration::from_secs(8),
    Duration::from_secs(16), Duration::from_secs(30)];

/// The short series of questions about one repository: it ends with GitHub's answer or after its
/// last question, and starts again only when something changed there.
struct Series {
    about: About,
    asked: usize,
    next: Option<clock::Instant>,
}

/// What a series asks about: the repository as it last changed and the pull requests waiting there.
#[derive(PartialEq, Eq)]
struct About {
    changes: u64,
    prs: Vec<(PrId, String, String)>,
}

impl Rounds {
    /// The limit the loop still waits out, if it has not passed.
    pub fn held(&mut self) -> Option<&RateLimit> {
        if self.held.as_ref().is_some_and(|limit| limit.left().is_none()) {
            self.held = None;
        }
        self.held.as_ref()
    }

    /// When the next question of a series is due.
    fn next(&self) -> Option<clock::Instant> {
        self.series.values().filter_map(|series| series.next).min()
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
    let mut waiting: BTreeMap<(String, String), Vec<PullRequest>> = BTreeMap::new();
    for pr in watched(&state) {
        waiting.entry((pr.host.clone(), pr.repository.clone())).or_default().push(pr);
    }
    rounds.series.retain(|repository, _| waiting.contains_key(repository));
    rounds.changes.retain(|repository, _| waiting.contains_key(repository));
    let now = clock::instant();
    for (repository, prs) in waiting {
        let about = About { changes: github.changes(&prs[0]), prs: prs.iter().map(|pr| (pr.id.clone(), pr.head.clone(), pr.base.clone())).collect() };
        let due = rounds.series.get(&repository).and_then(|series| series.next).is_some_and(|next| next <= now);
        let changed = rounds.changes.get(&repository).is_some_and(|changes| *changes != about.changes);
        let asked: Vec<PullRequest> = if due || changed { prs } else {
            prs.into_iter().filter(|pr| {
                let answered = state.merge_verdicts.get(&pr.id).is_some_and(|observed| observed.head == pr.head && observed.verdict != MergeVerdict::Unknown);
                let asked = rounds.asked.get(&pr.id).filter(|(head, _)| head == &pr.head).map(|(_, base)| base == &pr.base);
                all || asked == Some(false) || (!answered && asked.is_none())
            }).collect()
        };
        if asked.is_empty() {
            continue;
        }
        let read = match due {
            true => github_reads::afresh(github.verdicts(&asked)).await,
            false => github.verdicts(&asked).await,
        };
        let verdicts = match read {
            Ok(verdicts) => verdicts,
            Err(GhFailure::RateLimited(limit)) => {
                log!("merge verdicts wait for GitHub's rate limit: {limit}");
                rounds.held = Some(limit);
                rounds.owed_all = true;
                return Ok(());
            }
            Err(reason) => asked.iter().map(|_| Err(reason.clone())).collect(),
        };
        // Whether GitHub is still working it out; a question of a series it did not answer counts too.
        let mut unknown = false;
        for (pr, verdict) in asked.iter().zip(verdicts) {
            rounds.asked.insert(pr.id.clone(), (pr.head.clone(), pr.base.clone()));
            let verdict = match verdict {
                Ok(verdict) => verdict,
                Err(GhFailure::Postponed(_)) => {
                    unknown |= due;
                    continue;
                }
                Err(reason) => {
                    log!("cannot tell whether {} can merge: {reason}", pr.id);
                    unknown |= due;
                    record(domain, pr, for_the_user(domain, github, pr, MergeVerdict::Unknown).await)?;
                    continue;
                }
            };
            let verdict = for_the_user(domain, github, pr, verdict).await;
            unknown |= verdict == MergeVerdict::Unknown;
            record(domain, pr, verdict)?;
        }
        rounds.changes.insert(repository.clone(), about.changes);
        follow(&mut rounds.series, repository, about, unknown, due);
    }
    rounds.owed_all = false;
    Ok(())
}

/// Starts, goes on with or ends the series of `repository` after a read of it.
fn follow(series: &mut BTreeMap<(String, String), Series>, repository: (String, String), about: About, unknown: bool, was_due: bool) {
    if !unknown {
        series.remove(&repository);
        return;
    }
    let now = clock::instant();
    match series.get_mut(&repository) {
        Some(series) if series.about == about => {
            if was_due {
                series.asked += 1;
                series.next = SERIES.get(series.asked).map(|wait| now + *wait);
            }
        }
        _ => {
            series.insert(repository, Series { about, asked: 0, next: Some(now + SERIES[0]) });
        }
    }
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
        let next = rounds.next().filter(|_| rounds.held.is_none());
        all = tokio::select! {
            change = changed.changed() => { if change.is_err() { return } false }
            () = clock::sleep_until(full_round) => true,
            () = clock::sleep_until(next.unwrap_or(full_round)), if next.is_some() => false,
        };
    }
}
