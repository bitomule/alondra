// implements: daemon-memory
//! The daemon's own memory in its log: at its start and every hour, against its ceiling.
use alondra_core::clock;
use alondra_foundation::log;
use alondra_system::own_memory::{self, OwnMemory};
use std::time::Duration;

const HOUR: Duration = Duration::from_secs(3600);
const MB: u64 = 1024 * 1024;
/// What the whole daemon may take on a Mac in use; its domain alone has a stricter one in tests.
pub const CEILING: u64 = 512 * MB;

/// The line of one moment, with the times the whole domain was read from disk since the last one.
pub fn line(memory: &OwnMemory, whole_reads: u64) -> String {
    let times = if whole_reads == 1 { "time" } else { "times" };
    let verdict = if memory.charged > CEILING { "over" } else { "within" };
    format!("daemon memory: {} MB, {verdict} its ceiling of {} MB ({} MB in use, peak {} MB); whole domain read from disk {whole_reads} {times} since the last line",
        memory.charged / MB, CEILING / MB, memory.in_use / MB, memory.peak / MB)
}

pub async fn run() {
    write_hourly(own_memory::read, alondra_store_sqlite::whole_reads, |line| log!("{line}")).await;
}

async fn write_hourly(read: impl Fn() -> std::io::Result<OwnMemory>, whole_reads: impl Fn() -> u64, write: impl Fn(String)) {
    let mut hour = clock::interval(HOUR);
    hour.set_missed_tick_behavior(clock::MissedTickBehavior::Delay);
    let mut seen = 0;
    loop {
        hour.tick().await;
        let total = whole_reads();
        write(match read() {
            Ok(memory) => line(&memory, total - seen),
            Err(error) => format!("daemon memory: it could not be read: {error}"),
        });
        seen = total;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    fn memory(charged: u64) -> OwnMemory {
        OwnMemory { charged: charged * MB, peak: 700 * MB, in_use: 150 * MB }
    }

    // spec: daemon-memory/hourly-line/the-log-gives-the-memory-of-the-daemon-at-its-start-and-every-hour [unit]
    #[test]
    fn the_log_says_at_the_start_and_every_hour_what_the_daemon_takes() {
        let time = alondra_foundation::clock::VirtualRuntime::new(0).unwrap();
        let _entered = time.enter();
        let (lines, reads, charged) = (Rc::new(RefCell::new(vec![])), Rc::new(Cell::new(1)), Rc::new(Cell::new(240)));
        let writer = {
            let (lines, reads, charged) = (lines.clone(), reads.clone(), charged.clone());
            async move { write_hourly(|| Ok(memory(charged.get())), || reads.get(), |line| lines.borrow_mut().push(line)).await }
        };
        time.block_on(async {
            tokio::pin!(writer);
            let step = async {
                clock::advance(HOUR - Duration::from_millis(1)).await;
                assert_eq!(lines.borrow().len(), 1, "one line at the start and none before the hour ends");
                reads.set(4);
                charged.set(513);
                clock::advance(Duration::from_millis(1)).await;
                tokio::task::yield_now().await;
            };
            tokio::select! { biased; () = &mut writer => unreachable!(), () = step => {} }
        });
        assert_eq!(*lines.borrow(), [
            "daemon memory: 240 MB, within its ceiling of 512 MB (150 MB in use, peak 700 MB); whole domain read from disk 1 time since the last line",
            "daemon memory: 513 MB, over its ceiling of 512 MB (150 MB in use, peak 700 MB); whole domain read from disk 3 times since the last line",
        ]);
    }
}
