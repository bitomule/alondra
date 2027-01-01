// implements: disk-gate
//! The gate every node start passes through: at most the working-node limit at once, one start
//! a minute (one every 3 while macOS warns of memory pressure), none while memory has no room for
//! one more node (`MacState::room`, which reserves free memory for every node admitted in the last
//! `IN_FLIGHT`), and none while the disk has no room for its build
//! on top of what the nodes at work may still take (`disk_peaks`). A paused node coming back, the user's Resume
//! included, passes the same checks as a start. Memory only ever holds starts and
//! resumes, never pauses a working node, and the CPU holds nothing: builds spend it, agents spend memory. The
//! limit is the user's number, or in automatic what this Mac's memory takes at the measured cost of a node. What does not
//! fit waits in a queue ordered by priority, then resumed work before new starts, then age.
//!
//! A turn that starts in a resting node passes here too (`may_take_turn`), and only needs a slot.
//!
//! Launches the orchestrator or the user asked for wait in the durable `launch_queue` and this
//! gate starts them; the automatic launches and the scheduled runs keep
//! their own durable claims and only ask the gate, which wakes them when their turn comes. Nodes
//! paused for the machine (`pauses`) wait here too and the gate tells them to carry on.
use crate::engine::EngineOf as _;
use crate::AdmissionOf as _;
use crate::locks::Poisonable as _;
use crate::turn_permit::Permits;
use alondra_engine_ports::hosts::{Carrier, Claim, ExecutionHold};
use alondra_daemon_engine_model::LaunchBody;
use alondra_engine_ports::Runtime;
use crate::pauses::{Pauses, Paused, Reason};
pub use alondra_engine_ports::admission::{FILE, Hold, Key, PREVIOUS_FILE, Waiting, open_task_of, priority_of, run_priority};
use crate::machine_state::{MacState, NoRoom, WARNING_SPACING};
use alondra_engine_ports::journal::{AutoLaunchReason, AutoLaunchState, ReadTransaction};
use alondra_domain_model::{AgentId, CameBack, Command, CommandEnvelope, DomainState, NodeEvent, PROTOCOL_VERSION, Pause, PauseCleanup, PauseReason, Returns, TaskId, TaskPriority, TaskState, TurnHold};
use alondra_core::machine_incident::bytes_text;
use alondra_view_model::{Lang, LiveHold, LivePacing, LivePaused, LivePauseReason, LiveQueued};
use alondra_core::Millis;
use alondra_core::options::{NodeLimit, NodeLimits};
use alondra_core::accounts::Provider;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use crate::runtime_mutex::RuntimeMutex as Mutex;
use std::time::Duration;

pub const SPACING: Millis = 60_000;
/// The limit of tests and of a sandbox with fast timing, in place of automatic.
pub const UNPACED: u32 = 12;
/// A node admitted this recently counts as working even before its host reports a turn, and its
/// memory, which does not show yet, is reserved before one more starts. A start whose launch is
/// still under way holds its slot past it, however long the launch takes (`holds_slot`).
const IN_FLIGHT: Millis = 3 * 60_000;
const TICK: Duration = Duration::from_secs(10);
/// How often the log repeats why the queue waits while the reason stays the same.
const HOLD_LOG_EVERY: Millis = 10 * 60_000;

/// The turns of `queue` that take the `free` slots, in its order. The first start of the queue keeps
/// a slot if it is ahead of them and `start_reserves`, as when only the spacing holds it; a start
/// the Mac holds keeps none, so that what cannot use a slot never holds back what can.
pub(crate) fn turns_to_grant(queue: &[Waiting], free: usize, start_reserves: bool) -> Vec<TaskId> {
    turns_with_room(queue, free, start_reserves, |_| true)
}

fn turns_with_room(queue: &[Waiting], mut free: usize, mut start_reserves: bool, mut has_room: impl FnMut(&TaskId) -> bool) -> Vec<TaskId> {
    let mut granted = vec![];
    for waiting in queue {
        if free == 0 {
            break;
        }
        match &waiting.key {
            Key::Turn(task) if has_room(task) => {
                granted.push(task.clone());
                free -= 1;
            }
            _ if start_reserves => {
                start_reserves = false;
                free -= 1;
            }
            _ => {}
        }
    }
    granted
}

pub(crate) fn ordered(mut queue: Vec<Waiting>) -> Vec<Waiting> {
    queue.sort_by(|a, b| (a.priority, !a.resuming, a.since, &a.key).cmp(&(b.priority, !b.resuming, b.since, &b.key)));
    queue
}

/// Whether `head` may start now, with `in_flight` nodes admitted in the last `IN_FLIGHT`. Memory
/// holds every start and resume, and the CPU holds none; macOS's warning only spaces them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn decide(head: &Waiting, working: usize, limit: u32, mac: &MacState, in_flight: usize, last_admission: Option<Millis>, spacing: Millis, now: Millis) -> Result<(), Hold> {
    mac.room(in_flight, now).map_err(|why| Hold::Memory { why, free: mac.free_percent })?;
    decide_pacing(working, limit, mac.warned(), last_admission, spacing, now)
}

pub(crate) fn decide_pacing(working: usize, limit: u32, warned: bool, last_admission: Option<Millis>, spacing: Millis, now: Millis) -> Result<(), Hold> {
    if working >= limit as usize {
        return Err(Hold::Slots { working, limit });
    }
    let spacing = if warned { spacing.max(WARNING_SPACING) } else { spacing };
    if let Some(until) = last_admission.map(|at| at + spacing).filter(|until| *until > now) {
        return Err(Hold::Spacing { until });
    }
    Ok(())
}

/// The working-node limit the user chose: a number, or automatic, from this Mac's cores and what
/// its nodes measure. Free memory never lowers it: it only holds starts while it has no room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    Fixed(u32),
    Auto { max: u32 },
}

impl Limit {
    pub(crate) fn count(self) -> u32 {
        match self {
            Limit::Fixed(count) | Limit::Auto { max: count } => count,
        }
    }
}

/// What the gate keeps across restarts. Fields an older daemon wrote, such as the limit it learned
/// or the step between resumes, are ignored.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Saved {
    last_admission: Option<Millis>,
    #[serde(default)]
    pauses: Pauses,
    /// Since when each node waited for a slot, as a gate that kept the queue itself wrote it: read
    /// once into the tasks (`ImportQueueTimes`), then never written again.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    turn_waits: BTreeMap<TaskId, Millis>,
    /// Since when each turn such a gate had given a slot had waited, read once the same way. The
    /// grant itself gives no slot.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    granted: BTreeMap<TaskId, Millis>,
}

impl Saved {
    /// The wait times an older gate kept, the earlier of the two for a task in both, taken out of
    /// the file.
    fn take_queue_times(&mut self) -> BTreeMap<TaskId, Millis> {
        let mut since = std::mem::take(&mut self.turn_waits);
        for (task, at) in std::mem::take(&mut self.granted) {
            since.entry(task).and_modify(|kept| *kept = (*kept).min(at)).or_insert(at);
        }
        since
    }
}

/// The pacing the gate keeps to: a minute between starts and the automatic limit, unless a test
/// sets its own (`Admission::tune`). A number the user chose in options.toml still holds, so a
/// sandbox can fill its slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tuning {
    pub spacing: Millis,
    /// The limit in place of automatic.
    pub limit: Option<Limit>,
}

impl Tuning {
    /// No spacing and the highest limit: the pacing of a test that is not about pacing.
    pub const UNPACED: Tuning = Tuning { spacing: 0, limit: Some(Limit::Fixed(UNPACED)) };
}

impl Default for Tuning {
    fn default() -> Self {
        Self { spacing: SPACING, limit: None }
    }
}

#[derive(Clone, Default)]
struct Inner {
    saved: Saved,
    /// Pauses an older daemon kept in the gate's file, handed to the node machine on first use.
    legacy: BTreeMap<String, Paused>,
    /// Starts the gate let through and when, counted as working while their node comes up.
    admitted: Vec<(Key, Millis)>,
    /// Starts whose caller keeps them durable and asks again when woken.
    asking: BTreeMap<Key, Waiting>,
    /// Resumes the gate let through whose node was seen at work since: its own phase holds its
    /// slot from then on, so the admission no longer counts.
    at_work: BTreeSet<Key>,
    /// The turns a look gave a slot whose grant the domain has not recorded yet: they count as
    /// working, and no other look gives them one, until it has.
    granting: BTreeSet<TaskId>,
    /// The turns told to go on that have not reached their node yet, each with its carrier, so no
    /// look tells them twice. A restart forgets them all: each is told again.
    permits: Permits,
    /// The tasks the last look saw at work over the limit: each gives its slot back at its next pause.
    over: alondra_domain_model::OverTheLimit,
    /// The tasks the last look saw come back with every slot taken, and from what.
    returns: Returns,
    tuning: Tuning,
    told: Told,
    /// Resumes the node machine refused, by session, with the revision of its task's lifecycle
    /// then: the pause stays out of the queue until that lifecycle moves, so a node that cannot
    /// come back is not retried every minute at the head of the queue.
    refused: BTreeMap<String, u64>,
    /// A sandbox with fast timing: its fake nodes cost nothing, so the Mac never holds a start.
    ignores_mac: bool,
    /// The sessions owed the word to carry on that a caller is telling now, outside the lock.
    telling: BTreeSet<String>,
}

/// What holds the queue, without the numbers that change on every sample (free memory, load,
/// queue length), so the log repeats a hold only when its cause changes or every `HOLD_LOG_EVERY`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cause {
    Slots,
    Memory,
    Disk,
}

impl Cause {
    pub(crate) fn of(hold: &Hold) -> Option<Self> {
        match hold {
            Hold::Spacing { .. } | Hold::Update { .. } => None,
            Hold::Slots { .. } => Some(Self::Slots),
            Hold::Memory { .. } => Some(Self::Memory),
            Hold::Disk { .. } | Hold::BuildDisk { .. } => Some(Self::Disk),
        }
    }
}

/// The last cause the log gave for a queue that does not move, and when.
#[derive(Clone, Default)]
pub(crate) struct Told(Option<(Cause, Millis)>);

impl Told {
    pub(crate) fn due(&mut self, cause: Option<Cause>, now: Millis) -> bool {
        let Some(cause) = cause else {
            self.0 = None;
            return false;
        };
        if self.0.is_some_and(|(said, at)| said == cause && now - at < HOLD_LOG_EVERY) {
            return false;
        }
        self.0 = Some((cause, now));
        true
    }
}

pub struct Admission {
    /// A holder that panics leaves it whole, so it is recovered: see `Admission::lock`.
    inner: Mutex<Inner>,
    /// The gate as whoever holds it last left it or is about to store it: what a screen shows while
    /// its holder waits for the store.
    seen: Mutex<Inner>,
    file: Option<PathBuf>,
    save_failures: crate::save::Failures,
    /// Bumped whenever a waiting start may go: the callers that ask the gate wait on it.
    turn: tokio::sync::watch::Sender<u64>,
    changed: tokio::sync::Notify,
    /// The order in which what holds the waiting turns was read, taken holding the gate.
    hold_readings: std::sync::atomic::AtomicU64,
    /// The reading of the last map of holds sent to the domain: an older one never replaces it.
    holds_recorded: Mutex<u64>,
}

impl Default for Admission {
    fn default() -> Self {
        Self {
            inner: Mutex::default(), seen: Mutex::default(), file: None, save_failures: crate::save::Failures::default(), turn: tokio::sync::watch::Sender::new(0), changed: tokio::sync::Notify::new(),
            hold_readings: std::sync::atomic::AtomicU64::new(0), holds_recorded: Mutex::new(0),
        }
    }
}

/// What the gate sees at one moment.
pub struct Snapshot {
    /// What waits, in order; the turns only look at the slots (`turns_to_grant`).
    pub queue: Vec<Waiting>,
    /// The queue as every reader numbers it: each task once, in the place of the first thing it waits
    /// with. A scheduled run that has no task yet has no place.
    places: Vec<(TaskId, Waiting)>,
    pub working: usize,
    /// The tasks behind `working`: the busy ones and those starting.
    pub working_tasks: BTreeSet<TaskId>,
    returns: Returns,
    pub limit: u32,
    /// What `options.toml` sets and what this Mac takes, which `limit` comes from.
    pub setting: NodeLimit,
    pub limits: NodeLimits,
    pub mac: MacState,
    /// Nodes admitted in the last `IN_FLIGHT`, whose memory is reserved.
    pub in_flight: usize,
    pub hold: Option<Hold>,
    pub disk: Option<alondra_engine_ports::disk::Room>,
    /// What the next start needs on the disk: what the others reserve, its own estimate and the line.
    pub disk_needed: u64,
    /// What each other reservation holds of the disk, most first.
    pub disk_holders: Vec<alondra_engine_ports::admission::DiskHolder>,
    /// The starts held by a low volume besides the Mac's own that they write to, behind the rest
    /// of the queue.
    volume_holds: BTreeMap<Key, Hold>,
    /// The starts of a task that owns its slot: they wait for the disk and the memory, never for a slot.
    own_slot: BTreeSet<Key>,
    /// What waits for the update of its program, behind the rest of the queue.
    update_holds: BTreeMap<Key, Provider>,
    disk_detail: Option<String>,
}

impl Snapshot {
    /// What keeps a node coming back from its pause in the queue, when it is a disk or the memory.
    fn resume_hold(&self, key: &Key) -> Option<TurnHold> {
        if self.update_holds.contains_key(key) {
            return Some(TurnHold::Update);
        }
        let own = self.volume_holds.get(key).filter(|_| self.disk.is_none());
        match own.or(self.hold.as_ref())? {
            Hold::Disk { .. } | Hold::BuildDisk { .. } => Some(TurnHold::Disk),
            Hold::Memory { .. } => Some(TurnHold::Memory),
            Hold::Update { .. } => Some(TurnHold::Update),
            Hold::Slots { .. } | Hold::Spacing { .. } => None,
        }
    }

