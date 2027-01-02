//! Results, their acceptance and feedback, documents and the checklist of a plan.
use super::*;

pub(crate) fn delivery_withdrawn_behind_document(title: &str) -> String {
    format!("The document “{title}” has a newer revision than the one your final delivery carries, so that delivery \
was withdrawn and the task is in progress again. Check the new revision, then present your result again with it.")
}

pub(crate) fn delivery_withdrawn() -> String {
    "Your final delivery was withdrawn, so the task is in progress again. When the work is ready, present your \
result again.".into()
}

pub(crate) fn prs_missing_from_delivery(prs: &[&PullRequest]) -> String {
    let names = prs.iter().map(|pr| format!("{}#{}", pr.repository, pr.number)).collect::<Vec<_>>().join(", ");
    format!("{names} open in this task: a text result cannot be merged. Present them in the final delivery with targets [{{\"kind\":\"pull_request\"}}], which takes every open PR of the task: the user reviews and merges each on its own card")
}

pub(crate) fn opened_pr_unread(pr: &OpenedPr) -> String {
    format!("Alondra is still reading {}#{} from GitHub, a PR of this task: nothing was presented. Send the same result again in a moment", pr.repository, pr.number)
}

pub(crate) fn opened_pr_after_delivery(repository: &str, number: u64) -> String {
    format!("{repository}#{number} is now part of this task. Your last delivery does not carry it: present the final result again with targets [{{\"kind\":\"pull_request\"}}], which takes every open PR of the task.")
}

/// An open PR can be reviewed before declared work after its merge is proved. Every mark
/// still needs evidence; omitted points remain in the approved plan until a later delivery.
pub(crate) fn checklist_marks_cover_the_plan(domain: &DomainState, task_id: &TaskId, is_final: bool, marks: &[ChecklistMark], attachments: &[AttachmentRef], targets: &[DeliveryTarget]) -> Result<()> {
    let plan = domain.checklists.get(task_id);
    if marks.is_empty() && (!is_final || plan.is_none()) {
        return Ok(());
    }
    if !is_final {
        return refuse("checklist_not_final", "checklist", "only the final delivery marks the plan's points done: leave checklist out of this result");
    }
    let Some(plan) = plan else {
        return refuse("checklist_without_plan", "checklist", "this task has no approved plan: leave checklist out");
    };
    let kinds = EvidenceKind::listed();
    let mut marked = BTreeSet::new();
    for mark in marks {
        let point = &mark.item;
        if !plan.items.iter().any(|item| item.id == *point) {
            return refuse("checklist_unknown_item", "checklist", &format!("point {point} is not in the approved plan (points 1–{})", plan.items.len()));
        }
        if !marked.insert(point.as_str()) {
            return refuse("checklist_unknown_item", "checklist", &format!("point {point} is marked twice: mark each point once, with all its evidence"));
        }
        if mark.evidence.iter().all(|e| e.value.trim().is_empty()) {
            return refuse("checklist_without_evidence", "checklist", &format!("point {point} has no evidence: add at least one ({kinds})"));
        }
        if mark.evidence.len() > EVIDENCE_MAX_PER_ITEM {
            return refuse("invalid_input", "checklist", &format!("point {point} has more than {EVIDENCE_MAX_PER_ITEM} pieces of evidence: keep the ones that prove it"));
        }
        for evidence in &mark.evidence {
            let value = evidence.value.trim();
            if value.is_empty() || value.chars().count() > EVIDENCE_MAX_TEXT || evidence.detail.as_ref().is_some_and(|d| d.chars().count() > EVIDENCE_MAX_TEXT) {
                return refuse("invalid_input", "checklist", &format!("point {point}: every piece of evidence has a value, and value and detail are at most {EVIDENCE_MAX_TEXT} characters"));
            }
            match evidence.kind {
                EvidenceKind::Commit if !is_commit_sha(value) => {
                    return refuse("invalid_input", "checklist", &format!("point {point}: {value} is not a commit sha: cite the commit by its sha"));
                }
                EvidenceKind::Screenshot if !attachments.iter().any(|a| a.id == value) => {
                    return refuse("evidence_unknown_attachment", "checklist", &format!("point {point}: screenshot {value} is not one of this result's attachments: attach it and cite its id"));
                }
                EvidenceKind::Pr if !domain.task(task_id)?.pr_ids().any(|pr| pr.0 == value) => {
                    return refuse("evidence_unknown_pr", "checklist", &format!("point {point}: {value} is not this task's registered PR: cite its pr_id"));
                }
                EvidenceKind::Scenario if !task_scenario(domain, task_id, value) => {
                    return refuse("evidence_unknown_scenario", "checklist", &format!("point {point}: {value} is not a scenario of this task's specs: cite it as <spec>/<scenario>, or in a project Probata reads as <component>/<rule>, the name spec_run prints"));
                }
                _ => {}
            }
        }
    }
    let missing: Vec<String> = plan.items.iter()
        .filter(|item| !marked.contains(item.id.as_str()))
        .map(|item| format!("{} “{}”", item.id, item.text))
        .collect();
    let task = domain.task(task_id)?;
    let after_merge = task.wrap_up.post_merge_work.is_some() && targets.iter().any(|target| match target {
        DeliveryTarget::PullRequest { pr_id, .. } => domain.pull_requests.get(pr_id).is_some_and(|pr| pr.task_id == *task_id && pr.state == PrState::Open),
        _ => false,
    });
    let later_prs = !domain.left_out_prs(task_id, targets).is_empty();
    if !missing.is_empty() && !after_merge && !later_prs {
        return refuse("checklist_incomplete", "checklist", &format!(
            "the approved plan has {} points and these are not marked done: {}. Finish them and add each to checklist with its evidence ({kinds}). For work that follows an open PR's merge, declare post_merge_work with reason first, then present that PR with only the completed points in checklist; omitted points remain pending. To deliver only the lower pull requests of a stack, name them by their commit in targets: the points left to the ones above remain pending too. After the merge, present every point with evidence before ending post_merge_work or calling cleanup_done; once the user accepted and Alondra merged, a point that will not be done goes in cleanup_done's not_done with its reason, and the user decides. Before that, if a point no longer applies, send a revised plan with ExitPlanMode; once the user approves it, it replaces this checklist",
            plan.items.len(), missing.join(", ")));
    }
    Ok(())
}

