// implements: task-screens
//! One task in the words of the Tasks list: one of seven states, the one reason that explains it, since when that
//! reason holds, and the block of the list it belongs to. The state is read from the task's `Situation`, computed
//! once in core; nothing here decides it again.
use super::{
    Icon, LiveHold, LivePauseReason, RenderContext, Tone, common,
    text::{t, t as tr, tf},
    now_fact::{NowFact, now_fact},
};
use alondra_domain::LiveState;
use alondra_domain_model::{
    Attention, CameBack, Delivery, Doing, RunningReason, Tally, TaskReading, Instruction, InteractionId, PrState, Situation, StallClosing, Task,
    TaskEnding, TaskId, TaskPriority, WaitReason, WaitsFor,
};
use alondra_domain_model::AlondraStep as Step;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Block {
    /// It waits for something from the user.
    ForYou,
    InProgress,
    Waiting,
    Ended,
}

/// The only seven states a task shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum StateLabel {
    NeedsYou,
    Delivered,
    Working,
    Waiting,
    Paused,
    Finished,
    Cancelled,
}

impl StateLabel {
    pub(super) const ALL: [Self; 7] = [Self::NeedsYou, Self::Delivered, Self::Working, Self::Waiting, Self::Paused, Self::Finished, Self::Cancelled];

    pub(super) fn text(self, lang: super::Lang) -> &'static str {
        match self {
            Self::NeedsYou => t!(lang, "Needs you", "Te necesita"),
            Self::Delivered => t!(lang, "Delivered", "Entregada"),
            Self::Working => t!(lang, "Working", "Trabajando"),
            Self::Waiting => t!(lang, "Waiting", "En espera"),
            Self::Paused => t!(lang, "Paused", "Pausada"),
            Self::Finished => t!(lang, "Finished", "Terminada"),
            Self::Cancelled => t!(lang, "Cancelled", "Cancelada"),
        }
    }

    pub(super) fn key(self) -> &'static str {
        match self {
            Self::NeedsYou => "needs_you",
            Self::Delivered => "delivered",
            Self::Working => "working",
            Self::Waiting => "waiting",
            Self::Paused => "paused",
            Self::Finished => "done",
            Self::Cancelled => "cancelled",
        }
    }
}

/// Fields are private so the only way to a «Waiting» presentation is `StateFact::Waiting`, which carries its reason.
pub(super) struct Presentation {
    label: StateLabel,
    state: String,
    tone: Tone,
    icon: Icon,
    fact: Option<String>,
    reason: Option<String>,
    since: Option<String>,
    block: Block,
    tally: Tally,
    queue: Option<usize>,
    fact_in_state: bool,
}

enum StateFact {
    Working(NowFact),
    NeedsYou(String),
    Delivered(String),
    Waiting(String),
    Paused(String),
    Finished(String),
    Cancelled(String),
}

impl Presentation {
    pub(super) fn label(&self) -> StateLabel { self.label }
    pub(super) fn state(&self) -> &str { &self.state }
    pub(super) fn tone(&self) -> Tone { self.tone }
    pub(super) fn icon(&self) -> Icon { self.icon }
    pub(super) fn fact(&self) -> Option<&str> { self.fact.as_deref() }
    pub(super) fn since(&self) -> Option<&str> { self.since.as_deref() }
    pub(super) fn block(&self) -> Block { self.block }
    /// What the header counts it as.
    pub(super) fn tally(&self) -> Tally { self.tally }
    /// Its place in the gate's queue, whatever its situation.
    pub(super) fn queue(&self) -> Option<usize> { self.queue }
    /// What the list says beside the state.
    pub(super) fn reason(&self) -> Option<&str> { self.reason.as_deref() }
    /// Its fact belongs beside its state on the task's screen too, though it is in progress.
    pub(super) fn fact_in_state(&self) -> bool { self.fact_in_state }

    #[cfg(test)]
    pub(super) fn since_for_test(mut self, at: &str) -> Self {
        self.since = Some(at.into());
        self
    }

    /// A task on its own slot while Alondra does something for it reads as working, and still says what.
    fn on_its_slot(self, lang: super::Lang) -> Self {
        let label = StateLabel::Working;
        Self { label, state: label.text(lang).into(), tone: Tone::Accent, icon: Icon::Mission, block: Block::InProgress, fact_in_state: true, ..self }
    }

    /// A task in the gate's queue says its place first, whatever else it says.
    fn in_the_queue(self, queued: &super::LiveQueued, lang: super::Lang) -> Self {
        let place = place_text(queued, lang);
        let placed = |said: Option<String>| Some(match said.as_deref().map(|said| said.trim_start_matches(" · ")).filter(|said| !said.is_empty()) {
            Some(said) => format!("{place} · {said}"),
            None => place.clone(),
        });
        Self { queue: Some(queued.position), fact: placed(self.fact), reason: placed(self.reason), ..self }
    }

    fn new(state: StateFact, tone: Tone, block: Block, lang: super::Lang) -> Self {
        let (label, fact) = match state {
            StateFact::Working(now) => (StateLabel::Working, Some(now.text(lang))),
            StateFact::NeedsYou(fact) => (StateLabel::NeedsYou, Some(fact)),
            StateFact::Delivered(fact) => (StateLabel::Delivered, Some(fact)),
            StateFact::Waiting(fact) => (StateLabel::Waiting, Some(fact)),
            StateFact::Paused(fact) => (StateLabel::Paused, Some(fact)),
            StateFact::Finished(fact) => (StateLabel::Finished, Some(fact)),
            StateFact::Cancelled(fact) => (StateLabel::Cancelled, Some(fact)),
        };
        let icon = match label {
            StateLabel::Working => Icon::Mission,
            StateLabel::NeedsYou => Icon::Action,
            StateLabel::Delivered => Icon::PullRequest,
            StateLabel::Finished => Icon::Check,
            StateLabel::Cancelled => Icon::Warning,
            StateLabel::Waiting | StateLabel::Paused => Icon::Task,
        };
        let reason = (label != StateLabel::Working).then(|| fact.clone()).flatten();
        Self { label, state: label.text(lang).into(), tone, icon, fact, reason, since: None, block, tally: Tally::Queued, queue: None, fact_in_state: false }
    }
}

/// The situation every label of the task reads: the domain's, told whether the gate queues the task.
pub(super) fn situation(task: &Task, context: &RenderContext<'_>) -> Situation {
    context.reading(&task.id).map_or(Situation::Waiting(WaitsFor::Slot), |read| read.situation)
        .queued_at_gate(common::gate_queued(task, context).is_some())
}

