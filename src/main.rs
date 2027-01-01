//! `sc` — a two-panel terminal file manager (à la Norton Commander).

mod app;
mod archive_reader;
mod components;
mod dialogs;
mod file_item;
mod file_viewer;
mod panel;
mod settings;
mod terminal;
#[cfg(test)]
mod test_support;
mod utils;
mod version;

use app::App;

/// Give the terminal back if the process is terminated externally. Only
/// async-signal-safe calls are used.
extern "C" fn handle_terminate(_signal: libc::c_int) {
    terminal::emergency_restore();
    unsafe { libc::_exit(0) };
}

/// Give the terminal back before a panic is reported: on the alternate screen
/// the message would vanish, and the shell would be left in raw mode.
fn restore_terminal_on_panic() {
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        terminal::emergency_restore();
        report(info);
    }));
}

fn main() {
    // Handle informational flags before touching the TTY, so `sc --version`
    // works even when stdout is piped or redirected.
    if std::env::args()
        .skip(1)
        .any(|arg| arg == "--version" || arg == "-v")
    {
        println!("sc {}", version::CURRENT);
        return;
    }

    unsafe {
        libc::signal(libc::SIGTERM, handle_terminate as *const () as usize);
    }

    restore_terminal_on_panic();

    App::new().run();
}
