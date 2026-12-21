//! The daemon shell: sockets, threads and the clock around the sans-IO `DaemonState`.

use std::collections::HashMap;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

use crate::core::Core;
use crate::core::paths::Paths;
use crate::daemon::desktop_entry::{self, reconcile_autostart, stable_icon};
use crate::daemon::notify;
use crate::daemon::state::{
    DaemonEvent, DaemonState, Effect, StartOptions, TrayState, UpdaterEvent,
};
use crate::daemon::updater;
use crate::daemon::tray;
use crate::daemon::window_slot::ConnId;
use crate::daemon::workers::{DesktopJob, Sink, ThumbWorker, now_ms, spawn_desktop_worker};
use crate::ipc::instance;
use crate::ipc::framing::{LineReader, write_msg};
use crate::ipc::proto::{ClientMsg, DaemonMsg};
use crate::plasma::PlasmaDesktop;

const WRITE_TIMEOUT: Duration = Duration::from_secs(2);
/// Upper bound for one wait: a suspend pauses the monotonic clock, so re-check the wall clock.
const MAX_WAIT_MS: i64 = 60_000;

enum Inbox {
    Event(DaemonEvent),
    NewConn(ConnId, UnixStream),
}

fn log(msg: std::fmt::Arguments) {
    eprintln!("wallpaper-shuffler: {msg}");
}