/// The place the task reads in the queue: next in line says nothing once its launch found no usage.
fn placed_in_queue<'a>(task: &Task, context: &'a RenderContext<'_>) -> Option<&'a super::LiveQueued> {
    let out_of_usage = context.live.launch_refusals.get(&task.id.0).is_some_and(|refusal| refusal.reason == "usage_exhausted");
    common::gate_queued(task, context).filter(|queued| !(out_of_usage && matches!(queued.hold, LiveHold::Next)))
}

/// The group the header, the Live Activity and the list count the task in, as its reading says.
pub(super) fn tally(task: &Task, context: &RenderContext<'_>) -> Option<Tally> {
    context.reading(&task.id).and_then(TaskReading::tally)
}

pub(super) fn present(task: &Task, context: &RenderContext<'_>) -> Presentation {
    let situation = situation(task, context);
    let mut presentation = classify(task, situation, context);
    presentation.tally = tally(task, context).unwrap_or(Tally::Queued);
    if let Some(queued) = placed_in_queue(task, context) {
        presentation = presentation.in_the_queue(queued, context.lang);
    }
    if presentation.tally == Tally::Working && presentation.label == StateLabel::Waiting {
        presentation = presentation.on_its_slot(context.lang);
    }
    if presentation.since.is_none() {
        presentation.since = task_since(task, context);
    }
    presentation
}

fn task_since(task: &Task, context: &RenderContext<'_>) -> Option<String> {
    context.live.task_since.get(&task.id.0).cloned()
        .or_else(|| context.live.task_history.get(&task.id.0).and_then(|history| history.last()).map(|step| step.at.clone()))
}

fn node_of<'a>(task: &Task, context: &'a RenderContext<'_>) -> Option<&'a super::LiveNode> {
    task.agent_id.as_ref().and_then(|id| context.live.nodes.iter().find(|node| node.agent_id == id.0))
}

/// «14:05» out of a local ISO time.
pub(super) fn clock(at: &str) -> &str {
    at.get(11..16).unwrap_or(at)
}

/// The moment the task's current step began, as a clock time.
fn since_clock(task: &Task, context: &RenderContext<'_>) -> Option<String> {
    node_of(task, context).and_then(|node| node.state_since.clone()).or_else(|| task_since(task, context)).map(|at| clock(&at).to_owned())
}

fn classify(task: &Task, situation: Situation, context: &RenderContext<'_>) -> Presentation {
    let lang = context.lang;
    match situation {
        Situation::Finished => Presentation::new(StateFact::Finished(done_fact(task, context)), Tone::Success, Block::Ended, lang),
        Situation::Cancelled => Presentation { fact_in_state: true,
            ..Presentation::new(StateFact::Cancelled(cancelled_fact(task, context)), Tone::Neutral, Block::Ended, lang) },
        Situation::NeedsYou => Presentation::new(StateFact::NeedsYou(open_questions(task, context).or_else(|| sign_in_fact(task, context))
                .unwrap_or_else(|| t!(lang, "Waiting for your answer", "Espera tu respuesta").into())), Tone::Warning, Block::ForYou, lang),
        Situation::Paused => Presentation::new(StateFact::Paused(paused_fact(task, context)), Tone::Neutral, Block::Waiting, lang),
        Situation::Delivered(delivery) => delivered(task, delivery, context),
        Situation::Working(doing) if doing != Doing::AfterMerge && context.domain.in_cleanup(task) => delivered(task, Delivery::Closing, context),
        Situation::Working(doing) => failed_merge(task, working(task, doing, context), context),
        Situation::Waiting(waits) => failed_merge(task, waiting(task, waits, context), context),
    }
}

fn cannot_start_fact(lang: super::Lang) -> &'static str {
    t!(lang, "Cannot start · Alondra is looking into it", "No arranca · Alondra lo revisa")
}

/// The line of a task in progress in the list: that it runs, the one reason it runs with, which
/// the read index carries for every client, and what else is known of it.
pub(super) fn running_line(task: &Task, presentation: &Presentation, context: &RenderContext<'_>) -> Option<String> {
    if !matches!(presentation.label, StateLabel::Working | StateLabel::Waiting | StateLabel::Paused) {
        return None;
    }
    let lang = context.lang;
    let place = placed_in_queue(task, context).map(|queued| place_text(queued, lang));
    if context.domain.cannot_start(&task.id) && !alondra_domain_model::runs_commands(task) {
        let fact = cannot_start_fact(lang);
        return Some(place.map_or_else(|| fact.to_owned(), |place| format!("{fact} · {place}")));
    }
    let reason = context.reading(&task.id)?.running?;
    if let Some(line) = failing_checks_line(task, reason, context) {
        return Some(line);
    }
    let phrase = running_phrase(task, reason, context);
    // A step of Alondra and an interrupted turn are said by what the task's fact names.
    let interrupted = reason == RunningReason::Paused
        && matches!(context.reading(&task.id).and_then(|read| read.live.as_ref()), Some(LiveState::Paused));
    let named_by_its_fact = presentation.reason().filter(|_| interrupted || reason == RunningReason::AlondraStep).map(str::to_owned);
    let (place, detail) = if named_by_its_fact.is_some() { (None, None) } else { (place, running_detail(task, reason, context)) };
    let phrase = named_by_its_fact.unwrap_or(phrase);
    let working = !matches!(reason, RunningReason::Disk | RunningReason::Memory | RunningReason::Turn | RunningReason::Update | RunningReason::Usage
        | RunningReason::ProviderApi | RunningReason::Github | RunningReason::Tasks | RunningReason::Paused);
    let mut line = match lang {
        super::Lang::Es if working => format!("En marcha · {phrase}"),
        super::Lang::Es => format!("En cola · {phrase}"),
        _ if working => format!("Running · {phrase}"),
        _ => format!("Queued · {phrase}"),
    };
    for said in place.into_iter().chain(detail).filter(|said| !said.is_empty()) {
        line = format!("{line} · {said}");
    }
    if presentation.label != StateLabel::Working
        && let Some((_, failure)) = context.reading(&task.id).and_then(|read| read.merge_failure.clone()) {
        line = format!("{line} · {}", tf!(lang, "Couldn't merge · {failure}", "No se pudo hacer merge · {failure}"));
    }
    Some(line)
}

