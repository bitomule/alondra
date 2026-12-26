// implements: daemon-memory
//! A HOME of the size and shape of a real one: its domain database, written straight into the
//! tables the domain loads from, so building 2,300 tasks does not cost 2,300 commands.
use crate::test_support::Directory;
use alondra_domain_model::{AgentId, ExecutionIdentity, LaunchPlan, LifecycleRecord, TaskId};
use alondra_domain::InputId;
use alondra_store::{AuthorityScope, InputPayload, LifecycleTransaction};
use alondra_store_sqlite::DomainStore;
use alondra_domain_model::{Actor, Command};
use alondra_store_sqlite::testing::{execute, save_journal};
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The number the ids of what a HOME's tasks did start from: far above any revision a test commits at,
/// as the ids the domain makes are numbered by revision.
const LATER: usize = 1_000_000;

pub const DAY: i64 = 24 * 60 * 60 * 1000;
/// The moment the HOME is taken at: its ended tasks ended between 8 and 30 days before.
pub const NOW: i64 = 1_800_000_000_000;

/// How big a HOME is.
#[derive(Clone, Copy)]
pub struct Shape {
    pub tasks: usize,
    pub running: usize,
    pub ended_events: usize,
    pub busiest_events: usize,
    pub running_events: usize,
    pub cards: usize,
    pub validations: usize,
    pub validation_bytes: usize,
    pub outputs: usize,
    pub output_bytes: usize,
    /// The nodes the HOME has known, most of them of tasks long ended.
    pub agents: usize,
    /// How many ended tasks still name their node.
    pub ended_with_node: usize,
    /// When the n-th ended task ended.
    pub ended_at: fn(usize) -> i64,
    /// How many ended tasks are not archived: their cards that wait stay in the inbox.
    pub unarchived: usize,
    /// How many ended tasks have a final result, among the `cards`.
    pub results: usize,
    /// Notices nobody read of ended tasks not archived, among the `cards`.
    pub waiting_notices: usize,
    /// How many ended tasks hold specs, and how big each task's are.
    pub specs: usize,
    pub spec_bytes: usize,
    /// How many ended tasks hold stages.
    pub stages: usize,
    /// Each running task has a node of its own that runs through the Agent SDK; otherwise all of
    /// them share `agent-1`.
    pub sdk_nodes: bool,
}

impl Shape {
    fn node_of_running(&self, n: usize) -> AgentId {
        if self.sdk_nodes { format!("sdk-node-{n}").as_str().into() } else { "agent-1".into() }
    }
}

/// Between 8 and 30 days before `NOW`.
pub fn some_weeks_ago(n: usize) -> i64 {
    NOW - (8 + (n % 22) as i64) * DAY
}

/// A HOME after months of use: 2,300 tasks, 60 of them running, 396,000 journal events.
pub const REALISTIC: Shape = Shape {
    tasks: 2_300,
    running: 60,
    ended_events: 374_000,
    busiest_events: 110_000,
    running_events: 22_000,
    cards: 8_000,
    validations: 1_500,
    validation_bytes: 40_000,
    outputs: 240_000,
    output_bytes: 1_500,
    agents: 19_356,
    ended_with_node: 1_700,
    ended_at: some_weeks_ago,
    unarchived: 170,
    results: 2_240,
    waiting_notices: 300,
    specs: 90,
    spec_bytes: 70_000,
    stages: 200,
    sdk_nodes: false,
};

/// A HOME with the same kinds of tasks, 100 of them.
pub const SMALL: Shape = Shape {
    tasks: 100,
    running: 60,
    ended_events: 4_000,
    busiest_events: 300,
    running_events: 400,
    cards: 40,
    validations: 10,
    validation_bytes: 40_000,
    outputs: 100,
    output_bytes: 1_500,
    agents: 840,
    ended_with_node: 30,
    ended_at: some_weeks_ago,
    unarchived: 0,
    results: 0,
    waiting_notices: 0,
    specs: 0,
    spec_bytes: 0,
    stages: 0,
    sdk_nodes: false,
};

