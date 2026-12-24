// implements: task-flow/finished-checks
// implements: task-flow/alondra-step
//! What a task's node still has to hear while nothing else moves it: that the checks of its open
//! pull request finished, and that a step Alondra was taking for it ended without being done.
use super::*;
use alondra_domain::{ActivityView, ResourceEvidence, TaskLifecycle, TaskPhase, WaitReason};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// What the provider says of the checks of a pull request at its last commit, as read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChecksRead {
    Unreported,
    Running,
    /// None runs any more. Cancelled, stale, skipped and neutral checks did not fail.
    Finished { failed: Vec<String> },
}

/// The checks of a pull request at one commit, once the provider said which failures its base
/// minds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChecksRun {
    /// Some still run, or none has reported yet.
    Running,
    Finished {
        /// The failed checks that keep it from merging.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        failed: Vec<String>,
        /// The failed checks its base does not require.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        optional: Vec<String>,
    },
}

impl ChecksRun {
    /// The end of the checks with `failed` among them, by the rule the merge uses: only a required
    /// check counts, unless the provider has not said which ones are.
    pub fn finished(failed: Vec<String>, verdict: &MergeVerdict) -> Self {
        let Some(required) = verdict.required_failures() else { return Self::Finished { failed, optional: vec![] } };
        let (failed, optional) = failed.into_iter().partition(|name| required.contains(name.as_str()));
        Self::Finished { failed, optional }
    }

    fn failures(&self) -> Option<BTreeSet<&str>> {
        match self {
            Self::Running => None,
            Self::Finished { failed, optional } => Some(failed.iter().chain(optional).map(String::as_str).collect()),
        }
    }

    /// Whether `other` tells of the same end of the checks, however the failures split.
    pub fn same_end(&self, other: &Self) -> bool {
        self.failures().is_some_and(|failures| other.failures() == Some(failures))
    }

    /// Whether it is the end of the checks with exactly `names` failed.
    pub fn ended_with(&self, names: &[String]) -> bool {
        self.failures().is_some_and(|failures| failures == names.iter().map(String::as_str).collect())
    }
}

/// Where the news that the checks finished stands with the node of their task.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChecksNews {
    /// They run: there is nothing to tell.
    #[default]
    Nothing,
    Owed,
    Told,
    /// It stopped holding before the node could be told.
    Dropped,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservedChecks {
    pub head: String,
    pub run: ChecksRun,
    #[serde(default)]
    pub news: ChecksNews,
}

type Result<T> = std::result::Result<T, DomainError>;

/// How the node of a task hears what it is owed.
enum Way {
    /// Something the task has in hand ends first.
    Kept,
    /// The change of agent on its way starts from a packet that says it.
    Packet,
    /// With what this same step tells it.
    With { input: String },
    Alone,
}

/// The commit as the user and GitHub name it in short.
fn short(head: &str) -> &str {
    head.get(..7).unwrap_or(head)
}

impl DomainState {
    /// Records what the provider said of the checks of `pr_id` at `head`. The node is owed the news
    /// of each end once: the same end read again changes nothing.
    pub fn observe_checks(&mut self, pr_id: &PrId, head: &str, run: &ChecksRun) {
        let known = self.pr_checks.get(pr_id).filter(|known| known.head == head);
        let news = match (run, known) {
            (ChecksRun::Running, _) => ChecksNews::Nothing,
            (run, Some(known)) if known.run.same_end(run) => known.news,
            _ => ChecksNews::Owed,
        };
        self.pr_checks.insert(pr_id.clone(), ObservedChecks { head: head.to_owned(), run: run.clone(), news });
    }

    /// The standing final delivery of `task` carries `pr` to the user, or Alondra is about to
    /// deliver it.
    fn presents(&self, task: &Task, pr: &PullRequest) -> bool {
        if matches!(task.open_pr, Some(OpenPrPending::Deliver { .. })) {
            return true;
        }
        let Some(delivery) = task.final_presentation.as_ref().and_then(|id| self.interactions.get(id)) else { return false };
        let InteractionPayload::Delivery { targets, .. } = &delivery.payload else { return false };
        targets.iter().any(|target| matches!(target, DeliveryTarget::PullRequest { pr_id, .. } if *pr_id == pr.id))
            && self.handed_back(delivery).is_none_or(|instruction| instruction == Instruction::Reply)
    }