/// R12: a delivery shows the current head of its own Task's registered PR.
pub(crate) fn current_pr_targets(domain: &DomainState, task: &TaskId, targets: &[DeliveryTarget], is_final: bool) -> Result<()> {
    for target in targets {
        let DeliveryTarget::PullRequest { pr_id, head } = target else { continue };
        let Some(pr) = domain.pull_requests.get(pr_id) else {
            return refuse("pr_mismatch", "targets.pr_id", &format!("PR {pr_id} is not registered: call register_pr first"));
        };
        if &pr.task_id != task {
            return refuse("pr_mismatch", "targets.pr_id", &format!("PR {pr_id} belongs to another Task: present only your own Task's PR"));
        }
        if pr.state == PrState::Closed {
            let mut error = DomainError::new("pr_not_open", format!("targets.pr_id: PR {}#{} is closed: deliver the work's open PRs, or a text result for work already finished", pr.repository, pr.number));
            error.subject = Some("targets.pr_id".into());
            return Err(error.breaking(Some(if is_final { CardType::Result } else { CardType::Progress }), ContractRule::PrNotOpen));
        }
        if &pr.head != head {
            return refuse("pr_mismatch", "targets.head", &pr_head_mismatch(pr, head));
        }
    }
    Ok(())
}

pub(crate) fn marked_every_point(domain: &DomainState, task: &Task, checklist: &Checklist) -> bool {
    let Some(marks) = task.final_presentation.as_ref().and_then(|p| domain.checklist_marks.get(p)) else { return false };
    checklist.items.iter().all(|item| marks.iter().any(|mark| mark.item == item.id))
}

/// A message the user sends after merging never takes the merge back: every authorization
/// the user gave stands, with the acceptance of its delivery, and the node still gets the
/// message. What only Alondra decided is decided again.
pub(crate) fn invalidate_keeping_user_merges(domain: &mut DomainState, task: &TaskId, invalidate: impl FnOnce(&mut DomainState)) {
    let kept: Vec<(AuthorizationId, InteractionId)> = domain.merge_authorizations.values()
        .filter(|a| &a.task_id == task && a.stands() && a.user_id != Feedback::ALONDRA)
        .map(|a| (a.id.clone(), a.presentation_id.clone())).collect();
    let accepted: Vec<(InteractionId, bool)> = kept.iter().filter_map(|(_, presentation)| match &domain.interactions.get(presentation)?.payload {
        InteractionPayload::Delivery { acceptance: Some(a), .. } => Some((presentation.clone(), a.valid)),
        _ => None,
    }).collect();
    invalidate(domain);
    for (id, _) in &kept {
        domain.merge_authorizations.get_mut(id).expect("kept from the map").state = AcceptanceState::Stands;
    }
    for (presentation, valid) in accepted {
        if let Some(InteractionPayload::Delivery { acceptance: Some(a), .. }) = domain.interactions.get_mut(&presentation).map(|p| &mut p.payload) {
            a.valid = valid;
        }
    }
}

pub(crate) fn invalidate_feedback(domain: &mut DomainState, task: &TaskId, target: &FeedbackTarget) {
    let FeedbackTarget::PullRequest { pr_id, .. } = target else {
        domain.invalidate(task);
        return;
    };
    if let Some(presentation) = domain.tasks[task].final_presentation.clone() {
        domain.decided(&presentation);
        if let InteractionPayload::Delivery { acceptance: Some(acceptance), .. } = &mut domain.interactions.get_mut(&presentation).unwrap().payload {
            acceptance.valid = false;
        }
    }
    domain.merge_authorizations.update_where(
        |_, authorization| &authorization.task_id == task && &authorization.pr_id == pr_id && authorization.stands(),
        |_, authorization| authorization.state = AcceptanceState::ENDED,
    );
    if let Some(readiness) = domain.stack_readiness.get_mut(task).filter(|readiness| &readiness.pr_id == pr_id) {
        readiness.ready = false;
    }
}

