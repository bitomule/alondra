//! What each answered Antigravity prompt says it spent, added once per input to the task's usage
//! under the model the turn ran on.
// implements: antigravity-turns/token-spend
use alondra_core::Millis;
use rusqlite::{Connection, params};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Counted { input: i64, output: i64, read: i64, write: i64 }

impl Counted {
    /// Some versions count the thinking inside the output and others apart: the total tells which.
    fn parse(usage: &Value) -> Option<Self> {
        let optional = |name| match usage.get(name) {
            None | Some(Value::Null) => Some(None),
            Some(value) => value.as_i64().filter(|count| (0..=i64::MAX / 8).contains(count)).map(Some),
        };
        let input = optional("inputTokens")??;
        let output = optional("outputTokens")??;
        let read = optional("cachedReadTokens")?.unwrap_or(0);
        let write = optional("cachedWriteTokens")?.unwrap_or(0);
        let thought = optional("thoughtTokens")?.unwrap_or(0);
        let apart = optional("totalTokens")? == Some(input + output + thought + read + write);
        Some(Self { input, output: if apart { output + thought } else { output }, read, write })
    }
}

pub(super) fn stage(conn: &Connection, task: &str, message: &Value, at: Millis) -> rusqlite::Result<()> {
    if message.get("method").and_then(Value::as_str) != Some("alondra/promptEnded") {
        return Ok(());
    }
    let Some(params) = message.get("params") else { return Ok(()) };
    let text = |name| params.get(name).and_then(Value::as_str).filter(|value| !value.is_empty() && value.len() <= 512);
    let (Some(session), Some(input_id), Some(model)) = (text("sessionId"), text("inputId"), text("model")) else { return Ok(()) };
    let Some(spent) = params.get("usage").and_then(Counted::parse).filter(|c| c.input + c.output + c.read + c.write > 0) else { return Ok(()) };
    let new = conn.execute("INSERT OR IGNORE INTO antigravity_turns(task_id,session_id,input_id) VALUES(?1,?2,?3)", params![task, session, input_id])?;
    if new == 0 {
        return Ok(());
    }
    let session = serde_json::to_string(&("antigravity", session)).expect("string tuple serializes");
    conn.execute(
        "INSERT INTO usage_sessions(session_id,model,provider,task_id,role,cost_micros,input,output,cache_read,cache_write,complete,first_at,last_at)
         VALUES(?1,?2,'antigravity',?3,'node',NULL,?4,?5,?6,?7,0,?8,?8)
         ON CONFLICT(session_id,model) DO UPDATE SET input=input+excluded.input,output=output+excluded.output,
          cache_read=cache_read+excluded.cache_read,cache_write=cache_write+excluded.cache_write,folded=0,last_at=excluded.last_at",
        params![session, format!("antigravity/{model}"), task, spent.input, spent.output, spent.read, spent.write, at],
    )?;
    Ok(())
}

#[cfg(test)]
#[path = "antigravity_metrics_tests.rs"]
mod tests;
