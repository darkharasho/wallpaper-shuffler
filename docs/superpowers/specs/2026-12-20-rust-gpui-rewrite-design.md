# Wallpaper Shuffler: Rust + GPUI Rewrite — Design

**Date:** 2026-12-20
**Status:** Draft, awaiting approval

## Intent

Wallpaper Shuffler is a small tray app that rotates KDE Plasma wallpapers across two screens. Today it is Electron and sits at ~170 MB RSS all day, hidden in the tray, to run one timer and shell out to `magick` and `qdbus`. Rewrite it in Rust on GPUI so it costs almost nothing while idle.

This is an **under-the-hood rewrite**: the app must look and behave the same as v2.2.0. Same window, same layout, same colours, same controls, same tray menu, same config. Someone who updates should notice only that it uses less memory.

It is the first of several individual rewrites of the owner's small Electron apps (next: axiom, text-searcher, AutoMancer). Each is its own project in its own repo; sharing code between them is allowed but not required. Big apps go to KarUI instead, not here.

## Goals

- Pixel-faithful port of the current UI (`index.html`, `style.css`, `renderer.js`): same sections, sizes, colours, fonts, glows, gradients, hover/active states and transitions.
- Same behaviour: library scan, search, sort, thumbnails, apply/next/prev/shuffle, auto-rotate with live countdown, shuffle-with-repeat-avoidance and sequential modes, dual-screen split, restore on startup, tray menu, close-to-tray, one-time tray hint notification, start-on-login, update pill.
- Reads and writes the **same files**: `~/.config/wallpaper-shuffler/config.json`, `~/.cache/wallpaper-shuffler/{active-state.json,thumbnails/,left-*.png,right-*.png}`, `~/.config/autostart/wallpaper-shuffler.desktop`. An existing install's settings carry over untouched.
- Memory: **idle in tray ≤ 30 MB PSS**, window open with a full library ≤ 120 MB PSS (Electron today: ~170 MB RSS idle). Measured with `smem`/`/proc/<pid>/smaps_rollup`, recorded in the PR.
- Launch to visible window no slower than Electron.
- The existing Electron v2.2.0 install updates itself into the Rust version through its normal auto-update.

## Non-goals

- No new features, no redesign, no settings changes.
- No Windows or macOS build. The app only works on KDE Plasma; releases have only ever shipped a Linux AppImage. (The `win` block in `package.json` goes away with the rest of the Electron config.)
- No shared UI kit across the small apps (can come later if it falls out naturally).
- Not more than two screens (same as today: screen 0 gets left half, screen 1 right half).

## Anti-goals (failure even if it works)

- It looks "close enough" but visibly different from the Electron app.
- A user's existing config, rotation state or autostart entry is lost or reset by the update.
- Idle memory isn't dramatically lower — that is the whole point.
- The rotation timer stops when the window closes (the bug the 2026-07-24 tray design fixed).

## Constraints

- Platform: Linux, KDE Plasma 6 (Bazzite), X11 and Wayland.
- GPUI from crates.io, same version line sai-rs uses (`gpui = "0.3"`, `gpui_platform` with `font-kit`, `wayland`, `x11`). sai-rs (`~/Documents/GitHub/sai-rs`) is the working reference for GPUI setup, text input, AppImage packaging (`.github/workflows/release.yml`), desktop entry, and GitHub self-update (`crates/github/src/update.rs`) — copy from it freely.
- Same repo (`darkharasho/wallpaper-shuffler`), work on a branch; the Electron code is removed in the same branch. Version becomes **3.0.0**.
- Release artifact keeps the name pattern `Wallpaper-Shuffler-<version>-linux-x86_64.AppImage`.
- Heavy builds/tests run under `nice -n 19 taskset -c 0-3`; trim `target/` with `~/.claude/scripts/cargo-trim.py` after.
- The owner's real name must not appear in commits, release notes, or code.

## Approaches considered

