//! End-to-end tests: the real binary in a pseudo-terminal, driven by key bytes
//! and judged by what a terminal would show.

mod archives;
mod browser;
mod commands;
mod copying;
mod files;
mod grid;
mod keys;
mod lifecycle;
mod other_filesystem;
mod screen;
mod session;
mod settings;
#[path = "../support/temp_dir.rs"]
mod temp_dir;
#[cfg(target_os = "macos")]
mod trash;
mod viewer;
mod world;