fn effect_label(e: &Effect) -> String {
    match e {
        Effect::Send { conn, msg } => {
            let kind = match msg {
                DaemonMsg::Welcome { .. } => "Welcome",
                DaemonMsg::Snapshot { .. } => "Snapshot",
                DaemonMsg::ThumbReady { .. } => "ThumbReady",
                DaemonMsg::Reply { .. } => "Reply",
                DaemonMsg::Activate => "Activate",
                DaemonMsg::Reject { .. } => "Reject",
            };
            format!("Send {{ conn: {conn}, {kind} }}")
        }
        Effect::QueueThumbs { r#gen, jobs } => {
            format!("QueueThumbs {{ gen: {gen}, jobs: {} }}", jobs.len(), gen = r#gen)
        }
        other => format!("{other:?}"),
    }
}

/// Starts the downloaded AppImage, detached and with the old image's AppImage variables
/// removed so the new one sets its own.
fn spawn_installed(path: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    std::process::Command::new(path)
        .env_remove("APPIMAGE")
        .env_remove("APPDIR")
        .env_remove("ARGV0")
        .env_remove("OWD")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .process_group(0)
        .spawn()
        .map(drop)
}

/// Writer halves of the live connections. A connection stays in the map until it is closed
/// (`Close`, a failed write, or `ConnClosed`), so no stream outlives its connection.
#[derive(Default)]
struct ConnMap(HashMap<ConnId, UnixStream>);

impl ConnMap {
    fn insert(&mut self, conn: ConnId, stream: UnixStream) {
        self.0.insert(conn, stream);
    }

    fn remove(&mut self, conn: ConnId) {
        if let Some(s) = self.0.remove(&conn) {
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
    }

    /// Bookkeeping for an incoming event: a closed connection leaves the map.
    fn on_event(&mut self, ev: &DaemonEvent) {
        if let DaemonEvent::ConnClosed { conn } = ev {
            self.remove(*conn);
        }
    }

    /// Writes `msg`; false when the connection is unknown or the write failed (then dropped).
    fn send(&mut self, conn: ConnId, msg: &DaemonMsg) -> bool {
        let Some(s) = self.0.get_mut(&conn) else {
            return true;
        };
        let ok = write_msg(s, msg).is_ok();
        if !ok {
            self.remove(conn);
        }
        ok
    }
}

/// The failure to log after an apply that the desktop accepted: Core records a state-file
/// write error in `last_error` while the apply itself reports success.
fn silent_apply_error(
    ev: &DaemonEvent,
    before: &Option<String>,
    after: &Option<String>,
) -> Option<String> {
    match ev {
        DaemonEvent::ApplyFinished(Ok(_)) if after != before => after.clone(),
        _ => None,
    }
}

struct Shell {
    tx: Sender<Inbox>,
    conns: ConnMap,
    desktop: Sender<DesktopJob>,
    thumbs: ThumbWorker,
    socket_path: Option<PathBuf>,
    next_conn: Arc<AtomicU64>,
    debug: bool,
    tray: Option<Sender<TrayState>>,
    paths: Paths,
}

impl Shell {
    fn refresh_tray(&self, t: TrayState) {
        if let Some(h) = &self.tray {
            let _ = h.send(t);
        }
    }

    /// Re-creates the instance socket after a failed update spawn.
    fn rebind(&self) {
        let Some(sp) = &self.socket_path else { return };
        match instance::bind_private(sp) {
            Ok(l) => {
                let (tx, next) = (self.tx.clone(), self.next_conn.clone());
                std::thread::spawn(move || accept_loop(l, tx, next));
            }
            Err(e) => log(format_args!("cannot rebind the instance socket: {e}")),
        }
    }

    fn exit_now(&self) -> ! {
        if let Some(p) = &self.socket_path {
            let _ = std::fs::remove_file(p);
        }
        std::process::exit(0);
    }

    fn apply(&mut self, effects: Vec<Effect>) {
        for e in effects {
            if self.debug {
                log(format_args!("effect {}", effect_label(&e)));
            }
            match e {
                Effect::Send { conn, msg } => {
                    if !self.conns.send(conn, &msg) {
                        let _ = self.tx.send(Inbox::Event(DaemonEvent::ConnClosed { conn }));
                    }
                }
                Effect::Close { conn } => self.conns.remove(conn),
                Effect::SpawnWindow => spawn_window(self.tx.clone()),
                Effect::RunApply(job) => {
                    let _ = self.desktop.send(DesktopJob::Apply(job));
                }
                Effect::CheckDeps => {
                    let _ = self.desktop.send(DesktopJob::CheckDeps);
                }
                Effect::QueueThumbs { r#gen, jobs } => self.thumbs.queue(r#gen, jobs),
                Effect::CancelThumbs => self.thumbs.cancel(),
                Effect::StartUpdateCheck => {
                    let tx = std::sync::Mutex::new(self.tx.clone());
                    updater::start_check(Arc::new(move |e| {
                        let _ = tx.lock().unwrap().send(Inbox::Event(e));
                    }));
                }
                Effect::InstallUpdate(p) => {
                    // Unlink first: the newcomer gets ENOENT and keeps retrying the lock
                    // until this process exits, instead of connecting to a dying socket.
                    if let Some(sp) = &self.socket_path {
                        let _ = std::fs::remove_file(sp);
                    }
                    match spawn_installed(&p) {
                        // The new daemon takes over; the window sees EOF and exits.
                        Ok(()) => self.exit_now(),
                        Err(e) => {
                            // We still hold the instance lock: serve the socket again.
                            self.rebind();
                            let msg = format!("Unable to start the update: {e}");
                            let _ = self.tx.send(Inbox::Event(DaemonEvent::Updater(
                                UpdaterEvent::Error(msg),
                            )));
                        }
                    }
                }
                Effect::RefreshTray(t) => self.refresh_tray(t),
                Effect::ReconcileAutostart(on) => {
                    if let Err(e) = reconcile_autostart(&self.paths, on) {
                        let _ = self.tx.send(Inbox::Event(DaemonEvent::AutostartFailed(e)));
                    }
                }
                Effect::ShowTrayHint => notify::show_hint(stable_icon(&self.paths)),
                Effect::MallocTrim => {
                    // SAFETY: plain libc call with no pointer arguments.
                    unsafe { libc::malloc_trim(0) };
                }
                Effect::Exit => self.exit_now(),
            }
        }
    }
}

/// Starts `<this exe> --window` and reports its pid and exit.
fn spawn_window(tx: Sender<Inbox>) {
    let event = |e| {
        let _ = tx.send(Inbox::Event(e));
    };
    let child = std::env::current_exe()
        .map_err(|e| e.to_string())
        .and_then(|exe| {
            std::process::Command::new(exe)
                .arg("--window")
                .spawn()
                .map_err(|e| e.to_string())
        });
    match child {
        Ok(mut child) => {
            let pid = child.id();
            event(DaemonEvent::WindowSpawned { pid });
            let tx = tx.clone();
            std::thread::spawn(move || {
                let _ = child.wait();
                let _ = tx.send(Inbox::Event(DaemonEvent::WindowExited { pid }));
            });
        }
        Err(e) => event(DaemonEvent::WindowSpawnFailed(format!(
            "Unable to open the window: {e}"
        ))),
    }
}

fn accept_loop(listener: UnixListener, tx: Sender<Inbox>, next: Arc<AtomicU64>) {
    for stream in listener.incoming() {
        let stream = match stream {
            Ok(s) => s,
            Err(e) => {
                // e.g. EMFILE: back off instead of spinning
                log(format_args!("accept failed: {e}"));
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        let conn: ConnId = next.fetch_add(1, Ordering::Relaxed);
        let Ok(reader) = stream.try_clone() else {
            continue;
        };
        let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
        // Registered before the reader starts, so the shell knows the writer first.
        if tx.send(Inbox::NewConn(conn, stream)).is_err() {
            return;
        }
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut lines = LineReader::new(reader);
            while let Ok(Some(msg)) = lines.next::<ClientMsg>() {
                if tx
                    .send(Inbox::Event(DaemonEvent::Client { conn, msg }))
                    .is_err()
                {
                    return;
                }
            }
            let _ = tx.send(Inbox::Event(DaemonEvent::ConnClosed { conn }));
        });
    }
}

/// Starts the tray, forwarding its menu events into the inbox. `None` without a status
/// notifier host or session bus.
fn start_tray(tx: &Sender<Inbox>, initial: TrayState) -> Option<Sender<TrayState>> {
    let (ttx, trx) = mpsc::channel::<DaemonEvent>();
    let handle = tray::spawn_tray(ttx, initial)?;
    let tx = tx.clone();
    std::thread::spawn(move || {
        while let Ok(e) = trx.recv() {
            if tx.send(Inbox::Event(e)).is_err() {
                return;
            }
        }
    });
    // The handle lives on its own thread: `Handle::update` can block on ksni's state lock
    // while the watcher changes owner, and that must never stall the daemon loop.
    let (stx, srx) = mpsc::channel::<TrayState>();
    std::thread::spawn(move || {
        while let Ok(mut s) = srx.recv() {
            while let Ok(n) = srx.try_recv() {
                s = n;
            }
            tray::refresh_tray(&handle, s);
        }
    });
    Some(stx)
}

pub fn run(listener: UnixListener, core: Core, mut opts: StartOptions) -> ! {
    let socket_path = listener
        .local_addr()
        .ok()
        .and_then(|a| a.as_pathname().map(PathBuf::from));
    let (tx, rx) = mpsc::channel::<Inbox>();
    let sink: Sink = {
        let tx = std::sync::Mutex::new(tx.clone());
        Arc::new(move |e| {
            let _ = tx.lock().unwrap().send(Inbox::Event(e));
        })
    };
    let desktop = spawn_desktop_worker(Arc::new(PlasmaDesktop::new()), sink.clone());
    let thumbs = ThumbWorker::spawn(sink);
    let next_conn = Arc::new(AtomicU64::new(1));
    {
        let tx = tx.clone();
        let next = next_conn.clone();
        std::thread::spawn(move || accept_loop(listener, tx, next));
    }
    let debug = std::env::var_os("WALLPAPER_SHUFFLER_DEBUG_LOG").is_some_and(|v| v == "1");
    let tray = start_tray(
        &tx,
        TrayState {
            auto_rotate: core.config.auto_rotate,
            autostart: core.config.autostart,
        },
    );
    opts.has_tray = tray.is_some();
    desktop_entry::ensure_installed(&core.paths);
    let mut shell = Shell {
        tx: tx.clone(),
        conns: ConnMap::default(),
        desktop,
        thumbs,
        socket_path,
        next_conn,
        debug,
        tray,
        paths: core.paths.clone(),
    };
    let (mut state, effects) = DaemonState::new(core, opts, now_ms());
    shell.apply(effects);

    let mut rng = |n: usize| fastrand::usize(0..n.max(1));
    loop {
        let now = now_ms();
        let wait = state
            .next_deadline()
            .map_or(MAX_WAIT_MS, |d| (d - now).clamp(0, MAX_WAIT_MS));
        let event = match rx.recv_timeout(Duration::from_millis(wait as u64)) {
            Ok(Inbox::NewConn(conn, stream)) => {
                shell.conns.insert(conn, stream);
                continue;
            }
            Ok(Inbox::Event(e)) => Some(e),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => unreachable!("the shell holds a sender"),
        };
        let now = now_ms();
        let timed_out = event.is_none();
        if let Some(e) = event {
            if let DaemonEvent::ApplyFinished(Err(msg)) = &e {
                log(format_args!("wallpaper update failed: {msg}"));
            }
            shell.conns.on_event(&e);
            let before = state.core.last_error.clone();
            let watch = matches!(e, DaemonEvent::ApplyFinished(Ok(_))).then(|| e.clone());
            if debug && !matches!(e, DaemonEvent::Tick) {
                log(format_args!("event {e:?}"));
            }
            let effects = state.handle(e, now, &mut rng);
            if let Some(ev) = watch
                && let Some(msg) = silent_apply_error(&ev, &before, &state.core.last_error)
            {
                log(format_args!("wallpaper applied but state not saved: {msg}"));
            }
            shell.apply(effects);
        }
        // Timeouts, and events that arrive after a deadline passed, both run the timers.
        if timed_out || state.next_deadline().is_some_and(|d| d <= now) {
            let effects = state.handle(DaemonEvent::Tick, now, &mut rng);
            shell.apply(effects);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::ApplyDone;
    use crate::core::ApplyKind;
    use crate::imaging::SplitOutput;
    use std::io::Read;

    #[test]
    fn conn_closed_removes_the_entry() {
        let mut m = ConnMap::default();
        let (a, mut peer) = UnixStream::pair().unwrap();
        m.insert(1, a);
        m.on_event(&DaemonEvent::Tick);
        assert_eq!(m.0.len(), 1);
        m.on_event(&DaemonEvent::ConnClosed { conn: 2 });
        assert_eq!(m.0.len(), 1);
        m.on_event(&DaemonEvent::ConnClosed { conn: 1 });
        assert!(m.0.is_empty());
        // the shutdown reached the peer: EOF
        let mut buf = Vec::new();
        assert_eq!(peer.read_to_end(&mut buf).unwrap(), 0);
    }

    #[test]
    fn failed_write_drops_the_connection() {
        let mut m = ConnMap::default();
        let (a, peer) = UnixStream::pair().unwrap();
        drop(peer);
        m.insert(1, a);
        assert!(!m.send(1, &DaemonMsg::Activate));
        assert!(m.0.is_empty());
        assert!(m.send(9, &DaemonMsg::Activate)); // unknown conn is not an error
    }

    #[test]
    fn silent_state_write_errors_are_reported() {
        let done = DaemonEvent::ApplyFinished(Ok(ApplyDone {
            source: "/a".into(),
            split: SplitOutput {
                left: "/l".into(),
                right: "/r".into(),
            },
            kind: ApplyKind::Restore,
            applied_at: 1.0,
        }));
        let none = None;
        let err = Some("disk full".to_string());
        assert_eq!(
            silent_apply_error(&done, &none, &err),
            Some("disk full".into())
        );
        assert_eq!(silent_apply_error(&done, &err, &err), None); // an older error is not new
        assert_eq!(silent_apply_error(&done, &none, &none), None);
        let failed = DaemonEvent::ApplyFinished(Err("x".into()));
        assert_eq!(silent_apply_error(&failed, &none, &err), None); // logged separately
    }
}
