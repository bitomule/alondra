// implements: mcp-sign-in/connect-while-opening
// implements: mcp-sign-in/server-names
// implements: mcp-sign-in/failing-calls
//! The tasks that wait for an MCP server, from the daemon's side. A card stands for every task
//! that waits for one server: Connect opens one sign-in, on the node of the oldest that can, and
//! hands the user its page; where the browser came back to reaches that node's Claude in memory
//! (`mcp_sign_in`); Reconnect has the waiting nodes read their sign-in again. A sign-in ends when
//! its return reaches Claude or, while it comes back to Claude's own listener, when the listener
//! closes. Claude connects the server only after it has answered the browser, so a sign-in that
//! ended counts as a node reporting the server connected: every node that reports it signed out,
//! the one that signed in too, connects it again.
use alondra_core::clock;
use alondra_engine_ports::Runtime;
use crate::locks::Poisonable as _;
use alondra_domain_model::{
    Actor, Command, CommandEnvelope, DomainError, DomainState, McpServerKey, McpServerState,
    McpStatus, Millis, OpenSignIn, PROTOCOL_VERSION, TaskId,
};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long Connect waits for Claude to open a sign-in or say how its servers are, before it
/// answers that Claude is still opening it. The apps give up on a reply after 20 s over a direct or
/// an iroh connection, so the answer comes well before.
const ANSWER: Duration = Duration::from_secs(12);
/// How long the Mac and iPhone apps wait for a reply over a direct or an iroh connection.
const APPS_GIVE_UP: Duration = Duration::from_secs(20);
/// Tests wait less for an answer that never comes.
const ANSWER_UNDER_TEST: Duration = Duration::from_secs(2);
/// How long a node that waits for a server the daemon has not heard of waits for its Claude to
/// list its servers again: the claude.ai connectors connect a few seconds after the session
/// starts. A node's call to Alondra's MCP server waits 30 s.
pub const LEARN: Duration = Duration::from_secs(8);
/// How often an open sign-in's listener is looked at.
const LISTENER: Duration = Duration::from_secs(2);
/// Claude keeps what it read of its stored sign-ins this long: a reconnect inside it may read the
/// old one, so another follows once it is over.
pub const SIGN_IN_CACHE: Millis = 30_000;
const RECONNECTS: u32 = 3;

fn envelope(state: &DomainState, command: Command) -> CommandEnvelope {
    CommandEnvelope {
        protocol_version: PROTOCOL_VERSION,
        data_epoch: state.data_epoch.clone(),
        command_id: format!("mcp-{}", alondra_foundation::random_hex(16)).into(),
        expected_revision: state.revision,
        command,
    }
}

/// Runs `command` as Alondra when its guard lets it now.
fn system(domain: &dyn Runtime, command: Command) -> Result<u64, DomainError> {
    let state = domain.state();
    let envelope = envelope(&state, command);
    state.guard(&Actor::System, &envelope)?;
    match domain.execute_as_system(envelope) {
        Ok(_) => Ok(domain.read().state().revision),
        Err(error) => Err(refusal(error)),
    }
}

fn refusal(error: crate::domain_store::StoreError) -> DomainError {
    match error {
        crate::domain_store::StoreError::Domain(error) => error,
        crate::domain_store::StoreError::Storage(error)
            if matches!(error.downcast_ref::<alondra_store::Error>(), Some(alondra_store::Error::UnsupportedCapability)) =>
        {
            DomainError::new("conflict", "This node's Claude cannot do it from Alondra: it runs an Agent SDK host from before it could")
        }
        crate::domain_store::StoreError::Storage(error) => DomainError::new("storage_unavailable", error.to_string()),
    }
}

fn allowed(state: &DomainState, command: Command) -> bool {
    state.guard(&Actor::System, &envelope(state, command)).is_ok()
}

pub use alondra_engine_ports::mcp::{Opened, Target};