/// The checks its node was told to fix, while it fixes them or waits for its turn to.
fn failing_checks_line(task: &Task, reason: RunningReason, context: &RenderContext<'_>) -> Option<String> {
    let lang = context.lang;
    let who = match reason {
        RunningReason::Working | RunningReason::AlondraStep => t!(lang, "its node is fixing it", "el nodo lo arregla"),
        RunningReason::Turn => t!(lang, "waits for its turn", "espera su turno"),
        _ => return None,
    };
    match context.domain.failing_checks(task)[..] {
        [] => None,
        [number] => Some(tf!(lang, "CI failing on #{number} · {who}", "CI en rojo en #{number} · {who}")),
        ref several => {
            let count = several.len();
            Some(tf!(lang, "CI failing on {count} PRs · {who}", "CI en rojo en {count} PR · {who}"))
        }
    }
}

fn running_phrase(task: &Task, reason: RunningReason, context: &RenderContext<'_>) -> String {
    let lang = context.lang;
    match reason {
        RunningReason::Working => t!(lang, "working", "trabajando"),
        RunningReason::Commands => return command_phrase(task, lang),
        RunningReason::Disk => t!(lang, "waits for room on the disk", "espera sitio en disco"),
        RunningReason::Memory => t!(lang, "waits for free memory", "espera memoria libre"),
        RunningReason::Turn => t!(lang, "waits for its turn", "espera su turno"),
        RunningReason::Update => return update_wait(task, lang),
        RunningReason::Usage => t!(lang, "waits for its account's usage limit", "espera el límite de uso de su cuenta"),
        RunningReason::ProviderApi => t!(lang, "waits for its provider's API", "espera a la API de su proveedor"),
        RunningReason::Github => t!(lang, "waits for GitHub", "espera a GitHub"),
        RunningReason::Tasks => return tasks_phrase(task, context),
        RunningReason::AlondraStep => t!(lang, "waits for a step of Alondra", "espera un paso de Alondra"),
        RunningReason::Paused => t!(lang, "paused by you", "la pausaste"),
    }.to_owned()
}

fn update_wait(task: &Task, lang: super::Lang) -> String {
    alondra_core::program_updates::held_turn(alondra_core::program_updates::program_of(task.provider), lang)
}

fn tasks_phrase(task: &Task, context: &RenderContext<'_>) -> String {
    let lang = context.lang;
    let pr = |number| tf!(lang, "waits for PR #{number} to merge", "espera al merge de la PR #{number}");
    match context.attention(task) {
        Attention::Wait(WaitReason::BlockedBy { task: blocker }) => {
            let title = context.domain.tasks.get(&blocker).map_or(blocker.0.as_str(), |blocker| blocker.title.as_str());
            return tf!(lang, "waits for «{title}»", "espera a «{title}»");
        }
        _ => {}
    }
    if let Some(stacked) = task.stack.as_ref().and_then(|stack| context.domain.pull_requests.get(&stack.pr_id)).filter(|pr| pr.state == PrState::Open) {
        return pr(stacked.number);
    }
    let waited: Vec<&str> = open_dependencies(task, context).iter().map(|waited| waited.title.as_str()).collect();
    if waited.is_empty() {
        return t!(lang, "waits for another task", "espera a otra tarea").into();
    }
    let titles = waited.iter().map(|title| format!("«{title}»")).collect::<Vec<_>>().join(", ");
    tf!(lang, "waits for {titles}", "espera a {titles}")
}

fn running_detail(task: &Task, reason: RunningReason, context: &RenderContext<'_>) -> Option<String> {
    let lang = context.lang;
    let queued = || common::gate_queued(task, context).map(|queued| queue_fact(task, queued, lang));
    let by_itself = || t!(lang, "resumes by itself", "se reanuda sola").to_owned();
    let detail = match reason {
        // The list does not move with what an open turn does: the task's own screen says that.
        RunningReason::Working | RunningReason::AlondraStep => return None,
        RunningReason::Commands | RunningReason::Tasks | RunningReason::Update => None,
        RunningReason::Turn => queued(),
        RunningReason::Disk => Some(common::held_for_disk(task, context).unwrap_or_else(by_itself)),
        RunningReason::Memory => Some(match common::paused(task, context).filter(|paused| paused.reason == LivePauseReason::Machine) {
            Some(_) => machine_fact(task, context),
            None => by_itself(),
        }),
        RunningReason::Github => Some(by_itself()),
        RunningReason::Usage => Some(usage_wait(task, context)),
        RunningReason::ProviderApi => Some(match common::paused(task, context).filter(|paused| matches!(paused.reason, LivePauseReason::ApiError | LivePauseReason::ApiOutage)) {
            Some(paused) => common::api_wait_label(paused, context),
            None => t!(lang, "retries by itself", "reintenta sola").to_owned(),
        }),
        RunningReason::Paused => common::paused(task, context).filter(|paused| paused.reason == LivePauseReason::User)
            .map(|paused| common::past_time(&paused.at, context, common::Past::At)),
    };
    if reason == RunningReason::Tasks {
        return detail;
    }
    match detail {
        Some(detail) => Some(with_pending(detail, task, context)),
        None => Some(with_pending(String::new(), task, context).trim_start_matches(" · ").to_owned()).filter(|pending| !pending.is_empty()),
    }
}

/// «running `cmd` · since 14:05», or «running 2 commands · `cmd` · since 14:05»: the commands its
/// node handed Alondra that still run, the first of them as it was given, and since when.
fn command_phrase(task: &Task, lang: super::Lang) -> String {
    let running: Vec<_> = task.command_runs.iter().flat_map(|run| run.commands.iter()).filter(|command| command.running()).collect();
    let Some(first) = running.first() else { return t!(lang, "running its commands", "ejecutando sus comandos").to_owned() };
    let first = format!("`{}`", first.text());
    let count = running.len();
    let mut phrase = if count > 1 {
        tf!(lang, "running {count} commands · {first}", "ejecutando {count} comandos · {first}")
    } else {
        tf!(lang, "running {first}", "ejecutando {first}")
    };
    if let Some(start) = running.iter().filter_map(|command| command.started.as_ref()).map(|started| started.at_ms).min() {
        let at = alondra_foundation::log::local_iso(start.div_euclid(1000), 0);
        let at = clock(&at);
        phrase = tf!(lang, "{phrase} · since {at}", "{phrase} · desde las {at}");
    }
    phrase
}

