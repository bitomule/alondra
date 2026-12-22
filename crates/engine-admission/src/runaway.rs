// implements: memory-guard
//! A process of a node that holds more than a third of the Mac's memory is ended: first asked to
//! (SIGTERM), killed (SIGKILL) if it is still there on a later sample, and its node is told, which
//! goes on working. Only the processes under a node's host that are not in the host's own group
//! count: the calls its shell tools made, never the host, its session or its MCP servers. The first
//! week from the daemon's first look it only notes what it would have ended, to end nothing healthy.
use crate::engine::EngineOf as _;
use alondra_core::Millis;
use alondra_domain_model::{AgentId, DomainState, TaskId};
use alondra_engine_ports::Runtime;
use alondra_engine_ports::processes::Process;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Mutex;

/// A process past this share of the Mac's memory is runaway: one third.
const SHARE_DENOMINATOR: u64 = 3;
/// How long after the daemon first looked it only notes what it would have ended.
pub const NOTING_ONLY: Millis = 7 * 24 * 60 * 60_000;
/// How long a process that was asked to end has before it is killed.
const KILL_AFTER: Millis = 10_000;
const SINCE_FILE: &str = "memory-guard-since";
const NOTED_FILE: &str = "memory-guard-noted.log";

alondra_engine_ports::extension!(Guard);

#[derive(Default)]
pub struct Guard {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    since: Option<Millis>,
    asked: BTreeMap<i32, Millis>,
    noted: BTreeSet<i32>,
}

/// A process over the limit, with the node whose call it belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Over {
    pub agent: AgentId,
    pub pid: i32,
    pub name: String,
    pub bytes: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// Ask to end, and tell the node.
    Ask(Over),
    Kill(i32),
    /// What it would have asked in the week it only notes.
    Note(Over),
}

/// The processes under each node's host that are not in the host's own group, by node.
pub fn calls(table: &[Process], groups: &BTreeMap<AgentId, i32>) -> Vec<(AgentId, i32)> {
    let mut found = Vec::new();
    for (agent, group) in groups {
        let mut under: BTreeSet<i32> = table.iter().filter(|process| process.group == *group).map(|process| process.pid).collect();
        let mut index = 0;
        let mut order: Vec<i32> = under.iter().copied().collect();
        while index < order.len() {
            let parent = order[index];
            let children: Vec<i32> = table.iter().filter(|process| process.parent == parent && !under.contains(&process.pid)).map(|process| process.pid).collect();
            for child in children {
                under.insert(child);
                order.push(child);
            }
            index += 1;
        }
        let outside = table.iter().filter(|process| process.group != *group && under.contains(&process.pid));
        found.extend(outside.map(|process| (agent.clone(), process.pid)));
    }
    found
}

fn name_of(table: &[Process], pid: i32) -> String {
    table.iter().find(|process| process.pid == pid)
        .and_then(|process| process.argv.first())
        .and_then(|program| Path::new(program).file_name())
        .map_or_else(|| "a process".to_owned(), |name| name.to_string_lossy().into_owned())
}

impl Guard {
    /// What this sample asks for, given the processes over the limit now. `noting` says the guard
    /// still only notes. A process that went back under the limit or is gone is forgotten.
    fn step(&self, now: Millis, over: Vec<Over>, noting: bool) -> Vec<Action> {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let now_over: BTreeSet<i32> = over.iter().map(|over| over.pid).collect();
        state.asked.retain(|pid, _| now_over.contains(pid));
        state.noted.retain(|pid| now_over.contains(pid));
        let mut actions = Vec::new();
        for over in over {
            if noting {
                if state.noted.insert(over.pid) {
                    actions.push(Action::Note(over));
                }
            } else if let Some(asked) = state.asked.get(&over.pid) {
                if now - *asked >= KILL_AFTER {
                    actions.push(Action::Kill(over.pid));
                }
            } else {
                state.asked.insert(over.pid, now);
                actions.push(Action::Ask(over));
            }
        }
        actions
    }

