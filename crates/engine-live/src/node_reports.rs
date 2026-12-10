//! What each session's node mod reports (`plugin/hooks/register.ts`): that it loaded, its turns
//! and the tool it runs. Kept in
//! memory beside the hooks' live view; the domain never records it.
//! A session binds to its launch by the key of the settings file the launch gave it
//! (`ALONDRA_DOMAIN_SETTINGS`), which its mod reports in `session.start`. The values are
//! `engine-ports`'s, which the engine reads through `LiveReports`.
use crate::locks::Poisonable as _;
use alondra_view_model::RunOutcome;
use alondra_core::{BackgroundItem, BackgroundKind, Millis, ToolInFlight};
use alondra_foundation::changes::{Changes, Cursor, Delta};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;

pub use alondra_engine_ports::node_reports::{Activity, Answer, Envelope, LiveChanges, Report, Reported, TaskIn, short_label};

/// What one report says of a session.
pub trait Record {
    /// What `report` says of the session, but its start, which only `Reports` records.
    fn record(&mut self, report: Report, now: Millis);
}

impl Record for Reported {
    fn record(&mut self, report: Report, now: Millis) {
        match report {
            Report::SessionStart { .. } | Report::PromptSubmit { .. } => {}
            Report::SessionEnd => {
                self.ended = true;
                self.tool = None;
                self.working_since = None;
                self.end_background(|_| true, RunOutcome::Stopped, now);
                self.background_known = true;
                self.work.ended(now);
            }
            Report::Model { model, agent_id: None } => self.model = Some(model),
            Report::Model { model, agent_id: Some(agent) } => self.work.agent_model(&agent, model),
            Report::TurnStart => self.working_since = Some(now),
            Report::TurnComplete { answer, aborted } => {
                self.working_since = None;
                self.tool = None;
                self.answer = Some(Answer { text: answer, at: now, aborted });
            }
            Report::ToolStart { tool, tool_use_id, input } => {
                let summary = crate::hook_text::tool_summary(Some(&tool), Some(&input));
                self.tool = Some(ToolInFlight { tool_use_id, name: tool, summary, since: now });
            }
            Report::Background { tasks } => {
                let listed: Vec<_> = tasks.iter().map(|task| crate::node_work::Listed {
                    id: &task.id,
                    kind: &task.kind,
                    description: &task.description,
                    agent_type: task.agent_type.as_deref(),
                    name: task.name.as_deref(),
                }).collect();
                self.work.listed(&listed, now);
                self.background_known = true;
                self.end_background(|id| !tasks.iter().any(|task| task.id == id), RunOutcome::Finished, now);
                let known = std::mem::take(&mut self.background);
                self.background = tasks.into_iter().map(|task| {
                    let started_at = known.iter().find(|(id, _)| *id == task.id).map_or(now, |(_, item)| item.started_at);
                    let (kind, label) = match task.kind.as_str() {
                        "subagent" => (BackgroundKind::Agent, task.description),
                        "shell" => (BackgroundKind::Shell, task.command.unwrap_or(task.description)),
                        "workflow" => (BackgroundKind::Other, task.name.filter(|name| !name.is_empty()).unwrap_or(task.description)),
                        _ => (BackgroundKind::Other, task.description),
                    };
                    (task.id, BackgroundItem { kind, label: short_label(&label), started_at })
                }).collect();
            }
            Report::SubagentStart { id, description, kind, model } => {
                if !self.background.iter().any(|(known, _)| *known == id) {
                    let label = short_label(description.as_deref().unwrap_or("subagent"));
                    self.background.push((id.clone(), BackgroundItem { kind: BackgroundKind::Agent, label, started_at: now }));
                }
                self.work.agent_started(id, description, kind, model, now);
            }
            Report::SubagentEnd { id } => {
                self.background.retain(|(known, _)| *known != id);
                self.work.agent_finished(&id, RunOutcome::Finished, now);
            }
            Report::WorkflowStart { id, name, transcript_dir } => {
                if !self.background.iter().any(|(known, _)| *known == id) {
                    self.background.push((id.clone(), BackgroundItem { kind: BackgroundKind::Other, label: short_label(&name), started_at: now }));
                }
                self.work.workflow_started(id, name, transcript_dir, now);
            }
            Report::StepCreate(step) => self.work.step_created(step),
            Report::StepUpdate(step) => self.work.step_updated(step),
            Report::Steps { steps } => self.work.steps_listed(steps),
            Report::ShellStart { id, command } => {
                if !self.background.iter().any(|(known, _)| *known == id) {
                    self.background.push((id, BackgroundItem { kind: BackgroundKind::Shell, label: short_label(&command), started_at: now }));
                }
            }
            Report::ToolEnd { tool_use_id } => {
                if self.tool.as_ref().is_some_and(|tool| tool.tool_use_id == tool_use_id) {
                    self.tool = None;
                }
            }
        }
    }
}