    /// The pull request `checks` are about, while they are the ones of its last commit and it is
    /// open and not presented.
    fn checks_hold(&self, pr_id: &PrId, checks: &ObservedChecks) -> Option<(&Task, &PullRequest)> {
        let pr = self.pull_requests.get(pr_id).filter(|pr| pr.is_tracked() && pr.state == PrState::Open && pr.head == checks.head)?;
        let task = self.tasks.get(&pr.task_id).filter(|task| !task.over() && task.ending.is_none())?;
        (!self.presents(task, pr)).then_some((task, pr))
    }

    /// The task's validation is asked for or under way, or its validator is on its way.
    fn being_validated(task: &Task) -> bool {
        task.stages.next_role() == Some(ExecutionRole::Validator)
            || task.validation.current().is_some_and(|round| matches!(round.state, RoundState::Requested | RoundState::Validating))
    }

    fn checks_line(task: &Task, pr: &PullRequest, checks: &ObservedChecks) -> Option<String> {
        let ChecksRun::Finished { failed, optional } = &checks.run else { return None };
        let of = format!("The checks of your pull request {}#{}", pr.repository, pr.number);
        let commit = short(&checks.head);
        if !failed.is_empty() {
            return Some(format!("{of} failed on {commit}: {}. Fix them and push.", failed.join(", ")));
        }
        let next = if task.stages.staged { "hand it over with ready_for_validation" } else { "present it with present_result" };
        let mut line = format!("{of} passed on {commit}: {next}.");
        if !optional.is_empty() {
            line.push_str(&format!(" Not required and failed: {}.", optional.join(", ")));
        }
        Some(line)
    }

    /// What the node of `task` was told of its checks that still holds, for the packet of its next
    /// implementer.
    pub fn told_checks(&self, task: &Task) -> Vec<String> {
        self.checks_of(task, ChecksNews::Told).into_iter().map(|(_, line)| line).collect()
    }

    fn checks_of(&self, task: &Task, news: ChecksNews) -> Vec<(PrId, String)> {
        let mut found: Vec<(&PullRequest, String)> = self.pr_checks.iter()
            .filter(|(_, checks)| checks.news == news)
            .filter_map(|(id, checks)| self.checks_hold(id, checks).filter(|(of, _)| of.id == task.id)
                .and_then(|(_, pr)| Some((pr, Self::checks_line(task, pr, checks)?))))
            .collect();
        found.sort_by(|(a, _), (b, _)| (&a.repository, a.number).cmp(&(&b.repository, b.number)));
        found.into_iter().map(|(pr, line)| (pr.id.clone(), line)).collect()
    }

    /// The numbers of the pull requests of `task` whose failed checks its node was told to fix, none
    /// while the task is validated.
    pub fn failing_checks(&self, task: &Task) -> Vec<u64> {
        if Self::being_validated(task) {
            return vec![];
        }
        let mut numbers: Vec<u64> = self.pr_checks.iter()
            .filter(|(_, checks)| checks.news == ChecksNews::Told && matches!(&checks.run, ChecksRun::Finished { failed, .. } if !failed.is_empty()))
            .filter_map(|(id, checks)| self.checks_hold(id, checks).filter(|(of, _)| of.id == task.id).map(|(_, pr)| pr.number))
            .collect();
        numbers.sort_unstable();
        numbers
    }

    /// Something other than a turn or an input on its way holds what `task` does next: a command, its
    /// validation, the user, another task, or a stop of the Mac, the account or the user.
    fn has_in_hand(&self, task: &Task, lifecycle: &TaskLifecycle) -> bool {
        runs_commands(task) || Self::being_validated(task) || task.spec_change_open() || task.closing()
            || task.paused_in_queue.is_some() || self.paused_by_the_user(lifecycle)
            || task.agent_id.as_ref().is_some_and(|agent| self.node_pause(agent).is_some())
            || self.held_by_a_card(lifecycle) || lifecycle.awaits().is_some() || self.turn_await(&task.id).is_some()
    }

    /// The lifecycle of a node that stopped with nothing to go on with always waits on a card. It
    /// holds the task only while the user decides on it: the orchestrator's case about the stop is
    /// settled by anything new the node is told, and a card that is gone holds nothing.
    fn held_by_a_card(&self, lifecycle: &TaskLifecycle) -> bool {
        lifecycle.cards().into_iter().any(|(card, reason)| reason != WaitReason::Unheard
            || self.interactions.get(card).is_some_and(|card| self.open(card) && card.recipient == Recipient::User))
    }

