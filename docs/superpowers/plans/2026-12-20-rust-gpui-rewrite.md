# Wallpaper Shuffler Rust + GPUI Rewrite Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the Electron v2.2.0 app with a Rust + GPUI v3.0.0 binary that looks and behaves the same, reads and writes the same files, idles in the tray at ≤ 30 MB PSS, and is reached by existing installs through their normal electron-updater auto-update.

**Architecture:** One crate (`wallpaper-shuffler`, lib + bin). A UI-free `core` module ports `main.js` logic (config, active state, library, rotation, autostart) and is unit-tested; `imaging` replaces ImageMagick with the `image` crate; `plasma` replaces `qdbus` with `zbus`. **Process model B** (Task 1 measured model A at 75–113 MB idle after a window had been open): the default process is a **daemon** (`daemon`) that never initializes GPUI and owns the core, rotation timer, `ksni` tray, Plasma D-Bus, updater, notifications, autostart and the single-instance socket; the same binary run with `--window` is the **GPUI window process** (`window` + `ui`), spawned by the daemon on Show, talking to it over the instance socket with line-delimited JSON (`ipc`: daemon pushes `AppSnapshot`s, window sends commands). Closing the window exits the window process; the daemon stays. Self-update is ported from sai-rs; the release also publishes an electron-updater `latest-linux.yml` so v2.2.0 installs update into 3.0.0.

**Tech Stack:** Rust 1.100 (edition 2024), daemon on std threads + `std::sync::mpsc` (no async runtime, no GPUI), `gpui 0.3` + `gpui_platform 0.3` (font-kit, wayland, x11), `ksni 0.3.7`, `zbus 5`, `ashpd 0.13`, `image 0.25`, `notify-rust 4`, `icu_collator 2`, `jiff 0.2`, `ureq 3` + rustls, `sha1`/`sha2 0.10`, AppImage via appimagetool.

**Spec:** `docs/superpowers/specs/2026-12-20-rust-gpui-rewrite-design.md` (read it first; this plan argues from it). Source of truth for every value below is the v2.2.0 code: `main.js`, `renderer.js`, `index.html`, `style.css`, `lib/autostart.js`.

## Global Constraints