#[derive(Default)]
pub struct Reports {
    /// A holder that panics can leave it half-changed, so the daemon exits: `sdk_live::observe`
    /// takes a session's SDK readings out and puts them back only at the end.
    sessions: Mutex<HashMap<String, Reported>>,
    /// A holder that panics leaves it whole, so it is recovered: one insert or lookup.
    launches: Mutex<HashMap<String, String>>,
    pub changed: LiveChanges,
    changes: Changes<String>,
}

impl Reports {
    pub fn change_cursor(&self) -> Cursor {
        let _sessions = self.sessions.lock_or_exit("the node reports");
        self.changes.cursor()
    }

    pub fn changes_since(&self, cursor: &Cursor) -> Delta<String> {
        let _sessions = self.sessions.lock_or_exit("the node reports");
        self.changes.since(cursor)
    }

    pub fn apply(&self, envelope: Envelope, now: Millis) {
        self.apply_on(envelope, now);
        self.changed.publish();
    }

    fn apply_on(&self, Envelope { session_id, report }: Envelope, now: Millis) {
        let id = session_id.clone();
        let mut sessions = self.sessions.lock_or_exit("the node reports");
        let session = sessions.entry(session_id).or_default();
        session.last_event_at = Some(now);
        if let Report::SessionStart { version, cwd, launch_key } = report {
            if let Some(key) = launch_key {
                self.launches.lock_or_recover("the launch keys").insert(key, id.clone());
            }
            session.version = Some(version);
            session.cwd = cwd;
            session.started_at = Some(now);
            session.ended = false;
            self.changes.record(id);
            return;
        }
        session.record(report, now);
        self.changes.record(id);
    }

    /// What a node's Agent SDK host observed, as the SDK gave it, and the steps of the turn it
    /// ends.
    pub fn apply_sdk(&self, session_id: &str, message: &Value, now: Millis) -> Option<alondra_core::metrics::steps::StepCounts> {
        let mut sessions = self.sessions.lock_or_exit("the node reports");
        let session = sessions.entry(session_id.to_owned()).or_default();
        session.last_event_at = Some(now);
        let steps = crate::sdk_live::observe(session, message, now);
        self.changes.record(session_id.to_owned());
        drop(sessions);
        self.changed.publish();
        steps
    }

    pub fn apply_codex(&self, session_id: &str, message: &Value, now: Millis) {
        let mut sessions = self.sessions.lock_or_exit("the node reports");
        let session = sessions.entry(session_id.to_owned()).or_default();
        session.last_event_at = Some(now);
        crate::codex_live::observe(session, message, now);
        self.changes.record(session_id.to_owned());
        drop(sessions);
        self.changed.publish();
    }

    /// `observe` reads a host's message into the node's session, as `antigravity_live` does.
    pub fn apply_with(&self, session_id: &str, now: Millis, observe: impl FnOnce(&mut Reported, Millis)) {
        let mut sessions = self.sessions.lock_or_exit("the node reports");
        let session = sessions.entry(session_id.to_owned()).or_default();
        session.last_event_at = Some(now);
        observe(session, now);
        self.changes.record(session_id.to_owned());
        drop(sessions);
        self.changed.publish();
    }

    pub fn restore_codex_scope(&self,session_id:&str,scope:alondra_provider_contract::LiveScope,now:Millis){
        let mut sessions=self.sessions.lock_or_exit("the node reports");
        crate::codex_live::restore_scope(sessions.entry(session_id.to_owned()).or_default(),scope,now);
        self.changes.record(session_id.to_owned());
        drop(sessions);self.changed.publish();
    }

