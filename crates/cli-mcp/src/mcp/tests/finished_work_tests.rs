use super::*;

// spec: finished-work/guides/both-have-the-two-tools [unit]
#[test]
fn both_search_and_read_finished_work_and_only_the_orchestrator_names_a_project() {
    for (role, names_project) in [(Role::Orchestrator, true), (Role::Node, false)] {
        let catalog = tools(role, "Ana");
        let schema = |name: &str| catalog.as_array().unwrap().iter().find(|tool| tool["name"] == name).unwrap_or_else(|| panic!("{name}"))["inputSchema"].clone();
        assert_eq!(schema("search_finished_work")["properties"].get("project").is_some(), names_project);
        assert!(schema("read_finished_work")["properties"].get("reference").is_some());
    }
}
