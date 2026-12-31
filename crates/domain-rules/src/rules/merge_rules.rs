//! Pull requests: registering and observing them, and authorizing and claiming their merges.
use super::*;

/// What registering `pr`, which another task owns, is told: the task that delivers it, by its title.
pub(crate) fn owned_by(domain: &DomainState, pr: &PullRequest) -> String {
    let owner = domain.tasks.get(&pr.task_id).map(|task| task.title.clone()).unwrap_or_default();
    format!("Pull request {}#{} belongs to the task «{owner}», which delivers it: a pull request moves to another live task only through a continuation. \
        Send the work about it to «{owner}» instead of registering it here or creating another task for it.", pr.repository, pr.number)
}

pub(crate) fn pr_head_mismatch(pr: &PullRequest, head: &str) -> String {
    format!("PR #{} is at {}, not {head}. If {head} is your latest commit, push it and present again; \
        to present the commit the PR is at, give head {} or leave head out", pr.number, pr.head, pr.head)
}

pub(crate) fn pr_not_open(number: u64) -> String {
    format!("PR #{number} is no longer open: nothing was registered. Open a new pull request for this work; Alondra adds it to this task.")
}

/// The PRs of the Task still open, whether a delivery carried them or not.
pub(crate) fn prs_left_to_merge(domain: &DomainState, task: &TaskId) -> usize {
    domain.tasks.get(task).map_or(0, |t| domain.open_prs(t).count())
}

/// The PR is the task's from now on: its first one, or one more, in any repository.
pub(crate) fn adopt_pr(domain: &mut DomainState, mut pr: PullRequest) -> Result<()> {
    pr.review = domain.task(&pr.task_id)?.review_prs.then(|| PullRequestReview { decisions: vec![] });
    let task = domain.tasks.get_mut(&pr.task_id).unwrap();
    if task.pr_id.is_none() {
        task.pr_id = Some(pr.id.clone());
    } else {
        task.later_prs.push(pr.id.clone());
    }
    domain.pull_requests.insert(pr.id.clone(), pr);
    Ok(())
}

/// The user's go-ahead to merge one presented PR head, which Alondra then merges.
pub(crate) fn authorize_merge(
    domain: &mut DomainState,
    authorization_id: &AuthorizationId,
    presentation_id: &InteractionId,
    pr_id: &PrId,
    expected_head: &str,
    method: MergeMethod,
    despite_pending_message: bool,
    u: &str,
    consent: bool,
) -> Result<TaskId> {
    let task = domain.authorize_merge_guard(authorization_id, presentation_id, pr_id, expected_head, method, despite_pending_message, domain)?;
    let (presentation, _, _) = domain.presentation(presentation_id)?;
    let despite_pending_message = despite_pending_message && domain.pending_user_message(presentation,
        &FeedbackTarget::PullRequest { pr_id: pr_id.clone(), head: expected_head.to_owned() });
    domain.merge_authorizations.update_where(|_, a| a.pr_id == *pr_id && a.is_compared(), |_, a| a.take_back(None));
    domain.merge_authorizations.insert(
        authorization_id.clone(),
        MergeAuthorization {
            id: authorization_id.clone(),
            task_id: task.clone(),
            pr_id: pr_id.clone(),
            presentation_id: presentation_id.clone(),
            head: expected_head.to_owned(),
            method,
            user_id: u.to_owned(),
            state: AcceptanceState::Stands,
            attempt: MergeAttemptState::Unclaimed,
            claimed_by: None,
            at_revision: domain.revision + 1,
            despite_pending_message, user_wrote_since: false,
        },
    );
    if let Some(r) = domain.pull_requests.get_mut(pr_id).unwrap().review.as_mut().filter(|_| consent) {
        r.decisions.push(PrDecision {
            presentation_id: presentation_id.clone(),
            head: expected_head.to_owned(),
            accepted: true,
            user_id: u.to_owned(),
            at_revision: domain.revision + 1,
        });
    }
    domain.decided(presentation_id);
    Ok(task)
}

