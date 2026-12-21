//! The one-time "still running in the tray" notification (main.js:793-805).

use std::path::PathBuf;

use crate::core::config::{self, Config};
use crate::core::paths::Paths;

pub const HINT_BODY: &str = "Still running in the tray. Right-click the tray icon to quit.";

/// Sets and persists `hasShownTrayHint`; true when the notification should show now.
pub fn tray_hint_once(cfg: &mut Config, paths: &Paths) -> bool {
    if cfg.has_shown_tray_hint {
        return false;
    }
    cfg.has_shown_tray_hint = true;
    let _ = config::persist(cfg, paths);
    true
}

/// Shows the hint on a background thread; errors (no notification server) are ignored.
pub fn show_hint(icon: PathBuf) {
    let _ = std::thread::Builder::new()
        .name("tray-hint".into())
        .spawn(move || {
            let _ = notify_rust::Notification::new()
                .appname("Wallpaper Shuffler")
                .summary("Wallpaper Shuffler")
                .body(HINT_BODY)
                .icon(&icon.to_string_lossy())
                .show();
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_hint_only_once() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(home.path());
        paths.ensure_dirs().unwrap();
        let mut cfg = config::load(&paths);
        assert!(!cfg.has_shown_tray_hint);
        assert!(tray_hint_once(&mut cfg, &paths));
        assert!(cfg.has_shown_tray_hint);
        let text = std::fs::read_to_string(&paths.config_path).unwrap();
        assert!(text.contains("\"hasShownTrayHint\": true"), "{text}");
        assert!(!tray_hint_once(&mut cfg, &paths));
        // a fresh process reads the persisted flag
        let mut again = config::load(&paths);
        assert!(!tray_hint_once(&mut again, &paths));
    }
}