/// The server a target names and the open tasks whose nodes act for it, oldest first: for a
/// card, the tasks that still wait for it; for a server, every open task whose node reports it.
fn acting(state: &DomainState, target: &Target) -> Result<(McpServerKey, Vec<TaskId>), DomainError> {
    match target {
        Target::Card(card) => {
            let key = state.interactions.get(card).and_then(McpServerKey::of_card)
                .ok_or_else(|| DomainError::new("not_found", "This card does not wait for an MCP server"))?;
            let waiting: Vec<TaskId> = state.mcp_waiting_for(&key).into_iter().map(|waiting| waiting.task).collect();
            if waiting.is_empty() {
                return Err(DomainError::new("conflict", format!("No task waits for {} any more", key.name)));
            }
            Ok((key, waiting))
        }
        Target::Server(target) => {
            let nodes = state.mcp_nodes();
            let key = nodes.iter().flat_map(|node| &node.servers).map(McpServerKey::of).find(|key| key.target() == *target)
                .ok_or_else(|| DomainError::new("not_found", "No running task uses this MCP server any more"))?;
            let tasks = nodes.into_iter().filter(|node| node.servers.iter().any(|server| key.names(server))).map(|node| node.task).collect();
            Ok((key, tasks))
        }
    }
}

fn open_sign_in<'a>(state: &'a DomainState, task: &TaskId, server: &str) -> Option<&'a OpenSignIn> {
    let agent = state.tasks.get(task)?.agent_id.as_ref()?;
    state.mcp.get(agent)?.sign_ins.get(server)
}

fn still_open(domain: &dyn Runtime, open: &OpenSignIn) -> bool {
    open.callback_port.is_none_or(|port| domain.ports().sign_in_returns().listening(port))
}

fn browser(server: &str, open: &OpenSignIn) -> Opened {
    Opened::Browser { server: server.into(), url: open.url.clone(), port: open.callback_port }
}

/// Waits until `outcome` says something of the domain, for at most `ANSWER`.
async fn answered<T>(domain: &dyn Runtime, outcome: impl FnMut(&DomainState) -> Option<T>) -> Option<T> {
    answered_within(domain, ANSWER, outcome).await
}

/// Waits until `outcome` says something of the domain, for at most `within`.
async fn answered_within<T>(domain: &dyn Runtime, within: Duration, mut outcome: impl FnMut(&DomainState) -> Option<T>) -> Option<T> {
    let mut changes = domain.subscribe();
    let deadline = clock::instant() + if alondra_foundation::under_test() { within.min(ANSWER_UNDER_TEST) } else { within };
    loop {
        if let Some(answer) = outcome(domain.read().state()) {
            return Some(answer);
        }
        match clock::timeout_at(deadline, changes.changed()).await {
            Ok(Ok(())) => {}
            _ => return outcome(domain.read().state()),
        }
    }
}

/// How the sign-in Connect asked `task`'s node for goes on, once it is known.
fn opened(state: &DomainState, target: &Target, task: &TaskId, server: &McpServerKey, since: u64) -> Option<Result<Opened, DomainError>> {
    let name = server.name.as_str();
    if matches!(target, Target::Card(_)) && !state.mcp_waiting_for(server).iter().any(|waiting| waiting.task == *task) {
        return Some(Ok(Opened::Connected { server: name.into() }));
    }
    if let Some(open) = open_sign_in(state, task, name) {
        return Some(Ok(browser(name, open)));
    }
    let agent = state.tasks.get(task)?.agent_id.as_ref()?;
    let node = state.mcp.get(agent)?;
    if let Some((error, _)) = node.refused.get(name).filter(|(_, at)| *at > since) {
        return Some(Err(DomainError::new("conflict", format!("Claude could not open the sign-in to {name}: {error}"))));
    }
    state.mcp_server_of(task, server).filter(|reported| reported.status == McpStatus::Connected)
        .map(|_| Ok(Opened::Connected { server: name.into() }))
}

