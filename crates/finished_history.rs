// implements: finished-work
//! An invented history of finished work, written straight into the tables the search reads.
#![allow(dead_code)]
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::path::Path;

pub const HOUR: i64 = 60 * 60 * 1000;
/// 2026-11-01 00:00 UTC.
pub const START: i64 = 1_793_491_200_000;

pub struct FinishedHistory {
    pub connection: Connection,
    epoch: String,
}

/// A card to write: a question or a delivery of an agent for the user unless something says otherwise.
#[derive(Clone)]
pub struct Card {
    pub id: String,
    pub kind: &'static str,
    pub spec: Value,
    pub author: &'static str,
    pub recipient: &'static str,
    pub options: Value,
    pub answer: Option<Value>,
    pub withdrawn: bool,
    pub system: Option<Value>,
    pub shortened: bool,
    pub at: i64,
}

impl Card {
    pub fn question(id: &str, title: &str) -> Self {
        Self {
            id: id.into(), kind: "question", spec: json!({"kind": "decide", "title": title, "need": "Choose one", "why": ""}), author: "agent", recipient: "user",
            options: json!([{"id": "both", "label": "Keep both"}, {"id": "one", "label": "Keep one"}]), answer: None, withdrawn: false, system: None, shortened: false, at: START,
        }
    }

    pub fn delivery(id: &str, title: &str, body: &str) -> Self {
        Self { kind: "delivery", spec: json!({"kind": "review", "title": title, "need": "Review the result", "why": "", "content": {"kind": "report", "body": body}}), options: Value::Null, ..Self::question(id, title) }
    }

    pub fn notice(id: &str, title: &str) -> Self {
        Self { kind: "information", spec: json!({"kind": "know", "title": title, "need": "Read the update", "why": ""}), options: Value::Null, ..Self::question(id, title) }
    }

    pub fn answered(mut self, option: &str, text: Option<&str>, responder: &str) -> Self {
        let inputs = text.map_or_else(|| json!({}), |text| json!({"text": {"kind": "text", "value": text}}));
        self.answer = Some(json!({"attachments": [], "option_id": option, "inputs": inputs, "responder": responder, "at_revision": 0}));
        self
    }

    pub fn at(mut self, at: i64) -> Self {
        self.at = at;
        self
    }

    pub fn with(mut self, field: &str, value: Value) -> Self {
        self.spec[field] = value;
        self
    }
}

impl FinishedHistory {
    pub fn on(database: &Path) -> Self {
        let connection = Connection::open(database).unwrap();
        connection.execute_batch("PRAGMA synchronous=OFF; PRAGMA foreign_keys=OFF;").unwrap();
        let epoch = connection.query_row("SELECT data_epoch FROM domain_meta", [], |row| row.get(0)).unwrap();
        connection.execute("INSERT OR IGNORE INTO agents(id,name) VALUES('node','Node')", []).unwrap();
        Self { connection, epoch }
    }

    /// A command committed at `at`, and its revision.
    pub fn commit(&self, at: i64) -> i64 {
        let revision: i64 = self.connection.query_row("SELECT revision+1 FROM domain_meta", [], |row| row.get(0)).unwrap();
        let command = format!("history-{revision}-{at}");
        self.connection.execute("INSERT INTO semantic_receipts(actor,command_id,data_epoch,digest,result) VALUES('system',?1,?2,zeroblob(32),'{}')", params![command, self.epoch]).unwrap();
        self.connection.execute("INSERT INTO command_audit(revision,actor,command_id,data_epoch,command,at) VALUES(?1,'system',?2,?3,'{}',?4)", params![revision, command, self.epoch, at]).unwrap();
        self.connection.execute("UPDATE domain_meta SET revision=?1", [revision]).unwrap();
        revision
    }

    pub fn request(&self, id: &str, title: &str, body: &str, project: Option<&str>) {
        self.commit(START);
        self.connection.execute("INSERT INTO requests(id,body,closed,created_at,title) VALUES(?1,?2,1,?3,?4)", params![id, body, START, title]).unwrap();
        if let Some(project) = project {
            self.connection.execute("INSERT INTO request_launch(request_id,project,options,attachments) VALUES(?1,?2,'{}','[]')", params![id, project]).unwrap();
        }
    }

