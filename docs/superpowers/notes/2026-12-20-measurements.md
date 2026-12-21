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