/// The provider's page where the user connects `server` when it is a connector of their account:
/// as a node that acts for it reports it or, for a card, as the card kept it. Signing in there
/// needs no node.
fn connectors_page(domain: &dyn Runtime, state: &DomainState, target: &Target, server: &McpServerKey, acting: &[TaskId]) -> Option<&'static str> {
    use alondra_foundation::McpConnect;
    let connect = match target {
        Target::Card(card) => state.interactions.get(card).map_or(McpConnect::None, |card| state.mcp_card_connect(card, server)),
        Target::Server(_) => acting.iter().find_map(|task| state.mcp_server_of(task, server)).map_or(McpConnect::None, |reported| reported.traits.connect),
    };
    if connect != McpConnect::Connector {
        return None;
    }
    alondra_engine_ports::mcp::servers_of(domain.ports())?.connectors_page()
}

/// Whether a host runs the execution of `task` now: one that rests released would have to start
/// Claude anew to answer.
fn live(state: &DomainState, task: &TaskId) -> bool {
    state.lifecycle_of(task).is_ok_and(|lifecycle| !lifecycle.host_released())
}

trait OpeningsOf {
    fn mcp_openings(&self) -> &alondra_engine_ports::mcp::Openings;
}

impl<R: alondra_engine_ports::Runtime + ?Sized> OpeningsOf for R {
    fn mcp_openings(&self) -> &alondra_engine_ports::mcp::Openings {
        alondra_engine_ports::mcp::openings(self.as_runtime())
    }
}

/// Waits for how the sign-in `task`'s node was asked to open at revision `since` goes on. While
/// Claude has not answered, Connect says so and the sign-in stays being opened; `page`, the
/// provider's page of connectors, stands for one Claude could not open.
async fn settle(domain: &dyn Runtime, target: &Target, task: &TaskId, key: &McpServerKey, since: u64, page: Option<&'static str>) -> Result<Opened, DomainError> {
    let name = key.name.clone();
    let opened = answered(domain, |state| opened(state, target, task, key, since)).await;
    if opened.is_some() || page.is_some() {
        domain.mcp_openings().end(task, &name);
    }
    match (opened, page) {
        (Some(Ok(opened)), _) => Ok(opened),
        (_, Some(url)) => Ok(Opened::Browser { server: name, url: url.into(), port: None }),
        (Some(Err(error)), None) => Err(error),
        (None, None) => Ok(Opened::Opening { server: name }),
    }
}