    /// The first of the queue that passes every check: everything but a turn, and but what waits
    /// for an update.
    fn next_start(&self) -> Option<&Waiting> {
        self.queue.iter().find(|waiting| !matches!(waiting.key, Key::Turn(_)) && !self.update_holds.contains_key(&waiting.key))
    }

    /// The head of the whole queue and why it waits: a turn only for a slot, a start for every
    /// check of the gate.
    pub fn next_held(&self) -> Option<(&Waiting, Hold)> {
        let head = self.queue.iter().find(|waiting| !self.update_holds.contains_key(&waiting.key))?;
        match head.key {
            Key::Turn(_) => (self.working >= self.limit as usize).then(|| (head, Hold::Slots { working: self.working, limit: self.limit })),
            _ => Some((head, self.hold.clone()?)),
        }
    }

    /// What the tasks at work beyond the limit came back from, when it is known of all of them.
    fn back(&self) -> Option<CameBack> {
        self.returns.cause(self.working, self.limit as usize)
    }

    fn slots_line(&self) -> String {
        slots_line(self.working, self.limit, self.back())
    }

    /// The tasks that wait on the user and do not count as working: one whose command runs while its
    /// card is open works.
    fn waiting_on_user(&self, state: &DomainState) -> Vec<TaskId> {
        state.agents_waiting_on_user().into_iter().filter_map(|agent| state.node_task(agent))
            .filter(|task| !self.working_tasks.contains(&task.id)).map(|task| task.id.clone()).collect()
    }

    /// The reading a gate with `queue` waiting and `working_tasks` at work would give, on a Mac with room
    /// for everything but what `hold` says.
    pub(crate) fn of_queue(state: &DomainState, queue: Vec<Waiting>, working_tasks: BTreeSet<TaskId>, limit: u32, returns: &Returns, hold: Option<Hold>) -> Self {
        let working = working_tasks.len();
        Self {
            places: places_of(state, &queue), queue, working, returns: returns.seeing(state, &working_tasks, working, limit as usize), working_tasks, limit,
            setting: NodeLimit::Fixed(limit), limits: NodeLimits { most: limit, auto: limit }, mac: MacState::default(), in_flight: 0, hold,
            disk: None, disk_needed: 0, disk_holders: vec![], volume_holds: BTreeMap::new(), own_slot: BTreeSet::new(), update_holds: BTreeMap::new(), disk_detail: None,
        }
    }

    /// What the screens draw of the queue: every task in it, with its place and what holds it.
    pub(crate) fn live_queue(&self, state: &DomainState, pauses: &Pauses) -> Vec<LiveQueued> {
        let back = self.back();
        let hold = self.hold.as_ref().map(|hold| live_hold(state, hold, back));
        self.places.iter().enumerate().map(|(index, (task, waiting))| {
            let own = self.volume_holds.get(&waiting.key).filter(|_| self.disk.is_none()).map(|hold| live_hold(state, hold, back));
            let hold = match waiting.key {
                _ if let Some(provider) = self.update_holds.get(&waiting.key) => live_hold(state, &Hold::Update { provider: *provider }, back),
                Key::Turn(_) => LiveHold::Slots { working: self.working, limit: self.limit, back },
                _ => own.or_else(|| hold.clone()).unwrap_or(LiveHold::Next),
            };
            let pausable = match &waiting.key {
                Key::Resume(session) => pauses.paused.get(session).is_some_and(|paused| paused.reason == Reason::ByUser),
                Key::Run(_) => false,
                Key::Task(_) | Key::Turn(_) => true,
            };
            let node = match &waiting.key {
                Key::Resume(session) => Some(session.clone()),
                Key::Turn(task) => state.tasks.get(task).and_then(|task| task.agent_id.as_ref()).map(|agent| agent.0.clone()),
                Key::Task(_) | Key::Run(_) => None,
            };
            LiveQueued { task_id: task.0.clone(), position: index + 1, of: self.places.len(), hold, pausable, node }
        }).collect()
    }

    /// Why the queue does not move, worded for the log, all of it from this one reading.
    pub(crate) fn held_line(&self, state: &DomainState, paused: usize) -> Option<String> {
        let (head, hold) = self.next_held()?;
        let working: Vec<TaskId> = self.working_tasks.iter().cloned().collect();
        let runs = self.queue.iter().filter(|waiting| task_of(state, &waiting.key).is_none()).count();
        hold_line(state, self.places.len() + runs, &key_text(state, &head.key), head.priority, &hold, self.back(), &working, &self.waiting_on_user(state), paused)
    }
}

impl Admission {
    pub(crate) fn persisted_in(home: &Path) -> Self {
        let file = home.join(FILE);
        let read = |path: &Path| std::fs::read(path).ok().and_then(|bytes| serde_json::from_slice::<Saved>(&bytes).ok());
        let mut saved = read(&file).or_else(|| read(&home.join(PREVIOUS_FILE))).unwrap_or_default();
        let legacy = std::mem::take(&mut saved.pauses.paused);
        let inner = Inner { saved, legacy, ..Inner::default() };
        Self { seen: Mutex::new(inner.clone()), inner: Mutex::new(inner), file: Some(file), ..Self::default() }
    }

