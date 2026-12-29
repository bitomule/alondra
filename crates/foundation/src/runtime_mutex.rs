// implements: app-serving/actions
use std::collections::VecDeque;
use std::ops::{Deref, DerefMut};
use std::sync::mpsc::SyncSender;
use std::panic::Location;
use std::sync::{Arc, LockResult, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::clock::{self, Instant};

tokio::task_local! {
    static USER_FIRST: Arc<Mutex<Waited>>;
}

/// What the user's work being run waited for the `RuntimeMutex`es it took.
#[derive(Clone, Copy, Debug, Default)]
pub struct Waited {
    pub total: Duration,
    pub longest: Duration,
    /// Who had the lock when the longest of those waits began.
    pub behind: Option<&'static Location<'static>>,
}

impl Waited {
    fn add(&mut self, time: Duration, behind: Option<&'static Location<'static>>) {
        self.total += time;
        if self.behind.is_none() || time > self.longest {
            self.longest = time;
            self.behind = behind;
        }
    }
}

/// What the work `user_first` runs has waited so far; nothing outside it.
pub fn user_waited() -> Option<Waited> {
    USER_FIRST.try_with(|waited| *waited.lock().unwrap_or_else(PoisonError::into_inner)).ok()
}

/// Runs `work` as what the user does in an app: it takes each contended `RuntimeMutex` before what
/// already waits for it. Work it spawns is not included.
pub async fn user_first<F: Future>(work: F) -> F::Output {
    USER_FIRST.scope(Arc::default(), work).await
}

/// Who keeps others waiting this long is named in the log.
const LONG_HOLD: Duration = Duration::from_secs(1);

/// What the user does goes first, and this many in a row let one of the others through.
const USER_STREAK: usize = 10;

/// Who waits for the lock, each kind in the order it arrived.
struct Line<W> {
    taken: bool,
    user: VecDeque<W>,
    others: VecDeque<W>,
    streak: usize,
}

impl<W> Default for Line<W> {
    fn default() -> Self {
        Self { taken: false, user: VecDeque::new(), others: VecDeque::new(), streak: 0 }
    }
}

impl<W> Line<W> {
    /// Takes the lock when it is free; otherwise `waiter` is in the line.
    fn arrive(&mut self, user: bool, waiter: W) -> bool {
        if !std::mem::replace(&mut self.taken, true) {
            self.streak = 0;
            return true;
        }
        if user { &mut self.user } else { &mut self.others }.push_back(waiter);
        false
    }

    /// Who has the lock after the one that leaves it; nobody when no one waits.
    fn leave(&mut self) -> Option<W> {
        let user_next = !self.user.is_empty() && (self.streak < USER_STREAK || self.others.is_empty());
        let next = if user_next {
            self.streak += 1;
            self.user.pop_front()
        } else {
            self.streak = 0;
            self.others.pop_front()
        };
        self.taken = next.is_some();
        next
    }
}

/// Existing synchronous producers must not strand Tokio's workers while waiting for a lock.
/// CPU-heavy work still belongs in a bounded blocking job; this covers contended lock waits.
pub struct RuntimeMutex<T> {
    inner: Mutex<T>,
    queue: Queue,
    wait_hook: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

/// Both are recovered after a panic: every holder leaves them whole.
#[derive(Default)]
struct Queue {
    line: Mutex<Line<SyncSender<()>>>,
    holder: Mutex<Option<(&'static Location<'static>, Instant)>>,
}

impl Queue {
    fn holder(&self) -> MutexGuard<'_, Option<(&'static Location<'static>, Instant)>> {
        self.holder.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn turn(&self, at: &'static Location<'static>) -> Turn<'_> {
        *self.holder() = Some((at, clock::instant()));
        Turn(self)
    }
}

/// The value, until dropped; the next in line then has it.
pub struct RuntimeMutexGuard<'a, T> {
    // Dropped in this order: the value is free before the next one is called.
    value: MutexGuard<'a, T>,
    _turn: Turn<'a>,
}

struct Turn<'a>(&'a Queue);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let held = self.0.holder().take();
        let next = self.0.line.lock().unwrap_or_else(PoisonError::into_inner).leave();
        let Some(next) = next else { return };
        next.send(()).expect("who waits in the line stays until it is called");
        if let Some((at, since)) = held {
            let held = clock::since(since);
            if held >= LONG_HOLD { log!("{at} kept others waiting for its lock {} ms", held.as_millis()); }
        }
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for RuntimeMutexGuard<'_, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { self.value.fmt(f) }
}

impl<T> Deref for RuntimeMutexGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T { &self.value }
}

