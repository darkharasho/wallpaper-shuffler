//! Updater view logic: the simulated timeline (`WALLPAPER_SHUFFLER_FAKE_UPDATES`) and the
//! mapping of real updater events onto the view. The real source arrives in Task 17.

use crate::daemon::state::UpdaterEvent;
use crate::ipc::proto::UpdaterView;

/// Elapsed ms after which each simulated step happens (main.js:128-160).
pub const FAKE_STEPS_MS: [i64; 5] = [900, 1600, 2200, 2800, 3400];

/// The simulated updater state `elapsed_ms` after a check started.
pub fn fake_view(elapsed_ms: i64) -> UpdaterView {
    let base = UpdaterView {
        is_supported: true,
        ..Default::default()
    };
    let downloading = |percent: f64| UpdaterView {
        status: "Downloading update...".into(),
        progress_percent: Some(percent),
        update_available: true,
        ..base.clone()
    };
    if elapsed_ms >= FAKE_STEPS_MS[4] {
        UpdaterView {
            status: "Update ready to install.".into(),
            update_available: true,
            update_downloaded: true,
            ..base
        }
    } else if elapsed_ms >= FAKE_STEPS_MS[3] {
        downloading(100.0)
    } else if elapsed_ms >= FAKE_STEPS_MS[2] {
        downloading(57.0)
    } else if elapsed_ms >= FAKE_STEPS_MS[1] {
        downloading(18.0)
    } else if elapsed_ms >= FAKE_STEPS_MS[0] {
        UpdaterView {
            status: "Update available.".into(),
            update_available: true,
            ..base
        }
    } else {
        UpdaterView {
            status: "Checking for updates...".into(),
            ..base
        }
    }
}

/// Folds a real updater event into the view (main.js:1010-1060).
pub fn apply_updater_event(view: &mut UpdaterView, ev: &UpdaterEvent) {
    view.error = None;
    view.progress_percent = None;
    view.update_available = false;
    view.update_downloaded = false;
    match ev {
        UpdaterEvent::Checking => view.status = "Checking for updates...".into(),
        UpdaterEvent::UpToDate => view.status = "App is up to date.".into(),
        UpdaterEvent::Found => {
            view.status = "Update available.".into();
            view.update_available = true;
        }
        UpdaterEvent::Progress(p) => {
            view.status = "Downloading update...".into();
            view.progress_percent = Some(*p);
            view.update_available = true;
        }
        UpdaterEvent::Downloaded(_) => {
            view.status = "Update ready to install.".into();
            view.update_available = true;
            view.update_downloaded = true;
        }
        UpdaterEvent::Error(m) => {
            view.status = format!("Error: {m}");
            view.error = Some(m.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_update_timeline() {
        assert_eq!(fake_view(0).status, "Checking for updates...");
        assert_eq!(fake_view(899).status, "Checking for updates...");
        let v = fake_view(900);
        assert_eq!(v.status, "Update available.");
        assert!(v.update_available && !v.update_downloaded && v.progress_percent.is_none());
        let v = fake_view(1600);
        assert_eq!(v.status, "Downloading update...");
        assert_eq!(v.progress_percent, Some(18.0));
        assert_eq!(fake_view(2200).progress_percent, Some(57.0));
        assert_eq!(fake_view(2800).progress_percent, Some(100.0));
        let v = fake_view(3400);
        assert_eq!(v.status, "Update ready to install.");
        assert!(v.update_downloaded && v.update_available && v.progress_percent.is_none());
        assert!(v.is_supported);
        assert_eq!(fake_view(99_999), v);
    }
}
