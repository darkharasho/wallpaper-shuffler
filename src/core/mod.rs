//! Core state and operations: the apply pipeline, rotation jobs, timer arming and settings.
//! GPUI-free; the daemon drives it. `begin_*` / `*_job` run on the state owner's thread,
//! `run_apply` does the slow work off-thread, `finish_apply` folds the result back in.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::imaging::{SplitOutput, cleanup_generated, split_wallpaper};
use crate::plasma::{DependencyStatus, Desktop, NOT_READY_MESSAGE};

use self::active_state::{
    ActiveWrite, patch_active_applied_at, read_active_state, write_active_state,
};
use self::config::{Config, RotationMode, SettingsPatch};
use self::js::{file_url, resolve_path};
use self::library::WallpaperItem;
use self::paths::Paths;
use self::rotation::{
    StartupAction, mark_recent, next_delay_ms, sequential_index, shuffle_index, startup_action,
};

pub mod active_state;
pub mod autostart;
pub mod config;
pub mod format;
pub mod js;
pub mod library;
pub mod paths;
pub mod rotation;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ApplyKind {
    User { reason: &'static str },
    Restore,
    CatchUp { corrected_at: f64 },
}

impl ApplyKind {
    fn reason(self) -> &'static str {
        match self {
            ApplyKind::User { reason } => reason,
            ApplyKind::Restore => "startup-restore",
            ApplyKind::CatchUp { .. } => "auto-rotate (catch-up)",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApplyJob {
    pub source: PathBuf,
    pub kind: ApplyKind,
    pub applied_at: f64,
    pub cache_dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApplyDone {
    pub source: PathBuf,
    pub split: SplitOutput,
    pub kind: ApplyKind,
    pub applied_at: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsOutcome {
    pub reset_delay: bool,
    pub autostart_changed: bool,
    /// Set when writing config.json failed; the in-memory change is kept (as v2 did).
    pub save_error: Option<String>,
}

fn save_error(e: std::io::Error) -> String {
    format!("Unable to save settings: {e}")
}

#[derive(Debug, Clone, PartialEq)]
pub struct CurrentRecord {
    pub name: String,
    pub path: PathBuf,
    pub size: Option<u64>,
    pub thumb: Option<PathBuf>,
}

pub struct Core {
    pub paths: Paths,
    pub config: Config,
    pub library: Arc<Vec<WallpaperItem>>,
    pub current_source: Option<PathBuf>,
    pub current_uri: Option<String>,
    pub current_files: Vec<PathBuf>,
    pub last_applied_at: Option<f64>,
    pub recent: Vec<PathBuf>,
    pub is_applying: bool,
    pub deps: DependencyStatus,
    pub last_error: Option<String>,
    pub next_run_at: Option<i64>,
}

fn cwd() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"))
}

impl Core {
    /// Bootstrap state (main.js:1101-1115): config, active state, library, `lastAppliedPath` fallback.
    pub fn load(paths: Paths, deps: DependencyStatus) -> Core {
        let _ = paths.ensure_dirs();
        let config = config::load(&paths);
        let mut core = Core {
            config,
            library: Arc::new(Vec::new()),
            current_source: None,
            current_uri: None,
            current_files: Vec::new(),
            last_applied_at: None,
            recent: Vec::new(),
            is_applying: false,
            deps,
            last_error: None,
            next_run_at: None,
            paths,
        };
        if let Some(active) = read_active_state(&core.paths) {
            core.current_source = active
                .source_path
                .or_else(|| core.config.last_applied_path.clone());
            core.current_files = active.output_files;
            core.current_uri = active.current_wallpaper_uri;
            core.last_applied_at = active.applied_at.or(core.config.last_applied_at);
        }
        core.refresh_library();
        if core.current_source.is_none()
            && let Some(p) = core.config.last_applied_path.clone()
            && p.exists()
        {
            core.current_source = Some(p);
            core.last_applied_at = core.config.last_applied_at;
        }
        core
    }

    /// Rescans the wallpaper folder; clears a current wallpaper that is no longer in it.
    pub fn refresh_library(&mut self) {
        let mut items = library::scan(&self.config.wallpaper_dir, &self.paths.thumbnail_dir);
        library::sort(&mut items, self.config.sort_mode);
        self.library = Arc::new(items);
        if let Some(cur) = &self.current_source
            && !self.library.iter().any(|i| &i.path == cur)
        {
            self.current_source = None;
            self.current_uri = None;
        }
    }

    /// Validates and claims the apply slot (`applyWallpaperFromPath` up to the desktop call).
    pub fn begin_apply(
        &mut self,
        source: &Path,
        kind: ApplyKind,
        now: i64,
    ) -> Result<ApplyJob, String> {
        if self.is_applying {
            return Err("Wallpaper update already in progress".into());
        }
        if !self.deps.ready {
            return Err(if self.deps.message.is_empty() {
                NOT_READY_MESSAGE.to_string()
            } else {
                self.deps.message.clone()
            });
        }
        if source.to_string_lossy().trim().is_empty() {
            return Err("Invalid wallpaper path".into());
        }
        let resolved = resolve_path(&source.to_string_lossy(), &cwd());
        if !resolved.exists() {
            return Err("Wallpaper file no longer exists".into());
        }
        let applied_at = match kind {
            ApplyKind::Restore => {
                // `state.lastAppliedAt || config.lastAppliedAt || Date.now()`
                let truthy = |v: &f64| *v != 0.0 && !v.is_nan();
                self.last_applied_at
                    .filter(truthy)
                    .or(self.config.last_applied_at.filter(truthy))
                    .unwrap_or(now as f64)
            }
            _ => {
                self.last_error = None;
                self.last_applied_at = Some(now as f64);
                now as f64
            }
        };
        self.is_applying = true;
        Ok(ApplyJob {
            source: resolved,
            kind,
            applied_at,
            cache_dir: self.paths.cache_dir.clone(),
        })
    }

    /// Folds the outcome of `run_apply` into the state and releases the apply slot.
    pub fn finish_apply(&mut self, result: Result<ApplyDone, String>) -> Result<(), String> {
        self.is_applying = false;
        let done = match result {
            Ok(d) => d,
            Err(e) => {
                // A failed startup restore keeps an earlier error (`lastError || message`).
                self.last_error.get_or_insert_with(|| e.clone());
                return Err(e);
            }
        };
        self.finish_ok(&done).inspect_err(|e| {
            self.last_error = Some(e.clone());
        })
    }

    fn finish_ok(&mut self, done: &ApplyDone) -> Result<(), String> {
        let left = done.split.left.clone();
        let right = done.split.right.clone();
        let uri = file_url(&left);
        self.current_source = Some(done.source.clone());
        self.current_uri = Some(uri.clone());
        self.current_files = vec![left.clone(), right.clone()];
        let io = |e: std::io::Error| e.to_string();
        write_active_state(
            &self.paths,
            &ActiveWrite {
                source_path: Some(done.source.clone()),
                output_files: [left.clone(), right.clone()],
                current_wallpaper_uri: uri,
                applied_at: done.applied_at,
                reason: done.kind.reason().to_string(),
            },
        )
        .map_err(io)?;
        cleanup_generated(&self.paths.cache_dir, &[left, right]);
        if matches!(done.kind, ApplyKind::Restore) {
            return Ok(());
        }
        mark_recent(&mut self.recent, &done.source, self.library.len());
        self.config.last_applied_path = Some(done.source.clone());
        self.config.last_applied_at = self.last_applied_at;
        config::persist(&self.config, &self.paths).map_err(io)?;
        if let ApplyKind::CatchUp { corrected_at } = done.kind {
            self.last_applied_at = Some(corrected_at);
            self.config.last_applied_at = Some(corrected_at);
            config::persist(&self.config, &self.paths).map_err(io)?;
            patch_active_applied_at(&self.paths, corrected_at).map_err(io)?;
        }
        Ok(())
    }

    fn shuffle_target(&self, rng: &mut dyn FnMut(usize) -> usize) -> Result<PathBuf, String> {
        let i = shuffle_index(
            &self.library,
            self.current_source.as_deref(),
            &self.recent,
            self.config.avoid_immediate_repeats,
            rng,
        )?;
        Ok(self.library[i].path.clone())
    }

    fn sequential_target(&self, offset: i64) -> Result<PathBuf, String> {
        let i = sequential_index(&self.library, self.current_source.as_deref(), offset)?;
        Ok(self.library[i].path.clone())
    }

    pub fn shuffle_job(
        &mut self,
        now: i64,
        rng: &mut dyn FnMut(usize) -> usize,
    ) -> Result<ApplyJob, String> {
        let target = self.shuffle_target(rng)?;
        self.begin_apply(&target, ApplyKind::User { reason: "shuffle" }, now)
    }

    pub fn cycle_job(&mut self, direction: i64, now: i64) -> Result<ApplyJob, String> {
        let target = self.sequential_target(direction)?;
        let reason = if direction >= 0 { "next" } else { "previous" };
        self.begin_apply(&target, ApplyKind::User { reason }, now)
    }

    pub fn rotation_job(
        &mut self,
        now: i64,
        rng: &mut dyn FnMut(usize) -> usize,
    ) -> Result<ApplyJob, String> {
        let target = match self.config.rotation_mode {
            RotationMode::Sequential => self.sequential_target(1)?,
            RotationMode::Shuffle => self.shuffle_target(rng)?,
        };
        self.begin_apply(
            &target,
            ApplyKind::User {
                reason: "auto-rotate",
            },
            now,
        )
    }

    /// The startup catch-up or restore (main.js:1117-1150). A catch-up that cannot start falls
    /// back to the restore, as in v2.2.0, keeping its error as `last_error`.
    pub fn startup_job(
        &mut self,
        now: i64,
        rng: &mut dyn FnMut(usize) -> usize,
    ) -> Option<Result<ApplyJob, String>> {
        let action = startup_action(
            &self.config,
            self.deps.ready,
            self.library.len(),
            self.current_source.as_deref(),
            self.last_applied_at,
            now,
        );
        let restore = |core: &mut Core, path: PathBuf| {
            path.exists()
                .then(|| core.begin_apply(&path, ApplyKind::Restore, now))
        };
        match action {
            StartupAction::Nothing => None,
            StartupAction::Restore { path, .. } => restore(self, path),
            StartupAction::CatchUp {
                target_offset,
                corrected_at,
            } => {
                let target = match target_offset {
                    Some(o) => self.sequential_target(o),
                    None => self.shuffle_target(rng),
                };
                let job = target
                    .and_then(|t| self.begin_apply(&t, ApplyKind::CatchUp { corrected_at }, now));
                match job {
                    Ok(j) => Some(Ok(j)),
                    Err(e) => {
                        let current = self.current_source.clone();
                        let fallback = current.and_then(|p| restore(self, p));
                        self.last_error = Some(e.clone());
                        fallback.or(Some(Err(e)))
                    }
                }
            }
        }
    }

    /// Arms (or clears) the rotation timer; returns the delay in ms (`syncRotationTimer`).
    pub fn arm_timer(&mut self, now: i64, force_full: bool) -> Option<i64> {
        self.next_run_at = None;
        if !self.config.auto_rotate || self.library.is_empty() || !self.deps.ready {
            return None;
        }
        let delay = next_delay_ms(
            now,
            self.last_applied_at,
            self.config.interval_minutes,
            force_full,
        );
        self.next_run_at = Some(now + delay);
        Some(delay)
    }

    /// Applies a settings patch (the `update-settings` handler). The caller re-arms the timer
    /// with `arm_timer(now, outcome.reset_delay)` and reconciles autostart when it changed.
    pub fn update_settings(&mut self, patch: SettingsPatch) -> SettingsOutcome {
        let reset_delay = patch
            .interval_minutes
            .is_some_and(|v| v != self.config.interval_minutes)
            || (patch.auto_rotate == Some(true) && !self.config.auto_rotate);
        let previous_autostart = self.config.autostart;
        let c = &mut self.config;
        if let Some(v) = patch.auto_rotate {
            c.auto_rotate = v;
        }
        if let Some(v) = patch.interval_minutes {
            c.interval_minutes = v.clamp(1, 1440);
        }
        if let Some(v) = patch.rotation_mode {
            c.rotation_mode = v;
        }
        if let Some(v) = patch.sort_mode {
            c.sort_mode = v;
        }
        if let Some(v) = patch.avoid_immediate_repeats {
            c.avoid_immediate_repeats = v;
        }
        if let Some(v) = patch.autostart {
            c.autostart = v;
        }
        let save_error = config::persist(&self.config, &self.paths)
            .err()
            .map(save_error);
        self.refresh_library();
        SettingsOutcome {
            reset_delay,
            autostart_changed: self.config.autostart != previous_autostart,
            save_error,
        }
    }

    /// The in-memory change is kept even when the save fails.
    pub fn set_wallpaper_dir(&mut self, dir: &Path) -> Result<(), String> {
        self.config.wallpaper_dir = resolve_path(&dir.to_string_lossy(), &cwd());
        let saved = config::persist(&self.config, &self.paths).map_err(save_error);
        self.refresh_library();
        saved
    }

    pub fn current_record(&self) -> Option<CurrentRecord> {
        let cur = self.current_source.as_ref()?;
        Some(match self.library.iter().find(|i| &i.path == cur) {
            Some(i) => CurrentRecord {
                name: i.name.clone(),
                path: i.path.clone(),
                size: Some(i.size),
                thumb: i.thumb.clone(),
            },
            None => CurrentRecord {
                name: cur
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                path: cur.clone(),
                size: None,
                thumb: None,
            },
        })
    }

    pub fn folder_total_size(&self) -> u64 {
        self.library.iter().map(|i| i.size).sum()
    }
}

/// Splits the source and sets it on the desktop; slow, so run off the state owner's thread.
pub fn run_apply(job: ApplyJob, desktop: &dyn Desktop, stamp_ms: i64) -> Result<ApplyDone, String> {
    let split = split_wallpaper(&job.source, &job.cache_dir, stamp_ms)?;
    desktop.apply(&file_url(&split.left), &file_url(&split.right))?;
    Ok(ApplyDone {
        source: job.source,
        split,
        kind: job.kind,
        applied_at: job.applied_at,
    })
}

#[cfg(test)]
mod tests {
    use crate::test_support::*;
    use super::*;
    use crate::core::config::{RotationMode, SettingsPatch};
    use crate::plasma::NOT_READY_MESSAGE;
    use serde_json::Value;

    fn core_of(f: &Fixture) -> Core {
        Core::load(f.paths.clone(), ready())
    }

    fn rng0() -> impl FnMut(usize) -> usize {
        |_| 0
    }

    fn do_apply(
        core: &mut Core,
        desk: &FakeDesktop,
        src: &Path,
        kind: ApplyKind,
        now: i64,
    ) -> Result<(), String> {
        let job = core.begin_apply(src, kind, now)?;
        let r = run_apply(job, desk, now);
        core.finish_apply(r)
    }

    fn active_json(f: &Fixture) -> Value {
        serde_json::from_str(&std::fs::read_to_string(&f.paths.active_state_path).unwrap()).unwrap()
    }

    #[test]
    fn begin_apply_error_order() {
        let f = fixture();
        let mut c = core_of(&f);
        c.is_applying = true;
        assert_eq!(
            c.begin_apply(Path::new(""), ApplyKind::Restore, 1)
                .unwrap_err(),
            "Wallpaper update already in progress"
        );
        c.is_applying = false;
        c.deps = not_ready();
        assert_eq!(
            c.begin_apply(&f.images[0], ApplyKind::Restore, 1)
                .unwrap_err(),
            NOT_READY_MESSAGE
        );
        c.deps = ready();
        assert_eq!(
            c.begin_apply(Path::new("  "), ApplyKind::Restore, 1)
                .unwrap_err(),
            "Invalid wallpaper path"
        );
        assert_eq!(
            c.begin_apply(&f.tmp.path().join("nope.png"), ApplyKind::Restore, 1)
                .unwrap_err(),
            "Wallpaper file no longer exists"
        );
        assert!(!c.is_applying);
    }

    #[test]
    fn user_apply_updates_everything() {
        let f = fixture();
        let mut c = core_of(&f);
        let desk = FakeDesktop::new();
        // an older generated pair that must be cleaned up
        let old = f.paths.cache_dir.join("left-1.png");
        std::fs::write(&old, b"x").unwrap();
        let src = f.images[1].clone();
        let job = c
            .begin_apply(&src, ApplyKind::User { reason: "manual" }, 5000)
            .unwrap();
        assert!(c.is_applying);
        assert_eq!(c.last_applied_at, Some(5000.0));
        let done = run_apply(job, &desk, 5000);
        c.finish_apply(done).unwrap();
        let left = f.paths.cache_dir.join("left-5000.png");
        let right = f.paths.cache_dir.join("right-5000.png");
        assert_eq!(c.current_source.as_deref(), Some(src.as_path()));
        assert_eq!(c.current_uri.as_deref(), Some(file_url(&left).as_str()));
        assert_eq!(c.current_files, vec![left.clone(), right.clone()]);
        assert!(c.recent.contains(&src));
        assert!(!c.is_applying);
        assert_eq!(c.config.last_applied_path.as_deref(), Some(src.as_path()));
        assert_eq!(c.config.last_applied_at, Some(5000.0));
        let persisted = config::load(&f.paths);
        assert_eq!(persisted.last_applied_path.as_deref(), Some(src.as_path()));
        assert_eq!(persisted.last_applied_at, Some(5000.0));
        let a = active_json(&f);
        assert_eq!(a["reason"], "manual");
        assert_eq!(a["appliedAt"], 5000);
        assert!(!old.exists());
        assert!(left.exists() && right.exists());
        assert_eq!(desk.calls(), vec![(file_url(&left), file_url(&right))]);
    }

    #[test]
    fn failed_apply_sets_last_error() {
        let f = fixture();
        let mut c = core_of(&f);
        let before = c.config.clone();
        let desk = FakeDesktop::failing("boom");
        let r = do_apply(
            &mut c,
            &desk,
            &f.images[0],
            ApplyKind::User { reason: "manual" },
            10,
        );
        assert_eq!(r, Err("boom".to_string()));
        assert_eq!(c.last_error.as_deref(), Some("boom"));
        assert!(!c.is_applying);
        assert_eq!(c.config, before);
    }

    #[test]
    fn restore_does_not_touch_config_or_recent() {
        let f = fixture();
        let mut c = core_of(&f);
        c.last_applied_at = Some(777.0);
        let before = c.config.clone();
        let desk = FakeDesktop::new();
        do_apply(&mut c, &desk, &f.images[2], ApplyKind::Restore, 9999).unwrap();
        assert_eq!(c.config, before);
        assert!(c.recent.is_empty());
        let a = active_json(&f);
        assert_eq!(a["reason"], "startup-restore");
        assert_eq!(a["appliedAt"], 777);
        assert_eq!(c.last_applied_at, Some(777.0));
        assert_eq!(config::load(&f.paths), before);
    }

    #[test]
    fn catch_up_rewrites_applied_at() {
        let f = fixture();
        let mut c = core_of(&f);
        let desk = FakeDesktop::new();
        do_apply(
            &mut c,
            &desk,
            &f.images[0],
            ApplyKind::CatchUp {
                corrected_at: 4242.0,
            },
            9000,
        )
        .unwrap();
        assert_eq!(c.last_applied_at, Some(4242.0));
        assert_eq!(c.config.last_applied_at, Some(4242.0));
        assert_eq!(config::load(&f.paths).last_applied_at, Some(4242.0));
        let a = active_json(&f);
        assert_eq!(a["appliedAt"], 4242);
        assert_eq!(a["reason"], "auto-rotate (catch-up)");
    }

    #[test]
    fn failed_rotation_keeps_timer_armed() {
        let f = fixture();
        let mut c = core_of(&f);
        c.config.auto_rotate = true;
        c.config.interval_minutes = 10;
        let desk = FakeDesktop::failing("nope");
        let job = c.rotation_job(1000, &mut rng0()).unwrap();
        let r = run_apply(job, &desk, 1000);
        assert!(c.finish_apply(r).is_err());
        assert_eq!(c.arm_timer(2000, true), Some(600_000));
        assert_eq!(c.next_run_at, Some(602_000));
    }

    #[test]
    fn arm_timer_requires_auto_rotate_library_and_ready() {
        let f = fixture();
        let mut c = core_of(&f);
        c.config.auto_rotate = true;
        assert!(c.arm_timer(0, true).is_some() && c.next_run_at.is_some());
        c.config.auto_rotate = false;
        assert_eq!((c.arm_timer(0, true), c.next_run_at), (None, None));
        c.config.auto_rotate = true;
        c.deps = not_ready();
        assert_eq!((c.arm_timer(0, true), c.next_run_at), (None, None));
        c.deps = ready();
        c.library = Arc::new(Vec::new());
        assert_eq!((c.arm_timer(0, true), c.next_run_at), (None, None));
    }

    #[test]
    fn arm_timer_uses_remaining_interval() {
        let f = fixture();
        let mut c = core_of(&f);
        c.config.auto_rotate = true;
        c.config.interval_minutes = 1;
        c.last_applied_at = Some(1000.0);
        assert_eq!(c.arm_timer(11_000, false), Some(50_000));
        assert_eq!(c.next_run_at, Some(61_000));
    }

    #[test]
    fn missing_dir_disarms_timer() {
        let f = fixture();
        let mut c = core_of(&f);
        c.config.auto_rotate = true;
        c.config.wallpaper_dir = f.tmp.path().join("removed");
        c.refresh_library();
        assert!(c.library.is_empty());
        assert_eq!(c.arm_timer(0, true), None);
    }

    #[test]
    fn update_settings_reset_rules() {
        let f = fixture();
        let mut c = core_of(&f);
        let interval = |v| SettingsPatch {
            interval_minutes: Some(v),
            ..Default::default()
        };
        assert!(c.update_settings(interval(45)).reset_delay);
        assert_eq!(c.config.interval_minutes, 45);
        assert!(!c.update_settings(interval(45)).reset_delay);
        let auto = |v| SettingsPatch {
            auto_rotate: Some(v),
            ..Default::default()
        };
        assert!(c.update_settings(auto(true)).reset_delay);
        assert!(!c.update_settings(auto(true)).reset_delay);
        assert!(!c.update_settings(auto(false)).reset_delay);
        let before = c.config.autostart;
        let o = c.update_settings(SettingsPatch {
            autostart: Some(!before),
            ..Default::default()
        });
        assert!(o.autostart_changed && !o.reset_delay);
        assert!(
            !c.update_settings(SettingsPatch {
                autostart: Some(!before),
                ..Default::default()
            })
            .autostart_changed
        );
        let o = c.update_settings(interval(5000));
        assert!(o.reset_delay);
        assert_eq!(c.config.interval_minutes, 1440);
        let p = config::load(&f.paths);
        assert_eq!(p.interval_minutes, 1440);
        c.update_settings(SettingsPatch {
            rotation_mode: Some(RotationMode::Sequential),
            ..Default::default()
        });
        assert_eq!(
            config::load(&f.paths).rotation_mode,
            RotationMode::Sequential
        );
    }

    fn read_only_config_dir(f: &Fixture) -> impl Drop {
        use std::os::unix::fs::PermissionsExt;
        struct Restore(PathBuf);
        impl Drop for Restore {
            fn drop(&mut self) {
                let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
            }
        }
        let dir = f.paths.config_dir.clone();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        Restore(dir)
    }

    #[test]
    fn update_settings_reports_a_failed_save_and_keeps_the_change() {
        let f = fixture();
        let mut c = core_of(&f);
        let _ro = read_only_config_dir(&f);
        let o = c.update_settings(SettingsPatch {
            interval_minutes: Some(45),
            ..Default::default()
        });
        let e = o.save_error.expect("the save must fail");
        assert!(e.starts_with("Unable to save settings: "), "{e}");
        assert_eq!(c.config.interval_minutes, 45);
        assert!(o.reset_delay);
    }

    #[test]
    fn set_wallpaper_dir_reports_a_failed_save_and_keeps_the_change() {
        let f = fixture();
        let mut c = core_of(&f);
        let _ro = read_only_config_dir(&f);
        let dir = f.tmp.path().join("elsewhere");
        let e = c.set_wallpaper_dir(&dir).unwrap_err();
        assert!(e.starts_with("Unable to save settings: "), "{e}");
        assert_eq!(c.config.wallpaper_dir, dir);
    }

    #[test]
    fn refresh_clears_current_outside_library_and_load_falls_back() {
        let f = fixture();
        let mut c = core_of(&f);
        let desk = FakeDesktop::new();
        do_apply(
            &mut c,
            &desk,
            &f.images[0],
            ApplyKind::User { reason: "manual" },
            100,
        )
        .unwrap();
        // remove active-state so load relies on lastAppliedPath
        std::fs::remove_file(&f.paths.active_state_path).unwrap();
        let c2 = core_of(&f);
        assert_eq!(c2.current_source.as_deref(), Some(f.images[0].as_path()));
        assert_eq!(c2.last_applied_at, Some(100.0));
        assert_eq!(c2.current_uri, None);
        // current leaves the library
        c.config.wallpaper_dir = f.tmp.path().join("elsewhere");
        c.refresh_library();
        assert_eq!(c.current_source, None);
        assert_eq!(c.current_uri, None);
        // a vanished lastAppliedPath is not restored by load
        std::fs::remove_file(&f.images[0]).unwrap();
        let c3 = core_of(&f);
        assert_eq!(c3.current_source, None);
    }

    #[test]
    fn current_record_outside_library() {
        let f = fixture();
        let mut c = core_of(&f);
        assert!(c.current_record().is_none());
        c.current_source = Some(f.images[1].clone());
        let r = c.current_record().unwrap();
        assert_eq!(r.name, "b.png");
        assert!(r.size.is_some());
        let outside = f.tmp.path().join("other.png");
        c.current_source = Some(outside.clone());
        let r = c.current_record().unwrap();
        assert_eq!(
            (r.name.as_str(), r.size, r.thumb),
            ("other.png", None, None)
        );
        assert_eq!(r.path, outside);
        assert!(c.folder_total_size() > 0);
    }

    #[test]
    fn jobs_pick_targets_and_reasons() {
        let f = fixture();
        let mut c = core_of(&f);
        c.current_source = Some(f.images[0].clone());
        let j = c.cycle_job(1, 1).unwrap();
        assert_eq!(j.source, f.images[1]);
        assert!(matches!(j.kind, ApplyKind::User { reason: "next" }));
        c.is_applying = false;
        let j = c.cycle_job(-1, 1).unwrap();
        assert_eq!(j.source, f.images[2]);
        assert!(matches!(j.kind, ApplyKind::User { reason: "previous" }));
        c.is_applying = false;
        let j = c.shuffle_job(1, &mut rng0()).unwrap();
        assert_ne!(j.source, f.images[0]);
        assert!(matches!(j.kind, ApplyKind::User { reason: "shuffle" }));
        c.is_applying = false;
        c.config.rotation_mode = RotationMode::Sequential;
        let j = c.rotation_job(1, &mut rng0()).unwrap();
        assert_eq!(j.source, f.images[1]);
        assert!(matches!(
            j.kind,
            ApplyKind::User {
                reason: "auto-rotate"
            }
        ));
    }

    #[test]
    fn startup_job_catch_up_restore_or_nothing() {
        let f = fixture();
        let mut c = core_of(&f);
        assert!(c.startup_job(1_000_000, &mut rng0()).is_none());
        c.current_source = Some(f.images[0].clone());
        c.last_applied_at = Some(0.5);
        let j = c.startup_job(1_000_000, &mut rng0()).unwrap().unwrap();
        assert!(matches!(j.kind, ApplyKind::Restore));
        assert_eq!(j.applied_at, 0.5);
        c.is_applying = false;
        c.config.auto_rotate = true;
        c.config.interval_minutes = 1;
        c.config.rotation_mode = RotationMode::Sequential;
        c.last_applied_at = Some(1000.0);
        let j = c.startup_job(1000 + 150_000, &mut rng0()).unwrap().unwrap();
        assert_eq!(j.source, f.images[2]);
        match j.kind {
            ApplyKind::CatchUp { corrected_at } => assert_eq!(corrected_at, 121_000.0),
            k => panic!("{k:?}"),
        }
    }
}
