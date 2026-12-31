//! What each command changes in the domain's state, the passes every command runs after it, and
//! the cards they raise. The guards that decide whether a command may run, and every read, live in
//! the model (`alondra_domain_model`), which the screens share.
use alondra_domain_model::*;
use alondra_domain_model::checks::*;
use alondra_domain_model::checks::{decisions::*, mcp::*, spec_rules::*};
use std::collections::{BTreeMap, BTreeSet};

#[path = "account_login.rs"]
mod account_login;
#[path = "account_settings.rs"]
mod account_settings;
#[path = "provider_access.rs"]
mod provider_access;
#[path = "compaction.rs"]
mod compaction;
mod continuation_rules;
#[path = "decisions.rs"]
mod decisions;
mod effect;
mod request_outcomes;
use request_outcomes::*;
#[path = "mcp.rs"]
mod mcp;
#[path = "mcp_wait.rs"]
mod mcp_wait;
mod merge_lapse;
mod merged_work;
#[path = "node_machine.rs"]
mod node_machine;
mod open_pr;
mod branch_refresh_rules;
mod plan_review;
mod pr_identity;
mod requested_changes;
mod scheduled_launch;
mod snooze;
mod spec_edit_rules;
mod spec_rules;
mod validation_rules;
mod command_run_rules;
mod github_wait_rules;
#[path = "stage_rules.rs"]
mod stage_rules;
mod stall;
mod close_rules;
mod transition;
mod account_rules;
mod merge_rules;
mod delivery_rules;
mod card_rules;
mod request_rules;
mod task_rules;
mod run_rules;

pub(crate) use self::{account_login::*, account_settings::*, provider_access::*, compaction::*, continuation_rules::*, decisions::*, effect::*, mcp::*, mcp_wait::*, merged_work::*, node_machine::*, open_pr::*, plan_review::*, pr_identity::*, requested_changes::*, scheduled_launch::*, snooze::*, spec_edit_rules::*, spec_rules::*, stage_rules::*, stall::*, validation_rules::*, close_rules::*, transition::*, account_rules::*, merge_rules::*, delivery_rules::*, card_rules::*, request_rules::*, task_rules::*, run_rules::*};

type Result<T, E = DomainError> = std::result::Result<T, E>;

