// implements: mcp-sign-in/woken-host
//! Closes the host and native process of a node that rests with nothing in them, and resumes the
//! session when the task has something to do. A resting node spends memory for nothing: on an 18 GB
//! Mac, 33 of them held 12.8 GB, nearly all of it compressed or swapped.
//!
//! The prompt cache lives on the provider's servers, so closing the process costs no cache: a
//! session resumed within the hour read 98-99 % of its context from it, as one that stayed open
//! did. What the wait saves is the 1 to 4 seconds a resume takes on a node answered at once.
//!
//! The decision reads the task's lifecycle (`DomainState::host_releasable`), and one thing outside
//! it: a node whose Claude opens a sign-in to an MCP server, then listens on loopback for the
//! browser's return, inside its own process. Closing the host closes that listener, and the browser that comes
//! back finds nothing. So the host stays open while the listener does, for at most `SIGN_IN_HOLD`,
//! and its rest begins when the listener closes. What is measured lives in memory: a restarted
//! daemon counts each rest from its start. A resume waits for a free node slot like any turn.
use alondra_engine_kernel_api::sdk_backend::SdkOf as _;
use crate::sdk_owner::SdkOwners as _;
use alondra_core::clock;
use alondra_engine_ports::Runtime;
use alondra_domain_model::{DomainState, TaskId};
use alondra_core::{Millis, now_millis};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

pub struct Timing {
    /// How long a node rests before its host closes. Of 6 521 recorded rests, the 36 % answered
    /// within two minutes keep their host; the rest leave 94 % of all resting time without one.
    pub wait: Millis,
}

impl Timing {
    pub const LIVE: Timing = Timing { wait: 2 * 60_000 };
    pub const SANDBOX: Timing = Timing { wait: 3_000 };
}

/// Claude closes its sign-in listener five minutes after it opened it, when the browser has not
/// come back. A host stays open for a listener no longer than this, whatever listens on its port.
pub const SIGN_IN_HOLD: Millis = 6 * 60_000;
/// How often the listener of a host kept open for a sign-in is looked at.
const LISTENER_LOOK: Millis = 2_000;

/// One unchanged rest of a task: any change to its lifecycle starts it again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rest {
    revision: u64,
    since: Millis,
}

#[derive(Default)]
pub struct Rests {
    resting: BTreeMap<TaskId, Rest>,
    /// The tasks kept open for a sign-in's listener, and since when.
    held: BTreeMap<TaskId, Millis>,
}

impl Rests {
    /// Takes out of `resting`, each as `(task, lifecycle revision, whether its Claude listens for a
    /// sign-in's return)`, the tasks whose host stays open for that listener, and says when to look
    /// at it again. A task leaves its rest while it is held, so its rest begins when the hold ends:
    /// the listener closed, or it outlasted `SIGN_IN_HOLD`.
    fn hold(&mut self, resting: Vec<(TaskId, u64, bool)>, now: Millis) -> (Vec<(TaskId, u64)>, Option<Millis>) {
        let mut held = BTreeMap::new();
        let (mut free, mut next) = (vec![], None::<Millis>);
        for (task, revision, listening) in resting {
            if !listening {
                free.push((task, revision));
                continue;
            }
            let since = self.held.get(&task).copied().unwrap_or(now);
            held.insert(task.clone(), since);
            if now < since + SIGN_IN_HOLD {
                let look = (now + LISTENER_LOOK).min(since + SIGN_IN_HOLD);
                next = Some(next.map_or(look, |next| next.min(look)));
            } else {
                free.push((task, revision));
            }
        }
        self.held = held;
        (free, next)
    }

    /// The tasks of `resting` whose host closes now, and when to look again: `hold`, then `due`.
    fn look(&mut self, resting: Vec<(TaskId, u64, bool)>, since: Millis, now: Millis, timing: &Timing) -> (Vec<TaskId>, Option<Millis>) {
        let (free, listener) = self.hold(resting, now);
        let (due, next) = self.due(free, since, now, timing);
        (due, [next, listener].into_iter().flatten().min())
    }

    /// Keeps only the tasks of `resting`, each as `(task, lifecycle revision)`, and returns the ones
    /// whose rest reached `wait` at `now` and when to look again: a due task still here then could
    /// not close, and is asked once more. A rest seen for the first time began at `since`, the
    /// change that announced it, however late the look comes.
    fn due(&mut self, resting: Vec<(TaskId, u64)>, since: Millis, now: Millis, timing: &Timing) -> (Vec<TaskId>, Option<Millis>) {
        let mut kept = BTreeMap::new();
        let (mut due, mut next) = (vec![], None::<Millis>);
        for (task, revision) in resting {
            let rest = self.resting.get(&task).filter(|rest| rest.revision == revision).copied().unwrap_or(Rest { revision, since: since.min(now) });
            let closes = rest.since + timing.wait;
            let look = if now >= closes {
                due.push(task.clone());
                now + timing.wait
            } else {
                closes
            };
            next = Some(next.map_or(look, |next| next.min(look)));
            kept.insert(task, rest);
        }
        self.resting = kept;
        (due, next)
    }
}

