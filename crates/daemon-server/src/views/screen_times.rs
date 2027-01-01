//! What a screen waited for and worked on while it was answered, and the line of the log that says
//! so when it took too long.
// implements: app-serving/screens
use crate::blocking_work::BlockingWork;
use alondra_core::clock;
use alondra_engine_ports::journal::ReadTransaction;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const SLOW: Duration = Duration::from_secs(1);

/// The work a turn of a screen is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Work {
    Read,
    Draw,
}

/// Microseconds, added up over the steps of one screen.
#[derive(Default)]
struct Times {
    turn: AtomicU64,
    database: AtomicU64,
    read: AtomicU64,
    draw: AtomicU64,
}

tokio::task_local! {
    static TIMES: Arc<Times>;
}

fn add(to: &AtomicU64, time: Duration) {
    to.fetch_add(u64::try_from(time.as_micros()).unwrap_or(u64::MAX), Ordering::Relaxed);
}

/// Answers the screen `key` and logs what it waited for when the app waited a second or more.
pub(crate) async fn timed<T>(key: &str, answer: impl Future<Output = T>) -> T {
    let (answered, slow) = measured(key, answer).await;
    if let Some(slow) = slow { log!("{slow}"); }
    answered
}

async fn measured<T>(key: &str, answer: impl Future<Output = T>) -> (T, Option<String>) {
    let what = crate::app_requests::what("GET", &format!("/views/{key}"));
    let asked = crate::app_requests::taken_at().unwrap_or_else(clock::instant);
    pass(&what, asked, crate::app_requests::waited_for_the_journal(), answer).await
}

/// One look at what changed, for an app that waits for it: what it worked since `woken`, or since
/// the request arrived in the first look, and never what it waited for something to change.
pub(crate) async fn look<T>(woken: Option<clock::Instant>, answer: impl Future<Output = T>) -> (T, Option<String>) {
    match woken {
        Some(woken) => pass("changes", woken, Duration::ZERO, answer).await,
        None => pass("changes", crate::app_requests::taken_at().unwrap_or_else(clock::instant),
            crate::app_requests::waited_for_the_journal(), answer).await,
    }
}

async fn pass<T>(what: &str, asked: clock::Instant, journal: Duration, answer: impl Future<Output = T>) -> (T, Option<String>) {
    let times = Arc::<Times>::default();
    let answered = TIMES.scope(times.clone(), answer).await;
    let total = clock::since(asked);
    (answered, (total >= SLOW).then(|| line(what, total, journal, &times)))
}

fn line(what: &str, total: Duration, journal: Duration, times: &Times) -> String {
    let millis = |time: &AtomicU64| time.load(Ordering::Relaxed) / 1_000;
    format!(
        "slow screen: what={what} total_ms={} journal_ms={} turn_ms={} database_ms={} read_ms={} draw_ms={}",
        total.as_millis(),
        journal.as_millis(),
        millis(&times.turn),
        millis(&times.database),
        millis(&times.read),
        millis(&times.draw),
    )
}

/// Runs `work` in one of the turns of the screens, adding its times to the screen being answered.
pub(crate) async fn in_turn<R: Send + 'static>(
    turns: &BlockingWork,
    kind: Work,
    work: impl FnOnce() -> R + Send + 'static,
) -> Result<R, tokio::task::JoinError> {
    let Ok(times) = TIMES.try_with(Arc::clone) else { return turns.run(work).await };
    let asked = clock::instant();
    turns.run(move || {
        add(&times.turn, clock::since(asked));
        let (began, waited) = (clock::instant(), times.database.load(Ordering::Relaxed));
        let done = TIMES.sync_scope(times.clone(), work);
        let waited = Duration::from_micros(times.database.load(Ordering::Relaxed).saturating_sub(waited));
        let spent = match kind {
            Work::Read => &times.read,
            Work::Draw => &times.draw,
        };
        add(spent, clock::since(began).saturating_sub(waited));
        done
    }).await
}

/// Waits for what another screen is already reading for this one too: a wait for its turn.
pub(crate) async fn waiting_its_turn<T>(wait: impl Future<Output = T>) -> T {
    let asked = clock::instant();
    let done = wait.await;
    let _ = TIMES.try_with(|times| add(&times.turn, clock::since(asked)));
    done
}

/// The screens' own read of the committed journal.
pub(crate) fn read(domain: &dyn alondra_engine_ports::Runtime) -> ReadTransaction<'_> {
    waited_for(|| domain.live_read())
}

/// The reader that tells whether anything was committed between two moments.
pub(crate) fn marks(domain: &dyn alondra_engine_ports::Runtime) -> ReadTransaction<'_> {
    waited_for(|| domain.mark_read())
}

fn waited_for<'a>(read: impl FnOnce() -> ReadTransaction<'a>) -> ReadTransaction<'a> {
    let asked = clock::instant();
    let read = read();
    let _ = TIMES.try_with(|times| add(&times.database, clock::since(asked)));
    read
}

#[cfg(test)]
mod tests {
    use super::{Work, in_turn, timed, waiting_its_turn};
    use crate::blocking_work::BlockingWork;
    use alondra_core::clock::{self, VirtualRuntime};
    use std::time::Duration;

    // spec: app-serving/screens/the-log-says-what-a-slow-screen-waited-for
    #[test]
    fn a_screen_that_waits_a_second_for_its_turn_leaves_one_line_that_says_so_and_no_text() {
        for (waited, logged) in [
            (999, &[][..]),
            (1_000, &["slow screen: what=view:card total_ms=1000 journal_ms=0 turn_ms=1000 database_ms=0 read_ms=0 draw_ms=0"][..]),
        ] {
            let lines = VirtualRuntime::new(1_000).unwrap().block_on(async {
                let log = alondra_foundation::log::record_run();
                let turns = BlockingWork::new(1);
                let (started, holding) = tokio::sync::oneshot::channel();
                let (release, held) = std::sync::mpsc::channel::<()>();
                let holder = tokio::spawn({
                    let turns = turns.clone();
                    async move { turns.run(move || { started.send(()).unwrap(); let _ = held.recv(); }).await }
                });
                holding.await.unwrap();
                let mut screen = std::pin::pin!(timed("card:i-1", in_turn(&turns, Work::Read, || "Pick the parser")));
                assert!(std::future::poll_fn(|cx| std::task::Poll::Ready(screen.as_mut().poll(cx).is_pending())).await);
                clock::advance(Duration::from_millis(waited)).await;
                release.send(()).unwrap();
                let text = screen.await;
                holder.await.unwrap().unwrap();
                assert_eq!(text.unwrap(), "Pick the parser");
                log.lines()
            });
            assert_eq!(lines.len(), logged.len(), "after {waited} ms: {lines:?}");
            assert!(lines.iter().zip(logged).all(|(line, logged)| line.ends_with(&format!(" alondrad: {logged}"))), "{lines:?}");
        }
    }

    // spec: app-serving/screens/the-log-says-what-a-slow-screen-waited-for
    #[test]
    fn a_screen_that_waits_a_second_for_what_another_reads_says_it_waited_its_turn() {
        let lines = VirtualRuntime::new(1_000).unwrap().block_on(async {
            let log = alondra_foundation::log::record_run();
            timed("home", waiting_its_turn(clock::advance(Duration::from_secs(1)))).await;
            log.lines()
        });
        let logged = " alondrad: slow screen: what=view:home total_ms=1000 journal_ms=0 turn_ms=1000 database_ms=0 read_ms=0 draw_ms=0";
        assert!(matches!(&lines[..], [line] if line.ends_with(logged)), "{lines:?}");
    }
}
