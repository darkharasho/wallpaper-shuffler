//! The daemon's sans-IO state machine: events in, effects out. The shell in `run.rs` owns the
//! sockets, threads and clock. Behaviour follows v2.2.0 `main.js` (IPC handlers 1190-1262,
//! rotation timer 677-713, startup 1101-1150).

use std::path::{Path, PathBuf};

use crate::core::library::thumbnail_path;
use crate::core::{ApplyDone, ApplyJob, ApplyKind, Core};
use crate::daemon::notify::tray_hint_once;
use crate::daemon::updater::{FAKE_STEPS_MS, apply_updater_event, fake_view};
pub use crate::daemon::window_slot::ConnId;
use crate::daemon::window_slot::{AttachAction, SPAWN_TIMEOUT_MS, ShowAction, WindowSlot};
use crate::ipc::proto::{
    AppSnapshot, ClientMsg, Command, ConfigView, CurrentView, DaemonMsg, DepsView, ItemView,
    UpdaterView, WindowMemory,
};
use crate::plasma::DependencyStatus;

pub const PLASMA_POLL_MS: i64 = 2_000;
pub const UPDATE_CHECK_DELAY_MS: i64 = 3_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    Show,
    ShuffleNow,
    ToggleRotation,
    SetAutostart(bool),
    Quit,
}

