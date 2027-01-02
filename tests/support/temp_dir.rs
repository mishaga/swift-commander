//! A scratch directory that removes itself. Shared by the unit tests (through
//! `src/test_support.rs`) and the end-to-end ones.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new() -> TempDir {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("sc-test-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        TempDir { path }
    }

    pub fn path(&self) -> String {
        self.join("").trim_end_matches('/').to_string()
    }

    /// The path of `name` inside the directory, whether or not it exists.
    pub fn join(&self, name: &str) -> String {
        self.path.join(name).to_str().unwrap().to_string()
    }

    /// Create a file, along with the directories leading to it.
    pub fn file(&self, name: &str, content: impl AsRef<[u8]>) -> String {
        let path = self.join(name);
        fs::create_dir_all(Path::new(&path).parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    pub fn dir(&self, name: &str) -> String {
        let path = self.join(name);
        fs::create_dir_all(&path).unwrap();
        path
    }

    pub fn symlink(&self, target: &str, name: &str) -> String {
        let path = self.join(name);
        std::os::unix::fs::symlink(target, &path).unwrap();
        path
    }

    /// Have the file copied byte by byte, for a test of what happens meanwhile. On Linux that
    /// is up to the filesystem: the usual ones for temporary files have no clones.
    pub fn forbid_cloning(&self, name: &str) {
        if cfg!(target_os = "macos") {
            let mut chflags = std::process::Command::new("/usr/bin/chflags");
            let status = chflags.arg("nodump").arg(self.join(name)).status();
            assert!(status.unwrap().success());
        }
    }

    pub fn chmod(&self, name: &str, mode: u32) {
        fs::set_permissions(self.join(name), fs::Permissions::from_mode(mode)).unwrap();
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // A test that takes permissions away gives them back before it ends, so
        // a failure here only means the test itself has already failed.
        let _ = fs::remove_dir_all(&self.path);
    }
}