/// A PR that could not merge says why, whatever its node does about it.
fn failed_merge(task: &Task, presentation: Presentation, context: &RenderContext<'_>) -> Presentation {
    let lang = context.lang;
    match context.reading(&task.id).and_then(|read| read.merge_failure.clone()) {
        Some((_, reason)) => {
            let failure = tf!(lang, "Couldn't merge · {reason}", "No se pudo hacer merge · {reason}");
            if presentation.label == StateLabel::Working {
                let fact = format!("{failure} · {}", presentation.fact.as_deref().unwrap_or_default());
                return Presentation { fact: Some(fact), ..presentation };
            }
            Presentation { fact: Some(failure.clone()), reason: Some(failure), ..presentation }
        }
        None => presentation,
    }
}

pub(super) fn working(task: &Task, doing: Doing, context: &RenderContext<'_>) -> Presentation {
    let lang = context.lang;
    let node = node_of(task, context);
    let turn_since = node.and_then(|node| node.state_since.clone()).or_else(|| task_since(task, context));
    let since = turn_since.as_deref().unwrap_or("—");
    let now = now_fact(node, &doing, since, lang);
    let mut presentation = Presentation { fact_in_state: true,
        ..Presentation::new(StateFact::Working(now), Tone::Accent, Block::InProgress, lang) };
    if let Doing::Step(step) = doing {
        let fact = step_fact(task, step, context);
        return Presentation { fact: Some(fact.clone()), reason: Some(fact), ..presentation };
    }
    if doing == Doing::Commands {
        presentation.fact = Some(commands_fact(task, context));
    }
    let mut prefixes = Vec::new();
    if let Some(step) = node.and_then(|node| super::task_node::step(node, lang)) {
        prefixes.push(step);
    }
    if doing == Doing::AfterMerge {
        prefixes.push(task.wrap_up.post_merge_work.as_ref().map(|work| work.reason.clone())
            .unwrap_or_else(|| t!(lang, "Finishing after the merge", "Terminando tras el merge").into()));
    } else if let Some(instruction) = context.reading(&task.id).and_then(|read| read.handed_back) {
        prefixes.push(match instruction {
            Instruction::Changes => t!(lang, "Making changes", "Corrigiendo"),
            Instruction::Conflicts => t!(lang, "Resolving conflicts", "Resolviendo conflictos"),
            Instruction::Question | Instruction::Reply => t!(lang, "Answering you", "Respondiéndote"),
        }.into());
    }
    prefixes.extend(presentation.fact.take());
    presentation.fact = Some(prefixes.join(" · "));
    presentation
}

/// What Alondra does for the task before its node goes on, and since when.
fn step_fact(task: &Task, step: Step, context: &RenderContext<'_>) -> String {
    let lang = context.lang;
    let text = match step {
        Step::Starting => t!(lang, "Starting", "Arrancando").into(),
        Step::Delivering if context.domain.delivers_an_answer(&task.id) => t!(lang, "Alondra delivers your answer to it", "Alondra le entrega tu respuesta").into(),
        Step::Delivering => match context.reading(&task.id).and_then(|read| read.handed_back) {
            Some(Instruction::Changes) => t!(lang, "Alondra delivers your changes to it", "Alondra le entrega tus cambios"),
            Some(Instruction::Conflicts) => t!(lang, "Alondra delivers the PR's conflicts to it", "Alondra le entrega los conflictos de la PR"),
            _ => t!(lang, "Alondra delivers your message to it", "Alondra le entrega tu mensaje"),
        }.into(),
        Step::Waking => t!(lang, "Alondra tells it its work finished", "Alondra le avisa de que su trabajo acabó").into(),
        Step::Answering => answering_fact(task, context),
    };
    match since_clock(task, context) {
        Some(at) => tf!(lang, "{text} · since {at}", "{text} · desde las {at}"),
        None => text,
    }
}

fn waiting(task: &Task, waits: WaitsFor, context: &RenderContext<'_>) -> Presentation {
    let lang = context.lang;
    let waits = match waits {
        WaitsFor::Slot | WaitsFor::Machine if common::held_for_disk(task, context).is_some() => WaitsFor::Disk,
        other => other,
    };
    let mut listed = None;
    let disk = || t!(lang, "Disk space · resumes by itself", "Espacio en disco · se reanuda sola").to_owned();
    let fact = match waits {
        WaitsFor::Slot => {
            let (fact, queued) = slot_fact(task, context);
            if queued.is_some_and(|queued| !matches!(queued.hold, LiveHold::Disk { .. } | LiveHold::BuildDisk { .. })) {
                listed = Some(t!(lang, "Starts when there is room", "Arranca cuando haya sitio").into());
            }
            fact
        }
        WaitsFor::Machine => machine_fact(task, context),
        WaitsFor::Disk => {
            match (common::gate_queued(task, context), common::held_for_disk(task, context)) {
                (Some(queued), Some(_)) => queue_fact(task, queued, lang),
                (_, Some(held)) => held,
                _ => disk(),
            }
        }
        WaitsFor::Github => t!(lang, "GitHub · resumes by itself", "GitHub · se reanuda sola").into(),
        WaitsFor::Update => update_wait(task, lang),
        WaitsFor::Usage => usage_wait(task, context),
        WaitsFor::ProviderApi => match common::paused(task, context).filter(|paused| matches!(paused.reason, LivePauseReason::ApiError | LivePauseReason::ApiOutage)) {
            Some(paused) => common::api_wait_label(paused, context),
            None => {
                let provider = provider_name(task);
                tf!(lang, "{provider} API · retries by itself", "API de {provider} · reintenta sola")
            }
        },
        WaitsFor::Tasks => tasks_fact(task, context),
        WaitsFor::PlanReview => plan_review_fact(task, context),
        WaitsFor::CannotStart => cannot_start_fact(lang).into(),
        WaitsFor::Step(step) => match common::gate_queued(task, context).filter(|_| step == Step::Delivering) {
            Some(queued) => {
                let answer = context.domain.delivers_an_answer(&task.id);
                listed = Some(if answer {
                    t!(lang, "Your answer waits for a slot", "Tu respuesta espera hueco")
                } else {
                    t!(lang, "Your message waits for a slot", "Tu mensaje espera hueco")
                }.to_owned());
                let waits = if answer {
                    t!(lang, "your answer waits for a slot", "tu respuesta espera hueco")
                } else {
                    t!(lang, "your message waits for a slot", "tu mensaje espera hueco")
                };
                let held = queue_fact(task, queued, lang);
                if held.is_empty() { waits.to_owned() } else { format!("{held} · {waits}") }
            }
            None => step_fact(task, step, context),
        },
    };
    let pending = matches!(waits, WaitsFor::Slot | WaitsFor::Machine | WaitsFor::Disk | WaitsFor::Update | WaitsFor::Usage | WaitsFor::ProviderApi | WaitsFor::Github);
    let pending = |text: String| if pending { with_pending(text, task, context) } else { text };
    let reason = pending(listed.unwrap_or_else(|| fact.clone()));
    Presentation { reason: Some(reason), ..Presentation::new(StateFact::Waiting(pending(fact)), Tone::Neutral, Block::Waiting, lang) }
}

