//! Per-HOME single-instance socket.

use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use sha1::{Digest, Sha1};

use crate::ipc::framing::write_msg;
use crate::ipc::proto::ClientMsg;

pub enum Instance {
    Primary(UnixListener),
    Forwarded,
}

pub fn runtime_dir() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => std::env::temp_dir(),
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

fn bind(path: &Path) -> io::Result<UnixListener> {
    let l = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(l)
}

/// Forward `Show` to a running instance, or become the primary.
pub fn acquire(path: &Path) -> io::Result<Instance> {
    match connect(path) {
        Ok(mut s) => {
            write_msg(&mut s, &ClientMsg::Show)?;
            return Ok(Instance::Forwarded);
        }
        Err(e) if matches!(e.kind(), io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound) => {}
        Err(e) => return Err(e),
    }
    match bind(path) {
        Ok(l) => Ok(Instance::Primary(l)),
        Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
            // Stale socket left by a dead process.
            let _ = std::fs::remove_file(path);
            bind(path).map(Instance::Primary)
        }
        Err(e) => Err(e),
    }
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
        let Instance::Primary(l) = acquire(&p).unwrap() else { panic!("expected primary") };
        assert!(matches!(acquire(&p).unwrap(), Instance::Forwarded));
        let (s, _) = l.accept().unwrap();
        assert_eq!(LineReader::new(s).next::<ClientMsg>().unwrap(), Some(ClientMsg::Show));
    }

    #[test]
    fn stale_socket_becomes_primary() {
        let dir = tempfile::tempdir().unwrap();
        let p = socket_path(dir.path(), Path::new("/cfg"));
        drop(UnixListener::bind(&p).unwrap());
        assert!(p.exists());
        assert!(matches!(acquire(&p).unwrap(), Instance::Primary(_)));
    }
}