pub(crate) fn schedule_unchanged(domain: &DomainState, id: &ScheduleId, expected: Option<i64>) -> Result<()> {
    let Some(expected) = expected else {
        return Ok(());
    };
    if domain
        .schedule
        .schedules
        .get(id)
        .is_some_and(|s| s.revision != expected)
    {
        let mut e = DomainError::new("stale_revision", "Schedule changed; refresh before applying");
        e.current_revision = Some(domain.revision);
        return Err(e);
    }
    Ok(())
}
pub(crate) fn apply(
    domain: &mut DomainState,
    actor: &Actor,
    c: &Command,
    effects: &mut Vec<DomainEffect>,
    created: &mut Vec<String>,
    lifecycles: &mut Lifecycles,
) -> Result<()> {
    domain.refuse_untracked_prs(c)?;
    match c {
        Command::ObservePrAddress { pr_id, read, read_started_at, verdict } => {
            system(actor)?;
            observe_pr_address(domain, pr_id, read, *read_started_at, verdict, effects)?;
        }
        Command::DetachPr { pr_id, at } => {
            detach_pr(domain, actor, pr_id, *at, effects, lifecycles)?;
        }
        Command::SnoozeCard { interaction_id, until, now } => snooze_card(domain, actor, interaction_id, until, now)?,
        Command::UnsnoozeCard { interaction_id } => unsnooze_card(domain, actor, interaction_id, effects)?,
        Command::ResurfaceDueCards { now } => resurface_due_cards(domain, actor, now, effects)?,
        Command::CreateSchedule { schedule } => {
            system(actor)?;
            id(&schedule.id.0)?;
            schedule.validate()?;
            if schedule.revision != 1 || schedule.deleted_at.is_some() {
                return fail("invalid_input", "New Schedule needs revision one and no deletion");
            }
            if domain.schedule.schedules.contains_key(&schedule.id) {
                return fail("idempotency_conflict", "Schedule ID already exists");
            }
            domain.schedule
                .schedules
                .insert(schedule.id.clone(), schedule.clone());
            created.push(schedule.id.0.clone());
        }
        Command::UpdateSchedule { schedule } => {
            system(actor)?;
            id(&schedule.id.0)?;
            schedule.validate()?;
            let current = domain
                .schedule
                .schedules
                .get(&schedule.id)
                .ok_or_else(|| DomainError::new("not_found", "Schedule does not exist"))?;
            if current.deleted_at.is_some() || schedule.deleted_at.is_some() {
                return fail("not_found", "Schedule was deleted");
            }
            if domain.schedule.runs.values().any(|run| {
                run.schedule_id == schedule.id && run.state == ScheduleRunState::Launching
            }) {
                return fail("conflict", "Schedule run is being sent");
            }
            if current.revision.checked_add(1) != Some(schedule.revision) {
                return fail("stale_revision", "Schedule revision must advance by one");
            }
            domain.schedule
                .schedules
                .insert(schedule.id.clone(), schedule.clone());
        }
        Command::DeleteSchedule {
            schedule_id,
            deleted_at,
            expected_schedule_revision,
        } => {
            system(actor)?;
            if *deleted_at < 0 {
                return fail("invalid_input", "Invalid deletion time");
            }
            schedule_unchanged(domain, schedule_id, *expected_schedule_revision)?;
            let schedule = domain
                .schedule
                .schedules
                .get_mut(schedule_id)
                .ok_or_else(|| DomainError::new("not_found", "Schedule does not exist"))?;
            if schedule.deleted_at.is_some() {
                return fail("not_found", "Schedule was deleted");
            }
            if domain.schedule.runs.values().any(|run| {
                &run.schedule_id == schedule_id && run.state == ScheduleRunState::Launching
            }) {
                return fail("conflict", "Schedule run is being sent");
            }
            if schedule.revision >= MAX_REVISION as i64 {
                return fail("invalid_input", "Schedule revision limit reached");
            }
            schedule.revision += 1;
            schedule.enabled = false;
            schedule.next_run = None;
            schedule.deleted_at = Some(*deleted_at);
        }
        Command::ClaimScheduleRun {
            schedule_id,
            run_id,
            origin,
            now,
            next_after_now,
            expected_schedule_revision,
        } => {
            system(actor)?;
            id(&run_id.0)?;
            schedule_unchanged(domain, schedule_id, *expected_schedule_revision)?;
            domain.schedule.claim(
                schedule_id,
                run_id.clone(),
                *origin,
                *now,
                *next_after_now,
            )?;
            created.push(run_id.0.clone());
        }
        Command::RecordScheduleRunSent {
            run_id,
            request,
            task,
            launch,
            finished_at,
        } => {
            system(actor)?;
            id(&request.id.0)?;
            id(&task.id.0)?;
            nonempty(&request.body)?;
            nonempty(&task.title)?;
            let run = domain
                .schedule
                .runs
                .get(run_id)
                .ok_or_else(|| DomainError::new("not_found", "Schedule run not found"))?;
            let definition = run
                .definition_snapshot
                .as_ref()
                .ok_or_else(|| DomainError::new("invalid_input", "Run has no claimed definition"))?;
            launch.validate(definition)?;
            let project = definition.project.clone();
            if request.body != definition.text
                || task.title != definition.title
                || task.request_id != request.id
                || request.closed
                || task.agent_id.is_some()
                || task.state != TaskState::NotStarted
                || task.started
                || task.final_presentation.is_some()
                || task.pr_id.is_some()
                || !task.dependencies.is_empty()
                || task.stack.is_some()
                || !task.documents.is_empty()
                || task.archived
            {
                return fail("invalid_input", "Request and Task must match the claimed Schedule definition and initial Task state");
            }
            if domain.requests.contains_key(&request.id) || domain.tasks.contains_key(&task.id) {
                return fail("idempotency_conflict", "Scheduled Request or Task ID already exists");
            }
            domain.schedule.record_sent(
                run_id,
                request.id.clone(),
                task.id.clone(),
                launch.clone(),
                *finished_at,
            )?;
            domain.requests.insert(request.id.clone(), Request { origin: RequestOrigin::Schedule, ..request.clone() });
            domain.tasks.insert(task.id.clone(), Task { project, ..task.clone() });
            domain.plan_lifecycle(lifecycles, &task.id)?;
            created.push(request.id.0.clone());
            created.push(task.id.0.clone());
        }
        Command::ClaimScheduleLaunch { run_id, now } => {
            system(actor)?;
            domain.scheduled_launch_guard(run_id)?;
            domain.schedule.claim_launch(run_id, *now)?;
        }
        Command::RecordScheduleLaunchHanded { run_id, session_id, agent_id, finished_at } => {
            system(actor)?;
            if let Some(agent_id) = agent_id {
                if !domain.agents.contains_key(agent_id) {
                    return fail("not_found", "Agent missing");
                }
                let task_id = domain.schedule.runs.get(run_id)
                    .and_then(|run| run.task_id.clone())
                    .ok_or_else(|| DomainError::new("conflict", "Scheduled Run has no Task"))?;
                let task = domain.active(&task_id)?;
                if task.agent_id.is_some() {
                    return fail("conflict", "Scheduled Task is already assigned");
                }
                domain.schedule.record_launch_handed(run_id, session_id.clone(), Some(agent_id.clone()), *finished_at)?;
                domain.admit_node(&task_id, agent_id, lifecycles)?;
            } else {
                domain.schedule.record_launch_handed(run_id, session_id.clone(), None, *finished_at)?;
            }
        }
        Command::RaiseStartProblem { task_id, problem } => raise_start_problem(domain, actor, task_id, problem, effects, created)?,
        Command::RecordScheduleRunFailed {
            run_id,
            reason,
            finished_at,
        } => {
            system(actor)?;
            domain.schedule
                .record_failed(run_id, reason.clone(), *finished_at)?;
            let open_task = domain.schedule.runs[run_id].task_id.as_ref().and_then(|id| domain.tasks.get(id))
                .filter(|task| !task.over() && !task.archived).cloned();
            if let Some(task) = open_task {
                effects.push(DomainEffect::ScheduleLaunchFailed {
                    task_id: task.id.clone(),
                    title: task.title.clone(),
                    reason: reason.trim().to_owned(),
                });
                let problem = InteractionId(format!("{LAUNCH_PROBLEM_PREFIX}{}", run_id.0));
                let mut card = CardSpec::new(CardKind::Problem, clip(&format!("Scheduled task \"{}\" could not start", task.title), CardSpec::NEED_MAX))
                    .why(clip(reason, CardSpec::WHY_MAX))
                    .content(ContentKind::Diagnosis, reason.trim());
                card.system = Some(SystemCard::LaunchProblem { run: run_id.0.clone() });
                domain.insert_interaction(
                    actor,
                    &problem,
                    &Scope::Task { task_id: task.id.clone() },
                    &Recipient::User,
                    reason.trim(),
                    false,
                    &[],
                    InteractionPayload::Question {
                        options: vec![
                            QuestionOption { id: LAUNCH_RETRY_OPTION.into(), label: "Try again".into(), description: Some("Launch this schedule once more".into()) },
                            QuestionOption { id: "seen".into(), label: "Skip it".into(), description: Some("Its task is cancelled; the schedule runs again at its next time".into()) },
                        ],
                        answer: None,
                    },
                    &card,
                    Source::Problem,
                )?;
                created.push(problem.0.clone());
                effects.push(DomainEffect::NotifyUser { task_id: Some(task.id), interaction_id: problem });
            }
        }
        Command::InterruptScheduleRunsOnRestart => {
            system(actor)?;
            domain.schedule.interrupt_on_restart();
        }
        Command::ReviewWaits => review_waits(domain, actor, effects, created, lifecycles)?,
        Command::BeginAccountLogin { account, attempt, started_at } => begin_account_login(domain, actor, account, attempt, *started_at)?,
        Command::CancelAccountLogin { account, attempt } => cancel_account_login(domain, actor, account, attempt)?,
        Command::RecordAccountLogin { login } => record_account_login(domain, actor, login)?,
        Command::AnnounceRequestTasks => announce_request_tasks_command(domain, actor, effects, created)?,
        Command::AcknowledgeRequestTasks => acknowledge_request_tasks(domain, actor, effects, created)?,
        Command::RecordAccounts { accounts, reserve } => record_accounts_command(domain, actor, accounts, reserve, lifecycles)?,
        Command::RecordAccountPolicyRefused { provider, account } => record_account_policy_refused(domain, actor, provider, account)?,
        Command::RecordDistribution { policy, move_when_exhausted } => record_distribution(domain, actor, policy, move_when_exhausted)?,
        Command::ChangeAccounts { provider, change } => change_accounts_command(domain, actor, provider, change)?,
        Command::SetAccountOrder { order, expected_config_version } => set_account_order(domain, actor, order, expected_config_version)?,
        Command::ReplaceAccountConfiguration { accounts, expected_config_version } => replace_account_configuration_command(domain, actor, accounts, expected_config_version)?,
        Command::RecordAccountCredential { account, set } => record_account_credential(domain, actor, account, *set)?,
        Command::RecordAccountConfiguration { order, version } => record_account_configuration(domain, actor, order, version)?,
        Command::RecordModelCatalog { catalog } => record_model_catalog(domain, actor, catalog, lifecycles)?,
        Command::RequestTaskSelection { task_id, expected_selection, selection, pending } => request_task_selection(domain, actor, task_id, expected_selection, selection, pending, lifecycles)?,
        Command::MoveTask { task_id, expected_selection, account } => move_task(domain, actor, task_id, expected_selection, account, lifecycles)?,
        Command::RecordTaskSelection { task_id, selection, pending } => record_task_selection(domain, actor, task_id, selection, pending)?,
        Command::RecordModelProfiles { profiles, version } => record_model_profiles(domain, actor, profiles, version)?,
        Command::RecordImplementerTrial { trial } => {
            record_implementer_trial(domain, actor, trial.as_ref())?;
        }
        Command::SetModelProfile { provider, profile, policy, expected_config_version } => set_model_profile(domain, actor, provider, profile, policy, expected_config_version)?,
        Command::RecordAccountUsage { provider, account, reading, at, day } => record_account_usage(domain, actor, provider, account, reading, at, day)?,
        Command::CreateCardReply { request_id, interaction_id, body, auto_merge } => create_card_reply(domain, actor, request_id, interaction_id, body, auto_merge, effects, created, lifecycles)?,
        Command::CreateRequest { request_id, body, auto_merge, maintenance, message } => create_request(domain, actor, request_id, body, auto_merge, maintenance, message, effects, created)?,
        Command::CloseRequest { request_id, answer, withdrawn, title, headline, folded_into, covered_by, outcome } => close_request_command(domain, actor, request_id, answer, withdrawn, title, headline, folded_into, covered_by, outcome, effects, created)?,
        Command::RegisterAgent { agent_id, name, at } => register_agent(domain, actor, agent_id, name, at, created)?,
        Command::MoveNode { agent_id, event } => {
            system(actor)?;
            move_node(domain, agent_id, event, lifecycles)?;
        }
        Command::RecordLastWords { agent_id, text } => record_last_words(domain, actor, agent_id, text)?,
        Command::RecordTurnHolds { holds } => record_turn_holds(domain, actor, holds)?,
        Command::ReturnSlots { task_ids } => return_slots(domain, actor, task_ids)?,
        Command::RecordDiskRoom { short } => {
            system(actor)?;
            domain.disk_short = *short;
        }
        Command::AdvanceOrchestratorGeneration { generation } => advance_orchestrator_generation(domain, actor, generation)?,
        Command::BindOrchestratorSession { session_id } => bind_orchestrator_session(domain, actor, session_id)?,
        Command::CreateTask {
            task_id,
            request_id,
            title,
            agent_id,
            review_prs,
            dependencies,
            stack,
            launch,
            plan_items,
            continues,
            priority,
        } => create_task(domain, actor, task_id, request_id, title, agent_id, review_prs, dependencies, stack, launch, plan_items, continues, priority, created, lifecycles)?,
        Command::AssignTask { task_id, agent_id, model } => assign_task(domain, actor, task_id, agent_id, model, lifecycles)?,
        Command::TitleRequest { request_id, title } => title_request(domain, actor, request_id, title)?,
        Command::RetitleTask { task_id, title } => retitle_task(domain, actor, task_id, title)?,
        Command::WaitForTasks { task_id, tasks } => wait_for_tasks(domain, actor, task_id, tasks)?,
        Command::SetDependencies {
            task_id,
            dependencies,
            stack,
            ..
        } => set_dependencies(domain, actor, task_id, dependencies, stack)?,
        Command::SetRelations { task_id, delivered_dependencies, blocks } => set_relations(domain, actor, task_id, delivered_dependencies, blocks)?,
        Command::SetPriority { task_id, priority } => set_priority(domain, actor, task_id, priority)?,
        Command::PauseQueuedTask { task_id, at } => pause_queued_task(domain, actor, task_id, at)?,
        Command::RecordHostStarted { task_id, incarnation } => record_host_started(domain, actor, task_id, incarnation)?,
        Command::RecordHostExited { task_id, incarnation } => record_host_exited(domain, actor, task_id, incarnation)?,
        Command::GrantSlot { task_id } => grant_slot(domain, actor, task_id)?,
        Command::StampQueued { task_ids, at } => stamp_queued(domain, actor, task_ids, at)?,
        Command::ReconcileHosts { alive, unknown } => reconcile_hosts(domain, actor, alive, unknown)?,
        Command::ImportQueueTimes { since } => import_queue_times(domain, actor, since)?,
        Command::ResumeQueuedTask { task_id } => resume_queued_task(domain, actor, task_id)?,
        Command::RecordVerdict { task_id, presentation_id, verdict } => record_verdict(domain, actor, task_id, presentation_id, verdict, effects)?,
        Command::StartTask { task_id } => start_task(domain, actor, task_id, lifecycles)?,
        Command::PublishInformation {
            attachments,
            interaction_id,
            scope,
            recipient,
            body,
            card,
        } => publish_information(domain, actor, attachments, interaction_id, scope, recipient, body, card, effects, created)?,
        Command::AskQuestion {
            attachments,
            interaction_id,
            scope,
            recipient,
            body,
            blocking,
            options,
            card,
        }
        | Command::RequestAction {
            attachments,
            interaction_id,
            scope,
            recipient,
            body,
            blocking,
            options,
            card,
        } => ask_question(domain, actor, c, attachments, interaction_id, scope, recipient, body, blocking, options, card, effects, created)?,
        Command::AskQuestions { interaction_id, scope, recipient, blocking, why, questions, language } => ask_questions(domain, actor, interaction_id, scope, recipient, blocking, why, questions, language, effects, created)?,
        Command::AskJudgment { interaction_id, scope, judges, blocking, why, language, replaces, asked, head } => ask_judgment_command(domain, actor, interaction_id, scope, judges, blocking, why, language, replaces, asked, head, effects, created)?,
        Command::HoldQuestions { interaction_id, task_id, agent_id, questions } => hold_questions(domain, actor, interaction_id, task_id, agent_id, questions, effects, created)?,
        Command::ReopenAnswer { interaction_id } => reopen_answer(domain, actor, interaction_id)?,
        Command::HoldHook {
            interaction_id,
            task_id,
            agent_id,
            hold,
            body,
            options,
            card,
        } => hold_hook(domain, actor, interaction_id, task_id, agent_id, hold, body, options, card, effects, created)?,
        Command::Withdraw { interaction_id } => withdraw_command(domain, actor, interaction_id, effects, lifecycles)?,
        Command::RequestClarification { interaction_id, reason, text } => request_clarification(domain, actor, interaction_id, reason, text, effects)?,
        Command::RaiseProblem { attachments, interaction_id, scope, body, options, card } => raise_problem(domain, actor, attachments, interaction_id, scope, body, options, card, effects, created)?,
        Command::MarkRead { interaction_id } => mark_read(domain, actor, interaction_id)?,
        Command::AnswerQuestion {
            attachments,
            interaction_id,
            option_id,
            inputs,
        } => answer_question(domain, actor, attachments, interaction_id, option_id, inputs, effects, lifecycles)?,
        Command::SettleSuggestion { interaction_id, decision } => {
            settle_suggestion(domain, actor, interaction_id, decision, effects, created, lifecycles)?;
        }
        Command::SettlePlanReview { review_id, task_id, outcome } => {
            settle_plan_review(domain, actor, review_id, task_id, outcome, effects, created, lifecycles)?;
        }
        Command::SettleStall { case_id, task_id, outcome } => {
            settle_stall(domain, actor, case_id, task_id, outcome, effects, lifecycles)?;
        }
        Command::CreateDocument {
            task_id,
            document_id,
            title,
            revision_id,
            content_digest,
            content_reference,
            role,
        } => create_document(domain, actor, task_id, document_id, title, revision_id, content_digest, content_reference, role, created)?,
        Command::LinkTaskDocument {
            task_id,
            document_id,
            role,
        } => link_task_document(domain, actor, task_id, document_id, role)?,
        Command::ReviseDocument {
            task_id,
            document_id,
            revision_id,
            content_digest,
            content_reference,
        } => revise_document(domain, actor, task_id, document_id, revision_id, content_digest, content_reference, created)?,
        Command::DecideDocumentReview {
            task_id,
            document_id,
            revision_id,
            accepted,
        } => decide_document_review(domain, actor, task_id, document_id, revision_id, accepted, effects)?,
        Command::RegisterPr {
            task_id,
            pr_id,
            host,
            repository,
            number,
            head: sha,
            base,
            allowed_methods,
            branch,
            worktree,
        } => register_pr(domain, actor, task_id, pr_id, host, repository, number, sha, base, allowed_methods, branch, worktree, effects, created, lifecycles)?,
        Command::NotePrChanges { task_id } => note_pr_changes(domain, actor, task_id)?,
        Command::NotePrOpened { task_id, host, repository, number } => note_pr_opened(domain, actor, task_id, host, repository, number)?,
        Command::RecordOpenedPr { task_id, host, repository, number, head: sha, base, state, merged_head, allowed_methods } => record_opened_pr(domain, actor, task_id, host, repository, number, sha, base, state, merged_head, allowed_methods, effects, created, lifecycles)?,
        Command::AskToRegisterPr { task_id } => {
            system(actor)?;
            domain.task(task_id)?;
        }
        Command::LinkInteractionSubject {
            interaction_id,
            subject,
        } => link_interaction_subject(domain, actor, interaction_id, subject)?,
        Command::PresentResult {
            attachments,
            task_id,
            interaction_id,
            body,
            targets,
            is_final,
            nothing_to_review,
            checklist,
            card,
        } => present_result(domain, actor, attachments, task_id, interaction_id, body, targets, is_final, nothing_to_review, checklist, card, effects, created, lifecycles)?,
        Command::SubmitFeedback {
            attachments,
            presentation_id,
            targets,
            body,
            instruction,
            merge_failure,
        } => submit_feedback(domain, actor, attachments, presentation_id, targets, body, instruction, merge_failure, effects, created, lifecycles)?,
        Command::AcceptDelivery {
            presentation_id,
            targets,
        } => accept_delivery(domain, actor, presentation_id, targets, created)?,
        Command::DecideProposedPlan { presentation_id, targets, choice } => decide_proposed_plan(domain, actor, presentation_id, targets, choice, effects, created)?,
        Command::AuthorizeMerge {
            authorization_id,
            presentation_id,
            pr_id,
            expected_head,
            method,
            despite_pending_message,
        } => authorize_merge_command(domain, actor, authorization_id, presentation_id, pr_id, expected_head, method, despite_pending_message, created)?,
        Command::ClaimMergeAuthorization {
            authorization_id,
            remote_head,
            remote_base,
            base_verified,
        } => claim_merge_authorization(domain, actor, authorization_id, remote_head, remote_base, base_verified)?,
        Command::ObserveMergeAttempt {
            authorization_id,
            state,
        } => observe_merge_attempt(domain, actor, authorization_id, state)?,
        Command::ObservePrState {
            pr_id,
            head: sha,
            base,
            state,
            merged_head,
        } => observe_pr_state(domain, actor, pr_id, sha, base, state, merged_head, effects, created, lifecycles)?,
        Command::ObserveMergeVerdict { pr_id, head: sha, verdict } => observe_merge_verdict(domain, actor, pr_id, sha, verdict)?,
        Command::ObservePrChecks { pr_id, head: sha, run } => observe_pr_checks(domain, actor, pr_id, sha, run)?,
        Command::RecordBranchRefresh { pr_id, from_head, to_head } => {
            system(actor)?;
            branch_refresh_rules::record(domain, pr_id, from_head, to_head)?;
        }
        Command::SettleBranchRefresh { pr_id } => {
            system(actor)?;
            branch_refresh_rules::settle(domain, pr_id)?;
        }
        Command::DropBranchRefresh { pr_id } => {
            system(actor)?;
            branch_refresh_rules::drop_planned(domain, pr_id)?;
        }
        Command::ObservePrMergeMethods {
            pr_id,
            allowed_methods,
        } => observe_pr_merge_methods(domain, actor, pr_id, allowed_methods)?,
        Command::PublishStackReadiness {
            task_id,
            presentation_id,
            pr_id,
            head: sha,
            ready,
        } => publish_stack_readiness(domain, actor, task_id, presentation_id, pr_id, sha, ready)?,
        Command::CompleteTask {
            task_id,
            presentation_id,
        } => complete_task(domain, actor, task_id, presentation_id, lifecycles)?,
        Command::CancelTask { task_id, .. } => cancel_task(domain, actor, task_id, effects, lifecycles)?,
        Command::AbsorbTask { task_id, into_task } => absorb_task(domain, actor, task_id, into_task, effects, lifecycles)?,
        Command::SettleOpenPr { task_id, status } => {
            settle_open_pr(domain, actor, task_id, status, None, effects, created, lifecycles)?;
        }
        Command::ClosePrOfCancelledTask { task_id, pr_id, branch, status } => {
            close_pr_of_cancelled_task(domain, actor, task_id, pr_id, branch, status, effects, created, lifecycles)?;
        }
        Command::AdoptOpenPr { task_id, pr_id, branch, status } => adopt_open_pr(domain, actor, task_id, pr_id, branch, status, effects, created, lifecycles)?,
        Command::ReopenTask { task_id } => reopen_task(domain, actor, task_id, lifecycles)?,
        Command::ConfirmCleanup { task_id, discard, not_done } => confirm_cleanup_command(domain, actor, task_id, discard, not_done, effects, created, lifecycles)?,
        Command::DeclarePostMergeWork { task_id, reason, waits_for } => declare_post_merge_work(domain, actor, task_id, reason, waits_for, lifecycles)?,
        Command::RecordNodeEnd { task_id, end, agent_id } => record_node_end(domain, actor, task_id, end, agent_id, lifecycles)?,
        Command::ReleaseTask { task_id, reason, relaunch, cwd } => release_task(domain, actor, task_id, reason, relaunch, cwd, lifecycles)?,
        Command::AdmitExecution { task_id, agent_id, conversation, instance, host, model, account, provider, leaves_limit } => admit_execution(domain, actor, task_id, agent_id, conversation, instance, host, model, account, provider, leaves_limit, lifecycles)?,
        Command::RecordRuntimeFacts { task_id, generation, facts } => record_runtime_facts(domain, actor, task_id, generation, facts, effects, lifecycles)?,
        Command::RecordTurnBoundary { task_id, generation, turn, failure, failed } => record_turn_boundary(domain, actor, task_id, generation, turn, failure, failed, effects, lifecycles)?,
        Command::RecordNativeCut { task_id, generation, turn, cut, at } => record_native_cut(domain, actor, task_id, generation, turn, cut, at, effects, lifecycles)?,
        Command::RetryNativeTurns { now } => {
            system(actor)?;
            domain.retry_due_native_turns(*now, lifecycles)?;
        }
        Command::RecordClaudeHold { task_id, generation, failure } => record_claude_hold(domain, actor, task_id, generation, failure, effects, lifecycles)?,
        Command::RecordDroppedInput { task_id, generation, input, text } => record_dropped_input(domain, actor, task_id, generation, input, text, lifecycles)?,
        Command::RecoverStoppedTasks { release } => recover_stopped_tasks(domain, actor, release, lifecycles)?,
        Command::RecordHostEnded { task_id, generation, resumes, ended_work, by_alondra, end } => record_host_ended(domain, actor, task_id, generation, resumes, ended_work, by_alondra, end, effects, lifecycles)?,
        Command::DeferTaskMove { task_id, account } => defer_task_move(domain, actor, task_id, account, lifecycles)?,
        Command::RecordFreshSession { task_id, cause } => record_fresh_session(domain, actor, task_id, cause)?,
        Command::RecordCancelledNewSession { task_id, conversation } => record_cancelled_new_session(domain, actor, task_id, conversation)?,
        Command::RecordHostReleased { task_id, generation } => record_host_released(domain, actor, task_id, generation, lifecycles)?,
        Command::RecordCommandsStopped { task_id, at, commands } => record_commands_stopped(domain, actor, task_id, at, commands, lifecycles)?,
        Command::RunCommands { task_id, interaction_id, commands } => {
            command_run_rules::run_commands(domain, actor, task_id, interaction_id, commands)?;
        }
        Command::RunSpecs { task_id, interaction_id, component, worktree } => {
            command_run_rules::run_specs(domain, actor, task_id, interaction_id, component.as_deref(), worktree.as_deref())?;
        }
        Command::RecordCommandStarted { task_id, run, index, boot, at_ms } => {
            command_run_rules::record_started(domain, actor, task_id, run, *index, boot, *at_ms)?;
        }
        Command::RecordJudgmentLedger { task_id, card, unwritten } => {
            validation_rules::record_judgment_ledger(domain, actor, task_id, card, unwritten.as_deref(), effects)?;
        }
        Command::RecordCommandEnded { task_id, run, index, end } => {
            command_run_rules::record_ended(domain, actor, task_id, run, *index, end, effects)?;
        }
        Command::RecordGithubWait { task_id, agent_id, delivery } => {
            github_wait_rules::record_wait(domain, actor, task_id, agent_id, delivery)?;
        }
        Command::EndGithubWait { task_id } => {
            github_wait_rules::end_wait(domain, actor, task_id, lifecycles)?;
        }
        Command::RecordHostRetaken { task_id, generation, end } => record_host_retaken(domain, actor, task_id, generation, end, effects, lifecycles)?,
        Command::RecordUnappliedEvidence { task_id, generation, evidence } => record_unapplied_evidence(domain, actor, task_id, generation, evidence, effects, lifecycles)?,
        Command::RecordHostState { task_id, generation, state, handed } => record_host_state(domain, actor, task_id, generation, state, handed, effects, lifecycles)?,
        Command::RecordOwnerEnded { task_id, generation, .. } => record_owner_ended(domain, actor, task_id, generation, effects, lifecycles)?,
        Command::RecordForceUnapplied { task_id, generation } => record_force_unapplied(domain, actor, task_id, generation, effects, lifecycles)?,
        Command::RecordProviderIdle { task_id, generation } => record_provider_idle(domain, actor, task_id, generation, effects, lifecycles)?,
        Command::RecordTaskStages { task_id, staged, reason, selections } => {
            record_task_stages(domain, actor, task_id, *staged, reason, selections)?;
        }
        Command::RecordRunModel { task_id, agent, model } => {
            record_run_model(domain, actor, task_id, agent, model)?;
        }
        Command::BeginStageHandover { task_id, expected_selection, transition, pending, trial_arm } => {
            begin_stage_handover(domain, actor, task_id, expected_selection, transition, pending, trial_arm.as_ref())?;
        }
        Command::StageHandoverFailed { task_id, transition, refused } => {
            stage_handover_failed(domain, actor, task_id, transition.as_deref(), *refused)?;
        }
        Command::ProposeSpecs { task_id, level, files, check, summary } => {
            propose_specs(domain, actor, task_id, *level, files, check, summary.as_ref())?;
        }
        Command::ReviseSpecs { task_id, expected, level, files, check } => {
            revise_specs(domain, actor, task_id, *expected, *level, files, check)?;
        }
        Command::SaveSpecEdit { task_id, expected, files, at, reading } => {
            save_spec_edit(domain, actor, task_id, *expected, files, *at, reading)?;
        }
        Command::ApplySpecEdit { task_id, expected, reading } => {
            apply_spec_edit(domain, actor, task_id, *expected, reading, effects, lifecycles)?;
        }
        Command::DiscardSpecEdit { task_id } => discard_spec_edit(domain, actor, task_id)?,
        Command::DiscardingSpecEdit { take } => {
            take_discarding_spec_edit(domain, actor, take, effects, created, lifecycles)?;
        }
        Command::AskRequestedChange { task_id, change_id, element, title, text, at } => {
            ask_requested_change(domain, actor, task_id, change_id, element, title, text, *at)?;
        }
        Command::EditRequestedChange { task_id, change_id, text } => {
            edit_requested_change(domain, actor, task_id, change_id, text)?;
        }
        Command::RemoveRequestedChange { task_id, change_id } => {
            remove_requested_change(domain, actor, task_id, change_id)?;
        }
        Command::SendRequestedChanges { task_id, change_ids } => {
            send_requested_changes(domain, actor, task_id, change_ids, effects, created, lifecycles)?;
        }
        Command::DroppingRequestedChanges { take } => {
            take_dropping_requested_changes(domain, actor, take, effects, created, lifecycles)?;
        }
        Command::RecordSpecSettings { task_id, problem } => {
            record_spec_settings(domain, actor, task_id, problem.as_ref())?;
        }
        Command::RecordSpecsUnwritten { task_id, reason } => record_specs_unwritten(domain, actor, task_id, reason, lifecycles)?,
        Command::RecordSpecsWritten { task_id, written } => {
            record_specs_written(domain, actor, task_id, written, lifecycles)?;
        }
        Command::RequestSpecChange { task_id, reason } => {
            request_spec_change(domain, actor, task_id, reason, lifecycles)?;
        }
        Command::ProposeAmendment { task_id, amendment_id, files, check, summary } => {
            propose_amendment(domain, actor, task_id, amendment_id, files, check, summary.as_ref(), effects, created, lifecycles)?;
        }
        Command::ProposeDecision { task_id, decision, files, check, summary } => {
            propose_decision(domain, actor, task_id, decision, files, check, summary.as_ref(), effects, created)?;
        }
        Command::ReadyForValidation { task_id, pull_request, head, items, scope, unpassed, own_decisions, language: _ } => {
            ready_for_validation(domain, actor, task_id, pull_request.as_deref(), head, items, scope, unpassed, own_decisions.as_deref(), lifecycles)?;
        }
        Command::RecordValidation { task_id, subject, check, verdict, reasoning, nearest_wrong, output, evidence, inputs, listed, head } => {
            let record = Recorded { subject, kind: *check, verdict: *verdict, reasoning: reasoning.as_deref(), nearest_wrong: nearest_wrong.as_deref(), output: output.as_deref(), evidence, inputs, listed: listed.as_deref(), head: head.as_deref() };
            record_validation(domain, actor, task_id, record)?;
        }
        Command::RecordValidations { task_id, results, listed, head } => {
            record_validations(domain, actor, task_id, results, listed.as_deref(), head.as_deref())?;
        }
        Command::EndValidation { task_id, findings } => {
            end_validation(domain, actor, task_id, findings, effects, created, lifecycles)?;
        }
        Command::RecordCommitReading { task_id, reading } => {
            record_commit_reading(domain, actor, task_id, reading)?;
        }
        Command::RecordDeliveredValidation { task_id, validation } => {
            record_delivered_validation(domain, actor, task_id, validation)?;
        }
        Command::AbortTaskSelection { task_id, selection, refused } => abort_task_selection(domain, actor, task_id, selection, refused)?,
        Command::RecordDoubtfulHandoff { task_id, generation, input, text, resumes, .. } => record_doubtful_handoff(domain, actor, task_id, generation, input, text, resumes, effects, lifecycles)?,
        Command::ReconcileRecoveryCards { task_id } => reconcile_recovery_cards(domain, actor, task_id, lifecycles)?,
        Command::RecordHostLost { task_id, reason, quiet, signed_out, node, cause, release } => record_host_lost(domain, actor, task_id, reason, quiet, signed_out, node, cause, release, effects, lifecycles)?,
        Command::ResendUntakenInput { task_id, generation, input, text } => resend_untaken_input(domain, actor, task_id, generation, input, text, lifecycles)?,
        Command::ProbeClaudeAccess { provider, hold, account, pool } => probe_claude_access(domain, actor, provider, hold, account, pool, lifecycles)?,
        Command::InterruptTurn { agent_id } => interrupt_turn(domain, actor, agent_id, lifecycles)?,
        Command::ForceStopTurn { agent_id } => force_stop_turn(domain, actor, agent_id, lifecycles)?,
        Command::RecordInterruptAccepted { task_id, generation, turn } => record_interrupt_accepted(domain, actor, task_id, generation, turn, lifecycles)?,
        Command::SetModel { task_id, model } => set_model(domain, actor, task_id, model, lifecycles)?,
        Command::SetPermissionMode { task_id, mode } => set_permission_mode(domain, actor, task_id, mode, lifecycles)?,
        Command::ReadMcpStatus { task_id } => read_mcp_status(domain, actor, task_id, lifecycles)?,
        Command::ReconnectMcp { task_id, server } => reconnect_mcp(domain, actor, task_id, server, lifecycles)?,
        Command::StartMcpSignIn { task_id, server } => start_mcp_sign_in(domain, actor, task_id, server, lifecycles)?,
        Command::ClearMcpSignIn { task_id, server } => clear_mcp_sign_in(domain, actor, task_id, server, lifecycles)?,
        Command::RecordToolsStarted { task_id, generation } => record_tools_started(domain, actor, task_id, generation, lifecycles)?,
        Command::RecordMcpServers { task_id, generation, servers } => record_mcp_servers_command(domain, actor, task_id, generation, servers, lifecycles)?,
        Command::WaitForMcp { task_id, server } => wait_for_mcp(domain, actor, task_id, server, effects, lifecycles)?,
        Command::RecordMcpSignIn { task_id, generation, server, sign_in } => {
            record_mcp_sign_in(domain, actor, task_id, *generation, server, sign_in)?;
        }
        Command::CompleteMcpSignIn { task_id, server, state } => complete_mcp_sign_in(domain, actor, task_id, server, state)?,
        Command::CompactEndedTasks { task_ids } => {
            system(actor)?;
            compact_ended_tasks(domain, task_ids)?;
        }
        Command::TellNode { task_id, text, from_user, answers } => tell_node(domain, actor, task_id, text, from_user, answers, effects, created, lifecycles)?,
        Command::RecordDecisionRequest { task_id, generation, epoch, hold, tool, input, mcp_server, prompt } => record_decision_request_command(domain, actor, task_id, generation, epoch, hold, tool, input, mcp_server, prompt, effects, created, lifecycles)?,
        Command::RefuseDecisionRequest { task_id, generation, epoch, reason } => {
            refuse_decision_request(domain, actor, task_id, *generation, *epoch, reason, lifecycles)?;
        }
        Command::RecordDecisionSettled { task_id, generation, epoch } => {
            end_decision(domain, actor, task_id, *generation, *epoch, true, lifecycles)?;
        }
        Command::RecordDecisionAborted { task_id, generation, epoch } => {
            end_decision(domain, actor, task_id, *generation, *epoch, false, lifecycles)?;
        }
        Command::RecordTaskCleanup { task_id } => record_task_cleanup(domain, actor, task_id, lifecycles)?,
        Command::RecordTaskWorktree { task_id, path, origin, branch } => record_task_worktree(domain, actor, task_id, path, origin, branch)?,
        Command::ReleaseTaskWorktree { task_id, path, end } => release_task_worktree(domain, actor, task_id, path, end)?,
        Command::MoveTaskWorktree { task_id, path, to } => move_task_worktree(domain, actor, task_id, path, to)?,
        Command::ArchiveTask { task_id, archived } => archive_task(domain, actor, task_id, archived)?,
        Command::RevokeTaskGrant { task_id, card } => revoke_task_grant(domain, actor, task_id, card)?,
        Command::ReportFailure { task_id } => {
            domain.report_failure_guard(actor, task_id)?;
        }
        Command::ClearCompleted { seen } => clear_completed(domain, actor, seen)?,
        Command::SetMergeMethod { method } => set_merge_method(domain, actor, method)?,
        Command::SetBranchUpdate { update } => set_branch_update(domain, actor, update)?,
    }
    Ok(())
}
