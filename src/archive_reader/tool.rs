//! A tool at work.

use std::io;
use std::os::fd::AsRawFd;
use std::process::{Child, ChildStderr, ChildStdout, Command, ExitStatus};

use crate::utils::fs_util;

/// Most bytes read at a time from the standard error. A pipe holds no more.
const CHUNK_SIZE: usize = 64 * 1024;
/// How often to read at most before something else gets its turn.
const ROUNDS: usize = 16;
/// How much of the complaints is kept, from the end.
const MAX_COMPLAINT: usize = 64 * 1024;

/// A program running alongside the app. Dropping it stops the program.
pub struct Tool {
    child: Child,
    has_ended: bool,
    /// Its standard error, if that is a pipe, and what has come out of it. Not a file: on
    /// a full disk just the complaint about that would be lost.
    stderr: Option<ChildStderr>,
    complaint: Vec<u8>,
}

impl Tool {
    /// Start a command made by `super::command`, which gives it a process group.
    pub fn start(command: &mut Command) -> Option<Tool> {
        let mut child = command.spawn().ok()?;
        Some(Tool {
            stderr: child.stderr.take(),
            complaint: Vec::new(),
            child,
            has_ended: false,
        })
    }

    /// Its standard output, if that is a pipe. It can be had once.
    pub fn take_output(&mut self) -> Option<ChildStdout> {
        self.child.stdout.take()
    }

    /// `None` while it is running. To be called again and again: a tool with much to
    /// complain about waits until that is read.
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        let status = self.child.try_wait()?;
        self.has_ended = status.is_some();
        self.listen();
        Ok(status)
    }

    /// What it has complained about so far, or the end of that.
    pub fn complaint(&self) -> &[u8] {
        &self.complaint
    }

    /// Read what is on its standard error, without waiting for more.
    fn listen(&mut self) {
        for _ in 0..ROUNDS {
            let Some(stderr) = self.stderr.as_mut().filter(|s| is_ready(*s, 0)) else {
                return;
            };
            let mut buffer = vec![0; CHUNK_SIZE];
            let count = fs_util::read(stderr, &mut buffer).unwrap_or(0);
            if count == 0 {
                self.stderr = None;
            }
            self.complaint.extend(&buffer[..count]);
            let excess = self.complaint.len().saturating_sub(MAX_COMPLAINT);
            self.complaint.drain(..excess); // the reason for giving up comes last
        }
    }
}

impl Drop for Tool {
    fn drop(&mut self) {
        if self.has_ended {
            return;
        }
        // The whole group: GNU tar has a decompressor working for it.
        // SAFETY: the child is not waited for yet, so the id is still its own.
        unsafe { libc::kill(-(self.child.id() as libc::pid_t), libc::SIGKILL) };
        let _ = self.child.wait();
    }
}

/// Whether reading from `source` would not block, be it because that is at its end. Waits
/// for that for up to `wait_ms`.
pub fn is_ready(source: &impl AsRawFd, wait_ms: libc::c_int) -> bool {
    let mut poll = libc::pollfd {
        fd: source.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: `poll` is one valid entry, and the descriptor is open.
    unsafe { libc::poll(&mut poll, 1, wait_ms) > 0 }
}