    fn rests_with_nothing(lifecycle: &TaskLifecycle) -> bool {
        lifecycle.phase() == TaskPhase::InProgress && lifecycle.activity() == ActivityView::Resting
            && lifecycle.resource() == Some(ResourceEvidence::Available)
            && lifecycle.pending_inputs().is_empty() && lifecycle.dependencies().is_empty()
            && lifecycle.execution().is_some_and(|stamp| stamp.host().as_str() != alondra_domain::CLAUDE_BG_HOST)
    }

    /// The last input `task` was told after the first `from` records of its journal, when it still
    /// waits to be read and has words of its own.
    fn told_in_this_step(&self, task: &TaskId, lifecycle: &TaskLifecycle, from: usize) -> Option<String> {
        let pending = lifecycle.pending_inputs();
        self.lifecycle_journal.get(task)?.since(from).filter_map(LifecycleRecord::told).map(|(input, _)| input)
            .filter(|input| pending.iter().any(|pending| pending.as_str() == *input)).last().map(str::to_owned)
    }

    fn way_to_tell(&self, task: &Task, before: &DomainState, lifecycles: &mut Lifecycles) -> Result<Way> {
        let lifecycle = self.lifecycle(lifecycles, &task.id)?;
        if lifecycle.phase() != TaskPhase::InProgress || self.has_in_hand(task, lifecycle) {
            return Ok(Way::Kept);
        }
        if let Some(handover) = &task.stages.handover {
            return Ok(if handover.to == ExecutionRole::Implementer && handover.transition.is_none() { Way::Packet } else { Way::Kept });
        }
        if matches!(lifecycle.activity(), ActivityView::Working | ActivityView::OwnWork) {
            return Ok(Way::Kept);
        }
        if let Some(input) = self.told_in_this_step(&task.id, lifecycle, before.lifecycle_journal.records(&task.id)) {
            return Ok(Way::With { input });
        }
        Ok(if Self::rests_with_nothing(lifecycle) { Way::Alone } else { Way::Kept })
    }

    fn mark_told(&mut self, news: &[(PrId, String)]) {
        for (id, _) in news {
            if let Some(checks) = self.pr_checks.get_mut(id) {
                checks.news = ChecksNews::Told;
            }
        }
    }

    /// Tells each node, once, that the checks of its pull requests finished: with what this step
    /// already tells it, or by itself when its task has nothing in hand. News that stopped holding is
    /// dropped, and the rest is kept for the step that ends what the task has in hand.
    pub fn tell_finished_checks(&mut self, before: &DomainState, lifecycles: &mut Lifecycles) -> Result<()> {
        let mut owing = BTreeSet::new();
        let mut dropped = vec![];
        for (id, checks) in self.pr_checks.iter().filter(|(_, checks)| checks.news == ChecksNews::Owed) {
            match self.checks_hold(id, checks) {
                Some((task, _)) => { owing.insert(task.id.clone()); }
                None => dropped.push(id.clone()),
            }
        }
        for id in dropped {
            self.pr_checks.get_mut(&id).expect("listed above").news = ChecksNews::Dropped;
        }
        for id in owing {
            let task = &self.tasks[&id];
            let news = self.checks_of(task, ChecksNews::Owed);
            let said = news.iter().map(|(_, line)| line.as_str()).collect::<Vec<_>>().join("\n");
            match self.way_to_tell(task, before, lifecycles)? {
                Way::Kept => continue,
                Way::Packet => {}
                Way::With { input } => {
                    let Some(journal) = self.lifecycle_journal.get_mut(&id) else { continue };
                    if !journal.say_more(&input, &said) {
                        continue;
                    }
                }
                Way::Alone => self.tell_task(&id, said, lifecycles)?,
            }
            self.mark_told(&news);
        }
        Ok(())
    }