    pub fn task(&self, id: &str, request: &str, title: &str, state: &str, project: Option<&str>, at: i64) {
        self.connection.execute("INSERT INTO tasks(id,request_id,agent_id,title,state,running_reason,revision,started,review_prs,archived) VALUES(?1,?2,NULL,?3,'running','working',0,1,1,0)", params![id, request, title]).unwrap();
        if let Some(project) = project {
            self.connection.execute("INSERT INTO task_projects(task_id,project) VALUES(?1,?2)", params![id, project]).unwrap();
        }
        self.journal(id, state);
        self.state(id, state, at);
    }

    /// The journal of a task that ended without a node, as the state of a daemon asks of each task.
    fn journal(&self, task: &str, state: &str) {
        let end = match state {
            "done" => json!({"kind": "work_merged", "data": {"cleanup": "cleanup", "pull_requests": []}}),
            "cancelled" => json!({"kind": "finish", "data": {"intent": {"kind": "cancel"}, "cleanup": "cleanup", "post_merge": null}}),
            _ => return,
        };
        let drained = json!({"kind": "drain_observed", "data": {"obligation": {"kind": "cleanup", "data": "cleanup"}}});
        self.connection.execute("INSERT INTO lifecycle_tasks(task_id,epoch,initial_input,revision) VALUES(?1,?2,'input',2)", [task, &self.epoch]).unwrap();
        self.connection.execute("INSERT INTO lifecycle_inputs(task_id,input_id,body) VALUES(?1,'input',NULL)", [task]).unwrap();
        for (revision, event) in [(1, end), (2, drained)] {
            self.connection.execute("INSERT INTO lifecycle_events(task_id,revision,command_id,event) VALUES(?1,?2,?3,?4)", params![task, revision, format!("lifecycle-{revision}"), event.to_string()]).unwrap();
        }
    }

    pub fn state(&self, task: &str, state: &str, at: i64) {
        let revision = self.commit(at);
        self.connection.execute("UPDATE tasks SET state=?2,running_reason=CASE ?2 WHEN 'running' THEN 'working' END,revision=?3 WHERE id=?1", params![task, state, revision]).unwrap();
        self.connection.execute("INSERT INTO task_history(revision,task_id,state,summary) VALUES(?1,?2,?3,'')", params![revision, task, state]).unwrap();
    }

    pub fn card_of_task(&self, task: &str, card: Card) {
        self.card("task", Some(task), None, card);
    }

    pub fn card_of_request(&self, request: &str, card: Card) {
        self.card("orchestrator", None, Some(request), Card { author: "orchestrator", ..card });
    }

    fn card(&self, scope: &str, task: Option<&str>, request: Option<&str>, card: Card) {
        let revision = self.commit(card.at);
        let answer = card.answer.map(|mut answer| {
            answer["at_revision"] = json!(revision);
            answer.to_string()
        });
        let delivery = card.kind == "delivery";
        self.connection.execute(
            "INSERT INTO interactions(id,scope_kind,task_id,request_id,author_kind,author_agent_id,author_generation,recipient_kind,recipient_agent_id,body,blocking,kind,revision,ordering,options,answer,is_final,withdrawn,card,system_card,shortened)
             VALUES(?1,?2,?3,?4,?5,CASE ?5 WHEN 'agent' THEN 'node' END,CASE ?5 WHEN 'orchestrator' THEN 0 END,?6,CASE ?6 WHEN 'agent' THEN 'node' END,'Read it',0,?7,?8,?8,?9,?10,?11,?12,?13,?14,?15)",
            params![card.id, scope, task, request, card.author, card.recipient, card.kind, revision, (!card.options.is_null()).then(|| card.options.to_string()), answer,
                delivery.then_some(1), card.withdrawn, card.spec.to_string(), card.system.map(|system| system.to_string()), card.shortened]).unwrap();
        if delivery {
            self.connection.execute("INSERT INTO delivery_targets(interaction_id,ordinal,task_id,kind,text) VALUES(?1,0,?2,'text','See the result')", params![card.id, task]).unwrap();
        }
    }

    /// What someone wrote on a delivery.
    pub fn change(&self, card: &str, user: &str, body: &str, at: i64) {
        let revision = self.commit(at);
        let ordinal: i64 = self.connection.query_row("SELECT count(*) FROM delivery_feedback WHERE interaction_id=?1", [card], |row| row.get(0)).unwrap();
        self.connection.execute("INSERT INTO delivery_feedback(interaction_id,ordinal,user_id,body,at_revision,instruction) VALUES(?1,?2,?3,?4,?5,'changes')", params![card, ordinal, user, body, revision]).unwrap();
        self.connection.execute("UPDATE interactions SET revision=?2 WHERE id=?1", params![card, revision]).unwrap();
    }

