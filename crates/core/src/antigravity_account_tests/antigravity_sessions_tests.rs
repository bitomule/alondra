use super::*;

// spec: antigravity-sessions/models/model-family [unit]
#[test]
fn a_model_belongs_to_the_family_its_id_names() {
    assert_eq!(model_family("gemini-4-neon"), "gemini-4");
    assert_eq!(model_family("Gemini-3.8-Flash"), "gemini-3.8");
    assert_eq!(model_family("gemini-4"), "gemini-4");
    assert_eq!(model_family("claude-opus"), "claude-opus");
    assert_eq!(crate::model_table::measured_key(Provider::Antigravity, "antigravity/gemini-4-carbon"), "gemini-4");
}

// spec: antigravity-sessions/models/levels-read-as-efforts [unit]
#[test]
fn thinking_levels_map_to_efforts_and_back() {
    assert_eq!(effort_of("extra"), "xhigh");
    assert_eq!(effort_of("xhigh"), "xhigh");
    assert_eq!(effort_of("minimal"), "minimal");
    assert_eq!(effort_of("ultra-deep"), "ultra-deep", "an unknown level keeps its own id");
}

// spec: antigravity-sessions/models/catalog-from-select-options [unit]
#[test]
fn the_catalog_reads_the_sessions_select_options() {
    let options = json!([
        {"id":"model","category":"model","type":"select","currentValue":"gemini-4-carbon","options":[{"value":"gemini-4-neon","name":"Gemini 4 Neon"},{"value":"gemini-4-carbon","name":"Gemini 4 Carbon"},{"value":"bad\u{7}","name":"x"}]},
        {"id":"thought_level","category":"thought_level","type":"select","currentValue":"medium","options":[{"value":"low","name":"Low"},{"value":"medium","name":"Medium"},{"value":"extra","name":"Extra"}]}
    ]);
    let models = select_option(&options, "model").unwrap();
    assert_eq!(models.current.as_deref(), Some("gemini-4-carbon"));
    assert_eq!(models.values, [("gemini-4-neon".to_owned(), "Gemini 4 Neon".to_owned()), ("gemini-4-carbon".into(), "Gemini 4 Carbon".into())]);
    let levels = select_option(&options, "thought_level").unwrap();
    let model = catalog_model("gemini-4-carbon", "Gemini 4 Carbon", &levels, true);
    assert_eq!(model.reasoning_efforts, ["low", "medium", "xhigh"]);
    assert_eq!(model.default_reasoning_effort.as_deref(), Some("medium"));
    assert!(model.is_default);
    assert!(select_option(&options, "mode").is_none());
}
