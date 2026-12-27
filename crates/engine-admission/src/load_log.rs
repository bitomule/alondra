// implements: high-load-log
//! What ran when the Mac choked: once a minute, only while the load is past the number of cores or
//! the memory held compressed is past a quarter of the Mac's memory, one line of JSON in the day's
//! file with the load, the swap, the compressed memory, the simulators booted and the names of the
//! programs using the most CPU. Names only, never their arguments. Kept `KEEP_DAYS` days.
use alondra_core::{Machine, Millis};
use alondra_engine_ports::Runtime;
use alondra_engine_ports::processes::Process;
use std::sync::Mutex;

pub const DIR: &str = "high-load-log";
const EVERY: Millis = 60_000;
const KEEP_DAYS: Millis = 30 * 24 * 60 * 60_000;
const BUSIEST: usize = 15;
/// Compressed memory past this share of the Mac's memory is high load: one quarter.
const COMPRESSED_SHARE: f64 = 0.25;
/// Each booted simulator runs one of these.
const SIMULATOR_PROGRAM: &str = "launchd_sim";

alondra_engine_ports::extension!(Log);

#[derive(Default)]
pub struct Log {
    last: Mutex<Option<Millis>>,
}

/// The memory the compressor holds, in bytes before compressing it.
fn compressed_bytes(machine: &Machine) -> u64 {
    machine.compressor.map_or(0, |compressor| compressor.stored_pages * compressor.page_size)
}

/// Whether the Mac is in high load: its one-minute load past its cores, or a quarter of its memory
/// held compressed.
pub fn high(machine: &Machine) -> bool {
    let loaded = machine.cpus > 0 && machine.load[0] > machine.cpus as f64;
    let squeezed = machine.memory_total > 0 && compressed_bytes(machine) as f64 > machine.memory_total as f64 * COMPRESSED_SHARE;
    loaded || squeezed
}

fn booted_simulators(table: &[Process]) -> usize {
    table.iter().filter(|process| process.argv.first().is_some_and(|program| program.rsplit('/').next() == Some(SIMULATOR_PROGRAM))).count()
}

fn line(machine: &Machine, now: Millis, simulators: usize, busiest: &[String]) -> String {
    let compressor = machine.compressor;
    serde_json::json!({
        "at": now,
        "load": machine.load[0],
        "cpus": machine.cpus,
        "swap_used": compressor.map(|compressor| compressor.swap_used),
        "compressed": compressor.map(|_| compressed_bytes(machine)),
        "memory_total": machine.memory_total,
        "simulators": simulators,
        "busiest": busiest,
    }).to_string()
}

/// Notes this sample when the Mac is in high load and the last note is a minute old.
pub fn record(domain: &dyn Runtime, machine: &Machine, now: Millis) {
    if !high(machine) {
        return;
    }
    let log = alondra_engine_ports::extension::<Log>(domain);
    {
        let mut last = log.last.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if last.is_some_and(|last| now.saturating_sub(last) < EVERY) {
            return;
        }
        *last = Some(now);
    }
    let Some(processes) = domain.ports().port::<dyn alondra_engine_ports::processes::Processes>() else { return };
    let line = line(machine, now, booted_simulators(&processes.table()), &processes.busiest(BUSIEST));
    let dir = domain.home().join(DIR);
    let file = dir.join(format!("{}.jsonl", alondra_daemon_engine_model::local_day(now)));
    let new_day = !file.exists();
    let written = std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::OpenOptions::new().create(true).append(true).open(&file))
        .and_then(|mut out| std::io::Write::write_all(&mut out, format!("{line}\n").as_bytes()));
    if let Err(error) = written {
        log!("could not note the high load in {}: {error}", file.display());
        return;
    }
    if new_day {
        let oldest = format!("{}.jsonl", alondra_daemon_engine_model::local_day(now.saturating_sub(KEEP_DAYS)));
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".jsonl") && name < oldest {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

#[cfg(test)]
#[path = "load_log_tests.rs"]
mod tests;
