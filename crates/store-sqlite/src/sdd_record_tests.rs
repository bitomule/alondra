use super::*;
use alondra_core::metrics::sdd::SddRecord;
use serde_json::json;

const HOUR: i64 = 60 * 60 * 1_000;
const DAY: i64 = 24 * HOUR;

struct Db(Connection);

impl Db {
    fn new() -> Self {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE tasks(id TEXT PRIMARY KEY, state TEXT NOT NULL); CREATE TABLE requests(id TEXT PRIMARY KEY); INSERT INTO requests VALUES('r');
             CREATE TABLE command_audit(revision INTEGER PRIMARY KEY, at INTEGER NOT NULL);
             CREATE TABLE task_history(revision INTEGER NOT NULL, task_id TEXT NOT NULL, state TEXT NOT NULL, PRIMARY KEY(revision,task_id));
             CREATE TABLE interactions(id TEXT PRIMARY KEY, task_id TEXT NOT NULL);
             CREATE TABLE delivery_feedback(interaction_id TEXT NOT NULL, user_id TEXT NOT NULL, instruction TEXT NOT NULL);
             CREATE TABLE task_specs(task_id TEXT PRIMARY KEY, specs TEXT NOT NULL);
             CREATE TABLE task_stages(task_id TEXT PRIMARY KEY, stages TEXT NOT NULL);
             CREATE TABLE task_validations(task_id TEXT PRIMARY KEY, validation TEXT NOT NULL);",
        ).unwrap();
        c.execute_batch(include_str!("model_metrics.sql")).unwrap();
        c.execute_batch(SCHEMA).unwrap();
        Self(c)
    }

    /// A task that went through `states`, each entered `(hours)` after the one before, starting at `start`.
    fn task(&self, id: &str, start: i64, states: &[(&str, i64)]) {
        let mut at = start;
        for (state, after) in states {
            at += after * HOUR;
            let revision: i64 = self.0.query_row("SELECT COALESCE(max(revision),0)+1 FROM command_audit", [], |row| row.get(0)).unwrap();
            self.0.execute("INSERT INTO command_audit(revision,at) VALUES(?1,?2)", params![revision, at]).unwrap();
            self.0.execute("INSERT INTO task_history(revision,task_id,state) VALUES(?1,?2,?3)", params![revision, id, state]).unwrap();
            self.0.execute("INSERT INTO tasks(id,state) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET state=excluded.state", params![id, state]).unwrap();
        }
    }

    fn done(&self, id: &str) {
        self.task(id, 10 * HOUR, &[("not_started", 0), ("running", 0), ("for_your_review", 2), ("done", 1)]);
    }

    fn specs(&self, id: &str, value: serde_json::Value) {
        self.0.execute("INSERT OR REPLACE INTO task_specs VALUES(?1,?2)", params![id, value.to_string()]).unwrap();
    }

    fn approved(&self, id: &str, level: &str) {
        self.specs(id, json!({"approved": {"card": "c", "revision": 1, "level": level, "mode": "committed", "files": {}}}));
    }

    fn stages(&self, id: &str, staged: bool, runs: &[(&str, &str, &str)]) {
        let runs: Vec<_> = runs.iter().enumerate().map(|(n, (agent, role, model))| {
            json!({"generation": n + 1, "agent": agent, "role": role, "model": {"model": model, "chosen_by": "orchestrator"}})
        }).collect();
        self.0.execute("INSERT OR REPLACE INTO task_stages VALUES(?1,?2)", params![id, json!({"staged": staged, "runs": runs}).to_string()]).unwrap();
    }

    fn spent(&self, id: &str, agent: &str, model: &str, cost: Option<i64>) {
        self.0.execute(
            "INSERT INTO usage_sessions(session_id,model,provider,task_id,role,cost_micros,input,output,cache_read,cache_write,first_at,last_at) VALUES(?1,?2,'claude',?3,'node',?4,10,20,30,40,0,0)",
            params![agent, model, id, cost],
        ).unwrap();
    }

    fn feedback(&self, id: &str, interaction: &str, user: &str) {
        self.0.execute("INSERT OR IGNORE INTO interactions VALUES(?1,?2)", params![interaction, id]).unwrap();
        self.0.execute("INSERT INTO delivery_feedback VALUES(?1,?2,'changes')", params![interaction, user]).unwrap();
    }

    fn record(&self, id: &str) -> SddRecord {
        write(&self.0, id).unwrap();
        read_all(&self.0).unwrap().into_iter().find(|record| record.task_id == id).unwrap()
    }
}

