use super::*;
use alondra_core::MemoryCompressor;

const GIB: u64 = 1 << 30;
const MIN: Millis = 60_000;

fn calm() -> Machine {
    Machine { memory_total: 64 * GIB, load: [2.0; 3], cpus: 8, ..Machine::default() }
}

fn compressed(bytes: u64) -> Machine {
    let page_size = 16_384;
    Machine { compressor: Some(MemoryCompressor { page_size, uncompressed_pages: 1, compressor_pages: 1, stored_pages: bytes / page_size, swap_used: 3 * GIB, swap_total: None, swapins: 0, swapouts: 0 }), ..calm() }
}

fn row(pid: i32, program: &str) -> Process {
    Process { pid, parent: 1, group: pid, argv: vec![program.to_owned()] }
}

#[test]
fn the_load_past_the_cores_or_a_quarter_of_the_memory_compressed_is_high_and_nothing_else_is() {
    assert!(!high(&calm()));
    assert!(high(&Machine { load: [8.5; 3], ..calm() }));
    assert!(!high(&Machine { load: [8.0; 3], ..calm() }), "the cores themselves are not past them");
    assert!(!high(&compressed(16 * GIB)), "a quarter exactly is not past it");
    assert!(high(&compressed(24 * GIB)));
    assert!(!high(&Machine::default()), "a Mac nothing is known of");
}

#[test]
fn only_the_simulators_booted_are_counted_by_their_program() {
    let table = [row(1, "/usr/libexec/launchd_sim"), row(2, "/usr/libexec/launchd_sim"), row(3, "/usr/bin/simctl")];
    assert_eq!(booted_simulators(&table), 2);
}

// spec: high-load-log/notes-the-moment/notes-the-moment [unit]
#[test]
fn a_high_load_is_noted_once_a_minute_with_the_names_of_the_busiest_programs_and_a_calm_mac_notes_nothing() {
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    let domain = crate::wiring::open(&home).unwrap();
    let processes = alondra_engine_doubles::processes::of(domain.ports());
    processes.set_table(vec![row(1, "/usr/libexec/launchd_sim"), row(2, "/usr/bin/clang -secret-argument")]);
    let names: Vec<String> = (0..20).map(|index| format!("program-{index}")).collect();
    processes.set_busiest(&names.iter().map(String::as_str).collect::<Vec<_>>());
    let now = 1_700_000_000_000;
    let day = home.join(DIR).join(format!("{}.jsonl", alondra_daemon_engine_model::local_day(now)));

    record(&domain, &calm(), now);
    assert!(!day.exists(), "nothing is noted while the Mac is calm");

    let choking = compressed(24 * GIB);
    record(&domain, &choking, now);
    record(&domain, &choking, now + MIN - 1);
    record(&domain, &choking, now + MIN);
    let lines: Vec<serde_json::Value> = std::fs::read_to_string(&day).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(lines.len(), 2, "one a minute");
    assert_eq!(lines[0]["simulators"], 1);
    assert_eq!(lines[0]["swap_used"], 3 * GIB);
    assert_eq!(lines[0]["compressed"], 24 * GIB);
    assert_eq!(lines[0]["busiest"].as_array().unwrap().len(), 15, "the fifteen busiest, no more");
    assert_eq!(lines[0]["busiest"][0], "program-0");
    assert!(!std::fs::read_to_string(&day).unwrap().contains("secret"), "never an argument");
}

const BOUNDARY: &str = include_str!("../../../specs/high-load-log/boundary.toml");

// spec: high-load-log/boundary/depends-on-no-component [unit]
#[test]
fn the_high_load_log_depends_on_no_other_component() {
    let listed: Vec<&str> = BOUNDARY.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, ["[]"]);
}
