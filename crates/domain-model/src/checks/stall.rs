// implements: node-stall
//! A node that stops with nothing explaining its next step is told what it lacks, never closed:
//! Alondra hands it back its turn up to `EMPTY_TURN_WAKES` times in a row, and the next stop is a
//! case for the orchestrator, which settles it with an instruction. Cases are counted since the
//! task last moved on; past the limit the node is left at rest and its task waits for the user on
//! a card that says what it lacks. Only a cancel on purpose ends a task.
use super::*;
use alondra_domain::EMPTY_TURN_WAKES;
use serde::{Deserialize, Serialize};

/// The case Alondra opens for the orchestrator when a node stopped: this prefix, then the task,
/// the execution and the turn.
pub const STALLED_PREFIX: &str = "stalled-";
/// How many times the orchestrator may send a stopped node back to work before the task waits for the user.
pub const STALL_ATTEMPTS: u32 = 3;
pub const STALL_INSTRUCT: &str = "instruct";
pub const STALL_CLOSE: &str = "close";
/// What a delivered node is told when nobody settled the case of its rest: the delivery is the user's.
pub const UNSETTLED_DELIVERY: &str = "Your delivery stays with the user for review: do nothing more until they write to you.";
pub const UNSETTLED_AFTER_MERGE: &str = "Nobody settled how your work after the merge goes on: do nothing more until the user writes to you.";
/// What a stopped node is told when nobody settled its case in time and it has attempts left.
pub const UNSETTLED_INSTRUCT: &str = "Nobody settled why you stopped. Go on with your task; if you cannot, ask the user or deliver what you have.";
/// The option of a card for a node that stopped past the limit that sends it back to its step.
pub const STOPPED_GO_ON: &str = "go-on";
/// The option that delivers its open pull request to the user as it is, without validating it.
pub const STOPPED_REVIEW_AS_IS: &str = "review-as-is";
/// The option that cancels its task.
pub const STOPPED_CANCEL: &str = "cancel";
/// What the delivery card of a pull request the user chose to review as it is says.
pub const NOT_VALIDATED_RESULT: &str = "Its node stopped more times than Alondra allows before delivering it, and you chose to review it as it is: this pull request was not validated.";
/// What the node is told when the user chose to review its pull request as it is.
pub const REVIEWED_AS_IS: &str = "The user reviews your open pull request as it is: do nothing more until they write to you.";
/// Who answers a case Alondra settles itself.
pub const UNSETTLED_RESPONDER: &str = "alondra";
/// The longest instruction or result a settlement carries.
pub const STALL_TEXT_MAX: usize = 4000;

/// How a stopped node is settled: a concrete instruction it gets, never words alone. A case nobody
/// settled in time Alondra settles itself: it instructs the node to go on, or, past the limit,
/// leaves it `Unsettled` and its task waits for the user. `Close` decodes for cases an older
/// version stored with the option to close, and is always refused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StallOutcome {
    Instruct { text: String },
    Close { result: String },
    Unsettled,
}
impl StallOutcome {
    pub fn option_id(&self) -> &'static str {
        match self {
            Self::Instruct { .. } | Self::Unsettled => STALL_INSTRUCT,
            Self::Close { .. } => STALL_CLOSE,
        }
    }
    pub fn written(&self) -> Option<(&'static str, &str)> {
        match self {
            Self::Instruct { text } => Some(("instruction", text)),
            Self::Close { result } => Some(("result", result)),
            Self::Unsettled => None,
        }
    }
}

/// The case of `turn`, the root turn of execution `generation` of `task`, in the grammar of card ids.
pub fn stalled_card_id(task: &TaskId, generation: u64, turn: &str) -> InteractionId {
    let id = turn_ended_card_id(task, generation, turn);
    stalled_in_place_of(&id)
}

/// The case that takes the place of the card a turn end named before stops went to the orchestrator.
pub fn stalled_in_place_of(card: &InteractionId) -> InteractionId {
    let rest = card.0.strip_prefix(TURN_ENDED_PREFIX).or_else(|| card.0.strip_prefix(STALLED_PREFIX)).unwrap_or(&card.0);
    InteractionId(format!("{STALLED_PREFIX}{rest}"))
}