    /// A holder that panicked leaves a gate that still works: the pauses are read again from the
    /// node machine on every `lock_with`, an admitted start expires after `IN_FLIGHT`, a waiting
    /// start is asked for again by its caller, and the file is only ever replaced whole.
    fn lock(&self) -> crate::runtime_mutex::RuntimeMutexGuard<'_, Inner> {
        self.inner.lock_or_recover("the admission gate")
    }

    /// The gate for a screen, which never waits for the one that holds it.
    fn look(&self, state: &DomainState) -> Inner {
        let mut seen = self.seen.lock_or_recover("the last look at the admission gate");
        if let Some(inner) = self.inner.try_lock() { seen.clone_from(&inner); }
        let mut inner = seen.clone();
        drop(seen);
        let Inner { saved, refused, legacy, .. } = &mut inner;
        saved.pauses.paused = domain_paused(state);
        for (session, paused) in std::mem::take(legacy) { saved.pauses.paused.entry(session).or_insert(paused); }
        refused.retain(|session, _| saved.pauses.paused.contains_key(session));
        inner
    }

    /// Whether pauses an older daemon saved still wait to be handed to the node machine.
    pub fn holds_old_pauses(&self) -> bool {
        !self.lock().legacy.is_empty()
    }

    /// The gate with the pauses the node machine holds now: the only place they live.
    fn lock_with(&self, domain: &dyn Runtime) -> crate::runtime_mutex::RuntimeMutexGuard<'_, Inner> {
        let held = std::mem::take(&mut self.lock().saved.pauses.held);
        if !held.is_empty() {
            hand_queue_pauses(domain, held);
        }
        let since = self.lock().saved.take_queue_times();
        if !since.is_empty() {
            import_queue_times(domain, since);
            self.save(&self.lock());
        }
        let mut inner = self.lock();
        if !inner.legacy.is_empty() {
            let legacy = std::mem::take(&mut inner.legacy);
            let mut wanted = domain_paused(&domain.state());
            for (session, paused) in legacy {
                wanted.entry(session).or_insert(paused);
            }
            hand_pauses(domain, &wanted);
        }
        { let state = domain.state();
            inner.saved.pauses.paused = domain_paused(&state);
            let Inner { saved, refused, .. } = &mut *inner;
            refused.retain(|session, _| saved.pauses.paused.contains_key(session));
        }
        inner
    }

    /// Hands what changed in the pauses to the node machine, then saves the rest of the gate.
    fn save_with(&self, domain: &dyn Runtime, inner: &mut Inner) {
        *self.seen.lock_or_recover("the last look at the admission gate") = inner.clone();
        let refused = hand_pauses(domain, &inner.saved.pauses.paused);
        inner.refused.extend(refused);
        self.save(inner);
    }

    fn save(&self, inner: &Inner) {
        let Some(file) = &self.file else { return };
        let written = serde_json::to_vec(&inner.saved).map_err(std::io::Error::from)
            .and_then(|bytes| crate::save::atomic(file, &bytes));
        self.save_failures.record(file, written);
    }

    pub fn poison(&self) {
        self.inner.poison();
    }

    pub fn tune(&self, tuning: Tuning) {
        self.lock().tuning = tuning;
    }

    pub fn ignore_mac(&self) {
        self.lock().ignores_mac = true;
    }

    pub fn subscribe(&self) -> tokio::sync::watch::Receiver<u64> {
        self.turn.subscribe()
    }

    pub fn paused(&self, domain: &dyn Runtime, session: &str) -> Option<Paused> {
        self.lock_with(domain).saved.pauses.paused.get(session).cloned()
    }

    pub fn pauses(&self, domain: &dyn Runtime) -> Pauses {
        self.lock_with(domain).saved.pauses.clone()
    }

    /// A node stopped for a reason of its own (`wait_for_machine`, the usage limit): it waits here
    /// with that reason and comes back through the queue. False for a session with no open task,
    /// which the gate does not pace.
    pub fn hold_back(&self, domain: &dyn Runtime, session: &str, reason: Reason, now: Millis) -> bool {
        let Some(task) = open_task_of(&domain.state(), session) else { return false };
        let mut inner = self.lock_with(domain);
        if inner.saved.pauses.paused.get(session).is_some_and(|paused| paused.reason.holds()) {
            return true;
        }
        let turn_since = domain.engine().report(session).and_then(|reported| reported.working_since);
        inner.saved.pauses.paused.insert(session.to_owned(), Paused {
            task, reason, since: now, cut: None, turn_since, cleanup: crate::pauses::Cleanup::Done, released: false,
        });
        self.save_with(domain, &mut inner);
        drop(inner);
        self.poke();
        true
    }

    /// The user paused a node, and only the user brings it back: a node of the Agent SDK stops at
    /// once (`hold_sdk_turn`); for a `claude --bg` node the pause is only recorded and stops
    /// nothing. One the user resumed that still waits in the queue to come back leaves it and keeps
    /// its pause.
    pub fn pause_by_user(&self, domain: &dyn Runtime, session: &str, now: Millis) -> Result<(), &'static str> {
        let task = open_task_of(&domain.state(), session).ok_or("This node has no open task")?;
        let mut inner = self.lock_with(domain);
        let coming_back = inner.saved.pauses.resumed.remove(session).is_some();
        if coming_back && inner.saved.pauses.paused.get(session).is_some_and(|paused| paused.reason == Reason::ByUser) {
            self.save_with(domain, &mut inner);
            drop(inner);
            self.poke();
            return Ok(());
        }
        crate::pauses::stop(domain, &mut inner.saved.pauses, session, task, Reason::ByUser, now);
        self.save_with(domain, &mut inner);
        let held = domain.state().node_pause(&AgentId(session.to_owned())).is_some_and(|pause| pause.reason == PauseReason::ByUser);
        if crate::pauses::through_sdk(domain, session) && !held {
            inner.saved.pauses.paused.remove(session);
            return Err("The pause could not be recorded");
        }
        let paused = inner.saved.pauses.paused.get(session).cloned();
        drop(inner);
        if let Some(paused) = paused.filter(|_| crate::pauses::through_sdk(domain, session)) {
            crate::pauses::hold_sdk_turn(domain, session, &paused);
        }
        Ok(())
    }

    /// The user resumed a paused node: whatever its pause waited for, it waits in the queue like a
    /// start, by its priority and the age of its pause, and stays paused until the gate admits it.
    pub fn resume_now(&self, domain: &dyn Runtime, session: &str, now: Millis) -> bool {
        let mut inner = self.lock_with(domain);
        if !inner.saved.pauses.paused.contains_key(session) {
            return false;
        }
        inner.saved.pauses.resumed.entry(session.to_owned()).or_insert(now);
        inner.refused.remove(session);
        self.save_with(domain, &mut inner);
        drop(inner);
        self.poke();
        true
    }

    pub(crate) fn paused_by_user(&self, domain: &dyn Runtime, session: &str) -> bool {
        self.lock_with(domain).saved.pauses.paused.get(session).is_some_and(|paused| paused.reason == Reason::ByUser)
    }

    /// The reason of a pause that holds the node until Alondra or the user ends it, if it has one.
    pub(crate) fn holding(&self, domain: &dyn Runtime, session: &str) -> Option<Reason> {
        self.lock_with(domain).saved.pauses.paused.get(session).map(|paused| paused.reason.clone()).filter(Reason::holds)
    }

    /// The user wrote to a `claude --bg` node paused by them, or for memory by an older daemon: the
    /// message, accepted because the node moves to the Agent SDK and delivered once the move is
    /// done, is what it goes on with, so the pause ends without the resume notice.
    pub(crate) fn release_by_user_message(&self, domain: &dyn Runtime, session: &str) {
        let mut inner = self.lock_with(domain);
        if inner.saved.pauses.paused.get(session).is_some_and(|paused| paused.reason.holds()) {
            inner.saved.pauses.paused.remove(session);
            log!("{session} is no longer paused: the user wrote to it");
            self.save_with(domain, &mut inner);
        }
    }

    /// The user said they fixed what the machine lacked: declared waits no longer wait out their grace.
    pub(crate) fn release_declared(&self, domain: &dyn Runtime) {
        let mut inner = self.lock_with(domain);
        for paused in inner.saved.pauses.paused.values_mut().filter(|paused| matches!(paused.reason, Reason::Declared { .. })) {
            paused.released = true;
        }
        self.save_with(domain, &mut inner);
        drop(inner);
        self.poke();
    }

    /// Something the gate decides on changed: a launch was queued, or a node ended.
    pub fn poke(&self) {
        self.changed.notify_one();
    }

    /// Whether the node of `task` may go on with what waits for the gate's word. A task that owns its
    /// slot goes on in it, once the Mac has room for the host its turn needs. Any other waits in the
    /// queue by its priority and age, and the runtime wakes it when the gate gives it the slot. What
    /// waits comes from the domain's state, whether or not its owner asked; asking only lets it go on
    /// in the same look when there is room.
    pub fn may_take_turn(&self, domain: &dyn Runtime, task: &TaskId, now: Millis) -> bool {
        if waits_for_update(&domain.state(), task, &updating(domain)).is_some() {
            return false;
        }
        if fixes_accepted_pr(domain, task) {
            log!("the admission gate lets {task} fix its accepted PR without a slot");
            return true;
        }
        if self.slots_may_return(&domain.state()) {
            self.return_slots(domain, now);
        }
        {
            let state = domain.state();
            if !state.waits_for_turn(task) {
                return false;
            }
            if covered(&self.lock(), &state, task) {
                return true;
            }
        }
        if execution_held(domain, &domain.state(), task).is_some() {
            return false;
        }
        {
            let state = domain.state();
            if !state.waits_for_turn(task) {
                return false;
            }
            if waits_for_no_slot(&state, task) && !needs_a_host(&state, task) {
                let by = carrier_of(domain, &state, task);
                go(&mut self.lock(), &state, task, by);
                return true;
            }
        }
        self.grant(domain, now).contains(task)
    }

    /// One look that gives the free slots to the turns whose place comes, recorded in their tasks,
    /// and wakes them with the ones that go on in their own slot. Says which go on.
    fn grant(&self, domain: &dyn Runtime, now: Millis) -> Vec<TaskId> {
        let state = domain.state();
        let queued = queued_launches(domain, &domain.own_read(), &state, now);
        let held = executions_held(domain, &state);
        let mut inner = self.lock_with(domain);
        let state = domain.state();
        let grants = grant_turns(domain, &state, &mut inner, &held, queued, now);
        drop(inner);
        let going = self.record_grants(domain, grants, now);
        go_on(domain, &state, &going)
    }

    /// Records in the domain the grants a look decided, with the time it first saw each turn
    /// waiting, outside the gate's lock. Says which turns go on.
    fn record_grants(&self, domain: &dyn Runtime, grants: Grants, now: Millis) -> Vec<TaskId> {
        if !grants.unstamped.is_empty() {
            slot_command(domain, Command::StampQueued { task_ids: grants.unstamped, at: now });
        }
        let granted: Vec<TaskId> = grants.given.iter()
            .filter(|task| slot_command(domain, Command::GrantSlot { task_id: (*task).clone() }))
            .cloned().collect();
        let state = domain.state();
        let carriers: Vec<(&TaskId, Carrier)> = granted.iter().map(|task| (task, carrier_of(domain, &state, task))).collect();
        let mut inner = self.lock();
        for task in &grants.given {
            inner.granting.remove(task);
        }
        for (task, by) in carriers {
            go(&mut inner, &state, task, by);
        }
        granted.into_iter().chain(grants.behind_nobody).collect()
    }

    /// A task that works over the limit gives its slot back at its next pause, before the gate decides
    /// anything with it.
    fn return_slots(&self, domain: &dyn Runtime, now: Millis) {
        let state = domain.state();
        if self.lock().over.is_empty() && !state.tasks.values().any(alondra_domain_model::Task::owns_slot) {
            return;
        }
        let queued = queued_launches(domain, &domain.own_read(), &state, now);
        let mut inner = self.lock_with(domain);
        let state = domain.state();
        let snapshot = snapshot_locked(domain, &state, &inner, queued, now);
        let limit = usize::try_from(snapshot.limit).unwrap_or(usize::MAX);
        let over = state.over_the_limit(&snapshot.working_tasks, snapshot.working, limit);
        inner.returns = snapshot.returns.clone();
        let task_ids = state.slots_to_return(&inner.over, &over, |task| covered(&inner, &state, task)
            || resume_awaiting_its_turn(&inner, &state, task, now).is_some());
        inner.over = over;
        drop(inner);
        if task_ids.is_empty() {
            return;
        }
        log!("{}: {} give their slot back at their pause", snapshot.slots_line(), task_ids.iter().map(|task| task.0.as_str()).collect::<Vec<_>>().join(", "));
        if let Err(error) = system_command(domain, alondra_domain_model::Command::ReturnSlots { task_ids }) {
            log!("the slots over the limit were not given back: {error:?}");
        }
    }

    /// Whether a slot may have to be given back before `task` takes one: a task that owns one is at
    /// a pause. The gate looks again at every change, so nothing else needs a look here.
    fn slots_may_return(&self, state: &DomainState) -> bool {
        state.tasks.values().any(|task| task.owns_slot() && state.at_a_pause(task))
    }

    fn next_hold_reading(&self) -> u64 {
        self.hold_readings.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1
    }

    /// Records what holds each waiting turn now, ahead of the next pass.
    pub(crate) fn record_turn_holds(&self, domain: &dyn Runtime, now: Millis) {
        let state = domain.state();
        let queued = queued_launches(domain, &domain.own_read(), &state, now);
        let unready = executions_held(domain, &state);
        let inner = self.lock_with(domain);
        let state = domain.state();
        let snapshot = snapshot_locked(domain, &state, &inner, queued, now);
        let due = turns_due(domain, &state, &inner, &unready, &snapshot, now);
        let holds = turn_holds(domain, &state, &inner, &snapshot, &due, now);
        let reading = self.next_hold_reading();
        drop(inner);
        record_holds(domain, reading, holds);
    }

    /// Whether what `task` goes on with still waits: it is in the queue, it owns its slot and needs a
    /// host the gate has not found room for yet, or the gate keeps it back until the user answers. A
    /// turn told to go on, or whose resume the gate let through, no longer waits.
    pub(crate) fn waits_for_slot(&self, domain: &dyn Runtime, state: &DomainState, task: &TaskId) -> bool {
        if state.turn_kept_back(task) {
            return !fixes_accepted_pr(domain, task);
        }
        if !state.turn_passes_gate(task) || !state.waits_for_turn(task) || fixes_accepted_pr(domain, task) {
            return false;
        }
        let inner = self.lock();
        (needs_a_host(state, task) || !waits_for_no_slot(state, task)) && !covered(&inner, state, task) && resume_awaiting_its_turn(&inner, state, task, alondra_core::now_millis()).is_none()
    }

    /// Whether a command `task` handed Alondra may start now: its task owns a slot, or the gate gives
    /// it one. A command waits for its turn like a turn does, and only a task whose node the gate does
    /// not govern starts it at once.
    pub fn may_run_commands(&self, domain: &dyn Runtime, task: &TaskId, now: Millis) -> bool {
        if self.slots_may_return(&domain.state()) {
            self.return_slots(domain, now);
        }
        let state = domain.state();
        let Some(own) = state.tasks.get(task) else { return false };
        if !state.governed(own) || carries_its_slot(&state, task) {
            return true;
        }
        if state.goes_on_without_a_slot(task) {
            return false;
        }
        drop(state);
        self.may_take_turn(domain, task, now)
    }

    /// Whether the gate let `task` go on with a turn that has not reached its node yet.
    pub fn gave_slot(&self, task: &TaskId) -> bool {
        self.lock().permits.carried(task)
    }

    /// The carrier of `task`'s turn ends, an owner or a takeover that started none: a turn it had
    /// not handed waits again. `ends` marks it ended while the gate is held: a look before it told a
    /// turn this forgets, and the poke has the gate look again; a turn told after it is the next
    /// carrier's.
    pub(crate) fn owner_ended(&self, task: &TaskId, ends: &dyn Fn()) {
        let mut inner = self.lock();
        inner.permits.withdraw(task);
        ends();
        drop(inner);
        self.poke();
    }

    /// Whether `waiting` may start now. If it may, the start is counted at once; if not, it is
    /// kept in the queue and the caller is woken through `subscribe` when its turn may have come.
    pub fn ask(&self, domain: &dyn Runtime, waiting: Waiting, now: Millis) -> Result<(), Hold> {
        if self.slots_may_return(&domain.state()) {
            self.return_slots(domain, now);
        }
        let state = domain.state();
        let queued = queued_launches(domain, &domain.own_read(), &state, now);
        let mut inner = self.lock_with(domain);
        let state = domain.state();
        let key = waiting.key.clone();
        let ended = match &key {
            Key::Task(task) => state.tasks.get(task).is_none_or(|task| task.over() || task.archived),
            Key::Run(_) => !still_waits(&state, &key),
            Key::Resume(_) | Key::Turn(_) => false,
        };
        if let Some(provider) = task_of(&state, &key).and_then(|task| waits_for_update(&state, &task, &updating(domain))) {
            inner.asking.entry(key.clone()).or_insert(waiting);
            return Err(Hold::Update { provider });
        }
        if matches!(&key, Key::Task(task) if paused_in_queue(&state, task)) {
            let snapshot = snapshot_locked(domain, &state, &inner, queued, now);
            return Err(snapshot.hold.unwrap_or(Hold::Slots { working: snapshot.working, limit: snapshot.limit }));
        }
        if !ended && inner.admitted.iter().any(|(admitted, at)| *admitted == key && holds_slot(domain, admitted, *at, now)) {
            return Ok(());
        }
        let waiting = inner.asking.get(&key).map_or(waiting.clone(), |known| Waiting { since: known.since, ..waiting });
        inner.asking.insert(key.clone(), waiting);
        note_at_work(domain, &mut inner, &state);
        let snapshot = snapshot_locked(domain, &state, &inner, queued, now);
        let head = snapshot.next_start().filter(|head| head.key == key);
        let Some(head) = head else {
            if let Some(hold) = snapshot.volume_holds.get(&key).filter(|_| snapshot.disk.is_none()) {
                return Err(hold.clone());
            }
            return Err(snapshot.hold.unwrap_or(Hold::Slots { working: snapshot.working, limit: snapshot.limit }));
        };
        hold_of(&inner, head, &snapshot, now)?;
        log!("the admission gate lets {} start; {}; {}", key_text(&state, &key), snapshot.mac.memory_detail(snapshot.in_flight), snapshot.disk_detail.as_deref().unwrap_or("disk unavailable"));
        inner.asking.remove(&key);
        let resumes = matches!(key, Key::Resume(_));
        if let Key::Resume(session) = &key {
            resume_locked(domain, &mut inner, session, now);
        }
        admit(domain, &state, &mut inner, key, now);
        self.save_with(domain, &mut inner);
        drop(inner);
        if resumes {
            self.deliver_owed(domain);
        }
        Ok(())
    }

    /// Tells the nodes the gate let back to carry on, without its lock: what a node is told can ask
    /// the gate again, as a host that takes over a node whose host closed waits for a slot. What
    /// could not be told stays owed for the next look.
    fn deliver_owed(&self, domain: &dyn Runtime) {
        let owed: Vec<(String, String)> = {
            let mut inner = self.lock();
            let owed: Vec<(String, String)> = inner.saved.pauses.owed.iter()
                .filter(|(session, _)| !inner.telling.contains(*session))
                .map(|(session, text)| (session.clone(), text.clone())).collect();
            inner.telling.extend(owed.iter().map(|(session, _)| session.clone()));
            owed
        };
        if owed.is_empty() {
            return;
        }
        let told: Vec<bool> = owed.iter().map(|(session, text)| tell_to_go_on(domain, session, text)).collect();
        let mut inner = self.lock();
        for ((session, text), told) in owed.into_iter().zip(told) {
            inner.telling.remove(&session);
            if told && inner.saved.pauses.owed.get(&session) == Some(&text) {
                inner.saved.pauses.owed.remove(&session);
            }
        }
        self.save(&inner);
    }

    /// A start that no longer waits: its task ended, or its caller gave up on it.
    pub(crate) fn forget(&self, key: &Key) {
        self.lock().asking.remove(key);
    }

    /// A start the gate let through that did not start: no node comes up, so it holds no slot.
    pub(crate) fn not_started(&self, key: &Key) {
        self.lock().admitted.retain(|(admitted, _)| admitted != key);
    }

    pub fn snapshot(&self, domain: &dyn Runtime, now: Millis) -> Option<Snapshot> {
        let state = domain.state();
        let queued = queued_launches(domain, &domain.own_read(), &state, now);
        let inner = self.lock_with(domain);
        let state = domain.state();
        Some(snapshot_locked(domain, &state, &inner, queued, now))
    }

    /// Whether memory keeps the gate from starting the queue while no node of Alondra works or is
    /// starting: waiting cannot free what other programs or the system hold.
    pub(crate) fn memory_holds_idle_queue(&self, domain: &dyn Runtime, now: Millis) -> bool {
        self.snapshot(domain, now).is_some_and(|snapshot| snapshot.working == 0 && snapshot.in_flight == 0
            && matches!(&snapshot.hold, Some(Hold::Memory { why, .. }) if !matches!(why, NoRoom::Unmeasured)))
    }

    /// What the views draw: the working count, the limit, the Mac and every queued task's place.
    pub fn live(&self, domain: &dyn Runtime, now: Millis) -> Option<LivePacing> {
        let state = domain.state();
        let queued = queued_launches(domain, &domain.live_read(), &state, now);
        let state = domain.state();
        let inner = self.look(&state);
        let snapshot = snapshot_locked(domain, &state, &inner, queued, now);
        let pauses = &inner.saved.pauses;
        // A node a full build volume keeps from coming back waits in the queue, where its disk is named.
        let held = |session: &String| pauses.paused.get(session).is_some_and(|paused| paused.reason != Reason::Disk) && !pauses.resumed.contains_key(session)
            && !snapshot.volume_holds.contains_key(&Key::Resume(session.clone()));
        let is_paused = |waiting: &Waiting| matches!(&waiting.key, Key::Resume(session) if held(session));
        let queued = snapshot.live_queue(&state, pauses);
        let mut order: Vec<String> = snapshot.queue.iter().filter(|waiting| is_paused(waiting))
            .filter_map(|waiting| match &waiting.key { Key::Resume(session) => Some(session.clone()), _ => None }).collect();
        let rest: Vec<String> = pauses.paused.keys().filter(|session| held(session) && !order.contains(session)).cloned().collect();
        order.extend(rest);
        let paused: Vec<LivePaused> = order.iter().filter_map(|session| {
            let entry = pauses.paused.get(session)?;
            let next = snapshot.next_start().is_some_and(|head| head.key == Key::Resume(session.clone()))
                && matches!(snapshot.hold, None | Some(Hold::Spacing { .. }));
            Some(LivePaused {
                task_id: entry.task.0.clone(),
                session: Some(session.clone()),
                at: instant(entry.since),
                reason: match &entry.reason {
                    Reason::Memory => LivePauseReason::Memory,
                    Reason::Declared { .. } | Reason::Disk => LivePauseReason::Machine,
                    Reason::Usage => LivePauseReason::Usage,
                    Reason::ByUser => LivePauseReason::User,
                    Reason::ApiError(retry) if retry.outage => LivePauseReason::ApiOutage,
                    Reason::ApiError(_) => LivePauseReason::ApiError,
                },
                retry: match &entry.reason {
                    Reason::ApiError(retry) => Some(alondra_view_model::LiveRetry {
                        at: alondra_engine_ports::usage::clock_text(retry.at, now, false), attempt: retry.attempt,
                    }),
                    _ => None,
                },
                fine_minutes: None,
                next,
                waits_for: match &entry.reason {
                    Reason::Declared { reason } => Some(reason.clone()),
                    _ => None,
                },
            })
        }).chain(queue_pauses(&state).map(|(task, since)| LivePaused {
            task_id: task.0.clone(),
            session: None,
            at: instant(since),
            reason: LivePauseReason::User,
            fine_minutes: None,
            next: false,
            waits_for: None,
            retry: None,
        })).collect();
        Some(LivePacing {
            working: snapshot.working,
            limit: snapshot.limit,
            fixed: match snapshot.setting {
                NodeLimit::Auto => None,
                NodeLimit::Fixed(count) => Some(count),
            },
            auto: snapshot.limits.auto,
            most: snapshot.limits.most,
            memory_free: snapshot.mac.free_percent,
            tight: snapshot.mac.room(snapshot.in_flight, now).is_err(),
            queued,
            paused,
        })
    }
}

