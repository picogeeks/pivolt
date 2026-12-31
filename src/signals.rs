//! Lightweight POSIX termination signal handling (`SIGINT`, `SIGTERM`, `SIGHUP`).
//!
//! Sets an async-signal-safe atomic flag so both the TUI and headless CSV logger can
//! tear down alt-screen and restore hardware defaults (AUTO fan, CPU governor) cleanly.

use std::sync::atomic::{AtomicBool, Ordering};

static TERMINATED: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_term_signal(_sig: libc::c_int) {
    TERMINATED.store(true, Ordering::SeqCst);
}

pub fn reset_terminated() {
    TERMINATED.store(false, Ordering::SeqCst);
}

pub fn is_terminated() -> bool {
    TERMINATED.load(Ordering::SeqCst)
}

pub fn install_termination_handlers() {
    reset_terminated();
    #[cfg(unix)]
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = handle_term_signal as *const () as usize;
        libc::sigemptyset(&mut sa.sa_mask);
        // Leave SA_RESTART unset so blocking sleeps/polls wake promptly on signal delivery.
        sa.sa_flags = 0;
        for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            libc::sigaction(sig, &sa, std::ptr::null_mut());
        }
    }
}
