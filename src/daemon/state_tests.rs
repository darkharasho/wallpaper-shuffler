use super::*;
use crate::core::config::{RotationMode, SettingsPatch};
use crate::core::run_apply;
use crate::ipc::proto::{Command, SettingsPatchView};
use crate::test_support::*;

const T0: i64 = 1_000_000;

fn opts() -> StartOptions {
    StartOptions {
        hidden: true,
        fake_updates: false,
        updates_supported: false,
        has_tray: true,
    }
}

fn core_with_library(n: usize) -> (tempfile::TempDir, Core) {
    let (tmp, paths) = temp_home_with_library(n);
    std::fs::write(&paths.config_path, r#"{"autoRotate":true}"#).unwrap();
    let core = Core::load(paths, ready());
    (tmp, core)
}

fn state_with(o: StartOptions) -> (tempfile::TempDir, DaemonState, Vec<Effect>) {
    let (tmp, core) = core_with_library(3);
    let (st, fx) = DaemonState::new(core, o, T0);
    (tmp, st, fx)
}

fn state() -> (tempfile::TempDir, DaemonState) {
    let (t, s, _) = state_with(opts());
    (t, s)
}

fn ev(st: &mut DaemonState, e: DaemonEvent, now: i64) -> Vec<Effect> {
    st.handle(e, now, &mut |_| 0)
}

fn attach(st: &mut DaemonState, conn: ConnId, now: i64) -> Vec<Effect> {
    ev(
        st,
        DaemonEvent::Client {
            conn,
            msg: ClientMsg::Attach {
                pid: 100,
                version: env!("CARGO_PKG_VERSION").into(),
            },
        },
        now,
    )
}

fn cmd(st: &mut DaemonState, conn: ConnId, id: u64, c: Command, now: i64) -> Vec<Effect> {
    ev(
        st,
        DaemonEvent::Client {
            conn,
            msg: ClientMsg::Command { id, cmd: c },
        },
        now,
    )
}

fn replies(fx: &[Effect]) -> Vec<(ConnId, u64, Option<String>)> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::Send {
                conn,
                msg: DaemonMsg::Reply { id, error },
            } => Some((*conn, *id, error.clone())),
            _ => None,
        })
        .collect()
}

fn snapshots(fx: &[Effect]) -> Vec<&AppSnapshot> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::Send {
                msg: DaemonMsg::Snapshot { snapshot },
                ..
            } => Some(snapshot),
            _ => None,
        })
        .collect()
}

fn run_job(
    fx: &[Effect],
    fake: &FakeDesktop,
    stamp: i64,
) -> Result<crate::core::ApplyDone, String> {
    let job = fx
        .iter()
        .find_map(|e| match e {
            Effect::RunApply(j) => Some(j.clone()),
            _ => None,
        })
        .expect("RunApply effect");
    run_apply(job, fake, stamp)
}

#[test]
fn plasma_wait_runs_startup_once_ready() {
    let (_t, mut core) = core_with_library(3);
    let mut done = false;
    let seq = [not_ready(), not_ready(), ready(), ready()];
    let got: Vec<_> = seq
        .iter()
        .map(|s| {
            let o = on_plasma_poll(&mut core, s.clone(), &mut done);
            (o, core.deps.ready)
        })
        .collect();
    assert_eq!(
        got,
        vec![
            (PollOutcome::KeepWaiting, false),
            (PollOutcome::KeepWaiting, false),
            (PollOutcome::RunStartup, true),
            (PollOutcome::KeepWaiting, true),
        ]
    );
}

#[test]
fn timer_fire_skips_while_applying() {
    let (_t, mut core) = core_with_library(3);
    assert_eq!(on_timer_fire(&core), FireOutcome::Rotate);
    core.is_applying = true;
    assert_eq!(on_timer_fire(&core), FireOutcome::Skip);
}

#[test]
fn timer_fire_reschedules_on_failure() {
    let (_t, mut core) = core_with_library(3);
    let interval = core.config.interval_minutes * 60_000;
    assert_eq!(
        after_rotation(&mut core, Err("boom".into()), T0),
        Some(interval)
    );
    assert_eq!(core.last_error.as_deref(), Some("boom"));
    assert_eq!(after_rotation(&mut core, Ok(()), T0), Some(interval));
}

#[test]
fn new_emits_startup_effects() {
    let (_t, st, fx) = state_with(opts());
    assert_eq!(
        fx,
        vec![
            Effect::CheckDeps,
            Effect::ReconcileAutostart(true),
            Effect::RefreshTray(TrayState {
                auto_rotate: true,
                autostart: true
            }),
        ]
    );
    assert_eq!(st.core.next_run_at, Some(T0 + 30 * 60_000));
    let (_t, _st, fx) = state_with(StartOptions {
        hidden: false,
        updates_supported: true,
        ..opts()
    });
    assert_eq!(fx.last(), Some(&Effect::SpawnWindow));
}