/// Whether the Claude of `task`'s node is opening a sign-in Connect asked for, or still listens on
/// loopback for the browser's return of one it opened: its host must stay open for the return to
/// reach it.
pub fn listens_for_a_sign_in(domain: &dyn Runtime, state: &DomainState, task: &TaskId) -> bool {
    let opening = alondra_engine_ports::mcp::openings(domain.as_runtime()).opening(task);
    let node = state.tasks.get(task).and_then(|task| state.mcp.get(task.agent_id.as_ref()?));
    let returns = domain.ports().sign_in_returns();
    holds_for_a_sign_in(opening, node, &|port| returns.listening(port))
}

/// Whether a node holds its host for a sign-in: its Claude is `opening` one, or something still
/// `listening` on the callback port of a sign-in it opened. A sign-in that does not come back to
/// Claude (a connector's page) holds nothing.
fn holds_for_a_sign_in(opening: bool, node: Option<&alondra_domain_model::NodeMcp>, listening: &dyn Fn(u16) -> bool) -> bool {
    opening || node.is_some_and(|node| node.sign_ins.values().filter_map(|open| open.callback_port).any(listening))
}

/// The tasks whose host this daemon owns and may close, with their lifecycle revision and whether
/// their Claude listens for a sign-in's return.
fn resting(domain: &dyn Runtime, state: &DomainState) -> Vec<(TaskId, u64, bool)> {
    state.tasks.values().filter(|task| !task.over()).filter_map(|task| {
        let agent = task.agent_id.as_ref()?;
        if !(domain.owns_sdk_host(agent) && state.host_releasable(&task.id)) {
            return None;
        }
        let revision = state.lifecycle_of(&task.id).ok()?.revision();
        Some((task.id.clone(), revision, listens_for_a_sign_in(domain, state, &task.id)))
    }).collect()
}

/// Asks to close what rested long enough, and says when to look again. A closed node with work
/// comes back through the gate: its turn waits for a slot (`Admission::may_take_turn`), and the gate
/// takes the task over when it gives one. `since` is when the changes this look reads began.
pub fn pass(domain: &dyn Runtime, rests: &mut Rests, since: Millis, now: Millis, timing: &Timing) -> Option<Millis> {
    let read = domain.read();
    let state = read.state();
    let (due, next) = rests.look(resting(domain, state), since, now, timing);
    for agent in due.iter().filter_map(|task| state.tasks.get(task).and_then(|task| task.agent_id.as_ref())) {
        domain.ask_to_release_host(agent);
    }
    next
}

/// A task's lifecycle changes many times a second while a node works, and a look walks every open
/// task: what `TellNode` brings resumes without waiting for a look.
const LOOK_SPACING: Duration = Duration::from_secs(1);

pub async fn run(domain: Arc<dyn Runtime>, timing: &'static Timing) {
    if domain.sdk().is_none() {
        return;
    }
    let mut rests = Rests::default();
    looks(domain.subscribe(), |since, now| pass(&*domain, &mut rests, since, now, timing)).await;
}

/// Calls `look` with when the first change it reads came and the time now, and again when it asks
/// or a change comes. A host closes when its rest is due, at the instant `look` names: a look a
/// change brings is spaced from the last one, a due rest is looked at on time, so when a host
/// closes depends on when its task changed, never on how its changes were notified.
async fn looks<T>(mut changes: watch::Receiver<T>, mut look: impl FnMut(Millis, Millis) -> Option<Millis>) {
    // When the first change the next look reads came: a rest it finds began then, whether the
    // change was committed just before a look, just after it, or while the look was spaced.
    let mut changed = None;
    loop {
        let now = now_millis();
        let next = look(changed.take().unwrap_or(now), now);
        let woken_by_change = match next {
            Some(at) => tokio::select! {
                result = changes.changed() => result.is_ok(),
                _ = clock::sleep(Duration::from_millis(u64::try_from(at - now).unwrap_or(0))) => false,
            },
            None => changes.changed().await.is_ok(),
        };
        if !woken_by_change {
            if changes.has_changed().is_err() {
                return;
            }
            continue;
        }
        changed = Some(now_millis());
        let spaced = clock::sleep(LOOK_SPACING);
        tokio::pin!(spaced);
        loop {
            tokio::select! {
                () = &mut spaced => break,
                result = changes.changed() => if result.is_err() { return },
            }
        }
    }
}