    /// The moment the guard first looked, kept in `home` so a restart does not begin the week again.
    fn since(&self, home: &Path, now: Millis) -> Millis {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *state.since.get_or_insert_with(|| {
            let file = home.join(SINCE_FILE);
            if let Some(kept) = std::fs::read_to_string(&file).ok().and_then(|text| text.trim().parse().ok()) {
                return kept;
            }
            if let Err(error) = std::fs::write(&file, now.to_string()) {
                log!("could not keep when the memory guard began in {}: {error}", file.display());
            }
            now
        })
    }
}

fn gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / (1u64 << 30) as f64)
}

fn task_of(state: &DomainState, agent: &AgentId) -> Option<TaskId> {
    state.tasks.values().find(|task| task.agent_id.as_ref() == Some(agent) && !task.over()).map(|task| task.id.clone())
}

/// One look at the calls of the nodes the daemon runs.
pub fn watch(domain: &dyn Runtime, memory_total: u64, now: Millis) {
    if memory_total == 0 {
        return;
    }
    let groups = domain.hosts().node_groups();
    let Some(processes) = domain.ports().port::<dyn alondra_engine_ports::processes::Processes>() else { return };
    let guard = alondra_engine_ports::extension::<Guard>(domain);
    let noting = now.saturating_sub(guard.since(domain.home(), now)) < NOTING_ONLY;
    if groups.is_empty() {
        guard.step(now, vec![], noting);
        return;
    }
    let table = processes.table();
    let calls = calls(&table, &groups);
    let pids: Vec<u32> = calls.iter().filter_map(|(_, pid)| u32::try_from(*pid).ok()).collect();
    let footprints = processes.footprints(&pids);
    let limit = memory_total / SHARE_DENOMINATOR;
    let over: Vec<Over> = calls.into_iter()
        .filter_map(|(agent, pid)| {
            let bytes = *footprints.get(&u32::try_from(pid).ok()?)?;
            (bytes > limit).then(|| Over { agent, pid, name: name_of(&table, pid), bytes })
        }).collect();
    let by_pid: BTreeMap<i32, Over> = over.iter().map(|over| (over.pid, over.clone())).collect();
    for action in guard.step(now, over, noting) {
        match action {
            Action::Note(over) => note(domain, &over, memory_total, now),
            Action::Ask(over) => {
                log!("{} ({}) holds {} of {}: asking it to end", over.name, over.pid, gib(over.bytes), gib(memory_total));
                processes.signal(&[over.pid as u32], libc::SIGTERM);
                tell(domain, &over, memory_total, now);
            }
            Action::Kill(pid) => {
                let name = by_pid.get(&pid).map_or("a process", |over| over.name.as_str());
                log!("{name} ({pid}) did not end when asked: killing it");
                processes.signal(&[pid as u32], libc::SIGKILL);
            }
        }
    }
}

fn note(domain: &dyn Runtime, over: &Over, memory_total: u64, now: Millis) {
    log!("memory guard (noting only): would have ended {} ({}) of {}, holding {} of {}", over.name, over.pid, over.agent.0, gib(over.bytes), gib(memory_total));
    let line = format!("{now},{},{},{},{},{memory_total}\n", over.agent.0, over.pid, over.name, over.bytes);
    let file = domain.home().join(NOTED_FILE);
    let written = std::fs::OpenOptions::new().create(true).append(true).open(&file).and_then(|mut out| std::io::Write::write_all(&mut out, line.as_bytes()));
    if let Err(error) = written {
        log!("could not note what the memory guard would have ended in {}: {error}", file.display());
    }
}

fn tell(domain: &dyn Runtime, over: &Over, memory_total: u64, now: Millis) {
    let Some(task) = task_of(&domain.state(), &over.agent) else { return };
    let text = format!(
        "Alondra ended `{}` (process {}) that one of your calls started: it held {}, more than a third of this Mac's {}. \
         Go on with your task; before you run it again, find out why it grew so much.",
        over.name, over.pid, gib(over.bytes), gib(memory_total));
    if !domain.engine().tell_node(&task, &text, &format!("memory-guard-{}-{now}", over.pid)) {
        log!("the memory guard ended {} ({}) but its node was not told", over.name, over.pid);
    }
}

#[cfg(test)]
#[path = "runaway_tests.rs"]
mod tests;