// spec: sdd-record/task-record/spec-level [unit]
#[test]
fn the_record_says_the_specs_a_task_ended_with() {
    let db = Db::new();
    db.done("plain");
    db.done("proposed");
    db.specs("proposed", json!({"draft": null}));
    assert_eq!(db.record("plain").specs, SpecsLevel::NoSpecs);
    assert_eq!(db.record("proposed").specs, SpecsLevel::NoSpecs);
    for (level, expected) in [("none", SpecsLevel::None), ("light", SpecsLevel::Light), ("full", SpecsLevel::Full)] {
        db.done(level);
        db.approved(level, level);
        assert_eq!(db.record(level).specs, expected);
    }
}

// spec: sdd-record/task-record/times [unit]
#[test]
fn the_record_keeps_the_times_to_the_first_delivery_and_to_the_end() {
    let db = Db::new();
    let (first, done) = (12 * HOUR + HOUR / 2, 13 * HOUR + HOUR / 4);
    db.task("t", 10 * HOUR, &[("not_started", 0), ("running", 0), ("for_your_review", 0), ("running", 0), ("for_your_review", 0), ("done", 0)]);
    for (revision, at) in [(3, first), (4, first + HOUR / 4), (5, 13 * HOUR), (6, done)] {
        db.0.execute("UPDATE command_audit SET at=?1 WHERE revision=?2", params![at, revision]).unwrap();
    }
    let record = db.record("t");
    assert_eq!((record.created_at, record.first_delivery_at, record.done_at), (10 * HOUR, Some(first), done));
    assert_eq!((record.minutes_to_delivery, record.minutes_to_done), (Some(150), 195));
}

// spec: sdd-record/task-record/never-delivered [unit]
#[test]
fn a_task_cancelled_before_any_delivery_has_no_delivery_time() {
    let db = Db::new();
    db.task("t", 10 * HOUR, &[("not_started", 0), ("running", 0), ("cancelled", 1)]);
    let record = db.record("t");
    assert_eq!(record.outcome, "cancelled");
    assert_eq!((record.first_delivery_at, record.minutes_to_delivery), (None, None));
}

fn round(number: u32, state: &str, items: &[&str]) -> serde_json::Value {
    let items: Vec<_> = items.iter().enumerate().map(|(n, item)| json!({"subject": format!("s{n}"), "kind": "suite", "inputs": "x", "state": item})).collect();
    json!({"number": number, "head": "h", "implemented": "h", "items": items, "state": state})
}

// spec: sdd-record/task-record/validation-and-caught [unit]
#[test]
fn the_record_counts_validation_rounds_and_what_they_caught_before_the_first_delivery() {
    let db = Db::new();
    db.done("t");
    let rounds = json!({"rounds": [round(1, "failed", &["unmet", "unmet", "met"]), round(2, "delivered", &["met", "met", "met"]), round(3, "failed", &["unmet"])]});
    db.0.execute("INSERT INTO task_validations VALUES('t',?1)", [rounds.to_string()]).unwrap();
    let record = db.record("t");
    assert_eq!((record.validation_rounds, record.unmet_before_delivery), (3, 2));
}

// spec: sdd-record/task-record/amendments-and-rejections [unit]
#[test]
fn the_record_counts_spec_changes_and_sent_back_deliveries() {
    let db = Db::new();
    db.done("t");
    db.specs("t", json!({"amendments": [{"id": "a", "reason": "r", "state": "approved"}, {"id": "b", "reason": "r", "state": "rejected"}]}));
    db.feedback("t", "delivery-1", "user-1");
    db.feedback("t", "delivery-1", Feedback::ALONDRA);
    let record = db.record("t");
    assert_eq!((record.amendments_requested, record.amendments_approved, record.delivery_rejections, record.reviewer_changes), (2, 1, 1, 1));
}

// spec: sdd-record/task-record/reopened-updates [unit]
#[test]
fn a_task_reopened_after_it_ended_gets_its_record_updated_when_it_ends_again() {
    let db = Db::new();
    db.done("t");
    let first = db.record("t");
    assert_eq!(first.reopened, 0);
    db.task("t", first.done_at, &[("running", 1), ("done", 2)]);
    let second = db.record("t");
    assert_eq!((second.reopened, second.done_at), (1, first.done_at + 3 * HOUR));
    assert_eq!(read_all(&db.0).unwrap().len(), 1);
}

