use super::*;
use serde_json::json;

fn connection() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("PRAGMA foreign_keys=ON; CREATE TABLE tasks(id TEXT PRIMARY KEY); INSERT INTO tasks VALUES('task');").unwrap();
    conn.execute_batch(super::super::MODEL_METRICS).unwrap();
    conn
}

fn ended(conn: &Connection, input: &str, model: &str, usage: Value) {
    let message = json!({"method":"alondra/promptEnded","params":{"sessionId":"native","inputId":input,"turnId":"alondra:1","stopReason":"end_turn","model":model,"usage":usage}});
    stage(conn, "task", &message, 100).unwrap();
}

fn usage(input: i64, output: i64, read: i64, total: i64) -> Value {
    json!({"inputTokens":input,"outputTokens":output,"cachedReadTokens":read,"totalTokens":total})
}

fn rows(conn: &Connection) -> Vec<(String, i64, i64, i64)> {
    let mut query = conn.prepare("SELECT model,input,output,cache_read FROM usage_sessions ORDER BY model").unwrap();
    query.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap().collect::<Result<_, _>>().unwrap()
}

// spec: antigravity-turns/token-spend/each-turn-adds [unit]
#[test]
fn the_tokens_of_each_turn_are_added_to_the_task() {
    let conn = connection();
    ended(&conn, "first", "gemini-4-neon", usage(17335, 40, 0, 17375));
    ended(&conn, "second", "gemini-4-neon", usage(2184, 75, 15278, 17537));
    assert_eq!(rows(&conn), [("antigravity/gemini-4-neon".to_owned(), 19519, 115, 15278)]);
}

// spec: antigravity-turns/token-spend/thinking-counts-once [unit]
#[test]
fn thinking_tokens_count_once_as_output() {
    for output in [75, 15] {
        let counted = Counted::parse(&json!({"inputTokens":1000,"outputTokens":output,"thoughtTokens":60,"totalTokens":1075})).unwrap();
        assert_eq!(counted.output, 75, "with {output} of output");
    }
}

// spec: antigravity-turns/token-spend/each-model-apart [unit]
#[test]
fn a_task_that_changes_model_keeps_each_ones_tokens() {
    let conn = connection();
    ended(&conn, "first", "gemini-4-neon", usage(10, 1, 0, 11));
    ended(&conn, "second", "claude-opus-5-6", usage(20, 2, 0, 22));
    assert_eq!(rows(&conn), [("antigravity/claude-opus-5-6".to_owned(), 20, 2, 0), ("antigravity/gemini-4-neon".to_owned(), 10, 1, 0)]);
}

// spec: antigravity-turns/token-spend/read-twice-counts-once [unit]
#[test]
fn a_turn_read_again_after_a_restart_counts_once() {
    let conn = connection();
    ended(&conn, "first", "gemini-4-neon", usage(10, 1, 0, 11));
    ended(&conn, "first", "gemini-4-neon", usage(10, 1, 0, 11));
    assert_eq!(rows(&conn), [("antigravity/gemini-4-neon".to_owned(), 10, 1, 0)]);
}

// spec: antigravity-turns/token-spend/nothing-said [unit]
#[test]
fn a_turn_with_no_usable_count_adds_nothing() {
    let conn = connection();
    ended(&conn, "none", "gemini-4-neon", Value::Null);
    ended(&conn, "negative", "gemini-4-neon", json!({"inputTokens":-5,"outputTokens":1}));
    ended(&conn, "text", "gemini-4-neon", json!({"inputTokens":"many","outputTokens":1}));
    assert_eq!(rows(&conn), []);
}
