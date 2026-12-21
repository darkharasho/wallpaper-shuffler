//! Self-update from GitHub releases (ported from sai-rs, Linux AppImage only). Blocking calls:
//! run them off the daemon's event loop.
//!
//! Each release carries the AppImage plus `SHA256SUMS`. An update downloads the AppImage,
//! checks it against the sums and swaps the file at `$APPIMAGE` in place; the new version
//! runs after a restart. GPUI-free: the daemon uses this.

pub mod bridge;

use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Once,
    time::Duration,
};

use sha2::{Digest, Sha256};

use crate::daemon::desktop_entry::running_from_appimage;

pub const REPO: &str = "darkharasho/wallpaper-shuffler";
const UA: &str = "wallpaper-shuffler";
const API: &str = "https://api.github.com";
const ASSET_SUFFIX: &str = "-x86_64.AppImage";

/// electron-updater's quit-time install runs the new AppImage synchronously with this set and
/// waits for it; electron-builder's AppRun exits at once, and so must this build.
pub fn exit_after_appimage_install(env: impl Fn(&str) -> Option<String>) -> bool {
    env("APPIMAGE_EXIT_AFTER_INSTALL").is_some_and(|v| !v.is_empty())
}

/// Progress callback: bytes done, total from `Content-Length` when known.
pub type Progress<'a> = &'a mut dyn FnMut(u64, Option<u64>);

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub url: String,
    asset_name: String,
    asset_url: String,
    sums_url: String,
}

fn err(msg: impl Into<String>) -> io::Error {
    io::Error::other(msg.into())
}

fn install_tls() {
    static TLS: Once = Once::new();
    TLS.call_once(|| {
        // ring builds everywhere without cmake/NASM.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

/// The client for API calls: small responses, so a 30 s deadline.
fn agent() -> ureq::Agent {
    install_tls();
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into()
}

/// `1.2.3` (any `-pre` suffix ignored) as comparable numbers.
fn parse_version(v: &str) -> Vec<u64> {
    v.trim_start_matches('v')
        .split(['-', '+'])
        .next()
        .unwrap_or("")
        .split('.')
        .map(|n| n.parse().unwrap_or(0))
        .collect()
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    let (mut a, mut b) = (parse_version(candidate), parse_version(current));
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    a > b
}

fn pick(json: &serde_json::Value, current: &str) -> Option<Release> {
    let tag = json["tag_name"].as_str()?;
    if json["draft"].as_bool() == Some(true) || json["prerelease"].as_bool() == Some(true) {
        return None;
    }
    let version = tag.trim_start_matches('v').to_string();
    if !is_newer(&version, current) {
        return None;
    }
    let assets = json["assets"].as_array()?;
    let url_of = |pred: &dyn Fn(&str) -> bool| {
        assets.iter().find_map(|a| {
            let name = a["name"].as_str()?;
            let url = a["browser_download_url"].as_str()?;
            pred(name).then(|| (name.to_string(), url.to_string()))
        })
    };
    let (asset_name, asset_url) = url_of(&|n| n.ends_with(ASSET_SUFFIX))?;
    let (_, sums_url) = url_of(&|n| n == "SHA256SUMS")?;
    Some(Release {
        version,
        url: json["html_url"].as_str().unwrap_or_default().to_string(),
        asset_name,
        asset_url,
        sums_url,
    })
}

fn env_nonempty(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.is_empty())
}

/// The latest release, if it's newer than `current` and has an AppImage build.
/// `WALLPAPER_SHUFFLER_UPDATE_REPO` swaps the repo and `WALLPAPER_SHUFFLER_UPDATE_FROM=0.0.1`
/// pretends to be an older build, both for testing.
pub fn check(current: &str) -> io::Result<Option<Release>> {
    let repo = env_nonempty("WALLPAPER_SHUFFLER_UPDATE_REPO").unwrap_or_else(|| REPO.to_string());
    let from = env_nonempty("WALLPAPER_SHUFFLER_UPDATE_FROM");
    check_at(API, &repo, from.as_deref().unwrap_or(current))
}

fn check_at(api: &str, repo: &str, current: &str) -> io::Result<Option<Release>> {
    let mut resp = agent()
        .get(format!("{api}/repos/{repo}/releases/latest"))
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", UA)
        .call()
        .map_err(|e| err(e.to_string()))?;
    match resp.status().as_u16() {
        200 => {}
        404 => return Ok(None),
        s => return Err(err(format!("GitHub returned {s}"))),
    }
    let text = resp
        .body_mut()
        .with_config()
        .limit(4 << 20)
        .read_to_string()
        .map_err(|e| err(e.to_string()))?;
    let json: serde_json::Value = serde_json::from_str(&text).map_err(|e| err(e.to_string()))?;
    Ok(pick(&json, current))
}

/// A client for release downloads. No overall deadline (big downloads on slow links); instead
/// connecting must finish in time and the transfer must never stall for long.
fn download_agent() -> ureq::Agent {
    install_tls();
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_resolve(Some(Duration::from_secs(20)))
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_per_read(Some(Duration::from_secs(30)))
        .build()
        .into()
}

/// GET `url` into `out`, at most `limit` bytes. Returns the body's SHA-256.
fn download(
    url: &str,
    limit: u64,
    out: &mut impl Write,
    progress: Progress,
) -> io::Result<String> {
    let mut resp = download_agent()
        .get(url)
        .header("User-Agent", UA)
        .call()
        .map_err(|e| err(e.to_string()))?;
    if resp.status().as_u16() != 200 {
        return Err(err(format!(
            "download failed: HTTP {}",
            resp.status().as_u16()
        )));
    }
    let total = resp
        .headers()
        .get("Content-Length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    let mut reader = resp.body_mut().with_config().limit(limit).reader();
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n])?;
        done += n as u64;
        progress(done, total);
    }
    out.flush()?;
    Ok(hex(&hasher.finalize()))
}