#[test]
fn attach_sends_welcome_with_library_and_memory() {
    let (_t, mut st) = state();
    let fx = attach(&mut st, 1, T0);
    match &fx[0] {
        Effect::Send {
            conn: 1,
            msg: DaemonMsg::Welcome { snapshot, memory },
        } => {
            assert_eq!(snapshot.library.as_ref().unwrap().len(), 3);
            assert_eq!(*memory, None);
        }
        other => panic!("{other:?}"),
    }
    match &fx[1] {
        Effect::QueueThumbs { jobs, .. } => assert_eq!(jobs.len(), 3),
        other => panic!("{other:?}"),
    }
    assert_eq!(fx.len(), 2);
    let m = WindowMemory {
        search: "x".into(),
        ..Default::default()
    };
    ev(
        &mut st,
        DaemonEvent::Client {
            conn: 1,
            msg: ClientMsg::Detach { memory: m.clone() },
        },
        T0,
    );
    ev(&mut st, DaemonEvent::ConnClosed { conn: 1 }, T0);
    let fx = attach(&mut st, 2, T0);
    assert!(matches!(
        &fx[0],
        Effect::Send { conn: 2, msg: DaemonMsg::Welcome { memory: Some(mm), .. } } if *mm == m
    ));
}

#[test]
fn thumb_jobs_put_current_first() {
    let (_t, mut st) = state();
    let lib = st.core.library.clone();
    st.core.current_source = Some(lib[2].path.clone());
    let fx = attach(&mut st, 1, T0);
    let Effect::QueueThumbs { jobs, .. } = &fx[1] else {
        panic!()
    };
    let order: Vec<_> = jobs.iter().map(|(s, _)| s.clone()).collect();
    assert_eq!(
        order,
        vec![
            lib[2].path.clone(),
            lib[0].path.clone(),
            lib[1].path.clone()
        ]
    );
    assert_eq!(
        jobs[0].1,
        crate::core::library::thumbnail_path(
            &st.core.paths.thumbnail_dir,
            &lib[2].path,
            lib[2].modified_at
        )
    );
}

#[test]
fn show_event_spawns_activates_and_closes_the_conn() {
    let (_t, mut st) = state();
    let fx = ev(
        &mut st,
        DaemonEvent::Client {
            conn: 7,
            msg: ClientMsg::Show,
        },
        T0,
    );
    assert_eq!(fx, vec![Effect::Close { conn: 7 }, Effect::SpawnWindow]);
    // a second Show while spawning is ignored
    let fx = ev(
        &mut st,
        DaemonEvent::Client {
            conn: 8,
            msg: ClientMsg::Show,
        },
        T0 + 10,
    );
    assert_eq!(fx, vec![Effect::Close { conn: 8 }]);
    ev(&mut st, DaemonEvent::WindowSpawned { pid: 55 }, T0 + 20);
    attach(&mut st, 1, T0 + 30);
    let fx = ev(
        &mut st,
        DaemonEvent::Client {
            conn: 9,
            msg: ClientMsg::Show,
        },
        T0 + 40,
    );
    assert!(fx.contains(&Effect::Send {
        conn: 1,
        msg: DaemonMsg::Activate
    }));
}

#[test]
fn second_attach_is_rejected_and_attached_window_activated() {
    let (_t, mut st) = state();
    attach(&mut st, 1, T0);
    let fx = attach(&mut st, 2, T0);
    assert!(fx.contains(&Effect::Send {
        conn: 2,
        msg: DaemonMsg::Reject {
            reason: "window already open".into()
        }
    }));
    assert!(fx.contains(&Effect::Close { conn: 2 }));
    assert!(fx.contains(&Effect::Send {
        conn: 1,
        msg: DaemonMsg::Activate
    }));
    let (_t, mut st) = state();
    let fx = ev(
        &mut st,
        DaemonEvent::Client {
            conn: 3,
            msg: ClientMsg::Attach {
                pid: 1,
                version: "0.0.0-old".into(),
            },
        },
        T0,
    );
    assert!(fx.contains(&Effect::Send {
        conn: 3,
        msg: DaemonMsg::Reject {
            reason: "version mismatch".into()
        }
    }));
}