impl<T> DerefMut for RuntimeMutexGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T { &mut self.value }
}

impl<T> RuntimeMutex<T> {
    pub fn new(value: T) -> Self {
        Self { inner: Mutex::new(value), queue: Queue::default(), wait_hook: Mutex::new(None) }
    }

    #[track_caller]
    pub fn lock(&self) -> LockResult<RuntimeMutexGuard<'_, T>> {
        let (call, called) = std::sync::mpsc::sync_channel(1);
        let at = Location::caller();
        let user = USER_FIRST.try_with(Arc::clone).ok();
        let taken = self.queue.line.lock().unwrap_or_else(PoisonError::into_inner).arrive(user.is_some(), call);
        if !taken {
            let (behind, asked) = (self.queue.holder().map(|(at, _)| at), clock::instant());
            let wait = || {
                if let Some(hook) = self.wait_hook.lock().unwrap_or_else(PoisonError::into_inner).clone() { hook(); }
                called.recv().expect("the line calls everyone who waits in it");
            };
            if tokio::runtime::Handle::try_current().is_ok_and(|handle|
                matches!(handle.runtime_flavor(), tokio::runtime::RuntimeFlavor::MultiThread))
            {
                tokio::task::block_in_place(wait)
            } else {
                wait()
            }
            if let Some(user) = user {
                user.lock().unwrap_or_else(PoisonError::into_inner).add(clock::since(asked), behind);
            }
        }
        let turn = self.queue.turn(at);
        match self.inner.lock() {
            Ok(value) => Ok(RuntimeMutexGuard { value, _turn: turn }),
            Err(poisoned) => Err(PoisonError::new(RuntimeMutexGuard { value: poisoned.into_inner(), _turn: turn })),
        }
    }

    /// The value when nobody has it; nothing also after a holder panicked.
    #[track_caller]
    pub fn try_lock(&self) -> Option<RuntimeMutexGuard<'_, T>> {
        let mut line = self.queue.line.lock().unwrap_or_else(PoisonError::into_inner);
        if std::mem::replace(&mut line.taken, true) { return None; }
        line.streak = 0;
        drop(line);
        let turn = self.queue.turn(Location::caller());
        self.inner.lock().ok().map(|value| RuntimeMutexGuard { value, _turn: turn })
    }

    pub fn clear_poison(&self) {
        self.inner.clear_poison();
    }

    pub fn poison(&self) where T: Send {
        crate::locks::poison(&self.inner);
    }

    pub fn on_wait(&self, hook: impl Fn() + Send + Sync + 'static) {
        *self.wait_hook.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(hook));
    }
}
impl<T: Default> Default for RuntimeMutex<T> {
    fn default() -> Self { Self::new(T::default()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Holder {
        release: Option<std::sync::mpsc::Sender<()>>,
        thread: Option<std::thread::JoinHandle<()>>,
    }
    impl Drop for Holder {
        fn drop(&mut self) {
            if let Some(release) = self.release.take() { let _ = release.send(()); }
            if let Some(thread) = self.thread.take() { thread.join().unwrap(); }
        }
    }
    fn hold(lock: &Arc<RuntimeMutex<usize>>) -> Holder {
        let (taken, ready) = std::sync::mpsc::channel();
        let (release, held) = std::sync::mpsc::channel();
        let lock = lock.clone();
        let thread = std::thread::spawn(move || {
            let _guard = lock.lock().unwrap();
            taken.send(()).unwrap();
            held.recv().unwrap();
        });
        ready.recv().unwrap();
        Holder { release: Some(release), thread: Some(thread) }
    }

    #[test]
    fn runtime_progress_a_contended_lock_hands_the_worker_to_other_tasks() {
        let lock = Arc::new(RuntimeMutex::new(0));
        let holder = hold(&lock);
        let (entered, started) = tokio::sync::oneshot::channel();
        let entered = Mutex::new(Some(entered));
        lock.on_wait(move || {
            let entered = entered.lock().unwrap().take().unwrap();
            // Re-entering is legal only after block_in_place leaves the async context.
            tokio::runtime::Handle::current().block_on(async {});
            entered.send(()).unwrap();
        });
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        runtime.block_on(async {
            let holder = holder;
            let waiting = tokio::spawn({
                let lock = lock.clone();
                async move { *lock.lock().unwrap() += 1; }
            });
            started.await.expect("the contended wait must hand off its worker");
            assert_eq!(tokio::spawn(async { 42 }).await.unwrap(), 42, "another task progresses while the lock is held");
            drop(holder);
            waiting.await.unwrap();
        });
        assert_eq!(*lock.lock().unwrap(), 1);
    }

    #[test]
    fn a_current_thread_runtime_preserves_synchronous_locking_without_panicking() {
        let lock = Arc::new(RuntimeMutex::new(0));
        let mut holder = hold(&lock);
        let release = holder.release.take().unwrap();
        lock.on_wait(move || { let _ = release.send(()); });
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async { *lock.lock().unwrap() += 1; });
        drop(holder);
        assert_eq!(*lock.lock().unwrap(), 1);
    }

    #[test]
    fn poison_keeps_the_guard_and_the_original_value() {
        let lock = Arc::new(RuntimeMutex::new(7));
        let poison = lock.clone();
        assert!(std::thread::spawn(move || { let _guard = poison.lock().unwrap(); panic!("poison"); }).join().is_err());
        assert_eq!(*lock.lock().unwrap_err().into_inner(), 7);
    }

    #[test]
    fn who_does_not_wait_gets_the_value_only_while_nobody_has_it() {
        let lock = Arc::new(RuntimeMutex::new(0));
        let holder = hold(&lock);
        assert!(lock.try_lock().is_none());
        drop(holder);
        *lock.try_lock().unwrap() += 1;
        assert_eq!(*lock.lock().unwrap(), 1);
    }

    fn waiting(lock: &RuntimeMutex<Vec<usize>>) -> usize {
        let line = lock.queue.line.lock().unwrap();
        line.user.len() + line.others.len()
    }

    #[test]
    fn what_the_user_does_goes_before_the_others_that_wait_and_they_keep_their_order() {
        let lock = Arc::new(RuntimeMutex::new(Vec::new()));
        let (queued, in_line) = std::sync::mpsc::channel();
        lock.on_wait(move || queued.send(()).unwrap());
        let held = lock.lock().unwrap();
        let mut threads = Vec::new();
        for who in 0..21 {
            let writer = lock.clone();
            threads.push(std::thread::spawn(move || {
                let write = async move { writer.lock().unwrap().push(who) };
                let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
                if who == 20 { runtime.block_on(user_first(write)) } else { runtime.block_on(write) }
            }));
            in_line.recv().unwrap();
        }
        assert_eq!(waiting(&lock), 21);
        drop(held);
        for thread in threads { thread.join().unwrap(); }
        assert_eq!(*lock.lock().unwrap(), std::iter::once(20).chain(0..20).collect::<Vec<_>>());
    }

    #[test]
    fn what_the_user_waited_for_a_lock_says_who_had_it() {
        let lock = Arc::new(RuntimeMutex::new(0));
        let mut holder = hold(&lock);
        let release = holder.release.take().unwrap();
        lock.on_wait(move || { let _ = release.send(()); });
        let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let (before, after) = runtime.block_on(user_first(async {
            let before = user_waited().unwrap();
            drop(lock.lock().unwrap());
            (before, user_waited().unwrap())
        }));
        assert!(before.behind.is_none());
        assert!(after.behind.unwrap().file().ends_with("runtime_mutex.rs"));
        assert!(user_waited().is_none(), "what is no work of the user is not measured");
    }

    // spec: app-serving/actions/answers-keep-their-pace-while-nodes-write-without-a-pause [unit]
    #[test]
    fn an_answer_waits_less_than_two_seconds_while_twenty_nodes_write_without_a_pause() {
        const CHANGE_MS: u64 = 100;
        #[derive(Clone, Copy)]
        enum Writer { Node, Answer { arrived: u64 } }
        for at_once in [1, 100] {
            let mut line = Line::default();
            let mut now = 0;
            assert!(line.arrive(false, Writer::Node));
            for _ in 1..20 { assert!(!line.arrive(false, Writer::Node)); }
            let mut storing = Writer::Node;
            let (mut sent, mut waits, mut run) = (0, Vec::new(), 0);
            while waits.len() < 100 {
                while sent < 100 && sent - waits.len() < at_once {
                    line.arrive(true, Writer::Answer { arrived: now });
                    sent += 1;
                }
                now += CHANGE_MS;
                match storing {
                    Writer::Node => run = 0,
                    Writer::Answer { arrived } => {
                        waits.push(now - arrived);
                        run += 1;
                        assert!(run <= 10, "a node writes between every ten answers");
                    }
                }
                let next = line.leave().expect("the nodes always wait");
                if matches!(storing, Writer::Node) { line.arrive(false, Writer::Node); }
                storing = next;
            }
            if at_once == 1 {
                assert!(waits.iter().filter(|wait| **wait < 2_000).count() >= 99, "{waits:?}");
            }
        }
    }
}
