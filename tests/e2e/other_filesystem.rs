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
            let path = image.dir("mount");
            return Some(OtherFilesystem::mount(image, path));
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

    /// One mounted at `path`, an empty directory. Only on macOS: elsewhere that takes root.
    #[cfg(target_os = "macos")]
    pub fn mounted_at(path: String) -> OtherFilesystem {
        OtherFilesystem::mount(TempDir::new(), path)
    }

    fn mount(image: TempDir, path: String) -> OtherFilesystem {
        let file = image.join("disk.dmg");
        hdiutil(&["create", "-size", "4m", "-fs", "HFS+", &file]);
        hdiutil(&["attach", "-nobrowse", "-mountpoint", &path, &file]);
        OtherFilesystem {
            path,
            image: Some(image),
        }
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
