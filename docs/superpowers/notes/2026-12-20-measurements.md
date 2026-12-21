# GPUI tray spike: memory measurements (2026-12-20)

Throwaway spike: one GPUI 0.3 process with a ksni tray, `QuitMode::Explicit`, a 1380x920 window with 24 thumbnails opened and closed with `window.remove_window()`. Release build (fat LTO, stripped). PSS from `/proc/<pid>/smaps_rollup`.

| Run | PSS |
| --- | --- |
| (a) `--hidden`, GPUI platform started, no window ever opened, 60 s (private virtual kwin) | 8.0 MB |
| (a') same, on the owner's real Wayland session, 30 s | 16.4 MB |
| (b) `--cycle 5`, 60 s after last close, Wayland | 113.0 MB (first run 116.5 MB) |
| (b) `--cycle 5 --trim` (`malloc_trim(0)` after each close), Wayland | 75.5 MB (a second run: 93.5 MB) |
| (c) window open with 24 thumbnails, Wayland | 110.8 MB (130 MB on the real session) |
| (d) `--cycle 5`, X11 (Xwayland), 60 s after last close | 113.5 MB |
| Baseline: Electron v2.2.0, window closed, all processes summed | 35.2 MB |

Observations:
- Opening the first window costs about 90-100 MB and closing it releases almost nothing (GPUI/wgpu device, Vulkan driver and atlas stay resident). Idle after close is 75-113 MB, well over the 30 MB target, with or without `--trim`.
- `--trim` helps (about 20-40 MB) but is nowhere near enough.
- Without any window the process is 8-16 MB, so a GPUI-free daemon fits the 30 MB target easily.
- Tray, StatusNotifierItem registration, dbusmenu layout (Show, Quit), `tick` with no window, Activate opening the window, and Quit via dbusmenu all worked.
- Caveat: the private virtual-kwin runs may use lavapipe or a real GPU driver (libvulkan_lvp, radeon and nvidia ICDs were all loaded in the process), so absolute numbers differ somewhat from a real session; the real-session runs (130 MB open) are in the same range.

## Decision

**Model B needed.** (b) is far above 30 MB even with `--trim`. Model A is not viable with a single GPUI process.

# Fidelity differences (Task 15, Electron v2.2.0 vs the Rust window)

Side-by-side captures of 20 window states (40 PNGs; the library fixture is 24 wallpaper images) are in `fidelity/<state>-{electron,rust}.png` (1380x920, same fixtures: 24 images, isolated HOME under `/tmp`). Captured with `scripts/headless/fidelity.sh` (Electron under Xwayland; Rust under Wayland where no input is needed, under Xwayland otherwise, those Rust images are shifted 2 px left so they line up with Electron). `magick compare -metric AE -fuzz 2%` gives about 0.5-1.2 % differing pixels in every pair; almost all of that is text (GPUI greyscale glyphs carry 15-25 % more ink than Chromium's) and the 1 px row/column rounding below.

Known differences, accepted:
- Version string (v2.2.0 / v3.0.0); the pill sits 2-3 px further right in Rust because of it.
- Dependency copy: Electron "Install qdbus and ImageMagick (`magick`) to apply wallpapers", Rust "Waiting for the KDE Plasma shell on D-Bus to apply wallpapers".
- Hover and focus colour changes are instant (Chromium fades them over 0.15 s); only the switch animates.
- Error toasts lack Electron's "Error invoking remote method 'apply-wallpaper': Error: " prefix.
- Pill default tooltip is "Check GitHub releases for updates".
- Greyscale text ink (above), plain text 1 px low in some rows.
- Enter also toggles a focused switch; gallery cards show a placeholder until the display-size thumbnail decodes.
- Harness: Electron's viewport is 1379 px wide in the 1380 px frame, Rust's 1380. The third and fourth card columns, the page scrollbar and the right-aligned header buttons sit 1 px further right in Rust, and a third card row can land 1 px lower (fractional row pitch 203.5 vs 203.6 rounds differently).
- Caret blink phase differs between shots (text fields).
- The Rust captures taken under Xwayland were shifted 2 px left to line up, so they carry a 2 px black column at the right edge.

Fixed in this task (each its own commit):
- One wheel notch scrolled 72 px; Chromium scrolls 120 px (3 lines of 40 px).
- Box-shadow blur: GPUI's `blur_radius` is the gaussian sigma, CSS blur is 2 sigma, so every glow (primary button, active card, logo dot, switch, slider thumb, card hover) was twice as wide. The button hover glow now matches along its whole falloff.
- The last card column lost its right border and rounded corners (the grid clip was rounded down to a whole pixel).
- Empty-state dashed box was 1 px inside Electron's on every side, 1 px taller, and its text 1 px low.
- Sampled colours/sizes of the select popup, the number spinner, the clear button and the pill tooltip against the pairs: all matched, nothing to feed back into Tasks 12-14.

## Electron-to-Rust update bridge test (Task 19)

Throwaway public repo with v3.0.0 and v3.0.1 releases (since deleted); headless session, isolated HOME, v2.2.0 built with `GITHUB_RELEASE_REPO` pointing at the test repo.

| Path | Result |
|---|---|
| v2.2.0 "Restart to update" -> 3.0.0 | PASS: file replaced by the 3.0.0 build (sha256 match), Rust daemon + `--window` running with the isolated HOME, config unchanged, autostart `Exec=` kept |
| v2.2.0 quit from tray (install on quit) -> 3.0.0 | PASS: Electron gone within 1 s, file is the 3.0.0 build, nothing relaunched, starting it opens 3.0.0 |
| 3.0.0 -> 3.0.1 (`WALLPAPER_SHUFFLER_UPDATE_REPO`) | PASS: pill Check updates / Checking... / Downloading... / 41% / Restart to update; xdotool click: old daemon gone, 3.0.1 daemon + window start, titlebar `v3.0.1` |

Uploaded AppImages built with `--remap-path-prefix`; `strings -a | grep -ci $USER` was 0 for the AppImage and the extracted binary.
