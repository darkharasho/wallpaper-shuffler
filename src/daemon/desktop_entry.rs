//! AppImage detection, the stable icon, the autostart reconcile and the hidden desktop entry
//! that gives the Wayland window its icon (app id `wallpaper-shuffler`).

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use crate::core::autostart;
use crate::core::paths::Paths;

/// The window app id, and the desktop file's name.
pub const APP_ID: &str = "wallpaper-shuffler";

/// Marks entries written here, so ours are kept pointing at the running copy and the user's
/// (or a package's) are left alone.
const MARKER: &str = "X-WallpaperShuffler-Installed-By=wallpaper-shuffler";

const LOGO: &[u8] = include_bytes!("../../assets/logo.png");

const ICONS: &[(&str, &[u8])] = &[
    ("48x48", include_bytes!("../../assets/icons/icon_48.png")),
    ("64x64", include_bytes!("../../assets/icons/icon_64.png")),
    ("128x128", include_bytes!("../../assets/icons/icon_128.png")),
    ("256x256", include_bytes!("../../assets/icons/icon_256.png")),
    ("512x512", include_bytes!("../../assets/icons/icon_512.png")),
];

/// The AppImage this process runs from, if any. `$APPIMAGE` alone isn't proof: it is inherited
/// by everything another AppImage app starts. Only count it when the running executable is
/// inside the image's own mount, `$APPDIR`.
pub fn own_appimage(
    exe: &Path,
    appimage: Option<OsString>,
    appdir: Option<OsString>,
) -> Option<PathBuf> {
    let image = PathBuf::from(appimage?);
    let dir = PathBuf::from(appdir?);
    let dir = std::fs::canonicalize(&dir).unwrap_or(dir);
    // AppImage managers rename files freely, so compare letters and digits only.
    let named_like_us = image.file_name().is_some_and(|n| {
        n.to_string_lossy()
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_lowercase()
            .contains("wallpapershuffler")
    });
    (exe.starts_with(&dir) && named_like_us).then_some(image)
}

pub fn running_from_appimage() -> Option<PathBuf> {
    let exe = std::fs::canonicalize(std::env::current_exe().ok()?).ok()?;
    own_appimage(
        &exe,
        std::env::var_os("APPIMAGE"),
        std::env::var_os("APPDIR"),
    )
}

/// The bundled icon lives in the AppImage's ephemeral mount; autostart entries and
/// notifications need a path that survives (main.js:896-909). Written when missing or different.
pub fn stable_icon(paths: &Paths) -> PathBuf {
    let path = paths.stable_icon_path.clone();
    if std::fs::read(&path).ok().as_deref() != Some(LOGO) {
        let _ = write_atomic(&path, LOGO);
    }
    path
}

/// Writes or removes the autostart entry; only for an AppImage (v2.2.0 skipped unpackaged runs).
pub fn reconcile_autostart(paths: &Paths, enabled: bool) -> Result<(), String> {
    let Some(image) = running_from_appimage() else {
        return Ok(());
    };
    let icon = stable_icon(paths);
    autostart::reconcile(
        enabled,
        &paths.autostart_path,
        &image.to_string_lossy(),
        &icon.to_string_lossy(),
    )
    .map_err(|e| e.to_string())
}

/// Installs the hidden desktop entry and hicolor icons in the background (AppImage only).
pub fn ensure_installed(paths: &Paths) {
    let Some(image) = running_from_appimage() else {
        return;
    };
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| paths.home.join(".local/share"));
    let _ = std::thread::Builder::new()
        .name("desktop-entry".into())
        .spawn(move || {
            if let Err(e) = install_into(&data, &image) {
                eprintln!("wallpaper-shuffler: desktop entry: {e}");
            }
        });
}

/// Installs into the data dir `data` for the AppImage `exec`. True when the entry was written.
pub fn install_into(data: &Path, exec: &Path) -> io::Result<bool> {
    let entry_path = data.join("applications").join(format!("{APP_ID}.desktop"));
    let wanted = entry(exec);
    match std::fs::read_to_string(&entry_path) {
        // Someone else's entry: leave it alone.
        Ok(text) if !text.contains(MARKER) => return Ok(false),
        Ok(text) if text == wanted => {
            install_icons(data)?;
            return Ok(false);
        }
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    install_icons(data)?;
    write_atomic(&entry_path, wanted.as_bytes())?;
    Ok(true)
}

fn install_icons(data: &Path) -> io::Result<()> {
    for (size, png) in ICONS {
        let path = data
            .join("icons/hicolor")
            .join(size)
            .join("apps")
            .join(format!("{APP_ID}.png"));
        if std::fs::read(&path).ok().as_deref() != Some(png) {
            write_atomic(&path, png)?;
        }
    }
    Ok(())
}

/// The entry: `NoDisplay` so it does not show twice in menus next to an AppImage
/// integrator's own, but its `StartupWMClass` matches the window to the icon.
fn entry(exec: &Path) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Wallpaper Shuffler\n\
         Exec={}\n\
         Icon={APP_ID}\n\
         Terminal=false\n\
         NoDisplay=true\n\
         Categories=Utility;\n\
         StartupWMClass={APP_ID}\n\
         {MARKER}\n",
        quote_exec(exec)
    )
}

