use super::*;

// spec: task-flow/boundary/rules-reach-nothing-outside
#[test]
fn the_rules_of_the_task_flow_never_reach_the_disk_the_network_a_program_or_a_thread() {
    for (path, source) in OWNED {
        for reached in ["std::fs", "std::process", "std::net", "std::thread", "std::env", "SystemTime", "Instant", "now_millis", "random"] {
            assert!(!source.contains(reached), "{path} uses {reached}");
        }
    }
}