pub(crate) fn register_pr(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, pr_id: &PrId, host: &String, repository: &String, number: &u64, sha: &String,
    base: &String, allowed_methods: &Vec<MergeMethod>, branch: &Option<String>, worktree: &Option<String>, effects: &mut Vec<DomainEffect>, created: &mut Vec<String>,
    lifecycles: &mut Lifecycles) -> Result<()> {
    let branch = &branch.clone().filter(|branch| !branch.is_empty());
    role_allows(domain, actor, task_id, RoleTool::RegisterPr)?;
    if let Some(path) = worktree {
        take_named_worktree(domain, task_id, path, branch.as_deref())?;
    }
    if !domain.assigned(actor, task_id)?.blocks.is_empty() {
        return refuse(
            "invalid_input",
            "task_id",
            "A task that blocks another reviews it and delivers a verdict, not a pull request: leave the code to the task you review, and say what to change in record_verdict, with serious_findings: how many failures you found break behaviour, lose data, or open a security or session hole (0 if none)",
        );
    }
    id(&pr_id.0)?;
    if let Some(task) = domain.tasks.get(task_id).filter(|task| task.gated()) {
        let expected = domain.expected_bases(task);
        if !expected.is_empty() && !expected.contains(base) && !domain.on_own_stack(task, &normalize_pr_host(host), repository, base) {
            return refuse("pr_base_unexpected", "base", &format!(
                "A task in stages delivers to {}: open the pull request against one of them", bases_text(&expected)));
        }
    }
    if !alondra_core::id::valid(&pr_id.0) {
        return refuse(
            "invalid_input",
            "pr_id",
            &format!(
                "pr_id \"{}\" cannot be addressed by the apps: it is {}",
                pr_id.0,
                hosted_pr_id(host, repository, *number).0
            ),
        );
    }
    canonical_pr(host, repository, *number)?;
    if pr_id.0.contains('#') && *pr_id != hosted_pr_id(host, repository, *number) {
        return refuse(
            "invalid_input",
            "pr_id",
            &format!(
                "pr_id \"{}\" names another PR than {host}/{repository}#{number}",
                pr_id.0
            ),
        );
    }
    if !host.contains('.') {
        return refuse(
            "invalid_input",
            "host",
            &format!("host \"{host}\" is not a real host: use github.com (or your GitHub Enterprise host)"),
        );
    }
    head(sha)?;
    nonempty(base)?;
    if allowed_methods.is_empty() {
        return fail("invalid_input", "Merge methods required");
    };
    let opened = OpenedPr { host: host.clone(), repository: repository.clone(), number: *number };
    domain.task(task_id)?;
    domain.tasks.get_mut(task_id).unwrap().opened_prs.remove(&opened);
    let by_alias = known_pr(domain, host, repository, *number, true).filter(|p| p.task_id == *task_id && !p.lives_at(host, repository, *number));
    let mut known = known_pr(domain, host, repository, *number, false).or(by_alias);
    if let Some(earlier) = known.filter(|p| finished_pr_of_another_task(domain, p, task_id, sha)).map(|p| p.id.clone()) {
        give_up_address(domain, &earlier, effects);
        known = None;
    }
    if let Some(p) = known {
        if p.task_id != *task_id {
            if !domain.task(&p.task_id)?.state.terminal() {
                return fail("pr_owned_by_other_task", &owned_by(domain, p));
            }
            let review = p.review.clone();
            let existing = p.id.clone();
            let taken = existing.clone();
            domain.release_pr(&existing, task_id);
            let mut adopted = PullRequest::registered(existing.clone(), task_id.clone(), host.clone(), repository.clone(),
                *number, sha.clone(), base.clone(), PrState::Open, None, allowed_methods.clone());
            let earlier = &domain.pull_requests[&existing];
            adopted.repository = earlier.repository.clone();
            adopted.aliases = earlier.aliases.clone();
            adopted.address_read_at = earlier.address_read_at;
            adopted.identity = earlier.identity.clone();
            adopted.branch = earlier.branch.clone().or_else(|| branch.clone());
            adopt_pr(domain, adopted)?;
            if review.is_some() {
                domain.pull_requests.get_mut(&taken).unwrap().review = review;
            }
            return Ok(());
        }
        if p.head == *sha
            && p.base == *base
            && p.allowed_methods == *allowed_methods
        {
            return Ok(());
        }
        if p.state != PrState::Open {
            return fail("pr_not_open", &pr_not_open(p.number));
        }
        let existing = p.id.clone();
        let corrected = domain.pull_requests.get_mut(&existing).unwrap();
        corrected.head = sha.clone();
        corrected.base = base.clone();
        corrected.allowed_methods = allowed_methods.clone();
        if corrected.branch.is_none() {
            corrected.branch = branch.clone();
        }
        return Ok(());
    };
    let pr_id = match domain.pull_requests.get(pr_id) {
        Some(earlier) if earlier.answers_to(host, repository, *number) || !earlier.is_tracked() || earlier.identity.is_unresolvable() => fresh_pr_id(domain, pr_id),
        Some(_) => return refuse(
            "invalid_input",
            "pr_id",
            &format!(
                "pr_id \"{}\" is another repository's PR: this one is {}",
                pr_id.0,
                hosted_pr_id(host, repository, *number).0
            ),
        ),
        None => pr_id.clone(),
    };
    replace_unresolvable_records(domain, task_id, host, repository, *number);
    let mut registered = PullRequest::registered(pr_id.clone(), task_id.clone(), host.clone(), repository.clone(), *number,
        sha.clone(), base.clone(), PrState::Open, None, allowed_methods.clone());
    registered.branch = branch.clone();
    adopt_pr(domain, registered)?;
    let registered = format!("{repository}#{number}");
    back_to_work_after_merge(domain, task_id, |merged, _| registered_after_merge(&registered, merged), lifecycles)?;
    created.push(pr_id.0.clone());
    Ok(())
}

