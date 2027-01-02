//! Signals that tell the app to stop: the window was closed, the system shuts down,
//! somebody ran `kill`.
//!
//! Dying on the spot would leave the terminal in raw mode, and behind it an unpacking
//! tool still at work and half-written files. So a handler only takes note, and the
//! run loop cleans up and exits. While there is nothing to clean up, which is when the
//! terminal is not ours, the handler ends the process itself.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

use crate::terminal;

/// SIGINT and SIGQUIT can only come from outside: raw mode turns their keys off.
const SIGNALS: [libc::c_int; 4] = [libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM];

/// Seconds between two reminders. At the first one the run loop is woken once more,
/// as the signal may have come just before it began to wait for a key; at the second
/// it is not waited for any longer.
const PATIENCE: libc::c_uint = 1;

/// The signal that came first, or 0.
static RECEIVED: AtomicI32 = AtomicI32::new(0);
static REMINDED: AtomicBool = AtomicBool::new(false);

/// What a shell reports for a program ended by `signal`.
pub fn exit_code(signal: libc::c_int) -> u8 {
    u8::try_from(128 + signal).unwrap_or(1)
}

/// Only async-signal-safe calls are used.
extern "C" fn handle(signal: libc::c_int) {
    if signal == libc::SIGALRM {
        let received = RECEIVED.load(Ordering::SeqCst);
        if received == 0 {
            return; // somebody else's
        }
        if REMINDED.swap(true, Ordering::SeqCst) {
            die(received);
        }
    } else if !terminal::is_taken() {
        die(signal);
    } else if RECEIVED
        .compare_exchange(0, signal, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return; // already on it
    }
    // SAFETY: alarm is async-signal-safe.
    unsafe { libc::alarm(PATIENCE) };
}

fn die(signal: libc::c_int) {
    terminal::emergency_restore();
    // SAFETY: _exit is async-signal-safe.
    unsafe { libc::_exit(exit_code(signal).into()) };
}

/// Start reacting to the signals. Without `SA_RESTART`, so that they interrupt the
/// wait for a key.
pub fn observe() {
    for signal in SIGNALS.into_iter().chain([libc::SIGALRM]) {
        // SAFETY: the handler only does what a handler may.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = handle as *const () as usize;
            libc::sigemptyset(&mut action.sa_mask);
            action.sa_flags = 0;
            libc::sigaction(signal, &action, std::ptr::null_mut());
        }
    }
}

/// Whether one of the signals has come.
pub fn is_pending() -> bool {
    RECEIVED.load(Ordering::SeqCst) != 0
}

/// The signal to stop for, if one has come. Cleaning up may then take its time.
pub fn take() -> Option<libc::c_int> {
    let signal = RECEIVED.load(Ordering::SeqCst);
    if signal == 0 {
        return None;
    }
    // SAFETY: alarm has no preconditions.
    unsafe { libc::alarm(0) };
    Some(signal)
}