/// A node the disk paused has work under way: it goes back before anything new, whatever the priority.
fn disk_returns_first(queue: Vec<Waiting>, pauses: &Pauses) -> Vec<Waiting> {
    let (returning, rest): (Vec<Waiting>, Vec<Waiting>) = queue.into_iter().partition(|waiting| {
        matches!(&waiting.key, Key::Resume(session) if pauses.paused.get(session).is_some_and(|paused| paused.reason == Reason::Disk))
    });
    returning.into_iter().chain(rest).collect()
}

/// Whether `head` may start now, with everything the gate knows: the disk, the Mac, the limit and
/// the spacing of starts, which resumes keep too.
fn hold_of(inner: &Inner, head: &Waiting, snapshot: &Snapshot, now: Millis) -> Result<(), Hold> {
    if let Some(provider) = snapshot.update_holds.get(&head.key) {
        return Err(Hold::Update { provider: *provider });
    }
    if let Some(room) = &snapshot.disk {
        return Err(Hold::Disk { free: room.free, needed: room.needed, holders: snapshot.disk_holders.clone() });
    }
    if let Some(hold) = snapshot.volume_holds.get(&head.key) {
        return Err(hold.clone());
    }
    if snapshot.own_slot.contains(&head.key) {
        return if inner.ignores_mac { Ok(()) } else {
            snapshot.mac.room(snapshot.in_flight, now).map_err(|why| Hold::Memory { why, free: snapshot.mac.free_percent })
        };
    }
    if inner.ignores_mac {
        return decide_pacing(snapshot.working, snapshot.limit, false, inner.saved.last_admission, inner.tuning.spacing, now);
    }
    decide(head, snapshot.working, snapshot.limit, &snapshot.mac, snapshot.in_flight, inner.saved.last_admission, inner.tuning.spacing, now)
}

fn reason_of(reason: &PauseReason) -> Reason {
    match reason {
        PauseReason::Memory => Reason::Memory,
        PauseReason::Declared { reason } => Reason::Declared { reason: reason.clone() },
        PauseReason::Usage => Reason::Usage,
        PauseReason::Disk => Reason::Disk,
        PauseReason::ByUser => Reason::ByUser,
        PauseReason::ApiError(retry) => Reason::ApiError(retry.clone()),
    }
}

fn pause_reason(reason: &Reason) -> PauseReason {
    match reason {
        Reason::Memory => PauseReason::Memory,
        Reason::Declared { reason } => PauseReason::Declared { reason: reason.clone() },
        Reason::Usage => PauseReason::Usage,
        Reason::Disk => PauseReason::Disk,
        Reason::ByUser => PauseReason::ByUser,
        Reason::ApiError(retry) => PauseReason::ApiError(retry.clone()),
    }
}

fn cleanup_of(cleanup: PauseCleanup) -> crate::pauses::Cleanup {
    match cleanup {
        PauseCleanup::Pending => crate::pauses::Cleanup::Pending,
        PauseCleanup::Terminated => crate::pauses::Cleanup::Terminated,
        PauseCleanup::Done => crate::pauses::Cleanup::Done,
    }
}

fn pause_cleanup(cleanup: crate::pauses::Cleanup) -> PauseCleanup {
    match cleanup {
        crate::pauses::Cleanup::Pending => PauseCleanup::Pending,
        crate::pauses::Cleanup::Terminated => PauseCleanup::Terminated,
        crate::pauses::Cleanup::Done => PauseCleanup::Done,
    }
}

/// The paused nodes as the node machine holds them, by session, with the task each one keeps.
fn domain_paused(state: &DomainState) -> BTreeMap<String, Paused> {
    state.paused_nodes().into_iter().filter_map(|(agent, pause)| {
        let task = state.node_task(&agent).filter(|task| !task.over())?.id.clone();
        Some((agent.0.clone(), Paused {
            task, reason: reason_of(&pause.reason), since: pause.since, cut: pause.cut.clone(), turn_since: pause.turn_since,
            cleanup: cleanup_of(pause.cleanup), released: pause.released,
        }))
    }).collect()
}

/// Turns the pauses the gate wants into events of the node machine: a new pause, its cleanup, its
/// release, a resume. The machine refuses what cannot be (pausing a node that waits on the user),
/// and the gate reads back what it accepted. A node of the Agent SDK has no processes of its own
/// to clean up, and its task's lifecycle keeps only that it is paused. Returns the resumes the
/// machine refused, with the revision of their task's lifecycle. A resumed node whose host closed
/// while it rested comes back when the gate gives its turn a slot (`go_on`): taking it over here
/// would ask the gate this look holds.
fn hand_pauses(domain: &dyn Runtime, wanted: &BTreeMap<String, Paused>) -> BTreeMap<String, u64> {
    let state = domain.state();
    let held = domain_paused(&state);
    let mut events = vec![];
    for (session, paused) in wanted {
        match held.get(session) {
            Some(known) if state.through_sdk(&AgentId(session.clone())) && !(paused.reason == Reason::ByUser && known.reason != Reason::ByUser) => {}
            Some(_) | None => events.push((session, NodeEvent::Paused { pause: Pause {
                reason: pause_reason(&paused.reason), since: paused.since, cut: paused.cut.clone(), turn_since: paused.turn_since,
                cleanup: pause_cleanup(paused.cleanup), released: paused.released,
            } })),
            Some(known) => {
                if known.cleanup != paused.cleanup {
                    events.push((session, NodeEvent::PauseCleanup { cleanup: pause_cleanup(paused.cleanup) }));
                }
                if paused.released && !known.released {
                    events.push((session, NodeEvent::PauseReleased));
                }
            }
        }
    }
    for session in held.keys().filter(|session| !wanted.contains_key(*session)) {
        events.push((session, NodeEvent::Resumed));
    }
    let ended = events.iter().any(|(_, event)| matches!(event, NodeEvent::Resumed | NodeEvent::PauseReleased));
    let mut resumed = vec![];
    let mut refused = BTreeMap::new();
    for (session, event) in events {
        let key = event.key();
        let resume = matches!(event, NodeEvent::Resumed);
        let resumes = resume && state.through_sdk(&AgentId(session.clone()));
        match domain.engine().node_event(&AgentId(session.clone()), event) {
            Ok(true) if resumes => resumed.extend(open_task_of(&state, session)),
            Ok(_) => {}
            Err(error) => {
                log!("could not record that {session} {key}: {error}");
                if let Some(revision) = resume.then(|| lifecycle_revision(&state, session)).flatten() {
                    refused.insert(session.clone(), revision);
                }
            }
        }
    }
    if ended {
        domain.wake_seals();
    }
    let released = |task: &TaskId| state.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.host_released());
    for task in resumed.into_iter().filter(|task| !released(task)) {
        domain.hosts().take_if_unowned(&task);
    }
    refused
}

/// Whether the node of `task` has work of its own running: its own run, in the queue or not, is
/// what it really waits for, so the machine having room is no reason to wake it.
fn runs_own_work(state: &DomainState, task: &TaskId) -> bool {
    state.lifecycle_of(task).is_ok_and(|lifecycle| !lifecycle.running_work().is_empty())
}

/// The revision of the lifecycle of the open task of the node `session`.
fn lifecycle_revision(state: &DomainState, session: &str) -> Option<u64> {
    state.lifecycle_of(&open_task_of(state, session)?).ok().map(|lifecycle| lifecycle.revision())
}

/// A paused node's turn came: it is owed the word to carry on, told once the gate's lock is free
/// (`deliver_owed`).
fn resume_locked(domain: &dyn Runtime, inner: &mut Inner, session: &str, now: Millis) {
    let Some(mut paused) = inner.saved.pauses.paused.remove(session) else { return };
    if let Reason::ApiError(retry) = &paused.reason && retry.outage {
        domain.engine().api_watch().probed(now);
    }
    if inner.saved.pauses.resumed.remove(session).is_some() {
        paused.reason = Reason::ByUser;
    }
    log!("resuming {session} ({}), paused since {}", paused.task, paused.since);
    if paused.reason == Reason::Disk {
        return;
    }
    inner.saved.pauses.owed.insert(session.to_owned(), crate::pauses::resume_text(&paused, now));
}

/// The user accepted `task`'s PR and Alondra could not merge it: what is left is the last stretch of
/// work the user already approved, and ending it frees a slot, so its turn never queues behind others.
fn fixes_accepted_pr(domain: &dyn Runtime, task: &TaskId) -> bool {
    domain.state().task_merge_failure(task).is_some()
}

/// Tells a node it goes on, as an input of its Agent SDK task, which its host takes once the pause
/// ends; no other node can be reached.
fn tell_to_go_on(domain: &dyn Runtime, session: &str, text: &str) -> bool {
    if crate::pauses::through_sdk(domain, session) {
        let Some(task) = open_task_of(&domain.state(), session) else { return true };
        if waiting_input(domain, &task) {
            return true;
        }
        let command = format!("resume-{session}-{}", alondra_foundation::random_hex(8));
        return domain.engine().tell_node(&task, text, &command);
    }
    false
}

/// Whether the task of a node of the Agent SDK already has what it goes on with, as a pause by the
/// user leaves it.
fn waiting_input(domain: &dyn Runtime, task: &alondra_domain_model::TaskId) -> bool {
    let read = domain.read();
    read.state().lifecycle_of(task).ok()
        .is_some_and(|lifecycle| !lifecycle.pending_inputs().is_empty())
}


/// An admission holds its slot for `IN_FLIGHT`, and a start past it while its task's launch is
/// still under way: the slot is the launch's until its node exists or the launch ends.
fn holds_slot(domain: &dyn Runtime, key: &Key, at: Millis, now: Millis) -> bool {
    now - at < IN_FLIGHT || matches!(key, Key::Task(task) if domain.engine().is_launching(task))
}

fn admit(domain: &dyn Runtime, state: &DomainState, inner: &mut Inner, key: Key, now: Millis) {
    let task = task_of(state, &key);
    let project = task.as_ref().and_then(|task| state.tasks.get(task)).and_then(|task| task.project.clone());
    let reservation = task.map(Key::Task).unwrap_or_else(|| key.clone());
    domain.machine_watch().reserve_admission(reservation, project);
    inner.admitted.retain(|(admitted, at)| holds_slot(domain, admitted, *at, now));
    inner.at_work.remove(&key);
    let admitted: BTreeSet<&Key> = inner.admitted.iter().map(|(key, _)| key).collect();
    inner.at_work.retain(|key| admitted.contains(key));
    inner.admitted.push((key, now));
    inner.saved.last_admission = Some(now);
}

/// A resume the gate let through already reserved the slot of the first turn its node takes: the
/// reservation moves to that turn, and its memory stays reserved.
fn carries_slot_over(inner: &mut Inner, state: &DomainState, task: &TaskId, now: Millis) -> bool {
    let Some(key) = resume_awaiting_its_turn(inner, state, task, now) else { return false };
    inner.at_work.insert(key);
    true
}

/// The resume the gate let through for `task` whose slot no turn took over yet. Until its owner
/// asks for that turn the task holds the slot, so it is not waiting for another.
fn resume_awaiting_its_turn(inner: &Inner, state: &DomainState, task: &TaskId, now: Millis) -> Option<Key> {
    inner.admitted.iter()
        .find(|(key, at)| matches!(key, Key::Resume(_)) && now - at < IN_FLIGHT && !inner.at_work.contains(key) && task_of(state, key).as_ref() == Some(task))
        .map(|(key, _)| key.clone())
}

fn slot_waiters(state: &DomainState, task: &TaskId) -> BTreeSet<String> {
    let mut waiters = state.lifecycle_of(task).map(|lifecycle| lifecycle.slot_waiters()).unwrap_or_default();
    if let Some(own) = state.tasks.get(task).filter(|own| state.commands_wait_for_slot(own) && !state.goes_on_without_a_slot(task)) {
        waiters.extend(own.command_runs.iter().flat_map(|run| run.commands.iter().enumerate()
            .filter(|(_, command)| command.waits_to_start())
            .map(move |(index, _)| format!("command:{}:{index}", run.id))));
    }
    waiters
}

/// `task` owns a slot, or a command of it runs in one: what its node goes on with takes that slot, so
/// the task never waits behind others for what is its own nor counts twice.
fn carries_its_slot(state: &DomainState, task: &TaskId) -> bool {
    state.tasks.get(task).is_some_and(|task| task.owns_slot() || alondra_domain_model::runs_commands(task))
}