pub(crate) fn note_pr_changes(domain: &mut DomainState, actor: &Actor, task_id: &TaskId) -> Result<()> {
    system(actor)?;
    let task = domain.task(task_id)?;
    let reading: Vec<_> = domain.open_prs(task).map(|pr| OpenedPr { host: pr.host.clone(), repository: pr.repository.clone(), number: pr.number }).collect();
    domain.tasks.get_mut(task_id).unwrap().opened_prs.extend(reading);
    Ok(())
}

pub(crate) fn note_pr_opened(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, host: &String, repository: &String, number: &u64) -> Result<()> {
    system(actor)?;
    let (host, repository) = (normalize_pr_host(host), normalize_pr_repository(repository));
    canonical_pr(&host, &repository, *number)?;
    let known = known_pr(domain, &host, &repository, *number, false)
        .is_some_and(|pr| pr.task_id == *task_id || pr.state == PrState::Open || !domain.tasks[&pr.task_id].state.terminal());
    if !known && !domain.task(task_id)?.state.terminal() {
        domain.tasks.get_mut(task_id).unwrap().opened_prs.insert(OpenedPr { host, repository, number: *number });
    }
    Ok(())
}

pub(crate) fn record_opened_pr(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, host: &String, repository: &String, number: &u64, sha: &String, base: &String,
    state: &PrState, merged_head: &Option<String>, allowed_methods: &Vec<MergeMethod>, effects: &mut Vec<DomainEffect>, created: &mut Vec<String>,
    lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    let opened = OpenedPr { host: host.clone(), repository: repository.clone(), number: *number };
    if !domain.task(task_id)?.opened_prs.contains(&opened) {
        return Ok(());
    }
    domain.tasks.get_mut(task_id).unwrap().opened_prs.remove(&opened);
    let mut known = known_pr(domain, host, repository, *number, false);
    if let Some(earlier) = known.filter(|pr| finished_pr_of_another_task(domain, pr, task_id, sha)).map(|pr| pr.id.clone()) {
        give_up_address(domain, &earlier, effects);
        known = None;
    }
    if let Some(pr) = known {
        if pr.task_id != *task_id {
            if pr.state != PrState::Open && domain.task(&pr.task_id)?.state.terminal() {
                return Ok(());
            }
            return fail("pr_owned_by_other_task", &owned_by(domain, pr));
        }
        let pr_id = pr.id.clone();
        apply(domain, actor, &Command::ObservePrState { pr_id: pr_id.clone(), head: sha.clone(), base: base.clone(), state: *state, merged_head: merged_head.clone() }, effects, created, lifecycles)?;
        if !allowed_methods.is_empty() {
            apply(domain, actor, &Command::ObservePrMergeMethods { pr_id, allowed_methods: allowed_methods.clone() }, effects, created, lifecycles)?;
        }
        return Ok(());
    }
    head(sha)?;
    nonempty(base)?;
    if allowed_methods.is_empty() {
        return fail("invalid_input", "Merge methods required");
    }
    let task = domain.task(task_id)?;
    let told_as_it_goes_on = domain.finished(task) && !task.final_presentation.as_ref().is_some_and(|p| domain.merged_delivery(&domain.interactions[p]));
    let id = fresh_pr_id(domain, &hosted_pr_id(host, repository, *number));
    adopt_pr(domain, PullRequest::registered(id.clone(), task_id.clone(), host.clone(), repository.clone(), *number,
        sha.clone(), base.clone(), *state, merged_head.clone(), allowed_methods.clone()))?;
    created.push(id.0.clone());
    if *state == PrState::Open {
        let opened = format!("{repository}#{number}");
        back_to_work_after_merge(domain, task_id, |merged, _| registered_after_merge(&opened, merged), lifecycles)?;
    }
    if *state == PrState::Open && !told_as_it_goes_on && domain.task(task_id)?.final_presentation.is_some() && domain.active(task_id).is_ok() {
        notify(domain, task_id, None, &opened_pr_after_delivery(repository, *number), effects)?;
    }
    Ok(())
}