#[cfg(test)]
#[cfg(not(feature = "whole-engine"))]
mod tests {
    use super::*;

    const TIMING: Timing = Timing { wait: 100 };

    fn task(name: &str) -> TaskId {
        name.into()
    }

    #[test]
    fn a_rest_closes_once_it_lasted_the_wait_and_says_when_to_look() {
        let mut rests = Rests::default();
        assert_eq!(rests.due(vec![(task("t-1"), 7)], 1_000, 1_000, &TIMING), (vec![], Some(1_100)));
        assert_eq!(rests.due(vec![(task("t-1"), 7)], 1_099, 1_099, &TIMING), (vec![], Some(1_100)));
        assert_eq!(rests.due(vec![(task("t-1"), 7)], 1_100, 1_100, &TIMING), (vec![task("t-1")], Some(1_200)));
    }

    #[test]
    fn any_change_to_the_lifecycle_starts_the_rest_again() {
        let mut rests = Rests::default();
        rests.due(vec![(task("t-1"), 7)], 1_000, 1_000, &TIMING);
        assert_eq!(rests.due(vec![(task("t-1"), 8)], 1_100, 1_100, &TIMING), (vec![], Some(1_200)));
    }

    #[test]
    fn a_task_that_stopped_resting_forgets_its_rest() {
        let mut rests = Rests::default();
        rests.due(vec![(task("t-1"), 7)], 1_000, 1_000, &TIMING);
        rests.due(vec![], 1_050, 1_050, &TIMING);
        assert_eq!(rests.due(vec![(task("t-1"), 7)], 1_100, 1_100, &TIMING), (vec![], Some(1_200)));
    }

    /// The look that finds a rest may come after the change that began it: the rest counts from
    /// that change, so when the host closes does not depend on which of the two came first.
    #[test]
    fn a_rest_a_later_look_finds_counts_from_the_change_that_began_it() {
        let mut rests = Rests::default();
        assert_eq!(rests.due(vec![(task("t-1"), 7)], 1_000, 1_040, &TIMING), (vec![], Some(1_100)));
        assert_eq!(rests.due(vec![(task("t-1"), 7)], 1_060, 1_100, &TIMING), (vec![task("t-1")], Some(1_200)));
    }

    /// 24 Dec: Connect woke a resting node, whose Claude opened a sign-in and listened on loopback
    /// for the browser's return. Two minutes later its host closed as resting, the listener with
    /// it, and the browser that came back from the provider found nothing on that port. A host stays
    /// open while its Claude listens, and its rest begins when the listener closes.
    // spec: mcp-sign-in/woken-host/listening-host-stays-open [unit]
    // spec: mcp-sign-in/woken-host/opening-host-stays-open [unit]
    #[test]
    fn a_node_holds_its_host_while_its_claude_opens_a_sign_in_or_listens_on_its_callback_port() {
        use alondra_domain_model::{NodeMcp, OpenSignIn};
        let open = |port: Option<u16>| OpenSignIn { url: "https://linear.app/oauth/authorize?state=s1".into(), callback_port: port, state: port.map(|_| "s1".into()) };
        let node = |sign_ins: Vec<(&str, OpenSignIn)>| NodeMcp { sign_ins: sign_ins.into_iter().map(|(name, open)| (name.to_owned(), open)).collect(), ..NodeMcp::default() };
        let listens_on = |listening: &'static [u16]| move |port: u16| listening.contains(&port);
        let listening = node(vec![("linear", open(Some(49_200)))]);
        assert!(holds_for_a_sign_in(false, Some(&listening), &listens_on(&[49_200])), "Claude listens on the callback port of its sign-in");
        assert!(!holds_for_a_sign_in(false, Some(&listening), &listens_on(&[])), "the listener closed: nothing holds the host");
        assert!(!holds_for_a_sign_in(false, Some(&listening), &listens_on(&[49_201])), "another port's listener is not this sign-in's");
        assert!(holds_for_a_sign_in(false, Some(&node(vec![("notion", open(Some(49_300))), ("linear", open(Some(49_200)))])), &listens_on(&[49_200])), "any of its sign-ins");
        assert!(!holds_for_a_sign_in(false, Some(&node(vec![("claude.ai Gmail", open(None))])), &listens_on(&[49_200])), "a sign-in that does not come back to Claude holds nothing");
        assert!(holds_for_a_sign_in(true, None, &listens_on(&[])), "Claude is still opening a sign-in Connect asked for");
        assert!(!holds_for_a_sign_in(false, None, &listens_on(&[49_200])), "a node that reported nothing holds nothing");
    }