#[test]
fn apply_command_replies_after_finish() {
    let (_t, mut st) = state();
    attach(&mut st, 5, T0);
    let target = st.core.library[1].path.clone();
    let fx = cmd(
        &mut st,
        5,
        11,
        Command::ApplyPath {
            path: target.to_string_lossy().into(),
        },
        T0 + 100,
    );
    assert!(fx.iter().any(|e| matches!(e, Effect::RunApply(_))));
    assert!(replies(&fx).is_empty());
    let fake = FakeDesktop::new();
    let r = run_job(&fx, &fake, 1);
    let fx = ev(&mut st, DaemonEvent::ApplyFinished(r), T0 + 200);
    assert_eq!(replies(&fx), vec![(5, 11, None)]);
    let snaps = snapshots(&fx);
    assert_eq!(snaps.len(), 1);
    let s = snaps[0];
    assert_eq!(s.current.as_ref().unwrap().path, target.to_string_lossy());
    assert!(!s.is_applying);
    assert_eq!(s.next_run_at, Some(T0 + 200 + 30 * 60_000));
    assert_eq!(fake.calls().len(), 1);
    assert!(fx.contains(&Effect::MallocTrim));
    assert!(fx.iter().any(|e| matches!(e, Effect::RefreshTray(_))));
}

#[test]
fn apply_command_error_replies_immediately() {
    let (_t, mut st) = state();
    attach(&mut st, 5, T0);
    let fx = cmd(
        &mut st,
        5,
        3,
        Command::ApplyPath {
            path: "/nope.png".into(),
        },
        T0,
    );
    assert_eq!(
        replies(&fx),
        vec![(5, 3, Some("Wallpaper file no longer exists".into()))]
    );
    assert!(!fx.iter().any(|e| matches!(e, Effect::RunApply(_))));
}

#[test]
fn busy_daemon_rejects_second_apply() {
    let (_t, mut st) = state();
    attach(&mut st, 5, T0);
    let fx = cmd(&mut st, 5, 1, Command::Shuffle, T0);
    assert!(fx.iter().any(|e| matches!(e, Effect::RunApply(_))));
    let fx = cmd(&mut st, 5, 2, Command::Shuffle, T0);
    assert_eq!(
        replies(&fx),
        vec![(5, 2, Some("Wallpaper update already in progress".into()))]
    );
    let fx = cmd(&mut st, 5, 3, Command::Cycle { direction: -1 }, T0);
    assert_eq!(replies(&fx).len(), 1);
}

#[test]
fn cycle_uses_direction_sign() {
    let (_t, mut st) = state();
    attach(&mut st, 5, T0);
    st.core.current_source = Some(st.core.library[1].path.clone());
    let fx = cmd(&mut st, 5, 1, Command::Cycle { direction: -7 }, T0);
    let Some(Effect::RunApply(j)) = fx.iter().find(|e| matches!(e, Effect::RunApply(_))) else {
        panic!()
    };
    assert_eq!(j.source, st.core.library[0].path);
}

#[test]
fn failed_apply_reply_carries_error() {
    let (_t, mut st) = state();
    attach(&mut st, 5, T0);
    let fx = cmd(&mut st, 5, 9, Command::Shuffle, T0);
    let fake = FakeDesktop::failing("boom");
    let r = run_job(&fx, &fake, 1);
    let fx = ev(&mut st, DaemonEvent::ApplyFinished(r), T0 + 1);
    assert_eq!(replies(&fx), vec![(5, 9, Some("boom".into()))]);
    assert_eq!(snapshots(&fx)[0].last_error.as_deref(), Some("boom"));
    // a failed command does not re-arm the timer from "now"
    assert_eq!(st.core.next_run_at, Some(T0 + 30 * 60_000));
}

#[test]
fn settings_command_resets_timer_and_reconciles_autostart() {
    let (_t, mut st) = state();
    attach(&mut st, 5, T0);
    let fx = cmd(
        &mut st,
        5,
        1,
        Command::UpdateSettings {
            patch: SettingsPatchView {
                interval_minutes: Some(45),
                ..Default::default()
            },
        },
        T0 + 5,
    );
    assert_eq!(st.core.next_run_at, Some(T0 + 5 + 45 * 60_000));
    assert_eq!(replies(&fx), vec![(5, 1, None)]);
    assert!(
        !fx.iter()
            .any(|e| matches!(e, Effect::ReconcileAutostart(_)))
    );
    let fx = cmd(
        &mut st,
        5,
        2,
        Command::UpdateSettings {
            patch: SettingsPatchView {
                autostart: Some(false),
                ..Default::default()
            },
        },
        T0 + 6,
    );
    assert!(fx.contains(&Effect::ReconcileAutostart(false)));
    assert!(fx.iter().any(|e| matches!(e, Effect::RefreshTray(_))));
    let _ = (SettingsPatch::default(), RotationMode::Shuffle);
}

