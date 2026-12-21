//! Plasma wallpaper control over D-Bus (`org.kde.PlasmaShell.evaluateScript`).

use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;
use zbus::blocking::Connection;

pub const READY_MESSAGE: &str = "Ready for KDE Plasma dual-screen control";
pub const NOT_READY_MESSAGE: &str = "Waiting for the KDE Plasma shell on D-Bus to apply wallpapers";

const SHELL_NAME: &str = "org.kde.plasmashell";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencyStatus {
    pub ready: bool,
    pub message: String,
}

pub trait Desktop: Send + Sync {
    fn status(&self) -> DependencyStatus;
    fn apply(&self, left_url: &str, right_url: &str) -> Result<(), String>;
}

/// The Plasma script, byte-identical to v2.2.0's `buildDesktopScript`.
pub fn desktop_script(left_url: &str, right_url: &str) -> String {
    format!(
        "\n    var allDesktops = desktops();\n    for (var i = 0; i < allDesktops.length; i++) {{\n      var desktop = allDesktops[i];\n      desktop.currentConfigGroup = ['Wallpaper', 'org.kde.image', 'General'];\n      if (desktop.screen === 0) {{\n        desktop.writeConfig('Image', '{left_url}');\n      }} else if (desktop.screen === 1) {{\n        desktop.writeConfig('Image', '{right_url}');\n      }}\n    }}\n  "
    )
}

type Op<T> = Arc<dyn Fn(&Connection) -> zbus::Result<T> + Send + Sync>;

/// Upper bound for one D-Bus operation (connect + call).
const CALL_TIMEOUT: Duration = Duration::from_secs(10);

pub struct PlasmaDesktop {
    address: Option<String>,
    timeout: Duration,
    conn: Mutex<Option<Connection>>,
}

impl PlasmaDesktop {
    pub fn new() -> Self {
        Self {
            address: None,
            timeout: CALL_TIMEOUT,
            conn: Mutex::new(None),
        }
    }

    /// Connects to an explicit bus address (tests).
    pub fn with_address(addr: String) -> Self {
        Self {
            address: Some(addr),
            ..Self::new()
        }
    }

    /// Overrides the per-operation timeout.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    fn connect(address: Option<&str>, timeout: Duration) -> Result<Connection, String> {
        let r = match address {
            None => zbus::blocking::connection::Builder::session(),
            Some(a) => zbus::blocking::connection::Builder::address(a),
        }
        .and_then(|b| b.method_timeout(timeout).build());
        r.map_err(|e| format!("Unable to connect to D-Bus: {e}"))
    }

    /// One attempt on a worker thread, bounded by `self.timeout`. The cached
    /// connection is taken out of the mutex for the duration (never held across
    /// the wait) and only put back on success; on timeout or error it is dropped.
    fn attempt<T: Send + 'static>(&self, f: &Op<T>) -> Result<T, (String, bool)> {
        let cached = self.conn.lock().unwrap_or_else(|p| p.into_inner()).take();
        let (tx, rx) = mpsc::channel();
        let (f, address, timeout) = (f.clone(), self.address.clone(), self.timeout);
        std::thread::spawn(move || {
            let conn = match cached {
                Some(c) => c,
                None => match Self::connect(address.as_deref(), timeout) {
                    Ok(c) => c,
                    Err(e) => {
                        let _ = tx.send(Err((e, false)));
                        return;
                    }
                },
            };
            let r = match f(&conn) {
                Ok(v) => Ok((v, conn)),
                Err(e) => Err((e.to_string(), matches!(e, zbus::Error::InputOutput(_)))),
            };
            let _ = tx.send(r);
        });
        match rx.recv_timeout(self.timeout) {
            Ok(Ok((v, conn))) => {
                *self.conn.lock().unwrap_or_else(|p| p.into_inner()) = Some(conn);
                Ok(v)
            }
            Ok(Err(e)) => Err(e),
            Err(_) => Err(("timed out waiting for D-Bus reply".to_string(), false)),
        }
    }

    /// Runs `f` on a lazily opened connection. Retries once on a fresh
    /// connection only for transport errors, not D-Bus error replies or timeouts.
    fn with_conn<T: Send + 'static>(
        &self,
        f: impl Fn(&Connection) -> zbus::Result<T> + Send + Sync + 'static,
    ) -> Result<T, String> {
        let f: Op<T> = Arc::new(f);
        match self.attempt(&f) {
            Err((_, true)) => self.attempt(&f).map_err(|(e, _)| e),
            r => r.map_err(|(e, _)| e),
        }
    }

    fn evaluate(&self, script: &str) -> Result<String, String> {
        let script = script.to_string();
        self.with_conn(move |c| {
            let msg = c.call_method(
                Some(SHELL_NAME),
                "/PlasmaShell",
                Some("org.kde.PlasmaShell"),
                "evaluateScript",
                &(script.as_str(),),
            )?;
            msg.body().deserialize::<String>()
        })
        .map_err(|e| format!("Plasma evaluateScript failed: {e}"))
    }

    fn probe(&self) -> bool {
        let owned = self
            .with_conn(|c| {
                let msg = c.call_method(
                    Some("org.freedesktop.DBus"),
                    "/org/freedesktop/DBus",
                    Some("org.freedesktop.DBus"),
                    "NameHasOwner",
                    &(SHELL_NAME,),
                )?;
                msg.body().deserialize::<bool>()
            })
            .unwrap_or(false);
        owned
            && self
                .evaluate("print(desktops().length)")
                .ok()
                .and_then(|s| s.trim().parse::<i64>().ok())
                .is_some_and(|n| n > 0)
    }
}