- Linux only (KDE Plasma 6, X11 and Wayland). No Windows/macOS code paths, no signing.
- `gpui = "0.3"`, `gpui_platform = { version = "0.3", features = ["font-kit", "wayland", "x11"] }`; toolchain and `rust-version` `1.100`, edition `2024` (copy `rust-toolchain.toml` from `~/Documents/GitHub/sai-rs`).
- Package version **3.0.0**; window/titlebar shows `v` + `CARGO_PKG_VERSION`.
- Release artifact name: `Wallpaper-Shuffler-<version>-linux-x86_64.AppImage`, plus `SHA256SUMS` and `latest-linux.yml`.
- Same files, same formats: `~/.config/wallpaper-shuffler/config.json`, `~/.config/wallpaper-shuffler/icon.png`, `~/.cache/wallpaper-shuffler/{active-state.json,thumbnails/,left-<ms>.png,right-<ms>.png}`, `~/.config/autostart/wallpaper-shuffler.desktop`. All built from `$HOME` verbatim (do not canonicalize; on Bazzite `/home` is a symlink and existing files hold `/home/...` paths).
- JSON files are written `JSON.stringify(x, null, 2) + "\n"` style: 2-space indent, trailing newline, integral numbers without `.0`.
- Never touch Electron's leftovers in `~/.config/wallpaper-shuffler/` (`Cache/`, `Code Cache/`, `blob_storage/`, …).
- No new features, no redesign, no settings changes. Copy (every user-visible string) is copied verbatim from v2.2.0 unless a task says otherwise.
- Heavy commands run as `nice -n 19 taskset -c 0-3 cargo …`. After each task that built Rust: `nice -n 19 python3 -I ~/.claude/scripts/cargo-trim.py ~/Documents/GitHub/wallpaper-shuffler`.
- The owner's real name must never appear in commits, docs, code, release titles/notes or workflow output; use `darkharasho`. Grep commit/PR/release text before publishing.
- Commits end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`; PR bodies end with `🤖 Generated with [Claude Code](https://claude.com/claude-code)`.
- Work on branch `rust-gpui-rewrite`. Leave the untracked `dist_out/` and `graphify-out/` alone.
- Memory targets: idle in tray ≤ 30 MB (daemon alone); window open with a full library ≤ 120 MB (daemon + window process summed). Every memory number in this plan, including Electron baselines (summed over all its processes), is **PSS + SwapPss** from `/proc/<pid>/smaps_rollup`: `awk '/^(Pss|SwapPss):/{s+=$2} END{print s}' /proc/$PID/smaps_rollup` (kB). (The owner's Electron is mostly swapped: PSS 22 MB + SwapPss 84 MB; PSS alone flatters it.)
- Process model B: modules `core`, `imaging`, `plasma`, `ipc`, `daemon`, `update` must not use `gpui`/`gpui_platform` (CI grep guard from Task 10b); only `window` and `ui` do. The daemon process must never map `libvulkan` (checked in Task 10b and Task 20).
- **All GUI runs are headless — never open a window on the owner's real display.** That covers the Rust window process, v2.2.0 Electron and any other app with a surface. Use the harness from Task 11 Step 1: `scripts/headless/run.sh <name> [--x11] [--plasma] <script.sh>` = `timeout -k 5 ${HEADLESS_TIMEOUT:-600} setsid dbus-run-session -- …` starting a private `kwin_wayland --virtual --no-lockscreen --socket=ws-<name> --width 1380 --height 920`, then running `<script.sh>` with `env -u DISPLAY WAYLAND_DISPLAY=ws-<name>`; `--x11` adds a **rootful** `Xwayland :<n> -fullscreen -geometry 1380x920` on that kwin and exports `DISPLAY=:<n>` (rootless Xwayland rejects XTEST input: its EI setup fails; the fedora44-build distrobox Xvfb route fails on older glibc). Screenshots: `scripts/headless/shot.py <out.png>` = `org.kde.KWin.ScreenShot2.CaptureWorkspace` on the private bus (verified on kwin 6.8.4 with no permission prompt; spectacle and grim do not work there). Input: `xdotool` against the rootful Xwayland only. Tray/dbusmenu/notification checks: `busctl --user` / `dbus-monitor --session` inside the private session. All harness output goes to files under `$WS_OUT`, never into a pipe (session children keep pipes open and hang the caller). Always pass an isolated `HOME=$T` to the app under test. WM-only behaviour (drag, double-click maximize, resize edges, minimize) cannot be injected headlessly; those go to the owner's manual list (Task 20 Step 4).
- Exception: real wallpaper applies (Task 8 Step 5, the daemon smoke runs in Tasks 10b and 20) may use the owner's real session bus and Plasma, because they open no window and start no tray (run them before Task 16 adds the tray, or with `--hidden` from a build whose tray is skipped by `WALLPAPER_SHUFFLER_NO_TRAY=1`, Task 16).
- Local link workaround (this host only, never committed): if linking fails with `cannot find -lxkbcommon-x11`, `mkdir -p ~/.cache/ws-link && ln -sf /usr/lib64/libxkbcommon-x11.so.0 ~/.cache/ws-link/libxkbcommon-x11.so` and prefix cargo with `LIBRARY_PATH=$HOME/.cache/ws-link`. CI installs `libxkbcommon-x11-dev` instead.

## Review Focus

1. **Corrupt, odd or huge images** (truncated JPEG, a `.png` that is text, 1×1 image, 8K panorama, animated GIF) — apply fails with a status message, thumbnails fail silently and the card keeps its placeholder, nothing panics. Tests: Task 7 `split_rejects_corrupt_file`, `split_rejects_one_pixel_wide`, `thumbnail_failure_writes_nothing`.
2. **Folder or current wallpaper disappears** (USB drive unmounted, folder renamed, file deleted between scan and apply) — library becomes empty, timer disarms, apply reports `Wallpaper file no longer exists`. Tests: Task 4 `scan_missing_dir_is_empty`, Task 9 `apply_missing_file_errors`, `missing_dir_disarms_timer`.
3. **Malformed or hand-edited `config.json` / `active-state.json`** (invalid JSON, wrong types, extra keys, half-written file) — defaults load, unknown keys survive the next write, writes are atomic. Tests: Task 3 `invalid_json_loads_defaults`, `unknown_keys_preserved_on_persist`, `persist_is_atomic`.
4. **Plasma not on D-Bus yet (autostart) or restarting mid-session** — startup restore and the timer wait for Plasma instead of giving up; a failed rotation still reschedules. Tests: Task 9 `failed_rotation_keeps_timer_armed`, Task 10b `plasma_wait_runs_startup_once_ready`.
5. **Very large library (1000+ images)** — window-open memory (daemon + window) stays ≤ 120 MB because only visible rows render, decoded thumbnails are LRU-evicted, and the library crosses the socket only when it changes (`library_rev`). Tests: Task 14 `lru_evicts_least_recent`, Task 11 `visible_rows_only_covers_viewport`; Task 20 measurement with 1000 fixtures.

---

## File Structure

```
Cargo.toml, Cargo.lock, rust-toolchain.toml
src/main.rs                 bin: args → `--window` (window::run) or daemon (APPIMAGE_EXIT_AFTER_INSTALL, single instance, daemon::run)
src/lib.rs                  pub mod core, imaging, plasma, ipc, daemon, update, window, ui; #[cfg(test)] mod test_support
src/test_support.rs         FakeDesktop + temp-HOME library fixture (moved out of Task 9's tests in Task 10b)
src/core/mod.rs             Core (state + operations; no GPUI)
src/core/paths.rs           Paths from $HOME
src/core/js.rs              JS-compat helpers (parseInt, truthiness, toFixed, path.resolve, pathToFileURL)
src/core/format.rs          formatBytes / formatMinutes / formatTimestamp / countdown note
src/core/config.rs          Config, normalize, load/persist, SettingsPatch
src/core/active_state.rs    active-state.json
src/core/library.rs         WallpaperItem, scan, sort, filter
src/core/rotation.rs        recents, targets, delays, startup action
src/core/autostart.rs       autostart .desktop entry
src/imaging/{mod,split,thumbs}.rs
src/plasma.rs               Desktop trait, PlasmaDesktop (zbus), desktop script
src/ipc/{mod,proto,framing,instance}.rs   protocol messages + snapshot views, JSON-lines framing, socket path + single instance
src/daemon/{mod,state,window_slot,run,workers,updater,tray,notify,desktop_entry}.rs   GPUI-free daemon
src/update/{mod,bridge}.rs  self-update (from sai-rs) + latest-linux.yml
src/bin/gen-latest-yml.rs   release helper
src/window/{mod,client,model}.rs          `--window` process: CoreClient (socket), ClientModel (GPUI entity), window open/close
src/ui/{theme,text,geometry,scrollbar,image_cache,titlebar,hero,sidebar,gallery,main_view}.rs
src/ui/controls/{button,switch,slider,text_input,number_input,select,search_input,tooltip}.rs
assets/logo.png (copy of public/imgs/logo.png), assets/icons/icon_{32,48,64,128,256,512}.png
packaging/linux/{AppRun,wallpaper-shuffler.desktop}, scripts/build-appimage.sh
scripts/headless/{run.sh,shot.py,fake-plasma.py,mem.sh}   dev-only headless GUI harness (Task 11)
.github/workflows/{ci.yml,release.yml}
docs/superpowers/notes/2026-12-20-measurements.md   spike + final memory numbers
```

---

### Task 1: Spike — GPUI + ksni tray, window open/close, idle PSS (throwaway)

Decides process model A vs B. Nothing from the spike is kept except the measurements note.

**Files:**
- Create (untracked, deleted at end): `~/Documents/GitHub/wallpaper-shuffler/spike/{Cargo.toml,src/main.rs}`
- Create: `docs/superpowers/notes/2026-12-20-measurements.md`

**Interfaces:**
- Consumes: nothing.
- Produces: the decision. **Outcome (done, commit 90bcf07): model B** — hidden 8 MB, after window open/close 75–113 MB even with `malloc_trim`. Tasks 10a–20 below are written for model B.

- [ ] **Step 1: Write the spike.** `spike/Cargo.toml`: `gpui`, `gpui_platform` as in Global Constraints, `ksni = { version = "0.3.7", default-features = false, features = ["async-io", "blocking"] }`, `async-channel = "2"`, `libc = "0.2"`, `image = { version = "0.25", default-features = false, features = ["png", "jpeg"] }`, plus `[profile.release]` copied from sai-rs (`lto = "fat"`, `codegen-units = 1`, `strip = true`). `main.rs`:
  - `gpui_platform::application().with_quit_mode(QuitMode::Explicit).run(...)` — no window at start.
  - ksni tray (`ksni::blocking::TrayMethods`, `.assume_sni_available(true).spawn()`), icon from `public/imgs/logo.png` (ARGB32 conversion as in `~/Documents/GitHub/vc-overlay/src/tray.rs::load_icon`), menu: `Show`, `Quit`; `activate` = Show. Menu callbacks send on an `async_channel` that a `cx.spawn` loop drains on the GPUI thread.
  - Show opens a 1380×920 window (`WindowDecorations::Client`, `window_min_size` 1080×760) rendering a column of text plus 24 `img(path)` thumbnails from `~/.cache/wallpaper-shuffler/thumbnails/` (exercises the atlas); closing drops it (`QuitMode::Explicit` keeps the process).
  - A 5 s repeating `background_executor().timer` that logs `tick` (proves timers run with zero windows).
  - `--cycle N`: open window, wait 3 s, `window.remove_window()`, wait 2 s, repeat N times, then idle.
  - `--trim`: call `libc::malloc_trim(0)` after each close.
  - `--hidden`: start with no window.

- [ ] **Step 2: Build.** Run: `cd spike && nice -n 19 taskset -c 0-3 cargo build --release` — Expected: builds.

- [ ] **Step 3: Measure.** For each run read `awk '/^Pss:/{print $2}' /proc/$PID/smaps_rollup` (kB):
  - (a) `./target/release/spike --hidden`, after 30 s.
  - (b) `--cycle 5`, 60 s after the last close; again with `--cycle 5 --trim`.
  - (c) window open with the 24 thumbnails.
  - (d) Repeat (b) under X11: `WAYLAND_DISPLAY= ./target/release/spike --cycle 5`.
  - Baseline: Electron — sum PSS of every process of the running v2.2.0 (`for p in $(pgrep -f wallpaper_shuffler); do …; done`), window closed.
  - Check by hand: tray icon appears in the KDE panel, left click opens the window, `tick` keeps printing with no window, Quit exits.

- [ ] **Step 4: Decide.**
  - **Model A** if (b) ≤ 30 MB on Wayland (with or without `--trim`; if only with, later tasks call `malloc_trim(0)` after window close and after every apply — Task 10 and Task 18 already include this).
  - **Model B needed** if (b) > 30 MB even with `--trim` (e.g. GPUI keeps the wgpu device after the last window). Then **stop and report to the owner** with the numbers; do not continue. What B would change, for the owner's decision: the default process becomes a daemon that never initializes GPUI (Core, timer, ksni tray, plasma D-Bus, updater check, single-instance socket = Tasks 2–10, 16–17 minus GPUI); the same binary run with `--window` is the GPUI process, spawned by the daemon on Show, talking to it over the instance socket with line-delimited JSON (daemon → `AppSnapshot`; window → the commands that `AppModel` exposes in Task 10). Tasks 10–15 would consume a `CoreClient` instead of `AppModel`; closing the window exits the GUI process; Task 16's close-to-tray becomes "GUI exits, daemon stays". The plan would be revised before continuing. *(Done: B was needed; see Tasks 10a–10b and 11–17.)*

- [ ] **Step 5: Record and clean up.** Write the numbers (a–d, baseline, which model, whether `--trim` mattered) as a table in `docs/superpowers/notes/2026-12-20-measurements.md`. `rm -rf spike`. Commit:
```bash
git add docs/superpowers/notes/2026-12-20-measurements.md
git commit -m "docs: record GPUI tray spike memory measurements"
```

---

### Task 2: Crate scaffold, JS-compat helpers and formatting

**Files:**
- Create: `Cargo.toml`, `rust-toolchain.toml`, `src/lib.rs`, `src/main.rs` (stub `fn main() {}`), `src/core/{mod,js,format}.rs`, `.github/workflows/ci.yml`
- Modify: `.gitignore` (add `target/`)

**Interfaces:**
- Produces (`core::js`):
  - `pub fn parse_int(v: &serde_json::Value) -> Option<i64>` — JS `Number.parseInt(v, 10)` (strings: skip leading whitespace, optional sign, leading digits; numbers: `parseInt(String(n))`, so `1e21` → `1`; everything else `None`).
  - `pub fn truthy(v: &serde_json::Value) -> bool` — JS `Boolean(v)`.
  - `pub fn to_fixed(x: f64, digits: usize) -> String` — JS `Number.prototype.toFixed` (ties on the exact double round up, unlike `format!`).
  - `pub fn resolve_path(raw: &str, cwd: &Path) -> PathBuf` — Node `path.resolve`: join onto cwd if relative, lexically remove `.`/`..`/duplicate and trailing slashes; raw is not trimmed.
  - `pub fn file_url(p: &Path) -> String` — Node `pathToFileURL(p).href`.
- Produces (`core::format`): `pub fn format_bytes(bytes: Option<f64>) -> String`, `pub fn format_minutes(minutes: i64) -> String`, `pub fn format_timestamp(ms: Option<f64>, tz: &jiff::tz::TimeZone) -> String`, `pub fn countdown_note(next_run_at: Option<i64>, auto_rotate_active: bool, now_ms: i64) -> String`.

- [ ] **Step 1: Scaffold.** `Cargo.toml`: `[package] name = "wallpaper-shuffler"`, `version = "3.0.0"`, `edition = "2024"`, `rust-version = "1.100"`, `license = "MIT"`; `[[bin]] name = "wallpaper-shuffler"`. Dependencies (add all now so later tasks don't touch versions): `gpui`, `gpui_platform` (as constraints), `ksni = { version = "0.3.7", default-features = false, features = ["async-io", "blocking"] }`, `zbus = { version = "5", default-features = false, features = ["async-io", "blocking-api"] }`, `ashpd = { version = "0.13", default-features = false, features = ["async-io", "file_chooser"] }`, `image = { version = "0.25", default-features = false, features = ["jpeg", "png", "webp", "bmp", "gif"] }`, `serde = { version = "1", features = ["derive"] }`, `serde_json = { version = "1", features = ["preserve_order"] }`, `sha1 = "0.10"`, `sha2 = "0.10"`, `base64 = "0.22"`, `icu_collator = "2"`, `jiff = "0.2"`, `fastrand = "2"`, `percent-encoding = "2"`, `notify-rust = "4"`, `ureq = { version = "3", default-features = false, features = ["rustls-no-provider", "rustls-webpki-roots"] }`, `rustls = { version = "0.23", default-features = false, features = ["ring", "std", "tls12"] }`, `async-channel = "2"`, `libc = "0.2"`, `unicode-segmentation = "1"`; dev: `tempfile = "3"`. `[profile.release]` and `[profile.dev.package."*"] opt-level = 2` copied from sai-rs. `ci.yml`: on push/PR, ubuntu-22.04, `sudo apt-get install -y --no-install-recommends libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev libxcb1-dev libvulkan-dev libfontconfig-dev libfreetype-dev` (add any lib the first CI build reports missing, here and in Task 18), `rustup toolchain install --profile minimal`, `cargo test --locked`, `cargo clippy --locked -- -D warnings`.

- [ ] **Step 2: Write the failing tests** in `src/core/js.rs` and `src/core/format.rs` (`#[cfg(test)] mod tests`). Literals come from running the v2.2.0 JS under Node:
```rust
#[test] fn parse_int_matches_js() {
    use serde_json::json;
    let p = |v| parse_int(&v);
    assert_eq!(p(json!("45")), Some(45)); assert_eq!(p(json!("45abc")), Some(45));
    assert_eq!(p(json!(45.9)), Some(45)); assert_eq!(p(json!(" 12")), Some(12));
    assert_eq!(p(json!("0x10")), Some(0)); assert_eq!(p(json!("1e3")), Some(1));
    assert_eq!(p(json!(1e21)), Some(1)); assert_eq!(p(json!(-3)), Some(-3));
    assert_eq!(p(json!("abc")), None); assert_eq!(p(json!(null)), None); assert_eq!(p(json!(true)), None);
}
#[test] fn truthy_matches_js() { /* "false"→true, ""→false, 0→false, 2→true, null→false, {}→true, []→true */ }
#[test] fn to_fixed_rounds_ties_up() { assert_eq!(to_fixed(1.25, 1), "1.3"); assert_eq!(to_fixed(10.5, 0), "11"); assert_eq!(to_fixed(1.15, 1), "1.1"); }
#[test] fn resolve_path_like_node() { assert_eq!(resolve_path("/a/b/../c/", Path::new("/x")), PathBuf::from("/a/c")); assert_eq!(resolve_path("rel/d", Path::new("/x")), PathBuf::from("/x/rel/d")); }
#[test] fn file_url_encodes_like_node() { assert_eq!(file_url(Path::new("/home/a b/x#1.png")), "file:///home/a%20b/x%231.png"); }
#[test] fn format_bytes_matches_renderer() {
    let f = |b: f64| format_bytes(Some(b));
    assert_eq!(format_bytes(None), "0 B"); assert_eq!(f(0.), "0 B"); assert_eq!(f(512.), "512 B");
    assert_eq!(f(1023.), "1023 B"); assert_eq!(f(1024.), "1.0 KB"); assert_eq!(f(1536.), "1.5 KB");
    assert_eq!(f(10752.), "11 KB"); assert_eq!(f(10751.), "10 KB"); assert_eq!(f(1048576.), "1.0 MB");
    assert_eq!(f(5. * 1024f64.powi(3)), "5.0 GB"); assert_eq!(f(2000. * 1024f64.powi(4)), "2000 TB");
}
#[test] fn format_minutes_matches_renderer() {
    let cases = [(0,"1 minute"),(1,"1 minute"),(2,"2 minutes"),(59,"59 minutes"),(60,"1 hour"),(61,"1.0 hours"),
        (63,"1.1 hours"),(69,"1.1 hours"),(75,"1.3 hours"),(81,"1.4 hours"),(90,"1.5 hours"),(100,"1.7 hours"),(120,"2 hours"),(1440,"24 hours")];
    for (m, s) in cases { assert_eq!(format_minutes(m), s, "{m}"); }
}
#[test] fn format_timestamp_en_us() {
    let utc = jiff::tz::TimeZone::UTC;
    assert_eq!(format_timestamp(Some(1700000000123.0), &utc), "Nov 14, 10:13 PM");
    assert_eq!(format_timestamp(None, &utc), "Never");
}
#[test] fn countdown_notes() {
    assert_eq!(countdown_note(None, false, 0), "Auto-rotate is paused");
    assert_eq!(countdown_note(Some(1_000 + 3_725_000), true, 1_000), "Next rotation in 1h 2m");
    assert_eq!(countdown_note(Some(125_500), true, 0), "Next rotation in 2m 5s");
    assert_eq!(countdown_note(Some(9_999), true, 0), "Next rotation in 9s");
    assert_eq!(countdown_note(Some(5), true, 10), "Rotating...");
}
```

- [ ] **Step 3: Run to see them fail.** `nice -n 19 taskset -c 0-3 cargo test --lib core::` — Expected: FAIL (functions missing).

- [ ] **Step 4: Implement.** Pinned rules: `format_bytes` units `["B","KB","MB","GB","TB"]`, divide by 1024 while `≥ 1024` and not at TB, `to_fixed(v, 0)` when `v ≥ 10 || unit == 0` else `to_fixed(v, 1)`; non-finite or `≤ 0` → `"0 B"`. `format_minutes`: `< 1` → `"1 minute"`; `< 60` → `"N minute"`/`"N minutes"`; else `hours = m/60`, integral → `"{h}"` else `to_fixed(h,1)`, suffix `" hour"` only when `hours == 1`. `format_timestamp`: jiff `strftime("%b %-d, %-I:%M %p")` in `tz` (the app passes `TimeZone::system()`; Electron's `Intl` en-US output uses an ASCII space before AM/PM); `None` → `"Never"`. `countdown_note`: `renderCurrentWallpaper` rules — `secs = floor(ms/1000)`; `h>0` → `"Next rotation in {h}h {m}m"`, `m>0` → `"…{m}m {s}s"`, else `"…{s}s"`; `ms ≤ 0` → `"Rotating..."`; inactive or no `next_run_at` → `"Auto-rotate is paused"`. `file_url`: percent-encode with the WHATWG path set plus `%`, `\`, `\n`, `\r`, `\t` (Node's `pathToFileURL`), via `percent-encoding`.

- [ ] **Step 5: Run tests.** Same command — Expected: PASS. `nice -n 19 taskset -c 0-3 cargo clippy -- -D warnings` clean.

- [ ] **Step 6: Commit.**
```bash
git add Cargo.toml Cargo.lock rust-toolchain.toml .gitignore src .github/workflows/ci.yml
git commit -m "feat: Rust crate scaffold with JS-compatible helpers and formatting"
```

---

### Task 3: Paths, config and active state

**Files:** Create `src/core/{paths,config,active_state}.rs`.

**Interfaces:**
- Consumes: `core::js::{parse_int, truthy, resolve_path}`.
- Produces:
  - `pub struct Paths { pub home: PathBuf, pub config_dir, pub config_path, pub cache_dir, pub thumbnail_dir, pub active_state_path, pub stable_icon_path, pub default_wallpaper_dir, pub autostart_path: PathBuf }` and `Paths::from_home(home: &Path) -> Paths`, `Paths::from_env() -> Paths` (`$HOME`), `Paths::ensure_dirs(&self) -> io::Result<()>` (config, cache, thumbnails).
  - `pub enum RotationMode { Shuffle, Sequential }`, `pub enum SortMode { NameAsc, NameDesc, Newest, Oldest }` with `as_str()`/`parse()` for `"shuffle"|"sequential"`, `"name-asc"|"name-desc"|"newest"|"oldest"`.
  - `pub struct Config { pub wallpaper_dir: PathBuf, pub auto_rotate: bool, pub interval_minutes: i64, pub rotation_mode: RotationMode, pub avoid_immediate_repeats: bool, pub autostart: bool, pub has_shown_tray_hint: bool, pub sort_mode: SortMode, pub last_applied_path: Option<PathBuf>, pub last_applied_at: Option<f64>, pub extra: serde_json::Map<String, Value> }`.
  - `pub fn normalize(raw: &Value, defaults_dir: &Path, cwd: &Path) -> Config`, `pub fn load(paths: &Paths) -> Config`, `pub fn persist(cfg: &Config, paths: &Paths) -> io::Result<()>`, `pub fn to_json(cfg: &Config) -> String`.
  - `pub struct SettingsPatch { pub auto_rotate: Option<bool>, pub interval_minutes: Option<i64>, pub rotation_mode: Option<RotationMode>, pub sort_mode: Option<SortMode>, pub avoid_immediate_repeats: Option<bool>, pub autostart: Option<bool> }` (used in Task 9).
  - `pub struct ActiveState { pub source_path: Option<PathBuf>, pub output_files: Vec<PathBuf>, pub current_wallpaper_uri: Option<String>, pub applied_at: Option<f64> }`, `pub fn read_active_state(paths: &Paths) -> Option<ActiveState>` (filters non-existing files as `readActiveState`), `pub fn write_active_state(paths: &Paths, s: &ActiveWrite) -> io::Result<()>` where `ActiveWrite { source_path, output_files: [PathBuf; 2], current_wallpaper_uri, applied_at: f64, reason: String }`, and `pub fn patch_active_applied_at(paths: &Paths, at: f64) -> io::Result<()>` (catch-up rewrite: load raw JSON, set `appliedAt`, keep other keys/order).
  - `pub(crate) fn write_atomic(path: &Path, text: &str) -> io::Result<()>` (sibling temp + rename).

- [ ] **Step 1: Write failing tests** (temp `HOME` via `tempfile::tempdir()`):
  - `paths_from_home_match_electron`: `config_path == home/.config/wallpaper-shuffler/config.json`, `cache_dir == home/.cache/wallpaper-shuffler`, `thumbnail_dir == cache/thumbnails`, `active_state_path == cache/active-state.json`, `stable_icon_path == config_dir/icon.png`, `default_wallpaper_dir == home/Pictures/Wallpapers/Double Screen`, `autostart_path == home/.config/autostart/wallpaper-shuffler.desktop`.
  - `defaults`: `normalize(&json!({}), …)` gives `auto_rotate false, interval 30, Shuffle, avoid true, autostart true, has_shown_tray_hint false, NameAsc, last_applied_path None, last_applied_at None, wallpaper_dir == default`.
  - `normalize_clamps_and_coerces`: interval `"5000"`→1440, `0`→1, `"abc"`→30, `"45abc"`→45; `autoRotate: "false"` → true (JS truthiness); `avoidImmediateRepeats: "yes"` → true (default, non-bool); `autostart: 0` → true (default); `hasShownTrayHint: 1` → true; `rotationMode: "random"` → Shuffle; `sortMode: "size"` → NameAsc; `wallpaperDir: "  "` → default; `wallpaperDir: "/a/./b/"` → `/a/b`; `lastAppliedPath: ""` → None; `lastAppliedAt: "123"` → None; `lastAppliedAt: 1797815901167` → `Some(1797815901167.0)`.
  - `persist_matches_electron_layout`: for the owner's real file (copy the 10-key JSON from `~/.config/wallpaper-shuffler/config.json` into the test as a literal), `to_json(&normalize(..))` equals the input text byte-for-byte (key order `wallpaperDir, autoRotate, intervalMinutes, rotationMode, avoidImmediateRepeats, autostart, hasShownTrayHint, sortMode, lastAppliedPath, lastAppliedAt`, 2-space indent, `"lastAppliedAt": 1797815901167` without `.0`, trailing `\n`).
  - `unknown_keys_preserved_on_persist`: input with `"futureKey": [1]` round-trips with `futureKey` after the 10 known keys.
  - `invalid_json_loads_defaults`: `config.json` = `{"wallpaperDir": ` → `load` returns defaults.
  - `persist_is_atomic`: after `persist`, no `*.tmp` sibling remains and the file parses.
  - `active_state_filters_missing`: `outputFiles` with one existing and one missing path → only the existing one; `sourcePath` missing on disk → `None`; `appliedAt: "x"` → `None`.
  - `write_active_state_shape`: written keys in order `sourcePath, outputFiles, currentWallpaperUri, appliedAt, reason`.
  - `patch_active_applied_at_keeps_other_keys`.

- [ ] **Step 2: Run to fail.** `nice -n 19 taskset -c 0-3 cargo test --lib core::config core::paths core::active_state` — Expected: FAIL.

- [ ] **Step 3: Implement** per `normalizeConfig`/`readActiveState`/`writeActiveState` in `main.js:205-269`. The spec's one deviation: unknown keys go into `extra` and are written after the known keys (Electron dropped them). Numbers: write `f64` values that are integral as integers (`serde_json::Number::from(i64)`), else as floats.

- [ ] **Step 4: Run tests.** Expected: PASS.

- [ ] **Step 5: Commit** `git commit -m "feat(core): config, paths and active state compatible with v2.2.0 files"`.

---

### Task 4: Library scan, sort, filter, thumbnail path

**Files:** Create `src/core/library.rs`.

**Interfaces:**
- Consumes: `Config`, `SortMode`, `Paths`.
- Produces:
  - `pub struct WallpaperItem { pub name: String, pub path: PathBuf, pub size: u64, pub modified_at: f64 /* ms, like Node mtimeMs */, pub thumb: Option<PathBuf> /* Some when the cached thumbnail exists */ }`
  - `pub const IMAGE_EXTENSIONS: [&str; 6] = ["jpg", "jpeg", "png", "webp", "bmp", "gif"];`
  - `pub fn scan(dir: &Path, thumb_dir: &Path) -> Vec<WallpaperItem>` (unsorted), `pub fn sort(items: &mut [WallpaperItem], mode: SortMode)`, `pub fn filter<'a>(items: &'a [WallpaperItem], query: &str) -> Vec<&'a WallpaperItem>`, `pub fn thumbnail_path(thumb_dir: &Path, source: &Path, modified_at: f64) -> PathBuf`, `pub fn compare_names(a: &str, b: &str) -> Ordering`.

- [ ] **Step 1: Write failing tests.**
  - `scan_filters_like_electron`: temp dir with `a.JPG`, `b.jpeg`, `c.txt`, `.jpg` (name only extension), `sub/` (dir with images), `link.png` (symlink to a.JPG) → names `{a.JPG, b.jpeg}` (non-recursive; `Dirent.isFile()` excludes symlinks; `path.extname(".jpg") == ""`).
  - `scan_missing_dir_is_empty`.
  - `name_sort_matches_locale_compare`: input `["b.jpg","A.jpg","a_b.jpg","a-b.jpg","a.jpg","a10.jpg","a2.jpg","Ä.jpg","a b.jpg","Z.jpg"]` sorted `NameAsc` == `["a b.jpg","a_b.jpg","a-b.jpg","a.jpg","A.jpg","Ä.jpg","a10.jpg","a2.jpg","b.jpg","Z.jpg"]` (Node `localeCompare`, en-US); `NameDesc` is the reverse.
  - `newest_oldest_tie_break_by_name`: equal `modified_at` ordered by `compare_names` ascending in both modes.
  - `filter_trims_and_lowercases`: query `"  SUNSET "` matches `"Big_Sunset.png"`; empty/whitespace query returns all.
  - `thumbnail_hash_matches_node`: `thumbnail_path(Path::new("/t"), Path::new("/home/u/Pictures/Wallpapers/a b.jpg"), 1700000000123.9)` == `/t/53edc9afe676a10db94146101b61685d11e84e43.jpg` (sha1 hex of `"<path>|<floor(ms)>"`).
  - `scan_sets_thumb_only_if_cached`: create the expected thumb file for one item → its `thumb` is `Some`, the other `None`.

- [ ] **Step 2: Run to fail.** `nice -n 19 taskset -c 0-3 cargo test --lib core::library` — FAIL.

- [ ] **Step 3: Implement.** `modified_at` = `secs*1000 + nanos/1e6` as f64 (Node's `mtimeMs`). `compare_names` uses a `static` `icu_collator::CollatorBorrowed` built with default (root/en) preferences and default options. Extension check lowercases `Path::extension()`. `DirEntry::file_type()?.is_file()` (does not follow symlinks).

- [ ] **Step 4: Run tests.** PASS.

- [ ] **Step 5: Commit** `git commit -m "feat(core): library scan, locale-aware sort, filter and thumbnail cache key"`.

---

### Task 5: Rotation rules

**Files:** Create `src/core/rotation.rs`.

**Interfaces:**
- Produces:
  - `pub fn mark_recent(recent: &mut Vec<PathBuf>, path: &Path, library_len: usize)` — `maxSize = max(len-1, 1)`.
  - `pub fn sequential_index(library: &[WallpaperItem], current: Option<&Path>, offset: i64) -> Result<usize, String>` — errors `"No wallpapers available"`.
  - `pub fn shuffle_index(library: &[WallpaperItem], current: Option<&Path>, recent: &[PathBuf], avoid_repeats: bool, rng: &mut dyn FnMut(usize) -> usize) -> Result<usize, String>`.
  - `pub fn next_delay_ms(now: i64, last_applied_at: Option<f64>, interval_minutes: i64, force_full: bool) -> i64`.
  - `pub enum StartupAction { CatchUp { target_offset: Option<i64> /* Some(missed) for sequential, None = shuffle */, corrected_at: f64 }, Restore { path: PathBuf, at: f64 }, Nothing }` and `pub fn startup_action(cfg: &Config, ready: bool, library_len: usize, current: Option<&Path>, last_applied_at: Option<f64>, now: i64) -> StartupAction` (`current` existence is checked by the caller and passed as `None` when missing).

- [ ] **Step 1: Write failing tests.**
  - `mark_recent_moves_to_end_and_caps`: library of 4 → cap 3; marking a,b,c,d keeps `[b,c,d]`; re-marking b → `[c,d,b]`; library of 1 → cap 1.
  - `sequential_wraps_both_ways`: len 5: current idx 0, offset -1 → 4; idx 1 offset 7 → 3; no current → 0; current not in library → 0; empty → Err("No wallpapers available").
  - `shuffle_excludes_current_and_prefers_unseen`: library [a,b,c], current a, avoid → pool [b,c]; recent [b] → picks c regardless of rng; all seen → picks from pool via `rng(pool_len)`; `avoid=false` → pool includes a; library [a] with current a → a.
  - `delay_full_or_remaining`: interval 30 (1_800_000 ms), last 1_000, now 1_000 + 600_000 → 1_200_000; `force_full` → 1_800_000; `None` last → full; now < last by 10 s (clock moved back) → 1_810_000 (JS `%` keeps the sign; faithful).
  - `startup_catch_up_sequential`: auto_rotate, ready, interval 30, last = now − 95 min → `CatchUp { target_offset: Some(3), corrected_at: last + 3*1_800_000 }`; shuffle mode → `target_offset: None`.
  - `startup_restore_when_nothing_missed`: last = now − 10 min, current Some → `Restore { at: last }`; `at` falls back to `now` when `last_applied_at` is None.
  - `startup_nothing_when_not_ready_or_no_current`.

- [ ] **Step 2: Run to fail.** `cargo test --lib core::rotation` (with the nice/taskset prefix) — FAIL.

- [ ] **Step 3: Implement** from `main.js:514-560, 677-692, 1117-1153`. `startup_action` returns `CatchUp` only when `auto_rotate && ready && library_len > 0 && last_applied_at.is_some() && missed > 0`; otherwise `Restore` when `ready && current.is_some()`.

- [ ] **Step 4: Run tests.** PASS.

- [ ] **Step 5: Commit** `git commit -m "feat(core): rotation targets, repeat avoidance, timer delays and startup catch-up"`.

---

### Task 6: Autostart entry

**Files:** Create `src/core/autostart.rs`.

**Interfaces:**
- Produces: `pub fn entry_text(exec_path: &str, icon_path: &str, name: &str) -> String`, `pub fn write_entry(path: &Path, exec: &str, icon: &str) -> io::Result<()>`, `pub fn remove_entry(path: &Path) -> io::Result<()>` (ENOENT ok), `pub fn reconcile(enabled: bool, path: &Path, exec: &str, icon: &str) -> io::Result<()>`.

- [ ] **Step 1: Write failing tests** (ports of `test/autostart.test.js`):
  - `entry_text_exact`: `entry_text("/x", "/i", "N")` == `"[Desktop Entry]\nType=Application\nName=N\nIcon=/i\nExec=/x --hidden\nTerminal=false\nCategories=Utility;\nX-GNOME-Autostart-enabled=true\n"`.
  - `entry_includes_hidden_flag`: exec `/home/u/AppImages/wallpaper_shuffler.appimage` → a line `Exec=/home/u/AppImages/wallpaper_shuffler.appimage --hidden`.
  - `write_remove_reconcile_in_temp_home`: write creates parent dirs and the file; remove deletes; second remove is Ok; reconcile(true) writes, reconcile(false) removes.

- [ ] **Step 2: Run to fail; Step 3: implement** (unquoted `Exec`, as v2.2.0); **Step 4: run, PASS.**

- [ ] **Step 5: Commit** `git commit -m "feat(core): XDG autostart entry identical to v2.2.0"`.

---

### Task 7: Native split and thumbnails

**Files:** Create `src/imaging/{mod,split,thumbs}.rs`.

**Interfaces:**
- Consumes: `library::thumbnail_path`.
- Produces:
  - `pub struct SplitOutput { pub left: PathBuf, pub right: PathBuf }`; `pub fn split_wallpaper(source: &Path, cache_dir: &Path, stamp_ms: i64) -> Result<SplitOutput, String>` → `cache_dir/left-<stamp>.png`, `cache_dir/right-<stamp>.png`.
  - `pub fn crop_rects(width: u32, height: u32) -> Result<((u32,u32,u32,u32),(u32,u32,u32,u32)), String>` — `(x, y, w, h)` for left and right.
  - `pub fn cleanup_generated(cache_dir: &Path, keep: &[PathBuf])` — deletes every `*.png` directly in `cache_dir` not in `keep`; errors ignored.
  - `pub fn generate_thumbnail(source: &Path, dest: &Path) -> Result<(), String>`.
  - `pub const THUMB_MAX: (u32, u32) = (512, 288); pub const THUMB_QUALITY: u8 = 82;`

- [ ] **Step 1: Write failing tests** (fixtures generated in-test with `image::RgbImage`):
  - `crop_math_odd_width`: `crop_rects(5121, 1440)` == `((0,0,2560,1440),(2560,0,2561,1440))`.
  - `split_rejects_one_pixel_wide`: `crop_rects(1, 10)` → `Err("Unable to determine image dimensions")`; height 0 likewise.
  - `split_writes_two_pngs`: 6×2 image whose left half is red and right half blue → `left-123.png` is 3×2 all red, `right-123.png` 3×2 all blue.
  - `split_ignores_exif_orientation`: a JPEG with EXIF Orientation=6 is cropped in stored orientation (`magick -crop` does not auto-orient). Build the fixture by writing a JPEG then splicing an APP1 Exif segment (helper in test).
  - `split_rejects_corrupt_file`: a `.png` containing `"not an image"` → `Err` (message from the decoder, prefixed `"Unable to read image: "`).
  - `cleanup_keeps_only_current_pngs`: cache with `left-1.png,right-1.png,left-2.png,active-state.json,thumbnails/` → after `cleanup_generated(&[left-2])` only `left-2.png`, `active-state.json`, `thumbnails/` remain.
  - `thumbnail_fits_512x288_and_auto_orients`: 1024×1024 → 288×288 JPEG; 2048×576 → 512×144; Orientation=6 fixture 200×100 stored → thumbnail is portrait.
  - `thumbnail_failure_writes_nothing`: corrupt source → `Err`, `dest` absent.

- [ ] **Step 2: Run to fail.** `nice -n 19 taskset -c 0-3 cargo test --lib imaging` — FAIL.

- [ ] **Step 3: Implement.** Split: `image::ImageReader::open(src)?.with_guessed_format()?.decode()` (first frame for GIF), `crop_imm` per rect, save PNG (keep the decoded colour type). Thumbnail (`magick src -auto-orient -thumbnail 512x288 -strip -quality 82 dest`): decode via `into_decoder()`, read `orientation()`, `DynamicImage::from_decoder`, `apply_orientation`, `thumbnail(512, 288)`, `to_rgb8()`, encode `JpegEncoder::new_with_quality(_, 82)` to `dest.tmp` then rename (no metadata is written, matching `-strip`).

- [ ] **Step 4: Run tests.** PASS.

- [ ] **Step 5: Commit** `git commit -m "feat(imaging): native dual-screen split and thumbnails replacing ImageMagick"`.

---

### Task 8: Plasma over D-Bus

**Files:** Create `src/plasma.rs`.

**Interfaces:**
- Produces:
  - `pub struct DependencyStatus { pub ready: bool, pub message: String }`; `pub const READY_MESSAGE: &str = "Ready for KDE Plasma dual-screen control"; pub const NOT_READY_MESSAGE: &str = "Waiting for the KDE Plasma shell on D-Bus to apply wallpapers";` (new copy, same place and style; the spec drops ImageMagick/qdbus).
  - `pub trait Desktop: Send + Sync { fn status(&self) -> DependencyStatus; fn apply(&self, left_url: &str, right_url: &str) -> Result<(), String>; }`
  - `pub fn desktop_script(left_url: &str, right_url: &str) -> String`
  - `pub struct PlasmaDesktop` implementing `Desktop` with a lazily opened, reconnect-on-error blocking connection: `PlasmaDesktop::new()` (session bus, `zbus::blocking::Connection::session()`) and `PlasmaDesktop::with_address(addr: String)` (`zbus::blocking::connection::Builder::address(addr)?.build()`; for tests).
- D-Bus call: destination `org.kde.plasmashell`, path `/PlasmaShell`, interface `org.kde.PlasmaShell`, method `evaluateScript`, body `(String,)`, reply `String`.
- `status()`: ready iff `org.freedesktop.DBus.NameHasOwner("org.kde.plasmashell")` is true **and** `evaluateScript("print(desktops().length)")` returns an integer > 0 (Plasma registers its name before desktops exist at login).

- [ ] **Step 1: Write failing tests.**
  - `script_is_byte_identical`: `desktop_script("file:///l.png", "file:///r.png")` equals the exact template literal from `main.js:454-465`, including the leading newline and 4/6/8-space indentation:
```rust
const EXPECTED: &str = "\n    var allDesktops = desktops();\n    for (var i = 0; i < allDesktops.length; i++) {\n      var desktop = allDesktops[i];\n      desktop.currentConfigGroup = ['Wallpaper', 'org.kde.image', 'General'];\n      if (desktop.screen === 0) {\n        desktop.writeConfig('Image', 'file:///l.png');\n      } else if (desktop.screen === 1) {\n        desktop.writeConfig('Image', 'file:///r.png');\n      }\n    }\n  ";
```
  - `status_without_bus_is_not_ready`: `PlasmaDesktop::with_address("unix:path=/nonexistent".into()).status()` → `ready == false`, `message == NOT_READY_MESSAGE`; `apply(..)` → `Err` (non-empty message).

- [ ] **Step 2: Run to fail; Step 3: implement; Step 4: run, PASS.** `nice -n 19 taskset -c 0-3 cargo test --lib plasma`.

- [ ] **Step 5: Real apply check (manual, on the owner's two-screen session).** Add a temporary `#[test] #[ignore] fn real_apply()` that splits a wallpaper from the library into a temp dir and calls `PlasmaDesktop::apply`. Run `nice -n 19 taskset -c 0-3 cargo test --lib plasma::tests::real_apply -- --ignored`. Expected: left half on screen 0, right half on screen 1. Then re-apply the owner's current wallpaper (`active-state.json` `outputFiles`) the same way to restore it. Keep the test ignored.

- [ ] **Step 6: Commit** `git commit -m "feat(plasma): apply wallpapers via org.kde.PlasmaShell evaluateScript over zbus"`.

---

### Task 9: Core state and operations

**Files:** Modify `src/core/mod.rs`.

**Interfaces:**
- Consumes: Tasks 3–8.
- Produces:
```rust
pub struct Core { pub paths: Paths, pub config: Config, pub library: Arc<Vec<WallpaperItem>>,
  pub current_source: Option<PathBuf>, pub current_uri: Option<String>, pub current_files: Vec<PathBuf>,
  pub last_applied_at: Option<f64>, pub recent: Vec<PathBuf>, pub is_applying: bool,
  pub deps: DependencyStatus, pub last_error: Option<String>, pub next_run_at: Option<i64> }
pub enum ApplyKind { User { reason: &'static str }, Restore, CatchUp { corrected_at: f64 } }
pub struct ApplyJob { pub source: PathBuf, pub kind: ApplyKind, pub applied_at: f64, pub cache_dir: PathBuf }
pub struct ApplyDone { pub source: PathBuf, pub split: SplitOutput, pub kind: ApplyKind, pub applied_at: f64 }
pub struct SettingsOutcome { pub reset_delay: bool, pub autostart_changed: bool }
pub struct CurrentRecord { pub name: String, pub path: PathBuf, pub size: Option<u64>, pub thumb: Option<PathBuf> }

impl Core {
  pub fn load(paths: Paths, deps: DependencyStatus) -> Core;          // loadConfig, readActiveState, refreshLibrary, lastAppliedPath fallback (main.js:1105-1115)
  pub fn refresh_library(&mut self);                                   // refreshLibrary incl. clearing a current not in the library
  pub fn begin_apply(&mut self, source: &Path, kind: ApplyKind, now: i64) -> Result<ApplyJob, String>;
  pub fn finish_apply(&mut self, result: Result<ApplyDone, String>) -> Result<(), String>;
  pub fn shuffle_job(&mut self, now: i64, rng: &mut dyn FnMut(usize) -> usize) -> Result<ApplyJob, String>;   // reason "shuffle"
  pub fn cycle_job(&mut self, direction: i64, now: i64) -> Result<ApplyJob, String>;                         // "next" / "previous"
  pub fn rotation_job(&mut self, now: i64, rng: &mut dyn FnMut(usize) -> usize) -> Result<ApplyJob, String>; // "auto-rotate"
  pub fn startup_job(&mut self, now: i64, rng: &mut dyn FnMut(usize) -> usize) -> Option<Result<ApplyJob, String>>; // "auto-rotate (catch-up)" or restore
  pub fn arm_timer(&mut self, now: i64, force_full: bool) -> Option<i64>; // sets/clears next_run_at; returns delay
  pub fn update_settings(&mut self, patch: SettingsPatch) -> SettingsOutcome;  // normalize, persist, refresh_library
  pub fn set_wallpaper_dir(&mut self, dir: &Path);                    // resolve, persist, refresh_library
  pub fn current_record(&self) -> Option<CurrentRecord>;
  pub fn folder_total_size(&self) -> u64;
}
pub fn run_apply(job: ApplyJob, desktop: &dyn Desktop, stamp_ms: i64) -> Result<ApplyDone, String>; // split + desktop.apply; off the UI thread
```

- [ ] **Step 1: Write failing tests** with `struct FakeDesktop { ready: bool, fail: Option<String>, calls: Mutex<Vec<(String,String)>> }` and a temp `HOME` containing a 3-image library (tiny PNGs):
  - `begin_apply_error_order`: `is_applying` → `"Wallpaper update already in progress"`; deps not ready → `NOT_READY_MESSAGE`; empty path → `"Invalid wallpaper path"`; missing file → `"Wallpaper file no longer exists"` (Review Focus 2: `apply_missing_file_errors`).
  - `user_apply_updates_everything`: after `begin_apply(User{reason:"manual"})` → `run_apply` → `finish_apply(Ok)`: `current_source`, `current_uri == file_url(left)`, `current_files == [left,right]`, `recent` contains source, `config.last_applied_path/at` set and persisted, `active-state.json` written with `reason: "manual"`, older `left-*/right-*` PNGs deleted, `is_applying == false`, FakeDesktop got `(file_url(left), file_url(right))`.
  - `failed_apply_sets_last_error`: FakeDesktop `fail: Some("boom")` → `finish_apply` returns `Err("boom")`, `last_error == Some("boom")`, `is_applying == false`, config unchanged.
  - `restore_does_not_touch_config_or_recent`: `ApplyKind::Restore` writes active state (reason `"startup-restore"`, `appliedAt` = the restore time) but leaves `config` and `recent` unchanged.
  - `catch_up_rewrites_applied_at`: `CatchUp { corrected_at }` → after finish, `last_applied_at == corrected_at`, `config.last_applied_at == corrected_at`, `active-state.json` `appliedAt == corrected_at`, reason `"auto-rotate (catch-up)"`.
  - `failed_rotation_keeps_timer_armed`: after a failed rotation `finish_apply`, `arm_timer(now, true)` returns `Some(interval_ms)` (Review Focus 4).
  - `arm_timer_requires_auto_rotate_library_and_ready`: each missing → `None` and `next_run_at == None`.
  - `missing_dir_disarms_timer`: set `wallpaper_dir` to a removed dir, `refresh_library` → library empty, `arm_timer` → `None`.
  - `update_settings_reset_rules`: interval change → `reset_delay`; same interval → not; `auto_rotate` false→true → reset; true→true → not; autostart toggle → `autostart_changed`; interval 5000 stored as 1440 but `reset_delay` true (JS compares the raw value).
  - `refresh_clears_current_outside_library`, then `load` re-applies the `lastAppliedPath` fallback only if that file exists (main.js:1112).
  - `current_record_outside_library`: name = basename, `size == None`.

- [ ] **Step 2: Run to fail.** `nice -n 19 taskset -c 0-3 cargo test --lib core::tests` — FAIL.

- [ ] **Step 3: Implement.** `begin_apply` sets `is_applying = true`, clears `last_error`, and for `User`/`CatchUp` sets `last_applied_at = now` (as `applyWallpaperFromPath`). `finish_apply` order: write active state → `cleanup_generated` → (User/CatchUp) `mark_recent`, set config `last_applied_*`, persist → (CatchUp) overwrite with `corrected_at` and `patch_active_applied_at`. `run_apply` uses `stamp_ms` for file names.

- [ ] **Step 4: Run tests.** PASS. Clippy clean.

- [ ] **Step 5: Commit** `git commit -m "feat(core): apply pipeline, shuffle/cycle/rotation jobs and settings updates"`.

---

### Task 10a: IPC protocol and instance socket

One Unix socket per HOME carries both the second-instance "show" and the window channel; the first line of every connection says which it is. Framing is one compact JSON object per line (`serde_json::to_string` + `\n`, UTF-8), max 16 MiB per line; a line that fails to parse closes that connection. Same binary on both ends, so no compatibility shims beyond the `Attach.version` check.

**Files:** Create `src/ipc/{mod,proto,framing,instance}.rs`; modify `src/lib.rs` (`pub mod ipc`).

**Interfaces:**
- Consumes: `Config`, `RotationMode::as_str/parse`, `SortMode::as_str/parse`, `SettingsPatch`, `WallpaperItem`, `CurrentRecord`, `DependencyStatus` (Tasks 3, 4, 8, 9 — unchanged; views below mirror them so core types need no serde derives).
- Produces (`ipc::proto`, all `#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]`):
```rust
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {                       // window/second-instance → daemon
  Show,                                    // second launch: open or activate the window; daemon then closes the connection
  Attach { pid: u32, version: String },    // first line of a --window process (version = CARGO_PKG_VERSION)
  Command { id: u64, cmd: Command },
  Detach { memory: WindowMemory },         // last line before the window process exits on close
}
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Command {
  ApplyPath { path: String }, Shuffle, Cycle { direction: i64 }, Refresh,
  UpdateSettings { patch: SettingsPatchView }, SetWallpaperDir { path: String },
  CheckUpdates, RestartToUpdate,
}
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DaemonMsg {                       // daemon → window
  Welcome { snapshot: AppSnapshot, memory: Option<WindowMemory> },  // reply to Attach; snapshot.library is Some
  Snapshot { snapshot: AppSnapshot },      // pushed when state changed; library is Some only if library_rev changed
  ThumbReady { path: String, thumb: String },
  Reply { id: u64, error: Option<String> }, // None = success; Some(msg) feeds the window's error toast
  Activate,                                // bring the window to front
  Reject { reason: String },               // attach refused (another window, version mismatch); window exits 0
}
pub struct AppSnapshot {
  pub config: ConfigView, pub library_rev: u64, pub library: Option<Vec<ItemView>>,
  pub current: Option<CurrentView>, pub folder_total_size: u64, pub deps: DepsView,
  pub updater: UpdaterView, pub next_run_at: Option<i64> /* Some iff the timer is armed */,
  pub is_applying: bool, pub last_error: Option<String>,
}
pub struct ConfigView { pub wallpaper_dir: String, pub auto_rotate: bool, pub interval_minutes: i64,
  pub rotation_mode: String /* RotationMode::as_str */, pub avoid_immediate_repeats: bool, pub autostart: bool,
  pub sort_mode: String /* SortMode::as_str */, pub last_applied_at: Option<f64> }
pub struct ItemView { pub name: String, pub path: String, pub size: u64, pub modified_at: f64, pub thumb: Option<String> }
pub struct CurrentView { pub name: String, pub path: String, pub size: Option<u64>, pub thumb: Option<String> }
pub struct DepsView { pub ready: bool, pub message: String }
pub struct UpdaterView { pub is_supported: bool, pub status: String, pub error: Option<String>,
  pub progress_percent: Option<f64>, pub update_available: bool, pub update_downloaded: bool }   // Default: all false/empty/None
pub struct SettingsPatchView { pub auto_rotate: Option<bool>, pub interval_minutes: Option<i64>, pub rotation_mode: Option<String>,
  pub sort_mode: Option<String>, pub avoid_immediate_repeats: Option<bool>, pub autostart: Option<bool> }
pub struct WindowMemory { pub bounds: Option<BoundsView>, pub maximized: bool, pub search: String, pub scroll_y: f32 }  // Default
pub struct BoundsView { pub x: f32, pub y: f32, pub width: f32, pub height: f32 }
```
  Conversions: `From<&Config> for ConfigView`, `From<&WallpaperItem> for ItemView`, `From<ItemView> for WallpaperItem`, `From<&CurrentRecord> for CurrentView`, `From<CurrentView> for CurrentRecord`, `From<&DependencyStatus> for DepsView`, `From<&SettingsPatch> for SettingsPatchView`, `SettingsPatchView::into_patch(self) -> SettingsPatch` (unknown mode strings → `None`). Paths cross as `to_string_lossy()` strings (a non-UTF-8 file name then fails apply with `Wallpaper file no longer exists`).
- Produces (`ipc::framing`): `pub const MAX_LINE: usize = 16 * 1024 * 1024;` `pub fn write_msg<W: Write, T: Serialize>(w: &mut W, msg: &T) -> io::Result<()>` (compact JSON, `\n`, flush); `pub struct LineReader<R: Read>`; `LineReader::new(r: R) -> Self`; `pub fn next<T: DeserializeOwned>(&mut self) -> io::Result<Option<T>>` (`Ok(None)` on EOF at a line boundary; `UnexpectedEof` for a partial last line; `InvalidData` for bad JSON or a line longer than `MAX_LINE`, read through `BufRead::take` so it never buffers more).
- Produces (`ipc::instance`): `pub fn runtime_dir() -> PathBuf` (`$XDG_RUNTIME_DIR`, else `std::env::temp_dir()`); `pub fn socket_path(runtime_dir: &Path, config_dir: &Path) -> PathBuf` = `runtime_dir/wallpaper-shuffler-<first 12 hex of sha1(config_dir)>.sock` (one instance per HOME, like Electron's per-userData lock; isolated test HOMEs don't collide with the owner's app); `pub enum Instance { Primary(UnixListener), Forwarded }`; `pub fn acquire(path: &Path) -> io::Result<Instance>`; `pub fn connect(path: &Path) -> io::Result<UnixStream>`.

- [ ] **Step 1: Write failing tests.**
```rust
#[test] fn json_shape_is_pinned() {
    use serde_json::to_string;
    assert_eq!(to_string(&ClientMsg::Show).unwrap(), r#"{"type":"show"}"#);
    assert_eq!(to_string(&ClientMsg::Command { id: 7, cmd: Command::Cycle { direction: -1 } }).unwrap(),
               r#"{"type":"command","id":7,"cmd":{"kind":"cycle","direction":-1}}"#);
    assert_eq!(to_string(&ClientMsg::Command { id: 8, cmd: Command::Shuffle }).unwrap(),
               r#"{"type":"command","id":8,"cmd":{"kind":"shuffle"}}"#);
    assert_eq!(to_string(&DaemonMsg::Reply { id: 7, error: None }).unwrap(), r#"{"type":"reply","id":7,"error":null}"#);
    assert_eq!(to_string(&DaemonMsg::Activate).unwrap(), r#"{"type":"activate"}"#);
}
```
  - `client_msgs_round_trip`: every `ClientMsg` variant (Attach with pid 42; `UpdateSettings` with all six fields set; Detach with bounds `{10,20,1380,920}`, `maximized: true`, search `"Été 🌅"`, `scroll_y: 512.5`) → `to_string` → `from_str` == original.
  - `daemon_msgs_round_trip`: `Welcome` with a 3-item library and `memory: None`; `Snapshot` with `library: None`; `ThumbReady`; `Reject { reason: "window already open" }`.
  - `views_convert_from_core`: `ConfigView::from(&normalize(&json!({}), dir, cwd))` has `rotation_mode == "shuffle"`, `sort_mode == "name-asc"`, `interval_minutes == 30`; `ItemView` → `WallpaperItem` → `ItemView` is identity; `SettingsPatchView { rotation_mode: Some("bogus".into()), ..Default::default() }.into_patch().rotation_mode == None`; `Some("sequential")` → `Some(RotationMode::Sequential)`.
  - `framing_reads_lines_and_eof`: two messages written with `write_msg` into a `Vec<u8>` → `LineReader` yields both, then `Ok(None)`; bytes `{"type":"show"}` without `\n` → `Err` kind `UnexpectedEof`.
  - `framing_rejects_bad_json_and_oversize`: `b"{nope}\n"` → `InvalidData`; `{"type":"bogus"}\n` → `InvalidData`; a line of `MAX_LINE + 1` bytes → `InvalidData`.
  - `socket_path_per_home`: two config dirs → different paths, same dir → same path, file name starts `wallpaper-shuffler-` and ends `.sock`.
  - `second_instance_forwards_show`: in a temp runtime dir, `acquire` → `Primary`, second `acquire` → `Forwarded`; the listener accepts and `LineReader` reads `ClientMsg::Show`.
  - `stale_socket_becomes_primary`: bind a listener and drop it (file left behind) → `acquire` → `Primary`.

- [ ] **Step 2: Run to fail.** `nice -n 19 taskset -c 0-3 cargo test --lib ipc::` — FAIL.

- [ ] **Step 3: Implement.** `acquire`: try `connect` → on success `write_msg(ClientMsg::Show)` → `Forwarded`. On `ConnectionRefused`/`NotFound`: `bind`; on `AddrInUse` remove the file and `bind` once more (stale socket); set mode 0600. Do not remove before the first bind attempt (two racing launches would delete each other's socket).

- [ ] **Step 4: Run tests.** PASS; clippy clean.

- [ ] **Step 5: Commit** `git commit -m "feat(ipc): JSON-lines protocol, snapshot views and per-HOME instance socket"`.

---

### Task 10b: Daemon runtime (no GPUI)

Executor: **std threads + `std::sync::mpsc`** — no async runtime and no new dependency. The daemon logic is a sans-IO state machine (`DaemonState::handle(event) -> Vec<Effect>`); a thin shell (`daemon::run`) owns sockets, threads and the clock, and blocks on `rx.recv_timeout(next_deadline − now)`. ksni (blocking API; its own thread) and zbus blocking connections (their own async-io executor thread, already in Task 2's features) feed the same channel. `async-channel` stays for the window side.

**Files:** Create `src/daemon/{mod,state,window_slot,run,workers,updater}.rs`, `src/test_support.rs`; modify `src/main.rs`, `src/lib.rs`, `src/core/mod.rs` (tests only), `.github/workflows/ci.yml`.

**Interfaces:**
- Consumes: `Core` and its methods, `ApplyJob`, `ApplyDone`, `run_apply`, `Desktop`, `PlasmaDesktop`, `NOT_READY_MESSAGE`, `generate_thumbnail`, `thumbnail_path`, all of `ipc`.
- Produces (`daemon::window_slot`, pure):
```rust
pub type ConnId = u64;
pub const SPAWN_TIMEOUT_MS: i64 = 10_000;
pub enum WindowSlot { Empty, Spawning { pid: u32, since_ms: i64 }, Attached { conn: ConnId, pid: u32 } }
pub enum ShowAction { Spawn, Activate(ConnId), Ignore }
pub enum AttachAction { Accept, Reject(&'static str) }   // "window already open" | "version mismatch"
impl WindowSlot {
  pub fn on_show(&self, now: i64) -> ShowAction;          // Empty or Spawning older than SPAWN_TIMEOUT_MS → Spawn; Spawning → Ignore; Attached → Activate
  pub fn on_spawned(&mut self, pid: u32, now: i64);       // → Spawning
  pub fn on_attach(&mut self, conn: ConnId, pid: u32, version_ok: bool) -> AttachAction; // Attached → Reject; !version_ok → Reject; else Attached
  pub fn on_closed(&mut self, conn: ConnId) -> bool;      // true (and → Empty) iff conn is the attached window
  pub fn on_process_exit(&mut self, pid: u32);            // Spawning{pid} → Empty (crashed before attaching)
}
```
- Produces (`daemon::state`, sans-IO):
```rust
pub enum TrayCommand { Show, ShuffleNow, ToggleRotation, SetAutostart(bool), Quit }   // menu wiring in Task 16
pub enum UpdaterEvent { Checking, UpToDate, Found, Progress(f64), Downloaded(PathBuf), Error(String) } // real source in Task 17
pub enum DaemonEvent {
  Client { conn: ConnId, msg: ClientMsg }, ConnClosed { conn: ConnId },
  Tray(TrayCommand), Deps(DependencyStatus), ApplyFinished(Result<ApplyDone, String>),
  ThumbDone { gen: u64, source: PathBuf, thumb: PathBuf }, Updater(UpdaterEvent),
  WindowSpawned { pid: u32 }, WindowSpawnFailed(String), WindowExited { pid: u32 }, Tick,
}
pub enum Effect {
  Send { conn: ConnId, msg: DaemonMsg }, Close { conn: ConnId }, SpawnWindow,
  RunApply(ApplyJob), CheckDeps, QueueThumbs { gen: u64, jobs: Vec<(PathBuf /*source*/, PathBuf /*dest*/)> }, CancelThumbs,
  StartUpdateCheck, InstallUpdate(PathBuf), RefreshTray(TrayState), ReconcileAutostart(bool), ShowTrayHint, MallocTrim, Exit,
}
pub struct TrayState { pub auto_rotate: bool, pub autostart: bool }
pub struct StartOptions { pub hidden: bool, pub fake_updates: bool, pub updates_supported: bool, pub has_tray: bool }
pub enum ApplyOrigin { Command { conn: ConnId, id: u64 }, Tray, Timer, Startup }
pub const PLASMA_POLL_MS: i64 = 2_000;
pub const UPDATE_CHECK_DELAY_MS: i64 = 3_000;
pub struct DaemonState { pub core: Core, pub slot: WindowSlot, pub memory: Option<WindowMemory>, pub updater: UpdaterView, /* private: library_rev, pushed_rev, last_pushed: Option<AppSnapshot>, in_flight: Option<ApplyOrigin>, startup_done, plasma_poll_at, update_check_at, fake_update_started_at, thumb_gen, detached: bool, opts */ }
impl DaemonState {
  pub fn new(core: Core, opts: StartOptions, now: i64) -> (DaemonState, Vec<Effect>); // [CheckDeps, ReconcileAutostart(cfg.autostart), RefreshTray, SpawnWindow unless hidden]; arm_timer(now,false); schedules update check at now+3000 if supported
  pub fn handle(&mut self, ev: DaemonEvent, now: i64, rng: &mut dyn FnMut(usize) -> usize) -> Vec<Effect>;
  pub fn next_deadline(&self) -> Option<i64>;  // min(next_run_at, plasma_poll_at, update_check_at, next fake-update step, spawn timeout)
  pub fn snapshot(&self, include_library: bool) -> AppSnapshot;
}
// Pure rules kept from the previous revision (same tests):
pub enum PollOutcome { KeepWaiting, RunStartup }
pub fn on_plasma_poll(core: &mut Core, status: DependencyStatus, startup_done: &mut bool) -> PollOutcome; // stores status; RunStartup exactly once
pub enum FireOutcome { Skip, Rotate }
pub fn on_timer_fire(core: &Core) -> FireOutcome;            // Skip while is_applying (main.js:697)
pub fn after_rotation(core: &mut Core, result: Result<(), String>, now: i64) -> Option<i64>; // sets last_error on Err, always re-arms with force_full
```
- Produces (`daemon::updater`): `pub fn fake_view(elapsed_ms: i64) -> UpdaterView` and `pub const FAKE_STEPS_MS: [i64; 5] = [900, 1600, 2200, 2800, 3400];` `pub fn apply_updater_event(view: &mut UpdaterView, ev: &UpdaterEvent)` (Task 17 adds its tests and real source).
- Produces (`daemon::run`): `pub fn run(listener: UnixListener, core: Core, opts: StartOptions) -> !`.
- Produces (`test_support`, `#[cfg(test)] pub(crate)`): `FakeDesktop { ready: bool, fail: Option<String>, calls: Mutex<Vec<(String, String)>> }` implementing `Desktop`, and `fn temp_home_with_library(n: usize) -> (tempfile::TempDir, Paths)` (tiny PNGs in the default wallpaper dir). **Extra from Core (B needs it):** move Task 9's `FakeDesktop` and fixture helper here unchanged and point Task 9's tests at them; no Core API changes.

Event handling rules (`handle`), all from `main.js` IPC handlers (`main.js:1190-1262`) and the timer (`main.js:677-713`):
- `Client Show` → `Close{conn}` + `slot.on_show`: `Spawn` → `SpawnWindow`; `Activate(c)` → `Send{c, Activate}`; `Ignore` → nothing.
- `Client Attach` → `on_attach(version == CARGO_PKG_VERSION)`: Accept → `Send Welcome{snapshot(true), memory.clone()}` + `QueueThumbs` (new gen; every library item whose `thumb` is `None`, the current item first, then library order; dest = `thumbnail_path`); Reject(r) → `Send Reject{r}` + `Close`, and `Send Activate` to the attached window.
- `Client Command` from a conn that is not the attached window → `Close{conn}`. Otherwise:
  - `ApplyPath` → `begin_apply(path, User{reason:"manual"})`; `Shuffle` → `shuffle_job`; `Cycle{d}` → `cycle_job(if d < 0 {-1} else {1})`. `Err(e)` → `Send Reply{id, Some(e)}` at once. `Ok(job)` → `RunApply(job)`, `in_flight = Command{conn,id}`; the reply waits for `ApplyFinished`.
  - `Refresh` → `CheckDeps`, `refresh_library`, `arm_timer(now,false)`, reply `None` at once (deps land later as a pushed snapshot).
  - `UpdateSettings{patch}` → `core.update_settings(patch.into_patch())`; `arm_timer(now, outcome.reset_delay)`; `autostart_changed` → `ReconcileAutostart(cfg.autostart)`; `RefreshTray`; reply `None`.
  - `SetWallpaperDir{path}` → `set_wallpaper_dir`, `arm_timer(now,false)`, reply `None`.
  - `CheckUpdates` → fake: restart the fake timeline; real: `StartUpdateCheck` unless downloaded; reply `None`. `RestartToUpdate` → fake: updater = `{status: "Simulated restart complete.", flags cleared}`; real with a downloaded path → `InstallUpdate(path)` (Task 17 runs it then exits); reply `None`.
- `ApplyFinished(r)` → `finish_apply(r)` then by origin: `Command` → `Reply{id, r.err()}`, success → `arm_timer(now,true)`; `Tray` → success → `arm_timer(now,true)`; `Timer` → `after_rotation`; `Startup` → `arm_timer(now,false)`. Always `MallocTrim` and `RefreshTray`.
- `Tick` → if `next_run_at <= now`: `on_timer_fire` → `Rotate` → `rotation_job` → `RunApply` (origin `Timer`; a job error goes through `after_rotation(Err)`); `Skip` → `arm_timer(now,true)`. If `plasma_poll_at <= now` → `CheckDeps`. Update check / fake steps when due. `Spawning` past timeout → `Empty`.
- `Deps(s)` → `on_plasma_poll`; `RunStartup` → `startup_job`: `Some(Ok(job))` → `RunApply` (origin `Startup`); `Some(Err(e))` → `last_error = Some(e)` and `arm_timer(now,false)`; `None` → `arm_timer(now,false)`; not ready → `plasma_poll_at = now + PLASMA_POLL_MS` (never give up).
- `ThumbDone{gen, source, thumb}` with the current gen → set that item's `thumb` in `core.library` (`Arc::make_mut`; does **not** bump `library_rev`) and `Send ThumbReady` to the attached window. Stale gen → ignored.
- `Client Detach{memory}` → store memory, mark detached. `ConnClosed` of the attached window → slot `Empty`, `CancelThumbs`, `MallocTrim`; if detached → `ShowTrayHint` (Task 16 decides once-only); if `!opts.has_tray` → `Exit` (`main.js:835-837`). Closed without Detach (window crashed) → memory unchanged, no hint, daemon keeps running.
- `WindowSpawned{pid}` → `on_spawned`; `WindowSpawnFailed(e)` → `last_error = Some(e)`, slot `Empty`; `WindowExited{pid}` → `on_process_exit`.
- `Tray(..)` handled in Task 16 (until then `Show` → as `Client Show` without a conn; `Quit` → `Exit`).
- End of every `handle`: if a window is attached, `let s = snapshot(false)`; if `s != last_pushed` or `library_rev != pushed_rev` → `Send Snapshot{snapshot(library_rev != pushed_rev)}` and remember both. `library_rev` bumps after `Core::load`, `refresh_library`, `update_settings`, `set_wallpaper_dir`; a bump while attached also emits `QueueThumbs` with a new gen.

Shell (`run`): accept thread → per connection a reader thread (`LineReader<ClientMsg>` → `Client` events, EOF/error → `ConnClosed`) and a writer kept in the shell's `HashMap<ConnId, UnixStream>` (`set_write_timeout(2 s)`; a write error drops that connection and emits `ConnClosed`). One desktop worker thread owns `PlasmaDesktop` and serves `CheckDeps` (→ `Deps`) and `RunApply` (→ `run_apply(job, &desktop, now_ms)` → `ApplyFinished`) in order. One thumbnail worker: FIFO, checks an `AtomicU64` gen before each job, skips existing dests, ignores failures, emits `ThumbDone` on success. `SpawnWindow` → `Command::new(std::env::current_exe()).arg("--window").spawn()` (inherits env; inside an AppImage `current_exe` is in the live mount) → `WindowSpawned{pid}` and a waiter thread → `WindowExited`; spawn error → `WindowSpawnFailed`. `MallocTrim` → `unsafe { libc::malloc_trim(0) }`. `Exit` → remove the socket file, `process::exit(0)`. `WALLPAPER_SHUFFLER_DEBUG_LOG=1` logs events/effects (not snapshots) to stderr.

`main.rs` (this task): `--window` → `window::run()` (Task 11; until then `exit(2)`), `--hidden` → hidden, every other argument ignored (`--no-sandbox`, `%U`, …; `DESKTOPINTEGRATION` ignored). Daemon path: `Paths::from_env()`, `acquire(socket_path(runtime_dir(), &paths.config_dir))` → `Forwarded` → exit 0; `Primary` → `ensure_dirs` → `Core::load(paths, DependencyStatus { ready: false, message: NOT_READY_MESSAGE.into() })` → `daemon::run`. `fake_updates` = `WALLPAPER_SHUFFLER_FAKE_UPDATES` set; `updates_supported` = fake (Task 17 adds AppImage detection); `has_tray` = false (Task 16).

- [ ] **Step 1: Move test support.** Move Task 9's `FakeDesktop` and fixture setup into `src/test_support.rs` and update Task 9's tests to use them. Run `nice -n 19 taskset -c 0-3 cargo test --lib core::` — Expected: PASS (unchanged count).

- [ ] **Step 2: Write failing tests** (`daemon::window_slot`, `daemon::state`, `daemon::updater`; `Core` over `temp_home_with_library(3)`, `FakeDesktop { ready: true, .. }`, `rng = |n| 0`):
  - Kept: `plasma_wait_runs_startup_once_ready` (polls not-ready, not-ready, ready, ready → `KeepWaiting, KeepWaiting, RunStartup, KeepWaiting`; `core.deps.ready` follows the last status), `timer_fire_skips_while_applying`, `timer_fire_reschedules_on_failure` (`after_rotation(Err("boom"))` → `last_error == Some("boom")`, returns `Some(interval_ms)`; `Ok` → `Some(interval_ms)`).
  - `show_spawns_once_then_ignores_until_attach`: `Empty.on_show(0) == Spawn`; after `on_spawned(9, 0)`: `on_show(5_000) == Ignore`, `on_show(10_000) == Spawn`.
  - `show_activates_attached_window`; `second_attach_rejected` (`Reject("window already open")`); `version_mismatch_rejected` (`Reject("version mismatch")`); `spawned_process_exit_before_attach_empties_slot`.
  - `attach_sends_welcome_with_library_and_memory`: Attach → effects start with `Send Welcome` whose `snapshot.library.unwrap().len() == 3` and `memory == None`, then `QueueThumbs` with 3 jobs; after `Detach{M}` + `ConnClosed` and a new Attach → `Welcome.memory == Some(M)`.
  - `apply_command_replies_after_finish`: `Command{5, ApplyPath(lib[1])}` → effects contain `RunApply(job)` and no `Reply`; run `run_apply(job, &fake, 1)` and feed `ApplyFinished` → effects contain `Send Reply{5, None}` and a `Snapshot` with `current.path == lib[1]`, `is_applying == false`, `next_run_at == Some(now + 30*60_000)` (auto_rotate on in the fixture config); `fake.calls.len() == 1`.
  - `apply_command_error_replies_immediately`: `ApplyPath("/nope.png")` → `Reply{id, Some("Wallpaper file no longer exists")}`, no `RunApply`.
  - `busy_daemon_rejects_second_apply`: with an apply in flight, `Shuffle` → `Reply{id, Some("Wallpaper update already in progress")}`.
  - `failed_apply_reply_carries_error`: `FakeDesktop { fail: Some("boom") }` → `Reply{id, Some("boom")}` and the pushed snapshot has `last_error == Some("boom")`.
  - `settings_command_resets_timer_and_reconciles_autostart`: `UpdateSettings{interval_minutes: 45}` → `next_run_at == Some(now + 45*60_000)`; `{autostart: false}` → effects contain `ReconcileAutostart(false)` and `RefreshTray`.
  - `snapshot_pushed_only_on_change`: after attach, two `Tick`s with nothing due → no `Send Snapshot`; `Refresh` → a `Snapshot` with `library: Some(_)`; the next change (e.g. `Deps` not-ready) → `Snapshot` with `library: None`.
  - `commands_from_unattached_conn_are_dropped`: `Command` on a conn that never attached → `Close{conn}` only.
  - `thumbs_only_while_attached`: `ConnClosed` emits `CancelThumbs`; a later `ThumbDone` with the old gen → no `Send`.
  - `detach_then_close_trims_and_hints`: `Detach` then `ConnClosed` → effects contain `MallocTrim` and `ShowTrayHint`.
  - `window_crash_keeps_daemon_running`: `ConnClosed` without `Detach` → no `Exit`, no `ShowTrayHint`, memory unchanged, slot `Empty`; a later `Client Show` → `SpawnWindow`.
  - `fake_update_timeline`: `fake_view(0).status == "Checking for updates..."`; `fake_view(900).status == "Update available."`; `fake_view(1600)` → `"Downloading update..."`, `progress_percent == Some(18.0)`; 2200 → 57; 2800 → 100; `fake_view(3400)` → `"Update ready to install."`, `update_downloaded`.

- [ ] **Step 3: Run to fail.** `nice -n 19 taskset -c 0-3 cargo test --lib daemon::` — FAIL.

- [ ] **Step 4: Implement** `window_slot`, `state`, `updater::fake_view`, `workers`, `run`, `main.rs` as above. Add to `ci.yml` before `cargo test`: `! grep -rnE '\bgpui(_platform)?\b' src/core src/imaging src/plasma.rs src/ipc src/daemon src/update` (fails the build if the daemon side ever uses GPUI).

- [ ] **Step 5: Run tests.** PASS; clippy clean.

- [ ] **Step 6: Smoke run (real Plasma, no window, no tray yet).** Back up the owner's state (`cp -a ~/.config/wallpaper-shuffler /tmp/ws-config-bak; cp -a ~/.cache/wallpaper-shuffler /tmp/ws-cache-bak`). `T=$(mktemp -d)`, 3 wallpapers in `$T/Pictures/Wallpapers/Double Screen/`, `$T/.config/wallpaper-shuffler/config.json` with `autoRotate: true, intervalMinutes: 1`. Run `HOME=$T WALLPAPER_SHUFFLER_DEBUG_LOG=1 nice -n 19 taskset -c 0-3 cargo run --release -- --hidden > $T/daemon.log 2>&1 &`. Expected: the wallpaper changes within 60 s and again a minute later; `$T/.cache/wallpaper-shuffler` holds one `left-*.png`/`right-*.png` pair; a second `HOME=$T cargo run --release` exits 0 and the log shows `Show` → `SpawnWindow` → `WindowExited` (the `--window` stub exits 2) with the daemon still running; `grep -c libvulkan /proc/$PID/maps` → `0`; PSS + SwapPss after 60 s ≤ 30 MB (record). Kill it; restore the owner's wallpaper by re-applying their `active-state.json` outputs (Task 8 Step 5 helper).

- [ ] **Step 7: Commit** `git commit -m "feat(daemon): GPUI-free daemon with rotation timer, Plasma wait, applies and window slot"`. Run cargo-trim.

---

### Task 11: Window process and UI foundation — headless harness, CoreClient, theme, fonts, tracked text, window, titlebar, page scroll

**Files:** Create `scripts/headless/{run.sh,shot.py,fake-plasma.py,mem.sh}`, `src/window/{mod,client,model}.rs`, `src/ui/{mod,theme,text,geometry,scrollbar,titlebar,main_view}.rs`, `assets/logo.png`, `assets/icons/icon_{32,48,64,128,256,512}.png`; modify `src/main.rs` (`--window` → `window::run()`).

**Interfaces:**
- Consumes: `ipc::{proto::*, framing::*, instance::{connect, socket_path, runtime_dir}}`, `core::format::*`, `core::library::filter`.
- Produces (`window::client`, no GPUI):
```rust
pub enum ClientEvent { Msg(DaemonMsg), Closed }
pub enum ClientAction { Apply(DaemonMsg), Activate, Exit(i32) }
pub fn on_client_event(ev: ClientEvent) -> ClientAction;   // Closed → Exit(0); Msg(Reject{..}) → Exit(0); Msg(Activate) → Activate; other Msg → Apply
pub const WELCOME_TIMEOUT: Duration = Duration::from_secs(5);
pub struct CoreClient { /* writer: Mutex<UnixStream>, next_id: AtomicU64 */ }
impl CoreClient {
  pub fn connect(path: &Path) -> io::Result<(CoreClient, AppSnapshot, Option<WindowMemory>, async_channel::Receiver<ClientEvent>)>;
     // sends Attach{pid, version}; waits ≤ WELCOME_TIMEOUT for Welcome (Reject or timeout → Err); then a reader thread forwards ClientEvents, ending with Closed
  pub fn send(&self, msg: &ClientMsg) -> io::Result<()>;
  pub fn next_id(&self) -> u64;
}
```
- Produces (`window::model`, GPUI):
```rust
pub struct ClientModel { pub snap: AppSnapshot /* .library kept None */, pub library: Arc<Vec<WallpaperItem>>, pub current: Option<CurrentRecord>,
  /* private: client: CoreClient, pending: HashMap<u64, async_channel::Sender<Result<(), String>>> */ }
impl ClientModel {
  pub fn command(&mut self, cmd: Command, cx: &mut Context<Self>) -> Task<Result<(), String>>; // send Command{id}, resolve on Reply{id}
  pub fn apply_msg(&mut self, msg: DaemonMsg, cx: &mut Context<Self>);  // Snapshot (swap library when Some), ThumbReady (patch item + current), Reply → cx.notify()
  pub fn detach(&self, memory: WindowMemory);                            // blocking write of Detach
}
pub fn run() -> ExitCode;   // the --window entry point
pub fn open_main_window(cx: &mut App, model: Entity<ClientModel>, memory: &WindowMemory);
```
  A pending command whose connection drops resolves `Err("Lost connection to Wallpaper Shuffler")` (the window exits right after anyway).
- Produces (UI, unchanged from the previous revision): `ui::theme` constants (`gpui::Rgba`/`Hsla`): `BG_BASE #000000`, `SURFACE #0a0a0a`, `SURFACE_STRONG #141414`, `SURFACE_HOVER #1f1f1f`, `BORDER rgba(255,255,255,0.1)`, `BORDER_STRONG rgba(255,255,255,0.2)`, `TEXT_MAIN #ededed`, `TEXT_MUTED #a1a1aa`, `TEXT_FAINT #71717a`, `ACCENT #4338ca`, `ACCENT_LIGHT #6366f1`, `ACCENT_TEXT #ffffff`, `DANGER #ef4444`, `DANGER_BG rgba(239,68,68,0.1)`, `SUCCESS #10b981`, `SUCCESS_BG rgba(16,185,129,0.1)`; `pub const REM: f32 = 16.0; pub fn rem(x: f32) -> Pixels`; `pub fn ui_font() -> gpui::Font` (family + `FontFallbacks`).
  - `ui::text::tracked(text: impl Into<SharedString>, size: Pixels, weight: FontWeight, color: Hsla, tracking_em: f32) -> impl IntoElement` — GPUI 0.3 has no letter-spacing: shape each grapheme separately (`window.text_system().shape_line`) inside a `canvas` and advance by glyph width + `tracking_em * size`.
  - `ui::geometry`: `pub fn shell_padding_x(window_w: f32) -> f32` (`clamp(16, 0.028*w, 40)`), `pub fn grid_geometry(content_w: f32) -> GridGeometry { cols, card_w, row_h }`, `pub fn visible_rows(grid_top_in_viewport: f32, viewport_h: f32, row_h: f32, gap: f32, total_rows: usize, overscan: usize) -> Range<usize>`.
  - `ui::scrollbar::page_scrollbar(handle: &ScrollHandle) -> impl IntoElement`.
  - `ui::main_view::MainView` (`Render`, holds `Entity<ClientModel>`), composing titlebar + scrolled `app-shell`; later tasks add children.
  - `ui::titlebar::pill(u: &UpdaterView) -> (SharedString, SharedString, PillClass)`.

- [ ] **Step 1: Headless harness** (dev-only, committed). Pinned behaviour (see Global Constraints):
  - `scripts/headless/run.sh <name> [--x11] [--plasma] <script.sh>`: `WS_OUT=${WS_OUT:-/tmp/ws-headless/<name>}`; runs `timeout -k 5 ${HEADLESS_TIMEOUT:-600} setsid dbus-run-session -- <inner>` with stdout/stderr to `$WS_OUT/session.log`. Inner: `kwin_wayland --virtual --no-lockscreen --socket=ws-<name> --width 1380 --height 920` (log `$WS_OUT/kwin.log`), wait until `$XDG_RUNTIME_DIR/ws-<name>` exists (≤ 10 s); `--plasma` → start `fake-plasma.py` and wait for its bus names; `--x11` → `Xwayland :<n> -fullscreen -geometry 1380x920` (first free `n` from 90) with `WAYLAND_DISPLAY=ws-<name>`, export `DISPLAY=:<n>`, otherwise `unset DISPLAY`; export `WAYLAND_DISPLAY=ws-<name> WS_OUT WS_SHOT=<abs path of shot.py>`; run `<script.sh>` (its output to `$WS_OUT/script.log`); on exit kill Xwayland, fake-plasma and kwin (TERM, then KILL after 2 s).
  - `scripts/headless/shot.py <out.png>` (`/usr/bin/python3 -I`, host `dbus` + `PIL`): `org.kde.KWin /org/kde/KWin/ScreenShot2 org.kde.KWin.ScreenShot2.CaptureWorkspace({"native-resolution": True}, <pipe write fd>)`, read the pipe to EOF, decode raw by the reply's `format` (QImage enum: 4/5/6 → raw mode `"BGRX"`/`"BGRA"`/`"BGRA"`; 16/17/18 → `"RGBX"`/`"RGBA"`/`"RGBA"`) with `width`/`height`/`stride`, save PNG. The output is 1380×920 and equals the Xwayland root in `--x11` mode.
  - `scripts/headless/fake-plasma.py`: owns `org.kde.plasmashell` with `/PlasmaShell` `org.kde.PlasmaShell.evaluateScript(s) -> s` (returns `"2"` for `print(desktops().length)`, `""` otherwise; appends each script to `$WS_OUT/plasma-scripts.log`), and `org.kde.StatusNotifierWatcher` at `/StatusNotifierWatcher` (`RegisterStatusNotifierItem(s)`, `RegisterStatusNotifierHost(s)`, properties `RegisteredStatusNotifierItems as`, `IsStatusNotifierHostRegistered b = true`, `ProtocolVersion i = 0`) so trays register on the private bus and Rust deps read "ready".
  - `scripts/headless/mem.sh <pid>...`: prints per-pid and summed PSS + SwapPss in kB (`awk '/^(Pss|SwapPss):/{s+=$2} END{print s}' /proc/$p/smaps_rollup`).
  - Check: `scripts/headless/run.sh selftest --x11 <script>` where the script starts `xmessage -center hello`, runs `shot.py $WS_OUT/a.png`, clicks the `okay` button with `xdotool`, and asserts xmessage exited. Expected: `a.png` is 1380×920 and shows the dialog; xmessage exits.

- [ ] **Step 2: Pin the rendered font** (headless). Inside `run.sh font --x11`, launch an isolated v2.2.0: `HOME=$T ~/AppImages/wallpaper_shuffler.appimage --ozone-platform=x11 --remote-debugging-port=<free port chosen at runtime; never 9333 (owner Discord)>`. Use CDP (`chrome-devtools-cli` skill or `curl http://127.0.0.1:9333/json` + websocket) `CSS.getPlatformFontsForNode` on `h1`, `.titlebar-title`, `.button`. Record the family (fontconfig resolves `Segoe UI` → Adwaita Sans, `Helvetica/Arial` → Liberation Sans, `Inter/Roboto/sans-serif` → Noto Sans, so the spec's "Noto Sans" must be confirmed). `ui_font()` = that family first, then the CSS list `-apple-system, BlinkMacSystemFont, Inter, Segoe UI, Roboto, Helvetica, Arial, sans-serif` as fallbacks. No bundled fonts.

- [ ] **Step 3: Write failing tests.**
  - `window_exits_when_socket_closes`: `on_client_event(ClientEvent::Closed) == Exit(0)`; `Msg(Reject{..})` → `Exit(0)`; `Msg(Activate)` → `Activate`; `Msg(Snapshot{..})` → `Apply(_)`.
  - `client_connect_round_trip`: a fake daemon thread on a temp socket reads `Attach{pid: std::process::id(), version: "3.0.0"}`, writes `Welcome` (2-item library, `memory: Some(m)`), then `Reply{1, None}`, then drops the stream; `CoreClient::connect` returns that snapshot and `Some(m)`; the receiver yields `Msg(Reply{1, None})` then `Closed` within 1 s.
  - `connect_rejected_errors`: fake daemon answers `Reject{"window already open"}` → `connect` is `Err`.
  - `ui::geometry`: `shell_padding`: 1380 → 38.64; 1080 → 30.24; 2000 → 40; 400 → 16. `grid_cols_auto_fill_minmax_200`: content 963 → 4 cols, `card_w == (963 - 3*16)/4`; 431 → 2 cols; 199 → 1 col (`cols = max(1, floor((W+16)/216))`). `row_height`: `row_h == 2 (borders) + card_inner_w*9/16 + 10 + 13.6*1.5 + 2 + 12*1.5 + 10` where `card_inner_w = card_w - 2`. `visible_rows_only_covers_viewport`: grid top at −1000 px, viewport 800, row_h 200, gap 16, 100 rows, overscan 1 → `3..9`; grid below viewport → empty range.
  - `pill_states` (mapping below).

- [ ] **Step 4: Run to fail; implement `window::client`, geometry and `pill`; run to pass.** `nice -n 19 taskset -c 0-3 cargo test --lib window:: ui::`.

- [ ] **Step 5: Icons.** `cp public/imgs/logo.png assets/logo.png`; square the 508×492 logo with transparent padding: `for s in 32 48 64 128 256 512; do magick assets/logo.png -background none -gravity center -extent 512x512 -resize ${s}x${s} assets/icons/icon_$s.png; done` (dev-machine only; ImageMagick is not a runtime dependency).

- [ ] **Step 6: Window process + titlebar.** `window::run`: `CoreClient::connect(socket_path(runtime_dir(), &Paths::from_env().config_dir))` (failure → stderr `wallpaper-shuffler: no running instance` and exit 1); then `gpui_platform::application().with_quit_mode(QuitMode::Explicit).run(|cx| …)`: create `Entity<ClientModel>`, `open_main_window`, and a `cx.spawn` loop draining the receiver through `on_client_event`: `Apply` → `model.apply_msg`, `Activate` → `window.activate_window()`, `Exit` → `cx.quit()`. Close (titlebar ✕ or WM close via `on_window_should_close` → true): build `WindowMemory` (bounds from `window.window_bounds()`, maximized, search text, `scroll_handle.offset().y` — the last two filled in by Task 14), `model.detach(memory)`, then `cx.quit()`; the process exits and its GPU memory goes with it.
  `open_main_window`: `WindowOptions { window_bounds: memory.bounds or Bounds::centered(None, size(px(1380.), px(920.)), cx) (Maximized if memory.maximized), titlebar: Some(TitlebarOptions { title: Some("Wallpaper Shuffler".into()), appears_transparent: true, traffic_light_position: None }), window_decorations: Some(WindowDecorations::Client), window_min_size: Some(size(px(1080.), px(760.))), app_id: Some("wallpaper-shuffler".into()), icon: <icon_128 as Arc<RgbaImage>> (X11 only), ..Default::default() }`. Root background `#000000` (the CSS body; Electron's `backgroundColor: #07111a` only shows before first paint). Resize bands and drag handling copied from `sai-rs/crates/app/src/titlebar.rs` (`draggable`: left mouse down → `start_window_move()`, double click → `zoom_window()`; no right-click menu; `resize_edges` 5 px).
  Titlebar values (`style.css:63-301`, `index.html:14-38`):
  - Bar: height 48 content + 1 px bottom border `BORDER`; padding `0 12 0 16`; background rgba(0,0,0,0.9) over black (= `#000000`). The CSS `backdrop-filter: blur(6px)` (the spec's "2 uses" are the prefixed and unprefixed lines of this one rule) blurs nothing: the bar sits outside the scrolling `.app-shell`, so only the black body is behind it. No blur work needed; note this in the PR.
  - Drag region = brand + meta (flex 1), min-height 48; pill and buttons excluded.
  - Brand (gap 8): mark 8×8 circle `TEXT_MAIN` with shadow `0 0 8px rgba(255,255,255,0.5)`; title `WALLPAPER SHUFFLER` via `tracked(.., 12px, 500, TEXT_MUTED, 0.05)`, ellipsis.
  - Meta (margin-left 16, gap 12): version `v3.0.0` via `tracked(.., 11.52px, 600, TEXT_MAIN at 0.9 opacity, 0.04)`; update pill (below).
  - Pill: min-height 24, padding `0 10`, border 1 `BORDER`, radius 999, bg rgba(255,255,255,0.04), text `TEXT_MUTED` 10.88px weight 600, max-width 220 ellipsis, pointer cursor. Hover: text `TEXT_MAIN`, border `BORDER_STRONG`, bg rgba(255,255,255,0.08) (also while disabled, as Chromium applies `:hover` to disabled buttons). `is-checking`: text `TEXT_MAIN`. `is-ready`: text `#fff`, bg rgba(67,56,202,0.9), border rgba(99,102,241,0.8). `is-error`: text `#fecaca`, bg rgba(127,29,29,0.55), border rgba(239,68,68,0.5). Tooltip = the `title` text (Task 12's tooltip).
  - Pill state → (label, tooltip, class) from `model.snap.updater` via `pill` (`renderer.js:273-315`, test `pill_states`): unsupported → `"Updates unavailable"`, `"Install a packaged build to check GitHub releases."`, disabled; downloaded → `"Restart to update"`, `"Restart and install the downloaded update"`, Ready; error → `"Update error"`, the error, Error; progress → `"{p}%"`, `"{p}% downloaded"` (p = round, clamp 0..100); status `"App is up to date."` → `"Up to date"`, `"You are already on the latest published release"`; `"Checking for updates..."` → `"Checking..."`, `"Checking for updates"`, Checking; `"Update available."` → `"Downloading..."`, `"Downloading update"`; else `"Check updates"`, `"Check GitHub releases published by build:github"`. Pill click: downloaded → `Command::RestartToUpdate`, else `Command::CheckUpdates`.
  - `UpdaterView` is `ipc::proto::UpdaterView` (Task 10a). The fake update flow (`WALLPAPER_SHUFFLER_FAKE_UPDATES=1`, `main.js:116-173`) runs in the daemon (`daemon::updater::fake_view`, Task 10b): supported; on check: status `"Checking for updates..."`; +900 ms `"Update available."`; +1600/+2200/+2800 ms `"Downloading update..."` with 18/57/100 %; +3400 ms `"Update ready to install."` downloaded. Restart in fake mode → status `"Simulated restart complete."`, flags cleared. The automatic check runs 3000 ms after daemon start when supported.
  - Buttons (gap 4): 32×32, radius 6, `TEXT_MUTED`; hover bg `SURFACE_STRONG`, text `TEXT_MAIN`; close hover bg `DANGER`, text `#fff`. Icons in a 10×10 box drawn with `canvas` + `PathBuilder::stroke(px(1.))` in `currentColor`: minimize = horizontal line, full width, 1 px tall, bottom edge 2 px above the box bottom; maximize = 8×8 square outline inset 1 px (same glyph when maximized); close = two 12 px lines through the box centre at ±45°. Actions: `minimize_window()`, `zoom_window()`, close = the close path above.
  - `.app-shell`: one vertical scroll container (`overflow_y_scroll`, `ScrollHandle`), padding `24px shell_padding_x(window_w)`; custom scrollbar 8 px wide, track transparent, thumb rgba(255,255,255,0.15) radius 4, hover 0.25; when content overflows the scrollbar takes 8 px of layout width (Chromium classic scrollbar). Default text: `ui_font()`, line-height 1.5, colour `TEXT_MAIN`.

- [ ] **Step 7: Headless run.** Script for `run.sh shell --plasma` (Wayland) and again with `--x11`: `HOME=$T WALLPAPER_SHUFFLER_FAKE_UPDATES=1 ./target/release/wallpaper-shuffler > $WS_OUT/daemon.log 2>&1 &` (daemon spawns the window); `shot.py` at +2 s, +3.3 s, +4.0 s, +5.3 s, +6.5 s. Expected (view the PNGs): titlebar and empty shell; pill walks `Check updates` → `Checking...` → `Downloading...` → `57%` → `Restart to update`. In `--x11`: `xdotool` click on the ✕ (window x 1380−12−16, y 24) → the window process exits, the daemon keeps running (`kill -0`), and a second `HOME=$T wallpaper-shuffler` spawns a new window. `kill -9` the daemon while a window is up → the window process exits within 1 s. Drag/maximize/resize/minimize need a WM and go to Task 20 Step 4.

- [ ] **Step 8: Commit** `git commit -m "feat(window): --window process with CoreClient, window shell, titlebar and headless harness"`. Run cargo-trim.

---

### Task 12: Buttons, switch, tooltip; hero and status

**Files:** Create `src/ui/controls/{mod,button,switch,tooltip}.rs`, `src/ui/hero.rs`; modify `src/ui/main_view.rs`.

**Interfaces:**
- Consumes: `ClientModel::command`, `Command`.
- Produces:
  - `pub enum ButtonKind { Primary, Secondary, Ghost, GhostBordered }`; `pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, kind: ButtonKind, disabled: bool) -> Stateful<Div>`.
  - `pub fn switch(id: impl Into<ElementId>, checked: bool, on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static) -> impl IntoElement`.
  - `pub fn with_tooltip(el: Stateful<Div>, text: SharedString) -> Stateful<Div>` (sai-rs `crates/ui/src/tooltip.rs` as the base; colours/size matched to the Electron tooltip screenshot from Task 15 Step 1).
  - `pub enum StatusKind { Success, Error }`; `pub struct StatusModel { .. }` with `pub fn show(&mut self, msg: SharedString, kind: StatusKind, now_ms: i64)`, `pub fn visible(&self, now_ms: i64) -> Option<(&SharedString, StatusKind)>` (hidden from `shown_at + 4200`; a new `show` restarts the window). `MainView` owns one and schedules a repaint at the hide time.
  - `MainView::busy: bool` (renderer `setBusy`).

- [ ] **Step 1: Write failing test** `status_hides_after_4200ms`: show at 0 → visible at 4199, hidden at 4200; show at 0 and again at 3000 → visible at 7199, hidden at 7200; the second message replaces the first.

- [ ] **Step 2: Run to fail; implement; run to pass.** `nice -n 19 taskset -c 0-3 cargo test --lib ui::`.

- [ ] **Step 3: Build the controls and sections** (`style.css:390-471, 590-625`; `index.html:40-56`):
  - Button base: border 1 transparent, radius 6, padding `8px 16px`, 14px weight 500, line-height 21 (outer height 39), centred text, nowrap, pointer. Disabled: opacity 0.5, no hover, no clicks, default cursor.
  - Primary: bg `ACCENT`, text `#fff`, shadow `0 0 12px rgba(67,56,202,0.4)`; hover bg `ACCENT_LIGHT`, shadow `0 0 20px rgba(99,102,241,0.6)`.
  - Secondary: bg `SURFACE_STRONG`, text `TEXT_MAIN`, border `BORDER`; hover bg `SURFACE_HOVER`, border `BORDER_STRONG`.
  - Ghost: transparent, `TEXT_MUTED`; hover text `TEXT_MAIN`, bg rgba(255,255,255,0.05). GhostBordered = Ghost with border `BORDER` (`.nav-actions .button`).
  - Switch (`input[type=checkbox]`): 36×20 outer, radius 20, bg `SURFACE_STRONG`, border 1 `BORDER_STRONG`; knob 14×14 circle at (3,3) from the outer edge, `TEXT_MUTED`. Checked: bg+border `ACCENT`, shadow `0 0 12px rgba(67,56,202,0.5)`, knob moved +16 px, colour `#000`. Animate knob position and colours over 200 ms `cubic-bezier(0.4,0,0.2,1)` with `with_animation` keyed on `checked`. Pointer cursor; clicking the whole `.toggle-row` label toggles it.
  - Hero: row, space-between, centre-aligned, gap 16; padding-bottom 32, margin-bottom 32, bottom border 1 `BORDER`. Eyebrow `DESKTOP WALLPAPER CONTROL CENTER` = `tracked(12px, 500, TEXT_MUTED, 0.05)`, margin-bottom 4. H1 `Wallpaper Shuffler` 32px weight 600 line-height 1.2, letter-spacing −0.02em (`tracked` with −0.02), `TEXT_MAIN`. Actions shell margin-top 8; actions gap 8: `Choose Folder` (Secondary), `Refresh Library` (Ghost), `Shuffle Now` (Primary; label `Shuffling...` while the shuffle is busy).
  - Status (between hero and layout): margin-bottom 24, padding `12px 16px`, radius 6, 14px; success/info: text `SUCCESS`, bg `SUCCESS_BG`, border 1 `SUCCESS`; error: `DANGER`/`DANGER_BG`/`DANGER`.
  - Wiring (renderer `syncState` flows; state comes from `ClientModel`, actions go out as `Command`s and resolve on the daemon's `Reply`): Choose Folder → portal **in the window process** (ashpd `SelectedFiles::open_file().title("Choose Wallpaper Folder").directory(true).current_folder(&snap.config.wallpaper_dir)?.send().await?.response()`; first URI → path; cancel → no message, no command) then `Command::SetWallpaperDir{path}` → `"Wallpaper folder updated."`; Refresh → `Command::Refresh` → `"Library refreshed."`; Shuffle → `Command::Shuffle` → `"Wallpaper shuffled."`; `Reply.error` → its message (fallback `"Unexpected failure"`) as error status. Busy disables Choose Folder, Refresh, Shuffle, Previous, Next while any command sent from this window is awaiting its reply. On window open the view starts busy and sends `Command::Refresh` (renderer `DOMContentLoaded` → `getAppState`); busy clears on its reply.

- [ ] **Step 4: Compare headlessly.** In one `run.sh hero --x11 --plasma` session, run v2.2.0 (`HOME=$T1 … --ozone-platform=x11`) and capture `shot.py`, quit it, then run Rust (`HOME=$T2`, same 24-image fixtures) and capture. View both PNGs; hero and status (trigger with a `Refresh Library` click via `xdotool`) must match.

- [ ] **Step 5: Commit** `git commit -m "feat(ui): buttons, switch, hero actions and status toast"`.

---

### Task 13: Sidebar — current wallpaper, rotation rules, library panel; slider, number input, select

**Files:** Create `src/ui/controls/{slider,text_input,number_input,select}.rs`, `src/ui/sidebar.rs`; modify `src/ui/main_view.rs`.

**Interfaces:**
- Consumes: `ClientModel` (`snap.config`, `snap.next_run_at`, `snap.deps`, `snap.folder_total_size`, `current`, `library`), `Command::{Cycle, UpdateSettings}`, `SettingsPatchView`.
- Produces:
  - `ui::controls::text_input::TextInput` — copied from `sai-rs/crates/ui/src/text_input.rs` (keep single-line, IME, selection, clipboard, undo; drop multiline/max_lines; replace `sai_theme::Theme` with `ui::theme`: caret `TEXT_MAIN`, selection `ACCENT` at 0.4 alpha, placeholder colour from Task 15 Step 1 screenshot). Key bindings registered once at window-process startup via its `key_bindings()`.
  - `pub struct Slider { value: i64, min: i64, max: i64, dragging: bool }` entity emitting `SliderEvent::{Input(i64), Change(i64)}`; `Slider::value_at(x: f32, track_x: f32, track_w: f32) -> i64`.
  - `pub struct NumberInput` (wraps `TextInput`) emitting `NumberEvent::{Input(i64), Change(i64)}`; `pub fn normalize_minutes_input(text: &str) -> i64` = `max(1, parseInt(text) || 1)`.
  - `pub struct Select<T: Copy + PartialEq + 'static> { options: Vec<(T, SharedString)>, value: T, open: bool }` emitting `SelectEvent::Change(T)`.

- [ ] **Step 1: Write failing tests.**
  - `normalize_minutes_input`: `""`→1, `"0"`→1, `"-5"`→1, `"45x"`→45, `"2000"`→2000 (no max clamp at this stage; `normalizeConfig` clamps on save).
  - `slider_value_from_x`: `Slider::value_at(x, track_x, track_w)` maps track ends to 1 and 1440, rounds to step 1, clamps outside.
  - `select_keyboard`: closed select with Down → next option + `Change`; Up at first option → no change.

- [ ] **Step 2: Run to fail; implement; run to pass.**

- [ ] **Step 3: Build the panels** (`index.html:59-146`, `style.css:480-760`; every panel `.surface` has margin-bottom 32; `.panel-heading` margin-bottom 16 with kicker `tracked(12px,500,TEXT_MUTED,0.05)` margin-bottom 4 and h2 16px weight 500 `TEXT_MAIN`):
  - Left column 300 px wide; columns gap 40.
  - **Current** (`CURRENT` / `Active wallpaper`): preview min-height 180, radius 8, padding 16, bg `SURFACE_STRONG`, image `ObjectFit::Cover` centred from `current.thumb` (the daemon queues the current item's thumbnail first on attach, Task 10b; until `ThumbReady` arrives the box stays `SURFACE_STRONG`; never decode the full original), overlay gradient `linear_gradient(0., linear_color_stop(rgba(0,0,0,0.9), 0.), linear_color_stop(rgba(0,0,0,0), 0.7))` over the whole box (none when empty). Text bottom-left, gap 2: name 15.2px weight 500 `#fff`; meta 12.8px rgba(255,255,255,0.7) = `"{format_bytes(size)} • {countdown_note(snap.next_run_at, snap.next_run_at.is_some(), now)}"`. Empty: `Nothing applied yet` / `Pick a folder and apply a wallpaper to get started.` Below (margin-top 12, gap 8, each flex 1): `Previous`, `Next` (GhostBordered) → `Command::Cycle{direction:-1}` `"Moved to previous wallpaper."`, `Command::Cycle{direction:1}` `"Moved to next wallpaper."`. Countdown: a 1 s repeating task owned by the view that only notifies while `snap.next_run_at.is_some()` (dropped with the window).
  - **Automation** (`AUTOMATION` / `Rotation rules`), rows margin-top 16; every change goes out as `Command::UpdateSettings{patch}` with only the changed field set:
    - Toggle rows (flex, space-between, centre, gap 16; title 14.4px weight 500 `TEXT_MAIN` margin-bottom 2; hint 12.8px `TEXT_FAINT` line-height 1.3): `Auto-rotate` / `Run rotation on the interval configured below.` → `"Auto-rotate enabled."`/`"Auto-rotate paused."`.
    - Frequency field (grid gap 6): label row 12.8px `TEXT_MUTED` `Frequency` and value `format_minutes(v)` in `TEXT_MAIN`; slider (1–1440, step 1; box 20 px tall; track 4 px + 1 px border `BORDER` = 6 px, bg `SURFACE_STRONG`, radius 2; thumb 14 px circle `TEXT_MAIN`, top 6 px above the track's content box, shadow `0 1px 3px rgba(0,0,0,0.5)`, cursor grab/grabbing; arrows ±1, Home/End). Number input below (bg `#000`, border `BORDER`, radius 6, padding `8px 12px`, 14px, outer height 39, focus border `TEXT_MUTED`; accepts `0-9 + - . e E`; Up/Down ±1 clamped 1–1440; spinner on hover as in the Electron screenshot). Live sync (`syncFrequencyDisplays`): slider drag or typing sets slider, field text and value label to `normalize_minutes_input` (the field is rewritten on each keystroke, as v2.2.0 does); slider release, Enter or blur → `UpdateSettings{interval_minutes}` → `"Rotation frequency updated."`. A pushed snapshot does not overwrite the field while it has focus or the slider is dragging.
    - Field grid (one column, gap 16): `Rotation mode` select `Smart shuffle`/`Sequential` → `"Rotation mode updated."`; `Library sorting` select `Name A to Z`/`Name Z to A`/`Newest first`/`Oldest first` → `"Library sort updated."`. Labels 13.6px `TEXT_MUTED` margin-bottom 4 (+ gap 6). Select box like the number input with padding-right 32 and a chevron (12×12, stroke `#a1a1aa` width 2, round caps/joins, polyline (3,5)(6,8)(9,5)) 12 px from the right; popup rendered with `deferred(anchored())` styled from the Electron popup screenshot (Task 15 Step 1).
    - `Avoid immediate repeats` / `Keep shuffle from landing on the same wallpaper twice in a row.` → `"Shuffle repeat guard updated."`.
    - `Start on login` / `Launch hidden in the tray at login and keep rotating.` → `"Start on login enabled."`/`"Start on login disabled."`.
  - **Library** (`LIBRARY` / `Source folder`): folder path box 13.6px `TEXT_MUTED`, padding `10px 12px`, bg `SURFACE_STRONG`, border `BORDER`, radius 6, wraps anywhere (break-all; split the string into per-character break opportunities if GPUI's wrapper won't break inside a path). Stats grid 2 columns gap 8 margin-top 12; card padding 10, bg `SURFACE_STRONG`, border `BORDER`, radius 6, column gap 2: label `tracked(11.2px, 400, TEXT_FAINT, 0.05)` uppercase, value 16px weight 500 `TEXT_MAIN`, note 12.8px `TEXT_FAINT` line-height 1.3. Cards (`renderStats`): `Images` / count / `"1 wallpaper ready"` if 1 else `"Library items ready"`; `Size` / `format_bytes(snap.folder_total_size)` / `"Total source folder payload"`; `Interval` / `format_minutes` / `"Auto-rotate armed"` if `snap.next_run_at.is_some()` else `"Manual until enabled"`; `Last Apply` / `format_timestamp(snap.config.last_applied_at)` / current name or `"No wallpaper applied"`. Dependency note margin-top 12, 12.8px `TEXT_MUTED` (same colour ready or not) showing `snap.deps.message`.

- [ ] **Step 4: Compare headlessly** with v2.2.0 at 1380×920 as in Task 12 Step 4 (both screenshots in one `run.sh sidebar --x11 --plasma` session; seed both HOMEs with the same applied wallpaper via `config.json` `lastAppliedPath` + `active-state.json`). View the pair.

- [ ] **Step 5: Commit** `git commit -m "feat(ui): sidebar panels with slider, number input and select controls"`. Run cargo-trim.

---

### Task 14: Gallery — search input, virtualised grid, LRU image cache, window memory

**Files:** Create `src/ui/controls/search_input.rs`, `src/ui/{gallery,image_cache}.rs`; modify `src/ui/main_view.rs`, `src/window/mod.rs`.

**Interfaces:**
- Consumes: `TextInput`, `geometry::{grid_geometry, visible_rows}`, `library::filter` (over `ClientModel::library`), `ClientModel::command`, `WindowMemory` (from `Welcome`).
- Produces:
  - `pub struct LruImageCache { capacity: usize, .. }` implementing `gpui::ImageCache` (built like `RetainAllImageCache` with `ImageCacheItem::new` / `use_image`, plus an LRU order; evicted entries go to `cx.drop_image`). `pub const THUMB_CACHE_CAPACITY: usize = 48;`. The LRU bookkeeping is a pure `struct LruOrder { fn touch(&mut self, key: u64) -> Option<u64 /* evicted */> }`.
  - `pub struct SearchInput` (wraps `TextInput`, emits `Changed(String)`).

- [ ] **Step 1: Write failing tests.** `lru_evicts_least_recent` (capacity 2: touch a, b, a, c → evicts b), `lru_touch_existing_does_not_evict`.

- [ ] **Step 2: Run to fail; implement; run to pass.**

- [ ] **Step 3: Build** (`index.html:148-161`, `style.css:762-859`):
  - Content column: flex column gap 24. Toolbar (`.surface`, so margin-bottom 32 too): space-between, items aligned to bottom, gap 16; left kicker `GALLERY` / h2 `Wallpaper library`; right search shell (column gap 6, min-width 240): `Filter` 12.8px `TEXT_MUTED`, input like the number input with placeholder `Search by filename`, clear (×) button while non-empty (Chromium `type=search`; match the screenshot). Filtering is live on every edit and local to the window process.
  - Grid: `grid_geometry(content_w)` columns, gap 16; only `visible_rows(..)` rows are built (overscan 1), placed absolutely inside a container of full height `rows*row_h + (rows-1)*16`; grid origin measured each frame with a zero-size `canvas` prepaint into a `Cell`.
  - Card: bg `#000`, border 1 `BORDER`, radius 8, clip; thumb 16:9 `ObjectFit::Cover` bg `SURFACE_STRONG` (placeholder until the thumbnail exists; v2.2.0 showed the full original meanwhile, which costs a full decode per card); info padding 10, column gap 2, **text centred** (the card is a `<button>`, whose UA `text-align: center` is inherited — confirm on the screenshot): name 13.6px weight 500 `TEXT_MAIN` single line ellipsis; meta 12px `TEXT_MUTED` `"{format_bytes(size)} • {format_timestamp(modified_at)}"`. Hover: border `BORDER_STRONG`, lifted 2 px, shadow `0 4px 12px rgba(0,0,0,0.5)`. Active (current): border `ACCENT_LIGHT`, shadows `0 0 0 1px #6366f1` and `0 0 15px rgba(99,102,241,0.4)`; active+hover keeps the active border/shadow and still lifts. Click (ignored while busy) → `Command::ApplyPath{path}` → `"Wallpaper applied."`.
  - Empty state: padding 40, centred, `TEXT_MUTED`, 14.4px, 1 px dashed `BORDER_STRONG` (`border_dashed()`), radius 8: `"No wallpapers match the current filter."` when the library is non-empty, else `"No image files found in this folder yet."`.
  - Thumbnails: generated by the daemon only while this window is attached (Task 10b queues them on attach and on each `library_rev` bump); each `ThumbReady` patches `ClientModel::library` and the grid re-renders.
  - Window memory: the close path (Task 11 Step 6) fills `search` and `scroll_y` into the `Detach` memory; on start, `Welcome.memory` restores bounds/maximized at open and search text and scroll offset after the first layout.

- [ ] **Step 4: Large library check (headless).** Generate 1000 fixture images (a `#[test] #[ignore] fn make_fixtures()` writing 1920×540 gradient JPEGs to `$FIXTURES`), then in `run.sh big --x11 --plasma`: start the daemon with `HOME=$T` (wallpaperDir = `$FIXTURES`), wait until `$T/.cache/wallpaper-shuffler/thumbnails` holds 1000 files, scroll to the bottom with `xdotool click --repeat 400 --delay 20 5` over the grid, `shot.py` at top, middle and bottom. Expected: cards render with thumbnails at each point; `mem.sh <daemon> <window>` sum recorded for Task 20; close the window (✕) and re-show: search text and scroll position come back.

- [ ] **Step 5: Commit** `git commit -m "feat(ui): gallery with search, virtualised grid and bounded image cache"`. Run cargo-trim.

---

### Task 15: Fidelity screenshots (window states)

**Files:** Create `docs/superpowers/notes/fidelity/<state>-{electron,rust}.png` (committed; the PR links them), modify `docs/superpowers/notes/2026-12-20-measurements.md` (add a "Fidelity differences" list).

All captures happen inside `scripts/headless/run.sh fidelity --x11 --plasma` (rootful Xwayland, root = 1380×920, so each app's 1380×920 window fills the frame); `shot.py` captures; hover/click/typing via `xdotool`. Electron v2.2.0 runs there as `HOME=$T ~/AppImages/wallpaper_shuffler.appimage --ozone-platform=x11` (add `--remote-debugging-port=<free port chosen at runtime; never 9333 (owner Discord)>` where CDP helps, e.g. to read the pill text). One app at a time; quit each before starting the next. Never spectacle, never the owner's display.

- [ ] **Step 1: Capture Electron references** for each state: (1) empty library; (2) full library (24 fixture images, one applied); (3) search `sunset` matching some; (4) search matching none; (5) auto-rotate on with countdown; (6) dependency warning (`PATH` without `magick` — v2.2.0's copy; Rust shows its new copy, an expected difference); (7) update states with `WALLPAPER_SHUFFLER_FAKE_UPDATES=1` at +3.3 s (Checking...), +4.0 s (Downloading...), +5.3 s (57%), +6.5 s (Restart to update); (8) hover on a card, the primary button and the close button; (9) open `Library sorting` popup, focused number input with spinner, search field with clear button, a tooltip on the pill; (10) error status (apply a deleted file). Note the font, placeholder, popup and tooltip colours measured from (9) back into Tasks 12–14 if they were guessed.

- [ ] **Step 2: Capture Rust** in the same states with the same `$T` fixtures. Deps are "ready" through `fake-plasma.py` (`--plasma`); for (6) run that one capture in a session without `--plasma` (the Rust daemon then shows `NOT_READY_MESSAGE`); `WALLPAPER_SHUFFLER_FAKE_UPDATES=1` for (7) (timings count from daemon start). Also capture state (2) once in a Wayland session (no `--x11`) to confirm the Wayland backend renders the same.

- [ ] **Step 3: Compare.** `magick compare -metric AE -fuzz 2% electron.png rust.png diff.png` per pair plus viewing both images. Fix every difference that isn't expected (version text, dependency copy). Expected/known differences to list explicitly: version string; dependency copy; hover/colour transitions are instant (GPUI has no CSS transitions; the switch knob is animated) unless fixed; keyboard focus rings; tab focus order. **If any remaining difference is visible at a glance, stop and show the owner the side-by-side pair before deciding** (spec rule for blur, applied to any gap).

- [ ] **Step 4: Commit** `git commit -m "docs: fidelity screenshots Electron vs Rust"`.

---

### Task 16: Tray, close-to-tray, quit, tray hint, `--hidden`, autostart reconcile, desktop entry (daemon side)

**Files:** Create `src/daemon/{tray,notify,desktop_entry}.rs`; modify `src/daemon/{state,run}.rs`, `src/main.rs`.

**Interfaces:**
- Consumes: `TrayCommand`, `TrayState`, `DaemonEvent`, `Effect::{RefreshTray, ReconcileAutostart, ShowTrayHint, Exit}` (Task 10b), `core::autostart`, `Paths`.
- Produces:
  - `pub enum MenuEntry { Item(&'static str, TrayCommand), Check(&'static str, bool, TrayCommand), Separator }`; `pub fn menu_spec(s: &TrayState) -> Vec<MenuEntry>`; `pub fn spawn_tray(tx: std::sync::mpsc::Sender<DaemonEvent>, s: TrayState) -> Option<ksni::blocking::Handle<Tray>>`; `pub fn refresh_tray(handle: &ksni::blocking::Handle<Tray>, s: TrayState)`.
  - `pub fn tray_hint_once(cfg: &mut Config, paths: &Paths) -> bool` (sets + persists the flag; true if a notification should show).
  - `pub fn running_from_appimage() -> Option<PathBuf>` (sai-rs `own_appimage` logic, name match on letters/digits containing `wallpapershuffler`).
  - `pub fn stable_icon(paths: &Paths) -> PathBuf` — writes embedded `assets/logo.png` to `~/.config/wallpaper-shuffler/icon.png` if missing or different.

- [ ] **Step 1: Write failing tests.**
  - `menu_order_matches_v2`: `menu_spec(&TrayState{auto_rotate: true, autostart: true})` labels/kinds == `[Item("Show Wallpaper Shuffler"), Item("Shuffle now"), Item("Pause rotation"), Separator, Check("Start on login", true), Separator, Item("Quit")]`; with `auto_rotate: false` the third is `"Resume rotation"`; the check entry's command is `SetAutostart(!checked)`.
  - `tray_hint_only_once`: first call true and file has `"hasShownTrayHint": true`; second call false.
  - `own_appimage_detection`: copy sai-rs's `inherited_appimage_is_not_ours` test adapted to `wallpaper_shuffler.appimage` / `Wallpaper-Shuffler-3.0.0-linux-x86_64.AppImage` (ours) vs `sairs.appimage` (not ours).
  - In `daemon::state` (FakeDesktop fixture): `tray_toggle_rotation_flips_and_rearms` (`Tray(ToggleRotation)` with auto_rotate on → config off and persisted, `next_run_at == None`, `RefreshTray(TrayState{auto_rotate: false, ..})`; again → `Some(now + interval_ms)`, `main.js:885-891`); `tray_shuffle_ignored_while_applying`; `tray_set_autostart_reconciles` (→ `ReconcileAutostart(false)` + `RefreshTray`); `no_tray_close_exits_daemon` (`has_tray: false`, attached window `Detach` + `ConnClosed` → `Exit`); `tray_quit_exits` (`Tray(Quit)` → `Exit`; the window process then sees EOF and exits, covered by `window_exits_when_socket_closes`).

- [ ] **Step 2: Run to fail; implement; run to pass.** `nice -n 19 taskset -c 0-3 cargo test --lib daemon::`.

- [ ] **Step 3: Implement the wiring.**
  - ksni `Tray`: `id() = "wallpaper-shuffler"`, `title() = "Wallpaper Shuffler"`, `tool_tip()` title `Wallpaper Shuffler`, `icon_pixmap()` = ARGB32 of `icon_{32,64,128}` (vc-overlay conversion), `activate()` → `Show`; spawned with `.assume_sni_available(true)` so a tray that starts before Plasma's watcher still registers. Menu callbacks `tx.send(DaemonEvent::Tray(cmd))`. `WALLPAPER_SHUFFLER_NO_TRAY=1` skips spawning (for real-session smoke runs only; behaves as "tray failed").
  - `DaemonState` tray handling: Show → same as `Client Show` (spawn or `Activate`); ShuffleNow → ignored while applying, else `shuffle_job` → `RunApply` (origin `Tray`), errors → `last_error`; ToggleRotation → flip `auto_rotate`, persist, `arm_timer(now, force_full = new value)`; SetAutostart(v) → config, `ReconcileAutostart`, persist; Quit → `Exit`. `RefreshTray` after: timer fire, tray shuffle, toggle, autostart change, any settings command.
  - `opts.has_tray` = `spawn_tray(..).is_some()`; without a tray, closing the window exits the daemon (`main.js:835-837`).
  - `ShowTrayHint` → if `tray_hint_once` → notify-rust `Notification::new().appname("Wallpaper Shuffler").summary("Wallpaper Shuffler").body("Still running in the tray. Right-click the tray icon to quit.").icon(<stable icon path>)` on a background thread, errors ignored.
  - `ReconcileAutostart(on)` (at boot from `DaemonState::new` and on toggle), only when `running_from_appimage()` is `Some` (v2.2.0 skipped unpackaged runs): `reconcile(on, paths.autostart_path, exec = $APPIMAGE path, icon = stable_icon())`; errors → `last_error`.
  - Desktop entry for the Wayland window icon (app id `wallpaper-shuffler`), written by the daemon at boot: adapted from `sai-rs/crates/app/src/desktop_entry.rs` — only when running from an AppImage, write `~/.local/share/applications/wallpaper-shuffler.desktop` with `NoDisplay=true` (no duplicate menu entry next to Gear Lever's), `Exec=<appimage>`, `Icon=wallpaper-shuffler`, `StartupWMClass=wallpaper-shuffler`, marker `X-WallpaperShuffler-Installed-By=wallpaper-shuffler`, plus hicolor icons 48–512.

- [ ] **Step 4: Verify headlessly** in `run.sh tray --x11 --plasma` with `HOME=$T` and a release build; the script also runs `dbus-monitor --session "interface='org.freedesktop.Notifications'" > $WS_OUT/notify.log &`:
  - The SNI item is registered with the fake watcher (`busctl --user get-property org.kde.StatusNotifierWatcher /StatusNotifierWatcher org.kde.StatusNotifierWatcher RegisteredStatusNotifierItems`); `GetLayout` on its dbusmenu (`busctl --user call <name> /MenuBar com.canonical.dbusmenu GetLayout iias 0 -1 0`) shows the pinned order, separators and `toggle-type`/`toggle-state`.
  - `busctl --user call <name> /StatusNotifierItem org.kde.StatusNotifierItem Activate ii 0 0` → a window process appears; a second Activate → no second window process (one `--window` pid).
  - Click ✕ with `xdotool` → window process exits, daemon stays; `notify.log` has exactly one `Notify` call with the hint body; repeat → still one. Daemon alone: `mem.sh` ≤ 30 MB and `grep -c libvulkan /proc/<daemon>/maps` = 0. Re-Activate → window comes back with the same size, search and scroll.
  - dbusmenu `Event` on `Pause rotation` (`busctl --user call <name> /MenuBar com.canonical.dbusmenu Event isvu <id> clicked s "" 0`) → label flips to `Resume rotation` and the open window's Auto-rotate switch follows (screenshot).
  - dbusmenu `Event` on `Quit` → daemon and window process both exit.
  - Compare structurally with v2.2.0 in the same kind of session (`HOME=$T2 … --ozone-platform=x11`; it registers with the same fake watcher): `GetLayout` labels, separators and toggle properties must match.

- [ ] **Step 5: Commit** `git commit -m "feat(daemon): ksni tray, close-to-tray, one-time tray hint and autostart"`. Run cargo-trim.

---

### Task 17: Updater and AppImage install handoff

Single instance already exists (Task 10a `acquire`, Task 10b `main.rs`); this task adds the real updater and the install handoff.

**Files:** Create `src/update/mod.rs`; modify `src/daemon/{updater,state,run}.rs`, `src/main.rs`, `src/ui/main_view.rs`.

**Interfaces:**
- Consumes: `UpdaterEvent`, `UpdaterView`, `Effect::{StartUpdateCheck, InstallUpdate}`, `running_from_appimage` (Task 16).
- Produces:
  - `pub fn exit_after_appimage_install(env: impl Fn(&str) -> Option<String>) -> bool` — true when `APPIMAGE_EXIT_AFTER_INSTALL` is set and non-empty.
  - `update` module: copy `sai-rs/crates/github/src/update.rs` (+ `install_tls`, `agent`, `err` from its `lib.rs`), Linux AppImage path only. `REPO = "darkharasho/wallpaper-shuffler"`, `UA = "wallpaper-shuffler"`, asset suffix `-x86_64.AppImage`. Overrides for testing: `WALLPAPER_SHUFFLER_UPDATE_REPO`, `WALLPAPER_SHUFFLER_UPDATE_FROM`. `download` gains `progress: &mut dyn FnMut(u64 /*done*/, Option<u64> /*total from Content-Length*/)`. Work dir `~/.cache/wallpaper-shuffler-updates/<uuid-like random hex>` (0700). `pub fn check(current: &str) -> io::Result<Option<Release>>`, `pub fn install(release: &Release, progress: &mut dyn FnMut(u64, Option<u64>)) -> io::Result<PathBuf>`.
  - `daemon::updater::apply_updater_event(view: &mut UpdaterView, ev: &UpdaterEvent)` (declared in Task 10b).

- [ ] **Step 1: Write failing tests.**
  - `exit_after_install_env`: unset → false; `""` → false; `"true"` → true.
  - `updater_events_map_to_view`: `Checking` → status `"Checking for updates..."`, error cleared; `UpToDate` → `"App is up to date."`; `Found` → `"Update available."`, `update_available`; `Progress(57.3)` → `"Downloading update..."`, `progress_percent == Some(57.3)`; `Downloaded(p)` → `"Update ready to install."`, `update_downloaded`, `progress_percent == None`; `Error("x")` → status `"Error: x"`, `error == Some("x")`.
  - `restart_command_installs_downloaded`: daemon state with a downloaded path → `Command::RestartToUpdate` → effects contain `InstallUpdate(path)` and the reply; without one → no `InstallUpdate`.
  - Copy sai-rs's `versions_compare`, `sums_parse`, `picks_platform_asset` (asset `Wallpaper-Shuffler-3.0.1-linux-x86_64.AppImage` + `SHA256SUMS`), `download_streams_and_hashes` (plus progress reaches total).

- [ ] **Step 2: Run to fail; implement; run to pass.** `nice -n 19 taskset -c 0-3 cargo test --lib update daemon::updater daemon::state`.

- [ ] **Step 3: Wire it.**
  - `main.rs` order: if `exit_after_appimage_install` → `exit(0)` before anything else, including `--window` handling (electron-updater's quit-time install runs the new AppImage synchronously with `APPIMAGE_SILENT_INSTALL=true APPIMAGE_EXIT_AFTER_INSTALL=true` and waits for it; electron-builder's AppRun exits on that variable, ours must too, or the old Electron process hangs until 3.0.0 quits). Then `--window` → window; else `acquire` → `Forwarded` exits 0; `Primary` → daemon with `updates_supported = running_from_appimage().is_some() || fake`.
  - Updater worker (`main.js:972-1090` semantics), a thread started by `StartUpdateCheck`: emits `Checking`; `check` → none → `UpToDate`; found → `Found`, then download automatically emitting `Progress(pct)` only when the rounded percent changes, then `Downloaded(path)`; any error → `Error(msg)`. Runs 3000 ms after daemon start and on `CheckUpdates` when not downloaded. `InstallUpdate(path)` → spawn the new AppImage (`Command::new(path)` detached, no args), then `Exit` (the window process sees EOF and exits; the new daemon starts with a window since it isn't `--hidden`). Since the file is swapped on download, quitting from the tray also lands on the new version next start (v2.2.0's install-on-quit).
  - Window side: when `snap.updater.error` changes to `Some(msg)`, show `msg` as an error status (renderer's update-status handler).

- [ ] **Step 4: Verify headlessly** in `run.sh instance --x11 --plasma`: daemon `HOME=$T` running with its window open; a second `HOME=$T wallpaper-shuffler` exits 0 and the existing window is activated (no second `--window` pid); close the window, run the second launch again → a window appears. `APPIMAGE_EXIT_AFTER_INSTALL=true ./target/release/wallpaper-shuffler` exits 0 immediately (no window, no socket).

- [ ] **Step 5: Commit** `git commit -m "feat(update): GitHub self-update in the daemon and AppImage install handoff"`. Run cargo-trim.

---

### Task 18: Electron bridge metadata and release workflow

**Files:** Create `src/update/bridge.rs`, `src/bin/gen-latest-yml.rs`, `packaging/linux/{AppRun,wallpaper-shuffler.desktop}`, `scripts/build-appimage.sh`, `.github/workflows/release.yml`.

**Interfaces:**
- Produces: `pub fn latest_linux_yml(version: &str, file_name: &str, sha512_b64: &str, size: u64, release_date_iso: &str) -> String`; bin `gen-latest-yml <appimage> <version>` printing the YAML (sha512 base64-standard of the file, size in bytes, `releaseDate` now as `YYYY-MM-DDTHH:MM:SS.mmmZ`).

- [ ] **Step 1: Write failing test** `yml_matches_electron_builder_layout`:
```rust
assert_eq!(latest_linux_yml("3.0.0", "Wallpaper-Shuffler-3.0.0-linux-x86_64.AppImage", "abc==", 42, "2026-12-20T10:00:00.000Z"),
"version: 3.0.0\nfiles:\n  - url: Wallpaper-Shuffler-3.0.0-linux-x86_64.AppImage\n    sha512: abc==\n    size: 42\npath: Wallpaper-Shuffler-3.0.0-linux-x86_64.AppImage\nsha512: abc==\nreleaseDate: '2026-12-20T10:00:00.000Z'\n");
```
(Same layout as `dist_out/latest-linux.yml` from v2.2.0 minus `blockMapSize`: without it electron-updater's differential download fails and falls back to a full download on Linux.) Plus `sha512_of_file` test on a known 3-byte file.

- [ ] **Step 2: Run to fail; implement; run to pass.**

- [ ] **Step 3: Packaging.** `AppRun`: `#!/bin/sh` `HERE="$(dirname "$(readlink -f "$0")")"` `exec "$HERE/usr/bin/wallpaper-shuffler" "$@"` (one binary; the daemon spawns `current_exe() --window`, which resolves inside the live AppImage mount). Desktop file: `Type=Application`, `Name=Wallpaper Shuffler`, `Comment=Desktop wallpaper management app with built-in rotation controls for KDE Plasma`, `Exec=wallpaper-shuffler %U`, `Icon=wallpaper-shuffler`, `Terminal=false`, `Categories=Utility;`, `StartupWMClass=wallpaper-shuffler`. `scripts/build-appimage.sh <version>`: release build, AppDir layout and pinned appimagetool/runtime with SHA-256 checks exactly as sai-rs `release.yml` "Package tarball and AppImage" (binary at `usr/bin/wallpaper-shuffler`, icons 48–512 into hicolor, `desktop-file-validate`), output `dist/Wallpaper-Shuffler-$VERSION-linux-x86_64.AppImage`; then `SHA256SUMS` (`sha256sum -- *` in `dist/`, after generating `latest-linux.yml` with `cargo run --release --bin gen-latest-yml`).
- `release.yml`: on `push: tags: ["v*"]` + `workflow_dispatch`; `permissions: contents: read`; actions pinned to the same commits as sai-rs; jobs: `version` (tag must equal `[package] version` in Cargo.toml), `linux` on ubuntu-22.04 (apt: the `ci.yml` list plus `libfuse2 desktop-file-utils`), `rustup toolchain install --profile minimal`, `Swatinem/rust-cache`, `scripts/build-appimage.sh "$VERSION"`, upload artifact; `publish` (tag only, `contents: write`): download, `gh release create "$TAG" --draft --title "Wallpaper Shuffler $TAG" --notes-file <generated notes>` if absent, `gh release upload … --clobber`, `gh release edit "$TAG" --draft=false --latest`. Release notes are written by the workflow from a fixed template (no `--generate-notes` author lists); grep them for the owner's name before un-drafting.

- [ ] **Step 4: Local package.** `nice -n 19 taskset -c 0-3 scripts/build-appimage.sh 3.0.0`; `sha256sum -c dist/SHA256SUMS` OK; YAML matches the AppImage. In `run.sh appimage --x11 --plasma`: `HOME=$T dist/Wallpaper-Shuffler-3.0.0-linux-x86_64.AppImage --hidden` starts a daemon with no window process; SNI `Activate` spawns the window from inside the mount (screenshot shows the UI); close → daemon stays.

- [ ] **Step 5: Commit** `git commit -m "build: AppImage packaging, latest-linux.yml bridge and release workflow"`.

---

### Task 19: Bridge test on a throwaway repo (before any real tag)

Publishing 3.0.0 on the real repo updates the owner's own install immediately, so prove both update paths first. Every app run here (v2.2.0 and the Rust builds it updates into) happens inside `scripts/headless/run.sh bridge --x11 --plasma`; the processes electron-updater starts inherit the private session.

- [ ] **Step 1: Throwaway repo.** `gh repo create darkharasho/wallpaper-shuffler-bridge-test --public` (public: electron-updater's GitHub provider reads the releases Atom feed without a token).

- [ ] **Step 2: A v2.2.0 that points at it.** `git worktree add /tmp/ws-220 b05a3c0`; in it `npm ci && npm run build && GITHUB_RELEASE_OWNER=darkharasho GITHUB_RELEASE_REPO=wallpaper-shuffler-bridge-test npx electron-builder --linux --publish never`; check `dist_out/linux-unpacked/resources/app-update.yml` names the test repo. Copy the AppImage to `/tmp/ws-bridge/wallpaper_shuffler.appimage` (unversioned name, like the owner's Gear Lever file).

- [ ] **Step 3: Publish 3.0.0 there.** Build with `scripts/build-appimage.sh 3.0.0`; `gh release create v3.0.0 -R darkharasho/wallpaper-shuffler-bridge-test dist/* --title "Wallpaper Shuffler v3.0.0" --notes "Bridge test"`.

- [ ] **Step 4: Path 1 — "Restart to update".** `T=$(mktemp -d)`, seed `$T/.config/wallpaper-shuffler/config.json` with a copy of the owner's config (wallpaperDir pointing at a fixtures folder, `autoRotate: false`) and an autostart entry. In the headless session run `HOME=$T /tmp/ws-bridge/wallpaper_shuffler.appimage --ozone-platform=x11 --remote-debugging-port=<free port chosen at runtime; never 9333 (owner Discord)>`. Wait for the pill to read `Restart to update` (poll via CDP `document.getElementById('update-pill').textContent`), click it via CDP. Expected: Electron exits; `/tmp/ws-bridge/wallpaper_shuffler.appimage` is now the Rust build (`sha256sum` matches); a Rust daemon and its window process are running with `HOME=$T` (screenshot shows the Rust UI); `$T` config unchanged except `hasShownTrayHint`/unknown-key handling; `$T/.config/autostart/wallpaper-shuffler.desktop` still `Exec=/tmp/ws-bridge/wallpaper_shuffler.appimage --hidden`.

- [ ] **Step 5: Path 2 — install on quit.** Restore the 2.2.0 file, run again, wait for `Restart to update`, then quit from its tray via the private bus: find its SNI through the fake watcher and send dbusmenu `Event <Quit id> clicked` (Task 16 Step 4 commands). Expected: the Electron process exits within a few seconds (our binary honoured `APPIMAGE_EXIT_AFTER_INSTALL`), the file is the Rust build, and starting it opens 3.0.0.

- [ ] **Step 6: Rust → Rust.** Bump nothing in the repo; build a `3.0.1` AppImage from the same commit with `scripts/build-appimage.sh 3.0.1` (temporarily set the package version in a scratch worktree), publish it as `v3.0.1` on the test repo, run 3.0.0 with `WALLPAPER_SHUFFLER_UPDATE_REPO=darkharasho/wallpaper-shuffler-bridge-test`; screenshots show the pill go `Checking...` → percent → `Restart to update`; click it with `xdotool` → the old daemon exits, 3.0.1's daemon and window start (the new window's titlebar reads `v3.0.1` in a screenshot).

- [ ] **Step 7: Clean up.** `gh repo delete darkharasho/wallpaper-shuffler-bridge-test --yes`; `git worktree remove /tmp/ws-220`; `rm -rf /tmp/ws-bridge "$T"`. Record results (pass/fail per path) in `docs/superpowers/notes/2026-12-20-measurements.md`; commit `git commit -m "docs: record Electron-to-Rust update bridge test"`.

---

### Task 20: Remove Electron, update README, record memory, open the PR

**Files:** Delete `main.js`, `renderer.js`, `index.html`, `style.css`, `preload.js`, `lib/`, `test/`, `scripts/*.mjs`, `package.json`, `package-lock.json`, `vite.config.js`, `dev.log`, `public/` (logo now in `assets/`), `dist/` if tracked. Modify `README.md`, `.gitignore` (drop node entries, keep `.env`), `docs/superpowers/notes/2026-12-20-measurements.md`.

- [ ] **Step 1: Remove** with `git rm -r` the files above (`git ls-files` first; only remove tracked files; leave untracked `dist_out/`, `graphify-out/`, `.env`). Run `nice -n 19 taskset -c 0-3 cargo test --locked && cargo clippy --locked -- -D warnings` (with the prefix). Expected: PASS.

- [ ] **Step 2: README.** Rewrite for 3.0.0: what it is (Rust + GPUI tray app for KDE Plasma dual-screen wallpapers; a small background service plus a window opened on demand), features (same list minus "Electron/Vite/ImageMagick/qdbus"; split is native, applies over D-Bus), prerequisites now only KDE Plasma 6 (no ImageMagick, no qdbus, no Node), install (AppImage from Releases; updates itself), build from source (`cargo build --release`, Rust 1.100 via `rust-toolchain.toml`, distro packages for Wayland/X11/xkbcommon/fontconfig), test (`cargo test`), release (push a `v<version>` tag matching Cargo.toml). Author `darkharasho` only.

- [ ] **Step 3: Memory** (all values PSS + SwapPss via `scripts/headless/mem.sh`). In `run.sh mem --x11 --plasma` with the release AppImage and the owner-like config (`HOME=$T`, 24-image fixtures and the 1000-image set): (a) daemon alone, idle 60 s after start with `--hidden`; (b) daemon alone after 5 Show/close cycles (SNI `Activate`, wait for first paint, ✕ via `xdotool`) + 60 s; (c) daemon + window process summed with the window open on the 1000-image library after scrolling to the bottom; (d) `grep -c libvulkan /proc/<daemon>/maps` = 0; (e) launch to visible window: exec to first frame (`WALLPAPER_SHUFFLER_DEBUG_LOG=1` logs first paint in the window process, timed from the daemon's exec) vs v2.2.0 in the same kind of session (`HOME=$T2`, `--ozone-platform=x11`, time to CDP `Page.loadEventFired`). Baselines: Electron v2.2.0 window closed, all its processes summed — both the owner's running instance (reading `/proc` only) and the headless isolated one. Targets: (a), (b) ≤ 30 MB; (c) ≤ 120 MB; launch no slower. Record the table. If a target is missed, stop and report rather than opening the PR.

- [ ] **Step 4: Manual checks by the owner** (the agent does not open windows on the owner's display; list these in the PR for the owner to tick): real two-screen apply; autostart after reboot (log out/in, rotation continues, Plasma-late case); tray icon in the real panel, close → tray → reopen; window drag, double-click maximize, resize edges, minimize/maximize buttons on Wayland and X11; Quit. The agent may run the real-Plasma daemon smoke (Task 10b Step 6, with `WALLPAPER_SHUFFLER_NO_TRAY=1`) itself.

- [ ] **Step 5: Commit and PR.** `git commit -m "chore: remove the Electron app; README for 3.0.0"`. Grep the branch's commit messages and the PR body for the owner's real name. `git push -u origin rust-gpui-rewrite`; `gh pr create` with: summary (process model B and why, Task 1 numbers), fidelity pairs (Task 15), known differences, memory table, bridge results, owner's manual checklist, and the footer line. Run cargo-trim.

- [ ] **Step 6: Release only after the owner approves.** Do not tag. After the owner merges and says go: `git tag v3.0.0 && git push origin v3.0.0`, watch the workflow, check the release assets (`Wallpaper-Shuffler-3.0.0-linux-x86_64.AppImage`, `SHA256SUMS`, `latest-linux.yml`) and the notes text, then confirm the owner's v2.2.0 install updates.