    /// The turn of `task` ends with nothing else in hand and news of its checks owed: the node goes
    /// on with that news, so the turn is no stop. Whether it was told.
    pub(crate) fn tell_checks_as_the_turn_ends(&mut self, task: &TaskId, lifecycles: &mut Lifecycles) -> Result<bool> {
        let held = &self.tasks[task];
        let lifecycle = self.lifecycle(lifecycles, task)?;
        if held.stages.handover.is_some() || self.has_in_hand(held, lifecycle) || !lifecycle.turn_leaves_nothing() {
            return Ok(false);
        }
        let news = self.checks_of(held, ChecksNews::Owed);
        if news.is_empty() {
            return Ok(false);
        }
        let text = news.iter().map(|(_, line)| line.as_str()).collect::<Vec<_>>().join("\n");
        self.decide(lifecycles, task, LifecycleRecord::Told { input: self.next_input(task), text: Some(text), answers: None })?;
        self.mark_told(&news);
        Ok(true)
    }

    /// Alondra has not read yet the checks of the last commit of a pull request `task` still has to
    /// present: what they say is what its node hears next.
    fn reads_checks_of(&self, task: &Task) -> bool {
        self.open_prs(task).any(|pr| pr.is_tracked() && !pr.identity.is_unresolvable() && !self.presents(task, pr)
            && self.pr_checks.get(&pr.id).is_none_or(|checks| checks.head != pr.head))
    }

    /// Whether nobody moves `task`: its node rests with nothing on its way to it, nothing it waits
    /// for and no step of Alondra under way.
    pub fn left_alone(&self, task: &Task, lifecycle: &TaskLifecycle) -> bool {
        !task.over() && task.ending.is_none() && Self::rests_with_nothing(lifecycle) && !self.has_in_hand(task, lifecycle)
            && task.stages.handover.is_none() && !task.specs.being_written() && !self.reads_checks_of(task) && task.wrap_up.post_merge_work.is_none()
            && task.agent_id != self.orchestrator_session
            && !self.interactions.values().any(|card| matches!(&card.scope, Scope::Task { task_id } if *task_id == task.id) && self.open(card)
                && !matches!(card.payload, InteractionPayload::Information { .. }))
    }

    /// A step of Alondra that ended without being done, or a wait that ended untold, never leaves a
    /// task standing still: its node is woken once with what the task lacks.
    /// `hears` are the tasks this step already sends word to. A task that was already so `before` is
    /// only woken as Alondra starts, when nothing of an earlier run is on its way any more.
    pub fn wake_tasks_left_alone(&mut self, before: Option<&DomainState>, hears: &BTreeSet<TaskId>, lifecycles: &mut Lifecycles) -> Result<()> {
        let ids: Vec<TaskId> = self.tasks.values().filter(|task| task.agent_id.is_some() && !task.over() && !hears.contains(&task.id)).map(|task| task.id.clone()).collect();
        for id in ids {
            let task = &self.tasks[&id];
            if !self.left_alone(task, self.lifecycle(lifecycles, &id)?) {
                continue;
            }
            let was_so = before.and_then(|before| Some((before, before.tasks.get(&id)?)))
                .is_some_and(|(before, task)| before.lifecycle_of(&id).is_ok_and(|lifecycle| before.left_alone(task, &lifecycle)));
            if was_so {
                continue;
            }
            let text = self.empty_turn(&id).wake_text_at(1);
            self.tell_task(&id, text, lifecycles)?;
        }
        Ok(())
    }

    /// Tells the node of `task` `text` on Alondra's own account, which settles the case of its stop.
    pub fn tell_task(&mut self, task: &TaskId, text: String, lifecycles: &mut Lifecycles) -> Result<()> {
        let held = self.held_cards(task, lifecycles)?;
        self.decide(lifecycles, task, LifecycleRecord::Told { input: self.next_input(task), text: Some(text), answers: None })?;
        self.retire_let_go(task, held, lifecycles)
    }

    /// The cards the lifecycle of `task` waits on.
    pub fn held_cards(&self, task: &TaskId, lifecycles: &mut Lifecycles) -> Result<Vec<InteractionId>> {
        Ok(self.lifecycle(lifecycles, task)?.cards().into_iter().map(|(card, _)| card.clone()).collect())
    }

    /// Retires the cards of `held` the lifecycle of `task` no longer waits on.
    pub fn retire_let_go(&mut self, task: &TaskId, held: Vec<InteractionId>, lifecycles: &mut Lifecycles) -> Result<()> {
        let still = self.held_cards(task, lifecycles)?;
        for card in held.iter().filter(|card| !still.contains(card)) {
            self.retire(card);
        }
        Ok(())
    }
}