/// `<cache>/wallpaper-shuffler-updates`, where `<cache>` is `~/.cache`.
fn work_root() -> io::Result<PathBuf> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| err("HOME is not set"))?;
    Ok(home.join(".cache").join("wallpaper-shuffler-updates"))
}

/// A new, empty directory (0700) under `parent`, named with random hex so another user can't
/// create it first. Old runs that crashed halfway (over a day old) are removed.
fn work_dir(parent: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(parent)?;
    let stale = |e: &fs::DirEntry| {
        e.metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > Duration::from_secs(24 * 60 * 60))
    };
    for e in fs::read_dir(parent)?.flatten().filter(stale) {
        let _ = fs::remove_dir_all(e.path());
    }
    loop {
        let name: String = (0..4).map(|_| format!("{:08x}", fastrand::u32(..))).collect();
        let dir = parent.join(name);
        let mut b = fs::DirBuilder::new();
        std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
        match b.create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
}

fn expected_sum(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let mut parts = l.split_whitespace();
        let sum = parts.next()?;
        let file = parts.next()?.trim_start_matches('*');
        (file == name).then(|| sum.to_lowercase())
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Write `src` to `dest` via a sibling temp file and an atomic rename.
fn replace_file(src: &Path, dest: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let tmp = dest.with_extension("update-new");
    // A partial copy next to the user's AppImage must not be left behind.
    fs::copy(src, &tmp)
        .and_then(|_| fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755)))
        .and_then(|()| fs::rename(&tmp, dest))
        .inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })
}

/// Download, verify and install `release` over the AppImage this process runs from. Returns
/// the AppImage to start for the new version.
pub fn install(release: &Release, progress: Progress) -> io::Result<PathBuf> {
    let target = running_from_appimage().ok_or_else(|| err("not running from an AppImage"))?;
    install_to(release, &target, &work_root()?, progress)
}

