//! `active-state.json` (`readActiveState` / `writeActiveState` in main.js).

use std::io;
use std::path::PathBuf;

use serde_json::{Map, Value};

use super::config::{f64_to_value, finite_number, non_blank, write_atomic};
use super::js::resolve_path;
use super::paths::Paths;

#[derive(Debug, Clone, PartialEq)]
pub struct ActiveState {
    pub source_path: Option<PathBuf>,
    pub output_files: Vec<PathBuf>,
    pub current_wallpaper_uri: Option<String>,
    pub applied_at: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActiveWrite {
    pub source_path: Option<PathBuf>,
    pub output_files: [PathBuf; 2],
    pub current_wallpaper_uri: String,
    pub applied_at: f64,
    pub reason: String,
}

fn read_raw(paths: &Paths) -> Option<Map<String, Value>> {
    let text = std::fs::read_to_string(&paths.active_state_path).ok()?;
    match serde_json::from_str::<Value>(&text).ok()? {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

/// `None` when the file is missing, invalid or not an object. Missing files are dropped.
pub fn read_active_state(paths: &Paths) -> Option<ActiveState> {
    let raw = read_raw(paths)?;
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    let source_path = match raw.get("sourcePath") {
        Some(Value::String(s)) if std::path::Path::new(s).exists() => Some(resolve_path(s, &cwd)),
        _ => None,
    };
    let output_files = match raw.get("outputFiles") {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_str)
            .filter(|s| std::path::Path::new(s).exists())
            .map(PathBuf::from)
            .collect(),
        _ => Vec::new(),
    };
    Some(ActiveState {
        source_path,
        output_files,
        current_wallpaper_uri: non_blank(raw.get("currentWallpaperUri")).map(str::to_string),
        applied_at: finite_number(raw.get("appliedAt")),
    })
}

fn path_value(p: &std::path::Path) -> Value {
    Value::String(p.to_string_lossy().into_owned())
}

pub fn write_active_state(paths: &Paths, s: &ActiveWrite) -> io::Result<()> {
    paths.ensure_dirs()?;
    let mut m = Map::new();
    m.insert(
        "sourcePath".into(),
        s.source_path.as_deref().map_or(Value::Null, path_value),
    );
    m.insert(
        "outputFiles".into(),
        Value::Array(s.output_files.iter().map(|p| path_value(p)).collect()),
    );
    m.insert(
        "currentWallpaperUri".into(),
        Value::String(s.current_wallpaper_uri.clone()),
    );
    m.insert("appliedAt".into(), f64_to_value(s.applied_at));
    m.insert("reason".into(), Value::String(s.reason.clone()));
    let text = format!("{}\n", serde_json::to_string_pretty(&Value::Object(m))?);
    write_atomic(&paths.active_state_path, &text)
}

/// Catch-up rewrite: sets `appliedAt`, keeping the other keys and their order.
pub fn patch_active_applied_at(paths: &Paths, at: f64) -> io::Result<()> {
    let mut raw = read_raw(paths).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "active state missing or invalid",
        )
    })?;
    raw.insert("appliedAt".into(), f64_to_value(at));
    let text = format!("{}\n", serde_json::to_string_pretty(&Value::Object(raw))?);
    write_atomic(&paths.active_state_path, &text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn setup() -> (tempfile::TempDir, Paths) {
        let tmp = tempfile::tempdir().unwrap();
        let p = Paths::from_home(tmp.path());
        p.ensure_dirs().unwrap();
        (tmp, p)
    }

    #[test]
    fn active_state_filters_missing() {
        let (tmp, p) = setup();
        let ok = tmp.path().join("a.png");
        std::fs::write(&ok, b"x").unwrap();
        let gone = tmp.path().join("gone.png");
        let doc = json!({
            "sourcePath": gone,
            "outputFiles": [ok, gone],
            "currentWallpaperUri": "file:///a.png",
            "appliedAt": "x",
        });
        std::fs::write(&p.active_state_path, doc.to_string()).unwrap();
        let s = read_active_state(&p).unwrap();
        assert_eq!(s.source_path, None);
        assert_eq!(s.output_files, vec![ok]);
        assert_eq!(s.current_wallpaper_uri.as_deref(), Some("file:///a.png"));
        assert_eq!(s.applied_at, None);
        std::fs::write(&p.active_state_path, "[1]").unwrap();
        assert_eq!(read_active_state(&p), None);
    }

    fn sample(tmp: &std::path::Path) -> ActiveWrite {
        ActiveWrite {
            source_path: Some(tmp.join("src.jpg")),
            output_files: [tmp.join("l.png"), tmp.join("r.png")],
            current_wallpaper_uri: "file:///l.png".into(),
            applied_at: 1797819506538.0,
            reason: "auto-rotate".into(),
        }
    }

    #[test]
    fn write_active_state_shape() {
        let (tmp, p) = setup();
        write_active_state(&p, &sample(tmp.path())).unwrap();
        let text = std::fs::read_to_string(&p.active_state_path).unwrap();
        let keys: Vec<String> = serde_json::from_str::<Map<String, Value>>(&text)
            .unwrap()
            .keys()
            .cloned()
            .collect();
        assert_eq!(
            keys,
            [
                "sourcePath",
                "outputFiles",
                "currentWallpaperUri",
                "appliedAt",
                "reason"
            ]
        );
        assert!(text.contains("\"appliedAt\": 1797819506538,"));
        assert!(text.ends_with("}\n"));
    }

    #[test]
    fn patch_active_applied_at_keeps_other_keys() {
        let (tmp, p) = setup();
        write_active_state(&p, &sample(tmp.path())).unwrap();
        patch_active_applied_at(&p, 1797819999999.0).unwrap();
        let text = std::fs::read_to_string(&p.active_state_path).unwrap();
        let m: Map<String, Value> = serde_json::from_str(&text).unwrap();
        assert_eq!(m["appliedAt"], json!(1797819999999_i64));
        assert_eq!(m["reason"], json!("auto-rotate"));
        assert_eq!(m.keys().nth(3).unwrap(), "appliedAt");
        assert_eq!(m.len(), 5);
    }
}