    /// The node's Agent SDK host is gone, and with it everything it ran.
    pub fn sdk_ended(&self, session_id: &str, now: Millis) {
        if let Some(session) = self.sessions.lock_or_exit("the node reports").get_mut(session_id) {
            crate::sdk_live::ended(session, now);
            crate::codex_live::ended(session, now);
            if let Some(readings) = session.antigravity.as_mut() {
                readings.end();
                session.working_since = None;
            }
            self.changes.record(session_id.to_owned());
        }
        self.changed.publish();
    }

    /// What a session whose mod loaded reports first, for tests that launch through a fake Claude.
    pub fn loaded_in(&self, session_id: &str) {
        self.loaded_for(session_id, None);
    }

    /// A fake Claude's launch whose mod loads: the session reports the key of the settings file
    /// the launch passed with `--settings`, as the real mod reports `ALONDRA_DOMAIN_SETTINGS`.
    pub fn loaded_by(&self, session_id: &str, launch_args: &[String]) {
        let settings = launch_args.windows(2).find(|pair| pair[0] == "--settings").expect("a launch passes --settings");
        let key = std::path::Path::new(&settings[1]).file_stem().and_then(|stem| stem.to_str()).expect("a settings file name");
        self.loaded_for(session_id, Some(key));
    }

    pub fn loaded_for(&self, session_id: &str, launch_key: Option<&str>) {
        let report = Report::SessionStart { version: "2.1.287".into(), cwd: None, launch_key: launch_key.map(str::to_owned) };
        self.apply(Envelope { session_id: session_id.into(), report }, alondra_core::now_millis());
    }

    /// The session started with a launch key, which only Alondra's own launches carry.
    pub fn started_with_a_launch_key(&self, session_id: &str) -> bool {
        self.launches.lock_or_recover("the launch keys").values().any(|session| session == session_id)
    }

    pub fn session(&self, session_id: &str) -> Option<Reported> {
        self.sessions.lock_or_exit("the node reports").get(session_id).cloned()
    }

    /// Whether the session's mod said it loaded: only Alondra's launches carry the node mod.
    pub fn is_node(&self, session_id: &str) -> bool {
        self.sessions.lock_or_exit("the node reports").get(session_id).is_some_and(|session| session.started_at.is_some())
    }

}



crate::extension!(Reports);

/// The node reports a runtime keeps.
pub trait ReportsOf {
    fn reports(&self) -> &Reports;
}

