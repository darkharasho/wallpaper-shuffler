//! Message and view types. Views mirror core types so core needs no serde derives.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::core::CurrentRecord;
use crate::core::config::{Config, RotationMode, SettingsPatch, SortMode};
use crate::core::library::WallpaperItem;
use crate::plasma::DependencyStatus;

/// Window or second instance to daemon.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    /// Second launch: open or activate the window; the daemon then closes the connection.
    Show,
    /// First line of a `--window` process (`version` = `CARGO_PKG_VERSION`).
    Attach { pid: u32, version: String },
    Command { id: u64, cmd: Command },
    /// Last line before the window process exits on close.
    Detach { memory: WindowMemory },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Command {
    ApplyPath { path: String },
    Shuffle,
    Cycle { direction: i64 },
    Refresh,
    UpdateSettings { patch: SettingsPatchView },
    SetWallpaperDir { path: String },
    CheckUpdates,
    RestartToUpdate,
}

/// Daemon to window.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DaemonMsg {
    /// Reply to `Attach`; `snapshot.library` is `Some`.
    Welcome { snapshot: AppSnapshot, memory: Option<WindowMemory> },
    /// Pushed on state change; `library` is `Some` only if `library_rev` changed.
    Snapshot { snapshot: AppSnapshot },
    ThumbReady { path: String, thumb: String },
    /// `None` = success; `Some(msg)` feeds the window's error toast.
    Reply { id: u64, error: Option<String> },
    /// Bring the window to front.
    Activate,
    /// Attach refused (another window, version mismatch); the window exits 0.
    Reject { reason: String },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AppSnapshot {
    pub config: ConfigView,
    pub library_rev: u64,
    pub library: Option<Vec<ItemView>>,
    pub current: Option<CurrentView>,
    pub folder_total_size: u64,
    pub deps: DepsView,
    pub updater: UpdaterView,
    /// `Some` iff the timer is armed.
    pub next_run_at: Option<i64>,
    pub is_applying: bool,
    pub last_error: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ConfigView {
    pub wallpaper_dir: String,
    pub auto_rotate: bool,
    pub interval_minutes: i64,
    /// `RotationMode::as_str`.
    pub rotation_mode: String,
    pub avoid_immediate_repeats: bool,
    pub autostart: bool,
    /// `SortMode::as_str`.
    pub sort_mode: String,
    pub last_applied_at: Option<f64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ItemView {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub modified_at: f64,
    pub thumb: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct CurrentView {
    pub name: String,
    pub path: String,
    pub size: Option<u64>,
    pub thumb: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct DepsView {
    pub ready: bool,
    pub message: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct UpdaterView {
    pub is_supported: bool,
    pub status: String,
    pub error: Option<String>,
    pub progress_percent: Option<f64>,
    pub update_available: bool,
    pub update_downloaded: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct SettingsPatchView {
    pub auto_rotate: Option<bool>,
    pub interval_minutes: Option<i64>,
    pub rotation_mode: Option<String>,
    pub sort_mode: Option<String>,
    pub avoid_immediate_repeats: Option<bool>,
    pub autostart: Option<bool>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct WindowMemory {
    pub bounds: Option<BoundsView>,
    pub maximized: bool,
    pub search: String,
    pub scroll_y: f32,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct BoundsView {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

fn path_str(p: &std::path::Path) -> String {
    p.to_string_lossy().into_owned()
}

impl From<&Config> for ConfigView {
    fn from(c: &Config) -> Self {
        Self {
            wallpaper_dir: path_str(&c.wallpaper_dir),
            auto_rotate: c.auto_rotate,
            interval_minutes: c.interval_minutes,
            rotation_mode: c.rotation_mode.as_str().to_string(),
            avoid_immediate_repeats: c.avoid_immediate_repeats,
            autostart: c.autostart,
            sort_mode: c.sort_mode.as_str().to_string(),
            last_applied_at: c.last_applied_at,
        }
    }
}

impl From<&WallpaperItem> for ItemView {
    fn from(i: &WallpaperItem) -> Self {
        Self {
            name: i.name.clone(),
            path: path_str(&i.path),
            size: i.size,
            modified_at: i.modified_at,
            thumb: i.thumb.as_deref().map(path_str),
        }
    }
}

impl From<ItemView> for WallpaperItem {
    fn from(i: ItemView) -> Self {
        Self {
            name: i.name,
            path: PathBuf::from(i.path),
            size: i.size,
            modified_at: i.modified_at,
            thumb: i.thumb.map(PathBuf::from),
        }
    }
}

impl From<&CurrentRecord> for CurrentView {
    fn from(c: &CurrentRecord) -> Self {
        Self {
            name: c.name.clone(),
            path: path_str(&c.path),
            size: c.size,
            thumb: c.thumb.as_deref().map(path_str),
        }
    }
}

impl From<CurrentView> for CurrentRecord {
    fn from(c: CurrentView) -> Self {
        Self {
            name: c.name,
            path: PathBuf::from(c.path),
            size: c.size,
            thumb: c.thumb.map(PathBuf::from),
        }
    }
}

impl From<&DependencyStatus> for DepsView {
    fn from(d: &DependencyStatus) -> Self {
        Self { ready: d.ready, message: d.message.clone() }
    }
}

impl From<&SettingsPatch> for SettingsPatchView {
    fn from(p: &SettingsPatch) -> Self {
        Self {
            auto_rotate: p.auto_rotate,
            interval_minutes: p.interval_minutes,
            rotation_mode: p.rotation_mode.map(|m| m.as_str().to_string()),
            sort_mode: p.sort_mode.map(|m| m.as_str().to_string()),
            avoid_immediate_repeats: p.avoid_immediate_repeats,
            autostart: p.autostart,
        }
    }
}

impl SettingsPatchView {
    /// Unknown mode strings become `None`.
    pub fn into_patch(self) -> SettingsPatch {
        SettingsPatch {
            auto_rotate: self.auto_rotate,
            interval_minutes: self.interval_minutes,
            rotation_mode: self.rotation_mode.as_deref().and_then(RotationMode::parse),
            sort_mode: self.sort_mode.as_deref().and_then(SortMode::parse),
            avoid_immediate_repeats: self.avoid_immediate_repeats,
            autostart: self.autostart,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::{RotationMode, normalize};
    use crate::core::library::WallpaperItem;
    use serde_json::{json, to_string};
    use std::path::Path;

    fn item(n: &str) -> ItemView {
        ItemView { name: n.into(), path: format!("/w/{n}"), size: 10, modified_at: 1.5, thumb: Some(format!("/t/{n}")) }
    }

    #[test]
    fn json_shape_is_pinned() {
        assert_eq!(to_string(&ClientMsg::Show).unwrap(), r#"{"type":"show"}"#);
        assert_eq!(
            to_string(&ClientMsg::Command { id: 7, cmd: Command::Cycle { direction: -1 } }).unwrap(),
            r#"{"type":"command","id":7,"cmd":{"kind":"cycle","direction":-1}}"#
        );
        assert_eq!(
            to_string(&ClientMsg::Command { id: 8, cmd: Command::Shuffle }).unwrap(),
            r#"{"type":"command","id":8,"cmd":{"kind":"shuffle"}}"#
        );
        assert_eq!(to_string(&DaemonMsg::Reply { id: 7, error: None }).unwrap(), r#"{"type":"reply","id":7,"error":null}"#);
        assert_eq!(to_string(&DaemonMsg::Activate).unwrap(), r#"{"type":"activate"}"#);
    }

    fn rt<T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(v: T) {
        let s = to_string(&v).unwrap();
        assert_eq!(serde_json::from_str::<T>(&s).unwrap(), v, "{s}");
    }

    #[test]
    fn client_msgs_round_trip() {
        rt(ClientMsg::Show);
        rt(ClientMsg::Attach { pid: 42, version: "3.0.0".into() });
        let cmds = vec![
            Command::ApplyPath { path: "/a b".into() },
            Command::Shuffle,
            Command::Cycle { direction: 1 },
            Command::Refresh,
            Command::UpdateSettings {
                patch: SettingsPatchView {
                    auto_rotate: Some(true),
                    interval_minutes: Some(15),
                    rotation_mode: Some("sequential".into()),
                    sort_mode: Some("name-desc".into()),
                    avoid_immediate_repeats: Some(false),
                    autostart: Some(true),
                },
            },
            Command::SetWallpaperDir { path: "/x".into() },
            Command::CheckUpdates,
            Command::RestartToUpdate,
        ];
        for (i, cmd) in cmds.into_iter().enumerate() {
            rt(ClientMsg::Command { id: i as u64, cmd });
        }
        rt(ClientMsg::Detach {
            memory: WindowMemory {
                bounds: Some(BoundsView { x: 10.0, y: 20.0, width: 1380.0, height: 920.0 }),
                maximized: true,
                search: "Été 🌅".into(),
                scroll_y: 512.5,
            },
        });
    }

    fn snap(library: Option<Vec<ItemView>>) -> AppSnapshot {
        let cfg = normalize(&json!({}), Path::new("/w"), Path::new("/"));
        AppSnapshot {
            config: ConfigView::from(&cfg),
            library_rev: 3,
            library,
            current: Some(CurrentView { name: "a".into(), path: "/w/a".into(), size: None, thumb: None }),
            folder_total_size: 99,
            deps: DepsView { ready: true, message: String::new() },
            updater: UpdaterView::default(),
            next_run_at: Some(1234),
            is_applying: false,
            last_error: None,
        }
    }

    #[test]
    fn daemon_msgs_round_trip() {
        rt(DaemonMsg::Welcome { snapshot: snap(Some(vec![item("a"), item("b"), item("c")])), memory: None });
        rt(DaemonMsg::Snapshot { snapshot: snap(None) });
        rt(DaemonMsg::ThumbReady { path: "/w/a".into(), thumb: "/t/a".into() });
        rt(DaemonMsg::Reply { id: 1, error: Some("boom".into()) });
        rt(DaemonMsg::Reject { reason: "window already open".into() });
    }

    #[test]
    fn views_convert_from_core() {
        let cfg = normalize(&json!({}), Path::new("/w"), Path::new("/"));
        let v = ConfigView::from(&cfg);
        assert_eq!(v.rotation_mode, "shuffle");
        assert_eq!(v.sort_mode, "name-asc");
        assert_eq!(v.interval_minutes, 30);
        let iv = item("a");
        let w: WallpaperItem = iv.clone().into();
        assert_eq!(ItemView::from(&w), iv);
        let bogus = SettingsPatchView { rotation_mode: Some("bogus".into()), ..Default::default() };
        assert_eq!(bogus.into_patch().rotation_mode, None);
        let seq = SettingsPatchView { rotation_mode: Some("sequential".into()), ..Default::default() };
        assert_eq!(seq.into_patch().rotation_mode, Some(RotationMode::Sequential));
    }
}