#[test]
fn failed_settings_save_is_reported_in_the_reply() {
    use std::os::unix::fs::PermissionsExt;
    let (_t, mut st) = state();
    attach(&mut st, 5, T0);
    let dir = st.core.paths.config_dir.clone();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let fx = cmd(
        &mut st,
        5,
        1,
        Command::UpdateSettings {
            patch: SettingsPatchView {
                interval_minutes: Some(45),
                ..Default::default()
            },
        },
        T0 + 5,
    );
    let fx2 = cmd(
        &mut st,
        5,
        2,
        Command::SetWallpaperDir {
            path: "/nowhere".into(),
        },
        T0 + 6,
    );
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    for (fx, id) in [(fx, 1), (fx2, 2)] {
        let r = replies(&fx);
        assert_eq!(r.len(), 1);
        let e = r[0].2.clone().expect("error reply");
        assert!(e.starts_with("Unable to save settings: "), "{e}");
        assert_eq!(r[0].1, id);
    }
}

#[test]
fn set_wallpaper_dir_and_refresh_bump_library() {
    let (tmp, mut st) = state();
    attach(&mut st, 5, T0);
    let other = tmp.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    let fx = cmd(
        &mut st,
        5,
        1,
        Command::SetWallpaperDir {
            path: other.to_string_lossy().into(),
        },
        T0,
    );
    assert_eq!(replies(&fx), vec![(5, 1, None)]);
    let s = snapshots(&fx);
    assert_eq!(s[0].library.as_ref().map(Vec::len), Some(0));
    assert!(fx.iter().any(|e| matches!(e, Effect::QueueThumbs { .. })));
    assert_eq!(st.core.next_run_at, None);
}

#[test]
fn snapshot_pushed_only_on_change() {
    let (_t, mut st) = state();
    attach(&mut st, 5, T0);
    for i in 1..=2 {
        let fx = ev(&mut st, DaemonEvent::Tick, T0 + i);
        assert!(snapshots(&fx).is_empty(), "{fx:?}");
    }
    let fx = cmd(&mut st, 5, 1, Command::Refresh, T0 + 3);
    assert!(fx.contains(&Effect::CheckDeps));
    assert_eq!(replies(&fx), vec![(5, 1, None)]);
    let s = snapshots(&fx);
    assert_eq!(s.len(), 1);
    assert!(s[0].library.is_some());
    let fx = ev(&mut st, DaemonEvent::Deps(not_ready()), T0 + 4);
    let s = snapshots(&fx);
    assert_eq!(s.len(), 1);
    assert!(s[0].library.is_none());
    assert!(!s[0].deps.ready);
}

#[test]
fn commands_from_unattached_conn_are_dropped() {
    let (_t, mut st) = state();
    let fx = cmd(&mut st, 42, 1, Command::Shuffle, T0);
    assert_eq!(fx, vec![Effect::Close { conn: 42 }]);
    attach(&mut st, 1, T0);
    let fx = cmd(&mut st, 42, 2, Command::Shuffle, T0);
    assert_eq!(fx, vec![Effect::Close { conn: 42 }]);
}

#[test]
fn thumbs_only_while_attached() {
    let (_t, mut st) = state();
    let fx = attach(&mut st, 1, T0);
    let Effect::QueueThumbs { r#gen, jobs } = fx[1].clone() else {
        panic!()
    };
    let (src, thumb) = jobs[0].clone();
    let fx = ev(
        &mut st,
        DaemonEvent::ThumbDone {
            r#gen,
            source: src.clone(),
            thumb: thumb.clone(),
        },
        T0,
    );
    assert!(fx.contains(&Effect::Send {
        conn: 1,
        msg: DaemonMsg::ThumbReady {
            path: src.to_string_lossy().into(),
            thumb: thumb.to_string_lossy().into()
        }
    }));
    // does not bump the library revision
    assert_eq!(st.snapshot(false).library_rev, 1);
    assert_eq!(
        st.core
            .library
            .iter()
            .find(|i| i.path == src)
            .unwrap()
            .thumb,
        Some(thumb.clone())
    );
    let fx = ev(&mut st, DaemonEvent::ConnClosed { conn: 1 }, T0);
    assert!(fx.contains(&Effect::CancelThumbs));
    let fx = ev(
        &mut st,
        DaemonEvent::ThumbDone {
            r#gen,
            source: jobs[1].0.clone(),
            thumb: jobs[1].1.clone(),
        },
        T0,
    );
    assert!(!fx.iter().any(|e| matches!(e, Effect::Send { .. })));
    assert!(st.core.library[1].thumb.is_none());
}

