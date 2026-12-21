//! XDG autostart entry, identical to v2.2.0 (lib/autostart.js).
use std::io;
use std::path::Path;

pub fn entry_text(exec_path: &str, icon_path: &str, name: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName={name}\nIcon={icon_path}\nExec={exec_path} --hidden\nTerminal=false\nCategories=Utility;\nX-GNOME-Autostart-enabled=true\n"
    )
}

pub fn write_entry(path: &Path, exec: &str, icon: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, entry_text(exec, icon, "Wallpaper Shuffler"))
}

pub fn remove_entry(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

pub fn reconcile(enabled: bool, path: &Path, exec: &str, icon: &str) -> io::Result<()> {
    if enabled {
        write_entry(path, exec, icon)
    } else {
        remove_entry(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_text_exact() {
        assert_eq!(
            entry_text("/x", "/i", "N"),
            "[Desktop Entry]\nType=Application\nName=N\nIcon=/i\nExec=/x --hidden\nTerminal=false\nCategories=Utility;\nX-GNOME-Autostart-enabled=true\n"
        );
    }

    #[test]
    fn entry_includes_hidden_flag() {
        let t = entry_text("/home/u/AppImages/wallpaper_shuffler.appimage", "/i", "N");
        assert!(
            t.lines()
                .any(|l| l == "Exec=/home/u/AppImages/wallpaper_shuffler.appimage --hidden")
        );
    }

    #[test]
    fn write_remove_reconcile_in_temp_home() {
        let home = tempfile::tempdir().unwrap();
        let path = home
            .path()
            .join(".config/autostart/wallpaper-shuffler.desktop");
        write_entry(&path, "/x", "/i").unwrap();
        assert!(path.is_file());
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("Exec=/x --hidden\n")
        );
        remove_entry(&path).unwrap();
        assert!(!path.exists());
        remove_entry(&path).unwrap();
        reconcile(true, &path, "/x", "/i").unwrap();
        assert!(path.is_file());
        reconcile(false, &path, "/x", "/i").unwrap();
        assert!(!path.exists());
    }
}
