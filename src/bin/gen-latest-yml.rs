//! `gen-latest-yml <appimage> <version>`: prints the electron-updater `latest-linux.yml`
//! for a built AppImage (see `update::bridge`).
use std::{path::Path, process::ExitCode, time::SystemTime};

use wallpaper_shuffler::update::bridge::{latest_linux_yml, release_date_iso, sha512_of_file};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [image, version] = args.as_slice() else {
        eprintln!("usage: gen-latest-yml <appimage> <version>");
        return ExitCode::from(2);
    };
    let path = Path::new(image);
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        eprintln!("gen-latest-yml: bad file name {image}");
        return ExitCode::from(2);
    };
    let (sum, size) = match sha512_of_file(path) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("gen-latest-yml: {image}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let now_ms = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    print!(
        "{}",
        latest_linux_yml(version, name, &sum, size, &release_date_iso(now_ms))
    );
    ExitCode::SUCCESS
}