#[test]
fn detach_then_close_trims_and_hints() {
    let (_t, mut st) = state();
    attach(&mut st, 1, T0);
    ev(
        &mut st,
        DaemonEvent::Client {
            conn: 1,
            msg: ClientMsg::Detach {
                memory: WindowMemory::default(),
            },
        },
        T0,
    );
    let fx = ev(&mut st, DaemonEvent::ConnClosed { conn: 1 }, T0);
    assert!(fx.contains(&Effect::MallocTrim));
    assert!(fx.contains(&Effect::ShowTrayHint));
    assert!(!fx.contains(&Effect::Exit));
    assert_eq!(st.slot, WindowSlot::Empty);
}

#[test]
fn window_crash_keeps_daemon_running() {
    let (_t, mut st) = state();
    attach(&mut st, 1, T0);
    let fx = ev(&mut st, DaemonEvent::ConnClosed { conn: 1 }, T0);
    assert!(!fx.contains(&Effect::Exit));
    assert!(!fx.contains(&Effect::ShowTrayHint));
    assert_eq!(st.memory, None);
    assert_eq!(st.slot, WindowSlot::Empty);
    let fx = ev(
        &mut st,
        DaemonEvent::Client {
            conn: 2,
            msg: ClientMsg::Show,
        },
        T0,
    );
    assert!(fx.contains(&Effect::SpawnWindow));
}

#[test]
fn closing_the_window_without_a_tray_exits() {
    let (_t, mut st, _) = state_with(StartOptions {
        has_tray: false,
        ..opts()
    });
    attach(&mut st, 1, T0);
    let fx = ev(&mut st, DaemonEvent::ConnClosed { conn: 1 }, T0);
    assert!(fx.contains(&Effect::Exit));
    // an unattached connection closing is nothing
    let fx = ev(&mut st, DaemonEvent::ConnClosed { conn: 9 }, T0);
    assert!(fx.is_empty());
}

#[test]
fn window_spawn_failure_and_exit_empty_the_slot() {
    let (_t, mut st) = state();
    ev(
        &mut st,
        DaemonEvent::Client {
            conn: 1,
            msg: ClientMsg::Show,
        },
        T0,
    );
    ev(&mut st, DaemonEvent::WindowSpawnFailed("no exe".into()), T0);
    assert_eq!(st.slot, WindowSlot::Empty);
    assert_eq!(st.core.last_error.as_deref(), Some("no exe"));
    ev(
        &mut st,
        DaemonEvent::Client {
            conn: 1,
            msg: ClientMsg::Show,
        },
        T0,
    );
    ev(&mut st, DaemonEvent::WindowSpawned { pid: 9 }, T0);
    assert!(matches!(st.slot, WindowSlot::Spawning { pid: 9, .. }));
    ev(&mut st, DaemonEvent::WindowExited { pid: 9 }, T0 + 1);
    assert_eq!(st.slot, WindowSlot::Empty);
}

#[test]
fn spawn_timeout_empties_the_slot_on_tick() {
    let (_t, mut st) = state();
    ev(
        &mut st,
        DaemonEvent::Client {
            conn: 1,
            msg: ClientMsg::Show,
        },
        T0,
    );
    ev(&mut st, DaemonEvent::WindowSpawned { pid: 9 }, T0);
    assert_eq!(
        st.next_deadline().map(|d| d <= T0 + SPAWN_TIMEOUT_MS),
        Some(true)
    );
    ev(&mut st, DaemonEvent::Tick, T0 + SPAWN_TIMEOUT_MS);
    assert_eq!(st.slot, WindowSlot::Empty);
}

#[test]
fn timer_tick_rotates_and_reapplies() {
    let (_t, mut st) = state();
    let due = st.core.next_run_at.unwrap();
    let fx = ev(&mut st, DaemonEvent::Tick, due);
    let fake = FakeDesktop::new();
    let r = run_job(&fx, &fake, 5);
    assert!(st.core.is_applying);
    // not due again until the apply finished
    assert!(st.next_deadline().is_none_or(|d| d > due));
    let fx = ev(&mut st, DaemonEvent::ApplyFinished(r), due + 50);
    assert_eq!(st.core.next_run_at, Some(due + 50 + 30 * 60_000));
    assert!(fx.contains(&Effect::MallocTrim));
}