/// Every PR the task presented to the user was closed without merging, wherever it was closed,
/// before the user accepted the delivery, and none is open or being read: nothing is left to
/// review, so the task is cancelled. An accepted delivery whose PR was closed settles instead.
pub(crate) fn discarded(domain: &DomainState, t: &Task) -> bool {
    let Some(p) = t.final_presentation.as_ref().and_then(|id| domain.interactions.get(id)) else { return false };
    let InteractionPayload::Delivery { targets, .. } = &p.payload else { return false };
    !domain.accepted(p)
        && targets.iter().any(|target| matches!(target, DeliveryTarget::PullRequest { .. }))
        && t.opened_prs.is_empty()
        && domain.task_prs(t).all(|pr| pr.state == PrState::Closed)
}

/// An invalid acceptance the user did not withdraw: no feedback on that
/// delivery and no document rejection on its Task after it was given.
pub(crate) fn superseded(domain: &DomainState, p: &Interaction) -> Option<SupersededAcceptance> {
    let (
        Scope::Task { task_id },
        InteractionPayload::Delivery {
            acceptance: Some(a),
            feedback,
            ..
        },
    ) = (&p.scope, &p.payload)
    else {
        return None;
    };
    let withdrawn = feedback.iter().any(|f| f.at_revision > a.at_revision)
        || domain.document_reviews.iter().any(|r| {
            &r.task_id == task_id
                && r.decisions
                    .iter()
                    .any(|d| !d.accepted && d.at_revision > a.at_revision)
        });
    (!a.valid && !withdrawn).then(|| SupersededAcceptance {
        task_id: task_id.clone(),
        presentation_id: p.id.clone(),
        user_id: a.user_id.clone(),
        accepted_at: a.at_revision,
    })
}

/// D04: a package is accepted only when every piece carries its own current
/// decision. A merge authorization covers its PR and the presentation text;
/// a document approval covers only that revision; feedback dates both out.
pub(crate) fn covered(domain: &DomainState, presentation: &InteractionId) -> bool {
    let Some(p) = domain.interactions.get(presentation) else {
        return false;
    };
    let (Scope::Task { task_id }, InteractionPayload::Delivery { targets, feedback, .. }) =
        (&p.scope, &p.payload)
    else {
        return false;
    };
    let after = feedback.iter().map(|f| f.at_revision).max().unwrap_or(0);
    let mut text_covered = !targets
        .iter()
        .any(|t| matches!(t, DeliveryTarget::Text { .. }));
    for target in targets {
        match target {
            DeliveryTarget::Text { .. } => {}
            DeliveryTarget::DocumentRevision {
                document_id,
                revision_id,
            } => {
                let decided = domain
                    .document_reviews
                    .iter()
                    .find(|r| &r.task_id == task_id && &r.document_id == document_id)
                    .and_then(|r| r.decisions.last())
                    .is_some_and(|d| {
                        d.accepted
                            && &d.revision_id == revision_id
                            && d.presentation_id.as_ref() == Some(presentation)
                            && d.at_revision > after
                    });
                if !decided {
                    return false;
                }
            }
            DeliveryTarget::PullRequest { pr_id, head } => {
                let authorized = domain.merge_authorizations.values().any(|a| {
                    a.holds()
                        && &a.presentation_id == presentation
                        && &a.pr_id == pr_id
                        && &a.head == head
                });
                if !authorized {
                    return false;
                }
                text_covered = true;
            }
        }
    }
    text_covered
}

pub(crate) fn settle(domain: &mut DomainState, presentation: &InteractionId, u: &str) {
    if covered(domain, presentation) {
        record_acceptance(domain, presentation, u);
    }
}

/// The request building the plan this delivery proposed, once the user approved it.
pub(crate) fn approved_plan_build(domain: &DomainState, presentation_id: &InteractionId) -> Option<RequestId> {
    let build = guards::implementation_request(presentation_id);
    domain.request_plans.get(&build).filter(|approved| approved.presentation_id == *presentation_id).map(|_| build)
}

/// An approved plan is read-only: its build is already under way, so the user's word on it never
/// sends its node back to rewrite it. Changes become a new request; a reply or a question reaches
/// the orchestrator as a message about the build, which goes on.
#[allow(clippy::too_many_arguments)]
pub(crate) fn feedback_on_approved_plan(domain: &mut DomainState, actor: &Actor, presentation_id: &InteractionId, build: RequestId, body: &str,
    instruction: Instruction, effects: &mut Vec<DomainEffect>, created: &mut Vec<String>, lifecycles: &mut Lifecycles) -> Result<()> {
    let plan = &domain.interactions[presentation_id];
    let reference = CardReference {
        interaction_id: presentation_id.clone(), title: plan.card.effective_title().to_owned(), scope: plan.scope.clone(),
        task_ids: domain.tasks.values().filter(|t| t.request_id == build).map(|t| t.id.clone()).collect(),
        request_id: Some(build.clone()),
    };
    let request_id = RequestId(format!("{}-feedback-{}", presentation_id.0, domain.revision + 1));
    let auto_merge = domain.requests.get(&build).is_some_and(|r| r.auto_merge);
    apply(domain, actor, &Command::CreateRequest {
        request_id: request_id.clone(), body: body.to_owned(), auto_merge, maintenance: false,
        message: instruction != Instruction::Changes,
    }, effects, created, lifecycles)?;
    domain.requests.get_mut(&request_id).unwrap().reply_to = Some(reference);
    Ok(())
}

