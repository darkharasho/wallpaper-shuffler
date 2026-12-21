//! Connection from the window process to the daemon. No GPUI.

use std::io;
use std::path::Path;
use std::sync::Mutex;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::ipc::framing::{LineReader, write_msg};
use crate::ipc::instance;
use crate::ipc::proto::{AppSnapshot, ClientMsg, DaemonMsg, WindowMemory};

// The shapes are the task's interface; events are short-lived and few.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum ClientEvent {
    Msg(DaemonMsg),
    Closed,
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum ClientAction {
    Apply(DaemonMsg),
    Activate,
    Exit(i32),
}

/// What the window does with an event from the daemon connection.
pub fn on_client_event(ev: ClientEvent) -> ClientAction {
    match ev {
        ClientEvent::Closed => ClientAction::Exit(0),
        ClientEvent::Msg(DaemonMsg::Reject { .. }) => ClientAction::Exit(0),
        ClientEvent::Msg(DaemonMsg::Activate) => ClientAction::Activate,
        ClientEvent::Msg(msg) => ClientAction::Apply(msg),
    }
}

pub const WELCOME_TIMEOUT: Duration = Duration::from_secs(5);

pub struct CoreClient {
    writer: Mutex<UnixStream>,
    next_id: AtomicU64,
}

impl CoreClient {
    /// Attaches to the daemon at `path`. Waits up to `WELCOME_TIMEOUT` for `Welcome`; a `Reject` (error kind `PermissionDenied`),
    /// anything else, or silence is an error. Afterwards a reader thread forwards every message
    /// as `ClientEvent::Msg`, ending with `ClientEvent::Closed`.
    pub fn connect(
        path: &Path,
    ) -> io::Result<(CoreClient, AppSnapshot, Option<WindowMemory>, async_channel::Receiver<ClientEvent>)> {
        let stream = instance::connect(path)?;
        let mut writer = stream.try_clone()?;
        write_msg(
            &mut writer,
            &ClientMsg::Attach { pid: std::process::id(), version: env!("CARGO_PKG_VERSION").into() },
        )?;
        stream.set_read_timeout(Some(WELCOME_TIMEOUT))?;
        let mut reader = LineReader::new(stream.try_clone()?);
        let (snapshot, memory) = match reader.next::<DaemonMsg>() {
            Ok(Some(DaemonMsg::Welcome { snapshot, memory })) => (snapshot, memory),
            Ok(Some(DaemonMsg::Reject { reason })) => {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, reason));
            }
            Ok(Some(other)) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("expected Welcome, got {other:?}"),
                ));
            }
            Ok(None) => {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "daemon closed the connection"));
            }
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "no Welcome from the daemon"));
            }
            Err(e) => return Err(e),
        };
        stream.set_read_timeout(None)?;
        let (tx, rx) = async_channel::unbounded();
        std::thread::Builder::new().name("ws-client-reader".into()).spawn(move || {
            loop {
                match reader.next::<DaemonMsg>() {
                    Ok(Some(msg)) => {
                        if tx.send_blocking(ClientEvent::Msg(msg)).is_err() {
                            return;
                        }
                    }
                    Ok(None) => {
                        let _ = tx.send_blocking(ClientEvent::Closed);
                        return;
                    }
                    Err(e) => {
                        eprintln!("wallpaper-shuffler: lost the daemon connection: {e}");
                        let _ = tx.send_blocking(ClientEvent::Closed);
                        return;
                    }
                }
            }
        })?;
        Ok((CoreClient { writer: Mutex::new(writer), next_id: AtomicU64::new(1) }, snapshot, memory, rx))
    }

    pub fn send(&self, msg: &ClientMsg) -> io::Result<()> {
        let mut w = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        write_msg(&mut *w, msg)
    }

    /// Command ids start at 1.
    pub fn next_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::framing::{LineReader, write_msg};
    use crate::ipc::proto::*;
    use std::os::unix::net::UnixListener;

    fn snapshot(n: usize) -> AppSnapshot {
        let cfg = crate::core::config::normalize(
            &serde_json::json!({}),
            Path::new("/w"),
            Path::new("/"),
        );
        AppSnapshot {
            config: ConfigView::from(&cfg),
            library_rev: 1,
            library: Some(
                (0..n)
                    .map(|i| ItemView {
                        name: format!("w{i}.png"),
                        path: format!("/w/w{i}.png"),
                        size: 1,
                        modified_at: 1.0,
                        thumb: None,
                    })
                    .collect(),
            ),
            current: None,
            folder_total_size: 2,
            deps: DepsView { ready: true, message: String::new() },
            updater: UpdaterView::default(),
            next_run_at: None,
            is_applying: false,
            last_error: None,
        }
    }

    /// Next event within 1 s, so a regression fails instead of hanging.
    fn recv_within(rx: &async_channel::Receiver<ClientEvent>) -> ClientEvent {
        let deadline = std::time::Instant::now() + Duration::from_secs(1);
        loop {
            match rx.try_recv() {
                Ok(ev) => return ev,
                Err(async_channel::TryRecvError::Closed) => panic!("channel closed"),
                Err(async_channel::TryRecvError::Empty) => {
                    assert!(std::time::Instant::now() < deadline, "no event within 1s");
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }

    #[test]
    fn window_exits_when_socket_closes() {
        assert!(matches!(on_client_event(ClientEvent::Closed), ClientAction::Exit(0)));
        assert!(matches!(
            on_client_event(ClientEvent::Msg(DaemonMsg::Reject { reason: "x".into() })),
            ClientAction::Exit(0)
        ));
        assert!(matches!(on_client_event(ClientEvent::Msg(DaemonMsg::Activate)), ClientAction::Activate));
        assert!(matches!(
            on_client_event(ClientEvent::Msg(DaemonMsg::Snapshot { snapshot: snapshot(0) })),
            ClientAction::Apply(_)
        ));
    }

    #[test]
    fn client_connect_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let memory = WindowMemory { bounds: None, maximized: true, search: "q".into(), scroll_y: 3.0 };
        let m2 = memory.clone();
        let daemon = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut r = LineReader::new(stream.try_clone().unwrap());
            let got: ClientMsg = r.next().unwrap().unwrap();
            assert_eq!(got, ClientMsg::Attach { pid: std::process::id(), version: "3.0.0".into() });
            let mut w = stream;
            write_msg(&mut w, &DaemonMsg::Welcome { snapshot: snapshot(2), memory: Some(m2) }).unwrap();
            write_msg(&mut w, &DaemonMsg::Reply { id: 1, error: None }).unwrap();
        });
        let (client, snap, mem, rx) = CoreClient::connect(&path).unwrap();
        assert_eq!(snap, snapshot(2));
        assert_eq!(snap.library.as_ref().unwrap().len(), 2);
        assert_eq!(mem, Some(memory));
        assert_eq!(client.next_id(), 1);
        assert_eq!(client.next_id(), 2);
        let first = recv_within(&rx);
        assert!(matches!(first, ClientEvent::Msg(DaemonMsg::Reply { id: 1, error: None })), "{first:?}");
        let second = recv_within(&rx);
        assert!(matches!(second, ClientEvent::Closed), "{second:?}");
        daemon.join().unwrap();
    }

    #[test]
    fn connect_rejected_errors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let daemon = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut r = LineReader::new(stream.try_clone().unwrap());
            let _: Option<ClientMsg> = r.next().unwrap();
            let mut w = stream;
            write_msg(&mut w, &DaemonMsg::Reject { reason: "window already open".into() }).unwrap();
        });
        let err = CoreClient::connect(&path).map(|_| ()).unwrap_err();
        assert!(err.to_string().contains("window already open"), "{err}");
        daemon.join().unwrap();
    }
}