#[derive(Debug, Clone, PartialEq)]
pub enum UpdaterEvent {
    Checking,
    UpToDate,
    Found,
    Progress(f64),
    Downloaded(PathBuf),
    Error(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum DaemonEvent {
    Client {
        conn: ConnId,
        msg: ClientMsg,
    },
    ConnClosed {
        conn: ConnId,
    },
    Tray(TrayCommand),
    Deps(DependencyStatus),
    ApplyFinished(Result<ApplyDone, String>),
    ThumbDone {
        r#gen: u64,
        source: PathBuf,
        thumb: PathBuf,
    },
    Updater(UpdaterEvent),
    /// Writing or removing the autostart entry failed.
    AutostartFailed(String),
    WindowSpawned {
        pid: u32,
    },
    WindowSpawnFailed(String),
    WindowExited {
        pid: u32,
    },
    Tick,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrayState {
    pub auto_rotate: bool,
    pub autostart: bool,
}

#[derive(Debug, Clone, PartialEq)]
// Effects are short-lived values in a small Vec; boxing `DaemonMsg` would only add noise.
#[allow(clippy::large_enum_variant)]
pub enum Effect {
    Send {
        conn: ConnId,
        msg: DaemonMsg,
    },
    Close {
        conn: ConnId,
    },
    SpawnWindow,
    RunApply(ApplyJob),
    CheckDeps,
    /// `(source, dest)` pairs, current wallpaper first.
    QueueThumbs {
        r#gen: u64,
        jobs: Vec<(PathBuf, PathBuf)>,
    },
    CancelThumbs,
    StartUpdateCheck,
    InstallUpdate(PathBuf),
    RefreshTray(TrayState),
    ReconcileAutostart(bool),
    ShowTrayHint,
    MallocTrim,
    Exit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartOptions {
    pub hidden: bool,
    pub fake_updates: bool,
    pub updates_supported: bool,
    pub has_tray: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyOrigin {
    Command { conn: ConnId, id: u64 },
    Tray,
    Timer,
    Startup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollOutcome {
    KeepWaiting,
    RunStartup,
}

/// Stores the Plasma status; `RunStartup` exactly once, when it first reports ready.
pub fn on_plasma_poll(
    core: &mut Core,
    status: DependencyStatus,
    startup_done: &mut bool,
) -> PollOutcome {
    let ready = status.ready;
    core.deps = status;
    if ready && !*startup_done {
        *startup_done = true;
        PollOutcome::RunStartup
    } else {
        PollOutcome::KeepWaiting
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FireOutcome {
    Skip,
    Rotate,
}

/// A due timer is skipped while an apply is running (main.js:697).
pub fn on_timer_fire(core: &Core) -> FireOutcome {
    if core.is_applying {
        FireOutcome::Skip
    } else {
        FireOutcome::Rotate
    }
}

/// Folds a timer-driven rotation's outcome in and re-arms a full interval.
pub fn after_rotation(core: &mut Core, result: Result<(), String>, now: i64) -> Option<i64> {
    if let Err(e) = result {
        core.last_error = Some(e);
    }
    core.arm_timer(now, true)
}

pub struct DaemonState {
    pub core: Core,
    pub slot: WindowSlot,
    pub memory: Option<WindowMemory>,
    pub updater: UpdaterView,
    library_rev: u64,
    pushed_rev: u64,
    last_pushed: Option<AppSnapshot>,
    in_flight: Option<ApplyOrigin>,
    /// The in-flight apply is the startup catch-up (a failure falls back to a restore).
    in_flight_catch_up: bool,
    startup_done: bool,
    plasma_poll_at: Option<i64>,
    update_check_at: Option<i64>,
    fake_update_started_at: Option<i64>,
    fake_update_elapsed: i64,
    downloaded_update: Option<PathBuf>,
    thumb_gen: u64,
    detached: bool,
    opts: StartOptions,
}

impl DaemonState {
    pub fn new(core: Core, opts: StartOptions, now: i64) -> (DaemonState, Vec<Effect>) {
        let mut st = DaemonState {
            core,
            slot: WindowSlot::Empty,
            memory: None,
            updater: UpdaterView {
                is_supported: opts.updates_supported,
                ..Default::default()
            },
            library_rev: 1,
            pushed_rev: 0,
            last_pushed: None,
            in_flight: None,
            in_flight_catch_up: false,
            startup_done: false,
            plasma_poll_at: None,
            update_check_at: opts
                .updates_supported
                .then_some(now + UPDATE_CHECK_DELAY_MS),
            fake_update_started_at: None,
            fake_update_elapsed: 0,
            downloaded_update: None,
            thumb_gen: 0,
            detached: false,
            opts,
        };
        let mut fx = vec![
            Effect::CheckDeps,
            Effect::ReconcileAutostart(st.core.config.autostart),
            st.tray_effect(),
        ];
        if !opts.hidden {
            st.spawn_window(now, &mut fx);
        }
        st.core.arm_timer(now, false);
        (st, fx)
    }

    pub fn snapshot(&self, include_library: bool) -> AppSnapshot {
        let core = &self.core;
        AppSnapshot {
            config: ConfigView::from(&core.config),
            library_rev: self.library_rev,
            library: include_library.then(|| core.library.iter().map(ItemView::from).collect()),
            current: core.current_record().as_ref().map(CurrentView::from),
            folder_total_size: core.folder_total_size(),
            deps: DepsView::from(&core.deps),
            updater: self.updater.clone(),
            next_run_at: core.next_run_at,
            is_applying: core.is_applying,
            last_error: core.last_error.clone(),
        }
    }

    /// The earliest time `Tick` has something to do.
    pub fn next_deadline(&self) -> Option<i64> {
        let spawn = match self.slot {
            WindowSlot::Spawning { since_ms, .. } => Some(since_ms + SPAWN_TIMEOUT_MS),
            _ => None,
        };
        let fake = self.fake_update_started_at.and_then(|t0| {
            FAKE_STEPS_MS
                .iter()
                .find(|s| **s > self.fake_update_elapsed)
                .map(|s| t0 + s)
        });
        [
            self.core.next_run_at,
            self.plasma_poll_at,
            self.update_check_at,
            fake,
            spawn,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub fn handle(
        &mut self,
        ev: DaemonEvent,
        now: i64,
        rng: &mut dyn FnMut(usize) -> usize,
    ) -> Vec<Effect> {
        let mut fx = Vec::new();
        match ev {
            DaemonEvent::Client { conn, msg } => self.on_client(conn, msg, now, rng, &mut fx),
            DaemonEvent::ConnClosed { conn } => self.on_conn_closed(conn, &mut fx),
            DaemonEvent::Tray(cmd) => self.on_tray(cmd, now, rng, &mut fx),
            DaemonEvent::Deps(status) => self.on_deps(status, now, rng, &mut fx),
            DaemonEvent::ApplyFinished(r) => self.on_apply_finished(r, now, &mut fx),
            DaemonEvent::ThumbDone {
                r#gen,
                source,
                thumb,
            } => self.on_thumb_done(r#gen, source, thumb, &mut fx),
            DaemonEvent::Updater(u) => {
                if let UpdaterEvent::Downloaded(p) = &u {
                    self.downloaded_update = Some(p.clone());
                }
                apply_updater_event(&mut self.updater, &u);
            }
            DaemonEvent::AutostartFailed(e) => self.core.last_error = Some(e),
            DaemonEvent::WindowSpawned { pid } => self.slot.on_spawned(pid, now),
            DaemonEvent::WindowSpawnFailed(e) => {
                self.core.last_error = Some(e);
                self.slot = WindowSlot::Empty;
            }
            DaemonEvent::WindowExited { pid } => self.slot.on_process_exit(pid),
            DaemonEvent::Tick => self.on_tick(now, rng, &mut fx),
        }
        self.push_snapshot(&mut fx);
        fx
    }

    /// Menu actions (main.js:869-891, 940-950).
    fn on_tray(
        &mut self,
        cmd: TrayCommand,
        now: i64,
        rng: &mut dyn FnMut(usize) -> usize,
        fx: &mut Vec<Effect>,
    ) {
        match cmd {
            TrayCommand::Show => self.show(None, now, fx),
            TrayCommand::Quit => fx.push(Effect::Exit),
            TrayCommand::ShuffleNow => {
                if self.core.is_applying {
                    return;
                }
                match self.core.shuffle_job(now, rng) {
                    Ok(job) => {
                        self.in_flight = Some(ApplyOrigin::Tray);
                        self.in_flight_catch_up = false;
                        fx.push(Effect::RunApply(job));
                    }
                    Err(e) => {
                        self.core.last_error = Some(e);
                        fx.push(self.tray_effect());
                    }
                }
            }
            TrayCommand::ToggleRotation => {
                let on = !self.core.config.auto_rotate;
                self.core.config.auto_rotate = on;
                self.persist_config();
                self.core.arm_timer(now, on);
                fx.push(self.tray_effect());
            }
            TrayCommand::SetAutostart(on) => {
                self.core.config.autostart = on;
                self.persist_config();
                fx.push(Effect::ReconcileAutostart(on));
                fx.push(self.tray_effect());
            }
        }
    }

    fn persist_config(&mut self) {
        if let Err(e) = crate::core::config::persist(&self.core.config, &self.core.paths) {
            self.core.last_error = Some(format!("Unable to save settings: {e}"));
        }
    }

    fn tray_effect(&self) -> Effect {
        Effect::RefreshTray(TrayState {
            auto_rotate: self.core.config.auto_rotate,
            autostart: self.core.config.autostart,
        })
    }

    fn spawn_window(&mut self, now: i64, fx: &mut Vec<Effect>) {
        // Pid 0 holds the slot until `WindowSpawned` reports the real one.
        self.slot.on_spawned(0, now);
        fx.push(Effect::SpawnWindow);
    }

    fn show(&mut self, conn: Option<ConnId>, now: i64, fx: &mut Vec<Effect>) {
        if let Some(conn) = conn {
            fx.push(Effect::Close { conn });
        }
        match self.slot.on_show(now) {
            ShowAction::Spawn => self.spawn_window(now, fx),
            ShowAction::Activate(c) => fx.push(Effect::Send {
                conn: c,
                msg: DaemonMsg::Activate,
            }),
            ShowAction::Ignore => {}
        }
    }

    fn bump_library(&mut self, fx: &mut Vec<Effect>) {
        self.library_rev += 1;
        if self.slot.attached().is_some() {
            self.queue_thumbs(fx);
        }
    }

    fn queue_thumbs(&mut self, fx: &mut Vec<Effect>) {
        self.thumb_gen += 1;
        let current = self.core.current_source.as_deref();
        let thumb_dir = &self.core.paths.thumbnail_dir;
        let missing = self.core.library.iter().filter(|i| i.thumb.is_none());
        let job = |i: &crate::core::library::WallpaperItem| {
            (
                i.path.clone(),
                thumbnail_path(thumb_dir, &i.path, i.modified_at),
            )
        };
        let mut jobs: Vec<_> = missing
            .clone()
            .filter(|i| Some(i.path.as_path()) == current)
            .map(job)
            .collect();
        jobs.extend(
            missing
                .filter(|i| Some(i.path.as_path()) != current)
                .map(job),
        );
        fx.push(Effect::QueueThumbs {
            r#gen: self.thumb_gen,
            jobs,
        });
    }

    fn reply(conn: ConnId, id: u64, error: Option<String>, fx: &mut Vec<Effect>) {
        fx.push(Effect::Send {
            conn,
            msg: DaemonMsg::Reply { id, error },
        });
    }

    fn on_client(
        &mut self,
        conn: ConnId,
        msg: ClientMsg,
        now: i64,
        rng: &mut dyn FnMut(usize) -> usize,
        fx: &mut Vec<Effect>,
    ) {
        match msg {
            ClientMsg::Show => self.show(Some(conn), now, fx),
            ClientMsg::Attach { pid, version } => {
                let attached = self.slot.attached();
                match self
                    .slot
                    .on_attach(conn, pid, version == env!("CARGO_PKG_VERSION"))
                {
                    AttachAction::Accept => {
                        self.detached = false;
                        self.pushed_rev = self.library_rev;
                        self.last_pushed = Some(self.snapshot(false));
                        fx.push(Effect::Send {
                            conn,
                            msg: DaemonMsg::Welcome {
                                snapshot: self.snapshot(true),
                                memory: self.memory.clone(),
                            },
                        });
                        self.queue_thumbs(fx);
                    }
                    AttachAction::Reject(reason) => {
                        fx.push(Effect::Send {
                            conn,
                            msg: DaemonMsg::Reject {
                                reason: reason.into(),
                            },
                        });
                        fx.push(Effect::Close { conn });
                        if let Some(c) = attached {
                            fx.push(Effect::Send {
                                conn: c,
                                msg: DaemonMsg::Activate,
                            });
                        }
                    }
                }
            }
            ClientMsg::Detach { memory } => {
                if self.slot.attached() == Some(conn) {
                    self.memory = Some(memory);
                    self.detached = true;
                }
            }
            ClientMsg::Command { id, cmd } => {
                if self.slot.attached() != Some(conn) {
                    fx.push(Effect::Close { conn });
                    return;
                }
                self.on_command(conn, id, cmd, now, rng, fx);
            }
        }
    }

    fn on_command(
        &mut self,
        conn: ConnId,
        id: u64,
        cmd: Command,
        now: i64,
        rng: &mut dyn FnMut(usize) -> usize,
        fx: &mut Vec<Effect>,
    ) {
        let job = match cmd {
            Command::ApplyPath { path } => {
                self.core
                    .begin_apply(Path::new(&path), ApplyKind::User { reason: "manual" }, now)
            }
            Command::Shuffle => self.core.shuffle_job(now, rng),
            Command::Cycle { direction } => {
                self.core.cycle_job(if direction < 0 { -1 } else { 1 }, now)
            }
            Command::Refresh => {
                fx.push(Effect::CheckDeps);
                self.core.refresh_library();
                self.bump_library(fx);
                self.core.arm_timer(now, false);
                return Self::reply(conn, id, None, fx);
            }
            Command::UpdateSettings { patch } => {
                let outcome = self.core.update_settings(patch.into_patch());
                self.bump_library(fx);
                self.core.arm_timer(now, outcome.reset_delay);
                if outcome.autostart_changed {
                    fx.push(Effect::ReconcileAutostart(self.core.config.autostart));
                }
                fx.push(self.tray_effect());
                if let Some(e) = &outcome.save_error {
                    eprintln!("wallpaper-shuffler: {e}");
                }
                return Self::reply(conn, id, outcome.save_error, fx);
            }
            Command::SetWallpaperDir { path } => {
                let saved = self.core.set_wallpaper_dir(Path::new(&path));
                self.bump_library(fx);
                self.core.arm_timer(now, false);
                if let Err(e) = &saved {
                    eprintln!("wallpaper-shuffler: {e}");
                }
                return Self::reply(conn, id, saved.err(), fx);
            }
            Command::CheckUpdates => {
                if self.opts.fake_updates {
                    self.start_fake_update(now);
                } else if self.updater.is_supported && !self.updater.update_downloaded {
                    fx.push(Effect::StartUpdateCheck);
                }
                return Self::reply(conn, id, None, fx);
            }
            Command::RestartToUpdate => {
                if self.opts.fake_updates {
                    self.fake_update_started_at = None;
                    self.updater = UpdaterView {
                        is_supported: true,
                        status: "Simulated restart complete.".into(),
                        ..Default::default()
                    };
                } else if self.updater.update_downloaded
                    && let Some(p) = self.downloaded_update.clone()
                {
                    fx.push(Effect::InstallUpdate(p));
                }
                return Self::reply(conn, id, None, fx);
            }
        };
        match job {
            Ok(job) => {
                self.in_flight = Some(ApplyOrigin::Command { conn, id });
                self.in_flight_catch_up = false;
                fx.push(Effect::RunApply(job));
            }
            Err(e) => Self::reply(conn, id, Some(e), fx),
        }
    }

    fn start_fake_update(&mut self, now: i64) {
        self.update_check_at = None;
        self.fake_update_started_at = Some(now);
        self.fake_update_elapsed = 0;
        self.updater = fake_view(0);
    }

    fn on_conn_closed(&mut self, conn: ConnId, fx: &mut Vec<Effect>) {
        if !self.slot.on_closed(conn) {
            return;
        }
        self.thumb_gen += 1;
        self.last_pushed = None;
        fx.push(Effect::CancelThumbs);
        fx.push(Effect::MallocTrim);
        let detached = std::mem::take(&mut self.detached);
        if !self.opts.has_tray {
            fx.push(Effect::Exit);
        } else if detached && tray_hint_once(&mut self.core.config, &self.core.paths) {
            fx.push(Effect::ShowTrayHint);
        }
    }

    fn on_deps(
        &mut self,
        status: DependencyStatus,
        now: i64,
        rng: &mut dyn FnMut(usize) -> usize,
        fx: &mut Vec<Effect>,
    ) {
        let was_ready = self.core.deps.ready;
        let ready = status.ready;
        self.plasma_poll_at = (!ready).then_some(now + PLASMA_POLL_MS);
        match on_plasma_poll(&mut self.core, status, &mut self.startup_done) {
            PollOutcome::RunStartup => match self.core.startup_job(now, rng) {
                Some(Ok(job)) => {
                    self.in_flight = Some(ApplyOrigin::Startup);
                    self.in_flight_catch_up = matches!(job.kind, ApplyKind::CatchUp { .. });
                    fx.push(Effect::RunApply(job));
                }
                Some(Err(e)) => {
                    self.core.last_error = Some(e);
                    self.core.arm_timer(now, false);
                }
                None => {
                    self.core.arm_timer(now, false);
                }
            },
            PollOutcome::KeepWaiting => {
                if was_ready != ready {
                    self.core.arm_timer(now, false);
                }
            }
        }
    }

    fn on_apply_finished(
        &mut self,
        result: Result<ApplyDone, String>,
        now: i64,
        fx: &mut Vec<Effect>,
    ) {
        let origin = self.in_flight.take();
        let was_catch_up = std::mem::take(&mut self.in_flight_catch_up);
        let result = self.core.finish_apply(result);
        match origin {
            Some(ApplyOrigin::Command { conn, id }) => {
                if result.is_ok() {
                    self.core.arm_timer(now, true);
                }
                Self::reply(conn, id, result.err(), fx);
            }
            Some(ApplyOrigin::Tray) => {
                if result.is_ok() {
                    self.core.arm_timer(now, true);
                }
            }
            Some(ApplyOrigin::Timer) => {
                after_rotation(&mut self.core, result, now);
            }
            Some(ApplyOrigin::Startup) => {
                // A failed catch-up falls back to restoring the current wallpaper (main.js:1117-1150);
                // the catch-up error stays in `last_error`.
                let restore = (result.is_err() && was_catch_up)
                    .then(|| self.core.current_source.clone())
                    .flatten()
                    .and_then(|p| self.core.begin_apply(&p, ApplyKind::Restore, now).ok());
                match restore {
                    Some(job) => {
                        self.in_flight = Some(ApplyOrigin::Startup);
                        fx.push(Effect::RunApply(job));
                    }
                    None => {
                        self.core.arm_timer(now, false);
                    }
                }
            }
            None => {}
        }
        fx.push(Effect::MallocTrim);
        fx.push(self.tray_effect());
    }

    fn on_thumb_done(&mut self, r#gen: u64, source: PathBuf, thumb: PathBuf, fx: &mut Vec<Effect>) {
        let Some(conn) = self.slot.attached() else {
            return;
        };
        if r#gen != self.thumb_gen {
            return;
        }
        let Some(idx) = self.core.library.iter().position(|i| i.path == source) else {
            return;
        };
        std::sync::Arc::make_mut(&mut self.core.library)[idx].thumb = Some(thumb.clone());
        fx.push(Effect::Send {
            conn,
            msg: DaemonMsg::ThumbReady {
                path: source.to_string_lossy().into_owned(),
                thumb: thumb.to_string_lossy().into_owned(),
            },
        });
    }

    fn on_tick(&mut self, now: i64, rng: &mut dyn FnMut(usize) -> usize, fx: &mut Vec<Effect>) {
        if let WindowSlot::Spawning { since_ms, .. } = self.slot
            && now - since_ms >= SPAWN_TIMEOUT_MS
        {
            self.slot = WindowSlot::Empty;
        }
        if self.core.next_run_at.is_some_and(|t| t <= now) {
            match on_timer_fire(&self.core) {
                FireOutcome::Skip => {
                    self.core.arm_timer(now, true);
                }
                FireOutcome::Rotate => match self.core.rotation_job(now, rng) {
                    Ok(job) => {
                        // Not due again until the apply finishes and re-arms it.
                        self.core.next_run_at = None;
                        self.in_flight = Some(ApplyOrigin::Timer);
                        self.in_flight_catch_up = false;
                        fx.push(Effect::RunApply(job));
                    }
                    Err(e) => {
                        after_rotation(&mut self.core, Err(e), now);
                    }
                },
            }
        }
        if self.plasma_poll_at.is_some_and(|t| t <= now) {
            self.plasma_poll_at = None;
            fx.push(Effect::CheckDeps);
        }
        if self.update_check_at.is_some_and(|t| t <= now) {
            self.update_check_at = None;
            if self.opts.fake_updates {
                self.start_fake_update(now);
            } else {
                fx.push(Effect::StartUpdateCheck);
            }
        }
        if let Some(t0) = self.fake_update_started_at {
            let elapsed = now - t0;
            self.fake_update_elapsed = elapsed;
            self.updater = fake_view(elapsed);
            if elapsed >= FAKE_STEPS_MS[FAKE_STEPS_MS.len() - 1] {
                self.fake_update_started_at = None;
            }
        }
    }

    fn push_snapshot(&mut self, fx: &mut Vec<Effect>) {
        let Some(conn) = self.slot.attached() else {
            return;
        };
        let s = self.snapshot(false);
        let new_library = self.library_rev != self.pushed_rev;
        if new_library || self.last_pushed.as_ref() != Some(&s) {
            fx.push(Effect::Send {
                conn,
                msg: DaemonMsg::Snapshot {
                    snapshot: self.snapshot(new_library),
                },
            });
            self.pushed_rev = self.library_rev;
            self.last_pushed = Some(s);
        }
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