/// What `task`'s node goes on with waits behind nobody: it takes the slot the task has, or none.
fn waits_for_no_slot(state: &DomainState, task: &TaskId) -> bool {
    carries_its_slot(state, task) || state.goes_on_without_a_slot(task)
}

/// `task` goes on with what waits now, in its slot or without one, carried `by`.
fn go(inner: &mut Inner, state: &DomainState, task: &TaskId, by: Carrier) {
    inner.permits.give(task, by, slot_waiters(state, task));
}

/// Who takes what `task` goes on with: its host's owner, or the takeover that is to start one.
fn carrier_of(domain: &dyn Runtime, state: &DomainState, task: &TaskId) -> Carrier {
    if has_host(domain, state, task) || !node_goes_on(state, task) { Carrier::Owner } else { Carrier::Takeover }
}

/// What keeps a host from starting for `task`, when its turn needs one to.
fn execution_held(domain: &dyn Runtime, state: &DomainState, task: &TaskId) -> Option<ExecutionHold> {
    if has_host(domain, state, task) || !node_goes_on(state, task) {
        return None;
    }
    domain.hosts().execution_hold(task)
}

/// The waiting turns no host can start for now.
fn executions_held(domain: &dyn Runtime, state: &DomainState) -> BTreeMap<TaskId, ExecutionHold> {
    waiting_turns(state).into_iter()
        .filter_map(|task| execution_held(domain, state, &task).map(|hold| (task, hold)))
        .collect()
}

/// The tasks in the queue that no look is giving a slot, each with the time it began to wait, `now`
/// for one the gate has not seen waiting yet. A task whose admitted resume holds the slot for its
/// turn waits for no other.
fn queued_turns<'a>(state: &'a DomainState, inner: &Inner, waiting: &'a BTreeSet<TaskId>, now: Millis) -> BTreeMap<&'a TaskId, Millis> {
    waiting.iter()
        .filter(|task| !waits_for_no_slot(state, task) && !inner.granting.contains(*task) && resume_awaiting_its_turn(inner, state, task, now).is_none())
        .map(|task| (task, waits_since(state, task, now)))
        .collect()
}

fn waits_since(state: &DomainState, task: &TaskId, now: Millis) -> Millis {
    state.tasks.get(task).and_then(|own| own.slot.waits_since()).unwrap_or(now)
}

/// The turns that go on, or that a look is giving a slot, and have not reached their node yet.
fn on_their_way(inner: &Inner) -> impl Iterator<Item = &TaskId> {
    inner.permits.tasks().chain(inner.granting.iter().filter(|task| !inner.permits.carried(task)))
}

/// What the slot given to `task` starts is its node's, not only a command Alondra runs for it.
fn node_goes_on(state: &DomainState, task: &TaskId) -> bool {
    state.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.waits_for_slot()) || tries_to_start_again(state, task)
}

/// `task` could not start and one more host is to try. Its session may never have opened, so its
/// lifecycle alone does not say that it waits for the gate.
fn tries_to_start_again(state: &DomainState, task: &TaskId) -> bool {
    state.next_host(task) == alondra_domain_model::NextHost::CannotStart && !state.cannot_start(task)
        && state.tasks.get(task).is_some_and(|own| own.slot.host().is_none() && own.slot.waits())
}

/// `task` was told to go on with everything that waits.
fn covered(inner: &Inner, state: &DomainState, task: &TaskId) -> bool {
    inner.permits.covers(task, &slot_waiters(state, task))
}

/// What the gate holds each turn that waits, was given no slot and is not among `due`. A task that
/// owns its slot waits only for the room its host needs.
fn turn_holds(domain: &dyn Runtime, state: &DomainState, inner: &Inner, snapshot: &Snapshot, due: &[TaskId], now: Millis) -> BTreeMap<TaskId, TurnHold> {
    let starting = hosts_starting(state, inner, snapshot);
    let held = updating(domain);
    let mut holds: BTreeMap<TaskId, TurnHold> = waiting_turns(state).into_iter()
        .filter(|task| !inner.granting.contains(task) && !due.contains(task) && !covered(inner, state, task)
            && resume_awaiting_its_turn(inner, state, task, now).is_none() && state.turn_may_be_held(task))
        .filter_map(|task| {
            let hold = waits_for_update(state, &task, &held).map(|_| TurnHold::Update)
                .or_else(|| Some(&task).filter(|task| needs_a_host(state, task))
                    .and_then(|task| room_for_a_host(domain, state, inner, snapshot, task, &[], starting, now).err()))
                .or_else(|| (!waits_for_no_slot(state, &task)).then_some(TurnHold::Slot))?;
            Some((task, hold))
        }).collect();
    for waiting in snapshot.queue.iter().filter(|waiting| snapshot.own_slot.contains(&waiting.key)) {
        if let Key::Task(task) = &waiting.key && state.turn_may_be_held(task)
            && let Err(held) = hold_of(inner, waiting, snapshot, now) {
            let hold = match held {
                Hold::Memory { .. } => TurnHold::Memory,
                Hold::Disk { .. } | Hold::BuildDisk { .. } => TurnHold::Disk,
                Hold::Update { .. } => TurnHold::Update,
                Hold::Slots { .. } | Hold::Spacing { .. } => continue,
            };
            holds.entry(task.clone()).or_insert(hold);
        }
    }
    for waiting in &snapshot.queue {
        let Key::Resume(session) = &waiting.key else { continue };
        let pauses = &inner.saved.pauses;
        let resumed = pauses.resumed.contains_key(session);
        let said_disk = !resumed && pauses.paused.get(session).is_some_and(|paused| matches!(paused.reason, Reason::Declared { .. }))
            && domain.machine_watch().declared_disk(session);
        let parked = pauses.paused.get(session).is_some_and(|paused| paused.reason != Reason::Disk)
            && !resumed && !said_disk && !snapshot.volume_holds.contains_key(&waiting.key);
        if parked {
            continue;
        }
        if let Some(task) = open_task_of(state, session) && state.turn_may_be_held(&task)
            && let Some(hold) = said_disk.then_some(TurnHold::Disk).or_else(|| snapshot.resume_hold(&waiting.key)).or(resumed.then_some(TurnHold::Slot)) {
            holds.entry(task).or_insert(hold);
        }
    }
    holds
}

/// Tells the domain what the gate holds each waiting turn for, when that changed. `reading` is the
/// place of `holds` among the readings of the gate: a map read before one already recorded is
/// dropped, since the gate was not held while it travelled.
pub(crate) fn record_holds(domain: &dyn Runtime, reading: u64, holds: BTreeMap<TaskId, TurnHold>) {
    let mut last = domain.admission().holds_recorded.lock_or_recover("the last reading of the turn holds");
    if reading < *last {
        return;
    }
    *last = reading;
    let recorded: BTreeMap<TaskId, TurnHold> = domain.state().tasks.values()
        .filter_map(|task| task.turn_held.map(|hold| (task.id.clone(), hold))).collect();
    if recorded == holds {
        return;
    }
    if let Err(error) = system_command(domain, alondra_domain_model::Command::RecordTurnHolds { holds }) {
        log!("what the gate holds the waiting turns for was not recorded: {error:?}");
    }
}

/// What a look decided, to record in the domain once the gate's lock is free.
struct Grants {
    /// The turns given a slot.
    given: Vec<TaskId>,
    /// The turns that wait behind nobody: they go on in the slot their task owns, or without one.
    behind_nobody: Vec<TaskId>,
    /// The turns left waiting that the gate saw for the first time. One that goes on in this look, or
    /// was told to before, waits no more, whichever of the gate and its owner looked first.
    unstamped: BTreeSet<TaskId>,
}

/// Lets the turns that wait behind nobody go on, and gives the free slots to those whose place
/// comes, and to a turn the slot its admitted resume holds. The ones given count as working from now
/// on (`granting`) until the domain records them. `state` was read holding the gate, so what it
/// counts is what is reserved.
fn grant_turns(domain: &dyn Runtime, state: &DomainState, inner: &mut Inner, unready: &BTreeMap<TaskId, ExecutionHold>, queued: Vec<Waiting>, now: Millis) -> Grants {
    let waiting = waiting_turns(state);
    let held = updating(domain);
    inner.permits.retain(|task, told| waiting.contains(task) && slot_waiters(state, task).is_subset(told) && waits_for_update(state, task, &held).is_none());
    let idle: Vec<&TaskId> = waiting.iter()
        .filter(|task| !inner.granting.contains(*task) && !inner.permits.carried(task) && !unready.contains_key(*task) && waits_for_update(state, task, &held).is_none())
        .collect();
    let (resumed, idle): (Vec<&TaskId>, Vec<&TaskId>) = idle.into_iter().partition(|task| carries_slot_over(inner, state, task, now));
    for task in &resumed {
        log!("the admission gate lets {task} take its turn with the slot its resume holds");
    }
    let (resumed_owners, resumed): (Vec<&TaskId>, Vec<&TaskId>) = resumed.into_iter().partition(|task| waits_for_no_slot(state, task));
    let mut given: Vec<TaskId> = resumed.into_iter().cloned().collect();
    inner.granting.extend(given.iter().cloned());
    let (mut resting, ready): (Vec<&TaskId>, Vec<&TaskId>) = idle.into_iter().filter(|task| waits_for_no_slot(state, task))
        .partition(|task| needs_a_host(state, task));
    resting.sort_by_key(|task| (priority_of(state, Some(task)), waits_since(state, task, now)));
    let mut behind_nobody: Vec<TaskId> = ready.into_iter().chain(resumed_owners).cloned().collect();
    for task in &behind_nobody {
        go(inner, state, task, carrier_of(domain, state, task));
    }
    let mut snapshot = snapshot_locked(domain, state, inner, queued.clone(), now);
    for task in resting {
        if room_for_a_host(domain, state, inner, &snapshot, task, &[], hosts_starting(state, inner, &snapshot), now).is_ok() {
            go(inner, state, task, carrier_of(domain, state, task));
            behind_nobody.push(task.clone());
            snapshot = snapshot_locked(domain, state, inner, queued.clone(), now);
        }
    }
    for task in &behind_nobody {
        let with = if carries_its_slot(state, task) { "with its own slot" } else { "without a slot: the user wrote to it after its merge" };
        log!("the admission gate lets {task} go on {with}");
    }
    let due = turns_due(domain, state, inner, unready, &snapshot, now);
    for task in &due {
        log!("the admission gate gives {task} a slot for its turn: {} of {} working", snapshot.working, snapshot.limit);
    }
    for task in due.iter().chain(&behind_nobody).filter(|task| needs_a_host(state, task)) {
        let project = state.tasks.get(task).and_then(|task| task.project.clone());
        domain.machine_watch().reserve_admission(Key::Task(task.clone()), project);
    }
    inner.granting.extend(due.iter().cloned());
    given.extend(due);
    let unstamped = waiting.into_iter()
        .filter(|task| !inner.permits.carried(task))
        .filter(|task| state.tasks.get(task).is_some_and(|own| own.slot.waits_since().is_none()))
        .collect();
    Grants { given, behind_nobody, unstamped }
}

/// The turns that take the free slots now.
fn turns_due(domain: &dyn Runtime, state: &DomainState, inner: &Inner, unready: &BTreeMap<TaskId, ExecutionHold>, snapshot: &Snapshot, now: Millis) -> Vec<TaskId> {
    let free = usize::try_from(snapshot.limit).unwrap_or(usize::MAX).saturating_sub(snapshot.working);
    let start_reserves = snapshot.next_start().is_some_and(|start| !snapshot.own_slot.contains(&start.key)) && matches!(snapshot.hold, None | Some(Hold::Spacing { .. }));
    let mut starting = hosts_starting(state, inner, snapshot);
    let mut given = vec![];
    let queue: Vec<Waiting> = snapshot.queue.iter().filter(|waiting| !snapshot.update_holds.contains_key(&waiting.key)).cloned().collect();
    turns_with_room(&queue, free, start_reserves, |task| {
        if unready.contains_key(task) {
            return false;
        }
        if !needs_a_host(state, task) {
            return true;
        }
        if room_for_a_host(domain, state, inner, snapshot, task, &given, starting, now).is_err() {
            return false;
        }
        starting += 1;
        given.push(task.clone());
        true
    })
}

/// A task whose host rested goes on in a new process, which needs the room on the disk and in
/// memory a start needs. A command that waits needs none: Alondra runs it, not the node.
fn needs_a_host(state: &DomainState, task: &TaskId) -> bool {
    state.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.host_released() && lifecycle.waits_for_slot()) || tries_to_start_again(state, task)
}

/// The starts the gate let through and the turns it gave that still have no process.
fn hosts_starting(state: &DomainState, inner: &Inner, snapshot: &Snapshot) -> usize {
    snapshot.in_flight + on_their_way(inner).filter(|task| needs_a_host(state, task)).count()
}

/// `given` are the turns this pass already gave: each takes the room its host needs.
#[allow(clippy::too_many_arguments)]
fn room_for_a_host(domain: &dyn Runtime, state: &DomainState, inner: &Inner, snapshot: &Snapshot, task: &TaskId, given: &[TaskId], starting: usize, now: Millis) -> Result<(), TurnHold> {
    let starts = on_their_way(inner).filter(|turn| needs_a_host(state, turn)).chain(given);
    let reserving = reserving_tasks(state, snapshot.working_tasks.iter().chain(starts).filter(|working| *working != task));
    let project = state.tasks.get(task).and_then(|task| task.project.as_deref());
    let disk = domain.machine_watch().disk_decision(&reserving, project, Some(&Key::Task(task.clone())), &|task| releases_disk(state, task), now);
    if disk.room.is_some() {
        return Err(TurnHold::Disk);
    }
    if !inner.ignores_mac && snapshot.mac.room(starting, now).is_err() {
        return Err(TurnHold::Memory);
    }
    Ok(())
}