fn install_to(
    release: &Release,
    target: &Path,
    work_root: &Path,
    progress: Progress,
) -> io::Result<PathBuf> {
    let work = work_dir(work_root)?;
    let result = fetch_and_apply(release, target, &work, progress);
    let _ = fs::remove_dir_all(&work);
    result
}

fn fetch_and_apply(
    release: &Release,
    target: &Path,
    work: &Path,
    progress: Progress,
) -> io::Result<PathBuf> {
    let mut sums = Vec::new();
    download(&release.sums_url, 1 << 20, &mut sums, &mut |_, _| {})?;
    let sums = String::from_utf8_lossy(&sums);
    let want = expected_sum(&sums, &release.asset_name)
        .ok_or_else(|| err(format!("{} is missing from SHA256SUMS", release.asset_name)))?;
    // Streamed to disk while hashing, never held in memory whole.
    let archive = work.join(&release.asset_name);
    let got = {
        let mut f = io::BufWriter::new(fs::File::create(&archive)?);
        download(&release.asset_url, 1024 * 1024 * 1024, &mut f, progress)?
    };
    if got != want {
        return Err(err("checksum mismatch; update discarded"));
    }
    replace_file(&archive, target)?;
    Ok(target.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::time::Duration;

    #[test]
    fn exit_after_install_env() {
        assert!(!exit_after_appimage_install(|_| None));
        assert!(!exit_after_appimage_install(|_| Some(String::new())));
        assert!(exit_after_appimage_install(|k| {
            assert_eq!(k, "APPIMAGE_EXIT_AFTER_INSTALL");
            Some("true".into())
        }));
    }

    #[test]
    fn versions_compare() {
        assert!(is_newer("3.0.1", "3.0.0"));
        assert!(is_newer("v3.0.0", "2.2.0"));
        assert!(!is_newer("3.0.0", "3.0.0"));
        assert!(!is_newer("2.2.0", "3.0.0"));
        assert!(!is_newer("3.0.0-beta", "3.0.0"));
    }

    #[test]
    fn sums_parse() {
        let sums = "abc123  Wallpaper-Shuffler-3.0.1-linux-x86_64.AppImage\nDEF456 *other.zip\n";
        assert_eq!(
            expected_sum(sums, "Wallpaper-Shuffler-3.0.1-linux-x86_64.AppImage").as_deref(),
            Some("abc123")
        );
        assert_eq!(expected_sum(sums, "other.zip").as_deref(), Some("def456"));
        assert_eq!(expected_sum(sums, "nope"), None);
    }

    fn release_json() -> serde_json::Value {
        serde_json::json!({
            "tag_name": "v3.0.1",
            "html_url": "https://github.com/darkharasho/wallpaper-shuffler/releases/tag/v3.0.1",
            "assets": [
                {"name": "Wallpaper-Shuffler-3.0.1-linux-x86_64.AppImage", "browser_download_url": "https://x/a"},
                {"name": "Wallpaper-Shuffler-3.0.1-linux-x86_64.AppImage.blockmap", "browser_download_url": "https://x/b"},
                {"name": "SHA256SUMS", "browser_download_url": "https://x/s"}
            ]
        })
    }

    #[test]
    fn picks_platform_asset() {
        let r = pick(&release_json(), "3.0.0").unwrap();
        assert_eq!(r.version, "3.0.1");
        assert_eq!(r.asset_url, "https://x/a");
        assert_eq!(r.sums_url, "https://x/s");
        assert!(pick(&release_json(), "3.0.1").is_none());
        let mut draft = release_json();
        draft["draft"] = true.into();
        assert!(pick(&draft, "3.0.0").is_none());
    }

    /// Serves `routes` (path -> body) from 127.0.0.1, one connection per request, forever.
    fn serve(routes: Vec<(String, Vec<u8>)>) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for s in listener.incoming() {
                let Ok(s) = s else { continue };
                let routes = routes.clone();
                std::thread::spawn(move || {
                    let mut r = BufReader::new(s.try_clone().unwrap());
                    let mut first = String::new();
                    r.read_line(&mut first).unwrap();
                    let path = first.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let mut line = String::new();
                    while r.read_line(&mut line).unwrap() > 2 {
                        line.clear();
                    }
                    let mut s = s;
                    match routes.iter().find(|(p, _)| *p == path) {
                        Some((_, body)) => {
                            write!(
                                s,
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            )
                            .unwrap();
                            let (a, b) = body.split_at(body.len() / 2);
                            s.write_all(a).unwrap();
                            std::thread::sleep(Duration::from_millis(50));
                            let _ = s.write_all(b);
                        }
                        None => {
                            let _ = write!(
                                s,
                                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            );
                        }
                    }
                });
            }
        });
        format!("http://{addr}")
    }

    #[test]
    fn download_streams_and_hashes() {
        let body: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        let base = serve(vec![("/x".into(), body.clone())]);
        let mut out = Vec::new();
        let mut last = (0, None);
        let mut calls = 0;
        let sum = download(&format!("{base}/x"), 10 << 20, &mut out, &mut |d, t| {
            last = (d, t);
            calls += 1;
        })
        .unwrap();
        assert_eq!(out, body);
        assert_eq!(sum, hex(&Sha256::digest(&body)));
        assert_eq!(last, (3_000_000, Some(3_000_000)));
        assert!(calls > 1);
    }

    #[test]
    fn check_reads_the_release_api() {
        let json = serde_json::to_vec(&release_json()).unwrap();
        let base = serve(vec![("/repos/o/r/releases/latest".into(), json)]);
        let got = check_at(&base, "o/r", "3.0.0").unwrap().unwrap();
        assert_eq!(got.version, "3.0.1");
        assert!(check_at(&base, "o/r", "3.0.1").unwrap().is_none());
        assert!(check_at(&base, "missing/repo", "3.0.0").unwrap().is_none());
    }

    #[test]
    fn install_verifies_and_replaces_a_temp_appimage() {
        let new: Vec<u8> = b"#!/bin/sh\necho new\n".repeat(1000);
        let name = "Wallpaper-Shuffler-3.0.1-linux-x86_64.AppImage";
        let good = format!("{}  {name}\n", hex(&Sha256::digest(&new)));
        let bad = format!("{}  {name}\n", "0".repeat(64));
        let base = serve(vec![
            (format!("/{name}"), new.clone()),
            ("/good".into(), good.into_bytes()),
            ("/bad".into(), bad.into_bytes()),
        ]);
        let release = |sums: &str| Release {
            version: "3.0.1".into(),
            url: String::new(),
            asset_name: name.into(),
            asset_url: format!("{base}/{name}"),
            sums_url: format!("{base}/{sums}"),
        };
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("wallpaper_shuffler.appimage");
        std::fs::write(&target, b"old").unwrap();
        let work_root = dir.path().join("work");

        let mut pct = Vec::new();
        let err = install_to(&release("bad"), &target, &work_root, &mut |d, t| {
            pct.push((d, t))
        })
        .unwrap_err();
        assert!(err.to_string().contains("checksum"), "{err}");
        assert_eq!(std::fs::read(&target).unwrap(), b"old");

        let got = install_to(&release("good"), &target, &work_root, &mut |_, _| {}).unwrap();
        assert_eq!(got, target);
        assert_eq!(std::fs::read(&target).unwrap(), new);
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o755);
        // the work dir is removed afterwards
        assert_eq!(std::fs::read_dir(&work_root).unwrap().count(), 0);
    }

    #[test]
    fn failed_replace_leaves_no_partial_file() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("new");
        std::fs::write(&src, b"new").unwrap();
        // The destination is a directory, so the final rename fails after the copy succeeded.
        let dest = dir.path().join("image.appimage");
        std::fs::create_dir(&dest).unwrap();
        std::fs::write(dest.join("keep"), b"x").unwrap();
        assert!(replace_file(&src, &dest).is_err());
        assert!(!dest.with_extension("update-new").exists());
    }
}