    pub fn pull_request(&self, task: &str, repository: &str, number: i64, state: &str) {
        let id = format!("{repository}#{number}");
        self.commit(START);
        self.connection.execute("INSERT INTO pull_requests(id,task_id,host,repository,number,head,base,state,allowed_methods) VALUES(?1,?2,'github.com',?3,?4,'head','main',?5,'[]')", params![id, task, repository, number, state]).unwrap();
        self.connection.execute("INSERT INTO pull_request_tasks(task_id,pr_id) VALUES(?1,?2)", params![task, id]).unwrap();
    }

    /// `tasks` ended tasks, each of a request of its own, with `cards` cards spread over them. The
    /// n-th of the `known` words is in the n-th entry of every 60, in the body of its card.
    pub fn many(&self, tasks: usize, cards: usize, known: usize) {
        let filler = "The report says what was measured and what changed in the invented shop, one line after another. ".repeat(20);
        self.connection.execute_batch("BEGIN").unwrap();
        for n in 0..tasks {
            let (task, request) = (format!("task-{n}"), format!("request-{n}"));
            self.request(&request, &format!("Invented request {n}"), &format!("Do the invented work {n}"), Some("shop"));
            self.task(&task, &request, &format!("Invented work {n}"), if n % 5 == 0 { "cancelled" } else { "done" }, Some("shop"), START + n as i64 * HOUR);
        }
        for n in 0..cards {
            let at = START + n as i64 * 1000;
            let word = if n % 60 < known { known_word(n % 60) } else { String::new() };
            let body = format!("{filler}{word} entry {n}. {filler}");
            let card = if n % 3 == 0 {
                Card::question(&format!("card-{n}"), "Which one stays?").with("content", json!({"kind": "report", "body": body})).answered("both", None, "ana")
            } else {
                Card::delivery(&format!("card-{n}"), "What was built", &body)
            };
            self.card_of_task(&format!("task-{}", n % tasks), card.at(at));
        }
        self.connection.execute_batch("COMMIT").unwrap();
    }

    /// The rounds and records Alondra keeps of the validations of `task`.
    pub fn validation(&self, task: &str, validation: &Value) {
        self.connection.execute("INSERT OR REPLACE INTO task_validations(task_id,validation) VALUES(?1,?2)", params![task, validation.to_string()]).unwrap();
    }

    /// What the card held back for, as a plan or a permission.
    pub fn hold(&self, card: &str, hold: &str) {
        self.connection.execute("INSERT INTO interaction_holds(interaction_id,hold) VALUES(?1,?2)", params![card, hold]).unwrap();
    }

    /// A run of `schedule` of `project` that started at `at` and made `task`; a `failed` one never
    /// sent its work.
    pub fn run(&self, schedule: &str, task: &str, project: &str, at: i64, failed: bool) {
        let revision = self.commit(at);
        let request: String = self.connection.query_row("SELECT request_id FROM tasks WHERE id=?1", [task], |row| row.get(0)).unwrap();
        let snapshot = json!({"title": "Review", "text": "Review", "project": project, "options": {}, "disallowed_tools": []}).to_string();
        let launch = json!({"intent": {"name": "scheduled/review", "cwd": "/tmp", "prompt": "Review", "options_json": "{}"}, "state": if failed { "failed" } else { "handed" }}).to_string();
        self.connection.execute(
            "INSERT INTO schedule_runs(id,schedule_id,origin,claim_revision,claimed_at,finished_at,state,request_id,task_id,error,definition_snapshot,launch)
             VALUES(?1,?2,'manual',?3,?4,?4,?5,?6,?7,?8,?9,?10)",
            params![format!("run-{revision}"), schedule, revision, at, if failed { "failed" } else { "sent" }, request, task, failed.then_some("it did not start"), snapshot, launch]).unwrap();
    }

    pub fn exists(&self, sql: &str) -> bool {
        self.connection.query_row(sql, [], |_| Ok(())).optional().unwrap().is_some()
    }
}

/// A word no other text of the history holds, nor starts with.
pub fn known_word(n: usize) -> String {
    let letter = |n: usize| (b'a' + n as u8) as char;
    format!("quokka{}{}z", letter(n / 26), letter(n % 26))
}