/// What the orchestrator has still to decide about the task, or Alondra's own next step.
fn answering_fact(task: &Task, context: &RenderContext<'_>) -> String {
    let lang = context.lang;
    if context.reading(&task.id).is_some_and(|read| read.plan_refusal.is_some()) {
        return t!(lang, "The orchestrator fixes its launch plan or cancels it", "El orquestador corrige su plan de arranque o la cancela").into();
    }
    if let Some(title) = context.reading(&task.id).and_then(|read| read.replanned_for.as_ref()).and_then(|dependency| context.domain.tasks.get(dependency)).map(|dependency| dependency.title.clone()) {
        return tf!(lang, "“{title}” was cancelled · the orchestrator decides what happens to it", "«{title}» se canceló · el orquestador decide qué hacer con ella");
    }
    t!(lang, "Alondra prepares its next step", "Alondra prepara su siguiente paso").into()
}

fn provider_name(task: &Task) -> &'static str {
    task.provider.display_name()
}

/// Why a task waits for a slot: its retry, the refusal that sent it back, or its place in the queue.
fn slot_fact<'a>(task: &Task, context: &'a RenderContext<'_>) -> (String, Option<&'a super::LiveQueued>) {
    let lang = context.lang;
    if context.reading(&task.id).is_some_and(|read| read.plan_refusal.is_some()) {
        return (t!(lang, "The orchestrator fixes its launch plan or cancels it", "El orquestador corrige su plan de arranque o la cancela").into(), None);
    }
    if let Some(queued) = placed_in_queue(task, context) {
        return (queue_fact(task, queued, lang), Some(queued));
    }
    let refusal = context.live.launch_refusals.get(&task.id.0).map(|refusal| match (refusal.reason.as_str(), refusal.detail.as_deref()) {
        ("workspace_untrusted", _) => t!(lang, "Claude Code doesn't trust its folder", "Claude Code no confía en su carpeta").into(),
        ("usage_exhausted", _) if context.live.waits_for_room => no_usage_left(lang).into(),
        ("usage_exhausted", _) if context.live.waits_for_session => no_account_available(lang).into(),
        ("usage_exhausted", _) => t!(lang, "Usage limit reached", "Límite de uso alcanzado").into(),
        ("worktrees_unavailable", _) => t!(lang, "Worktree folder unavailable", "Carpeta de worktrees no disponible").into(),
        ("disk_low", _) => t!(lang, "The disk is nearly full", "El disco está casi lleno").into(),
        _ => t!(lang, "Its launch failed", "Su lanzamiento falló").into(),
    });
    if let Some(super::LiveStartWait::Retry { at }) = context.live.start_waits.get(&task.id.0) {
        let at = clock(at);
        let retry = tf!(lang, "Trying again at {at}", "Reintento a las {at}");
        return (match refusal { Some(cause) => format!("{retry} · {cause}"), None => retry }, None);
    }
    if let Some(cause) = refusal {
        return (cause, None);
    }
    if let Some(error) = common::failed_launch(task, context) {
        return (if error.is_empty() {
            t!(lang, "The scheduled run could not launch it", "La ejecución programada no pudo lanzarla").into()
        } else {
            error.lines().next().unwrap_or(error).to_owned()
        }, None);
    }
    if common::node_closed(task, context) {
        return (t!(lang, "You closed its session before it delivered", "Cerraste su sesión sin que entregara").into(), None);
    }
    if let Some(waits) = chained(task, context) {
        return (waits, None);
    }
    let fact = match context.live.start_waits.get(&task.id.0) {
        Some(_) if context.live.waits_for_room => no_usage_left(lang),
        Some(_) if context.live.waits_for_session => no_account_available(lang),
        Some(_) if context.live.usage_exhausted.is_some() => t!(lang, "Usage limit reached · starts when it is back",
            "Límite de uso alcanzado · arranca cuando vuelva"),
        Some(_) => t!(lang, "Starts when there is room", "Arranca cuando haya sitio"),
        None => t!(lang, "Its session ended before it delivered", "Su sesión terminó sin que entregara"),
    };
    (fact.into(), None)
}

fn no_usage_left(lang: super::Lang) -> &'static str {
    t!(lang, "No usage left · starts once an account has room", "Sin margen de uso · arranca cuando una cuenta tenga margen")
}

fn no_account_available(lang: super::Lang) -> &'static str {
    t!(lang, "No provider account is available · check Accounts", "No hay ninguna cuenta de proveedor disponible · revisa Cuentas")
}

/// «2nd of 3»: the place of a task in the gate's queue.
fn place_text(queued: &super::LiveQueued, lang: super::Lang) -> String {
    let place = common::ordinal(queued.position, lang);
    let of = queued.of;
    tf!(lang, "{place} of {of}", "{place} de {of}")
}

/// What holds a task in the queue, said beside its place: «6 of 6 slots taken», or that it goes next.
fn queue_fact(task: &Task, queued: &super::LiveQueued, lang: super::Lang) -> String {
    match &queued.hold {
        LiveHold::Next if queued.position == 1 => t!(lang, "starts within a minute", "arranca en menos de un minuto").into(),
        LiveHold::Slots { working, limit, back } => slots_fact(*working, *limit, *back, lang),
        disk @ (LiveHold::Disk { .. } | LiveHold::BuildDisk { .. }) => common::disk_fact(disk, lang).unwrap_or_default(),
        LiveHold::Memory { .. } => with_priority(task, t!(lang, "the Mac is short of memory", "el Mac va justo de memoria").into(), lang),
        LiveHold::Cpu { .. } => with_priority(task, t!(lang, "the Mac is very busy", "el Mac está muy cargado").into(), lang),
        LiveHold::Next => priority(task, lang).unwrap_or_default(),
        LiveHold::Update { program } => tf!(lang, "waits for {program} to be updated", "espera a que se actualice {program}", program = program),
    }
}

