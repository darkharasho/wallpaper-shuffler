//! Plasma wallpaper control over D-Bus (`org.kde.PlasmaShell.evaluateScript`).

use std::sync::Mutex;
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

pub struct PlasmaDesktop {
    address: Option<String>,
    conn: Mutex<Option<Connection>>,
}

impl PlasmaDesktop {
    pub fn new() -> Self {
        Self {
            address: None,
            conn: Mutex::new(None),
        }
    }

    /// Connects to an explicit bus address (tests).
    pub fn with_address(addr: String) -> Self {
        Self {
            address: Some(addr),
            conn: Mutex::new(None),
        }
    }

    fn connect(&self) -> Result<Connection, String> {
        let r = match &self.address {
            None => Connection::session(),
            Some(a) => {
                zbus::blocking::connection::Builder::address(a.as_str()).and_then(|b| b.build())
            }
        };
        r.map_err(|e| format!("Unable to connect to D-Bus: {e}"))
    }

    /// Runs `f` on the cached connection (opening it lazily). On error the
    /// connection is dropped and the call retried once on a fresh one.
    fn with_conn<T>(&self, f: impl Fn(&Connection) -> zbus::Result<T>) -> Result<T, String> {
        let mut guard = self.conn.lock().unwrap_or_else(|p| p.into_inner());
        let mut last = String::new();
        for _ in 0..2 {
            if guard.is_none() {
                *guard = Some(self.connect()?);
            }
            match f(guard.as_ref().expect("connection set")) {
                Ok(v) => return Ok(v),
                Err(e) => {
                    last = e.to_string();
                    *guard = None;
                }
            }
        }
        Err(last)
    }

    fn evaluate(&self, script: &str) -> Result<String, String> {
        self.with_conn(|c| {
            let msg = c.call_method(
                Some(SHELL_NAME),
                "/PlasmaShell",
                Some("org.kde.PlasmaShell"),
                "evaluateScript",
                &(script,),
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
