use super::*;

// spec: spec-proposals/specs-from-the-worktree/tools-say-it [unit]
#[test]
fn the_spec_tools_say_the_limit_and_that_a_source_holds_a_text() {
    let catalog = tools(Role::Node, "Ana");
    for name in ["propose_specs", "propose_amendment", "spec_view"] {
        let tool = catalog.as_array().unwrap().iter().find(|tool| tool["name"] == name).unwrap();
        let files = &tool["inputSchema"]["properties"]["files"];
        assert_eq!(files["maxItems"], MAX_SPEC_FILES, "{name}");
        assert_eq!(MAX_SPEC_FILES, 256);
        let source = files["items"]["properties"]["source"]["description"].as_str().unwrap();
        assert!(source.contains("a file of your worktree") && source.contains("The new text of the file") && source.contains("mockup"), "{name}: {source}");
    }
}
