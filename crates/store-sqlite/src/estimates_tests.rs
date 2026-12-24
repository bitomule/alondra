use super::*;
use alondra_core::model_prices::Estimate;
use rusqlite::params;

fn connection() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE tasks(id TEXT PRIMARY KEY, state TEXT NOT NULL);").unwrap();
    conn.execute_batch(super::super::MODEL_METRICS).unwrap();
    add_estimate_columns(&conn).unwrap();
    conn
}

fn sol(input: f64) -> impl Fn(Provider, &str) -> Option<Price> {
    move |provider, model| (provider == Provider::Codex && model == "gpt-6.1-sol")
        .then_some(Price { input, output: 10.0, cache_read: Some(0.10), cache_write: Some(2.50) })
}

fn task(conn: &Connection, id: &str, state: &str) {
    conn.execute("INSERT INTO tasks(id,state) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET state=excluded.state", [id, state]).unwrap();
}

fn spent(conn: &Connection, task: &str, model: &str, tokens: [i64; 3]) {
    conn.execute(
        "INSERT INTO usage_sessions(session_id,model,provider,task_id,role,input,output,cache_read,cache_write,first_at,last_at)
         VALUES(?1,?2,'codex',?1,'node',?3,?4,?5,0,1,1)
         ON CONFLICT(session_id,model) DO UPDATE SET input=input+excluded.input",
        params![task, model, tokens[0], tokens[1], tokens[2]],
    ).unwrap();
}

fn folded(conn: &Connection, task: &str) {
    conn.execute(
        "INSERT INTO task_model_usage(task_id,model,provider,input,output,cache_read,cache_write) VALUES(?1,'codex/gpt-6.1-sol','codex',400000,100000,20000000,0)",
        [task],
    ).unwrap();
}

fn cost(conn: &Connection, table: &str, task: &str) -> Option<i64> {
    conn.query_row(&format!("SELECT sum(estimate_micros) FROM {table} WHERE task_id=?1"), [task], |row| row.get(0)).unwrap()
}

