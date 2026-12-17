//! The processes running on the Mac and the signals sent to them, for the engine to tell what a
//! paused node still runs and to end it.
pub use alondra_process_group::Entry as Process;

pub trait Processes: Send + Sync {
    /// Every process running now; empty when the table cannot be read.
    fn table(&self) -> Vec<Process>;
    /// Sends `signal` to each of `pids`.
    fn signal(&self, pids: &[u32], signal: i32);
    /// The bytes macOS charges each of `pids` (the Memory column of Activity Monitor); a process
    /// that is gone has none.
    fn footprints(&self, pids: &[u32]) -> std::collections::BTreeMap<u32, u64>;
    /// The names of the `count` programs using the most CPU right now, the busiest first.
    fn busiest(&self, count: usize) -> Vec<String>;
}