// spec: sdd-record/task-record/written-once [unit]
#[test]
fn writing_the_record_of_the_same_ending_twice_leaves_one_record() {
    let db = Db::new();
    db.done("t");
    db.approved("t", "full");
    db.stages("t", true, &[("a1", "implementer", "sonnet")]);
    db.spent("t", "a1", "claude-sonnet-5-5", Some(1_000_000));
    let once = db.record("t");
    assert_eq!(write_pending(&db.0, 10).unwrap(), 0, "its history has not moved on");
    let twice = db.record("t");
    assert_eq!((read_all(&db.0).unwrap().len(), once), (1, twice));
}

// spec: sdd-record/task-record/kept-after-metrics-prune [unit]
#[test]
fn the_record_outlives_the_pruning_of_the_other_metrics() {
    let db = Db::new();
    db.task("t", 0, &[("not_started", 0), ("running", 0), ("for_your_review", 1), ("done", 1)]);
    db.approved("t", "full");
    db.stages("t", true, &[("a1", "implementer", "sonnet")]);
    db.spent("t", "a1", "claude-sonnet-5-5", Some(2_000_000));
    let before = db.record("t");
    db.0.execute(
        "INSERT INTO task_model_usage SELECT task_id,model,provider,cost_micros,input,output,cache_read,cache_write FROM usage_sessions",
        [],
    ).unwrap();
    db.0.execute(
        "INSERT INTO task_metrics(task_id,outcome,finished_at,clean,change_rounds,reviewer_rounds,interventions,reopened,relaunched,work_ms,waiting_user_ms,queued_ms,blocked_ms,measured,sessions,steps,subagent_steps,looks,polls,pr_merged,folded_revision)
         VALUES('t','done',?1,1,0,0,0,0,0,0,0,0,0,1,1,0,0,0,0,0,1)",
        [2 * HOUR],
    ).unwrap();
    let tx = db.0.unchecked_transaction().unwrap();
    assert_eq!(super::super::metrics_fold::tasks_into_weeks(&tx, 120 * DAY, 100).unwrap(), 1);
    tx.commit().unwrap();
    db.0.execute("UPDATE usage_sessions SET folded=1", []).unwrap();
    let tx = db.0.unchecked_transaction().unwrap();
    super::super::metrics_fold::samples_of_folded_tasks(&tx, 120 * DAY, 100).unwrap();
    tx.commit().unwrap();
    assert_eq!(db.0.query_row("SELECT count(*) FROM task_metrics", [], |row| row.get::<_, i64>(0)).unwrap(), 0);
    assert_eq!(read_all(&db.0).unwrap(), vec![before]);
}

// spec: sdd-record/task-record/backfill [unit]
#[test]
fn tasks_that_ended_before_the_record_existed_get_one_from_what_is_still_stored() {
    let db = Db::new();
    db.task("recent", 0, &[("not_started", 0), ("running", 0), ("for_your_review", 1), ("done", 1)]);
    db.approved("recent", "light");
    db.stages("recent", true, &[("a1", "implementer", "sonnet")]);
    db.spent("recent", "a1", "claude-sonnet-5-5", Some(1_500_000));
    db.task("old", 0, &[("not_started", 0), ("running", 0), ("for_your_review", 1), ("done", 1)]);
    db.stages("old", true, &[("a2", "implementer", "opus")]);
    db.0.execute("INSERT INTO task_model_usage VALUES('old','claude-opus-5-5','claude',3000000,1,2,3,4)", []).unwrap();
    assert_eq!(write_pending(&db.0, 10).unwrap(), 2);
    let records = read_all(&db.0).unwrap();
    let find = |id: &str| records.iter().find(|record| record.task_id == id).unwrap();
    assert_eq!(find("recent").stages[0].cost_micros, Some(1_500_000));
    let old = find("old");
    assert_eq!((old.cost_micros, old.cost_by_model.clone()), (Some(3_000_000), vec![ModelCost { model: "opus".into(), cost_micros: Some(3_000_000) }]));
    assert_eq!(old.stages[0].cost_micros, None);
}

