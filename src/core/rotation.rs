//! Rotation rules: recent history, sequential/shuffle targets, timer delay, startup catch-up.

use std::path::{Path, PathBuf};

use super::config::{Config, RotationMode};
use super::library::WallpaperItem;

const NO_WALLPAPERS: &str = "No wallpapers available";

/// Move `path` to the end of the history and cap it at `max(len - 1, 1)`.
pub fn mark_recent(recent: &mut Vec<PathBuf>, path: &Path, library_len: usize) {
    recent.retain(|p| p != path);
    recent.push(path.to_path_buf());
    let max_size = library_len.saturating_sub(1).max(1);
    if recent.len() > max_size {
        recent.drain(..recent.len() - max_size);
    }
}

pub fn sequential_index(
    library: &[WallpaperItem],
    current: Option<&Path>,
    offset: i64,
) -> Result<usize, String> {
    if library.is_empty() {
        return Err(NO_WALLPAPERS.to_string());
    }
    let Some(cur) = current else { return Ok(0) };
    let Some(idx) = library.iter().position(|i| i.path == cur) else {
        return Ok(0);
    };
    let len = library.len() as i64;
    Ok((idx as i64 + offset).rem_euclid(len) as usize)
}

pub fn shuffle_index(
    library: &[WallpaperItem],
    current: Option<&Path>,
    recent: &[PathBuf],
    avoid_repeats: bool,
    rng: &mut dyn FnMut(usize) -> usize,
) -> Result<usize, String> {
    if library.is_empty() {
        return Err(NO_WALLPAPERS.to_string());
    }
    let mut pool: Vec<usize> = (0..library.len()).collect();
    if let (true, Some(cur), true) = (avoid_repeats, current, pool.len() > 1) {
        pool.retain(|&i| library[i].path != cur);
    }
    let unseen: Vec<usize> = pool
        .iter()
        .copied()
        .filter(|&i| !recent.contains(&library[i].path))
        .collect();
    let source = if unseen.is_empty() { &pool } else { &unseen };
    Ok(source[rng(source.len()).min(source.len() - 1)])
}

/// Delay until the next rotation. Mirrors JS: `interval - (elapsed % interval)`,
/// where `%` keeps the sign of `elapsed` (clock moved back yields more than a full interval).
pub fn next_delay_ms(
    now: i64,
    last_applied_at: Option<f64>,
    interval_minutes: i64,
    force_full: bool,
) -> i64 {
    let interval = (interval_minutes * 60_000) as f64;
    let mut delay = interval;
    if !force_full && let Some(last) = last_applied_at.filter(|l| *l != 0.0 && !l.is_nan()) {
        let elapsed = now as f64 - last;
        delay = interval - (elapsed % interval);
    }
    delay as i64
}

#[derive(Debug, Clone, PartialEq)]
pub enum StartupAction {
    CatchUp {
        target_offset: Option<i64>,
        corrected_at: f64,
    },
    Restore {
        path: PathBuf,
        at: f64,
    },
    Nothing,
}

