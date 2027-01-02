//! A second filesystem, for what depends on there being one.

use std::os::unix::fs::MetadataExt;
use std::process::Command;

use crate::temp_dir::TempDir;

/// A directory on a filesystem other than the temporary one.
pub struct OtherFilesystem {
    pub path: String,
    /// Holds the disk image and its mount point on macOS.
    image: Option<TempDir>,
}

impl OtherFilesystem {
    /// `None` if there is no second one here.
    pub fn new() -> Option<OtherFilesystem> {
        if cfg!(target_os = "macos") {
            let image = TempDir::new();
            let (file, path) = (image.join("disk.dmg"), image.dir("mount"));
            hdiutil(&["create", "-size", "4m", "-fs", "HFS+", &file]);
            hdiutil(&["attach", "-nobrowse", "-mountpoint", &path, &file]);
            return Some(OtherFilesystem {
                path,
                image: Some(image),
            });
        }
        let device = |path: &str| std::fs::metadata(path).map(|m| m.dev()).ok();
        let shared = device("/dev/shm")?;
        let temp = std::env::temp_dir();
        if device(temp.to_str()?) == Some(shared) {
            return None;
        }
        let path = format!("/dev/shm/sc-test-{}", std::process::id());
        std::fs::create_dir(&path).ok()?;
        Some(OtherFilesystem { path, image: None })
    }
}

impl Drop for OtherFilesystem {
    fn drop(&mut self) {
        if self.image.is_some() {
            hdiutil(&["detach", "-force", &self.path]);
        } else {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

fn hdiutil(args: &[&str]) {
    let output = Command::new("hdiutil").args(args).output().unwrap();
    assert!(output.status.success(), "hdiutil {args:?}: {output:?}");
}