pub(crate) fn document_decision(
    domain: &mut DomainState,
    task: &TaskId,
    doc: &DocumentId,
    rev: &DocumentRevisionId,
    presentation: Option<InteractionId>,
    accepted: bool,
    u: &str,
) -> Result<()> {
    let r = domain
        .document_reviews
        .iter_mut()
        .find(|r| &r.task_id == task && &r.document_id == doc)
        .ok_or_else(|| DomainError::new("not_found", "Document review missing"))?;
    r.decisions.push(DocumentDecision {
        revision_id: rev.clone(),
        presentation_id: presentation,
        accepted,
        user_id: u.into(),
        at_revision: domain.revision + 1,
    });
    Ok(())
}

pub(crate) fn accept(domain: &mut DomainState, presentation: &InteractionId, u: &str) -> Result<()> {
    domain.acceptance_guard(presentation)?;
    let (_, t, targets) = domain.presentation(presentation)?;
    let task = t.id.clone();
    let targets = targets.clone();
    for target in targets {
        if let DeliveryTarget::DocumentRevision {
            document_id,
            revision_id,
        } = target
        {
            document_decision(domain, 
                &task,
                &document_id,
                &revision_id,
                Some(presentation.clone()),
                true,
                u,
            )?;
        }
    }
    record_acceptance(domain, presentation, u);
    Ok(())
}

pub(crate) fn record_acceptance(domain: &mut DomainState, presentation: &InteractionId, u: &str) {
    let p = domain.interactions.get_mut(presentation).unwrap();
    if let InteractionPayload::Delivery { acceptance, .. } = &mut p.payload {
        *acceptance = Some(Acceptance {
            user_id: u.into(),
            at_revision: domain.revision + 1,
            valid: true,
        });
    }
    p.revision = domain.revision + 1;
}

/// A plan states its scope as Markdown checklist lines, so its final delivery can be held to it.
pub(crate) fn plan_checklist(plan: &str) -> Result<()> {
    match plan_checklist_problem(plan) {
        Some((code, fix)) => refuse(code, "plan", &fix),
        None => Ok(()),
    }
}

pub(crate) fn record_verdict(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, presentation_id: &InteractionId, verdict: &Verdict,
    effects: &mut Vec<DomainEffect>) -> Result<()> {
    role_allows(domain, actor, task_id, RoleTool::RecordVerdict)?;
    let t = domain.assigned(actor, task_id)?;
    if t.final_presentation.as_ref() != Some(presentation_id) {
        return fail("acceptance_stale", "The verdict is for a delivery that is no longer the final one");
    }
    if !domain.reviewing(t) {
        return refuse("invalid_input", "verdict", "Only a task that blocks another open task gives a verdict");
    }
    if let Some(recorded) = &t.verdict {
        let same = match (recorded, verdict) {
            (Verdict::Approved { .. }, Verdict::Approved { .. }) => true,
            (Verdict::ChangesRequested { .. }, Verdict::ChangesRequested { .. }) => true,
            (Verdict::Approved { open_issues, .. }, Verdict::ChangesRequested { .. }) => *open_issues,
            _ => false,
        };
        if same {
            return Ok(());
        }
        return refuse("invalid_input", "verdict", "A verdict is already recorded for this result: present your result again to change it");
    }
    let reviewed_at = domain.interaction(presentation_id)?.order;
    let blocked: Vec<TaskId> = t.blocks.iter().filter(|b| domain.tasks.get(*b).is_some_and(|b| !b.over())).cloned().collect();
    for blocked_id in &blocked {
        let delivered = domain.task(blocked_id)?.final_presentation.as_ref().and_then(|id| domain.interactions.get(id));
        if delivered.is_some_and(|delivery| delivery.order > reviewed_at) {
            return refuse(
                "acceptance_stale",
                "verdict",
                "The task you review delivered again after your result: review its new delivery, present your result again and then give the verdict",
            );
        }
    }
    let capped = blocked.iter().any(|b| domain.tasks[b].review_rounds >= MAX_REVIEW_ROUNDS);
    let verdict = match verdict {
        Verdict::ChangesRequested { text, serious_findings } => {
            nonempty(text)?;
            let Some(serious_findings) = *serious_findings else {
                return refuse(
                    "invalid_input",
                    "serious_findings",
                    "Say how many of the failures you found are serious (broken behaviour, lost data, or a security or session hole), 0 if none",
                );
            };
            if capped {
                Verdict::Approved { summary: text.clone(), open_issues: true, serious_findings }
            } else {
                verdict.clone()
            }
        }
        Verdict::Approved { .. } => verdict.clone(),
    };
    match &verdict {
        Verdict::ChangesRequested { text, .. } => {
            for blocked_id in &blocked {
                let Some(delivery) = domain.task(blocked_id)?.final_presentation.clone() else {
                    return refuse("invalid_input", "verdict", "The blocked task has delivered nothing to send back");
                };
                let already_sent_back = domain.handed_back(&domain.interactions[&delivery]).is_some();
                domain.invalidate(blocked_id);
                let revision = domain.revision + 1;
                let p = domain.interactions.get_mut(&delivery).unwrap();
                if let InteractionPayload::Delivery { feedback, .. } = &mut p.payload {
                    feedback.push(Feedback {
                        target: FeedbackTarget::Delivery,
                        reply_window_start: None,
                        attachments: vec![],
                        user_id: Feedback::ALONDRA.to_owned(),
                        body: text.clone(),
                        at_revision: revision,
                        instruction: Instruction::Changes,
                        merge_failure: None,
                    });
                }
                p.revision = revision;
                if !already_sent_back {
                    domain.tasks.get_mut(blocked_id).unwrap().review_rounds += 1;
                }
                notify(domain, blocked_id, Some(delivery), &Instruction::Changes.message(text), effects)?;
            }
            domain.tasks.get_mut(task_id).unwrap().verdict = Some(verdict);
        }
        Verdict::Approved { .. } => {
            domain.tasks.get_mut(task_id).unwrap().verdict = Some(verdict);
            record_acceptance(domain, presentation_id, Feedback::ALONDRA);
        }
    }
    Ok(())
}

