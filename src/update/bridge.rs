//! `latest-linux.yml` for installs still running the Electron 2.x app: electron-updater reads
//! this file from the latest GitHub release, so the first Rust release has to publish it.

use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha512};

/// The file electron-updater fetches as `latest-linux.yml`. Same layout electron-builder wrote
/// for 2.2.0, minus `blockMapSize`: without a blockmap the differential download is skipped
/// and electron-updater downloads the whole AppImage.
pub fn latest_linux_yml(
    version: &str,
    file_name: &str,
    sha512_b64: &str,
    size: u64,
    release_date_iso: &str,
) -> String {
    format!(
        "version: {version}\nfiles:\n  - url: {file_name}\n    sha512: {sha512_b64}\n    size: {size}\npath: {file_name}\nsha512: {sha512_b64}\nreleaseDate: '{release_date_iso}'\n"
    )
}

/// SHA-512 (standard base64) and byte length of a file.
pub fn sha512_of_file(path: &Path) -> io::Result<(String, u64)> {
    let mut f = File::open(path)?;
    let mut h = Sha512::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut size = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        size += n as u64;
    }
    Ok((STANDARD.encode(h.finalize()), size))
}

/// `YYYY-MM-DDTHH:MM:SS.mmmZ` for a Unix time in milliseconds (what `Date#toISOString` gives).
pub fn release_date_iso(unix_ms: i64) -> String {
    let ts = jiff::Timestamp::from_millisecond(unix_ms).expect("timestamp in range");
    ts.strftime("%Y-%m-%dT%H:%M:%S.%3fZ").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yml_matches_electron_builder_layout() {
        assert_eq!(
            latest_linux_yml(
                "3.0.0",
                "Wallpaper-Shuffler-3.0.0-linux-x86_64.AppImage",
                "abc==",
                42,
                "2026-12-20T10:00:00.000Z"
            ),
            "version: 3.0.0\nfiles:\n  - url: Wallpaper-Shuffler-3.0.0-linux-x86_64.AppImage\n    sha512: abc==\n    size: 42\npath: Wallpaper-Shuffler-3.0.0-linux-x86_64.AppImage\nsha512: abc==\nreleaseDate: '2026-12-20T10:00:00.000Z'\n"
        );
    }

    #[test]
    fn sha512_of_file_known_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f");
        std::fs::write(&p, b"abc").unwrap();
        let (sum, size) = sha512_of_file(&p).unwrap();
        assert_eq!(size, 3);
        assert_eq!(
            sum,
            "3a81oZNherrMQXNJriBBMRLm+k6JqX6iCp7u5ktV05ohkpkqJ0/BqDa6PCOj/uu9RU1EI2Q86A4qmslPpUyknw=="
        );
    }

    #[test]
    fn release_date_format() {
        assert_eq!(release_date_iso(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(
            release_date_iso(1_766_225_000_123),
            "2025-12-20T10:03:20.123Z"
        );
    }
}
