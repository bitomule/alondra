//! Decisions over process measurements. The caller supplies monotonic time and never treats a
//! failed measurement as evidence of inactivity.
use std::time::Duration;

pub const SAMPLE_AFTER: Duration = Duration::from_secs(60);
pub const PRIVACY_AFTER: Duration = Duration::from_secs(5 * 60);
pub const BACKGROUND_AFTER: Duration = Duration::from_secs(30 * 60);
const CPU_PROGRESS: u64 = 2_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockReason {
    MacOsPrivacyDialog,
}

#[derive(Default)]
pub struct ConnectionWatch {
    since: Option<Duration>,
    disconnected: bool,
    attempts: u8,
}

impl ConnectionWatch {
    pub fn disconnected(&self) -> bool {
        self.disconnected
    }

    /// A restored connection wakes the node once. Only an actual successful native turn resets
    /// the budget; a successful HTTP connectivity probe does not prove the task made progress.
    pub fn observe(&mut self, now: Duration, reachable: bool) -> bool {
        if self.attempts >= 5
            || self
                .since
                .is_some_and(|since| now.saturating_sub(since) >= Duration::from_secs(6 * 60 * 60))
        {
            return false;
        }
        if !reachable {
            self.since.get_or_insert(now);
            self.disconnected = true;
            return false;
        }
        if !self.disconnected {
            return false;
        }
        true
    }
    pub fn continued(&mut self) {
        self.disconnected = false;
        self.attempts = self.attempts.saturating_add(1);
    }
}

#[derive(Default)]
pub struct Inactivity {
    baseline: Option<(Duration, u64, i64)>,
    privacy_samples: u8,
    warned: bool,
    blocked: bool,
}

impl Inactivity {
    /// `output` changes only when output or progress was observed. CPU includes descendants;
    /// callers start another tracker whenever the process identities or job identity change.
    pub fn measure(&mut self, now: Duration, cpu: Option<u64>, output: i64) -> Duration {
        let Some(cpu) = cpu else {
            self.baseline = None;
            self.privacy_samples = 0;
            return Duration::ZERO;
        };
        let Some((since, before, last_output)) = self.baseline else {
            self.baseline = Some((now, cpu, output));
            return Duration::ZERO;
        };
        if now < since || cpu < before || cpu - before >= CPU_PROGRESS || output != last_output {
            self.baseline = Some((now, cpu, output));
            self.privacy_samples = 0;
            return Duration::ZERO;
        }
        now - since
    }

    pub fn background_warning(&self, quiet: Duration) -> bool {
        !self.warned && quiet >= BACKGROUND_AFTER
    }
    pub fn warned(&mut self) {
        self.warned = true;
    }
    pub fn reset_measurement(&mut self) {
        self.baseline = None;
        self.privacy_samples = 0;
        self.blocked = false;
    }
    pub fn privacy_handled(&mut self) {
        self.blocked = true;
    }

    pub fn privacy_sample(
        &mut self,
        quiet: Duration,
        sample: Option<MainThreadSample>,
    ) -> Option<BlockReason> {
        if quiet < SAMPLE_AFTER || self.blocked {
            self.privacy_samples = 0;
            return None;
        }
        self.privacy_samples = if sample.is_some_and(|sample| sample.filesystem_blocked()) {
            self.privacy_samples.saturating_add(1)
        } else {
            0
        };
        if quiet < PRIVACY_AFTER || self.privacy_samples < 2 {
            return None;
        }
        Some(BlockReason::MacOsPrivacyDialog)
    }
}

/// Counts from sample's call-graph records; headers, paths and diagnostic prose are ignored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MainThreadSample {
    pub total: u64,
    pub filesystem: u64,
}
impl MainThreadSample {
    fn filesystem_blocked(self) -> bool {
        self.total > 0
            && self.filesystem <= self.total
            && u128::from(self.filesystem) * 10 >= u128::from(self.total) * 9
    }
}

