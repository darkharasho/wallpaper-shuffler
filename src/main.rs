use std::process::{ExitCode, exit};

use wallpaper_shuffler::core::Core;
use wallpaper_shuffler::core::paths::Paths;
use wallpaper_shuffler::daemon::desktop_entry::running_from_appimage;
use wallpaper_shuffler::daemon::run::run;
use wallpaper_shuffler::daemon::state::StartOptions;
use wallpaper_shuffler::ipc::instance::{Instance, acquire, runtime_dir, socket_path};
use wallpaper_shuffler::plasma::{DependencyStatus, NOT_READY_MESSAGE};
use wallpaper_shuffler::update::exit_after_appimage_install;

fn main() -> ExitCode {
    // electron-updater's quit-time install runs the new AppImage with this set and waits for
    // it, so exit before anything else (electron-builder's AppRun does the same).
    if exit_after_appimage_install(|k| std::env::var(k).ok()) {
        exit(0);
    }
    // Unknown arguments (`--no-sandbox`, `%U`, ...) are ignored.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--window") {
        return wallpaper_shuffler::window::run();
    }
    let hidden = args.iter().any(|a| a == "--hidden");

    let paths = Paths::from_env();
    let (listener, _instance_lock) = match acquire(&socket_path(&runtime_dir(), &paths.config_dir))
    {
        Ok(Instance::Forwarded) => exit(0),
        Ok(Instance::Primary(listener, lock)) => (listener, lock),
        Err(e) => {
            eprintln!("wallpaper-shuffler: cannot start: {e}");
            exit(1);
        }
    };
    if let Err(e) = paths.ensure_dirs() {
        eprintln!("wallpaper-shuffler: cannot create config and cache folders: {e}");
    }
    let core = Core::load(
        paths,
        DependencyStatus {
            ready: false,
            message: NOT_READY_MESSAGE.into(),
        },
    );
    let fake_updates = std::env::var_os("WALLPAPER_SHUFFLER_FAKE_UPDATES").is_some();
    run(
        listener,
        core,
        StartOptions {
            hidden,
            fake_updates,
            updates_supported: running_from_appimage().is_some() || fake_updates,
            // `run` sets this once the tray has (or has not) registered.
            has_tray: false,
        },
    )
}