/// A domain database in a folder removed with it.
pub struct Home {
    directory: Directory,
}

impl Home {
    pub fn empty() -> Self {
        let directory = Directory::new();
        std::fs::DirBuilder::new().mode(0o700).create(&*directory).expect("the HOME's folder");
        std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(directory.join("service-home.lock")).expect("the HOME's lock");
        Self { directory }
    }

    pub fn path(&self) -> &Path {
        &self.directory
    }

    pub fn database(&self) -> PathBuf {
        alondra_engine_ports::journal::active_path(self.path())
    }

    /// The HOME with the realistic `shape`.
    pub fn built(shape: &Shape) -> Self {
        let home = Self::empty();
        alondra_foundation::durability::relax();
        let mut store = DomainStore::open(&home.database(), &alondra_domain_rules::Rules).unwrap();
        foundation(&mut store);
        fill(&mut store, shape);
        drop(store);
        home
    }

    /// A HOME of the shape of `REALISTIC`, as a copy of one built the first time any check asks for it:
    /// building it writes about 400,000 journal events and 240,000 saved outputs, and the checks that
    /// need one only read it or change their own copy. The built one is removed when the process ends.
    pub fn realistic() -> Self {
        static BUILT: OnceLock<Home> = OnceLock::new();
        extern "C" fn remove_built() {
            if let Some(parent) = BUILT.get().and_then(|home| home.path().parent()) {
                let _ = std::fs::remove_dir_all(parent);
            }
        }
        BUILT.get_or_init(|| {
            let home = Home::built(&REALISTIC);
            unsafe { libc::atexit(remove_built) };
            home
        }).copy()
    }

    /// Another HOME holding the same database.
    pub fn copy(&self) -> Self {
        let copy = Self::empty();
        for entry in std::fs::read_dir(self.path()).unwrap() {
            let entry = entry.unwrap();
            if entry.file_name() != "service-home.lock" {
                std::fs::copy(entry.path(), copy.path().join(entry.file_name())).unwrap();
            }
        }
        copy
    }
}

