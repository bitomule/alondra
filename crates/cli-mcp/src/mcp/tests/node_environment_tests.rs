use super::*;

// spec: node-environment/codex-permissions/the-tools-that-hand-a-command-to-alondra-say-it-runs-without-the-node-s-limits [unit]
#[test]
fn the_tools_that_hand_alondra_a_command_say_it_runs_outside_the_sandbox() {
    let node = tools(Role::Node, "Ana");
    for name in ["run_command", "spec_run"] {
        let tool = node.as_array().unwrap().iter().find(|tool| tool["name"] == name).unwrap();
        let description = tool["description"].as_str().unwrap();
        assert!(description.contains("runs outside your sandbox, with network and the user's access to files"), "{name}: {description}");
    }
}
