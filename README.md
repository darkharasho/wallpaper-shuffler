# Wallpaper Shuffler

A small Rust tray app for KDE Plasma that rotates dual-screen wallpapers. Build a library of wide images, set how often they change, and the app splits each one down the middle and applies one half to each monitor.

It is made of two parts: a small background service that lives in the system tray, runs the rotation timer and talks to Plasma, and a window (built with [GPUI](https://www.gpui.rs/)) that opens on demand and closes again. While the window is closed, only the background service stays in memory.

## Features

- **Dual-monitor splitting:** wide wallpapers are cut in half natively and each half is applied to its own screen. No external image tools are needed.
- **KDE Plasma native:** wallpapers are applied over D-Bus to the running Plasma shell.
- **Smart rotation:** shuffle with immediate repeat avoidance, or strictly sequential A-to-Z, on an interval you choose.
- **Tray first:** closing the window leaves the service running. Use the tray menu to show the window, shuffle now, pause rotation, toggle start on login, or quit.
- **Start on login:** optional autostart that opens straight to the tray.
- **Self-updating:** checks GitHub Releases and updates the AppImage in place.
- **Modern UI:** a dark indigo interface with soft glowing highlights and a searchable wallpaper gallery.

## Requirements

KDE Plasma 6 (Wayland or X11). Nothing else: no ImageMagick, no `qdbus`, no Node.

## Install

Download `Wallpaper-Shuffler-<version>-linux-x86_64.AppImage` from the [Releases](https://github.com/darkharasho/wallpaper-shuffler/releases) page, make it executable and run it:

```bash
chmod +x Wallpaper-Shuffler-*-linux-x86_64.AppImage
./Wallpaper-Shuffler-*-linux-x86_64.AppImage
```

The app updates itself from then on. `SHA256SUMS` is published next to each release.

## Build from source

The Rust toolchain version is pinned by `rust-toolchain.toml` (Rust 1.100), so `rustup` picks it up on its own. You also need the development packages for Wayland, X11/XCB, xkbcommon (including the X11 part), Vulkan, fontconfig and freetype. On Debian/Ubuntu:

```bash
sudo apt-get install libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev \
  libxcb1-dev libvulkan-dev libfontconfig-dev libfreetype-dev
```

Then:

```bash
cargo build --release
./target/release/wallpaper-shuffler
```

Useful flags: `--hidden` starts only the tray service; `--window` opens only the window (it needs the service running).

To build the AppImage and its update metadata: `scripts/build-appimage.sh <version>`.

## Test

```bash
cargo test
cargo clippy --all-targets -- -D warnings
```

The scripts in `scripts/headless/` drive the real app inside a private virtual KWin session, so nothing opens on your desktop.

## Release

Set `version` in `Cargo.toml`, merge, then push a tag that matches it:

```bash
git tag v3.0.0
git push origin v3.0.0
```

The release workflow builds the AppImage, `SHA256SUMS` and `latest-linux.yml` and publishes them.

## Author

darkharasho
