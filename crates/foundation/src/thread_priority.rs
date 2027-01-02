//! What macOS runs first when the Mac has more work than cores: the builds of the nodes run at
//! the default quality of service, and what a person waits for asks for more.
// implements: app-serving/screens

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    Default,
    /// The quality of service "user initiated".
    UserInitiated,
}

#[cfg(target_os = "macos")]
mod system {
    use super::Priority;

    pub(super) fn set(priority: Priority) {
        let class = match priority {
            Priority::Default => libc::qos_class_t::QOS_CLASS_DEFAULT,
            Priority::UserInitiated => libc::qos_class_t::QOS_CLASS_USER_INITIATED,
        };
        // SAFETY: it only changes the scheduling of the calling thread.
        let refused = unsafe { libc::pthread_set_qos_class_self_np(class, 0) };
        if refused != 0 {
            log!("macOS did not take the priority {priority:?}: error {refused}");
        }
    }

    pub(super) fn current() -> Priority {
        let (mut class, mut relative) = (libc::qos_class_t::QOS_CLASS_UNSPECIFIED, 0);
        // SAFETY: it only reads the class of the calling thread into the two values above.
        unsafe { libc::pthread_get_qos_class_np(libc::pthread_self(), &mut class, &mut relative) };
        match class {
            libc::qos_class_t::QOS_CLASS_USER_INITIATED => Priority::UserInitiated,
            _ => Priority::Default,
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    use super::Priority;

    thread_local! {
        static PRIORITY: std::cell::Cell<Priority> = const { std::cell::Cell::new(Priority::Default) };
    }

    pub(super) fn set(priority: Priority) { PRIORITY.set(priority); }

    pub(super) fn current() -> Priority { PRIORITY.get() }
}

/// The priority of the calling thread.
pub fn current() -> Priority { system::current() }

/// The calling thread serves a person from now on.
pub fn serve_a_person() { system::set(Priority::UserInitiated); }

/// Runs `work` at the priority of what a person waits for, and leaves the thread as it was.
pub fn for_a_person<R>(work: impl FnOnce() -> R) -> R {
    struct Before(Priority);
    impl Drop for Before {
        fn drop(&mut self) { system::set(self.0); }
    }
    if current() == Priority::UserInitiated { return work(); }
    let _before = Before(current());
    serve_a_person();
    work()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_goes_back_to_its_priority_after_work_for_a_person_also_when_it_panics() {
        std::thread::spawn(|| {
            assert_eq!(current(), Priority::Default);
            assert_eq!(for_a_person(current), Priority::UserInitiated);
            assert_eq!(current(), Priority::Default);
            let _ = std::panic::catch_unwind(|| for_a_person(|| panic!("the work failed")));
            assert_eq!(current(), Priority::Default);
            serve_a_person();
            assert_eq!(for_a_person(current), Priority::UserInitiated);
            assert_eq!(current(), Priority::UserInitiated);
        }).join().unwrap();
    }
}
