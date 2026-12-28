use super::*;

// spec: merged-delivery/schedule-merge/tool-offers-no-merge-choice [unit]
#[test]
fn the_schedule_tool_offers_the_orchestrator_no_merge_choice() {
    let catalog = tools(Role::Orchestrator, "Ana");
    let schema = &catalog.as_array().unwrap().iter().find(|tool| tool["name"] == "schedule_create").unwrap()["inputSchema"];
    assert!(schema["properties"]["options"]["description"].as_str().unwrap().contains("effort: normal"));
    let text = schema.to_string();
    for choice in ["pr:", "review", "auto_merge"] { assert!(!text.contains(choice), "{choice}"); }
}