#[test]
fn timer_tick_skips_while_a_command_applies() {
    let (_t, mut st) = state();
    attach(&mut st, 1, T0);
    cmd(&mut st, 1, 1, Command::Shuffle, T0);
    let due = st.core.next_run_at.unwrap();
    let fx = ev(&mut st, DaemonEvent::Tick, due);
    assert!(!fx.iter().any(|e| matches!(e, Effect::RunApply(_))));
    assert_eq!(st.core.next_run_at, Some(due + 30 * 60_000));
}

#[test]
fn plasma_polling_never_gives_up() {
    let (_t, mut st) = state();
    ev(&mut st, DaemonEvent::Deps(not_ready()), T0);
    assert!(st.next_deadline().is_some_and(|d| d <= T0 + PLASMA_POLL_MS));
    let fx = ev(&mut st, DaemonEvent::Tick, T0 + PLASMA_POLL_MS);
    assert!(fx.contains(&Effect::CheckDeps));
    ev(&mut st, DaemonEvent::Deps(not_ready()), T0 + PLASMA_POLL_MS);
    let fx = ev(&mut st, DaemonEvent::Tick, T0 + 2 * PLASMA_POLL_MS);
    assert!(fx.contains(&Effect::CheckDeps));
    // becoming ready runs the startup once and arms the timer
    let fx = ev(
        &mut st,
        DaemonEvent::Deps(ready()),
        T0 + 2 * PLASMA_POLL_MS + 5,
    );
    assert!(!fx.iter().any(|e| matches!(e, Effect::RunApply(_)))); // nothing to restore
    assert_eq!(
        st.core.next_run_at,
        Some(T0 + 2 * PLASMA_POLL_MS + 5 + 30 * 60_000)
    );
}

#[test]
fn startup_restores_current_wallpaper() {
    let (_t, mut st, _) = state_with(opts());
    st.core.config.auto_rotate = false;
    st.core.current_source = Some(st.core.library[0].path.clone());
    st.core.last_applied_at = Some(T0 as f64);
    let fx = ev(&mut st, DaemonEvent::Deps(ready()), T0);
    let Some(Effect::RunApply(j)) = fx.iter().find(|e| matches!(e, Effect::RunApply(_))) else {
        panic!("{fx:?}")
    };
    assert_eq!(j.kind, crate::core::ApplyKind::Restore);
    let fake = FakeDesktop::new();
    let r = run_job(&fx, &fake, 3);
    ev(&mut st, DaemonEvent::ApplyFinished(r), T0 + 1);
    assert!(!st.core.is_applying);
}

#[test]
fn failed_startup_catch_up_falls_back_to_restore() {
    let (_t, mut st, _) = state_with(opts());
    st.core.deps = not_ready();
    st.core.current_source = Some(st.core.library[0].path.clone());
    st.core.last_applied_at = Some((T0 - 3 * 30 * 60_000) as f64);
    let fx = ev(&mut st, DaemonEvent::Deps(ready()), T0);
    let Some(Effect::RunApply(j)) = fx.iter().find(|e| matches!(e, Effect::RunApply(_))) else {
        panic!("{fx:?}")
    };
    assert!(matches!(j.kind, crate::core::ApplyKind::CatchUp { .. }));
    let broken = FakeDesktop::failing("boom");
    let r = run_job(&fx, &broken, 3);
    let fx = ev(&mut st, DaemonEvent::ApplyFinished(r), T0 + 1);
    let Some(Effect::RunApply(j)) = fx.iter().find(|e| matches!(e, Effect::RunApply(_))) else {
        panic!("{fx:?}")
    };
    assert_eq!(j.kind, crate::core::ApplyKind::Restore);
    assert_eq!(j.source, st.core.library[0].path);
    assert_eq!(st.core.last_error.as_deref(), Some("boom"));
    let ok = FakeDesktop::new();
    let r = run_job(&fx, &ok, 4);
    let fx = ev(&mut st, DaemonEvent::ApplyFinished(r), T0 + 2);
    assert!(!fx.iter().any(|e| matches!(e, Effect::RunApply(_))));
    assert_eq!(st.core.last_error.as_deref(), Some("boom"));
    assert!(st.core.next_run_at.is_some());
}

