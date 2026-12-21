//! Config file compatible with Electron v2.2.0 (`normalizeConfig` in main.js).

use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Number, Value};

use super::js::{parse_int, resolve_path, truthy};
use super::paths::Paths;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RotationMode {
    Shuffle,
    Sequential,
}

impl RotationMode {
    pub fn as_str(self) -> &'static str {
        match self {
            RotationMode::Shuffle => "shuffle",
            RotationMode::Sequential => "sequential",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "shuffle" => Some(RotationMode::Shuffle),
            "sequential" => Some(RotationMode::Sequential),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortMode {
    NameAsc,
    NameDesc,
    Newest,
    Oldest,
}

impl SortMode {
    pub fn as_str(self) -> &'static str {
        match self {
            SortMode::NameAsc => "name-asc",
            SortMode::NameDesc => "name-desc",
            SortMode::Newest => "newest",
            SortMode::Oldest => "oldest",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "name-asc" => Some(SortMode::NameAsc),
            "name-desc" => Some(SortMode::NameDesc),
            "newest" => Some(SortMode::Newest),
            "oldest" => Some(SortMode::Oldest),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub wallpaper_dir: PathBuf,
    pub auto_rotate: bool,
    pub interval_minutes: i64,
    pub rotation_mode: RotationMode,
    pub avoid_immediate_repeats: bool,
    pub autostart: bool,
    pub has_shown_tray_hint: bool,
    pub sort_mode: SortMode,
    pub last_applied_path: Option<PathBuf>,
    pub last_applied_at: Option<f64>,
    /// Keys this version does not know; written back after the known keys.
    pub extra: Map<String, Value>,
}

/// Partial settings update (applied in Task 9).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SettingsPatch {
    pub auto_rotate: Option<bool>,
    pub interval_minutes: Option<i64>,
    pub rotation_mode: Option<RotationMode>,
    pub sort_mode: Option<SortMode>,
    pub avoid_immediate_repeats: Option<bool>,
    pub autostart: Option<bool>,
}

const KNOWN_KEYS: [&str; 10] = [
    "wallpaperDir",
    "autoRotate",
    "intervalMinutes",
    "rotationMode",
    "avoidImmediateRepeats",
    "autostart",
    "hasShownTrayHint",
    "sortMode",
    "lastAppliedPath",
    "lastAppliedAt",
];

/// A finite JS number as a JSON number; integral values are written as integers.
pub(crate) fn f64_to_value(f: f64) -> Value {
    if f.fract() == 0.0 && f.abs() < 9.0e15 {
        Value::Number(Number::from(f as i64))
    } else {
        Number::from_f64(f).map_or(Value::Null, Value::Number)
    }
}

/// `Number.isFinite(v)` for a JSON value (numbers only).
pub(crate) fn finite_number(v: Option<&Value>) -> Option<f64> {
    match v {
        Some(Value::Number(n)) => n.as_f64().filter(|f| f.is_finite()),
        _ => None,
    }
}

fn non_blank_str(v: Option<&Value>) -> Option<&str> {
    match v {
        Some(Value::String(s)) if !s.trim_matches(is_trim_space).is_empty() => Some(s),
        _ => None,
    }
}

/// JS `String.prototype.trim` whitespace.
fn is_trim_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

pub(crate) fn non_blank(v: Option<&Value>) -> Option<&str> {
    non_blank_str(v)
}

pub fn normalize(raw: &Value, defaults_dir: &Path, cwd: &Path) -> Config {
    let empty = Map::new();
    let obj = raw.as_object().unwrap_or(&empty);
    let get = |k: &str| obj.get(k);
    let interval_minutes = get("intervalMinutes")
        .and_then(parse_int)
        .map_or(30, |i| i.clamp(1, 1440));
    let bool_or = |k: &str, d: bool| match get(k) {
        Some(Value::Bool(b)) => *b,
        _ => d,
    };
    let extra = obj
        .iter()
        .filter(|(k, _)| !KNOWN_KEYS.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    Config {
        wallpaper_dir: non_blank(get("wallpaperDir"))
            .map_or_else(|| defaults_dir.to_path_buf(), |s| resolve_path(s, cwd)),
        auto_rotate: get("autoRotate").is_some_and(truthy),
        interval_minutes,
        rotation_mode: get("rotationMode")
            .and_then(Value::as_str)
            .and_then(RotationMode::parse)
            .unwrap_or(RotationMode::Shuffle),
        avoid_immediate_repeats: bool_or("avoidImmediateRepeats", true),
        autostart: bool_or("autostart", true),
        has_shown_tray_hint: get("hasShownTrayHint").is_some_and(truthy),
        sort_mode: get("sortMode")
            .and_then(Value::as_str)
            .and_then(SortMode::parse)
            .unwrap_or(SortMode::NameAsc),
        last_applied_path: non_blank(get("lastAppliedPath")).map(|s| resolve_path(s, cwd)),
        last_applied_at: finite_number(get("lastAppliedAt")),
        extra,
    }
}

fn cwd() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"))
}

/// Reads the config file; a missing or invalid file gives the defaults.
pub fn load(paths: &Paths) -> Config {
    let raw = std::fs::read_to_string(&paths.config_path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .unwrap_or(Value::Null);
    normalize(&raw, &paths.default_wallpaper_dir, &cwd())
}

pub fn to_json(cfg: &Config) -> io::Result<String> {
    let mut m = Map::new();
    m.insert(
        "wallpaperDir".into(),
        Value::String(cfg.wallpaper_dir.to_string_lossy().into_owned()),
    );
    m.insert("autoRotate".into(), Value::Bool(cfg.auto_rotate));
    m.insert(
        "intervalMinutes".into(),
        Value::Number(Number::from(cfg.interval_minutes)),
    );
    m.insert("rotationMode".into(), cfg.rotation_mode.as_str().into());
    m.insert(
        "avoidImmediateRepeats".into(),
        Value::Bool(cfg.avoid_immediate_repeats),
    );
    m.insert("autostart".into(), Value::Bool(cfg.autostart));
    m.insert(
        "hasShownTrayHint".into(),
        Value::Bool(cfg.has_shown_tray_hint),
    );
    m.insert("sortMode".into(), cfg.sort_mode.as_str().into());
    m.insert(
        "lastAppliedPath".into(),
        cfg.last_applied_path.as_ref().map_or(Value::Null, |p| {
            Value::String(p.to_string_lossy().into_owned())
        }),
    );
    m.insert(
        "lastAppliedAt".into(),
        cfg.last_applied_at.map_or(Value::Null, f64_to_value),
    );
    for (k, v) in &cfg.extra {
        m.insert(k.clone(), v.clone());
    }
    let text = serde_json::to_string_pretty(&Value::Object(m)).map_err(io::Error::other)?;
    Ok(format!("{text}\n"))
}

/// Writes `text` to a sibling temp file, then renames it over `path`.
pub(crate) fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    if let Err(e) = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path)) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

pub fn persist(cfg: &Config, paths: &Paths) -> io::Result<()> {
    paths.ensure_dirs()?;
    write_atomic(&paths.config_path, &to_json(cfg)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn norm(v: Value) -> Config {
        normalize(&v, Path::new("/def"), Path::new("/cwd"))
    }

    #[test]
    fn defaults() {
        let c = norm(json!({}));
        assert!(!c.auto_rotate);
        assert_eq!(c.interval_minutes, 30);
        assert_eq!(c.rotation_mode, RotationMode::Shuffle);
        assert!(c.avoid_immediate_repeats);
        assert!(c.autostart);
        assert!(!c.has_shown_tray_hint);
        assert_eq!(c.sort_mode, SortMode::NameAsc);
        assert_eq!(c.last_applied_path, None);
        assert_eq!(c.last_applied_at, None);
        assert_eq!(c.wallpaper_dir, PathBuf::from("/def"));
        assert_eq!(norm(json!([1])), c);
    }

    #[test]
    fn normalize_clamps_and_coerces() {
        let i = |v: Value| norm(json!({ "intervalMinutes": v })).interval_minutes;
        assert_eq!(i(json!("5000")), 1440);
        assert_eq!(i(json!(0)), 1);
        assert_eq!(i(json!("abc")), 30);
        assert_eq!(i(json!("45abc")), 45);
        assert!(norm(json!({"autoRotate": "false"})).auto_rotate);
        assert!(norm(json!({"avoidImmediateRepeats": "yes"})).avoid_immediate_repeats);
        assert!(norm(json!({"autostart": 0})).autostart);
        assert!(!norm(json!({"autostart": false})).autostart);
        assert!(norm(json!({"hasShownTrayHint": 1})).has_shown_tray_hint);
        assert_eq!(
            norm(json!({"rotationMode": "random"})).rotation_mode,
            RotationMode::Shuffle
        );
        assert_eq!(
            norm(json!({"rotationMode": "sequential"})).rotation_mode,
            RotationMode::Sequential
        );
        assert_eq!(
            norm(json!({"sortMode": "size"})).sort_mode,
            SortMode::NameAsc
        );
        assert_eq!(
            norm(json!({"sortMode": "oldest"})).sort_mode,
            SortMode::Oldest
        );
        assert_eq!(
            norm(json!({"wallpaperDir": "  "})).wallpaper_dir,
            PathBuf::from("/def")
        );
        assert_eq!(
            norm(json!({"wallpaperDir": "/a/./b/"})).wallpaper_dir,
            PathBuf::from("/a/b")
        );
        assert_eq!(norm(json!({"lastAppliedPath": ""})).last_applied_path, None);
        assert_eq!(norm(json!({"lastAppliedAt": "123"})).last_applied_at, None);
        assert_eq!(
            norm(json!({"lastAppliedAt": 1797815901167_i64})).last_applied_at,
            Some(1797815901167.0)
        );
    }

    const REAL: &str = r#"{
  "wallpaperDir": "/home/user/Pictures/Wallpapers/Double Screen",
  "autoRotate": true,
  "intervalMinutes": 30,
  "rotationMode": "shuffle",
  "avoidImmediateRepeats": true,
  "autostart": true,
  "hasShownTrayHint": true,
  "sortMode": "name-asc",
  "lastAppliedPath": "/home/user/Pictures/Wallpapers/Double Screen/aishot-1507.jpg",
  "lastAppliedAt": 1797819506538
}
"#;

    #[test]
    fn persist_matches_electron_layout() {
        let raw: Value = serde_json::from_str(REAL).unwrap();
        let c = norm(raw);
        assert_eq!(to_json(&c).unwrap(), REAL);
    }

    #[test]
    fn unknown_keys_preserved_on_persist() {
        let with_extra = REAL.replace("\n}\n", ",\n  \"futureKey\": [\n    1\n  ]\n}\n");
        let raw: Value = serde_json::from_str(&with_extra).unwrap();
        let c = norm(raw);
        assert_eq!(c.extra.len(), 1);
        assert_eq!(to_json(&c).unwrap(), with_extra);
        // Known keys given out of order still come first.
        let c = norm(json!({"futureKey": 1, "autoRotate": true}));
        let text = to_json(&c).unwrap();
        assert!(text.find("lastAppliedAt").unwrap() < text.find("futureKey").unwrap());
    }

    #[test]
    fn fractional_last_applied_at_stays_float() {
        let c = norm(json!({"lastAppliedAt": 1.5}));
        assert!(to_json(&c).unwrap().contains("\"lastAppliedAt\": 1.5"));
    }

    #[test]
    fn invalid_json_loads_defaults() {
        let tmp = tempfile::tempdir().unwrap();
        let p = Paths::from_home(tmp.path());
        p.ensure_dirs().unwrap();
        std::fs::write(&p.config_path, "{\"wallpaperDir\": ").unwrap();
        let c = load(&p);
        assert_eq!(c.wallpaper_dir, p.default_wallpaper_dir);
        assert_eq!(c.interval_minutes, 30);
        // Missing file as well.
        std::fs::remove_file(&p.config_path).unwrap();
        assert_eq!(load(&p), c);
    }

    #[test]
    fn persist_is_atomic() {
        let tmp = tempfile::tempdir().unwrap();
        let p = Paths::from_home(tmp.path());
        let c = norm(json!({"intervalMinutes": 12}));
        persist(&c, &p).unwrap();
        let tmps: Vec<_> = std::fs::read_dir(&p.config_dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|x| x == "tmp"))
            .collect();
        assert!(tmps.is_empty());
        let back: Value =
            serde_json::from_str(&std::fs::read_to_string(&p.config_path).unwrap()).unwrap();
        assert_eq!(back["intervalMinutes"], json!(12));
    }
}