// spec: sdd-record/stage-costs/one-entry-per-role [unit]
#[test]
fn a_task_in_stages_has_one_entry_per_role() {
    let db = Db::new();
    db.done("t");
    db.stages("t", true, &[("a1", "author", "opus"), ("i1", "implementer", "sonnet"), ("i2", "implementer", "sonnet"), ("v1", "validator", "sonnet")]);
    db.spent("t", "a1", "claude-opus-5-5", Some(3_000_000));
    db.spent("t", "i1", "claude-sonnet-5-5", Some(1_200_000));
    db.spent("t", "i2", "claude-sonnet-5-5", Some(800_000));
    db.spent("t", "v1", "claude-sonnet-5-5", Some(400_000));
    db.0.execute("INSERT INTO model_decisions(task_id,request_id,agent_id,at,kind,model,effort,chosen_by,title) VALUES('t','r','i1',0,'launch','claude/sonnet','medium','orchestrator','x')", []).unwrap();
    let record = db.record("t");
    assert_eq!(record.stages.iter().map(|stage| stage.role.as_str()).collect::<Vec<_>>(), ["author", "implementer", "validator"]);
    let implementer = &record.stages[1];
    assert_eq!((implementer.model.as_deref(), implementer.effort.as_deref(), implementer.runs, implementer.cost_micros), (Some("sonnet"), Some("medium"), 2, Some(2_000_000)));
    assert_eq!(record.cost_micros, Some(record.stages.iter().filter_map(|stage| stage.cost_micros).sum()));
}

// spec: sdd-record/stage-costs/single-role [unit]
#[test]
fn a_task_without_stages_has_one_entry() {
    let db = Db::new();
    db.done("t");
    db.spent("t", "n1", "claude-opus-5-5", Some(1_000_000));
    let record = db.record("t");
    assert_eq!(record.stages.len(), 1);
    assert_eq!((record.stages[0].role.as_str(), record.stages[0].model.as_deref()), ("single", Some("opus")));
}

// spec: sdd-record/stage-costs/same-model-stays-apart [unit]
#[test]
fn two_roles_on_the_same_model_keep_their_own_figures() {
    let db = Db::new();
    db.done("t");
    db.stages("t", true, &[("i1", "implementer", "sonnet"), ("v1", "validator", "sonnet")]);
    db.spent("t", "i1", "claude-sonnet-5-5", Some(2_000_000));
    db.spent("t", "v1", "claude-sonnet-5-5", Some(400_000));
    let record = db.record("t");
    assert_eq!((record.stages[0].cost_micros, record.stages[1].cost_micros), (Some(2_000_000), Some(400_000)));
}

// spec: sdd-record/stage-costs/mixed-models-in-a-role [unit]
#[test]
fn a_role_that_ran_on_two_models_says_so() {
    let db = Db::new();
    db.done("t");
    db.stages("t", true, &[("i1", "implementer", "sonnet"), ("i2", "implementer", "opus")]);
    db.spent("t", "i1", "claude-sonnet-5-5", Some(1_000_000));
    db.spent("t", "i2", "claude-opus-5-5", Some(4_000_000));
    let stage = &db.record("t").stages[0];
    assert_eq!(stage.model.as_deref(), Some("mixed"));
    assert_eq!(stage.models, vec![
        ModelCost { model: "opus".into(), cost_micros: Some(4_000_000) },
        ModelCost { model: "sonnet".into(), cost_micros: Some(1_000_000) },
    ]);
}

// spec: sdd-record/stage-costs/tokens [unit]
#[test]
fn each_entry_keeps_the_four_kinds_of_tokens() {
    let db = Db::new();
    db.done("t");
    db.stages("t", true, &[("i1", "implementer", "sonnet")]);
    db.spent("t", "i1", "claude-sonnet-5-5", Some(1));
    let json = serde_json::to_value(db.record("t")).unwrap();
    assert_eq!(json["stages"][0]["tokens"], json!({"input": 10, "output": 20, "cache_read": 30, "cache_write": 40}));
}

#[test]
fn a_reopened_task_whose_usage_is_gone_keeps_the_costs_it_had() {
    let db = Db::new();
    db.done("t");
    db.stages("t", true, &[("i1", "implementer", "sonnet")]);
    db.spent("t", "i1", "claude-sonnet-5-5", Some(1_000_000));
    let first = db.record("t");
    db.0.execute("DELETE FROM usage_sessions", []).unwrap();
    db.task("t", first.done_at, &[("running", 1), ("done", 1)]);
    let second = db.record("t");
    assert_eq!((second.cost_micros, second.stages), (first.cost_micros, first.stages));
}

const BOUNDARY: &str = include_str!("../../../specs/sdd-record/boundary.toml");

// spec: sdd-record/boundary/depends-on-no-component [unit]
#[test]
fn the_record_of_spec_driven_work_depends_on_no_other_component() {
    let listed: Vec<&str> = BOUNDARY.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, ["[]"]);
}