pub(crate) fn create_document(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, document_id: &DocumentId, title: &String, revision_id: &DocumentRevisionId,
    content_digest: &String, content_reference: &String, role: &String, created: &mut Vec<String>) -> Result<()> {
    domain.assigned(actor, task_id)?;
    id(&document_id.0)?;
    id(&revision_id.0)?;
    nonempty(title)?;
    nonempty(role)?;
    digest(content_digest)?;
    nonempty(content_reference)?;
    if domain.documents.contains_key(document_id)
        || domain.document_revisions.contains_key(revision_id)
    {
        return fail("invalid_input", "Document or revision already exists");
    };
    domain.documents.insert(
        document_id.clone(),
        Document {
            id: document_id.clone(),
            title: title.clone(),
            current_revision: revision_id.clone(),
        },
    );
    domain.document_revisions.insert(
        revision_id.clone(),
        DocumentRevision {
            id: revision_id.clone(),
            document_id: document_id.clone(),
            number: 1,
            content_digest: content_digest.clone(),
            content_reference: content_reference.clone(),
        },
    );
    domain.tasks
        .get_mut(task_id)
        .unwrap()
        .documents
        .insert(document_id.clone(), role.clone());
    domain.document_reviews.push(DocumentReview {
        task_id: task_id.clone(),
        document_id: document_id.clone(),
        decisions: vec![],
    });
    created.extend([document_id.0.clone(), revision_id.0.clone()]);
    Ok(())
}

pub(crate) fn link_task_document(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, document_id: &DocumentId, role: &String) -> Result<()> {
    // A document can be shared across Tasks. Only a manager may grant
    // that cross-Task link; knowing a document ID is not authority.
    domain.active(task_id)?;
    domain.manager(actor)?;
    nonempty(role)?;
    if !domain.documents.contains_key(document_id) {
        return fail("not_found", "Document missing");
    };
    domain.tasks
        .get_mut(task_id)
        .unwrap()
        .documents
        .insert(document_id.clone(), role.clone());
    if !domain
        .document_reviews
        .iter()
        .any(|r| &r.task_id == task_id && &r.document_id == document_id)
    {
        domain.document_reviews.push(DocumentReview {
            task_id: task_id.clone(),
            document_id: document_id.clone(),
            decisions: vec![],
        });
    }
    Ok(())
}

pub(crate) fn revise_document(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, document_id: &DocumentId, revision_id: &DocumentRevisionId,
    content_digest: &String, content_reference: &String, created: &mut Vec<String>) -> Result<()> {
    domain.assigned(actor, task_id)?;
    if !domain.task(task_id)?.documents.contains_key(document_id) {
        return fail("forbidden", "Document not linked to Task");
    };
    id(&revision_id.0)?;
    digest(content_digest)?;
    nonempty(content_reference)?;
    if domain.document_revisions.contains_key(revision_id) {
        return fail("invalid_input", "Revision is immutable");
    };
    let doc = domain
        .documents
        .get(document_id)
        .ok_or_else(|| DomainError::new("not_found", "Document missing"))?;
    let number = domain.document_revisions[&doc.current_revision]
        .number
        .checked_add(1)
        .filter(|n| *n <= MAX_REVISION)
        .ok_or_else(|| DomainError::new("invalid_input", "Revision overflow"))?;
    domain.document_revisions.insert(
        revision_id.clone(),
        DocumentRevision {
            id: revision_id.clone(),
            document_id: document_id.clone(),
            number,
            content_digest: content_digest.clone(),
            content_reference: content_reference.clone(),
        },
    );
    domain.documents
        .get_mut(document_id)
        .unwrap()
        .current_revision = revision_id.clone();
    let affected: Vec<_> = domain
        .tasks
        .values()
        .filter(|t| t.documents.contains_key(document_id))
        .map(|t| t.id.clone())
        .collect();
    for t in affected {
        domain.invalidate(&t);
    }
    created.push(revision_id.0.clone());
    Ok(())
}

