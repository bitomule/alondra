// implements: relay
//! Disk writes and the waits behind them leave the runtime's workers free for other requests.

use std::sync::{Mutex, MutexGuard, TryLockError};
use tokio::runtime::{Handle, RuntimeFlavor};

pub(crate) fn run<T>(work: impl FnOnce() -> T) -> T {
    match Handle::try_current().map(|handle| handle.runtime_flavor()) {
        Ok(RuntimeFlavor::MultiThread) => tokio::task::block_in_place(work),
        _ => work(),
    }
}

/// A lock that is held across a write: a contended one is waited for off the worker.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::WouldBlock) => run(|| mutex.lock().unwrap()),
        Err(TryLockError::Poisoned(poisoned)) => panic!("{poisoned}"),
    }
}
