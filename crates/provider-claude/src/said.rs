//! What the owner of a Claude host logs of its Claude: the steps of its session's life.
use serde_json::Value;

/// The log line of what the host's Claude did, for the steps of its life: the session it runs,
/// once per session, every API error it reports, with its own words, and the end of each of its
/// turns. Everything else it says is not logged.
pub(crate) fn said(message: &Value, session: &mut Option<String>) -> Option<String> {
    match (message["type"].as_str(), message["subtype"].as_str()) {
        (Some("system"), Some("init")) => {
            let id = message["session_id"].as_str()?;
            if session.as_deref() == Some(id) {
                return None;
            }
            *session = Some(id.to_owned());
            Some(format!("the SDK host's Claude runs session {id} with {}", message["model"].as_str().unwrap_or("its default model")))
        }
        (Some("result"), subtype) => Some(match message["is_error"].as_bool() {
            Some(true) => format!("a turn of the SDK host's Claude failed ({}, {}{}){}", subtype.unwrap_or("no subtype"), message["terminal_reason"].as_str().unwrap_or("no reason given"),
                status_of(message), said_text(message["result"].as_str())),
            _ => format!("a turn of the SDK host's Claude ended ({})", message["terminal_reason"].as_str().or(subtype).unwrap_or("completed")),
        }),
        (Some("assistant"), _) => {
            let error = message["error"].as_str()?;
            let detail = message["api_error"].as_str().map_or_else(String::new, |detail| format!(", {detail}"));
            let text = message.pointer("/message/content").and_then(Value::as_array)
                .and_then(|blocks| blocks.iter().find_map(|block| block["text"].as_str()));
            Some(format!("the SDK host's Claude got an API error ({error}{detail}{}){}", status_of(message), said_text(text)))
        }
        _ => None,
    }
}

/// The HTTP status of an API error Claude reported, when it gave one.
fn status_of(message: &Value) -> String {
    message["api_error_status"].as_u64().map_or_else(String::new, |status| format!(", HTTP {status}"))
}

/// What Claude Code wrote of an error, on one line and at most 300 characters.
fn said_text(text: Option<&str>) -> String {
    let Some(text) = text.map(str::trim).filter(|text| !text.is_empty()) else { return String::new() };
    let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let clipped: String = line.chars().take(300).collect();
    format!(": {clipped}{}", if clipped.len() < line.len() { "…" } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_names_each_claude_session_once_and_every_turn_end() {
        let init = |session: &str| serde_json::json!({"type": "system", "subtype": "init", "session_id": session, "model": "claude-opus-5-5"});
        let mut session = None;
        assert_eq!(said(&init("db594c1c"), &mut session).as_deref(), Some("the SDK host's Claude runs session db594c1c with claude-opus-5-5"));
        assert_eq!(said(&init("db594c1c"), &mut session), None, "the init of each turn of the same session is not logged again");
        let ended = serde_json::json!({"type": "result", "subtype": "success", "is_error": false, "terminal_reason": "completed"});
        assert_eq!(said(&ended, &mut session).as_deref(), Some("a turn of the SDK host's Claude ended (completed)"));
        let failed = serde_json::json!({"type": "result", "subtype": "success", "is_error": true, "terminal_reason": "api_error"});
        assert_eq!(said(&failed, &mut session).as_deref(), Some("a turn of the SDK host's Claude failed (success, api_error)"));
        let limited = serde_json::json!({"type": "result", "subtype": "success", "is_error": true, "terminal_reason": "api_error", "api_error_status": 429,
            "result": "You've hit your 5-hour limit · resets 3:10pm (Europe/Madrid)"});
        assert_eq!(said(&limited, &mut session).as_deref(),
            Some("a turn of the SDK host's Claude failed (success, api_error, HTTP 429): You've hit your 5-hour limit · resets 3:10pm (Europe/Madrid)"));
        let error = |extra: serde_json::Value| {
            let mut message = serde_json::json!({"type": "assistant", "message": {"model": "<synthetic>", "content": [{"type": "text", "text": "API Error: Your computer went to sleep\nmid-response."}]}});
            message.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            message
        };
        assert_eq!(said(&error(serde_json::json!({"error": "server_error", "api_error": "computer_slept"})), &mut session).as_deref(),
            Some("the SDK host's Claude got an API error (server_error, computer_slept): API Error: Your computer went to sleep mid-response."),
            "an API error inside a turn is logged in Claude Code's words, also when the turn goes on");
        assert_eq!(said(&error(serde_json::json!({"error": "rate_limit", "api_error": "usage_limit_reached", "api_error_status": 429})), &mut session).as_deref(),
            Some("the SDK host's Claude got an API error (rate_limit, usage_limit_reached, HTTP 429): API Error: Your computer went to sleep mid-response."));
        let long = serde_json::json!({"type": "result", "is_error": true, "terminal_reason": "api_error", "result": "x".repeat(400)});
        assert!(said(&long, &mut session).unwrap().ends_with(&format!("{}…", "x".repeat(300))), "a long text is clipped");
        assert_eq!(said(&serde_json::json!({"type": "assistant"}), &mut session), None, "what Claude says inside a turn is not logged");
        assert_eq!(said(&init("f4bc77bd"), &mut session).as_deref(), Some("the SDK host's Claude runs session f4bc77bd with claude-opus-5-5"));
    }
}