/// Whether `i` is a case Alondra opened for the orchestrator about a stopped node.
pub fn is_stall_case(i: &Interaction) -> bool {
    i.system_card == Some(SystemCard::Stalled) && i.author == Author::System && i.recipient == Recipient::Orchestrator
}

/// Whether a stop of the task `lifecycle` follows opens a case at once instead of waking its node:
/// Alondra already woke it `EMPTY_TURN_WAKES` times in a row with nothing new since.
pub fn stalled_before(lifecycle: &alondra_domain::TaskLifecycle) -> bool {
    lifecycle.empty_turns() >= EMPTY_TURN_WAKES
}

impl DomainState {
    /// Whether `i` is a case about a stopped node still waiting for someone to settle it. A case an
    /// older version closed while the task's PR was open stays open until Alondra delivers the PR,
    /// and nobody settles it again.
    pub fn unsettled_stall(&self, i: &Interaction) -> bool {
        is_stall_case(i) && self.open(i) && !match &i.scope {
            Scope::Task { task_id } => self.tasks.get(task_id).is_some_and(|t| matches!(t.open_pr, Some(OpenPrPending::Deliver { .. }))),
            Scope::Orchestrator { .. } => false,
        }
    }
}

pub fn stall_options() -> Vec<QuestionOption> {
    vec![QuestionOption {
        id: STALL_INSTRUCT.into(),
        label: "Tell it what to do".into(),
        description: Some("The node gets your instruction, one concrete next step, and goes on with its task.".into()),
    }]
}

/// A case about `task` for the orchestrator to settle.
pub(crate) fn stall_case(id: InteractionId, task: &TaskId, need: &str, body: String, revision: u64) -> Interaction {
    Interaction {
        attachments: vec![],
        id,
        scope: Scope::Task { task_id: task.clone() },
        author: Author::System,
        recipient: Recipient::Orchestrator,
        body,
        blocking: true,
        subject: None,
        payload: InteractionPayload::Question { options: stall_options(), answer: None },
        revision,
        order: revision,
        withdrawn: false,
        card: CardSpec::new(CardKind::Decide, clip(need, CardSpec::NEED_MAX)),
        clarification: None, snoozed_until: None, resurfaced_at_revision: None, system_card: Some(SystemCard::Stalled), shortened: false,
    }
}

const LACKS_HEADING: &str = "\n\nWhat it lacks: ";
const SAID_HEADING: &str = "\n\nWhat it said last:\n\n";
const SAID_NOTHING: &str = "\n\nIt said nothing.";

/// The card a task whose node stopped past the limit waits for the user on: what it lacks, the
/// node's last words and how it goes on.
pub fn stopped_card(id: InteractionId, task: &TaskId, title: &str, lacks: &str, said: Option<&str>, open_pr: Option<&str>, revision: u64) -> Interaction {
    let need = fit_title(title, CardSpec::TITLED_NEED_MAX, |title| format!("“{title}” stopped and waits for you: choose how it goes on"));
    let said = said.map_or_else(|| SAID_NOTHING.to_owned(), |said| format!("{SAID_HEADING}{said}"));
    let body = format!("The node of “{title}” stopped {} times without a result or a question, after Alondra woke it and the orchestrator sent it back to work. Alondra stopped it: nothing is cancelled, closed or delivered and no new agent takes the task until you choose.{LACKS_HEADING}{lacks}{said}", STALL_ATTEMPTS + 1);
    let mut options = vec![QuestionOption {
        id: STOPPED_GO_ON.into(),
        label: "Let it go on".into(),
        description: Some("The node goes back to its step with what you write, and its count of stops starts again.".into()),
    }];
    if let Some(pr) = open_pr {
        options.push(QuestionOption {
            id: STOPPED_REVIEW_AS_IS.into(),
            label: "Review the pull request as it is".into(),
            description: Some(format!("Its pull request {pr} reaches you for review as it is, saying it was not validated; no validator starts.")),
        });
    }
    options.push(QuestionOption {
        id: STOPPED_CANCEL.into(),
        label: CANCEL_TASK_LABEL.into(),
        description: Some("The task ends, and its pull request, if it has one you have not seen, is closed on GitHub.".into()),
    });
    Interaction {
        attachments: vec![],
        id,
        scope: Scope::Task { task_id: task.clone() },
        author: Author::System,
        recipient: Recipient::User,
        body: need.clone(),
        blocking: true,
        subject: None,
        payload: InteractionPayload::Question { options, answer: None },
        revision,
        order: revision,
        withdrawn: false,
        card: CardSpec::new(CardKind::Decide, clip(&need, CardSpec::NEED_MAX))
            .why("Its node keeps stopping without saying why. Let it go on with what you write, review its work as it is, or cancel the task.")
            .content(ContentKind::Report, body),
        clarification: None, snoozed_until: None, resurfaced_at_revision: None, system_card: Some(SystemCard::TurnEnded), shortened: false,
    }
}