/// Accepts only the main thread's numeric call-tree rows and exact filesystem syscall symbols.
/// A single dominant leaf avoids double counting a nested stat/open stack.
pub fn main_thread_sample(report: &str) -> Option<MainThreadSample> {
    let mut total = None;
    let mut filesystem = 0;
    let mut main = false;
    for line in report.lines() {
        let row = line.trim_start_matches([' ', '+', '!', ':', '|']);
        let mut fields = row.split_whitespace();
        let Some(count) = fields.next().and_then(|count| count.parse::<u64>().ok()) else {
            continue;
        };
        let Some(symbol) = fields.next() else {
            continue;
        };
        if symbol.starts_with("Thread_") {
            if main {
                break;
            }
            main = fields.clone().any(|field| field == "com.apple.main-thread");
            if main {
                total = Some(count);
            }
        } else if main
            && matches!(
                symbol,
                "__open"
                    | "__open_nocancel"
                    | "__openat"
                    | "__openat_nocancel"
                    | "__stat64"
                    | "stat64"
                    | "__lstat64"
                    | "lstat64"
                    | "__fstatat64"
                    | "getattrlist"
                    | "__getattrlist"
                    | "getattrlistbulk"
                    | "__getdirentries64"
                    | "__access"
            )
            && fields.any(|field| field == "libsystem_kernel.dylib)")
        {
            filesystem = filesystem.max(count);
        }
    }
    Some(MainThreadSample {
        total: total?,
        filesystem,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }
    #[test]
    fn restored_network_continues_once_per_loss_up_to_five_times_or_six_hours() {
        let mut watch = ConnectionWatch::default();
        assert!(!watch.observe(secs(0), true));
        for attempt in 0..5 {
            assert!(!watch.observe(secs(attempt * 100 + 1), false));
            assert!(!watch.observe(secs(attempt * 100 + 2), false));
            assert!(watch.observe(secs(attempt * 100 + 3), true));
            watch.continued();
            assert!(!watch.observe(secs(attempt * 100 + 4), true));
        }
        assert!(!watch.observe(secs(1000), false));
        assert!(!watch.observe(secs(1001), true));
        let mut watch = ConnectionWatch::default();
        assert!(!watch.observe(secs(0), false));
        assert!(!watch.observe(secs(6 * 60 * 60), true));
    }
    #[test]
    fn privacy_requires_two_dominant_main_thread_samples_and_five_minutes_of_silence() {
        let report = "Call graph:\n    100 Thread_123   DispatchQueue_1: com.apple.main-thread (serial)\n    + 100 start\n    +   91 __stat64 (in libsystem_kernel.dylib)\n    100 Thread_456\n    + 100 __open\n";
        let sample = main_thread_sample(report).unwrap();
        assert_eq!(
            sample,
            MainThreadSample {
                total: 100,
                filesystem: 91
            }
        );
        let mut tracker = Inactivity::default();
        assert_eq!(tracker.privacy_sample(secs(60), Some(sample)), None);
        assert_eq!(tracker.privacy_sample(secs(299), Some(sample)), None);
        assert_eq!(
            tracker.privacy_sample(secs(300), Some(sample)),
            Some(BlockReason::MacOsPrivacyDialog)
        );
        tracker.privacy_handled();
        assert_eq!(tracker.privacy_sample(secs(360), Some(sample)), None);
    }
    #[test]
    fn healthy_samples_failed_samples_progress_and_worker_threads_do_not_block() {
        let mut tracker = Inactivity::default();
        tracker.measure(secs(0), Some(0), 1);
        let blocked = Some(MainThreadSample {
            total: 100,
            filesystem: 90,
        });
        assert_eq!(tracker.privacy_sample(secs(300), blocked), None);
        assert_eq!(tracker.privacy_sample(secs(330), None), None);
        assert_eq!(tracker.privacy_sample(secs(360), blocked), None);
        let quiet = tracker.measure(secs(400), Some(CPU_PROGRESS), 1);
        assert_eq!(quiet, Duration::ZERO);
        assert_eq!(tracker.privacy_sample(quiet, blocked), None);
        assert_eq!(tracker.privacy_sample(secs(500), blocked), None);
        assert_eq!(
            tracker.privacy_sample(
                secs(530),
                Some(MainThreadSample {
                    total: 100,
                    filesystem: 89
                })
            ),
            None
        );
        assert_eq!(main_thread_sample("100 Thread_1\n + 100 __open"), None);
        assert_eq!(main_thread_sample("privacy __open error"), None);
    }
    #[test]
    fn background_warns_once_after_thirty_minutes_with_less_than_two_seconds_cpu() {
        let mut tracker = Inactivity::default();
        tracker.measure(secs(0), Some(40), 7);
        let quiet = tracker.measure(secs(1799), Some(CPU_PROGRESS + 39), 7);
        assert!(!tracker.background_warning(quiet));
        let quiet = tracker.measure(secs(1800), Some(CPU_PROGRESS + 39), 7);
        assert!(tracker.background_warning(quiet));
        tracker.warned();
        assert!(!tracker.background_warning(secs(3600)));
    }
    #[test]
    fn output_cpu_missing_measurements_and_clock_rollback_restart_the_idle_window() {
        for reset in [Some((CPU_PROGRESS, 1)), Some((0, 2)), None] {
            let mut tracker = Inactivity::default();
            tracker.measure(secs(0), Some(0), 1);
            let (cpu, output) = reset.map_or((None, 1), |(cpu, output)| (Some(cpu), output));
            assert_eq!(tracker.measure(secs(1800), cpu, output), Duration::ZERO);
            assert!(!tracker.background_warning(Duration::ZERO));
        }
        let mut tracker = Inactivity::default();
        tracker.measure(secs(10), Some(10), 1);
        assert_eq!(tracker.measure(secs(9), Some(10), 1), Duration::ZERO);
        assert_eq!(tracker.measure(secs(20), Some(9), 1), Duration::ZERO);
    }

    #[test]
    fn failed_delivery_and_progress_during_sampling_do_not_consume_notifications() {
        let mut network = ConnectionWatch::default();
        assert!(!network.observe(secs(0), false));
        assert!(network.observe(secs(10), true));
        assert!(
            network.observe(secs(20), true),
            "failed delivery can be attempted again"
        );
        network.continued();
        assert!(!network.observe(secs(30), true));
        let mut tracker = Inactivity::default();
        tracker.measure(secs(0), Some(0), 0);
        let sample = Some(MainThreadSample {
            total: 100,
            filesystem: 100,
        });
        assert_eq!(tracker.privacy_sample(secs(300), sample), None);
        assert_eq!(
            tracker.privacy_sample(secs(330), sample),
            Some(BlockReason::MacOsPrivacyDialog)
        );
        tracker.reset_measurement();
        tracker.measure(secs(400), Some(0), 1);
        assert_eq!(tracker.privacy_sample(secs(300), sample), None);
        assert_eq!(
            tracker.privacy_sample(secs(330), sample),
            Some(BlockReason::MacOsPrivacyDialog)
        );
        assert!(tracker.background_warning(secs(1800)));
        assert!(
            tracker.background_warning(secs(1830)),
            "failed warning delivery remains pending"
        );
        tracker.warned();
        tracker.reset_measurement();
        assert!(!tracker.background_warning(secs(3600)));
    }
}