#[test]
fn fake_update_flow_through_the_state() {
    let (_t, mut st, fx) = state_with(StartOptions {
        fake_updates: true,
        updates_supported: true,
        ..opts()
    });
    assert!(st.updater.is_supported);
    assert!(!fx.contains(&Effect::StartUpdateCheck));
    attach(&mut st, 1, T0);
    assert!(
        st.next_deadline()
            .is_some_and(|d| d <= T0 + UPDATE_CHECK_DELAY_MS)
    );
    let fx = ev(&mut st, DaemonEvent::Tick, T0 + UPDATE_CHECK_DELAY_MS);
    assert_eq!(snapshots(&fx)[0].updater.status, "Checking for updates...");
    let t = T0 + UPDATE_CHECK_DELAY_MS;
    assert_eq!(st.next_deadline(), Some(t + 900));
    let fx = ev(&mut st, DaemonEvent::Tick, t + 900);
    assert_eq!(snapshots(&fx)[0].updater.status, "Update available.");
    ev(&mut st, DaemonEvent::Tick, t + 3400);
    assert!(st.updater.update_downloaded);
    assert!(
        st.next_deadline()
            .is_none_or(|d| d > t + 3400 && d != t + 3400)
    );
    let fx = cmd(&mut st, 1, 1, Command::RestartToUpdate, t + 4000);
    assert_eq!(
        snapshots(&fx)[0].updater.status,
        "Simulated restart complete."
    );
    assert!(!st.updater.update_downloaded);
    let fx = cmd(&mut st, 1, 2, Command::CheckUpdates, t + 5000);
    assert_eq!(replies(&fx), vec![(1, 2, None)]);
    assert_eq!(st.updater.status, "Checking for updates...");
}

#[test]
fn real_updater_checks_and_install() {
    let (_t, mut st, _) = state_with(StartOptions {
        updates_supported: true,
        ..opts()
    });
    attach(&mut st, 1, T0);
    let fx = ev(&mut st, DaemonEvent::Tick, T0 + UPDATE_CHECK_DELAY_MS);
    assert!(fx.contains(&Effect::StartUpdateCheck));
    let fx = cmd(&mut st, 1, 1, Command::CheckUpdates, T0 + 4000);
    assert!(fx.contains(&Effect::StartUpdateCheck));
    let fx = cmd(&mut st, 1, 2, Command::RestartToUpdate, T0 + 4001);
    assert!(!fx.iter().any(|e| matches!(e, Effect::InstallUpdate(_))));
    ev(
        &mut st,
        DaemonEvent::Updater(UpdaterEvent::Downloaded("/tmp/x.AppImage".into())),
        T0 + 5000,
    );
    let fx = cmd(&mut st, 1, 3, Command::CheckUpdates, T0 + 5001);
    assert!(!fx.contains(&Effect::StartUpdateCheck));
    let fx = cmd(&mut st, 1, 4, Command::RestartToUpdate, T0 + 5002);
    assert!(fx.contains(&Effect::InstallUpdate("/tmp/x.AppImage".into())));
}

#[test]
fn tray_show_and_quit() {
    let (_t, mut st) = state();
    assert_eq!(
        ev(&mut st, DaemonEvent::Tray(TrayCommand::Show), T0),
        vec![Effect::SpawnWindow]
    );
    assert_eq!(
        ev(&mut st, DaemonEvent::Tray(TrayCommand::Quit), T0),
        vec![Effect::Exit]
    );
}

fn tray_state(fx: &[Effect]) -> Option<TrayState> {
    fx.iter().find_map(|e| match e {
        Effect::RefreshTray(t) => Some(*t),
        _ => None,
    })
}

#[test]
fn tray_toggle_rotation_flips_and_rearms() {
    let (_t, mut st) = state();
    assert!(st.core.next_run_at.is_some());
    let fx = ev(
        &mut st,
        DaemonEvent::Tray(TrayCommand::ToggleRotation),
        T0 + 10,
    );
    assert!(!st.core.config.auto_rotate);
    assert_eq!(st.core.next_run_at, None);
    assert_eq!(
        tray_state(&fx),
        Some(TrayState {
            auto_rotate: false,
            autostart: true
        })
    );
    let on_disk = std::fs::read_to_string(&st.core.paths.config_path).unwrap();
    assert!(on_disk.contains("\"autoRotate\": false"), "{on_disk}");
    let fx = ev(
        &mut st,
        DaemonEvent::Tray(TrayCommand::ToggleRotation),
        T0 + 20,
    );
    assert!(st.core.config.auto_rotate);
    assert_eq!(
        st.core.next_run_at,
        Some(T0 + 20 + st.core.config.interval_minutes * 60_000)
    );
    assert_eq!(tray_state(&fx).map(|t| t.auto_rotate), Some(true));
    let on_disk = std::fs::read_to_string(&st.core.paths.config_path).unwrap();
    assert!(on_disk.contains("\"autoRotate\": true"), "{on_disk}");
}

#[test]
fn tray_toggle_rotation_updates_an_open_window() {
    let (_t, mut st) = state();
    attach(&mut st, 4, T0);
    let fx = ev(
        &mut st,
        DaemonEvent::Tray(TrayCommand::ToggleRotation),
        T0 + 10,
    );
    let snaps = snapshots(&fx);
    assert_eq!(snaps.len(), 1);
    assert!(!snaps[0].config.auto_rotate);
}