/// What the card of a node stopped past the limit keeps of what it lacks and of its last words.
pub fn stopped_card_parts(i: &Interaction) -> Option<(&str, Option<&str>)> {
    let body = &i.card.content.as_ref()?.body;
    let rest = body.split_once(LACKS_HEADING)?.1;
    Some(match rest.rsplit_once(SAID_HEADING) {
        Some((lacks, said)) => (lacks, Some(said)),
        None => (rest.strip_suffix(SAID_NOTHING).unwrap_or(rest), None),
    })
}

/// Whether `i` is the card of a task whose node stopped past the limit.
pub fn is_stopped_card(i: &Interaction) -> bool {
    i.system_card == Some(SystemCard::TurnEnded) && i.recipient == Recipient::User
        && matches!(&i.payload, InteractionPayload::Question { options, .. } if options.iter().any(|option| option.id == STOPPED_GO_ON))
}

impl DomainState {
    /// The case the lifecycle of `task` now waits on, `card`, goes to the orchestrator.
    pub fn open_stall(&mut self, task: &TaskId, card: InteractionId, effects: &mut Vec<DomainEffect>) -> Result<()> {
        let why = self.empty_turn(task);
        self.open_stall_on(task, card, why, effects)
    }

    /// The case `card` of `task`, whose node stopped for `why`, goes to the orchestrator.
    pub fn open_stall_on(&mut self, task: &TaskId, card: InteractionId, why: EmptyTurn, effects: &mut Vec<DomainEffect>) -> Result<()> {
        let Some(t) = self.tasks.get_mut(task) else { return Ok(()) };
        t.stalls += 1;
        let (number, title) = (t.stalls, t.title.clone());
        let delivered = !matches!(why, EmptyTurn::Unexplained | EmptyTurn::UnpresentedPr { .. } | EmptyTurn::PlanSentBack | EmptyTurn::UnrecordedValidation { .. } | EmptyTurn::Contradicted(_) | EmptyTurn::WaitEnded { .. }
            | EmptyTurn::SessionEnded { after_merge: None, .. } | EmptyTurn::Failed { .. });
        let contradicted = matches!(why, EmptyTurn::Contradicted(_));
        let waits_for_review = self.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.phase() == alondra_domain::TaskPhase::Delivered)
            && !self.delivery_sent_back(task);
        if number > STALL_ATTEMPTS && !waits_for_review && self.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.card_owner(&card) == Some(alondra_domain::Owner::User)) {
            return self.stop_for_the_user(task, card, &why, effects);
        }
        let why = why.stall_text();
        let delivery = if delivered {
            " Its delivery stays with the user while you settle it: instruct sends the node back to its step, and a case nobody settles leaves the delivery with the user."
        } else {
            ""
        };
        let outcomes = format!("This is case {number} of {STALL_ATTEMPTS} since the task last moved on. Settle it with instruct: one concrete next step the node gets. A stop never closes a task: a task is cancelled on purpose with cancel_task. If it stops again after case {STALL_ATTEMPTS}, its task waits for the user.");
        let stop = if contradicted {
            format!("The node of Task “{title}” ({task}) cannot go on by itself. {why}")
        } else {
            format!("The node of Task “{title}” ({task}) stopped with nothing that explains its next step: no result, no question, no work of its own running and nothing it waits for. {why} Alondra already handed it back its turn {EMPTY_TURN_WAKES} times in a row with what happened.")
        };
        let body = format!(
            "{stop} \
             This is never a question for the user: read its mission, its last words and its worktree below, and settle it with settle_stall(case_id: \"{card}\", task_id: \"{task}\", outcome). {outcomes}{delivery}");
        let need = fit_title(&title, CardSpec::TITLED_NEED_MAX, |title| format!("“{title}” stopped without a result or a question: settle how it goes on"));
        self.insert_system_card(stall_case(card.clone(), task, &need, body, self.revision + 1))?;
        effects.push(DomainEffect::NotifyOrchestrator { interaction_id: Some(card), request_id: None });
        Ok(())
    }

    /// Whether the next stop of `task` that is not handed back to its node waits for the user
    /// instead of opening a case: it is past the limit of cases and no delivery waits for the user.
    pub fn stops_for_the_user(&self, task: &TaskId) -> bool {
        self.tasks.get(task).is_some_and(|t| t.stalls >= STALL_ATTEMPTS)
            && self.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.phase() != alondra_domain::TaskPhase::Delivered || self.delivery_sent_back(task))
    }

    /// The node of `task` stopped past the limit, for `why`: it stays at rest, so its host ends,
    /// and the task waits for the user on `card`, which takes the place of a case of the same id.
    pub fn stop_for_the_user(&mut self, task: &TaskId, card: InteractionId, why: &EmptyTurn, effects: &mut Vec<DomainEffect>) -> Result<()> {
        let Some(t) = self.tasks.get(task) else { return Ok(()) };
        let said = t.agent_id.as_ref().and_then(|agent| self.last_words.get(agent)).map(String::as_str);
        let pr = self.undelivered_pr(t).map(|pr| format!("{}#{}", pr.repository, pr.number));
        let stopped = stopped_card(card.clone(), task, &t.title, &why.stall_text(), said, pr.as_deref(), self.revision + 1);
        if self.interactions.contains_key(&card) {
            self.interactions.insert(card.clone(), stopped);
        } else {
            self.insert_system_card(stopped)?;
        }
        self.invalidate(task);
        effects.push(DomainEffect::NotifyUser { task_id: Some(task.clone()), interaction_id: card });
        Ok(())
    }

    /// The case `case_id` of `task` the orchestrator, or Alondra once nobody settled it in time, may settle with `outcome` now.
    pub fn settle_stall_guard(&self, actor: &Actor, case_id: &InteractionId, task: &TaskId, outcome: &StallOutcome) -> Result<()> {
        self.fence(actor)?;
        match (actor, outcome) {
            (Actor::System, StallOutcome::Unsettled | StallOutcome::Instruct { .. }) | (Actor::Orchestrator { .. }, StallOutcome::Instruct { .. }) => {}
            (Actor::Orchestrator { .. }, StallOutcome::Close { .. }) => return refuse("stall_never_closes", "outcome.kind",
                "A node that stops is never closed: settle the case with instruct, one concrete next step the node gets. A task is cancelled on purpose with cancel_task."),
            (Actor::Orchestrator { .. }, StallOutcome::Unsettled) => return refuse("invalid_input", "outcome.kind", "Settle it with instruct"),
            _ => return fail("forbidden", "Only the orchestrator settles a stopped node"),
        }
        let i = self.interaction(case_id)?;
        if !is_stall_case(i) || i.scope != (Scope::Task { task_id: task.clone() }) {
            return refuse("invalid_action_for_kind", "case_id", &format!("{case_id} is not a case about a stopped node of task {task}: answer other questions with answer_question"));
        }
        if !self.unsettled_stall(i) || !self.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.cards().iter().any(|(held, _)| *held == case_id)) {
            return refuse("stall_settled", "case_id", "This case is already settled, or the node went on without it: nothing is left to settle");
        }
        if let Some((what, text)) = outcome.written()
            && (text.trim().is_empty() || text.trim().len() > STALL_TEXT_MAX) {
            return refuse("invalid_input", "outcome", &format!("Write the {what} in 1 to {STALL_TEXT_MAX} bytes"));
        }
        if matches!(outcome, StallOutcome::Instruct { .. }) && self.tasks.get(task).is_some_and(|t| t.stalls > STALL_ATTEMPTS) {
            return refuse("stall_limit", "outcome.kind", &format!(
                "The node of task {task} stopped again after {STALL_ATTEMPTS} instructions: its task waits for the user, who decides how it goes on"));
        }
        Ok(())
    }



}
