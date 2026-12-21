//! Filesystem locations shared with the Electron v2.2.0 app.

use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub home: PathBuf,
    pub config_dir: PathBuf,
    pub config_path: PathBuf,
    pub cache_dir: PathBuf,
    pub thumbnail_dir: PathBuf,
    pub active_state_path: PathBuf,
    pub stable_icon_path: PathBuf,
    pub default_wallpaper_dir: PathBuf,
    pub autostart_path: PathBuf,
}

impl Paths {
    pub fn from_home(home: &Path) -> Paths {
        let config_dir = home.join(".config").join("wallpaper-shuffler");
        let cache_dir = home.join(".cache").join("wallpaper-shuffler");
        Paths {
            home: home.to_path_buf(),
            config_path: config_dir.join("config.json"),
            thumbnail_dir: cache_dir.join("thumbnails"),
            active_state_path: cache_dir.join("active-state.json"),
            stable_icon_path: config_dir.join("icon.png"),
            default_wallpaper_dir: home
                .join("Pictures")
                .join("Wallpapers")
                .join("Double Screen"),
            autostart_path: home
                .join(".config")
                .join("autostart")
                .join("wallpaper-shuffler.desktop"),
            config_dir,
            cache_dir,
        }
    }

    /// Uses `$HOME`.
    pub fn from_env() -> Paths {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        Paths::from_home(&home)
    }

    /// Creates the config, cache and thumbnail directories.
    pub fn ensure_dirs(&self) -> io::Result<()> {
        std::fs::create_dir_all(&self.config_dir)?;
        std::fs::create_dir_all(&self.cache_dir)?;
        std::fs::create_dir_all(&self.thumbnail_dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_from_home_match_electron() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let p = Paths::from_home(home);
        let cache = home.join(".cache/wallpaper-shuffler");
        assert_eq!(p.home, home);
        assert_eq!(
            p.config_path,
            home.join(".config/wallpaper-shuffler/config.json")
        );
        assert_eq!(p.config_dir, home.join(".config/wallpaper-shuffler"));
        assert_eq!(p.cache_dir, cache);
        assert_eq!(p.thumbnail_dir, cache.join("thumbnails"));
        assert_eq!(p.active_state_path, cache.join("active-state.json"));
        assert_eq!(p.stable_icon_path, p.config_dir.join("icon.png"));
        assert_eq!(
            p.default_wallpaper_dir,
            home.join("Pictures/Wallpapers/Double Screen")
        );
        assert_eq!(
            p.autostart_path,
            home.join(".config/autostart/wallpaper-shuffler.desktop")
        );
        p.ensure_dirs().unwrap();
        assert!(p.thumbnail_dir.is_dir() && p.config_dir.is_dir());
    }
}