#[test]
fn a_cost_that_is_partly_unknown_is_left_empty_not_summed() {
    let db = Db::new();
    db.done("t");
    db.stages("t", true, &[("i1", "implementer", "sonnet")]);
    db.spent("t", "i1", "claude-sonnet-5-5", Some(1_000_000));
    db.0.execute("INSERT INTO usage_sessions(session_id,model,provider,task_id,role,cost_micros,input,output,cache_read,cache_write,first_at,last_at) VALUES('i1','gpt-5','codex','t','node',NULL,1,1,1,1,0,0)", []).unwrap();
    let record = db.record("t");
    assert_eq!((record.cost_micros, record.stages[0].cost_micros), (None, None));
    assert_eq!(record.cost_by_model.iter().map(|model| (model.model.as_str(), model.cost_micros)).collect::<Vec<_>>(), [("gpt-5", None), ("sonnet", Some(1_000_000))]);
}

#[test]
fn a_task_without_stages_and_without_usage_keeps_its_single_entry_with_no_cost() {
    let db = Db::new();
    db.done("t");
    db.0.execute("INSERT INTO task_model_usage VALUES('t','claude-opus-5-5','claude',3000000,1,2,3,4)", []).unwrap();
    let record = db.record("t");
    assert_eq!((record.stages.len(), record.stages[0].role.as_str(), record.stages[0].model.as_deref(), record.stages[0].cost_micros), (1, "single", Some("opus"), None));
}

#[test]
fn a_task_reopened_after_some_of_its_usage_was_pruned_does_not_keep_a_partial_cost() {
    let db = Db::new();
    db.done("t");
    db.stages("t", true, &[("i1", "implementer", "sonnet"), ("i2", "implementer", "sonnet")]);
    db.spent("t", "i1", "claude-sonnet-5-5", Some(1_000_000));
    assert_eq!(db.record("t").cost_micros, Some(1_000_000));
    db.0.execute("DELETE FROM usage_sessions", []).unwrap();
    db.spent("t", "i2", "claude-sonnet-5-5", Some(500_000));
    db.task("t", 20 * HOUR, &[("running", 1), ("done", 1)]);
    let record = db.record("t");
    assert_eq!((record.cost_micros, record.stages[0].cost_micros), (None, None));
}

// spec: sdd-record/implementer-trial/alternates [unit]
// spec: sdd-record/implementer-trial/returns-keep-the-model [unit]
#[test]
fn the_record_names_the_model_of_the_trial_arm_the_task_took() {
    let db = Db::new();
    for (id, model) in [("t1", Some("model-a")), ("t2", Some("model-b")), ("out", None)] {
        db.done(id);
        db.approved(id, "full");
        let mut stages = json!({"staged": true, "runs": [{"generation": 1, "agent": format!("{id}-i"), "role": "implementer", "model": {"model": model.unwrap_or("model-c"), "chosen_by": "orchestrator"}}]});
        if let Some(model) = model {
            stages["trial_arm"] = json!({"provider": "claude", "model": model, "reasoning_effort": "high"});
        }
        db.0.execute("INSERT OR REPLACE INTO task_stages VALUES(?1,?2)", params![id, stages.to_string()]).unwrap();
    }
    assert_eq!(db.record("t1").trial_arm.as_deref(), Some("model-a"));
    assert_eq!(db.record("t2").trial_arm.as_deref(), Some("model-b"));
    assert_eq!(db.record("out").trial_arm, None);
}

// spec: sdd-record/implementer-trial/kept-across-restarts [unit]
#[test]
fn the_trial_and_its_count_survive_a_restart() {
    use crate::testing::{Fixture, execute};
    use alondra_core::accounts::Provider;
    use alondra_core::model_selection::{ImplementerTrial, TrialArm};
    let arm = |model: &str| TrialArm { provider: Provider::Claude, model: model.into(), reasoning_effort: "high".into() };
    let trial = ImplementerTrial { tasks: 40, arms: vec![arm("model-a"), arm("model-b")] };
    let fixture = Fixture::new();
    let mut store = crate::DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.load().unwrap().implementer_trial, None, "a database without a trial has none");
    execute(&mut store, &alondra_domain_model::Actor::System, "trial", alondra_domain_model::Command::RecordImplementerTrial { trial: Some(trial.clone()) });
    let mut written = store.load().unwrap().implementer_trial.clone().unwrap();
    written.taken = 7;
    let c = Connection::open(fixture.path()).unwrap();
    write_trial(&c, None, Some(&written)).unwrap();
    drop((store, c));
    let reopened = crate::DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap().load().unwrap();
    let kept = reopened.implementer_trial.clone().expect("the trial is read back");
    assert_eq!((&kept.trial, kept.taken, kept.configured), (&trial, 7, true));
    assert_eq!(kept.next_arm().map(|arm| arm.model.as_str()), Some("model-b"));
}