Program-level (decided with the owner):
1. **Shared visual kit across all small apps** — rejected: each app must keep its own look.
2. **Shared plumbing crate, per-app look** — acceptable but not required.
3. **Each app an individual rewrite** — **chosen** by the owner. Borrow from sai-rs by copying.

Process model for this app (Claude's call, see below):
- **A. One process; closing the window drops the GPUI window, tray + timer keep running in the same process.** Simplest; no IPC.
- **B. Separate tiny tray daemon + GUI binary launched on demand.** Guarantees minimal idle memory, but needs IPC and two binaries in the AppImage.
- **Chosen: A, with B as the fallback** if A's idle measurement misses the 30 MB goal (e.g. GPUI keeps its GPU context alive with no windows open). The builder measures this in the first milestone before porting the UI.

## Design

### Process and lifecycle

- One binary. `--hidden` starts with no window (autostart uses this). Single instance: a second launch tells the running one to show its window and exits (Unix socket in `$XDG_RUNTIME_DIR`, or D-Bus name — builder's call).
- Closing the window (title-bar ✕ or WM close) **closes** the GPUI window rather than hiding it, so its GPU and image memory is freed. Tray, timer and state stay alive. Reopening builds a fresh window from current state.
- One-time tray hint notification on first close, persisted as `hasShownTrayHint` (as today). Notifications via the freedesktop D-Bus notification interface.
- Quit only from the tray menu.
- Unknown command-line arguments are ignored. Gear Lever's menu entry launches with `--no-sandbox %U` and `DESKTOPINTEGRATION=1`; these must not break launch.
- Because the window really closes, keep in memory what a hidden Electron window kept — size, maximized state, search text, scroll position — and restore it on reopen.

### Tray

StatusNotifierItem via the `ksni` crate (KDE's native tray protocol). Same icon, same menu, same order and separators as `rebuildTrayMenu()` in `main.js` (the code is the source of truth, including the separator before Quit): Show Wallpaper Shuffler · Shuffle now · Pause/Resume rotation · separator · Start on login (checkbox) · separator · Quit. Left click shows the window. Menu rebuilds when rotation or autostart change.

### Core logic (port of `main.js`)

A UI-free core module, unit-tested, owning:
- Config load/normalise/persist with the exact field names, defaults and clamps of `DEFAULT_CONFIG` / `normalizeConfig` (interval 1–1440, rotation `shuffle|sequential`, sort `name-asc|name-desc|newest|oldest`). Unknown fields preserved on write.
- Active state (`active-state.json`) read/write, same shape.
- Library scan (non-recursive, same extension set), sort, recents for repeat avoidance, sequential/shuffle targeting, startup restore rule (`shouldRestoreWallpaperAtStartup`).
- Rotation timer with the same `syncRotationTimer(forceFullInterval)` semantics, driving the countdown in the UI.
- Dual split: **native Rust (`image` crate) instead of shelling out to `magick`** — same crop math (left = floor(w/2), right = rest), same PNG outputs and naming, same cleanup as `cleanupGeneratedFiles` (every `.png` in the cache dir not currently in use). Thumbnails likewise native, same cache path scheme (sha1 of `path|floor(mtime)` → `.jpg`), generated off the UI thread.
- Apply: **call `org.kde.PlasmaShell /PlasmaShell evaluateScript` over D-Bus with `zbus`** instead of finding a `qdbus` binary. Same JS script as `buildDesktopScript`.
- Dependency status panel: keeps its place and wording style, but now checks "Plasma shell reachable on D-Bus" (ImageMagick and qdbus are no longer needed). README prerequisites updated accordingly.
- At autostart Plasma may not be on D-Bus yet. That must never stop startup restore or the rotation timer: retry the apply until Plasma appears (Claude's call), instead of treating "not ready" as fatal.

### UI (port of `index.html` + `style.css` + `renderer.js`)

- Frameless window, 1380×920 default, 1080×760 minimum, background `#07111a`, custom title bar with update pill, minimize, maximize, close — as today.
- Every rule in `style.css` is translated into GPUI styles: colours, spacing, radii, borders, shadows, gradients, hover/focus/active states, transitions. Fonts: the CSS uses no font files, only a system stack (`-apple-system, BlinkMacSystemFont, "Inter", "Segoe UI", Roboto, …`), which resolves to Noto Sans on the owner's machine. Copy the same fallback list and resolve fonts from the system, as Electron does; do not bundle Inter (Claude's call).
- Controls to build where GPUI has none: checkbox, range slider, number input, select/dropdown, search input. Copy `text_input.rs` from sai-rs as the base for text fields.
- Thumbnail grid virtualised (GPUI `uniform_list` or equivalent) so a large library doesn't hold every decoded image; images load from the thumbnail cache.
- Directory picker: XDG desktop portal (`ashpd`), which shows the KDE dialog.
- **CSS `backdrop-filter: blur(6px)` (2 uses):** if GPUI can't blur behind an element, the builder tries an equivalent (pre-blurred background, translucent layer). If the result is visibly different, stop and show the owner side-by-side screenshots before deciding.

### Fidelity check

Before the PR is called done: screenshots of every screen and state (empty library, full library, search, auto-rotate on with countdown, dependency warning, update available/downloaded, tray menu) from Electron v2.2.0 and the Rust build at the same window size, side by side in the PR. Differences listed explicitly.

### Updates and migration

- Self-update ported from sai-rs's `update.rs` (download AppImage from GitHub release, verify `SHA256SUMS`, swap `$APPIMAGE`, restart). Update pill states match today's (checking / available / downloading % / ready to restart / up to date / error).
- **Bridge from Electron:** the 3.0.0 release also publishes a `latest-linux.yml` (electron-updater format, sha512 + size of the AppImage) so v2.2.0 installs pick it up automatically.
- The autostart entry's `Exec` is rewritten on first run to the new binary path with `--hidden`, as today's reconcile does.

### Release

GitHub Actions on `v*` tag: build, package AppImage (as sai-rs does), upload AppImage + `SHA256SUMS` + `latest-linux.yml`. No Thunderstore, no signing (Linux only).

### Tests

- Unit tests for the core: config normalisation (port `test/*.test.js` cases where they still apply), sort, shuffle/sequential targeting, repeat avoidance, split crop math, thumbnail path hashing, autostart entry text, `latest-linux.yml` generation.
- Manual: apply on the real two-screen KDE setup, autostart after reboot, Electron → Rust auto-update on a v2.2.0 install.
- The Electron → Rust bridge is tested **before** tagging 3.0.0 on the real repo, because publishing 3.0.0 updates the owner's own install immediately (Gear Lever–managed AppImage at `~/AppImages/wallpaper_shuffler.appimage`; the sai-rs updater's match on the `-x86_64.AppImage` suffix works with the kept artifact name). Test against a throwaway repo with a v2.2.0 build pointed at it (Claude's call).

## Milestones

1. **Spike (throwaway):** GPUI app with a tray via `ksni`, open/close a window 5×, measure idle PSS with no window. Decides process model A vs B.
2. Core logic + tests, D-Bus apply, native split.
3. UI port + fidelity screenshots.
4. Tray, lifecycle, autostart, notifications, single instance.
5. Updater + release workflow + Electron bridge; memory numbers recorded; release 3.0.0.

## Left to the builder

Crate choices beyond those named, module layout, single-instance mechanism, how controls are structured internally, and exact GPUI API usage.

## Calls Claude made (owner to check)

- Process model A (one process, window really closes) with B as fallback, decided by measurement.
- Drop ImageMagick and qdbus: native image split and direct D-Bus. Same results, fewer install steps.
- Linux only; no Windows build.
- Version 3.0.0, same repo, electron-updater bridge via `latest-linux.yml`.
- Memory targets: ≤ 30 MB idle, ≤ 120 MB with window open.
- System font stack, not bundled fonts; retry-until-Plasma at login; ignore unknown args; restore window state on reopen; bridge tested on a throwaway repo first.