pub(crate) fn authorize_merge_command(domain: &mut DomainState, actor: &Actor, authorization_id: &AuthorizationId, presentation_id: &InteractionId, pr_id: &PrId,
    expected_head: &String, method: &MergeMethod, despite_pending_message: &bool, created: &mut Vec<String>) -> Result<()> {
    match domain.merge_guard(actor, authorization_id, presentation_id, pr_id, expected_head, *method, *despite_pending_message, domain)? {
        None => {
            authorize_merge(domain, authorization_id, presentation_id, pr_id, expected_head, *method, false, Feedback::ALONDRA, false)?;
        }
        Some(u) => {
            requested_changes_refusal(domain, &domain.presentation(presentation_id)?.1.id)?;
            spec_edit_refusal(domain, &domain.presentation(presentation_id)?.1.id)?;
            authorize_merge(domain, authorization_id, presentation_id, pr_id, expected_head, *method, *despite_pending_message, &u, true)?;
            settle(domain, presentation_id, &u);
        }
    }
    created.push(authorization_id.0.clone());
    Ok(())
}

pub(crate) fn claim_merge_authorization(domain: &mut DomainState, actor: &Actor, authorization_id: &AuthorizationId, remote_head: &String, remote_base: &String,
    base_verified: &bool) -> Result<()> {
    let a = domain
        .merge_authorizations
        .get(authorization_id)
        .ok_or_else(|| DomainError::new("not_found", "Authorization missing"))?
        .clone();
    if matches!(actor, Actor::Agent { .. }) {
        return fail("forbidden", ALONDRA_MERGES);
    }
    system(actor)?;
    domain.active(&a.task_id)?;
    if a.user_id == Feedback::ALONDRA {
        requested_changes_refusal(domain, &a.task_id)?;
        spec_edit_refusal(domain, &a.task_id)?;
    }
    let (presentation, _, _) = domain.presentation(&a.presentation_id)?;
    let target = FeedbackTarget::PullRequest { pr_id: a.pr_id.clone(), head: a.head.clone() };
    let held = domain.authorized_merge_held(presentation, &a.user_id, &target);
    if held {
        return fail("pending_user_reply", "The user's reply must be resolved before merging this pull request");
    }
    if !a.holds() {
        return fail("acceptance_stale", "Authorization was invalidated");
    };
    let node_claim = matches!(a.attempt, MergeAttemptState::Claimed | MergeAttemptState::Uncertain) && a.claimed_by.is_some();
    if a.attempt != MergeAttemptState::Unclaimed && !node_claim {
        return fail(
            "delivery_uncertain",
            "Merge attempt already claimed; reconcile instead of retry",
        );
    };
    let pr = &domain.pull_requests[&a.pr_id];
    if pr.state != PrState::Open || pr.head != a.head || remote_head != &a.head {
        return fail("stale_head", "Approved and remote head differ");
    };
    if !base_verified || remote_base != &pr.base {
        return fail("stack_not_ready", "Remote base must be verified");
    };
    domain.stack_ready_for_merge(&a.pr_id)?;
    if let Some(InteractionPayload::Delivery { targets, .. }) = domain.interactions.get(&a.presentation_id).map(|i| &i.payload)
        && !domain.waived(&a.task_id, &a.presentation_id)
        && let Some(refusal) = domain.delivery_check(&a.task_id, targets).refusal(None)
    {
        return Err(refusal);
    }
    let a = domain.merge_authorizations.get_mut(authorization_id).unwrap();
    a.attempt = MergeAttemptState::Claimed;
    a.claimed_by = None;
    Ok(())
}