pub fn startup_action(
    cfg: &Config,
    ready: bool,
    library_len: usize,
    current: Option<&Path>,
    last_applied_at: Option<f64>,
    now: i64,
) -> StartupAction {
    if cfg.auto_rotate
        && ready
        && library_len > 0
        && let Some(last) = last_applied_at
    {
        let interval = (cfg.interval_minutes * 60_000) as f64;
        let missed = ((now as f64 - last) / interval).floor();
        if missed > 0.0 {
            let target_offset = match cfg.rotation_mode {
                RotationMode::Sequential => Some(missed as i64),
                _ => None,
            };
            return StartupAction::CatchUp {
                target_offset,
                corrected_at: last + missed * interval,
            };
        }
    }
    match current {
        Some(path) if ready => StartupAction::Restore {
            path: path.to_path_buf(),
            at: last_applied_at.unwrap_or(now as f64),
        },
        _ => StartupAction::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::normalize;
    use serde_json::json;

    fn item(n: &str) -> WallpaperItem {
        WallpaperItem {
            name: n.into(),
            path: PathBuf::from(format!("/w/{n}")),
            size: 1,
            modified_at: 0.0,
            thumb: None,
        }
    }
    fn lib(n: usize) -> Vec<WallpaperItem> {
        (0..n)
            .map(|i| item(&format!("{}", (b'a' + i as u8) as char)))
            .collect()
    }
    fn p(s: &str) -> PathBuf {
        PathBuf::from(format!("/w/{s}"))
    }
    fn cfg(mode: &str) -> Config {
        normalize(
            &json!({"autoRotate": true, "intervalMinutes": 30, "rotationMode": mode}),
            Path::new("/d"),
            Path::new("/"),
        )
    }

    #[test]
    fn mark_recent_moves_to_end_and_caps() {
        let mut r = vec![];
        for s in ["a", "b", "c", "d"] {
            mark_recent(&mut r, &p(s), 4);
        }
        assert_eq!(r, vec![p("b"), p("c"), p("d")]);
        mark_recent(&mut r, &p("b"), 4);
        assert_eq!(r, vec![p("c"), p("d"), p("b")]);
        let mut r = vec![];
        mark_recent(&mut r, &p("a"), 1);
        mark_recent(&mut r, &p("b"), 1);
        assert_eq!(r, vec![p("b")]);
    }

    #[test]
    fn sequential_wraps_both_ways() {
        let l = lib(5);
        assert_eq!(sequential_index(&l, Some(&p("a")), -1), Ok(4));
        assert_eq!(sequential_index(&l, Some(&p("b")), 7), Ok(3));
        assert_eq!(sequential_index(&l, None, 1), Ok(0));
        assert_eq!(sequential_index(&l, Some(&p("zzz")), 1), Ok(0));
        assert_eq!(
            sequential_index(&[], None, 1),
            Err("No wallpapers available".to_string())
        );
    }

    #[test]
    fn shuffle_excludes_current_and_prefers_unseen() {
        let l = lib(3);
        let cur = p("a");
        let mut first = |_n: usize| 0usize;
        // recent [b] -> unseen pool [c]
        assert_eq!(
            shuffle_index(&l, Some(&cur), &[p("b")], true, &mut first),
            Ok(2)
        );
        // all seen -> pool [b,c], rng(2)
        let mut seen_len = 0;
        let mut pick = |n: usize| {
            seen_len = n;
            1
        };
        assert_eq!(
            shuffle_index(&l, Some(&cur), &[p("b"), p("c")], true, &mut pick),
            Ok(2)
        );
        assert_eq!(seen_len, 2);
        // avoid false -> pool includes a
        let mut pick = |n: usize| {
            seen_len = n;
            0
        };
        assert_eq!(shuffle_index(&l, Some(&cur), &[], false, &mut pick), Ok(0));
        assert_eq!(seen_len, 3);
        // single item
        let one = lib(1);
        let mut pick = |_n: usize| 0;
        assert_eq!(
            shuffle_index(&one, Some(&p("a")), &[], true, &mut pick),
            Ok(0)
        );
        assert!(shuffle_index(&[], None, &[], true, &mut pick).is_err());
    }

    #[test]
    fn delay_full_or_remaining() {
        assert_eq!(next_delay_ms(601_000, Some(1_000.0), 30, false), 1_200_000);
        assert_eq!(next_delay_ms(601_000, Some(1_000.0), 30, true), 1_800_000);
        assert_eq!(next_delay_ms(601_000, None, 30, false), 1_800_000);
        assert_eq!(
            next_delay_ms(990_000, Some(1_000_000.0), 30, false),
            1_810_000
        );
    }

    const MIN: i64 = 60_000;

    #[test]
    fn startup_catch_up_sequential() {
        let now = 1_000_000_000_i64;
        let last = (now - 95 * MIN) as f64;
        let cur = p("a");
        let a = startup_action(&cfg("sequential"), true, 5, Some(&cur), Some(last), now);
        assert_eq!(
            a,
            StartupAction::CatchUp {
                target_offset: Some(3),
                corrected_at: last + 3.0 * 1_800_000.0
            }
        );
        let a = startup_action(&cfg("shuffle"), true, 5, Some(&cur), Some(last), now);
        assert_eq!(
            a,
            StartupAction::CatchUp {
                target_offset: None,
                corrected_at: last + 3.0 * 1_800_000.0
            }
        );
    }

    #[test]
    fn startup_restore_when_nothing_missed() {
        let now = 1_000_000_000_i64;
        let last = (now - 10 * MIN) as f64;
        let cur = p("a");
        assert_eq!(
            startup_action(&cfg("sequential"), true, 5, Some(&cur), Some(last), now),
            StartupAction::Restore {
                path: cur.clone(),
                at: last
            }
        );
        assert_eq!(
            startup_action(&cfg("sequential"), true, 5, Some(&cur), None, now),
            StartupAction::Restore {
                path: cur.clone(),
                at: now as f64
            }
        );
    }

    #[test]
    fn startup_nothing_when_not_ready_or_no_current() {
        let now = 1_000_000_000_i64;
        let cur = p("a");
        assert_eq!(
            startup_action(&cfg("sequential"), false, 5, Some(&cur), None, now),
            StartupAction::Nothing
        );
        assert_eq!(
            startup_action(&cfg("sequential"), true, 5, None, None, now),
            StartupAction::Nothing
        );
    }
}
