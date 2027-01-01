//! `sc` — a two-panel terminal file manager (à la Norton Commander).

mod app;
mod archive_reader;
mod arguments;
mod components;
mod dialogs;
mod file_item;
mod file_viewer;
mod panel;
mod settings;
mod sorting;
mod terminal;
#[cfg(test)]
mod test_support;
mod utils;
mod version;

use std::io::IsTerminal;
use std::process::ExitCode;

use app::App;
use arguments::Request;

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

fn main() -> ExitCode {
    // Answer the informational flags before touching the TTY, so `sc --version`
    // works even when stdout is piped or redirected.
    let directory = match arguments::parse(std::env::args_os().skip(1)) {
        Ok(Request::Run { directory }) => directory,
        Ok(Request::Help) => {
            print!("{}", arguments::HELP);
            return ExitCode::SUCCESS;
        }
        Ok(Request::Version) => {
            println!("sc {}", version::CURRENT);
            return ExitCode::SUCCESS;
        }
        Err(problem) => {
            eprintln!("sc: {problem}\nTry 'sc --help'.");
            return ExitCode::from(2);
        }
    };
    let directory = match directory.as_deref().map(arguments::resolve).transpose() {
        Ok(directory) => directory,
        Err(problem) => {
            eprintln!("sc: {problem}");
            return ExitCode::FAILURE;
        }
    };
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        eprintln!("sc: standard input and output must be a terminal");
        return ExitCode::FAILURE;
    }

    unsafe {
        libc::signal(libc::SIGTERM, handle_terminate as *const () as usize);
    }

    restore_terminal_on_panic();

    let mut app = App::new();
    if let Some(directory) = directory {
        app.open_directory(&directory);
    }
    app.run();
    ExitCode::SUCCESS
}