// spec: model-catalog/estimated-cost/earlier-tasks [unit]
#[test]
fn codex_tasks_finished_before_get_their_cost_and_keep_their_tokens() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE tasks(id TEXT PRIMARY KEY, state TEXT NOT NULL);").unwrap();
    conn.execute_batch(super::super::MODEL_METRICS).unwrap();
    for index in 0..150 {
        task(&conn, &format!("t{index}"), "done");
        folded(&conn, &format!("t{index}"));
    }
    conn.execute("INSERT INTO task_model_usage(task_id,model,provider,cost_micros,input,output,cache_read,cache_write) VALUES('t0','claude-opus-5-6','claude',1200000,1,2,3,4)", []).unwrap();
    add_estimate_columns(&conn).unwrap();
    add_estimate_columns(&conn).unwrap();
    assert_eq!(fix(&conn, None, &sol(2.0)).unwrap(), 150);
    let (priced, micros): (i64, i64) = conn.query_row("SELECT count(*),sum(estimate_micros) FROM task_model_usage WHERE estimate_micros=3800000", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((priced, micros), (150, 150 * 3_800_000));
    let claude: (i64, Option<i64>, i64) = conn.query_row("SELECT cost_micros,estimate_micros,input+output+cache_read+cache_write FROM task_model_usage WHERE model='claude-opus-5-6'", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
    assert_eq!(claude, (1_200_000, None, 10));
    let tokens: i64 = conn.query_row("SELECT sum(input+output+cache_read) FROM task_model_usage WHERE model='codex/gpt-6.1-sol'", [], |r| r.get(0)).unwrap();
    assert_eq!(tokens, 150 * 20_500_000);
}

// spec: model-catalog/estimated-cost/started-again-halfway [unit]
#[test]
fn a_restart_while_earlier_tasks_are_priced_counts_none_twice() {
    let conn = connection();
    for index in 0..150 {
        task(&conn, &format!("t{index:03}"), "done");
        folded(&conn, &format!("t{index:03}"));
    }
    for index in 0..60 {
        fix(&conn, Some(&format!("t{index:03}")), &sol(2.0)).unwrap();
    }
    assert_eq!(fix(&conn, None, &sol(4.0)).unwrap(), 90);
    assert_eq!((cost(&conn, "task_model_usage", "t000"), cost(&conn, "task_model_usage", "t149")), (Some(3_800_000), Some(4_600_000)));
    assert_eq!(fix(&conn, None, &sol(8.0)).unwrap(), 0);
}

// spec: model-catalog/estimated-cost/fixed-once [unit]
#[test]
fn the_cost_of_a_finished_task_does_not_move_with_the_price() {
    let conn = connection();
    task(&conn, "t", "done");
    spent(&conn, "t", "codex/gpt-6.1-sol", [400_000, 100_000, 20_000_000]);
    fix(&conn, Some("t"), &sol(2.0)).unwrap();
    for price in [&sol(20.0) as Pricer<'_>, &|_, _| None] {
        fix(&conn, None, price).unwrap();
        assert_eq!(of_task(&conn, "t", price).unwrap().1, Estimate { micros: Some(3_800_000), unpriced_tokens: 0 });
    }
}

// spec: model-catalog/estimated-cost/while-it-runs [unit]
#[test]
fn a_running_task_shows_what_it_has_cost_so_far() {
    let conn = connection();
    task(&conn, "t", "in_progress");
    spent(&conn, "t", "codex/gpt-6.1-sol", [500_000, 0, 0]);
    assert_eq!(fix(&conn, None, &sol(2.0)).unwrap(), 0);
    spent(&conn, "t", "codex/gpt-6.1-sol", [500_000, 0, 0]);
    assert_eq!(of_task(&conn, "t", &sol(2.0)).unwrap().1.micros, Some(2_000_000));
    task(&conn, "t", "done");
    fix(&conn, Some("t"), &sol(3.0)).unwrap();
    assert_eq!(of_task(&conn, "t", &sol(5.0)).unwrap().1.micros, Some(3_000_000));
}

// spec: model-catalog/estimated-cost/worked-on-again [unit]
#[test]
fn a_task_worked_on_again_prices_only_what_is_new() {
    let conn = connection();
    task(&conn, "t", "done");
    spent(&conn, "t", "codex/gpt-6.1-sol", [1_000_000, 0, 0]);
    fix(&conn, Some("t"), &sol(2.0)).unwrap();
    task(&conn, "t", "in_progress");
    spent(&conn, "t", "codex/gpt-6.1-sol", [1_000_000, 0, 0]);
    task(&conn, "t", "done");
    fix(&conn, Some("t"), &sol(4.0)).unwrap();
    assert_eq!(cost(&conn, "usage_sessions", "t"), Some(6_000_000));
}

// spec: model-catalog/estimated-cost/first-price-later [unit]
#[test]
fn a_task_with_no_price_gets_its_cost_with_the_first_one() {
    let conn = connection();
    task(&conn, "t", "done");
    spent(&conn, "t", "codex/gpt-6.1-sol", [1_000_000, 0, 0]);
    fix(&conn, Some("t"), &|_, _| None).unwrap();
    assert_eq!(of_task(&conn, "t", &|_, _| None).unwrap().1, Estimate { micros: None, unpriced_tokens: 1_000_000 });
    fix(&conn, None, &sol(3.0)).unwrap();
    fix(&conn, None, &sol(5.0)).unwrap();
    assert_eq!(cost(&conn, "usage_sessions", "t"), Some(3_000_000));
}

// spec: model-catalog/estimated-cost/no-price-after-90-days [unit]
#[test]
fn a_task_added_up_into_its_week_keeps_no_price() {
    let fixture = crate::testing::Fixture::new();
    let mut store = crate::DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    store.conn.execute(
        "INSERT INTO task_metrics(task_id,project,outcome,finished_at,clean,change_rounds,reviewer_rounds,interventions,reopened,relaunched,work_ms,waiting_user_ms,queued_ms,blocked_ms,measured,sessions,steps,subagent_steps,looks,polls,pr_merged,folded_revision)
         VALUES('t','p','done',?1,1,0,0,0,0,0,0,0,0,0,1,1,0,0,0,0,0,1)",
        params![109 * DAY],
    ).unwrap();
    folded(&store.conn, "t");
    let tx = store.conn.transaction().unwrap();
    assert_eq!(super::super::metrics_fold::tasks_into_weeks(&tx, 200 * DAY, 100).unwrap(), 1);
    tx.commit().unwrap();
    let before = report_of(&store);
    assert_eq!(store.fix_estimates(&sol(2.0)).unwrap(), 0);
    let after = report_of(&store);
    assert_eq!((after.figures.sums.cost_micros, after.figures.sums.costed, after.estimated_cost_micros), (before.figures.sums.cost_micros, 0, 0));
    assert_eq!(after.figures.sums.tokens.total(), 20_500_000);
}

#[test]
fn the_days_of_the_orchestrator_are_estimated_and_those_of_ended_tasks_are_not() {
    let conn = connection();
    for (role, costed) in [("orchestrator", 0), ("node", 0), ("unattributed", 1)] {
        conn.execute("INSERT INTO usage_days(day,provider,model,role,cost_micros,costed,input,output,cache_read,cache_write,sessions) VALUES('2026-12-01','codex','gpt-6.1-sol',?1,0,?2,1000000,0,0,0,1)", params![role, costed]).unwrap();
    }
    assert_eq!(fix(&conn, None, &sol(2.0)).unwrap(), 1);
    let estimated: (String, i64) = conn.query_row("SELECT role,estimate_micros FROM usage_days WHERE estimate_micros IS NOT NULL", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(estimated, ("orchestrator".to_owned(), 2_000_000));
}

fn claude_session(conn: &Connection, id: &str, cost_micros: Option<i64>) {
    conn.execute(
        "INSERT INTO usage_sessions(session_id,model,provider,task_id,role,cost_micros,input,output,cache_read,cache_write,first_at,last_at)
         VALUES(?1,'claude-nova-9','claude',?1,'node',?2,1000000,0,0,0,1,1)",
        params![id, cost_micros],
    ).unwrap();
}

fn nova(input: f64) -> impl Fn(Provider, &str) -> Option<Price> {
    move |_, _| Some(Price { input, output: 20.0, cache_read: None, cache_write: None })
}

// spec: model-catalog/estimated-cost/claude-code-says-it [unit]
#[test]
fn the_cost_claude_code_gives_is_kept() {
    let conn = connection();
    task(&conn, "t", "done");
    claude_session(&conn, "t", Some(1_200_000));
    assert_eq!(fix(&conn, None, &nova(40.0)).unwrap(), 0);
    assert_eq!(of_task(&conn, "t", &nova(40.0)).unwrap().1, Estimate::default());
}

// spec: model-catalog/estimated-cost/claude-code-does-not-say-it [unit]
#[test]
fn a_claude_session_with_no_cost_is_estimated() {
    let conn = connection();
    task(&conn, "t", "done");
    claude_session(&conn, "t", None);
    fix(&conn, None, &nova(4.0)).unwrap();
    assert_eq!(of_task(&conn, "t", &nova(40.0)).unwrap().1, Estimate { micros: Some(4_000_000), unpriced_tokens: 0 });
}

const DAY: i64 = 86_400_000;

fn report_of(store: &crate::DomainStore) -> alondra_core::metrics::report::MetricsReport {
    let query = alondra_core::metrics::report::Query::parse("period=all&compare=none").unwrap();
    alondra_core::metrics::report::report(&store.metrics_inputs(200 * DAY).unwrap(), &query)
}

// spec: metrics-report/estimated-costs/orchestrator-on-codex [unit]
#[test]
fn what_the_orchestrator_spent_on_codex_is_in_the_total() {
    let fixture = crate::testing::Fixture::new();
    let mut store = crate::DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    store.conn.execute(
        "INSERT INTO usage_days(day,provider,model,role,cost_micros,costed,input,output,cache_read,cache_write,sessions)
         VALUES('1970-07-18','codex','gpt-6.1-sol','orchestrator',0,0,1000000,0,0,0,1)",
        [],
    ).unwrap();
    store.fix_estimates(&sol(2.0)).unwrap();
    let report = report_of(&store);
    assert_eq!((report.figures.unattributed.cost_micros, report.estimated_cost_micros), (2_000_000, 2_000_000));
}

// spec: metrics-report/estimated-costs/kept-by-week [unit]
#[test]
fn the_estimated_part_survives_the_weeks() {
    let fixture = crate::testing::Fixture::new();
    let mut store = crate::DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    for (task, project, cost, estimate) in [("saved", "earlier", Some(5_000_000), None), ("t", "later", None, Some(3_000_000i64))] {
        store.conn.execute(
            "INSERT INTO task_metrics(task_id,project,outcome,finished_at,clean,change_rounds,reviewer_rounds,interventions,reopened,relaunched,work_ms,waiting_user_ms,queued_ms,blocked_ms,measured,sessions,steps,subagent_steps,looks,polls,pr_merged,folded_revision)
             VALUES(?1,?2,'done',?3,1,0,0,0,0,0,0,0,0,0,1,1,0,0,0,0,0,1)",
            params![task, project, 109 * DAY],
        ).unwrap();
        store.conn.execute(
            "INSERT INTO task_model_usage(task_id,model,provider,cost_micros,estimate_micros,input,output,cache_read,cache_write)
             VALUES(?1,'codex/gpt-6.1-sol','codex',?2,?3,1,0,0,0)",
            params![task, cost, estimate],
        ).unwrap();
    }
    let tx = store.conn.transaction().unwrap();
    assert_eq!(super::super::metrics_fold::tasks_into_weeks(&tx, 200 * DAY, 100).unwrap(), 2);
    tx.commit().unwrap();
    let report = report_of(&store);
    assert_eq!((report.figures.sums.cost_micros, report.estimated_cost_micros, report.figures.sums.costed), (8_000_000, 3_000_000, 2));
    let earlier = report.by_project.iter().find(|group| group.name == "earlier").unwrap();
    assert_eq!((earlier.figures.sums.cost_micros, earlier.figures.sums.estimated_cost_micros), (5_000_000, 0));
}