pub(crate) fn observe_merge_attempt(domain: &mut DomainState, actor: &Actor, authorization_id: &AuthorizationId, state: &MergeAttemptState) -> Result<()> {
    system(actor)?;
    let a = domain
        .merge_authorizations
        .get_mut(authorization_id)
        .ok_or_else(|| DomainError::new("not_found", "Authorization missing"))?;
    if !matches!(
        state,
        MergeAttemptState::Uncertain | MergeAttemptState::Failed
    ) || !matches!(
        a.attempt,
        MergeAttemptState::Claimed | MergeAttemptState::Uncertain
    ) {
        return fail("invalid_input", "Invalid merge attempt transition");
    };
    a.attempt = *state;
    Ok(())
}

pub(crate) fn observe_pr_state(domain: &mut DomainState, actor: &Actor, pr_id: &PrId, sha: &String, base: &String, state: &PrState, merged_head: &Option<String>,
    effects: &mut Vec<DomainEffect>, created: &mut Vec<String>, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    head(sha)?;
    nonempty(base)?;
    if (*state == PrState::Merged) != merged_head.is_some() {
        return fail(
            "invalid_input",
            "Merged observation requires exact merged head",
        );
    };
    if let Some(h) = merged_head {
        head(h)?;
    }
    let p = domain
        .pull_requests
        .get(pr_id)
        .ok_or_else(|| DomainError::new("not_found", "PR missing"))?;
    if p.state == PrState::Merged
        && (*state != PrState::Merged || p.merged_head != *merged_head)
    {
        return fail(
            "invalid_input",
            "Confirmed merge cannot be undone by observation",
        );
    };
    let task = p.task_id.clone();
    let newly_merged = p.state != PrState::Merged && *state == PrState::Merged;
    let newly_closed = p.state == PrState::Open && *state == PrState::Closed;
    let number = p.number;
    let staged = domain.tasks.get(&task).is_some_and(Task::gated);
    let retargeted = p.base != *base && !domain.follows_the_merge_below(p, &p.base, base);
            let (changed, base_moved) = (p.head != *sha, retargeted && staged);
    let announced = branch_refresh_rules::observed(domain, pr_id, sha, *state);
    if (changed && !announced) || base_moved {
        domain.invalidate(&task);
    }
    if retargeted {
        domain.merge_authorizations.update_where(|_, a| a.pr_id == *pr_id && a.is_compared(), |_, a| a.take_back(Some(MergeLapse::NewBase)));
    }
    let p = domain.pull_requests.get_mut(pr_id).unwrap();
    p.head = sha.clone();
    p.base = base.clone();
    p.state = *state;
    p.merged_head = merged_head.clone();
    if *state != PrState::Open && domain.open_pr_of(&task).is_none()
        && let Some(t) = domain.tasks.get_mut(&task).filter(|t| matches!(t.open_pr, Some(OpenPrPending::Close { .. })))
    {
        t.open_pr = None;
    }
    if *state == PrState::Merged {
        domain.merge_authorizations.update_where(
            |_, a| a.pr_id == *pr_id && Some(&a.head) == merged_head.as_ref() && a.can_stand_again(),
            |_, a| a.state = AcceptanceState::Merged,
        );
        domain.merge_authorizations.update_where(
            |_, a| {
                a.pr_id == *pr_id
                    && Some(&a.head) == merged_head.as_ref()
                    && matches!(a.attempt, MergeAttemptState::Claimed | MergeAttemptState::Uncertain)
            },
            |_, a| a.attempt = MergeAttemptState::Confirmed,
        );
    }
    let discarded = newly_closed && domain.active(&task).is_ok() && domain.task(&task).is_ok_and(|t| discarded(domain, t));
    if discarded {
        domain.cancel(&task, effects, lifecycles)?;
    }
    // A merge that finishes the Task is told by the cleanup request alone.
    let closing = domain.task(&task).is_ok_and(|t| domain.finished(t) && domain.wraps_up(t));
    if newly_closed && !discarded && domain.active(&task).is_ok() {
        end_round_of_closed_pr(domain, &task, pr_id, lifecycles)?;
    }
    if (newly_merged || newly_closed) && !discarded && domain.active(&task).is_ok() && !closing {
        let left = prs_left_to_merge(domain, &task);
        let notice = if newly_merged { merged_notice(number, left) } else { closed_notice(number, left) };
        notify(domain, &task, None, &notice, effects)?;
    }
    if *state != PrState::Open && !discarded {
        review_merged_work(domain, &task, effects, created, lifecycles)?;
        back_to_work_after_merge(domain, &task, merged_review_unseen, lifecycles)?;
    }
    Ok(())
}