/// The turns given a slot go on: their owners are woken, and a task with no owner in this daemon
/// is taken over by a host that resumes its session and is handed what it goes on with. One no
/// host takes keeps no permit and waits again. Says which go on.
fn go_on(domain: &dyn Runtime, state: &DomainState, granted: &[TaskId]) -> Vec<TaskId> {
    if granted.is_empty() {
        return vec![];
    }
    domain.wake_seals();
    domain.admission().turn.send_modify(|turn| *turn += 1);
    granted.iter().filter(|task| {
        if has_host(domain, state, task) || !node_goes_on(state, task) {
            return true;
        }
        match domain.hosts().take_if_unowned(task) {
            Claim::Taken(_) => true,
            Claim::Held(hold) => {
                log!("the turn of {task} keeps waiting until {}", hold.ends_when());
                domain.admission().lock().permits.withdraw(task);
                false
            }
        }
    }).cloned().collect()
}

/// The tasks with a turn that waits for the gate's word, as the domain says, whoever asked. A node
/// that fixes its accepted PR goes on without it.
pub(crate) fn waiting_turns(state: &DomainState) -> BTreeSet<TaskId> {
    state.tasks_waiting_for_turn().into_iter().filter(|task| state.task_merge_failure(&task.id).is_none())
        .map(|task| task.id.clone()).collect()
}

/// Executes a command of the gate on the tasks' slots as the system. False when the domain refused
/// it, as a grant whose task no longer waits.
fn slot_command(domain: &dyn Runtime, command: Command) -> bool {
    let envelope = CommandEnvelope {
        protocol_version: PROTOCOL_VERSION,
        data_epoch: domain.state().data_epoch.clone(),
        command_id: format!("gate-slot-{}", alondra_foundation::random_hex(8)).into(),
        expected_revision: 0,
        command,
    };
    match domain.execute_as_system(envelope) {
        Ok(_) => true,
        Err(alondra_engine_ports::journal::StoreError::Domain(error)) if error.code == "unchanged" => false,
        Err(error) => {
            log!("the admission gate's slot change was not recorded: {error:?}");
            false
        }
    }
}

/// The wait times an older gate kept in its file go to the tasks still known, once.
fn import_queue_times(domain: &dyn Runtime, mut since: BTreeMap<TaskId, Millis>) {
    let state = domain.state();
    since.retain(|task, _| state.tasks.contains_key(task));
    drop(state);
    if !since.is_empty() {
        slot_command(domain, Command::ImportQueueTimes { since });
    }
}

fn has_host(domain: &dyn Runtime, state: &DomainState, task: &TaskId) -> bool {
    state.tasks.get(task).and_then(|task| task.agent_id.as_ref()).is_some_and(|agent| domain.hosts().owns(agent))
}

/// Remembers the resumes the gate let through whose node now holds a slot of its own.
fn note_at_work(domain: &dyn Runtime, inner: &mut Inner, state: &DomainState) {
    let busy = working_tasks(domain, state);
    let seen: Vec<Key> = inner.admitted.iter()
        .filter(|(key, _)| matches!(key, Key::Resume(_)) && task_of(state, key).is_some_and(|task| busy.contains(&task)))
        .map(|(key, _)| key.clone()).collect();
    inner.at_work.extend(seen);
}

fn live_hold(state: &DomainState, hold: &Hold, back: Option<CameBack>) -> LiveHold {
    match hold {
        Hold::Slots { working, limit } => LiveHold::Slots { working: *working, limit: *limit, back },
        Hold::Memory { free, .. } => LiveHold::Memory { free: *free },
        Hold::Spacing { .. } => LiveHold::Next,
        Hold::Update { provider } => LiveHold::Update { program: alondra_core::program_updates::program_of(*provider).name().to_owned() },
        Hold::BuildDisk { free, needed, name, via } => LiveHold::BuildDisk { free: *free, needed: *needed, name: name.clone(), via: via.clone() },
        Hold::Disk { free, needed, holders } => LiveHold::Disk { free: *free, needed: *needed, holders: holders.iter().map(|holder| {
            let task = task_of(state, &holder.key);
            let title = task.as_ref().and_then(|task| state.tasks.get(task)).map(|task| task.title.clone());
            alondra_view_model::LiveDiskHolder { task_id: task.map(|task| task.0), title, bytes: holder.bytes }
        }).collect() },
    }
}

/// «t-a 4.00 GB, scheduled run r-1 2.00 GB»: every reservation, for the log.
fn holders_line(state: &DomainState, holders: &[alondra_engine_ports::admission::DiskHolder]) -> String {
    holders.iter().map(|holder| format!("{} {:.2} GB", key_text(state, &holder.key), holder.bytes as f64 / 1_000_000_000.0)).collect::<Vec<_>>().join(", ")
}

fn key_text(state: &DomainState, key: &Key) -> String {
    match key {
        Key::Task(task) => task.0.clone(),
        Key::Run(run) => format!("scheduled run {run}"),
        Key::Resume(session) => format!("{} coming back", open_task_of(state, session).map_or_else(|| session.clone(), |task| task.0)),
        Key::Turn(task) => format!("{task} waiting for its turn"),
    }
}

/// How many slots are taken, worded for the log: never more than there are, with the tasks that work
/// beyond them told apart.
fn slots_line(working: usize, limit: u32, back: Option<CameBack>) -> String {
    let taken = working.min(limit as usize);
    let more = match (working - taken, back) {
        (0, _) => return format!("{taken} of {limit} working"),
        (more, Some(CameBack::Answer)) => format!("{more} more back from the user's answer"),
        (more, Some(CameBack::Pause)) => format!("{more} more back from a pause"),
        (1, None) => "1 more until its next pause".into(),
        (more, None) => format!("{more} more until their next pause"),
    };
    format!("{taken} of {limit} working, {more}")
}

/// Why the queue does not move, worded for the log; none for the minute between two starts.
#[allow(clippy::too_many_arguments)]
pub(crate) fn hold_line(state: &DomainState, queued: usize, head: &str, priority: TaskPriority, hold: &Hold, back: Option<CameBack>, working: &[TaskId], on_user: &[TaskId], paused: usize) -> Option<String> {
    let list = |tasks: &[TaskId]| tasks.iter().map(|task| task.0.as_str()).collect::<Vec<_>>().join(", ");
    let why = match hold {
        Hold::Spacing { .. } => return None,
        Hold::Update { provider } => format!("{} is being updated", provider.display_name()),
        Hold::Slots { working: count, limit } => {
            let starting = count.saturating_sub(working.len());
            let mut why = format!("{} ({}{})", slots_line(*count, *limit, back), list(working),
                if starting > 0 { format!(", {starting} starting") } else { String::new() });
            if !on_user.is_empty() {
                why.push_str(&format!("; waiting on the user, not counted: {}", list(on_user)));
            }
            why
        }
        Hold::Memory { why, free } => format!("memory has no room for one more node: {why} ({} free)", free.map_or_else(|| "unknown".into(), |free| format!("{free}%"))),
        Hold::BuildDisk { free, needed, name, via } => format!("the disk “{name}” has no room for one more build: {} free of {} needed, reached through {via}",
            bytes_text(*free, Lang::En), bytes_text(*needed, Lang::En)),
        Hold::Disk { free, needed, holders } => {
            let mut why = format!("the disk has no room for one more build: {} free of {} needed", bytes_text(*free, Lang::En), bytes_text(*needed, Lang::En));
            if !holders.is_empty() {
                why.push_str(&format!(", reserved by {}", holders_line(state, holders)));
            }
            why
        }
    };
    let paused = if paused > 0 { format!("; {paused} node(s) paused") } else { String::new() };
    Some(format!("the admission gate holds {queued} waiting (next {head}, {priority:?}): {why}{paused}"))
}

fn task_of(state: &DomainState, key: &Key) -> Option<TaskId> {
    match key {
        Key::Task(task) | Key::Turn(task) => Some(task.clone()),
        Key::Resume(session) => open_task_of(state, session),
        Key::Run(run) => state.schedule.runs.get(&run.as_str().into()).and_then(|run| run.task_id.clone()),
    }
}

/// A start still worth waiting for: its task is open and has no live node, its run still waits
/// to launch, or its node still has an open task.
fn still_waits(state: &DomainState, key: &Key) -> bool {
    match key {
        Key::Resume(session) => open_task_of(state, session).is_some(),
        Key::Task(task) => state.tasks.get(task).is_some_and(|task| !task.archived && !task.state.terminal()
            && !matches!(task.state, TaskState::Closing)
            && task.agent_id.as_ref().is_none_or(|agent| !state.agents.get(agent).is_some_and(|agent| agent.phase.live()))),
        Key::Run(run) => state.scheduled_launch_guard(&run.as_str().into()).is_ok(),
        Key::Turn(task) => state.waits_for_turn(task),
    }
}

/// The tasks that use a slot, as `DomainState::takes_slot` says: the one count the gate, the Tasks
/// list and the header share. A task that owns a slot uses it while it or Alondra does something for
/// it, and lends it while it waits for the user or its node is paused, one the disk's floor held
/// while the turn it runs ends included.
pub fn working_tasks(domain: &dyn Runtime, state: &DomainState) -> BTreeSet<TaskId> {
    let read = domain.read();
    if read.index().describes(state) {
        return slot_tasks(state, read.index());
    }
    slot_tasks(state, &alondra_domain_model::ReadIndex::build(state))
}

/// The open tasks whose node holds a slot in `index`, the read index of `state`.
pub(crate) fn slot_tasks(state: &DomainState, index: &alondra_domain_model::ReadIndex) -> BTreeSet<TaskId> {
    let nodes = alondra_domain_model::NodeTasks::new(state);
    index.slots().iter()
        .filter_map(|agent| nodes.current(agent).filter(|task| !task.over()).map(|task| task.id.clone()))
        .collect()
}

fn turns_held_for_disk(state: &DomainState) -> impl Iterator<Item = TaskId> + '_ {
    state.paused_nodes().into_iter().filter(|(agent, pause)| pause.reason == PauseReason::Disk && state.through_sdk(agent))
        .filter_map(|(agent, _)| state.node_task(&agent).filter(|task| !task.over()).map(|task| task.id.clone()))
        .filter(|task| state.lifecycle_of(task).is_ok_and(|lifecycle| matches!(lifecycle.activity(), alondra_domain::ActivityView::Working | alondra_domain::ActivityView::OwnWork)))
}

/// Whether an owner of this daemon runs the host of `task`'s node. A turn the disk's floor held goes
/// on only while one does: a host that died in the middle of it leaves the task reading as working
/// with nothing to end that turn, so its node comes back through the queue once the disk has room,
/// and the takeover its resume starts either brings the session back or puts the card that says it
/// could not.
fn host_runs(domain: &dyn Runtime, state: &DomainState, task: &TaskId) -> bool {
    state.tasks.get(task).and_then(|task| task.agent_id.as_ref()).is_some_and(|agent| domain.hosts().owns(agent))
}

/// `working_tasks` with the project each one works on.
pub fn working_projects(domain: &dyn Runtime, state: &DomainState) -> BTreeMap<TaskId, Option<String>> {
    projects_of(state, working_tasks(domain, state).iter())
}

/// Those of `tasks` the disk is reserved for: a paused node reserves nothing, whatever its held turn
/// still runs, so the nodes the disk stopped never keep each other from coming back.
pub fn reserving_tasks<'a>(state: &DomainState, tasks: impl Iterator<Item = &'a TaskId>) -> BTreeMap<TaskId, Option<String>> {
    let held: BTreeSet<TaskId> = turns_held_for_disk(state).collect();
    projects_of(state, tasks.filter(|task| !held.contains(*task) && !releases_disk(state, task)))
}

fn projects_of<'a>(state: &DomainState, tasks: impl Iterator<Item = &'a TaskId>) -> BTreeMap<TaskId, Option<String>> {
    tasks.map(|task| (task.clone(), state.tasks.get(task).and_then(|task| task.project.clone()))).collect()
}

/// The disk fell under its floor: the next turn of every node at work but the one that took least
/// waits for room, with no card, and comes back through the queue. The turns they run go on, and a
/// node of `claude --bg`, whose next turn cannot wait, goes on too.
pub fn hold_for_disk(domain: &dyn Runtime, now: Millis) {
    let state = domain.state();
    let gate = &domain.admission();
    let pauses = gate.pauses(domain);
    let working = working_tasks(domain, &state).into_iter().filter(|task| state.tasks.get(task).is_some_and(|task| !task.closing()));
    let at_work: Vec<crate::disk_peaks::AtWork> = working.filter_map(|task| {
        let session = crate::pauses::session_of(&state, &task)?;
        Some(crate::disk_peaks::AtWork {
            used: domain.machine_watch().disk_used(&task),
            can_wait: crate::pauses::through_sdk(domain, &session),
            held: pauses.paused.contains_key(&session),
            task,
        })
    }).collect();
    for task in crate::disk_peaks::to_hold(&at_work) {
        let Some(session) = crate::pauses::session_of(&state, &task) else { continue };
        log!("the disk is under its floor: the next turn of {session} ({task}) waits for room");
        gate.hold_back(domain, &session, Reason::Disk, now);
    }
}

/// A task whose dependencies are not done cannot start, so it is never the next of the queue.
fn waits_for_dependencies(state: &DomainState, task: &TaskId) -> bool {
    state.tasks.get(task).is_some_and(|task| !state.unmet_dependency_ids(task).is_empty())
}

/// The queued launches whose turn may come: one whose start failed waits out its retry or the
/// user's answer to its card where it is, keeping its place without holding back the rest.
fn queued_launches(domain: &dyn Runtime, store: &ReadTransaction<'_>, state: &DomainState, now: Millis) -> Vec<Waiting> {
    domain.machine_watch().learn_checkouts(store, state);
    let rows = store.launch_queue().unwrap_or_default();
    if rows.is_empty() {
        return vec![];
    }
    let retries = store.start_retries().unwrap_or_default();
    let blocked: BTreeSet<TaskId> = store.auto_launches().unwrap_or_default().into_iter()
        .filter(|row| row.state == AutoLaunchState::Blocked && row.reason != Some(AutoLaunchReason::UsageExhausted))
        .map(|row| row.task_id).collect();
    rows.into_iter()
        .filter(|row| !blocked.contains(&row.task_id) && retries.get(&row.task_id).is_none_or(|(_, at)| *at <= now)
            && !state.plan_review_pending(&row.task_id) && !paused_in_queue(state, &row.task_id) && !waits_for_dependencies(state, &row.task_id))
        .map(|row| Waiting {
        priority: priority_of(state, Some(&row.task_id)),
        key: Key::Task(row.task_id),
        resuming: false,
        since: row.enqueued_at,
    }).collect()
}