/// Connect: the open sign-in of a waiting node whose Claude still waits for it, the one a node is
/// still opening, or a new one on the node of the oldest waiting task that can open it. A node
/// that rests takes its host back to open it, which may outlast a reply: Connect then says Claude
/// is still opening it, and the next Connect waits for that same sign-in. A node that has not said
/// how its servers are since the daemon started is asked first. A connector of the user's account
/// is signed in to on the provider's website: a node whose host runs gives the page that signs in
/// to it, and when none can at once the provider's page of connectors stands for it, so Connect
/// never waits for a resting node to start or for the daemon to learn its servers again.
pub async fn connect(domain: &dyn alondra_engine_ports::Runtime, target: &Target) -> Result<Opened, DomainError> {
    if let Some(opening) = sign_out_failing(domain, target).await? {
        return Ok(opening);
    }
    let mut name = String::new();
    for asked in [false, true] {
        let snapshot = domain.read();
        let state = snapshot.state();
        let (key, waiting) = acting(state, target)?;
        name.clone_from(&key.name);
        if matches!(target, Target::Server(_)) && waiting.iter().all(|task| state.mcp_server_of(task, &key).is_some_and(|server| server.status == McpStatus::Connected)) {
            return Ok(Opened::Connected { server: name });
        }
        for task in &waiting {
            if let Some(open) = open_sign_in(state, task, &name).filter(|open| still_open(domain, open)) {
                domain.mcp_openings().end(task, &name);
                return Ok(browser(&name, open));
            }
        }
        let page = connectors_page(domain, state, target, &key, &waiting);
        if let Some((task, since)) = domain.mcp_openings().pending(&waiting, &name) {
            drop(snapshot);
            return settle(domain, target, &task, &key, since, page).await;
        }
        let start = |task: &TaskId| Command::StartMcpSignIn { task_id: task.clone(), server: name.clone() };
        if let Some(task) = waiting.iter().find(|task| allowed(state, start(task)) && (page.is_none() || live(state, task))).cloned() {
            drop(snapshot);
            let since = system(domain, start(&task))?;
            domain.mcp_openings().begin(&task, &name, since);
            return settle(domain, target, &task, &key, since, page).await;
        }
        if let Some(url) = page {
            return Ok(Opened::Browser { server: name, url: url.into(), port: None });
        }
        let read = |task: &TaskId| Command::ReadMcpStatus { task_id: task.clone() };
        let unread: Vec<TaskId> = waiting.iter().cloned()
            .filter(|task| state.mcp_server_of(task, &key).is_none() && allowed(state, read(task))).collect();
        drop(snapshot);
        if asked || unread.is_empty() {
            break;
        }
        for task in &unread {
            let _ = system(domain, read(task));
        }
        answered(domain, |state| unread.iter().any(|task| state.mcp_server_of(task, &key).is_some()).then_some(())).await;
    }
    Err(DomainError::new("conflict", match target {
        Target::Card(_) => format!("No node that waits for {name} can open its sign-in now: go on without it, or try again once one runs"),
        Target::Server(_) => format!("No running task can open the sign-in to {name} now: try again once one runs"),
    }))
}

/// Connect on the card of a task that waits for a connected server whose calls fail: its node's
/// Claude forgets the sign-in first, so the user can sign in with another account, and every other
/// node that uses the server connects it again, so none keeps the revoked one. A connector keeps no
/// sign-in Alondra can clear: it is changed on claude.ai. `Opening` while Claude has not reported
/// the server signed out yet.
async fn sign_out_failing(domain: &dyn Runtime, target: &Target) -> Result<Option<Opened>, DomainError> {
    if !matches!(target, Target::Card(_)) {
        return Ok(None);
    }
    let clear = |task: &TaskId, key: &McpServerKey| Command::ClearMcpSignIn { task_id: task.clone(), server: key.name.clone() };
    let (task, key, others) = {
        let snapshot = domain.read();
        let state = snapshot.state();
        let (key, waiting) = acting(state, target)?;
        let failing = |task: &TaskId| state.mcp_waiting_for(&key).iter().find(|waiting| waiting.task == *task)
            .and_then(|waiting| state.interactions.get(&waiting.card)).and_then(McpServerKey::failing_of_card).is_some();
        let connected = |task: &TaskId| state.mcp_server_of(task, &key).is_some_and(|server| server.status == McpStatus::Connected);
        let Some(task) = waiting.iter().find(|task| failing(task) && connected(task) && allowed(state, clear(task, &key))).cloned() else { return Ok(None) };
        let others = others_using(state.mcp_nodes(), &key, &task);
        (task, key, others)
    };
    system(domain, clear(&task, &key))?;
    for other in &others {
        if let Err(error) = system(domain, Command::ReconnectMcp { task_id: other.clone(), server: key.name.clone() }) {
            log!("could not connect {} again for task {other} after signing out: {}", key.name, error.message);
        }
    }
    let dropped = answered(domain, |state| state.mcp_server_of(&task, &key).filter(|server| server.status != McpStatus::Connected).map(|_| ())).await;
    Ok(dropped.is_none().then(|| Opened::Opening { server: key.name.clone() }))
}

/// The open tasks other than `task` whose nodes use `key`: they connect it again once `task`'s
/// node forgot the sign-in they share.
fn others_using(nodes: Vec<alondra_domain_model::McpNodeReading>, key: &McpServerKey, task: &TaskId) -> Vec<TaskId> {
    nodes.into_iter().filter(|node| node.task != *task && node.servers.iter().any(|server| key.names(server))).map(|node| node.task).collect()
}