#[test]
fn tray_shuffle_runs_an_apply_and_rearms() {
    let (_t, mut st) = state();
    let fx = ev(&mut st, DaemonEvent::Tray(TrayCommand::ShuffleNow), T0 + 5);
    assert!(fx.iter().any(|e| matches!(e, Effect::RunApply(_))));
    assert!(st.core.is_applying);
    let fake = FakeDesktop::new();
    let r = run_job(&fx, &fake, 1);
    let fx = ev(&mut st, DaemonEvent::ApplyFinished(r), T0 + 50);
    assert!(!st.core.is_applying);
    assert_eq!(st.core.last_error, None);
    assert_eq!(
        st.core.next_run_at,
        Some(T0 + 50 + st.core.config.interval_minutes * 60_000)
    );
    assert!(tray_state(&fx).is_some());
}

#[test]
fn tray_shuffle_ignored_while_applying() {
    let (_t, mut st) = state();
    let first = ev(&mut st, DaemonEvent::Tray(TrayCommand::ShuffleNow), T0 + 5);
    assert!(first.iter().any(|e| matches!(e, Effect::RunApply(_))));
    let second = ev(&mut st, DaemonEvent::Tray(TrayCommand::ShuffleNow), T0 + 6);
    assert!(second.is_empty());
    assert_eq!(st.core.last_error, None);
}

#[test]
fn tray_shuffle_failure_lands_in_last_error() {
    let (_t, mut st) = state();
    st.core.deps = not_ready();
    let fx = ev(&mut st, DaemonEvent::Tray(TrayCommand::ShuffleNow), T0 + 5);
    assert!(!fx.iter().any(|e| matches!(e, Effect::RunApply(_))));
    assert!(st.core.last_error.is_some());
    assert!(tray_state(&fx).is_some());
}

#[test]
fn tray_set_autostart_reconciles() {
    let (_t, mut st) = state();
    let fx = ev(
        &mut st,
        DaemonEvent::Tray(TrayCommand::SetAutostart(false)),
        T0 + 5,
    );
    assert!(!st.core.config.autostart);
    assert!(fx.contains(&Effect::ReconcileAutostart(false)));
    assert_eq!(
        tray_state(&fx),
        Some(TrayState {
            auto_rotate: true,
            autostart: false
        })
    );
    let on_disk = std::fs::read_to_string(&st.core.paths.config_path).unwrap();
    assert!(on_disk.contains("\"autostart\": false"), "{on_disk}");
}

#[test]
fn no_tray_close_exits_daemon() {
    let (_t, mut st, _) = state_with(StartOptions {
        has_tray: false,
        ..opts()
    });
    attach(&mut st, 1, T0);
    ev(
        &mut st,
        DaemonEvent::Client {
            conn: 1,
            msg: ClientMsg::Detach {
                memory: WindowMemory::default(),
            },
        },
        T0,
    );
    let fx = ev(&mut st, DaemonEvent::ConnClosed { conn: 1 }, T0);
    assert!(fx.contains(&Effect::Exit));
    assert!(!fx.contains(&Effect::ShowTrayHint));
    assert!(!st.core.config.has_shown_tray_hint);
}

#[test]
fn tray_hint_shows_once_per_install() {
    let (_t, mut st) = state();
    for round in 0..2 {
        attach(&mut st, 1 + round, T0);
        ev(
            &mut st,
            DaemonEvent::Client {
                conn: 1 + round,
                msg: ClientMsg::Detach {
                    memory: WindowMemory::default(),
                },
            },
            T0,
        );
        let fx = ev(&mut st, DaemonEvent::ConnClosed { conn: 1 + round }, T0);
        assert_eq!(
            fx.contains(&Effect::ShowTrayHint),
            round == 0,
            "round {round}"
        );
    }
    assert!(st.core.config.has_shown_tray_hint);
}

#[test]
fn tray_quit_exits() {
    let (_t, mut st) = state();
    attach(&mut st, 1, T0);
    let fx = ev(&mut st, DaemonEvent::Tray(TrayCommand::Quit), T0);
    assert!(fx.contains(&Effect::Exit));
}

#[test]
fn autostart_failure_lands_in_last_error() {
    let (_t, mut st) = state();
    ev(
        &mut st,
        DaemonEvent::AutostartFailed("read-only".into()),
        T0,
    );
    assert_eq!(st.core.last_error.as_deref(), Some("read-only"));
}
