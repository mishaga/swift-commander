//! A tool at work.

use std::io;
use std::process::{Child, ChildStdout, Command, ExitStatus};

/// A program running alongside the app. Dropping it stops the program.
pub struct Tool {
    child: Child,
    has_ended: bool,
}

impl Tool {
    /// Start a command made by `super::command`, which gives it a process group.
    pub fn start(command: &mut Command) -> Option<Tool> {
        let child = command.spawn().ok()?;
        Some(Tool {
            child,
            has_ended: false,
        })
    }

    /// Its standard output, if that is a pipe. It can be had once.
    pub fn take_output(&mut self) -> Option<ChildStdout> {
        self.child.stdout.take()
    }

    /// `None` while it is running.
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        let status = self.child.try_wait()?;
        self.has_ended = status.is_some();
        Ok(status)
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
