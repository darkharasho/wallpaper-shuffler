use std::process::{ExitCode, exit};

use wallpaper_shuffler::core::Core;
use wallpaper_shuffler::core::paths::Paths;
use wallpaper_shuffler::daemon::run::run;
use wallpaper_shuffler::daemon::state::StartOptions;
use wallpaper_shuffler::ipc::instance::{Instance, acquire, runtime_dir, socket_path};
use wallpaper_shuffler::plasma::{DependencyStatus, NOT_READY_MESSAGE};

fn main() -> ExitCode {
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
            // Task 17 adds AppImage detection.
            updates_supported: fake_updates,
            // Task 16 adds the tray. Until then the harness can keep the daemon alive after the
            // window closes (re-show checks) with WALLPAPER_SHUFFLER_KEEP_ALIVE=1.
            // TODO(Task 16): remove.
            has_tray: std::env::var("WALLPAPER_SHUFFLER_KEEP_ALIVE").is_ok_and(|v| v == "1"),
        },
    )
}