/// The providers whose turns wait for an update of their program.
fn updating(domain: &dyn Runtime) -> BTreeSet<Provider> {
    alondra_core::program_updates::held_providers(domain.home())
}

/// The provider of `held` that `task` runs on: its own once it has a node, before that the one
/// that was chosen for it, which nothing else can take its place.
fn waits_for_update(state: &DomainState, task: &TaskId, held: &BTreeSet<Provider>) -> Option<Provider> {
    let task = state.tasks.get(task)?;
    let provider = if task.agent_id.is_some() {
        task.provider
    } else {
        let selection = task.selection.as_ref()?;
        selection.account.as_ref().map(|account| account.provider)
            .or_else(|| selection.requested.as_ref().filter(|_| !selection.allow_model_substitution).map(|model| model.provider))?
    };
    held.contains(&provider).then_some(provider)
}

/// What `options.toml` sets and what this Mac takes with its nodes measured at what `mac` says.
fn node_limits(domain: &dyn Runtime, mac: &MacState) -> (NodeLimit, NodeLimits) {
    let file = alondra_daemon_engine_model::options::options_at(domain.home()).unwrap_or_default();
    let (cores, memory) = if mac.cpus > 0 && mac.memory_total > 0 { (mac.cpus, mac.memory_total) } else { domain.ports().machine().size() };
    (file.max_working_nodes, NodeLimits::of(cores, memory, mac.node_cost.unwrap_or(crate::node_cost::DEFAULT)))
}

/// The highest number Settings offers and `set_limit` takes on this Mac.
pub fn most_working_nodes(domain: &dyn Runtime) -> u32 {
    let (cores, memory) = domain.ports().machine().size();
    NodeLimits::of(cores, memory, crate::node_cost::DEFAULT).most
}

fn limit_setting(setting: NodeLimit, limits: NodeLimits, tuning: Tuning) -> Limit {
    match (setting, tuning.limit) {
        (NodeLimit::Fixed(_), _) => Limit::Fixed(limits.applied(setting)),
        (NodeLimit::Auto, Some(limit)) => limit,
        (NodeLimit::Auto, None) => Limit::Auto { max: limits.auto },
    }
}

/// Writes `max_working_nodes` into `options.toml`, keeping the rest of the file; the gate
/// rereads it on its next decision.
pub fn set_node_limit(home: &Path, limit: NodeLimit) -> Result<(), &'static str> {
    let path = alondra_core::options::path_in(home);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return Err("Alondra could not read options.toml"),
    };
    let written = alondra_core::options::with_node_limit(&text, limit).map_err(|_| "options.toml has an error: fix it first")?;
    let temporary = path.with_extension("toml.tmp");
    std::fs::write(&temporary, written).and_then(|()| std::fs::rename(&temporary, &path))
        .map_err(|_| "Alondra could not write options.toml")
}

fn snapshot_locked(domain: &dyn Runtime, state: &DomainState, inner: &Inner, queued: Vec<Waiting>, now: Millis) -> Snapshot {
    let waiting = waiting_turns(state);
    let turn_waits = queued_turns(state, inner, &waiting, now);
    let busy = working_tasks(domain, state);
    let paused = |task: &TaskId| crate::pauses::session_of(state, task).is_some_and(|session| inner.saved.pauses.paused.contains_key(&session));
    let waiting_again: BTreeSet<&Key> = queued.iter()
        .filter(|waiting| !matches!(&waiting.key, Key::Task(task) if domain.engine().is_launching(task)))
        .map(|waiting| &waiting.key).collect();
    let in_flight: Vec<Option<TaskId>> = inner.admitted.iter()
        .filter(|(key, at)| holds_slot(domain, key, *at, now) && !waiting_again.contains(key) && !inner.at_work.contains(key))
        .filter_map(|(key, _)| {
            let task = task_of(state, key);
            let counts = match (key, &task) {
                (Key::Resume(_), None) => false,
                (Key::Resume(session), Some(task)) => !busy.contains(task) && !paused(task)
                    && state.tasks.get(task).is_some_and(|task| !task.over())
                    && !state.node_waits_on_user(&AgentId(session.clone())),
                (_, None) => true,
                (_, Some(task)) => !busy.contains(task) && !paused(task)
                    && state.tasks.get(task).is_none_or(|task| !task.over() && task.agent_id.is_none() && task.paused_in_queue.is_none()),
            };
            counts.then_some(task)
        })
        .collect();
    // A start counts until its task has a node, and a resume until its node is seen at work; from
    // then on the node's own phase says whether it takes a slot, as a node of the Agent SDK that
    // ends its first turn on a card within seconds.
    let turning: Vec<&TaskId> = on_their_way(inner).filter(|task| waiting.contains(*task) && !busy.contains(*task) && !state.goes_on_without_a_slot(task)).collect();
    let working = busy.len() + in_flight.len() + turning.len();
    let admitted = inner.admitted.iter().filter(|(_, at)| now - at < IN_FLIGHT).count();
    let working_tasks: BTreeSet<TaskId> = busy.iter().cloned().chain(in_flight.into_iter().flatten()).chain(turning.into_iter().cloned()).collect();
    let mut all: BTreeMap<Key, Waiting> = inner.asking.iter()
        .filter(|(key, _)| still_waits(state, key) && !matches!(key, Key::Task(task) if paused_in_queue(state, task) || waits_for_dependencies(state, task)))
        .map(|(key, waiting)| {
            let priority = match key {
                Key::Task(task) => priority_of(state, Some(task)),
                _ => waiting.priority,
            };
            (key.clone(), Waiting { priority, ..waiting.clone() })
        }).collect();
    for waiting in queued.into_iter().filter(|waiting| still_waits(state, &waiting.key)) {
        all.insert(waiting.key.clone(), waiting);
    }
    let usage_clear = !domain.engine().usage_paused();
    let probe = alondra_engine_ports::api::outage_probe(&inner.saved.pauses.paused, domain.engine().api_watch(), now);
    let resumed = &inner.saved.pauses.resumed;
    let held_turns: BTreeSet<TaskId> = turns_held_for_disk(state).filter(|task| host_runs(domain, state, task)).collect();
    let returning = inner.saved.pauses.paused.iter()
        .filter(|(_, paused)| !(paused.reason == Reason::Disk && held_turns.contains(&paused.task)))
        .filter(|(session, _)| inner.refused.get(*session).is_none_or(|refused| lifecycle_revision(state, session) != Some(*refused)))
        .filter(|(session, paused)| resumed.contains_key(*session) || !(matches!(paused.reason, Reason::Declared { .. }) && runs_own_work(state, &paused.task)))
        .filter(|(session, paused)| resumed.contains_key(*session) || match &paused.reason {
        Reason::ApiError(retry) if retry.outage => domain.engine().api_watch().answered_since(paused.since) || probe.as_ref() == Some(*session),
        _ => paused.returns(usage_clear && (!matches!(paused.reason, Reason::Usage)
            || domain.engine().usage_ready(state, &paused.task, paused.since, now)), domain.engine().api_watch().answered_since(paused.since), now),
    });
    for (session, paused) in returning {
        let key = Key::Resume(session.clone());
        if still_waits(state, &key) {
            all.insert(key.clone(), Waiting { key, priority: priority_of(state, Some(&paused.task)), resuming: true, since: paused.since });
        }
    }
    for (task, since) in turn_waits {
        let key = Key::Turn(task.clone());
        all.insert(key.clone(), Waiting { key, priority: priority_of(state, Some(task)), resuming: true, since });
    }
    let own_slot: BTreeSet<Key> = all.keys().filter(|key| !matches!(key, Key::Turn(_)) && task_of(state, key).is_some_and(|task| carries_its_slot(state, &task))).cloned().collect();
    let queue = disk_returns_first(ordered(all.into_values().collect()), &inner.saved.pauses);
    let (mut queue, others): (Vec<Waiting>, Vec<Waiting>) = queue.into_iter().partition(|waiting| own_slot.contains(&waiting.key));
    queue.extend(others);
    let (queue, volume_holds) = volume_held_last(domain, state, queue);
    let held = updating(domain);
    let update_holds: BTreeMap<Key, Provider> = queue.iter()
        .filter_map(|waiting| Some((waiting.key.clone(), waits_for_update(state, &task_of(state, &waiting.key)?, &held)?)))
        .collect();
    let (mut queue, waiting_for_update): (Vec<Waiting>, Vec<Waiting>) = queue.into_iter().partition(|waiting| !update_holds.contains_key(&waiting.key));
    queue.extend(waiting_for_update);
    let mut mac = domain.machine_watch().mac();
    let mut observed = BTreeSet::new();
    mac.observed_in_flight = inner.admitted.iter()
        .filter(|(_, at)| now - at < IN_FLIGHT && mac.observed_nodes_at.is_some_and(|measured| measured >= *at && measured <= now && now - measured <= 30_000))
        .filter_map(|(key, _)| match key {
            Key::Resume(session) => Some(AgentId(session.clone())),
            _ => task_of(state, key).and_then(|task| state.tasks.get(&task)?.agent_id.clone()),
        })
        .filter(|agent| observed.insert(agent.clone()))
        .filter_map(|agent| mac.observed_nodes.get(&agent))
        .map(|bytes| (*bytes).min(mac.node_cost() as u64))
        .fold(0u64, u64::saturating_add);
    let (setting, limits) = node_limits(domain, &mac);
    let limit = limit_setting(setting, limits, inner.tuning).count();
    let head = queue.iter().find(|waiting| !matches!(waiting.key, Key::Turn(_))).and_then(|head| task_of(state, &head.key));
    let reserving = reserving_tasks(state, working_tasks.iter().filter(|task| Some(*task) != head.as_ref()));
    let project = head.and_then(|task| state.tasks.get(&task)).and_then(|task| task.project.as_deref());
    let reservation_head = queue.first().map(|head| task_of(state, &head.key).map(Key::Task).unwrap_or_else(|| head.key.clone()));
    let disk = domain.machine_watch().disk_decision(&reserving, project, reservation_head.as_ref(), &|task| releases_disk(state, task), now);
    let returns = inner.returns.seeing(state, &working_tasks, working, limit as usize);
    let mut snapshot = Snapshot { places: places_of(state, &queue), queue, working, working_tasks, returns, limit, setting, limits, mac, in_flight: admitted, hold: None,
        disk: disk.room, disk_needed: disk.needed, disk_holders: disk.holders, volume_holds, own_slot, update_holds, disk_detail: disk.detail };
    snapshot.hold = snapshot.next_start().and_then(|head| hold_of(inner, head, &snapshot, now).err());
    snapshot
}

fn places_of(state: &DomainState, queue: &[Waiting]) -> Vec<(TaskId, Waiting)> {
    let mut placed = BTreeSet::new();
    queue.iter().filter_map(|waiting| Some((task_of(state, &waiting.key)?, waiting.clone())))
        .filter(|(task, _)| placed.insert(task.clone())).collect()
}

/// The queue with the starts that write to a low volume behind the rest, each with what holds it:
/// only they wait for that volume.
fn volume_held_last(domain: &dyn Runtime, state: &DomainState, queue: Vec<Waiting>) -> (Vec<Waiting>, BTreeMap<Key, Hold>) {
    let tasks: Vec<(Key, TaskId)> = queue.iter().filter(|waiting| !matches!(waiting.key, Key::Turn(_)))
        .filter_map(|waiting| Some((waiting.key.clone(), task_of(state, &waiting.key)?))).collect();
    if tasks.is_empty() {
        return (queue, BTreeMap::new());
    }
    let writers = domain.machine_watch().writers(state);
    let low = domain.machine_watch().low_volumes(&writers, tasks.iter().map(|(_, task)| task), worktrees_root(domain).as_deref());
    let holds: BTreeMap<Key, Hold> = tasks.iter().zip(low).filter_map(|((key, _), (_, low))| {
        let low = low.into_iter().next()?;
        let hold = Hold::BuildDisk { free: low.space.shown_free(), needed: low.needed(), via: low.via_text(), name: low.name };
        Some((key.clone(), hold))
    }).collect();
    let (held, mut free): (Vec<Waiting>, Vec<Waiting>) = queue.into_iter().partition(|waiting| holds.contains_key(&waiting.key));
    free.extend(held);
    (free, holds)
}

fn worktrees_root(domain: &dyn Runtime) -> Option<std::path::PathBuf> {
    alondra_daemon_engine_model::options::options_at(domain.home()).unwrap_or_default().worktrees_root.map(|root| root.path)
}

/// The node of `session` found no room to write `path`.
pub(crate) fn name_full_path(domain: &dyn Runtime, session: &str, path: std::path::PathBuf) {
    if let Some(task) = open_task_of(&domain.state(), session) {
        domain.machine_watch().name_path(task, path);
    }
}

/// The low volumes besides the Mac's own that open tasks write to, each once.
pub(crate) fn low_disks(domain: &dyn Runtime) -> Vec<crate::build_volumes::LowVolume> {
    let state = domain.state();
    domain.machine_watch().learn_checkouts(&domain.live_read(), &state);
    let writers = domain.machine_watch().writers(&state);
    let open = state.tasks.iter().filter(|(_, task)| !task.over()).map(|(id, _)| id);
    let found: BTreeMap<_, _> = domain.machine_watch().low_volumes(&writers, open, worktrees_root(domain).as_deref())
        .into_iter().flat_map(|(_, low)| low).map(|low| (low.mount.clone(), low)).collect();
    found.into_values().collect()
}

/// Takes a new reading of the volumes open tasks write to: never under the gate's lock.
pub(crate) fn read_build_volumes(domain: &dyn Runtime) {
    let state = domain.state();
    domain.machine_watch().learn_checkouts(&domain.own_read(), &state);
    let writers = domain.machine_watch().writers(&state);
    let open = state.tasks.iter().filter(|(_, task)| !task.over()).map(|(id, _)| id);
    domain.machine_watch().read_volumes(&writers, open, worktrees_root(domain).as_deref());
}

