//! Per-HOME single-instance socket. The primary holds an exclusive `flock` on a sibling
//! `.lock` file for its whole lifetime, so a leftover socket file is provably stale and a
//! live daemon's socket is never unlinked.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha1::{Digest, Sha1};

use crate::ipc::framing::write_msg;
use crate::ipc::proto::ClientMsg;

pub enum Instance {
    /// The listener plus the lock file; dropping releases the single-instance lock.
    Primary(UnixListener, File),
    Forwarded,
}

/// `$XDG_RUNTIME_DIR`, else a per-user `<temp_dir>/wallpaper-shuffler-<uid>` (0700).
/// `acquire` verifies the directory is private to us.
pub fn runtime_dir() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => {
            // SAFETY: getuid has no preconditions.
            let uid = unsafe { libc::getuid() };
            let dir = std::env::temp_dir().join(format!("wallpaper-shuffler-{uid}"));
            let _ = std::fs::DirBuilder::new().mode(0o700).create(&dir);
            dir
        }
    }
}

pub fn socket_path(runtime_dir: &Path, config_dir: &Path) -> PathBuf {
    let digest = Sha1::digest(config_dir.as_os_str().as_encoded_bytes());
    let hex: String = digest.iter().take(6).map(|b| format!("{b:02x}")).collect();
    runtime_dir.join(format!("wallpaper-shuffler-{hex}.sock"))
}

pub fn connect(path: &Path) -> io::Result<UnixStream> {
    UnixStream::connect(path)
}

fn lock_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".lock");
    PathBuf::from(s)
}

fn check_private_parent(path: &Path) -> io::Result<()> {
    let parent = path.parent().unwrap_or(Path::new("."));
    let md = std::fs::metadata(parent)?;
    // SAFETY: getuid has no preconditions.
    let uid = unsafe { libc::getuid() };
    if md.uid() != uid || md.mode() & 0o022 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} is not private to this user", parent.display()),
        ));
    }
    Ok(())
}

pub(crate) fn bind_private(path: &Path) -> io::Result<UnixListener> {
    // SAFETY: umask only changes this process's file-creation mask.
    let old = unsafe { libc::umask(0o177) };
    let r = UnixListener::bind(path);
    unsafe { libc::umask(old) };
    r
}