/// «5 of 5 slots taken · 1 more back from your answer»: never more slots taken than there are, and the
/// tasks that work beyond them told apart.
fn slots_fact(working: usize, limit: u32, back: Option<CameBack>, lang: super::Lang) -> String {
    let taken = working.min(limit as usize);
    let slots = tf!(lang, "{taken} of {limit} slots taken", "{taken} de {limit} huecos ocupados");
    let more = match (working - taken, back) {
        (0, _) => return slots,
        (1, Some(CameBack::Answer)) => t!(lang, "1 more back from your answer", "1 más que volvió de tu respuesta").to_owned(),
        (more, Some(CameBack::Answer)) => tf!(lang, "{more} more back from your answer", "{more} más que volvieron de tu respuesta"),
        (1, Some(CameBack::Pause)) => t!(lang, "1 more back from a pause", "1 más que volvió de una pausa").to_owned(),
        (more, Some(CameBack::Pause)) => tf!(lang, "{more} more back from a pause", "{more} más que volvieron de una pausa"),
        (1, None) => t!(lang, "1 more until its next pause", "1 más hasta que haga una pausa").to_owned(),
        (more, None) => tf!(lang, "{more} more until their next pause", "{more} más hasta que hagan una pausa"),
    };
    format!("{slots} · {more}")
}

fn machine_fact(task: &Task, context: &RenderContext<'_>) -> String {
    let lang = context.lang;
    let declared = |reason: &str| Some(reason.trim().trim_end_matches('.')).filter(|reason| !reason.is_empty()).map(str::to_owned);
    if let Some(paused) = common::paused(task, context) {
        let since = common::past_time(&paused.at, context, common::Past::Since);
        return match paused.reason {
            LivePauseReason::Machine => paused.waits_for.as_deref().and_then(declared)
                .map_or_else(|| tf!(lang, "Waits for the Mac {since}", "Espera al Mac {since}"), |reason| format!("{reason} · {since}")),
            _ => tf!(lang, "Mac memory {since} · resumes by itself", "Memoria del Mac {since} · se reanuda sola"),
        };
    }
    t!(lang, "Mac memory · resumes by itself", "Memoria del Mac · se reanuda sola").into()
}

/// The provider and account whose usage limit holds the task, and the event that ends it.
fn usage_wait(task: &Task, context: &RenderContext<'_>) -> String {
    let lang = context.lang;
    let provider = provider_name(task);
    let account = task.account_key();
    let sharing = context.domain.accounts.iter().filter(|status| status.provider == account.provider).count() > 1;
    let name = context.domain.accounts.iter().find(|status| status.provider == account.provider && status.id == account.account)
        .map(|status| status.name.as_str()).filter(|_| sharing);
    let model = context.domain.task_pool(&task.id).and(task.selection.as_ref()).and_then(|selection| selection.effective.as_ref()).map(|effective| effective.model.model.as_str());
    let who = match (name, model) {
        (Some(name), Some(model)) => format!("{provider} ({name} · {model})"),
        (Some(only), None) | (None, Some(only)) => format!("{provider} ({only})"),
        (None, None) => provider.to_owned(),
    };
    match context.live.task_usage_until.get(&task.id.0).and_then(|until| until.get(11..16)) {
        Some(until) => tf!(lang, "{who} limit until {until}", "Límite de {who} hasta las {until}"),
        None => tf!(lang, "{who} limit · goes on when the account has room", "Límite de {who} · sigue cuando la cuenta tenga margen"),
    }
}

fn paused_fact(task: &Task, context: &RenderContext<'_>) -> String {
    let lang = context.lang;
    let read = context.reading(&task.id);
    if matches!(read.and_then(|read| read.live.as_ref()), Some(LiveState::Paused)) {
        return t!(lang, "Turn interrupted. Send a message to continue.", "Turno interrumpido. Envía un mensaje para continuar.").into();
    }
    let by_user = common::paused(task, context).filter(|paused| paused.reason == LivePauseReason::User);
    let fact = match by_user {
        Some(paused) => {
            let at = common::past_time(&paused.at, context, common::Past::At);
            tf!(lang, "You paused it {at}", "La pausaste {at}")
        }
        None => t!(lang, "You paused it", "La pausaste").into(),
    };
    with_pending(fact, task, context)
}

fn delivered(task: &Task, delivery: Delivery, context: &RenderContext<'_>) -> Presentation {
    let lang = context.lang;
    match delivery {
        Delivery::ForReview => {
            let fact = match review_fact(task, context) {
                Some(fact) => tf!(lang, "For review · {fact}", "Para revisar · {fact}"),
                None => t!(lang, "For review", "Para revisar").into(),
            };
            let block = if context.reading(&task.id).is_some_and(|read| read.for_you()) { Block::ForYou } else { Block::InProgress };
            Presentation { fact_in_state: true, ..Presentation::new(StateFact::Delivered(fact), Tone::Info, block, lang) }
        }
        Delivery::Blocked => Presentation { fact_in_state: true,
            ..Presentation::new(StateFact::Delivered(tasks_fact(task, context)), Tone::Info, Block::Waiting, lang) },
        Delivery::Closing => {
            if let Some(fact) = super::failed_update::fact(task, context) {
                return Presentation { fact_in_state: true, ..Presentation::new(StateFact::Delivered(fact), Tone::Warning, Block::InProgress, lang) };
            }
            let fact = if task.wrap_up.asked_at.is_some() {
                t!(lang, "Cleaning up before closing", "Limpiando antes de cerrar")
            } else {
                t!(lang, "Accepted · Alondra merges its PR", "Aceptada · Alondra hace merge de su PR")
            };
            Presentation { fact_in_state: true, ..Presentation::new(StateFact::Delivered(fact.into()), Tone::Success, Block::InProgress, lang) }
        }
    }
}

fn cancelled_fact(task: &Task, context: &RenderContext<'_>) -> String {
    let lang = context.lang;
    if let Some(result) = stall_result(task, lang) {
        return result;
    }
    if task.ending == Some(TaskEnding::Cancelling) {
        return if task.agent_id.is_some() && task.wrap_up.node.is_none() {
            t!(lang, "Alondra closes its node", "Alondra cierra su nodo")
        } else {
            t!(lang, "Alondra removes what it left", "Alondra retira lo que dejó")
        }.into();
    }
    cancel_reason(task, context)
}