pub(crate) fn decide_document_review(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, document_id: &DocumentId, revision_id: &DocumentRevisionId,
    accepted: &bool, effects: &mut Vec<DomainEffect>) -> Result<()> {
    let u = user(actor)?;
    domain.active(task_id)?;
    if !domain.task(task_id)?.documents.contains_key(document_id) {
        return fail("forbidden", "Document not linked to Task");
    };
    if !domain
        .documents
        .get(document_id)
        .is_some_and(|d| &d.current_revision == revision_id)
    {
        return fail("acceptance_stale", "Document revision changed");
    };
    let presentation = domain.task(task_id)?.final_presentation.clone().filter(|id| {
        domain.presentation(id).is_ok_and(|(_, _, targets)| {
            targets.contains(&DeliveryTarget::DocumentRevision {
                document_id: document_id.clone(),
                revision_id: revision_id.clone(),
            })
        })
    });
    document_decision(domain, task_id, document_id, revision_id, presentation.clone(), *accepted, &u)?;
    if !accepted {
        domain.invalidate(task_id);
    } else if let Some(presentation) = &presentation {
        domain.decided(presentation);
        settle(domain, presentation, &u);
    }
    notify(domain, 
        task_id,
        None,
        if *accepted {
            "The user accepted the document."
        } else {
            "The user requested changes to the document."
        },
        effects,
    )?;
    Ok(())
}

pub(crate) fn link_interaction_subject(domain: &mut DomainState, actor: &Actor, interaction_id: &InteractionId, subject: &InteractionSubject) -> Result<()> {
    let i = domain.interaction(interaction_id)?;
    let Scope::Task { task_id } = &i.scope else {
        return fail("invalid_input", "Subject link requires Task scope");
    };
    domain.assigned(actor, task_id)?;
    let subject = &match subject {
        InteractionSubject::PullRequest { pr_id } => InteractionSubject::PullRequest { pr_id: domain.surviving_pr(pr_id).clone() },
        other => other.clone(),
    };
    if !matches!((&i.author,actor),(Author::Agent{agent_id:a},Actor::Agent{agent_id:b}) if a==b)
    {
        return fail(
            "forbidden",
            "Only the Interaction author can link its subject",
        );
    };
    domain.subject(task_id, subject)?;
    if let Some(existing) = &i.subject {
        if existing != subject {
            return fail("subject_already_linked", "Interaction subject is immutable");
        }
        return Ok(());
    }
    let i = domain.interactions.get_mut(interaction_id).unwrap();
    i.subject = Some(subject.clone());
    i.revision = domain.revision + 1;
    Ok(())
}