/// Become the primary, or forward `Show` to the live one.
pub fn acquire(path: &Path) -> io::Result<Instance> {
    check_private_parent(path)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(lock_path(path))?;
    // A live daemon may still be binding, or a dying one (restart-to-update) may not have
    // released the lock yet: retry the lock every round, then try to forward. Never unlink.
    let mut last = None;
    for _ in 0..50 {
        // SAFETY: valid open fd.
        let rc = unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc == 0 {
            // We hold the lock, so any socket file is stale.
            match std::fs::remove_file(path) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
            return Ok(Instance::Primary(bind_private(path)?, lock));
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::WouldBlock {
            return Err(err);
        }
        match connect(path) {
            Ok(mut s) => match write_msg(&mut s, &ClientMsg::Show) {
                Ok(()) => return Ok(Instance::Forwarded),
                // The holder is dying (restart-to-update): keep retrying the lock.
                Err(e) => last = Some(e),
            },
            Err(e) => last = Some(e),
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(last.unwrap_or_else(|| io::Error::other("instance socket unavailable")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::framing::LineReader;
    use crate::ipc::proto::ClientMsg;
    use std::os::unix::net::UnixListener;

    #[test]
    fn socket_path_per_home() {
        let rt = Path::new("/run/user/1");
        let a = socket_path(rt, Path::new("/home/a/.config/ws"));
        let b = socket_path(rt, Path::new("/home/b/.config/ws"));
        assert_ne!(a, b);
        assert_eq!(a, socket_path(rt, Path::new("/home/a/.config/ws")));
        let n = a.file_name().unwrap().to_str().unwrap();
        assert!(n.starts_with("wallpaper-shuffler-") && n.ends_with(".sock"), "{n}");
    }

    #[test]
    fn second_instance_forwards_show() {
        let dir = tempfile::tempdir().unwrap();
        let p = socket_path(dir.path(), Path::new("/cfg"));
        let Instance::Primary(l, _lock) = acquire(&p).unwrap() else { panic!("expected primary") };
        assert!(matches!(acquire(&p).unwrap(), Instance::Forwarded));
        let (s, _) = l.accept().unwrap();
        assert_eq!(LineReader::new(s).next::<ClientMsg>().unwrap(), Some(ClientMsg::Show));
    }

    #[test]
    fn live_primary_is_never_unlinked() {
        let dir = tempfile::tempdir().unwrap();
        let p = socket_path(dir.path(), Path::new("/cfg"));
        let Instance::Primary(l, _lock) = acquire(&p).unwrap() else { panic!() };
        for _ in 0..3 {
            assert!(matches!(acquire(&p).unwrap(), Instance::Forwarded));
            assert!(p.exists());
            l.accept().unwrap();
        }
        assert!(connect(&p).is_ok());
    }

    #[test]
    fn concurrent_acquires_one_primary() {
        let dir = tempfile::tempdir().unwrap();
        let p = socket_path(dir.path(), Path::new("/cfg"));
        let hs: Vec<_> = (0..8)
            .map(|_| {
                let p = p.clone();
                std::thread::spawn(move || acquire(&p).unwrap())
            })
            .collect();
        let all: Vec<_> = hs.into_iter().map(|h| h.join().unwrap()).collect();
        let n = all.iter().filter(|i| matches!(i, Instance::Primary(..))).count();
        assert_eq!(n, 1);
    }

    fn hold_lock(p: &Path) -> File {
        let f = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(lock_path(p))
            .unwrap();
        // SAFETY: valid open fd.
        assert_eq!(unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) }, 0);
        f
    }

    #[test]
    fn dying_primary_with_no_socket_hands_over() {
        let dir = tempfile::tempdir().unwrap();
        let p = socket_path(dir.path(), Path::new("/cfg"));
        let held = hold_lock(&p);
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        assert!(matches!(acquire(&p).unwrap(), Instance::Primary(..)));
        t.join().unwrap();
        assert!(lock_path(&p).exists());
    }

    /// A holder that accepts and closes at once makes the forward write fail (EPIPE) or
    /// succeed depending on timing; either way `acquire` must not return an error while the
    /// holder is dying.
    #[test]
    fn failed_forward_write_is_retried_not_returned() {
        let dir = tempfile::tempdir().unwrap();
        let p = socket_path(dir.path(), Path::new("/cfg"));
        let held = hold_lock(&p);
        let l = UnixListener::bind(&p).unwrap();
        let sock = p.clone();
        let t = std::thread::spawn(move || {
            l.set_nonblocking(true).unwrap();
            let end = std::time::Instant::now() + Duration::from_millis(400);
            while std::time::Instant::now() < end {
                drop(l.accept()); // accept and close at once
                std::thread::sleep(Duration::from_millis(1));
            }
            let _ = std::fs::remove_file(&sock);
            drop(held);
        });
        let r = acquire(&p);
        assert!(r.is_ok(), "{:?}", r.err());
        t.join().unwrap();
    }

    #[test]
    fn lock_held_without_a_socket_waits_then_becomes_primary() {
        let dir = tempfile::tempdir().unwrap();
        let p = socket_path(dir.path(), Path::new("/cfg"));
        let held = hold_lock(&p);
        assert!(!p.exists());
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            drop(held);
        });
        assert!(matches!(acquire(&p).unwrap(), Instance::Primary(..)));
        t.join().unwrap();
    }

    #[test]
    fn holder_with_a_live_socket_still_forwards() {
        let dir = tempfile::tempdir().unwrap();
        let p = socket_path(dir.path(), Path::new("/cfg"));
        let _held = hold_lock(&p);
        let l = UnixListener::bind(&p).unwrap();
        assert!(matches!(acquire(&p).unwrap(), Instance::Forwarded));
        let (s, _) = l.accept().unwrap();
        assert_eq!(LineReader::new(s).next::<ClientMsg>().unwrap(), Some(ClientMsg::Show));
    }

    #[test]
    fn socket_mode_is_0600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let p = socket_path(dir.path(), Path::new("/cfg"));
        let _i = acquire(&p).unwrap();
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn stale_socket_becomes_primary() {
        let dir = tempfile::tempdir().unwrap();
        let p = socket_path(dir.path(), Path::new("/cfg"));
        drop(UnixListener::bind(&p).unwrap());
        assert!(p.exists());
        assert!(matches!(acquire(&p).unwrap(), Instance::Primary(..)));
    }
}
