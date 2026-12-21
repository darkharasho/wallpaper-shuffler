//! Test helpers: a scripted `Desktop` and a temp-HOME library fixture (cfg(test) only).

use std::path::PathBuf;
use std::sync::Mutex;

use crate::core::paths::Paths;
use crate::plasma::{DependencyStatus, Desktop, NOT_READY_MESSAGE, READY_MESSAGE};

pub struct FakeDesktop {
    pub ready: bool,
    pub fail: Option<String>,
    pub calls: Mutex<Vec<(String, String)>>,
}

impl FakeDesktop {
    pub fn new() -> Self {
        FakeDesktop {
            ready: true,
            fail: None,
            calls: Mutex::new(Vec::new()),
        }
    }

    pub fn failing(msg: &str) -> Self {
        FakeDesktop {
            fail: Some(msg.to_string()),
            ..Self::new()
        }
    }

    pub fn calls(&self) -> Vec<(String, String)> {
        self.calls.lock().unwrap().clone()
    }
}

impl Desktop for FakeDesktop {
    fn status(&self) -> DependencyStatus {
        DependencyStatus {
            ready: self.ready,
            message: if self.ready {
                READY_MESSAGE
            } else {
                NOT_READY_MESSAGE
            }
            .to_string(),
        }
    }

    fn apply(&self, left_url: &str, right_url: &str) -> Result<(), String> {
        if let Some(e) = &self.fail {
            return Err(e.clone());
        }
        self.calls
            .lock()
            .unwrap()
            .push((left_url.to_string(), right_url.to_string()));
        Ok(())
    }
}

pub struct Fixture {
    pub tmp: tempfile::TempDir,
    pub paths: Paths,
    /// `a.png`, `b.png`, `c.png` in the default wallpaper dir (name-ascending order).
    pub images: Vec<PathBuf>,
}

/// A temp HOME with three tiny PNGs in the default wallpaper directory.
pub fn fixture() -> Fixture {
    let (tmp, paths) = temp_home_with_library(3);
    let images = ["a.png", "b.png", "c.png"]
        .iter()
        .map(|n| paths.default_wallpaper_dir.join(n))
        .collect();
    Fixture { tmp, paths, images }
}

/// A temp HOME with `n` tiny PNGs (`a.png`, `b.png`, ...; at most 26) in the default
/// wallpaper directory.
pub fn temp_home_with_library(n: usize) -> (tempfile::TempDir, Paths) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::from_home(tmp.path());
    paths.ensure_dirs().unwrap();
    std::fs::create_dir_all(&paths.default_wallpaper_dir).unwrap();
    for i in 0..n {
        let name = format!("{}.png", (b'a' + i as u8) as char);
        image::RgbImage::from_pixel(4, 2, image::Rgb([10, 20, 30]))
            .save(paths.default_wallpaper_dir.join(name))
            .unwrap();
    }
    (tmp, paths)
}

pub fn ready() -> DependencyStatus {
    DependencyStatus {
        ready: true,
        message: READY_MESSAGE.to_string(),
    }
}

pub fn not_ready() -> DependencyStatus {
    DependencyStatus {
        ready: false,
        message: NOT_READY_MESSAGE.to_string(),
    }
}