pub(super) fn cancel_reason(task: &Task, context: &RenderContext<'_>) -> String {
    context.live.cancel_reasons.get(&task.id.0).map(|reason| naming_tasks(reason.trim(), context)).filter(|reason| !reason.is_empty())
        .unwrap_or_else(|| t!(context.lang, "No reason recorded", "Sin motivo registrado").into())
}

/// Text someone wrote, with each task id in it as that task's title; an id no task has stays as written.
fn naming_tasks(text: &str, context: &RenderContext<'_>) -> String {
    let of_an_id = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    let mut named = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        let (word, after) = rest.split_at(rest.find(|c| !of_an_id(c)).unwrap_or(rest.len()));
        match context.domain.tasks.get(&TaskId(word.into())).filter(|_| word.starts_with("t-")) {
            Some(task) => {
                let title = &task.title;
                named.push_str(&tf!(context.lang, "“{title}”", "«{title}»"));
            }
            None => named.push_str(word),
        }
        let (between, next) = after.split_at(after.find(of_an_id).unwrap_or(after.len()));
        named.push_str(between);
        rest = next;
    }
    named
}

/// What a task waits for from other tasks: their PR to merge, or the tasks themselves.
/// «Running 2 commands · `bazelisk test //crates/core:core_test` · since 14:05»: how many commands
/// Alondra runs for the node, the first of them and when it started.
pub(super) fn commands_fact(task: &Task, context: &RenderContext<'_>) -> String {
    let lang = context.lang;
    let running: Vec<_> = task.command_runs.iter().flat_map(|run| run.commands.iter()).filter(|command| command.running()).collect();
    let count = running.len();
    let mut fact = if count == 1 {
        t!(lang, "Running 1 command", "Ejecuta 1 comando").to_owned()
    } else {
        tf!(lang, "Running {count} commands", "Ejecuta {count} comandos")
    };
    if let Some(first) = running.first() {
        fact = format!("{fact} · `{}`", first.text());
    }
    if let Some(start) = running.iter().filter_map(|command| command.started.as_ref()).map(|started| started.at_ms).min() {
        let at = alondra_foundation::log::local_iso(start.div_euclid(1000), 0);
        let at = clock(&at);
        fact = tf!(lang, "{fact} · since {at}", "{fact} · desde las {at}");
    }
    fact
}

fn tasks_fact(task: &Task, context: &RenderContext<'_>) -> String {
    let lang = context.lang;
    match context.attention(task) {
        Attention::Wait(WaitReason::BlockedBy { task: blocker }) => {
            let title = context.domain.tasks.get(&blocker).map_or(blocker.0.as_str(), |blocker| blocker.title.as_str());
            return tf!(lang, "Waits for “{title}”", "Espera a «{title}»");
        }
        _ => {}
    }
    if let Some(pr) = task.stack.as_ref().and_then(|stack| context.domain.pull_requests.get(&stack.pr_id)).filter(|pr| pr.state == PrState::Open) {
        let number = pr.number;
        return tf!(lang, "Waits for PR #{number} to merge", "Espera al merge de la PR #{number}");
    }
    chained(task, context).unwrap_or_else(|| t!(lang, "Waits for another task", "Espera a otra tarea").into())
}

/// The sign-in a task waits for on a card shared with the other tasks held by the same thing.
fn sign_in_fact(task: &Task, context: &RenderContext<'_>) -> Option<String> {
    let lang = context.lang;
    let held = context.index.cards_of_task(&task.id).iter().rev().find_map(|id| {
        let card = context.domain.interactions.get(id).filter(|card| card.author == alondra_domain_model::Author::System && context.domain.open(card))?;
        alondra_domain_model::ProviderHold::of(card)
    });
    if held == Some(alondra_domain_model::ProviderHold::SignedOut) {
        return Some(t!(lang, "Waiting for you to sign in to Claude", "Espera a que inicies sesión en Claude").into());
    }
    let waiting = context.index.mcp_wait_of_task(&task.id)?;
    let name = waiting.server.name.as_str();
    Some(tf!(lang, "Waiting for you to sign in to {name}", "Espera a que inicies sesión en {name}"))
}

/// What a task that needs the user asks: its one open question, or how many it has.
fn open_questions(task: &Task, context: &RenderContext<'_>) -> Option<String> {
    let lang = context.lang;
    let pending: Vec<_> = context.waiting_cards_of(&task.id).collect();
    match pending.as_slice() {
        [] => None,
        [one] if !one.card.effective_title().trim().is_empty() => {
            let interaction = one.id.strip_prefix("interaction:").and_then(|id| context.domain.interactions.get(&InteractionId(id.into())));
            if interaction.is_some_and(|interaction| context.domain.holds.get(&interaction.id) == Some(&alondra_domain_model::Hold::Plan)) {
                return Some(t!(lang, "Review the plan", "Revisa el plan").into());
            }
            if let Some(said) = interaction.and_then(super::card::node_words) {
                return Some(tf!(lang, "“{said}”", "«{said}»"));
            }
            if let Some((need, _)) = interaction.and_then(|interaction| super::card::own_text(interaction, context.domain, lang)) {
                return Some(need);
            }
            let need = one.card.effective_title().trim();
            Some(tf!(lang, "“{need}”", "«{need}»"))
        }
        [_] => Some(t!(lang, "1 open question", "1 pregunta abierta").into()),
        many => {
            let count = many.len();
            Some(tf!(lang, "{count} open questions", "{count} preguntas abiertas"))
        }
    }
}


/// What a paused task's node still owes the user, when its delivery went back to it.
fn with_pending(fact: String, task: &Task, context: &RenderContext<'_>) -> String {
    let lang = context.lang;
    let pending = match context.reading(&task.id).and_then(|read| read.handed_back) {
        Some(Instruction::Changes) => t!(lang, "has your changes pending", "tiene pendientes tus cambios"),
        Some(Instruction::Question) => t!(lang, "has your question pending", "tiene pendiente tu pregunta"),
        Some(Instruction::Conflicts) => t!(lang, "has the PR's conflicts pending", "tiene pendientes los conflictos de la PR"),
        Some(Instruction::Reply) => t!(lang, "has your reply pending", "tiene pendiente tu respuesta"),
        None => return fact,
    };
    format!("{fact} · {pending}")
}