    // spec: mcp-sign-in/woken-host/listening-host-stays-open [unit]
    #[test]
    fn a_host_whose_claude_listens_for_a_sign_in_stays_open_until_the_listener_closes() {
        let mut rests = Rests::default();
        let listening = |listens| vec![(task("t-1"), 7, listens)];
        assert_eq!(rests.look(listening(true), 1_000, 1_000, &TIMING), (vec![], Some(1_000 + LISTENER_LOOK)), "the listener is looked at again");
        assert_eq!(rests.look(listening(true), 120_000, 120_000, &TIMING), (vec![], Some(120_000 + LISTENER_LOOK)), "far past the wait, Claude still listens");
        assert_eq!(rests.look(listening(false), 150_000, 150_000, &TIMING), (vec![], Some(150_100)), "the rest begins once the listener closed");
        assert_eq!(rests.look(listening(false), 150_100, 150_100, &TIMING), (vec![task("t-1")], Some(150_200)));
    }

    /// Something else may take the port once Claude gave it up: no listener keeps a host open for
    /// longer than Claude waits for a return.
    // spec: mcp-sign-in/woken-host/hold-ends-with-claude-wait [unit]
    #[test]
    fn a_host_stays_open_for_a_listener_no_longer_than_claude_waits_for_the_browser() {
        let mut rests = Rests::default();
        let listening = vec![(task("t-1"), 7, true)];
        assert_eq!(rests.look(listening.clone(), 1_000, 1_000, &TIMING).0, Vec::<TaskId>::new());
        assert_eq!(rests.look(listening.clone(), 1_000 + SIGN_IN_HOLD - 1, 1_000 + SIGN_IN_HOLD - 1, &TIMING), (vec![], Some(1_000 + SIGN_IN_HOLD)));
        let over = 1_000 + SIGN_IN_HOLD;
        assert_eq!(rests.look(listening.clone(), over, over, &TIMING), (vec![], Some(over + 100)), "the hold is over: its rest begins");
        assert_eq!(rests.look(listening, over + 100, over + 100, &TIMING), (vec![task("t-1")], Some(over + 200)));
    }

    #[test]
    fn each_rest_is_counted_on_its_own() {
        let mut rests = Rests::default();
        rests.due(vec![(task("t-1"), 1)], 1_000, 1_000, &TIMING);
        assert_eq!(rests.due(vec![(task("t-1"), 1), (task("t-2"), 1)], 1_100, 1_100, &TIMING), (vec![task("t-1")], Some(1_200)));
    }

    /// The instants a rest that begins at second 2 closes at, with the daemon also notifying a
    /// change of another task at each second of `other_changes`.
    fn closes(other_changes: &[u64]) -> Vec<Millis> {
        let runtime = clock::VirtualRuntime::new(0).unwrap();
        runtime.block_on(async {
            let (notify, changes) = watch::channel(());
            let resting = Arc::new(std::sync::Mutex::new(vec![]));
            let closed = Arc::new(std::sync::Mutex::new(vec![]));
            let (seen, released) = (resting.clone(), closed.clone());
            let mut rests = Rests::default();
            let looking = tokio::spawn(looks(changes, move |since, now| {
                let (due, next) = rests.due(seen.lock().unwrap().clone(), since, now, &Timing::SANDBOX);
                if !due.is_empty() {
                    released.lock().unwrap().push(now);
                    seen.lock().unwrap().clear();
                }
                next
            }));
            for second in 0..10 {
                if second == 2 {
                    *resting.lock().unwrap() = vec![(task("t-1"), 1)];
                    notify.send_replace(());
                }
                if other_changes.contains(&second) {
                    notify.send_replace(());
                }
                for _ in 0..16 {
                    tokio::task::yield_now().await;
                }
                clock::advance(Duration::from_secs(1)).await;
            }
            drop(notify);
            looking.await.unwrap();
            closed.lock().unwrap().clone()
        })
    }

    /// 23 November: on a loaded Mac a scenario's host closed a second earlier than on a calm one.
    /// The daemon's changes reached the look in fewer notices, and a notice the look took while a
    /// rest ran made it look at the second the rest was due, where a look woken by its timer waited
    /// one more spacing. A rest closes the host when it is due, however the changes came.
    #[test]
    fn a_rest_closes_when_it_is_due_however_the_changes_were_notified() {
        assert_eq!(closes(&[]), vec![5_000]);
        assert_eq!(closes(&[3]), vec![5_000]);
        assert_eq!(closes(&[4]), vec![5_000]);
    }
}