pub(crate) fn present_result(domain: &mut DomainState, actor: &Actor, attachments: &Vec<AttachmentRef>, task_id: &TaskId, interaction_id: &InteractionId, body: &String,
    targets: &Vec<DeliveryTarget>, is_final: &bool, nothing_to_review: &bool, checklist: &Vec<ChecklistMark>, card: &CardSpec, effects: &mut Vec<DomainEffect>,
    created: &mut Vec<String>, lifecycles: &mut Lifecycles) -> Result<()> {
    domain.assigned(actor, task_id)?;
    if domain.interactions.contains_key(interaction_id) {
        return refuse("invalid_input", "interaction_id", &format!(
            "Nothing was presented: the interaction_id {} already names a card Alondra stored, withdrawn or not, and a stored card is never presented again. \
             Present the result again with an interaction_id you have not used.", interaction_id.0));
    }
    if targets.iter().any(|target| matches!(target, DeliveryTarget::PullRequest { .. })) {
        role_allows(domain, actor, task_id, RoleTool::PresentPullRequest)?;
    }
    let targets = &domain.with_open_prs(task_id, targets);
    domain.node_has_run(task_id, lifecycles)?;
    if *is_final {
        withdraw_undone_question(domain, task_id);
    }
    if *nothing_to_review && !domain.task(task_id)?.pending_user_inputs.is_empty() {
        return fail("pending_user_message", "A user message requires a visible final result that addresses it or explains why the work cannot be done");
    }
    if *is_final && !domain.task(task_id)?.pending_user_inputs.is_empty()
        && domain.lifecycle(lifecycles, task_id)?.pending_inputs().iter()
            .any(|input| domain.tasks[task_id].pending_user_inputs.contains(input.as_str()))
    {
        return fail("pending_user_message", "Read the pending user messages before delivering; the final result must address them or explain why the work cannot be done");
    }
    if *nothing_to_review && (!*is_final || targets.iter().any(|t| !matches!(t, DeliveryTarget::Text { .. }))) {
        return refuse("invalid_input", "nothing_to_review",
            "nothing_to_review is only for a final delivery without a pull request or document: it closes the task without a card");
    }
    current_pr_targets(domain, task_id, targets, *is_final)?;
    if *is_final && card.plan.is_none() {
        domain.cited_pr_targets(task_id, body, targets, card)?;
    }
    domain.targets(task_id, targets)?;
    if let Some(summary) = &card.summary {
        check_summary(summary)?;
    }
    own_decisions_of_delivery(domain, task_id, card.own_decisions.as_deref())?;
            let mut card = card.clone();
            let compared = standing_acceptance::compare_delivery(domain, task_id, targets, &mut card, *is_final)?;
    let task = domain.task(task_id)?;
    if let Some(opened) = task.opened_prs.first() {
        return refuse("pr_being_read", "targets", &opened_pr_unread(opened));
    }
    let validation = is_final.then(|| (domain.delivery_check(task_id, targets), Deliverer::of(task)));
    if let Some((check, who)) = validation.as_ref().filter(|(check, _)| !check.of_round())
        && let Some(refusal) = check.refusal_to(*who) {
        return Err(refusal);
    }
    if !*is_final && let Some(pr) = domain.open_prs(task).next() {
        return refuse("pr_needs_final", "is_final", &format!(
            "PR #{} is open: present it with is_final true so the user can accept it and Alondra merges it. A progress notice cannot be merged. If work follows the merge (publish, deploy), declare it with post_merge_work first", pr.number));
    }
    if *is_final && domain.blockers(task_id) {
        let open = domain.interactions.values()
            .filter(|i| i.scope == (Scope::Task { task_id: task_id.clone() }) && i.blocking && domain.open(i))
            .map(|i| i.id.0.clone()).collect::<Vec<_>>().join(", ");
        return refuse("blocking_open", "is_final", &format!("Card {open} still waits on the user: wait for its answer or withdraw it before the final delivery"));
    }
    let left_out = domain.left_out_prs(task_id, targets);
    let missing: Vec<&PullRequest> = domain.open_prs(task)
        .filter(|pr| !left_out.contains(&pr.id) && !targets.iter().any(|t| matches!(t, DeliveryTarget::PullRequest { pr_id, .. } if *pr_id == pr.id)))
        .collect();
    if !missing.is_empty() {
        return refuse("pr_missing", "targets", &prs_missing_from_delivery(&missing));
    }
    checklist_marks_cover_the_plan(domain, task_id, *is_final, checklist, attachments, targets)?;
    if let Some(refusal) = validation.and_then(|(check, who)| check.refusal_to(who)) {
        return Err(refusal);
    }
    if let Some(plan) = &card.plan {
        if !*is_final || *nothing_to_review || targets.iter().any(|t| matches!(t, DeliveryTarget::PullRequest { .. })) {
            return refuse("invalid_input", "plan",
                "a plan goes only on a final result without a pull request: the user approves it to start a new task that implements it, or only archives the result");
        }
        plan_checklist(plan)?;
    }
    if *is_final {
        carry_own_decisions(domain, task_id, targets, &mut card);
    }
    let mut presented = targets.iter().filter_map(|t| match t {
        DeliveryTarget::PullRequest { pr_id, .. } => domain.pull_requests.get(pr_id),
        _ => None,
    }).peekable();
    if presented.peek().is_some() && presented.all(|p| p.state != PrState::Open) {
        card.kind = CardKind::Know;
    }
    domain.insert_interaction(
        actor,
        interaction_id,
        &Scope::Task {
            task_id: task_id.clone(),
        },
        &Recipient::User,
        body,
        false,
        attachments,
        InteractionPayload::Delivery {
            targets: targets.clone(),
            is_final: *is_final,
            acceptance: None,
            feedback: vec![],
        },
        &card,
        Source::Delivery,
    )?;
    if *is_final && domain.interactions.values().any(|i| domain.asked_aside(i, task_id)) {
        let open = domain.interactions.values()
            .filter(|i| domain.asked_aside(i, task_id))
            .map(|i| format!("“{}”", i.card.effective_title())).collect::<Vec<_>>().join(", ");
        return refuse("unanswered_questions", "is_final", &format!(
            "You have unanswered questions ({open}): wait for the answers before you deliver, or withdraw the ones you no longer need"));
    }
    if !checklist.is_empty() || (*is_final && domain.checklists.contains_key(task_id)) {
        domain.checklist_marks.insert(interaction_id.clone(), checklist.clone());
    }
    if *is_final {
        domain.invalidate(task_id);
        let standing = domain.lifecycle(lifecycles, task_id)?.delivery().cloned();
        let mut replacement_notice = None;
        if let Some(previous) = standing.filter(|previous| previous != interaction_id) {
            replacement_notice = Some(domain.next_input(task_id));
            domain.hand_back(task_id, &previous, delivery_replaced(), lifecycles)?;
        }
        domain.node_has_run(task_id, lifecycles)?;
        domain.decide(lifecycles, task_id, LifecycleRecord::Presented { delivery: interaction_id.clone() })?;
        validator_delivered(domain, task_id);
        domain.tasks.get_mut(task_id).expect("presented above").stages.returned = false;
        if let Some(notice) = replacement_notice {
            domain.consume_replacement_notice(task_id, notice, lifecycles)?;
        }
        let t = domain.tasks.get_mut(task_id).unwrap();
        t.pending_user_inputs.clear();
        t.final_presentation = Some(interaction_id.clone());
        t.verdict = None;
        t.open_pr = None;
        t.github_wait = None;
        domain.blocks_acyclic(interaction_id)?;
        let reviewers: Vec<TaskId> = domain.open_blockers(task_id).into_iter()
            .filter(|b| domain.tasks.get(b).is_some_and(|b| b.started))
            .collect();
        for reviewer in reviewers {
            notify(domain, &reviewer, Some(interaction_id.clone()), "The task you review delivered again: review its new final delivery, present your result again and then give your verdict.", effects)?;
        }
        standing_acceptance::stand_again(domain, interaction_id, compared);
                if *nothing_to_review && domain.tasks.get(task_id).is_none_or(|task| task.specs.edit.is_none()) {
            accept(domain, interaction_id, Feedback::ALONDRA)?;
        }
    }
    created.push(interaction_id.0.clone());
    if !*is_final {
        effects.push(DomainEffect::NotifyUser {
            task_id: Some(task_id.clone()),
            interaction_id: interaction_id.clone(),
        });
    }
    Ok(())
}

