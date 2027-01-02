//! How long each part of a start took until a device had its first answer, in one line of the log.
// implements: direct-connection/restart
use alondra_core::clock::{self, Instant};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub struct StartTimes {
    began: Instant,
    opened: OnceLock<Duration>,
    prepared: OnceLock<Duration>,
    relay: OnceLock<Duration>,
    told: AtomicBool,
    #[cfg(test)]
    pub(crate) logged: std::sync::Mutex<Vec<String>>,
}

impl StartTimes {
    pub fn begin() -> Self {
        Self {
            began: clock::instant(), opened: OnceLock::new(), prepared: OnceLock::new(), relay: OnceLock::new(), told: AtomicBool::new(false),
            #[cfg(test)]
            logged: Default::default(),
        }
    }

    pub fn data_opened(&self) { self.passed(&self.opened); }

    /// From here on a request is answered as soon as it arrives.
    pub(crate) fn prepared(&self) { self.passed(&self.prepared); }

    pub(crate) fn relay_connected(&self) { self.passed(&self.relay); }

    /// Only the first answer of the start is logged.
    pub(crate) fn answered(&self, took: Duration) {
        if self.told.swap(true, Ordering::Relaxed) { return; }
        self.log(self.line(took));
    }

    pub(crate) fn log(&self, line: String) {
        log!("{line}");
        #[cfg(test)]
        self.logged.lock().unwrap().push(line);
    }

    fn passed(&self, part: &OnceLock<Duration>) { let _ = part.set(clock::since(self.began)); }

    fn line(&self, answer: Duration) -> String {
        let opened = self.opened.get().copied().unwrap_or_default();
        let preparing = self.prepared.get().map(|prepared| prepared.saturating_sub(opened));
        let millis = |time: Option<Duration>| time.map_or_else(|| "none".to_owned(), |time| time.as_millis().to_string());
        format!(
            "start answered its first request: opening_data_ms={} preparing_ms={} relay_connected_ms={} answer_ms={} since_start_ms={}",
            opened.as_millis(), millis(preparing), millis(self.relay.get().copied()), answer.as_millis(), clock::since(self.began).as_millis(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alondra_core::clock::VirtualRuntime;

    // spec: direct-connection/restart/the-log-says-how-long-each-part-of-a-start-took
    #[test]
    fn the_first_answer_of_a_start_leaves_one_line_with_the_time_of_each_part() {
        let lines = VirtualRuntime::new(1_000).unwrap().block_on(async {
            let log = alondra_foundation::log::record_run();
            let times = StartTimes::begin();
            let pass = |millis| clock::advance(Duration::from_millis(millis));
            pass(2_600).await;
            times.data_opened();
            pass(700).await;
            times.prepared();
            pass(100).await;
            times.relay_connected();
            pass(40).await;
            times.answered(Duration::from_millis(30));
            pass(5).await;
            times.answered(Duration::from_millis(5));
            log.lines()
        });
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].ends_with("start answered its first request: opening_data_ms=2600 preparing_ms=700 relay_connected_ms=3400 answer_ms=30 since_start_ms=3440"), "{lines:?}");
    }
}