impl<R: alondra_engine_ports::Runtime + ?Sized> ReportsOf for R {
    fn reports(&self) -> &Reports {
        alondra_engine_ports::extension(self.as_runtime())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alondra_foundation::changes::Changed;
    use serde_json::json;

    #[test]
    #[ignore = "run by a_read_after_a_panic_holding_the_node_reports_exits_the_daemon"]
    fn sessions_child() {
        if crate::locks::child_home().is_none() { return; }
        let reports = Reports::default();
        crate::locks::poison(&reports.sessions);
        let _ = reports.session("s");
        unreachable!("the node reports were read while poisoned");
    }

    #[test]
    fn a_read_after_a_panic_holding_the_node_reports_exits_the_daemon() {
        let home = crate::test_support::Directory::new();
        crate::locks::assert_exited_for(&crate::locks::in_child("node_reports::tests::sessions_child", &home), "the node reports");
    }

    fn report(value: Value) -> Envelope {
        serde_json::from_value(value).unwrap()
    }

    fn changed(reports: &Reports, from: &Cursor, expected: &[&str]) -> Cursor {
        let delta = reports.changes_since(from);
        let Changed::Keys(keys) = delta.changed else { panic!("retained report changes must be incremental"); };
        assert_eq!(keys, expected.iter().map(|id| (*id).to_owned()).collect());
        delta.through
    }

    #[test]
    fn report_changes_survive_coalesced_notifications_for_independent_readers() {
        let reports = Reports::default();
        let slow = reports.change_cursor();
        let mut notification = reports.changed.subscribe();
        reports.apply(report(json!({"session_id": "a", "event": "session.start", "version": "test"})), 1);
        let fast = changed(&reports, &slow, &["a"]);
        reports.apply(report(json!({"session_id": "b", "event": "session.start", "version": "test"})), 2);
        reports.apply(report(json!({"session_id": "a", "event": "turn.start"})), 3);
        reports.apply(report(json!({"session_id": "b", "event": "session.end"})), 4);
        assert!(notification.has_changed().unwrap());
        notification.borrow_and_update();
        assert!(!notification.has_changed().unwrap(), "the existing watch coalesces the notifications");
        let fast = changed(&reports, &fast, &["a", "b"]);
        changed(&reports, &slow, &["a", "b"]);
        changed(&reports, &fast, &[]);
        assert_eq!(reports.session("a").unwrap().working_since, Some(3));
        assert!(reports.session("b").unwrap().ended);
    }

    #[test]
    fn every_report_source_records_its_session_before_publishing() {
        let reports = Reports::default();
        let mut cursor = reports.change_cursor();
        reports.apply(report(json!({"session_id": "mod", "event": "session.start", "version": "test"})), 1);
        cursor = changed(&reports, &cursor, &["mod"]);
        reports.apply_sdk("sdk", &json!({"type": "system", "subtype": "init", "model": "model"}), 2);
        cursor = changed(&reports, &cursor, &["sdk"]);
        reports.apply_codex("codex", &json!({"method": "alondra/threadReady", "params": {"threadId": "thread", "model": "model"}}), 3);
        cursor = changed(&reports, &cursor, &["codex"]);
        reports.restore_codex_scope("restored", alondra_provider_contract::LiveScope {
            thread: "thread".into(), turn: Some("turn".into()), model: Some("model".into()),
            model_turn: None, rerouted_turn: None, cwd: None,
        }, 4);
        cursor = changed(&reports, &cursor, &["restored"]);
        reports.sdk_ended("sdk", 5);
        cursor = changed(&reports, &cursor, &["sdk"]);
        reports.sdk_ended("absent", 6);
        changed(&reports, &cursor, &[]);
    }

    #[test]
    fn a_report_replacement_between_selection_and_validation_is_not_missed() {
        let reports = Reports::default();
        reports.apply(report(json!({"session_id": "session", "event": "session.start", "version": "test"})), 1);
        let cursor = reports.change_cursor();
        let selected = reports.session("session").unwrap();
        std::thread::scope(|scope| {
            let (write, begin) = std::sync::mpsc::channel();
            let (done, written) = std::sync::mpsc::channel();
            let reports = &reports;
            let writer = scope.spawn(move || {
                begin.recv().unwrap();
                reports.apply(report(json!({"session_id": "session", "event": "turn.start"})), 2);
                done.send(()).unwrap();
            });
            write.send(()).unwrap();
            written.recv().unwrap();
            let through = changed(reports, &cursor, &["session"]);
            assert_ne!(reports.session("session").unwrap().working_since, selected.working_since);
            changed(reports, &through, &[]);
            writer.join().unwrap();
        });
    }

    #[test]
    fn turns_and_tools_become_what_the_node_does_and_said_last() {
        let reports = Reports::default();
        reports.apply(report(json!({"session_id": "s", "event": "session.start", "version": "2.1.287", "cwd": "/w"})), 1);
        reports.apply(report(json!({"session_id": "s", "event": "turn.start", "turn_id": "t"})), 2);
        reports.apply(report(json!({"session_id": "s", "event": "tool.start", "tool": "Bash", "tool_use_id": "u1",
            "input": {"command": "cargo test"}})), 3);
        let session = reports.session("s").unwrap();
        assert_eq!((session.version.as_deref(), session.working_since), (Some("2.1.287"), Some(2)));
        let tool = session.tool.unwrap();
        assert_eq!((tool.name.as_str(), tool.summary.as_deref(), tool.since), ("Bash", Some("cargo test"), 3));
        reports.apply(report(json!({"session_id": "s", "event": "tool.end", "tool_use_id": "other"})), 4);
        assert!(reports.session("s").unwrap().tool.is_some(), "another call ending leaves this one running");
        reports.apply(report(json!({"session_id": "s", "event": "tool.end", "tool_use_id": "u1"})), 5);
        assert!(reports.session("s").unwrap().tool.is_none());
        reports.apply(report(json!({"session_id": "s", "event": "turn.complete", "turn_id": "t", "answer": "Stopped.", "aborted": true})), 6);
        let session = reports.session("s").unwrap();
        assert_eq!(session.answer, Some(Answer { text: "Stopped.".into(), at: 6, aborted: true }));
        assert_eq!(session.working_since, None);
    }

    #[test]
    fn the_model_a_session_reports_is_the_one_it_keeps() {
        let reports = Reports::default();
        reports.apply_on(report(json!({"session_id": "s", "event": "model", "model": "claude-opus-5-5"})), 1);
        reports.apply_on(report(json!({"session_id": "s", "event": "model", "model": "claude-sonnet-5-5"})), 2);
        assert_eq!(reports.session("s").unwrap().model.as_deref(), Some("claude-sonnet-5-5"));
    }

    #[test]
    fn subagents_workflows_and_the_task_list_reported_by_the_mod_become_the_nodes_work() {
        use crate::node_work::StepStatus;
        let reports = Reports::default();
        let apply = |value: Value, at| reports.apply_on(report(value), at);
        apply(json!({"session_id": "s", "event": "model", "model": "claude-opus-5-5"}), 1);
        apply(json!({"session_id": "s", "event": "subagent.start", "id": "a1", "description": "Fix the parser",
            "type": "general-purpose", "model": "claude-sonnet-5"}), 2);
        apply(json!({"session_id": "s", "event": "model", "model": "claude-haiku-5", "agent_id": "a1"}), 3);
        apply(json!({"session_id": "s", "event": "workflow.start", "id": "w1", "name": "review-loop", "transcript_dir": "/tmp/w1"}), 4);
        apply(json!({"session_id": "s", "event": "step.create", "id": "1", "subject": "Read", "active_form": "Reading"}), 5);
        apply(json!({"session_id": "s", "event": "step.create", "id": "2", "subject": "Fix"}), 6);
        apply(json!({"session_id": "s", "event": "step.update", "id": "1", "status": "in_progress"}), 7);
        apply(json!({"session_id": "s", "event": "step.update", "id": "2", "status": "blocked_on_review"}), 8);
        let session = reports.session("s").unwrap();
        assert_eq!(session.model.as_deref(), Some("claude-opus-5-5"), "a subagent's model is not the main thread's");
        assert_eq!(session.work.agents[0].model.as_deref(), Some("claude-haiku-5"));
        assert_eq!(session.work.agents[0].kind.as_deref(), Some("general-purpose"));
        assert_eq!(session.work.workflows[0].name, "review-loop");
        assert_eq!(session.work.steps.iter().map(|step| step.status).collect::<Vec<_>>(), [StepStatus::InProgress, StepStatus::Pending]);
        assert_eq!(session.background.len(), 2, "a running workflow keeps the node busy like a subagent");

        apply(json!({"session_id": "s", "event": "subagent.end", "id": "a1"}), 9);
        apply(json!({"session_id": "s", "event": "steps", "steps": [
            {"id": "1", "subject": "Read", "status": "completed"}, {"id": "2", "subject": "Fix", "status": "completed"}]}), 10);
        apply(json!({"session_id": "s", "event": "background", "tasks": [
            {"id": "w1", "type": "workflow", "description": "Review", "name": "review-loop"}]}), 11);
        let session = reports.session("s").unwrap();
        assert_eq!(session.work.agents[0].end.map(|end| end.at), Some(9));
        assert_eq!(session.work.workflows[0].end.map(|end| end.at), None);
        assert_eq!(session.background[0].1.label, "review-loop");
        assert!(session.work.steps.iter().all(|step| step.status == StepStatus::Completed));

        apply(json!({"session_id": "s", "event": "background", "tasks": []}), 12);
        assert_eq!(reports.session("s").unwrap().work.workflows[0].end.map(|end| end.at), Some(12));
    }

    #[test]
    fn a_session_whose_mod_reports_a_launch_key_at_start_is_alondras() {
        let reports = Reports::default();
        reports.apply(report(json!({"session_id": "other", "event": "session.start", "version": "2.1.287"})), 1);
        reports.apply(report(json!({"session_id": "real-session-id", "event": "session.start", "version": "2.1.287", "launch_key": "launch-1"})), 2);
        assert!(reports.started_with_a_launch_key("real-session-id") && !reports.started_with_a_launch_key("other"));
        assert!(reports.is_node("real-session-id") && !reports.is_node("stranger"));
    }

    const HOUR: Millis = 60 * 60 * 1000;

    #[test]
    fn a_quiet_turn_or_a_quiet_call_works_for_two_days() {
        let reports = Reports::default();
        reports.apply(report(json!({"session_id": "s", "event": "session.start", "version": "test"})), 0);
        reports.apply(report(json!({"session_id": "s", "event": "turn.start", "turn_id": "t"})), 1);
        let session = || reports.session("s").unwrap();
        assert_eq!(session().activity(), Activity::Working, "a turn with nothing reported for two days still runs");
        reports.apply(report(json!({"session_id": "s", "event": "tool.start", "tool": "mcp__x__deploy", "tool_use_id": "u"})), 2);
        assert_eq!(session().activity(), Activity::Working, "a call runs until it, its timeout or Claude ends it");
        reports.apply(report(json!({"session_id": "s", "event": "tool.end", "tool_use_id": "u"})), 48 * HOUR);
        reports.apply(report(json!({"session_id": "s", "event": "turn.complete", "turn_id": "t", "answer": "Done."})), 48 * HOUR + 1);
        assert_eq!(session().activity(), Activity::Idle);
    }

    /// The user's rule, 15 October: what a node does (working or idle) and whether its own work is
    /// over follow from what the mod reported, in their order, never from how long any of it has
    /// run. The same 256 generated histories on a clock that moves a millisecond a fact and
    /// on one that moves up to two days give the same answers.
    #[test]
    fn the_same_facts_on_any_clock_give_the_same_states() {
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = move |below: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % below
        };
        let ids = ["b1", "b2", "sub", "w1", "m1"];
        let kind = |id: &str| match id {
            "b1" | "b2" => ("shell", "command"),
            "sub" => ("subagent", "description"),
            "w1" => ("workflow", "name"),
            _ => ("monitor", "description"),
        };
        for run in 0..256 {
            let facts: Vec<Value> = (0..1 + next(40)).map(|_| {
                let id = ids[next(ids.len() as u64) as usize];
                match next(10) {
                    0 => {
                        let listed: Vec<Value> = ids.iter().filter(|_| next(2) == 0).map(|id| {
                            let (kind, field) = kind(id);
                            json!({"id": id, "type": kind, field: format!("{id} work")})
                        }).collect();
                        json!({"event": "background", "tasks": listed})
                    }
                    1 => json!({"event": "shell.start", "id": id, "command": "sleep 99999"}),
                    2 => json!({"event": "subagent.start", "id": id, "description": "explore"}),
                    3 => json!({"event": "subagent.end", "id": id}),
                    4 => json!({"event": "workflow.start", "id": id, "name": "review"}),
                    5 => json!({"event": "session.end"}),
                    6 => json!({"event": "turn.start"}),
                    7 => json!({"event": "turn.complete", "answer": "Done."}),
                    8 => {
                        let tool = ["Bash", "Read"][next(2) as usize];
                        json!({"event": "tool.start", "tool": tool, "tool_use_id": id})
                    }
                    _ => json!({"event": "tool.end", "tool_use_id": id}),
                }
            }).collect();
            let gaps: Vec<Millis> = (0..facts.len()).map(|_| 1 + next(48 * HOUR as u64) as Millis).collect();
            let (fast, slow) = (Reports::default(), Reports::default());
            let (mut fast_now, mut slow_now) = (0, 0);
            for (reports, now) in [(&fast, fast_now), (&slow, slow_now)] {
                reports.apply(report(json!({"session_id": "s", "event": "session.start", "version": "test"})), now);
            }
            for (fact, gap) in facts.iter().zip(&gaps) {
                fast_now += 1;
                slow_now += gap;
                for (reports, now) in [(&fast, fast_now), (&slow, slow_now)] {
                    let mut fact = fact.clone();
                    fact["session_id"] = json!("s");
                    reports.apply(report(fact), now);
                }
                let said = |reports: &Reports| {
                    let session = reports.session("s").unwrap();
                    let items: Vec<(String, alondra_core::BackgroundKind)> = session.background.iter()
                        .map(|(id, item)| (id.clone(), item.kind)).collect();
                    let ended: Vec<(String, RunOutcome)> = session.work.ended_tasks.iter().map(|task| (task.item.label.clone(), task.end.outcome)).collect();
                    (session.activity(), session.work_gone(), items, ended)
                };
                assert_eq!(said(&fast), said(&slow), "run {run}, after {fact}");
            }
        }
    }
}