/// A node waits for `server` and the daemon has not heard of it from its Claude: the claude.ai
/// connectors connect a few seconds after the session starts, so its Claude is asked once how its
/// servers are, and the wait is judged on that answer or after `LEARN`.
pub async fn learn(domain: &dyn Runtime, task: &TaskId, server: &str) {
    let read = Command::ReadMcpStatus { task_id: task.clone() };
    {
        let snapshot = domain.read();
        let state = snapshot.state();
        if state.mcp_server(task, server).is_ok() || !allowed(state, read.clone()) {
            return;
        }
    }
    if system(domain, read).is_err() {
        return;
    }
    answered_within(domain, LEARN, |state| state.mcp_server(task, server).ok().map(|_| ())).await;
}

/// Where the browser came back to after the user signed in on another device: it reaches the
/// node's Claude in memory, never written down, and the node then says how its servers are.
pub async fn give_back(domain: Arc<dyn alondra_engine_ports::Runtime>, target: &Target, address: String) -> Result<(), DomainError> {
    let state = domain.read();
    let (key, waiting) = acting(state.state(), target)?;
    let name = key.name.clone();
    let task = waiting.iter()
        .find(|task| open_sign_in(state.state(), task, &name).is_some_and(|open| open.callback_port.is_some()))
        .cloned()
        .ok_or_else(|| DomainError::new("not_found", format!("No sign-in to {name} is open: press Connect again")))?;
    let flow = open_sign_in(state.state(), &task, &name).and_then(|open| open.state.clone());
    drop(state);
    let runtime = domain.clone();
    let (server, at) = (name.clone(), task.clone());
    let delivered = alondra_core::clock::spawn_blocking(move || crate::mcp_sign_in::complete(&*runtime, &at, &server, &address)).await
        .map_err(|_| DomainError::new("unavailable", "The sign-in could not be handed to Claude"))?;
    match delivered {
        Ok(()) => {}
        Err(crate::mcp_sign_in::SignInError::NotAReturn) => {
            return Err(DomainError::new("invalid_input", "Paste the whole address the browser came back to: it starts with http://localhost: and has /callback"));
        }
        Err(crate::mcp_sign_in::SignInError::Refused(reason)) => return Err(DomainError::new("conflict", reason)),
        Err(crate::mcp_sign_in::SignInError::Undelivered(_)) => {
            return Err(DomainError::new("conflict", format!("The sign-in to {name} was cut: press Connect again")));
        }
    }
    if let Some(flow) = flow {
        domain.mcp_returns().0.lock_or_recover("the returned MCP sign-ins").push((task, name, flow));
        domain.wake_subscribers();
    }
    Ok(())
}

/// Reconnect: every acting node that can reads its sign-in to the server again. A node the daemon
/// has heard nothing of the server from since it started says how its servers are instead: a
/// Claude that starts anew for it connects every server with the sign-ins it holds.
pub fn reconnect(domain: &dyn alondra_engine_ports::Runtime, target: &Target) -> Result<usize, DomainError> {
    let (key, tasks) = acting(domain.read().state(), target)?;
    let reconnected = tasks.iter()
        .filter(|task| {
            let command = match domain.read().state().mcp_server_of(task, &key) {
                Some(reported) => Command::ReconnectMcp { task_id: (*task).clone(), server: reported.name.clone() },
                None => Command::ReadMcpStatus { task_id: (*task).clone() },
            };
            system(domain, command).is_ok()
        })
        .count();
    if reconnected == 0 {
        return Err(DomainError::new("conflict", format!("No node that uses {} runs now: try again once one does", key.name)));
    }
    Ok(reconnected)
}

