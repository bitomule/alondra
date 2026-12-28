use super::*;

// spec: antigravity-usage/usage/usage-read-through-agy [unit]
#[test]
fn the_usage_reading_reads_the_report_and_tells_a_refusal() {
    let fake = Fake::new();
    let report = json!({"status": "SUCCESS", "command": {"name": "usage", "data": {"groups": [{"name": "All Models", "buckets": [
        {"id": "gemini-4-neon-high", "name": "Gemini 4 Neon (High)", "remaining_fraction": 0.25, "reset_time": "2026-11-23T10:00:00Z"},
        {"id": "gemini-4-neon-low", "name": "Gemini 4 Neon (Low)", "remaining_fraction": 0.25, "reset_time": "2026-11-23T10:00:00Z"},
        {"id": "claude-opus-max", "name": "Claude Opus (Max)", "remaining_fraction": 0, "reset_time": "2026-11-24T00:00:00Z"}]}]}}});
    let UsageOutcome::Read(reading) = usage(&fake.probe(Access::Google, json!({"usage": report}), None, None)).unwrap() else { panic!() };
    assert_eq!(reading.windows.len(), 2);
    assert!(reading.complete);
    let argv = &fake.trace()[0]["argv"];
    assert_eq!(argv.as_array().unwrap()[0..4], [json!("-p"), json!("/usage"), json!("--output-format"), json!("json")]);
    let refused = json!({"status": "ERROR", "error": "authentication failed or timed out", "finished_reason": "error"});
    assert_eq!(usage(&fake.probe(Access::Google, json!({"usage": refused, "usage_exit": 1}), None, None)).unwrap(), UsageOutcome::Refused);
    assert!(usage(&fake.probe(Access::Google, json!({"usage": {"status": "SUCCESS"}, "usage_exit": 2}), None, None)).is_err());
}