impl Default for PlasmaDesktop {
    fn default() -> Self {
        Self::new()
    }
}

impl Desktop for PlasmaDesktop {
    fn status(&self) -> DependencyStatus {
        let ready = self.probe();
        DependencyStatus {
            ready,
            message: if ready {
                READY_MESSAGE
            } else {
                NOT_READY_MESSAGE
            }
            .to_string(),
        }
    }

    fn apply(&self, left_url: &str, right_url: &str) -> Result<(), String> {
        self.evaluate(&desktop_script(left_url, right_url))
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_is_byte_identical() {
        const EXPECTED: &str = "\n    var allDesktops = desktops();\n    for (var i = 0; i < allDesktops.length; i++) {\n      var desktop = allDesktops[i];\n      desktop.currentConfigGroup = ['Wallpaper', 'org.kde.image', 'General'];\n      if (desktop.screen === 0) {\n        desktop.writeConfig('Image', 'file:///l.png');\n      } else if (desktop.screen === 1) {\n        desktop.writeConfig('Image', 'file:///r.png');\n      }\n    }\n  ";
        assert_eq!(desktop_script("file:///l.png", "file:///r.png"), EXPECTED);
    }

    #[test]
    fn status_without_bus_is_not_ready() {
        let d = PlasmaDesktop::with_address("unix:path=/nonexistent".into());
        let s = d.status();
        assert!(!s.ready);
        assert_eq!(s.message, NOT_READY_MESSAGE);
        let e = d.apply("file:///l.png", "file:///r.png").unwrap_err();
        assert!(!e.is_empty());
    }

    #[test]
    fn unresponsive_bus_times_out() {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("bus");
        let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        let _acceptor = std::thread::spawn(move || {
            let held: Vec<_> = listener.incoming().flatten().collect();
            std::thread::sleep(Duration::from_secs(5));
            drop(held);
        });
        let d = PlasmaDesktop::with_address(format!("unix:path={}", sock.display()))
            .with_timeout(Duration::from_millis(300));
        let t = std::time::Instant::now();
        assert!(d.apply("file:///l.png", "file:///r.png").is_err());
        assert!(!d.status().ready);
        assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    }

    /// Manual: applies a split wallpaper to the real session, reads back, restores.
    #[test]
    #[ignore]
    fn real_apply() {
        use crate::core::js::file_url;
        let d = PlasmaDesktop::new();
        let st = d.status();
        println!("status: {st:?}");
        assert!(st.ready);
        let readback = || {
            d.evaluate("var o=[];var a=desktops();for(var i=0;i<a.length;i++){a[i].currentConfigGroup=['Wallpaper','org.kde.image','General'];o.push(a[i].screen+'='+a[i].readConfig('Image'));}print(o.join('\\n'))")
                .unwrap()
        };
        println!("before:\n{}", readback());
        let src = std::env::var("WS_SRC").expect("WS_SRC");
        let tmp = tempfile::tempdir().unwrap();
        let out = crate::imaging::split::split_wallpaper(std::path::Path::new(&src), tmp.path(), 1)
            .unwrap();
        d.apply(&file_url(&out.left), &file_url(&out.right))
            .unwrap();
        let after = readback();
        println!("after split apply:\n{after}");
        assert!(after.contains(&file_url(&out.left)) && after.contains(&file_url(&out.right)));
        let (l, r) = (
            std::env::var("WS_L").unwrap(),
            std::env::var("WS_R").unwrap(),
        );
        d.apply(
            &file_url(std::path::Path::new(&l)),
            &file_url(std::path::Path::new(&r)),
        )
        .unwrap();
        let restored = readback();
        println!("after restore:\n{restored}");
        assert!(restored.contains(&file_url(std::path::Path::new(&l))));
        assert!(restored.contains(&file_url(std::path::Path::new(&r))));
    }
}