/// Sign out: the first node that can has its Claude forget and revoke its sign-in to the server,
/// and every other node that uses it connects it again, so none keeps using a revoked sign-in.
pub fn sign_out(domain: &dyn alondra_engine_ports::Runtime, target: &Target) -> Result<String, DomainError> {
    let (key, tasks) = acting(domain.read().state(), target)?;
    let clear = |task: &TaskId| Command::ClearMcpSignIn { task_id: task.clone(), server: key.name.clone() };
    let Some(cleared) = tasks.iter().find(|task| allowed(domain.read().state(), clear(task))).cloned() else {
        return Err(DomainError::new("conflict", format!("No running task can sign out of {} now: try again once one runs", key.name)));
    };
    system(domain, clear(&cleared))?;
    for task in tasks.iter().filter(|task| **task != cleared) {
        if let Err(error) = system(domain, Command::ReconnectMcp { task_id: task.clone(), server: key.name.clone() }) {
            log!("could not connect {} again for task {task} after signing out: {}", key.name, error.message);
        }
    }
    Ok(key.name)
}

/// The reconnects owed to nodes that report signed out a server another node reports connected,
/// or whose sign-in ended: one at once, and again after Claude's cache of stored sign-ins is over,
/// at most `RECONNECTS`.
#[derive(Default)]
pub struct Reconnects {
    tried: HashMap<(TaskId, String), (u32, Millis)>,
    signed_in: BTreeSet<McpServerKey>,
}

impl Reconnects {
    /// A sign-in to `server` ended: it is owed as if a node reported it connected, until no node
    /// that reports it signed out has a reconnect left.
    pub fn signed_in(&mut self, server: McpServerKey) {
        self.signed_in.insert(server);
    }

    /// What is due now, from the servers each open task's node reported.
    pub fn due(&mut self, nodes: &[(TaskId, &[McpServerState])], now: Millis) -> (Vec<(TaskId, String)>, Option<Millis>) {
        let connected: BTreeSet<McpServerKey> = nodes.iter()
            .flat_map(|(_, servers)| servers.iter().filter(|server| server.status == McpStatus::Connected).map(McpServerKey::of))
            .chain(self.signed_in.iter().cloned())
            .collect();
        let mut owed = BTreeSet::new();
        for (task, servers) in nodes {
            for server in servers.iter().filter(|server| matches!(server.status, McpStatus::NeedsAuth | McpStatus::Failed)) {
                if connected.iter().any(|key| key.names(server)) {
                    owed.insert((task.clone(), server.name.clone()));
                }
            }
        }
        self.tried.retain(|owed_to, _| owed.contains(owed_to));
        let (mut due, mut next) = (vec![], None::<Millis>);
        for owed_to in owed {
            let at = match self.tried.get(&owed_to) {
                None => now,
                Some((tries, _)) if *tries >= RECONNECTS => continue,
                Some((_, last)) => last + SIGN_IN_CACHE,
            };
            if at <= now {
                let tries = self.tried.get(&owed_to).map_or(0, |(tries, _)| *tries);
                self.tried.insert(owed_to.clone(), (tries + 1, now));
                if tries + 1 < RECONNECTS {
                    next = Some(next.map_or(now + SIGN_IN_CACHE, |next| next.min(now + SIGN_IN_CACHE)));
                }
                due.push(owed_to);
            } else {
                next = Some(next.map_or(at, |next| next.min(at)));
            }
        }
        let tried = &self.tried;
        self.signed_in.retain(|key| nodes.iter().any(|(task, servers)| {
            servers.iter().any(|server| {
                matches!(server.status, McpStatus::NeedsAuth | McpStatus::Failed)
                    && key.names(server)
                    && tried.get(&(task.clone(), server.name.clone())).is_none_or(|(tries, _)| *tries < RECONNECTS)
            })
        }));
        (due, next)
    }
}

/// The servers each open task's node reported.
fn nodes(state: &DomainState) -> Vec<(TaskId, &[McpServerState])> {
    state.tasks.values().filter(|task| !task.over()).filter_map(|task| {
        let node = state.mcp.get(task.agent_id.as_ref()?)?;
        Some((task.id.clone(), node.servers.as_slice()))
    }).collect()
}

