//! The wall clock on Linux: `timerfd` on `CLOCK_REALTIME`, which follows a sleep and a clock set.
//! Linux has no notification of a new time zone to wait on, so only the Mac reports it.
use alondra_engine_ports::schedule_clock::{ClockChange, ScheduleClock, Watch};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use tokio::io::unix::AsyncFd;
use tokio::sync::watch;

pub struct LinuxClock;

impl ScheduleClock for LinuxClock {
    fn changes(&self) -> Watch<ClockChange> {
        let (sender, receiver) = watch::channel(ClockChange::SystemClock);
        let timer = WallTimer::at(i64::MAX, libc::TFD_TIMER_CANCEL_ON_SET);
        let waiting = tokio::spawn(async move {
            while let Err(error) = timer.expired().await {
                if error.raw_os_error() != Some(libc::ECANCELED) {
                    break;
                }
                sender.send_replace(ClockChange::SystemClock);
            }
            sender.closed().await;
        });
        Watch::new(receiver, AbortOnDrop(waiting))
    }

    fn timer_at(&self, unix_millis: i64) -> Watch<bool> {
        let (sender, receiver) = watch::channel(false);
        let timer = WallTimer::at(unix_millis, 0);
        let waiting = tokio::spawn(async move {
            if timer.expired().await.is_ok() {
                sender.send_replace(true);
            }
            sender.closed().await;
        });
        Watch::new(receiver, AbortOnDrop(waiting))
    }
}

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct WallTimer(AsyncFd<OwnedFd>);

impl WallTimer {
    fn at(unix_millis: i64, flags: libc::c_int) -> Self {
        // SAFETY: timerfd_create returns a new descriptor that only this value owns.
        let descriptor = unsafe { libc::timerfd_create(libc::CLOCK_REALTIME, libc::TFD_NONBLOCK | libc::TFD_CLOEXEC) };
        assert!(descriptor >= 0, "timerfd_create: {}", std::io::Error::last_os_error());
        // SAFETY: the descriptor was just created and is open.
        let descriptor = unsafe { OwnedFd::from_raw_fd(descriptor) };
        // SAFETY: itimerspec is plain data, for which all zeroes is a disarmed timer.
        let mut spec: libc::itimerspec = unsafe { std::mem::zeroed() };
        spec.it_value.tv_sec = unix_millis.div_euclid(1_000).max(0) as _;
        spec.it_value.tv_nsec = (unix_millis.rem_euclid(1_000) * 1_000_000) as _;
        if spec.it_value.tv_sec == 0 && spec.it_value.tv_nsec == 0 {
            spec.it_value.tv_nsec = 1;
        }
        // SAFETY: the descriptor is a timerfd and `spec` lives through the call.
        let armed = unsafe { libc::timerfd_settime(descriptor.as_raw_fd(), libc::TFD_TIMER_ABSTIME | flags, &spec, std::ptr::null_mut()) };
        assert_eq!(armed, 0, "timerfd_settime: {}", std::io::Error::last_os_error());
        Self(AsyncFd::new(descriptor).expect("a timerfd can be polled"))
    }

    async fn expired(&self) -> std::io::Result<()> {
        loop {
            let mut ready = self.0.readable().await?;
            let read = ready.try_io(|timer| {
                let mut expirations = 0_u64;
                // SAFETY: a timerfd read writes exactly the eight bytes of `expirations`.
                let read = unsafe { libc::read(timer.as_raw_fd(), (&raw mut expirations).cast(), 8) };
                if read == 8 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
            });
            if let Ok(result) = read {
                return result;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_wall_timer_fires_once_the_wall_clock_reaches_its_instant() {
        let mut timer = LinuxClock.timer_at(alondra_core::now_millis() + 50);
        assert!(!*timer.receiver.borrow());
        tokio::time::timeout(std::time::Duration::from_secs(30), timer.receiver.wait_for(|fired| *fired)).await.unwrap().unwrap();
    }
}