/// What a task closed because its node kept stopping says got done.
fn stall_result(task: &Task, lang: super::Lang) -> Option<String> {
    Some(match task.stall_closing.as_ref()? {
        StallClosing::Settled { result } => result.trim().to_owned(),
        StallClosing::Unsettled => tr!(lang, "The request was not handled because its node kept stopping without delivering or asking a question",
            "El encargo quedó sin atender porque su nodo se paraba una y otra vez sin entregar ni preguntar").to_owned(),
    })
}

/// The open tasks this one still waits for. Each one once, however many of the task's lists name it.
pub(super) fn open_dependencies<'a>(task: &Task, context: &RenderContext<'a>) -> Vec<&'a Task> {
    let mut seen = std::collections::BTreeSet::new();
    task.dependencies.iter().chain(&task.delivered_dependencies)
        .filter(|id| **id != task.id && seen.insert(*id))
        .filter_map(|id| context.domain.tasks.get(id))
        .filter(|dependency| !dependency.state.terminal())
        .collect()
}

/// A task waiting for other open tasks: "Waits for “Build a feature”", or for several "Waits for Install PR 4, 5
/// and 7", each by the part of its title before ":", with what they share said once. When those parts do not tell
/// the tasks apart ("Alondra: tests fail", "Alondra: build fails"), each goes by its whole title.
fn chained(task: &Task, context: &RenderContext<'_>) -> Option<String> {
    let lang = context.lang;
    let dependencies = open_dependencies(task, context);
    match dependencies.as_slice() {
        [] => None,
        [only] => Some(tf!(lang, "Waits for “{title}”", "Espera a «{title}»", title = only.title)),
        several => {
            let heads: Vec<String> = several.iter()
                .map(|dependency| dependency.title.split_once(':').map_or(dependency.title.as_str(), |(head, _)| head).trim().to_owned())
                .collect();
            let distinct = heads.iter().collect::<std::collections::BTreeSet<_>>().len() == heads.len();
            let names = if distinct { heads } else { several.iter().map(|dependency| dependency.title.trim().to_owned()).collect() };
            let names = shared_prefix_once(&names);
            let (last, head) = names.split_last().expect("several names");
            let head = head.join(", ");
            Some(tf!(lang, "Waits for {head} and {last}", "Espera a {head} y {last}"))
        }
    }
}

/// ["Install PR 4", "Install PR 5"] reads as ["Install PR 4", "5"]: the words they share are said once.
fn shared_prefix_once(names: &[String]) -> Vec<String> {
    let [first, rest @ ..] = names else { return Vec::new() };
    if rest.is_empty() || names.iter().collect::<std::collections::BTreeSet<_>>().len() < names.len() {
        return names.to_vec();
    }
    let mut shared = first.as_str();
    for name in rest {
        while !name.starts_with(shared) {
            shared = match shared.trim_end().rsplit_once(' ') {
                Some((head, _)) => &first[..head.len() + 1],
                None => "",
            };
        }
    }
    let shared = &shared[..shared.rfind(' ').map_or(0, |at| at + 1)];
    if shared.is_empty() || names.iter().any(|name| name.len() == shared.len()) {
        return names.to_vec();
    }
    std::iter::once(first.clone()).chain(rest.iter().map(|name| name[shared.len()..].to_owned())).collect()
}

/// The one line the Waiting block says when the Mac itself holds every new start: no figure that changes by
/// itself, and nothing while the Mac lets the next one start.
pub(super) fn start_hold(listed: &[&Task], context: &RenderContext<'_>) -> Option<String> {
    let lang = context.lang;
    let hold = listed.iter().find_map(|task| common::gate_queued(task, context)).map(|queued| &queued.hold)?;
    match hold {
        LiveHold::Memory { .. } => Some(t!(lang, "New starts wait: the Mac is short of memory",
            "Los arranques nuevos esperan: el Mac va justo de memoria").into()),
        LiveHold::Cpu { .. } => Some(t!(lang, "New starts wait: the Mac is very busy",
            "Los arranques nuevos esperan: el Mac está muy cargado").into()),
        LiveHold::Slots { .. } | LiveHold::Next | LiveHold::Disk { .. } | LiveHold::BuildDisk { .. } | LiveHold::Update { .. } => None,
    }
}

/// A decision of the user on a task this one waits for holds it until Alondra reviews its plan.
fn plan_review_fact(task: &Task, context: &RenderContext<'_>) -> String {
    let lang = context.lang;
    context.domain.plan_reviews_holding(&task.id).next()
        .and_then(|(_, review)| context.domain.tasks.get(&review.task_id))
        .map(|source| tf!(lang, "You decided on “{title}”; Alondra reviews its plan", "Decidiste en «{title}»; Alondra revisa su plan", title = source.title))
        .unwrap_or_else(|| t!(lang, "Alondra reviews its plan", "Alondra revisa su plan").into())
}

fn with_priority(task: &Task, fact: String, lang: super::Lang) -> String {
    match priority(task, lang) {
        Some(priority) => format!("{fact} · {priority}"),
        None => fact,
    }
}

fn priority(task: &Task, lang: super::Lang) -> Option<String> {
    match task.priority {
        TaskPriority::High => Some(t!(lang, "High priority", "Prioridad alta").into()),
        TaskPriority::Low => Some(t!(lang, "Low priority", "Prioridad baja").into()),
        TaskPriority::Normal => None,
    }
}

fn pr_title(id: &str, context: &RenderContext<'_>) -> Option<String> {
    context.live.pull_requests.iter().find(|pr| pr.id == id).and_then(|pr| pr.title.clone())
}

fn review_fact(task: &Task, context: &RenderContext<'_>) -> Option<String> {
    let lang = context.lang;
    if let Some(pr) = context.domain.main_pr(task) {
        let number = pr.number;
        return Some(match pr_title(&pr.id.0, context) {
            Some(title) => tf!(lang, "PR #{number} · {title}", "PR #{number} · {title}"),
            None => tf!(lang, "PR #{number}", "PR #{number}"),
        });
    }
    task.documents.keys().last().and_then(|id| context.domain.documents.get(id))
        .map(|document| tf!(lang, "Document: {title}", "Documento: {title}", title = document.title))
}

fn done_fact(task: &Task, context: &RenderContext<'_>) -> String {
    let lang = context.lang;
    if let Some(pr) = context.domain.merged_pr(task) {
        let number = pr.number;
        return tf!(lang, "PR #{number} merged", "PR #{number} mergeada");
    }
    if !task.documents.is_empty() {
        return t!(lang, "You accepted the document", "Aceptaste el documento").into();
    }
    t!(lang, "Delivered", "Entregada").into()
}