pub(crate) fn submit_feedback(domain: &mut DomainState, actor: &Actor, attachments: &Vec<AttachmentRef>, presentation_id: &InteractionId, targets: &Vec<DeliveryTarget>,
    body: &String, instruction: &Instruction, merge_failure: &Option<MergeFailure>, effects: &mut Vec<DomainEffect>, created: &mut Vec<String>,
    lifecycles: &mut Lifecycles) -> Result<()> {
    if let Some(Scope::Task { task_id }) = domain.interactions.get(presentation_id).map(|i| &i.scope) {
        domain.not_continued(task_id)?;
    }
    let (u, task) = domain.feedback_guard(actor, presentation_id, targets, body, attachments, *instruction, merge_failure.as_ref())?;
    if let Some(build) = approved_plan_build(domain, presentation_id) {
        feedback_on_approved_plan(domain, actor, presentation_id, build, body, *instruction, effects, created, lifecycles)?;
        return Ok(());
    }
    let target = DomainState::feedback_target(domain.presentation(presentation_id)?.2, targets)?;
    let presentation = &domain.interactions[presentation_id];
    let reply_window_start = (*instruction == Instruction::Reply).then(|| {
        if domain.open_reply(presentation)
            && let InteractionPayload::Delivery { feedback, .. } = &presentation.payload
            && let Some(last) = feedback.last()
        {
            last.reply_window_start.unwrap_or(last.at_revision)
        } else {
            domain.revision + 1
        }
    });
    if matches!(instruction, Instruction::Reply | Instruction::Question) {
        invalidate_keeping_user_merges(domain, &task, |state| invalidate_feedback(state, &task, &target));
    } else {
        invalidate_feedback(domain, &task, &target);
    }
    if merge_failure.is_none() {
        let pr = match &target {
            FeedbackTarget::PullRequest { pr_id, .. } => Some(pr_id),
            _ => None,
        };
        standing_acceptance::take_back_waiting(domain, &task, pr);
    }
    let p = domain.interactions.get_mut(presentation_id).unwrap();
    if let InteractionPayload::Delivery { feedback, .. } = &mut p.payload {
        feedback.push(Feedback {
            target,
            reply_window_start,
            attachments: attachments.clone(),
            user_id: u,
            body: body.clone(),
            at_revision: domain.revision + 1,
            instruction: *instruction,
            merge_failure: merge_failure.clone(),
        });
    }
    p.revision = domain.revision + 1;
    if matches!(instruction, Instruction::Changes | Instruction::Conflicts) {
        return_to_implementer(domain, &task);
    }
    notify(domain, &task, Some(presentation_id.clone()), &instruction.message(body), effects)?;
    Ok(())
}

pub(crate) fn accept_delivery(domain: &mut DomainState, actor: &Actor, presentation_id: &InteractionId, targets: &Vec<DeliveryTarget>, created: &mut Vec<String>) -> Result<()> {
    let u = domain.accept_delivery_guard(actor, presentation_id, targets, domain)?;
    requested_changes_refusal(domain, &domain.presentation(presentation_id)?.1.id)?;
    spec_edit_refusal(domain, &domain.presentation(presentation_id)?.1.id)?;
    for (pr_id, head, method) in domain.accepted_merges(presentation_id, targets)? {
        let authorization = domain.acceptance_authorization(pr_id);
        authorize_merge(domain, &authorization, presentation_id, pr_id, head, method, false, &u, true)?;
        created.push(authorization.0);
    }
    accept(domain, presentation_id, &u)?;
    Ok(())
}

pub(crate) fn decide_proposed_plan(domain: &mut DomainState, actor: &Actor, presentation_id: &InteractionId, targets: &Vec<DeliveryTarget>, choice: &PlanChoice,
    effects: &mut Vec<DomainEffect>, created: &mut Vec<String>) -> Result<()> {
    let (u, plan) = domain.decide_plan_guard(actor, presentation_id, targets, *choice, domain)?;
    let source = domain.presentation(presentation_id)?.1.clone();
    requested_changes_refusal(domain, &source.id)?;
    spec_edit_refusal(domain, &source.id)?;
    accept(domain, presentation_id, &u)?;
    if *choice == PlanChoice::Implement {
        let request_id = guards::implementation_request(presentation_id);
        let auto_merge = domain.requests.get(&source.request_id).is_some_and(|r| r.auto_merge);
        domain.requests.insert(request_id.clone(), Request { auto_merge, ..Request::new(request_id.clone(), plan) });
        domain.request_plans.insert(request_id.clone(), ApprovedPlan { task_id: source.id.clone(), presentation_id: presentation_id.clone() });
        created.push(request_id.0.clone());
        effects.push(DomainEffect::NotifyOrchestrator { interaction_id: None, request_id: Some(request_id) });
    }
    Ok(())
}