/// A task that reserves nothing on the disk any more: cancelled, done, ending, closing or gone.
pub(crate) fn releases_disk(state: &DomainState, task: &TaskId) -> bool {
    state.tasks.get(task).is_none_or(|task| task.over() || task.state == TaskState::Closing)
}

/// The user pauses a task that waits in the queue to start, as a fact of the domain: its row
/// stays in the queue with its age, and nothing starts it until they resume it.
pub fn hold_queued(domain: &dyn Runtime, task: &TaskId, now: Millis) -> Result<(), &'static str> {
    const NOT_QUEUED: &str = "This task is not queued";
    if !queued_now(domain, task) {
        return Err(NOT_QUEUED);
    }
    if let Err(error) = system_command(domain, alondra_domain_model::Command::PauseQueuedTask { task_id: task.clone(), at: now }) {
        log!("{task} was not paused in the queue: {error:?}");
        return Err(NOT_QUEUED);
    }
    let gate = &domain.admission();
    let mut inner = gate.lock();
    let key = Key::Task(task.clone());
    inner.asking.remove(&key);
    inner.admitted.retain(|(admitted, _)| *admitted != key);
    drop(inner);
    gate.poke();
    Ok(())
}

/// The user resumed a queued task they paused: the gate starts it when its turn comes.
pub fn release_queued(domain: &dyn Runtime, task: &TaskId) -> Result<(), &'static str> {
    system_command(domain, alondra_domain_model::Command::ResumeQueuedTask { task_id: task.clone() })
        .map_err(|_| "This node or task is not paused")?;
    domain.admission().poke();
    Ok(())
}

pub(crate) fn system_command(domain: &dyn Runtime, command: alondra_domain_model::Command) -> Result<(), alondra_domain_model::DomainError> {
    let state = domain.state();
    domain.system_command(alondra_domain_model::CommandEnvelope {
        protocol_version: alondra_domain_model::PROTOCOL_VERSION,
        data_epoch: state.data_epoch.clone(),
        command_id: format!("queue-pause-{}", alondra_foundation::random_hex(8)).into(),
        expected_revision: state.revision,
        command,
    }).map(|_| ())
}

fn queued_now(domain: &dyn Runtime, task: &TaskId) -> bool {
    let store = domain.store().lock_or_exit("the domain store");
    if store.launch_queue().ok().is_some_and(|rows| rows.iter().any(|row| &row.task_id == task)) {
        return true;
    }
    let planned = store.launch_plan(task).ok().flatten().is_some();
    drop(store);
    let state = domain.state();
    planned && domain.admission().lock().asking.contains_key(&Key::Task(task.clone()))
        && state.tasks.get(task).is_some_and(|task| alondra_engine_ports::launch::candidate(&state, task))
}

const AUTO_ORIGIN: &str = "auto";

/// A task the user paused in the queue, a fact of the domain: nothing starts it until they resume
/// it, and its row stays in the queue with its age.
pub(crate) fn paused_in_queue(state: &DomainState, task: &TaskId) -> bool {
    state.tasks.get(task).is_some_and(|task| task.paused_in_queue.is_some() && !task.over() && !task.archived)
}

fn queue_pauses(state: &DomainState) -> impl Iterator<Item = (&TaskId, Millis)> {
    state.tasks.values().filter(|task| !task.over() && !task.archived).filter_map(|task| task.paused_in_queue.map(|since| (&task.id, since)))
}

pub(crate) fn held_by_user(domain: &dyn Runtime, task: &TaskId) -> bool {
    paused_in_queue(&domain.state(), task)
}

/// The local ISO time of `millis`, which each screen words in its reader's language.
fn instant(millis: Millis) -> String {
    alondra_foundation::log::local_iso(millis.div_euclid(1000) as _, 0)
}

/// Queued tasks an older daemon paused in the gate's own file, with their row taken out of the
/// queue: the row goes back and the pause becomes the domain's.
fn hand_queue_pauses(domain: &dyn Runtime, held: BTreeMap<TaskId, crate::pauses::Held>) {
    for (task, held) in held {
        let state = domain.state();
        if !state.tasks.get(&task).is_some_and(|open| !open.over() && !open.archived && open.agent_id.is_none()) {
            continue;
        }
        let mut store = domain.store().lock_or_exit("the domain store");
        let queued = store.launch_queue().ok().is_some_and(|rows| rows.iter().any(|row| row.task_id == task));
        if held.origin != AUTO_ORIGIN && !queued {
            if let Err(error) = store.enqueue_launch(&task, &held.body, &held.origin, held.since) {
                log!("{task} stays paused in the gate's file: its launch could not go back to the queue ({error:#})");
                continue;
            }
        }
        drop(store);
        if let Err(error) = system_command(domain, alondra_domain_model::Command::PauseQueuedTask { task_id: task.clone(), at: held.since }) {
            log!("{task}'s pause in the queue was not handed to the domain: {error:?}");
        }
    }
}

/// The place and the wait of a queued task, worded for the orchestrator.
pub(crate) fn queued_text(domain: &dyn Runtime, task: &TaskId, now: Millis) -> String {
    let Some(pacing) = domain.admission().live(domain, now) else { return "It waits in the queue for a free slot.".into() };
    let Some(place) = pacing.queued.iter().find(|queued| queued.task_id == task.0) else {
        return "It waits in the queue for a free slot.".into();
    };
    let why = match &place.hold {
        LiveHold::Slots { working, limit, back } => slots_line(*working, *limit, *back),
        LiveHold::Memory { free: Some(free) } => format!("the Mac is short of memory ({free}% free)"),
        LiveHold::Memory { free: None } => "the Mac is short of memory".into(),
        LiveHold::Cpu { load, cpus } => format!("the Mac is very busy (load {load} on {cpus} cores)"),
        LiveHold::Next => "it starts within a minute".into(),
        LiveHold::Update { program } => format!("{program} is being updated"),
        LiveHold::BuildDisk { free, needed, name, via } => format!("the disk “{name}” has no room for one more build ({} free of {} needed, reached through {via})",
            bytes_text(*free, Lang::En), bytes_text(*needed, Lang::En)),
        LiveHold::Disk { free, needed, holders } => {
            let held = holders.iter().map(|holder| match &holder.title {
                Some(title) => format!("“{title}” {}", bytes_text(holder.bytes, Lang::En)),
                None => format!("a scheduled run {}", bytes_text(holder.bytes, Lang::En)),
            }).collect::<Vec<_>>();
            let by = match held.split_last() {
                None => String::new(),
                Some((last, [])) => format!("; reserved by {last}"),
                Some((last, rest)) => format!("; reserved by {} and {last}", rest.join(", ")),
            };
            format!("the disk has no room for one more build ({} free of {} needed{by})", bytes_text(*free, Lang::En), bytes_text(*needed, Lang::En))
        }
    };
    format!("It waits in the queue, {} of {}: {why}. Alondra starts it by itself when its turn comes; you do not need to launch it again.",
        place.position, place.of)
}

/// Starts the queued launches whose turn came, and wakes the callers that asked the gate.
pub async fn run(domain: Arc<dyn Runtime>, home: PathBuf) {
    run_every(domain, home, TICK, || {}).await
}

/// `run`, looking again every `tick` when nothing wakes it; `looked` is told of each look.
pub async fn run_every(domain: Arc<dyn Runtime>, home: PathBuf, tick: Duration, looked: impl Fn() + Send) {
    let mut changes = domain.subscribe();
    loop {
        if let Err(error) = pass(&*domain, &home).await {
            log!("the admission gate could not start a queued launch: {error:#}");
        }
        looked();
        tokio::select! {
            () = alondra_core::clock::sleep(tick) => {}
            () = domain.admission().changed.notified() => {}
            changed = changes.changed() => if changed.is_err() { return },
        }
    }
}

/// One look at the queue: drops what no longer waits, and lets the head start.
pub async fn pass(domain: &dyn Runtime, home: &Path) -> anyhow::Result<()> {
    pass_at(domain, home, alondra_core::now_millis()).await
}

/// `pass` at `now`: looks at the pauses, then lets the head of the queue go, a paused node by
/// telling it to carry on. It never pauses a working node.
pub async fn pass_at(domain: &dyn Runtime, home: &Path, now: Millis) -> anyhow::Result<()> {
    let state = domain.state();
    let rows = domain.store().lock_or_exit("the domain store").launch_queue()?;
    for row in rows.iter().filter(|row| !still_waits(&state, &Key::Task(row.task_id.clone()))) {
        domain.store().lock_or_exit("the domain store").dequeue_launch(&row.task_id)?;
    }
    let gate = &domain.admission();
    gate.return_slots(domain, now);
    let to_halt;
    let grants;
    let granted_in;
    let holds;
    let reading;
    let head = {
        let queued = queued_launches(domain, &domain.own_read(), &state, now);
        let unready = executions_held(domain, &state);
        let mut inner = gate.lock_with(domain);
        let state = domain.state();
        inner.asking.retain(|key, _| still_waits(&state, key));
        crate::pauses::look(domain, &state, &mut inner.saved.pauses, now);
        note_at_work(domain, &mut inner, &state);
        grants = grant_turns(domain, &state, &mut inner, &unready, queued.clone(), now);
        granted_in = state.clone();
        let snapshot = snapshot_locked(domain, &state, &inner, queued, now);
        holds = turn_holds(domain, &state, &inner, &snapshot, &[], now);
        reading = gate.next_hold_reading();
        gate.save_with(domain, &mut inner);
        let held = snapshot.next_held();
        if inner.told.due(held.as_ref().and_then(|(_, hold)| Cause::of(hold)), now)
            && let Some(line) = snapshot.held_line(&state, inner.saved.pauses.paused.len()) {
            let detail = snapshot.disk_detail.as_deref()
                .map(|detail| format!("; {detail}")).unwrap_or_default();
            log!("{line}{detail}; {}", snapshot.mac.memory_detail(snapshot.in_flight));
        }
        let head = match (snapshot.next_start(), snapshot.hold.as_ref()) {
            (Some(head), None) if inner.asking.contains_key(&head.key) => {
                gate.turn.send_modify(|turn| *turn += 1);
                None
            }
            (Some(Waiting { key: Key::Resume(session), .. }), None) => {
                log!("the admission gate admits a resume; {}; {}", snapshot.mac.memory_detail(snapshot.in_flight), snapshot.disk_detail.as_deref().unwrap_or("disk unavailable"));
                let session = session.clone();
                let own_slot = snapshot.own_slot.contains(&Key::Resume(session.clone()));
                resume_locked(domain, &mut inner, &session, now);
                admit(domain, &state, &mut inner, Key::Resume(session), now);
                gate.save_with(domain, &mut inner);
                if own_slot {
                    gate.poke();
                }
                None
            }
            (Some(head), None) => {
                log!("the admission gate admits queued work; {}; {}", snapshot.mac.memory_detail(snapshot.in_flight), snapshot.disk_detail.as_deref().unwrap_or("disk unavailable"));
                let key = head.key.clone();
                admit(domain, &state, &mut inner, key.clone(), now);
                gate.save_with(domain, &mut inner);
                Some(key)
            }
            _ => None,
        };
        to_halt = crate::pauses::to_halt(domain, &state, &inner.saved.pauses);
        head
    };
    let granted = gate.record_grants(domain, grants, now);
    gate.deliver_owed(domain);
    record_holds(domain, reading, holds);
    go_on(domain, &granted_in, &granted);
    for (session, paused) in to_halt {
        crate::pauses::hold_sdk_turn(domain, &session, &paused);
    }
    domain.hosts().close_hosts_of_ended_nodes(&state);
    let Some(Key::Task(task)) = head else { return Ok(()) };
    let Some(row) = domain.store().lock_or_exit("the domain store").launch_queue()?.into_iter().find(|row| row.task_id == task) else {
        return Ok(());
    };
    LaunchBody::from_queue(&row.body)?;
    log!("the admission gate starts {task}, queued since {}", row.enqueued_at);
    match domain.engine().launch(home, row.body.clone()).await {
        Ok(_) => {
            let mut store = domain.store().lock_or_exit("the domain store");
            store.dequeue_launch(&task)?;
            store.set_start_retry(&task, None)?;
        }
        Err(_) if domain.engine().start_ended(&task).map_err(anyhow::Error::msg)? => {}
        Err(error) => {
            log!("the admission gate could not start {task}: {}", error.message);
            refused(domain, &task, &error, now)?;
        }
    }
    Ok(())
}

/// A launch the gate let through and that did not start stays in the queue: a refusal that clears
/// by itself (usage, disk) is tried again on a later turn, any other is a failed start, tried again
/// by itself and then put to the user. The launch records the failures it knows.
fn refused(domain: &dyn Runtime, task: &TaskId, error: &alondra_domain_model::DomainError, now: Millis) -> anyhow::Result<()> {
    domain.admission().not_started(&Key::Task(task.clone()));
    if domain.engine().is_launching(task) || matches!(error.code.as_str(), "launch_failed" | "workspace_untrusted" | "usage_exhausted" | "worktrees_unavailable" | "disk_low" | "account_unavailable" | "account_signed_out" | "account_check_in_progress"
        | alondra_domain_model::capability_capacity_card::CAPABILITY_CAPACITY_CODE) {
        return Ok(());
    }
    let state = domain.state();
    if !still_waits(&state, &Key::Task(task.clone())) {
        return Ok(());
    }
    domain.engine().start_failed(task, error, now).map_err(anyhow::Error::msg)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
#[path = "turn_permit_tests.rs"]
mod turn_permit_tests;
#[cfg(test)]
#[path = "build_volumes_tests.rs"]
mod build_volumes_tests;

#[cfg(test)]
#[path = "disk_gate_tests.rs"]
mod disk_gate_tests;

#[cfg(test)]
#[path = "command_slot_tests.rs"]
mod command_slot_tests;

#[cfg(test)]
#[path = "kept_slot_tests.rs"]
mod kept_slot_tests;