/// Quotes a path for an `Exec=` line (double quotes, `"` `` ` `` `$` `\` escaped, `%` doubled).
fn quote_exec(path: &Path) -> String {
    let mut out = String::from("\"");
    for c in path.to_string_lossy().chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '%' => out.push_str("%%"),
            c => out.push(c),
        }
    }
    out.push('"');
    // The entry file format escapes backslashes once more.
    out.replace('\\', "\\\\")
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_appimage_detection() {
        let some = |s: &str| Some(OsString::from(s));
        // Started from another AppImage app's terminal: exe is outside its mount.
        assert_eq!(
            own_appimage(
                Path::new("/opt/wallpaper-shuffler/wallpaper-shuffler"),
                some("/home/u/AppImages/sai.appimage"),
                some("/tmp/.mount_saiX")
            ),
            None
        );
        // Our own AppImage: exe inside the mount.
        assert_eq!(
            own_appimage(
                Path::new("/tmp/.mount_WallpaY/usr/bin/wallpaper-shuffler"),
                some("/home/u/Wallpaper-Shuffler-3.0.0-linux-x86_64.AppImage"),
                some("/tmp/.mount_WallpaY")
            ),
            Some("/home/u/Wallpaper-Shuffler-3.0.0-linux-x86_64.AppImage".into())
        );
        // Renamed by an AppImage manager.
        assert_eq!(
            own_appimage(
                Path::new("/tmp/.mount_wsZ/usr/bin/wallpaper-shuffler"),
                some("/home/u/AppImages/wallpaper_shuffler.appimage"),
                some("/tmp/.mount_wsZ")
            ),
            Some("/home/u/AppImages/wallpaper_shuffler.appimage".into())
        );
        // Inside a mount, but the image is some other app: refuse.
        assert_eq!(
            own_appimage(
                Path::new("/tmp/.m/usr/bin/wallpaper-shuffler"),
                some("/home/u/sairs.appimage"),
                some("/tmp/.m")
            ),
            None
        );
        assert_eq!(
            own_appimage(Path::new("/x/wallpaper-shuffler"), None, None),
            None
        );
    }

    #[test]
    fn exec_is_quoted() {
        assert_eq!(
            quote_exec(Path::new("/home/u/ws.AppImage")),
            "\"/home/u/ws.AppImage\""
        );
        assert_eq!(
            quote_exec(Path::new("/home/u/My Apps/100%/w$s")),
            "\"/home/u/My Apps/100%%/w\\\\$s\""
        );
    }

    #[test]
    fn entry_is_hidden_and_marked() {
        let t = entry(Path::new("/x/ws.AppImage"));
        for line in [
            "NoDisplay=true",
            "Exec=\"/x/ws.AppImage\"",
            "Icon=wallpaper-shuffler",
            "StartupWMClass=wallpaper-shuffler",
            "X-WallpaperShuffler-Installed-By=wallpaper-shuffler",
        ] {
            assert!(t.lines().any(|l| l == line), "{line} in {t}");
        }
    }

    #[test]
    fn install_writes_updates_and_respects_foreign_entries() {
        let data = tempfile::tempdir().unwrap();
        let file = data.path().join("applications/wallpaper-shuffler.desktop");
        assert!(install_into(data.path(), Path::new("/a.AppImage")).unwrap());
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .contains("/a.AppImage")
        );
        for size in ["48x48", "64x64", "128x128", "256x256", "512x512"] {
            assert!(
                data.path()
                    .join(format!("icons/hicolor/{size}/apps/wallpaper-shuffler.png"))
                    .is_file()
            );
        }
        // unchanged: nothing to write
        assert!(!install_into(data.path(), Path::new("/a.AppImage")).unwrap());
        // the AppImage moved: ours follows
        assert!(install_into(data.path(), Path::new("/b.AppImage")).unwrap());
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .contains("/b.AppImage")
        );
        // a foreign entry stays
        std::fs::write(&file, "[Desktop Entry]\nName=mine\n").unwrap();
        assert!(!install_into(data.path(), Path::new("/c.AppImage")).unwrap());
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "[Desktop Entry]\nName=mine\n"
        );
    }

    #[test]
    fn stable_icon_is_written_and_repaired() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(home.path());
        let p = stable_icon(&paths);
        assert_eq!(p, paths.stable_icon_path);
        assert_eq!(std::fs::read(&p).unwrap(), LOGO);
        std::fs::write(&p, b"junk").unwrap();
        stable_icon(&paths);
        assert_eq!(std::fs::read(&p).unwrap(), LOGO);
    }

    #[test]
    fn reconcile_is_a_no_op_outside_an_appimage() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(home.path());
        reconcile_autostart(&paths, true).unwrap();
        assert!(!paths.autostart_path.exists());
    }
}
