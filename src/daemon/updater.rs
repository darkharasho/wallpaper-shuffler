//! Updater view logic: the simulated timeline (`WALLPAPER_SHUFFLER_FAKE_UPDATES`) and the
//! mapping of real updater events onto the view, plus the worker thread that feeds them from
//! GitHub (`crate::update`).

use std::sync::atomic::{AtomicBool, Ordering};

use crate::daemon::state::{DaemonEvent, UpdaterEvent};
use crate::daemon::workers::Sink;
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
            // main.js:1040-1047: an error clears progress and both update flags.
            view.progress_percent = None;
            view.update_available = false;
            view.update_downloaded = false;
            view.status = format!("Error: {m}");
            view.error = Some(m.clone());
        }
    }
}

/// Emits a download percentage only when its rounded value changes (main.js `download-progress`).
#[derive(Default)]
pub struct PercentGate(Option<u64>);

impl PercentGate {
    /// The rounded percent to report for `done` of `total`, or `None` when unchanged or the
    /// total is unknown.
    pub fn next(&mut self, done: u64, total: Option<u64>) -> Option<f64> {
        let total = total.filter(|t| *t > 0)?;
        let pct = ((done as f64 / total as f64) * 100.0).round().clamp(0.0, 100.0) as u64;
        (self.0 != Some(pct)).then(|| {
            self.0 = Some(pct);
            pct as f64
        })
    }
}

static RUNNING: AtomicBool = AtomicBool::new(false);

/// Starts the check-and-download worker unless one is already running (`StartUpdateCheck`).
pub fn start_check(sink: Sink) {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("updater".into())
        .spawn(move || {
            // Reset even if the worker panics, so checks keep working this session.
            struct Reset;
            impl Drop for Reset {
                fn drop(&mut self) {
                    RUNNING.store(false, Ordering::SeqCst);
                }
            }
            let _reset = Reset;
            let emit = |e: UpdaterEvent| sink(DaemonEvent::Updater(e));
            emit(UpdaterEvent::Checking);
            match check_and_download(&emit) {
                Ok(()) => {}
                Err(e) => emit(UpdaterEvent::Error(e.to_string())),
            }
        });
    if spawned.is_err() {
        RUNNING.store(false, Ordering::SeqCst);
    }
}

fn check_and_download(emit: &dyn Fn(UpdaterEvent)) -> std::io::Result<()> {
    let Some(release) = crate::update::check(env!("CARGO_PKG_VERSION"))? else {
        emit(UpdaterEvent::UpToDate);
        return Ok(());
    };
    emit(UpdaterEvent::Found);
    let mut gate = PercentGate::default();
    let path = crate::update::install(&release, &mut |done, total| {
        if let Some(p) = gate.next(done, total) {
            emit(UpdaterEvent::Progress(p));
        }
    })?;
    emit(UpdaterEvent::Downloaded(path));
    Ok(())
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

    #[test]
    fn updater_events_map_to_view() {
        let mut v = UpdaterView {
            is_supported: true,
            error: Some("old".into()),
            ..Default::default()
        };
        apply_updater_event(&mut v, &UpdaterEvent::Checking);
        assert_eq!(v.status, "Checking for updates...");
        assert_eq!(v.error, None);
        apply_updater_event(&mut v, &UpdaterEvent::UpToDate);
        assert_eq!(v.status, "App is up to date.");
        apply_updater_event(&mut v, &UpdaterEvent::Found);
        assert_eq!(v.status, "Update available.");
        assert!(v.update_available);
        apply_updater_event(&mut v, &UpdaterEvent::Progress(57.3));
        assert_eq!(v.status, "Downloading update...");
        assert_eq!(v.progress_percent, Some(57.3));
        apply_updater_event(&mut v, &UpdaterEvent::Downloaded("/x".into()));
        assert_eq!(v.status, "Update ready to install.");
        assert!(v.update_downloaded);
        assert_eq!(v.progress_percent, None);
        apply_updater_event(&mut v, &UpdaterEvent::Progress(3.0));
        apply_updater_event(&mut v, &UpdaterEvent::Error("x".into()));
        assert!(!v.update_available && !v.update_downloaded && v.progress_percent.is_none());
        assert_eq!(v.status, "Error: x");
        assert_eq!(v.error.as_deref(), Some("x"));
        assert!(v.is_supported);
    }

    #[test]
    fn progress_emits_only_when_the_rounded_percent_changes() {
        let mut g = PercentGate::default();
        assert_eq!(g.next(1, None), None);
        assert_eq!(g.next(0, Some(1000)), Some(0.0));
        assert_eq!(g.next(1, Some(1000)), None); // 0.1% -> 0
        assert_eq!(g.next(5, Some(1000)), Some(1.0)); // 0.5% -> 1
        assert_eq!(g.next(14, Some(1000)), None); // 1.4% -> 1
        assert_eq!(g.next(573, Some(1000)), Some(57.0));
        assert_eq!(g.next(1000, Some(1000)), Some(100.0));
        assert_eq!(g.next(1000, Some(1000)), None);
    }
}
