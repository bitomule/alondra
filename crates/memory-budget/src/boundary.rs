const BOUNDARY: &str = include_str!("../../../specs/daemon-memory/boundary.toml");

// spec: daemon-memory/boundary/depends-on-no-component [unit]
#[test]
fn the_memory_checks_depend_on_no_other_component() {
    let listed: Vec<&str> = BOUNDARY.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, ["[]"]);
}