/// An open sign-in that comes back to Claude's listener: the task whose node opened it, the
/// server, and the flow Claude names it by.
type Returning = (TaskId, String, String);

/// The sign-ins handed back to Claude. Handing one back ends it in the state at once, so the
/// watcher takes them from here too, whether or not it ever saw them open.
#[derive(Default)]
pub struct Returns(Mutex<Vec<Returning>>);

/// The open sign-ins that come back to Claude's listener, with its port: those of a card's waiting
/// tasks and those the MCP servers screen opened alike.
fn returning(state: &DomainState) -> Vec<(Returning, u16)> {
    state.mcp_nodes().into_iter().flat_map(|node| {
        node.signing_in.into_iter().filter_map(|server| {
            let open = open_sign_in(state, &node.task, &server)?;
            Some(((node.task.clone(), server, open.state.clone()?), open.callback_port?))
        }).collect::<Vec<_>>()
    }).collect()
}

/// The server a node reported by `name`.
fn reported(state: &DomainState, task: &TaskId, name: &str) -> Option<McpServerKey> {
    let agent = state.tasks.get(task)?.agent_id.as_ref()?;
    state.mcp.get(agent)?.servers.iter().find(|server| server.name == name).map(McpServerKey::of)
}

pub async fn run(domain: Arc<dyn Runtime>) {
    let mut changes = domain.subscribe();
    let mut reconnects = Reconnects::default();
    let mut seen: BTreeSet<Returning> = BTreeSet::new();
    let mut ended: BTreeSet<Returning> = BTreeSet::new();
    loop {
        let now = alondra_core::now_millis();
        let snapshot = domain.read();
        let state = snapshot.state();
        let open = returning(state);
        seen.extend(domain.mcp_returns().0.lock_or_recover("the returned MCP sign-ins").drain(..));
        let still: BTreeSet<Returning> = open.iter().map(|(sign_in, _)| sign_in.clone()).collect();
        let mut over: Vec<Returning> = seen.difference(&still).filter(|sign_in| !ended.contains(*sign_in)).cloned().collect();
        for (sign_in, port) in &open {
            if !ended.contains(sign_in) && !domain.ports().sign_in_returns().listening(*port) {
                ended.insert(sign_in.clone());
                over.push(sign_in.clone());
            }
        }
        ended.retain(|sign_in| still.contains(sign_in));
        seen = still;
        for (task, server, _) in over {
            if let Some(key) = reported(state, &task, &server) {
                reconnects.signed_in(key);
            }
        }
        let (due, next) = reconnects.due(&nodes(state), now);
        drop(snapshot);
        for (task, server) in due {
            match system(&*domain, Command::ReconnectMcp { task_id: task.clone(), server: server.clone() }) {
                Ok(_) => log!("connecting {server} again for task {task}: someone signed in to it"),
                Err(error) if error.code == "no_task" || error.code == "task_not_active" => {}
                Err(error) => log!("could not connect {server} again for task {task}: {}", error.message),
            }
        }
        let watching = open.len() > ended.len();
        let wake = [next.map(|at| Duration::from_millis(u64::try_from(at - now).unwrap_or(0))), watching.then_some(LISTENER)]
            .into_iter().flatten().min();
        match wake {
            Some(after) => tokio::select! {
                _ = changes.changed() => {}
                _ = clock::sleep(after) => {}
            },
            None => {
                if changes.changed().await.is_err() {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "mcp_waits_tests.rs"]
mod tests;

crate::extension!(Returns);

pub trait McpReturnsOf {
    fn mcp_returns(&self) -> &Returns;
}

impl<R: alondra_engine_ports::Runtime + ?Sized> McpReturnsOf for R {
    fn mcp_returns(&self) -> &Returns {
        alondra_engine_ports::extension(self.as_runtime())
    }
}
