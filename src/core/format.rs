//! Display formatting that matches the Electron renderer's output.

use crate::core::js::to_fixed;

/// `formatBytes` from the renderer: 1024-based units, whole numbers from 10 up.
pub fn format_bytes(bytes: Option<f64>) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let Some(bytes) = bytes.filter(|b| b.is_finite() && *b > 0.0) else {
        return "0 B".into();
    };
    let mut value = bytes;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let rounded = if value >= 10.0 || unit == 0 {
        to_fixed(value, 0)
    } else {
        to_fixed(value, 1)
    };
    format!("{rounded} {}", UNITS[unit])
}

/// `formatMinutes` from the renderer.
pub fn format_minutes(minutes: i64) -> String {
    if minutes < 1 {
        return "1 minute".into();
    }
    if minutes < 60 {
        return format!("{minutes} minute{}", if minutes == 1 { "" } else { "s" });
    }
    let hours = minutes as f64 / 60.0;
    let rounded = if hours.fract() == 0.0 {
        format!("{hours}")
    } else {
        to_fixed(hours, 1)
    };
    format!("{rounded} hour{}", if hours == 1.0 { "" } else { "s" })
}

/// `formatTimestamp` from the renderer, in en-US ("Nov 14, 10:13 PM").
pub fn format_timestamp(ms: Option<f64>, tz: &jiff::tz::TimeZone) -> String {
    let Some(ms) = ms.filter(|m| m.is_finite()) else {
        return "Never".into();
    };
    match jiff::Timestamp::from_millisecond(ms.floor() as i64) {
        Ok(ts) => ts
            .to_zoned(tz.clone())
            .strftime("%b %-d, %-I:%M %p")
            .to_string(),
        Err(_) => "Never".into(),
    }
}

/// The "Next rotation in ..." line from `renderCurrentWallpaper`.
pub fn countdown_note(next_run_at: Option<i64>, auto_rotate_active: bool, now_ms: i64) -> String {
    let Some(next) = next_run_at.filter(|_| auto_rotate_active) else {
        return "Auto-rotate is paused".into();
    };
    let ms = next - now_ms;
    if ms <= 0 {
        return "Rotating...".into();
    }
    let secs = ms / 1000;
    let (h, m, s) = (secs / 3600, (secs % 3600) / 60, secs % 60);
    if h > 0 {
        format!("Next rotation in {h}h {m}m")
    } else if m > 0 {
        format!("Next rotation in {m}m {s}s")
    } else {
        format!("Next rotation in {s}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_bytes_matches_renderer() {
        let f = |b: f64| format_bytes(Some(b));
        assert_eq!(format_bytes(None), "0 B");
        assert_eq!(f(0.), "0 B");
        assert_eq!(f(512.), "512 B");
        assert_eq!(f(1023.), "1023 B");
        assert_eq!(f(1024.), "1.0 KB");
        assert_eq!(f(1536.), "1.5 KB");
        assert_eq!(f(10752.), "11 KB");
        assert_eq!(f(10751.), "10 KB");
        assert_eq!(f(1048576.), "1.0 MB");
        assert_eq!(f(5. * 1024f64.powi(3)), "5.0 GB");
        assert_eq!(f(2000. * 1024f64.powi(4)), "2000 TB");
        assert_eq!(f(-5.), "0 B");
        assert_eq!(f(f64::NAN), "0 B");
        assert_eq!(f(f64::INFINITY), "0 B");
    }

    #[test]
    fn format_minutes_matches_renderer() {
        let cases = [
            (0, "1 minute"),
            (1, "1 minute"),
            (2, "2 minutes"),
            (59, "59 minutes"),
            (60, "1 hour"),
            (61, "1.0 hours"),
            (63, "1.1 hours"),
            (69, "1.1 hours"),
            (75, "1.3 hours"),
            (81, "1.4 hours"),
            (90, "1.5 hours"),
            (100, "1.7 hours"),
            (120, "2 hours"),
            (1440, "24 hours"),
        ];
        for (m, s) in cases {
            assert_eq!(format_minutes(m), s, "{m}");
        }
    }

    #[test]
    fn format_timestamp_en_us() {
        let utc = jiff::tz::TimeZone::UTC;
        assert_eq!(
            format_timestamp(Some(1700000000123.0), &utc),
            "Nov 14, 10:13 PM"
        );
        assert_eq!(format_timestamp(None, &utc), "Never");
        assert_eq!(format_timestamp(Some(f64::NAN), &utc), "Never");
        assert_eq!(format_timestamp(Some(0.0), &utc), "Jan 1, 12:00 AM");
    }

    #[test]
    fn countdown_notes() {
        assert_eq!(countdown_note(None, false, 0), "Auto-rotate is paused");
        assert_eq!(
            countdown_note(Some(1_000 + 3_725_000), true, 1_000),
            "Next rotation in 1h 2m"
        );
        assert_eq!(
            countdown_note(Some(125_500), true, 0),
            "Next rotation in 2m 5s"
        );
        assert_eq!(countdown_note(Some(9_999), true, 0), "Next rotation in 9s");
        assert_eq!(countdown_note(Some(5), true, 10), "Rotating...");
        assert_eq!(countdown_note(Some(5), false, 0), "Auto-rotate is paused");
        assert_eq!(countdown_note(None, true, 0), "Auto-rotate is paused");
    }
}