pub(crate) fn observe_merge_verdict(domain: &mut DomainState, actor: &Actor, pr_id: &PrId, sha: &String, verdict: &alondra_domain_model::MergeVerdict) -> Result<()> {
    system(actor)?;
    head(sha)?;
    let p = domain
        .pull_requests
        .get(pr_id)
        .ok_or_else(|| DomainError::new("not_found", "PR missing"))?;
    if p.state != PrState::Open || &p.head != sha {
        return fail("stale_head", "The verdict is about another head");
    }
    domain.merge_verdicts.insert(pr_id.clone(), ObservedVerdict { head: sha.clone(), verdict: verdict.clone() });
    Ok(())
}

pub(crate) fn observe_pr_checks(domain: &mut DomainState, actor: &Actor, pr_id: &PrId, sha: &String, run: &alondra_domain_model::ChecksRun) -> Result<()> {
    system(actor)?;
    head(sha)?;
    let p = domain.pull_requests.get(pr_id).ok_or_else(|| DomainError::new("not_found", "PR missing"))?;
    if p.state != PrState::Open || &p.head != sha {
        return fail("stale_head", "The checks are about another head");
    }
    domain.observe_checks(pr_id, sha, run);
    Ok(())
}

pub(crate) fn observe_pr_merge_methods(domain: &mut DomainState, actor: &Actor, pr_id: &PrId, allowed_methods: &Vec<MergeMethod>) -> Result<()> {
    system(actor)?;
    if allowed_methods.is_empty() {
        return fail("invalid_input", "Merge methods required");
    };
    let p = domain
        .pull_requests
        .get_mut(pr_id)
        .ok_or_else(|| DomainError::new("not_found", "PR missing"))?;
    p.allowed_methods = allowed_methods.clone();
    Ok(())
}

pub(crate) fn publish_stack_readiness(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, presentation_id: &InteractionId, pr_id: &PrId, sha: &String,
    ready: &bool) -> Result<()> {
    domain.assigned(actor, task_id)?;
    let (_, t, targets) = domain.presentation(presentation_id)?;
    if &t.id != task_id
        || !targets.contains(&DeliveryTarget::PullRequest {
            pr_id: pr_id.clone(),
            head: sha.clone(),
        })
    {
        return fail(
            "stack_not_ready",
            "Stack must identify this Task's current PR delivery",
        );
    };
    domain.stack_readiness.insert(
        task_id.clone(),
        StackReadiness {
            task_id: task_id.clone(),
            presentation_id: presentation_id.clone(),
            pr_id: pr_id.clone(),
            head: sha.clone(),
            ready: *ready,
        },
    );
    Ok(())
}

pub(crate) fn set_merge_method(domain: &mut DomainState, actor: &Actor, method: &MergeMethod) -> Result<()> {
    domain.merge_method_guard(actor, *method)?;
    domain.merge_method = *method;
    Ok(())
}

pub(crate) fn set_branch_update(domain: &mut DomainState, actor: &Actor, update: &BranchUpdate) -> Result<()> {
    domain.branch_update_guard(actor, *update)?;
    domain.branch_update = *update;
    Ok(())
}
