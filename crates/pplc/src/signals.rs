//! Being asked to stop (Ctrl-C, `kill`, a closed terminal) while a build or
//! a test run has temporary files and other programs to clean up.

#[cfg(unix)]
mod sys {
    use std::sync::atomic::{AtomicI32, Ordering};

    static CAUGHT: AtomicI32 = AtomicI32::new(0);

    type Handler = usize;
    const SIG_IGN: Handler = 1;

    extern "C" {
        fn signal(sig: i32, handler: Handler) -> Handler;
        fn kill(pid: i32, sig: i32) -> i32;
    }

    extern "C" fn note(sig: i32) {
        CAUGHT.store(sig, Ordering::SeqCst);
    }

    pub fn watch() {
        // SIGHUP, SIGINT and SIGTERM have these numbers on every Unix.
        for sig in [1, 2, 15] {
            // SAFETY: the handler only stores to an atomic.
            unsafe {
                if signal(sig, note as extern "C" fn(i32) as Handler) == SIG_IGN {
                    // Started with `nohup` and the like: keep ignoring it.
                    signal(sig, SIG_IGN);
                }
            }
        }
    }

    pub fn caught() -> Option<i32> {
        Some(CAUGHT.load(Ordering::SeqCst)).filter(|&s| s != 0)
    }

    pub fn kill_group(pid: u32) {
        const SIGKILL: i32 = 9;
        // SAFETY: a plain system call; `pid` is a group this program made
        // and whose leader it has not waited for yet.
        unsafe {
            kill(-(pid as i32), SIGKILL);
        }
    }
}

#[cfg(not(unix))]
mod sys {
    pub fn watch() {}
    pub fn caught() -> Option<i32> {
        None
    }
    pub fn kill_group(_pid: u32) {}
}

/// From here on a request to stop is noted for [`caught`] instead of ending
/// pplc at once.
pub fn watch() {
    sys::watch()
}

/// The signal that asked pplc to stop, if one did.
pub fn caught() -> Option<i32> {
    sys::caught()
}

/// Stops a program that was started as the head of its own process group,
/// and the programs it started.
pub fn kill_group(pid: u32) {
    sys::kill_group(pid)
}