/// The task takes `state` at `at`, as a command committed then would have left it in its history.
pub fn record_state(connection: &rusqlite::Connection, task: &str, state: &str, at: i64) {
    let (epoch, revision): (String, i64) = connection
        .query_row("SELECT data_epoch,revision+1 FROM command_audit ORDER BY revision DESC LIMIT 1", [], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap();
    let command = format!("state-{revision}");
    connection
        .execute("INSERT INTO semantic_receipts(actor,command_id,data_epoch,digest,result) VALUES('system',?1,?2,zeroblob(32),'{}')", params![command, epoch])
        .unwrap();
    connection
        .execute("INSERT INTO command_audit(revision,actor,command_id,data_epoch,command,at) VALUES(?1,'system',?2,?3,'{}',?4)", params![revision, command, epoch, at])
        .unwrap();
    connection.execute("INSERT INTO task_history(revision,task_id,state,summary) VALUES(?1,?2,?3,'')", params![revision, task, state]).unwrap();
    connection.execute("UPDATE domain_meta SET revision=max(revision,?1) WHERE singleton=1", [revision]).unwrap();
}

/// The request and the agent every task of the HOME belongs to.
fn foundation(store: &mut DomainStore) {
    let orchestrator = Actor::Orchestrator { generation: 0 };
    execute(store, &orchestrator, "request", Command::CreateRequest {
        request_id: "request-1".into(),
        body: "Do useful work".into(),
        auto_merge: false,
        maintenance: false,
        message: false,
    });
    execute(store, &orchestrator, "request-title", Command::TitleRequest { request_id: "request-1".into(), title: "Useful work".into() });
    execute(store, &Actor::System, "agent", Command::RegisterAgent { agent_id: "agent-1".into(), name: "Fixture".into(), at: 0 });
}

fn fill(store: &mut DomainStore, shape: &Shape) {
    let epoch = store.load().unwrap().data_epoch.clone();
    let ended = shape.tasks - shape.running;
    let ended_id = |n: usize| TaskId::from(format!("ended-{n}").as_str());
    let running_id = |n: usize| TaskId::from(format!("running-{n}").as_str());

    let tx = Transaction::new_unchecked(&store.conn, TransactionBehavior::Deferred).unwrap();
    let epoch_text: String = tx.query_row("SELECT data_epoch FROM command_audit ORDER BY revision DESC LIMIT 1", [], |row| row.get(0)).unwrap();
    let plan = serde_json::to_string(&LaunchPlan::new("node", "/tmp")).unwrap();
    let others = ended.saturating_sub(1).max(1);
    let (base, extra) = (shape.ended_events.saturating_sub(shape.busiest_events) / others, shape.ended_events.saturating_sub(shape.busiest_events) % others);
    for n in 0..shape.agents {
        tx.execute("INSERT INTO agents(id,name,phase,since) VALUES(?1,?2,'{\"kind\":\"closed\"}',0)", params![format!("node-{n}"), format!("Node {n}")]).unwrap();
    }
    for n in 0..ended {
        let id = ended_id(n);
        tx.execute(
            "INSERT INTO tasks(id,request_id,agent_id,title,state,revision,started,review_prs,archived) VALUES(?1,'request-1',?2,?3,'cancelled',0,1,1,?4)",
            params![id.0, (n < shape.ended_with_node).then(|| format!("node-{n}")), format!("Ended task {n}"), n >= shape.unarchived],
        )
        .unwrap();
        tx.execute("INSERT INTO task_launch_plans(task_id,plan,at) VALUES(?1,?2,0)", params![id.0, plan]).unwrap();
        let rows = if n == 0 { shape.busiest_events } else { base + usize::from(n <= extra) };
        insert_ended_journal(&tx, &epoch_text, &id, rows);
    }
    for n in 0..shape.running {
        let (id, node) = (running_id(n), shape.node_of_running(n));
        if shape.sdk_nodes {
            tx.execute("INSERT INTO agents(id,name,phase,since) VALUES(?1,?2,'{\"kind\":\"through_sdk\"}',0)", params![node.0, format!("SDK node {n}")]).unwrap();
        }
        tx.execute(
            "INSERT INTO tasks(id,request_id,agent_id,title,state,running_reason,revision,started,review_prs,archived) VALUES(?1,'request-1',?2,?3,'running','working',0,1,1,0)",
            params![id.0, node.0, format!("Running task {n}")],
        )
        .unwrap();
        tx.execute("INSERT INTO task_launch_plans(task_id,plan,at) VALUES(?1,?2,0)", params![id.0, plan]).unwrap();
    }
    let per_running = shape.running_events / shape.running.max(1);
    let journals: Vec<(TaskId, Vec<LifecycleRecord>)> = (0..shape.running)
        .map(|n| (running_id(n), running_journal(&running_id(n), shape.node_of_running(n), shape.sdk_nodes, per_running)))
        .collect();
    let mut journal = LifecycleTransaction::attach(tx, AuthorityScope::new(epoch.clone()).unwrap()).unwrap();
    let saved = if shape.sdk_nodes { ADMITTED_AFTER } else { 0 };
    if shape.sdk_nodes {
        for (id, records) in &journals {
            save_journal(&mut journal, id, &records[..saved], 0).unwrap();
            let initial = InputId::new(format!("input:{id}:0")).unwrap();
            journal.give_input_text(id, InputPayload::new(initial, "Do the work").unwrap()).unwrap();
        }
        launch_executions(&store.conn);
    }
    for (id, records) in &journals {
        save_journal(&mut journal, id, records, saved).unwrap();
    }
    journal.commit().unwrap();

    let tx = store.conn.transaction().unwrap();
    for n in 0..ended {
        record_state(&tx, &ended_id(n).0, "cancelled", (shape.ended_at)(n));
    }
    insert_cards(&tx, shape, ended);
    insert_validations(&tx, shape, ended);
    insert_specs_and_stages(&tx, shape);
    insert_outputs(&tx, shape, ended);
    tx.execute("UPDATE domain_meta SET revision=max(revision,(SELECT max(revision) FROM command_audit),?1) WHERE singleton=1", [shape.cards as i64 + 1]).unwrap();
    tx.commit().unwrap();
}

/// The task's journal as rows: planned, then cancelled, drained and reopened as many times as
/// `rows` has room for, told as many times as the rest asks for, and cancelled and drained once
/// more. The task ended as many times as it was reopened.
fn insert_ended_journal(tx: &Transaction<'_>, epoch: &str, task: &TaskId, rows: usize) {
    let initial = format!("input:{task}:0");
    tx.execute("INSERT INTO lifecycle_tasks(task_id,epoch,initial_input,revision) VALUES(?1,?2,?3,?4)", params![task.0, epoch, initial, rows as i64]).unwrap();
    let mut input = tx.prepare_cached("INSERT INTO lifecycle_inputs(task_id,input_id,body) VALUES(?1,?2,NULL)").unwrap();
    let mut event = tx.prepare_cached("INSERT INTO lifecycle_events(task_id,revision,command_id,event) VALUES(?1,?2,?3,?4)").unwrap();
    input.execute(params![task.0, initial]).unwrap();
    let finish = |cleanup: &str| format!(r#"{{"kind":"finish","data":{{"intent":{{"kind":"cancel"}},"cleanup":"{cleanup}","post_merge":null}}}}"#);
    let drain = |cleanup: &str| format!(r#"{{"kind":"drain_observed","data":{{"obligation":{{"kind":"cleanup","data":"{cleanup}"}}}}}}"#);
    let cycles = rows.saturating_sub(2) / 3;
    let told = rows.saturating_sub(2) % 3;
    let mut revision = 0_i64;
    let mut write = |json: String, new_input: Option<String>| {
        revision += 1;
        event.execute(params![task.0, revision, format!("lifecycle-{revision}"), json]).unwrap();
        if let Some(new_input) = new_input {
            input.execute(params![task.0, new_input]).unwrap();
        }
    };
    for cycle in 0..cycles {
        let cleanup = format!("cleanup:{task}:{}", LATER + cycle);
        let reopened = format!("input:{task}:{}", LATER + cycle);
        write(finish(&cleanup), None);
        write(drain(&cleanup), None);
        write(format!(r#"{{"kind":"reopen","data":{{"input":"{reopened}"}}}}"#), Some(reopened));
    }
    for n in 0..told {
        let told_input = format!("input:{task}:{}", LATER + cycles + n);
        write(format!(r#"{{"kind":"tell","data":{{"input":"{told_input}"}}}}"#), Some(told_input));
    }
    let cleanup = format!("cleanup:{task}:{}", LATER + cycles);
    write(finish(&cleanup), None);
    write(drain(&cleanup), None);
}

/// How many records of a running task's journal lead to its node being admitted.
const ADMITTED_AFTER: usize = 2;

/// Binds every admitted execution to one provider and hands it the input that launched it, as the
/// store asks of an execution through the Agent SDK before it keeps anything more of its task.
fn launch_executions(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO provider_bindings(id,driver,instance,configuration,configuration_revision,capability_revision,capabilities,credential,credential_generation)
           VALUES('binding','claude-agent-sdk','instance','configuration',1,1,1,'credential',1);
         INSERT INTO provider_active_bindings(driver,instance,binding_id,status) VALUES('claude-agent-sdk','instance','binding','active');
         INSERT INTO provider_conversations(task_id,binding_id,conversation_id) SELECT task_id,'binding',conversation_id FROM lifecycle_executions;
         INSERT INTO lifecycle_execution_bindings(task_id,generation,binding_id,conversation_id) SELECT task_id,generation,'binding',conversation_id FROM lifecycle_executions;
         INSERT INTO lifecycle_dispatches(task_id,generation,input_id,kind,placement_kind,placement,status,claimed_revision)
           SELECT task_id,generation,'input:'||task_id||':0','launch','local','/tmp','handed',1 FROM lifecycle_executions;",
    )
    .unwrap();
}

fn running_journal(task: &TaskId, node: AgentId, through_sdk: bool, events: usize) -> Vec<LifecycleRecord> {
    let execution = through_sdk.then(|| ExecutionIdentity { conversation: format!("conversation-{task}"), instance: format!("instance-{task}"), host: "sdk-host".into() });
    let mut records = vec![LifecycleRecord::Planned { input: format!("input:{task}:0") }, LifecycleRecord::Admitted { node, execution }, LifecycleRecord::ResourceAvailable];
    if through_sdk {
        records.push(LifecycleRecord::TurnStarted { turn: format!("turn-{task}"), input: format!("input:{task}:0") });
    }
    records.extend((0..events.saturating_sub(2)).map(|n| LifecycleRecord::Told {
        input: format!("input:{task}:{}", LATER + n),
        text: Some("Alondra could not close this session yet: no host could take over its session".into()),
        answers: None,
    }));
    records
}

fn insert_cards(tx: &Transaction<'_>, shape: &Shape, ended: usize) {
    let body = "What the node measured, line after line of it. ".repeat(26);
    let result = "What the task delivered, line after line of it. ".repeat(60);
    let mut notice = tx
        .prepare(
            "INSERT INTO interactions(id,scope_kind,task_id,author_kind,recipient_kind,body,blocking,kind,revision,ordering,card) \
             VALUES(?1,'task',?2,'system','user',?3,0,'information',1,?4,?5)",
        )
        .unwrap();
    let mut delivery = tx
        .prepare(
            "INSERT INTO interactions(id,scope_kind,task_id,author_kind,recipient_kind,body,blocking,kind,is_final,revision,ordering,card) \
             VALUES(?1,'task',?2,'system','user',?3,0,'delivery',1,1,?4,?5)",
        )
        .unwrap();
    let mut order = 0_i64;
    let mut next = || {
        order += 1;
        order
    };
    for n in 0..shape.results {
        let card = format!(r#"{{"kind":"review","title":"Ended task {n}","need":"Review the result","why":""}}"#);
        delivery.execute(params![format!("result-{n}"), format!("ended-{n}"), result, next(), card]).unwrap();
        tx.execute("INSERT INTO delivery_targets(interaction_id,ordinal,task_id,kind,text) VALUES(?1,0,?2,'text','The result')", params![format!("result-{n}"), format!("ended-{n}")]).unwrap();
        tx.execute("UPDATE tasks SET final_presentation=?1 WHERE id=?2", params![format!("result-{n}"), format!("ended-{n}")]).unwrap();
    }
    let archived = (ended - shape.unarchived.min(ended)).max(1);
    for n in 0..shape.cards.saturating_sub(shape.results + shape.waiting_notices) {
        let card = format!(r#"{{"kind":"know","need":"Read notice {n}","why":""}}"#);
        notice.execute(params![format!("card-{n}"), format!("ended-{}", shape.unarchived + n % archived), body, next(), card]).unwrap();
    }
    for n in 0..shape.waiting_notices {
        let card = format!(r#"{{"kind":"know","need":"Read waiting notice {n}","why":""}}"#);
        notice.execute(params![format!("waiting-{n}"), format!("ended-{}", n % shape.unarchived.max(1)), body, next(), card]).unwrap();
    }
}

fn insert_specs_and_stages(tx: &Transaction<'_>, shape: &Shape) {
    let specs = specs_of(shape.spec_bytes);
    let mut insert = tx.prepare("INSERT INTO task_specs(task_id,specs) VALUES(?1,?2)").unwrap();
    for n in 0..shape.specs {
        insert.execute(params![format!("ended-{}", n + 1), specs]).unwrap();
    }
    let stages = stages_of();
    let mut insert = tx.prepare("INSERT INTO task_stages(task_id,stages) VALUES(?1,?2)").unwrap();
    for n in 0..shape.stages {
        insert.execute(params![format!("ended-{}", n + 1), stages]).unwrap();
    }
}

/// Specs of `bytes`: a draft of feature files of 10 KB each.
pub fn specs_of(bytes: usize) -> String {
    use alondra_domain_model::{SpecCheck, SpecContent, SpecDraft, SpecLevel, SpecMode, TaskSpecs};
    let text = "  Scenario: The node does what the user asked, line after line of it\n".repeat(10_000 / 70 + 1);
    let files = (0..bytes.div_ceil(10_000)).map(|n| (format!("specs/part-{n}/behaviour.feature"), Some(SpecContent::Text(text.clone())))).collect();
    let draft = SpecDraft { level: SpecLevel::Full, files, check: SpecCheck { mode: SpecMode::Committed, ..SpecCheck::default() }, revision: 1, edited: false, summary: None };
    serde_json::to_string(&TaskSpecs { draft: Some(draft), ..TaskSpecs::default() }).unwrap()
}

/// Stages of a task that ran ten executions in turns of author, implementer and validator.
pub fn stages_of() -> String {
    use alondra_domain_model::{ExecutionRole, TaskRun, TaskStages};
    let roles = [ExecutionRole::Author, ExecutionRole::Implementer, ExecutionRole::Validator];
    let runs = (0..10).map(|n| TaskRun { generation: n + 1, agent: "agent-1".into(), role: Some(roles[n as usize % 3]), provider: Default::default(), account: None, model: None, reported: None }).collect();
    serde_json::to_string(&TaskStages { staged: true, runs, ..TaskStages::default() }).unwrap()
}

fn insert_validations(tx: &Transaction<'_>, shape: &Shape, ended: usize) {
    let validation = validation_of(shape.validation_bytes);
    let mut insert = tx.prepare("INSERT INTO task_validations(task_id,validation) VALUES(?1,?2)").unwrap();
    for n in 0..shape.validations {
        insert.execute(params![format!("ended-{}", n % ended), validation]).unwrap();
    }
}

pub fn validation_of(bytes: usize) -> String {
    let head = "d".repeat(40);
    let mut items = vec![];
    let mut size = 0;
    while size < bytes {
        let n = items.len();
        let item = format!(r#"{{"subject":"component-{n}/suite-{n}","kind":"suite","inputs":"sha256:{n:064x}","state":"met"}}"#);
        size += item.len() + 1;
        items.push(item);
    }
    format!(r#"{{"rounds":[{{"number":1,"head":"{head}","implemented":"{head}","items":[{}],"state":"delivered"}}]}}"#, items.join(","))
}

fn insert_outputs(tx: &Transaction<'_>, shape: &Shape, ended: usize) {
    let holders = ended.min(shape.outputs).max(1);
    let mut counts = vec![0_usize; holders];
    for n in 0..shape.outputs {
        counts[n % holders] += 1;
    }
    for (holder, items) in counts.into_iter().enumerate() {
        add_outputs(tx, &format!("ended-{holder}"), items, shape.output_bytes);
    }
}

/// `items` saved tool outputs of `bytes` each for `task`, after the ones it has.
pub fn add_outputs(connection: &rusqlite::Connection, task: &str, items: usize, bytes: usize) {
    let content = "The output of a tool the node ran, line after line of it. ".repeat(bytes / 58 + 1);
    let content = &content[..bytes];
    let held: i64 = connection.query_row("SELECT coalesce(max(cursor),0) FROM task_context_items WHERE task_id=?1", [task], |row| row.get(0)).unwrap();
    let mut insert = connection
        .prepare_cached(
            "INSERT INTO task_context_items(task_id,generation,cursor,native_id,source,content,omitted_bytes,digest) \
             VALUES(?1,1,?2,?3,'tool',?4,0,zeroblob(32))",
        )
        .unwrap();
    for n in 1..=items as i64 {
        insert.execute(params![task, held + n, format!("call-{}", held + n), content]).unwrap();
    }
    connection
        .execute(
            "INSERT INTO task_context_usage(task_id,items,bytes) VALUES(?1,?2,?3) \
             ON CONFLICT(task_id) DO UPDATE SET items=items+excluded.items,bytes=bytes+excluded.bytes",
            params![task, items as i64, (items * bytes) as i64],
        )
        .unwrap();
}
