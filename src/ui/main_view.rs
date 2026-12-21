//! The window's root view: title bar over the scrolling `app-shell`.

use std::time::{Duration, Instant};

use gpui::{
    App, AppContext, ClickEvent, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, Task, WeakEntity, Window, div, px, relative,
};

use super::gallery::{Gallery, restore_offset};
use super::geometry::shell_padding_x;
use super::hero::{STATUS_MS, StatusKind, StatusModel, hero, status_line};
use super::scrollbar::{self, page_scrollbar};
use super::sidebar::{self, Sidebar};
use super::theme::{BG_BASE, TEXT_MAIN, rem, ui_font};
use super::titlebar::{resize_edges, titlebar};
use crate::ipc::proto::{Command, WindowMemory};
use crate::window::bounds_memory;
use crate::window::model::ClientModel;

pub struct MainView {
    pub model: Entity<ClientModel>,
    pub scroll: ScrollHandle,
    sidebar: Entity<Sidebar>,
    gallery: Entity<Gallery>,
    /// Remembered scroll offset, applied once the page has been laid out.
    restore_scroll: Option<f32>,
    restore_tries: u8,
    /// Root focus target so Tab works before anything has focus.
    focus: gpui::FocusHandle,
    /// Renderer `setBusy`: a command sent from this window is awaiting its reply.
    pub busy: bool,
    /// The busy command is a shuffle (`Shuffle Now` reads `Shuffling...`).
    shuffling: bool,
    /// The folder portal is open.
    choosing: bool,
    status: StatusModel,
    epoch: Instant,
    /// The updater error last seen in a snapshot, so each one is announced once.
    seen_update_error: Option<String>,
}

/// The updater error to announce: `Some` when `current` is an error that differs from `seen`.
fn new_update_error(seen: &mut Option<String>, current: Option<String>) -> Option<String> {
    if *seen == current {
        return None;
    }
    seen.clone_from(&current);
    current
}

const UNEXPECTED: &str = "Unexpected failure";

impl MainView {
    pub fn new(model: Entity<ClientModel>, memory: &WindowMemory, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |this, model, cx| {
            // renderer `update-status` handler: a new updater error shows as an error status.
            let err = model.read(cx).snap.updater.error.clone();
            if let Some(msg) = new_update_error(&mut this.seen_update_error, err) {
                this.show_status(msg, StatusKind::Error, cx);
            }
            cx.notify();
        })
        .detach();
        let weak = cx.weak_entity();
        let scroll = ScrollHandle::new();
        let gallery = {
            let (model, scroll, weak, search) = (model.clone(), scroll.clone(), weak.clone(), memory.search.clone());
            cx.new(|cx| Gallery::new(weak, model, scroll, &search, cx))
        };
        let sidebar = {
            let model = model.clone();
            cx.new(|cx| Sidebar::new(weak, model, window, cx))
        };
        let seen_update_error = model.read(cx).snap.updater.error.clone();
        let mut view = Self {
            model,
            sidebar,
            gallery,
            restore_scroll: (memory.scroll_y > 0.0).then_some(memory.scroll_y),
            restore_tries: 0,
            focus: cx.focus_handle(),
            scroll,
            busy: false,
            shuffling: false,
            choosing: false,
            status: StatusModel::default(),
            epoch: Instant::now(),
            seen_update_error,
        };
        // `DOMContentLoaded` -> `getAppState`: busy until the first reply.
        view.run(Command::Refresh, None, false, cx);
        window.focus(&view.focus, cx);
        view
    }

    fn now_ms(&self) -> i64 {
        self.epoch.elapsed().as_millis() as i64
    }

    /// Shows a status line and repaints when it hides.
    fn show_status(&mut self, msg: impl Into<SharedString>, kind: StatusKind, cx: &mut Context<Self>) {
        self.status.show(msg.into(), kind, self.now_ms());
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(STATUS_MS as u64 + 20)).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    /// Previous / Next.
    pub fn run_cycle(&mut self, direction: i64, ok: &'static str, cx: &mut Context<Self>) {
        if !self.busy {
            self.run(Command::Cycle { direction }, Some(ok), false, cx);
        }
    }

    /// `setBusy(true)` + `syncState`: send `cmd`, show `ok` (or the error) when the reply arrives.
    fn run(&mut self, cmd: Command, ok: Option<&'static str>, shuffling: bool, cx: &mut Context<Self>) {
        self.dispatch(cmd, ok, shuffling, true, cx).detach();
    }

    /// `syncState` without necessarily `setBusy` (`updateSettings` does not dim the buttons).
    /// The returned task finishes after the status line has been updated.
    pub fn dispatch(
        &mut self,
        cmd: Command,
        ok: Option<&'static str>,
        shuffling: bool,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        if busy {
            self.busy = true;
            self.shuffling = shuffling;
        }
        cx.notify();
        let task = self.model.update(cx, |m, cx| m.command(cmd, cx));
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            let result = task.await;
            let _ = this.update(cx, |v, cx| {
                if busy {
                    v.busy = false;
                    v.shuffling = false;
                }
                match result {
                    Ok(()) => match ok {
                        Some(m) => v.show_status(m, StatusKind::Success, cx),
                        None => cx.notify(),
                    },
                    Err(e) => {
                        let e = if e.is_empty() { UNEXPECTED.to_string() } else { e };
                        v.show_status(e, StatusKind::Error, cx);
                    }
                }
            });
        })
    }

    /// `Choose Folder`: the portal runs in this process; a cancel does nothing.
    fn choose_folder(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.choosing {
            return;
        }
        self.choosing = true;
        let start = self.model.read(cx).snap.config.wallpaper_dir.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            let picked = pick_folder(&start).await;
            let _ = this.update(cx, |v, cx| {
                v.choosing = false;
                match picked {
                    Ok(Some(path)) => v.run(Command::SetWallpaperDir { path }, Some("Wallpaper folder updated."), false, cx),
                    Ok(None) => {}
                    Err(e) => v.show_status(e, StatusKind::Error, cx),
                }
            });
        })
        .detach();
    }

    /// A gallery card was clicked (ignored while a command is running).
    pub fn apply_wallpaper(&mut self, path: String, cx: &mut Context<Self>) {
        if !self.busy {
            self.run(Command::ApplyPath { path }, Some("Wallpaper applied."), false, cx);
        }
    }

    /// What to hand the daemon on close: bounds, the filter text and the page's scroll offset.
    pub fn window_memory(&self, window: &Window, cx: &App) -> WindowMemory {
        let search = self.gallery.read(cx).query().to_string();
        bounds_memory(window, search, f32::from(-self.scroll.offset().y).max(0.0))
    }

    /// Puts the remembered scroll offset back once the page is tall enough to take it (the grid's
    /// height is known after the first layout); gives up after a few frames.
    fn restore_scroll_offset(&mut self, cx: &mut Context<Self>) {
        let Some(saved) = self.restore_scroll else { return };
        self.restore_tries += 1;
        let max = f32::from(self.scroll.max_offset().y);
        if max > 0.0 && max + 1.0 >= saved || self.restore_tries > 10 {
            self.scroll.set_offset(gpui::point(px(0.), px(-restore_offset(saved, max))));
            self.restore_scroll = None;
        }
        cx.notify();
    }

    pub fn detach_and_quit(&mut self, window: &Window, cx: &mut Context<Self>) {
        let memory = self.window_memory(window, cx);
        self.model.read(cx).detach(memory);
        cx.quit();
    }
}

/// `file:///a%20b` -> `/a b`.
pub fn file_uri_path(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file://")?;
    // Skip an authority (`file://host/path`); an empty one is the usual `file:///path`.
    let path = &rest[rest.find('/')?..];
    Some(percent_encoding::percent_decode_str(path).decode_utf8_lossy().into_owned())
}

/// `SelectedFiles::open_file()` for one directory; `Ok(None)` when the user cancels.
async fn pick_folder(start: &str) -> Result<Option<String>, String> {
    use ashpd::desktop::file_chooser::SelectedFiles;
    let mut req = SelectedFiles::open_file().title("Choose Wallpaper Folder").directory(true);
    if !start.is_empty() {
        // An unusable start folder only loses the preselection.
        req = match req.current_folder(start) {
            Ok(r) => r,
            Err(_) => SelectedFiles::open_file().title("Choose Wallpaper Folder").directory(true),
        };
    }
    let response = req
        .send()
        .await
        .map_err(|e| e.to_string())?
        .response();
    match response {
        Ok(files) => Ok(files.uris().first().and_then(|u| file_uri_path(u.as_str()))),
        Err(ashpd::Error::Response(ashpd::desktop::ResponseError::Cancelled)) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.restore_scroll_offset(cx);
        let (updater, supported, downloaded) = {
            let u = &self.model.read(cx).snap.updater;
            (u.clone(), u.is_supported, u.update_downloaded)
        };
        let model = self.model.clone();
        let on_pill = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            if !supported {
                return;
            }
            let cmd = if downloaded { Command::RestartToUpdate } else { Command::CheckUpdates };
            model.update(cx, |m, cx| m.command(cmd, cx).detach());
        };
        let view = cx.entity();
        let on_close = {
            let view = view.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                view.update(cx, |v, cx| v.detach_and_quit(window, cx));
            }
        };

        let (busy, shuffling) = (self.busy, self.shuffling);
        let status = self.status.visible(self.now_ms()).map(|(m, k)| (m.clone(), k));
        let viewport_w = f32::from(window.viewport_size().width);
        let pad_x = shell_padding_x(viewport_w);
        // Chromium's classic scrollbar takes layout width only while the content overflows.
        let overflowing = self.scroll.max_offset().y > px(0.);
        let scrollbar_w = if overflowing { scrollbar::WIDTH } else { 0.0 };

        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(BG_BASE)
            .track_focus(&self.focus)
            // Tab / Shift+Tab walk the tab stops in tree order (the DOM order of the page).
            .on_key_down(|ev, window, cx| {
                if ev.keystroke.key == "tab" {
                    if ev.keystroke.modifiers.shift { window.focus_prev(cx) } else { window.focus_next(cx) }
                    cx.stop_propagation();
                }
            })
            .text_color(TEXT_MAIN)
            .font(ui_font())
            .text_size(rem(1.0))
            .line_height(relative(1.5))
            .child(titlebar(
                &updater,
                env!("CARGO_PKG_VERSION"),
                on_pill,
                |_, window, _| window.minimize_window(),
                |_, window, _| window.zoom_window(),
                on_close,
            ))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h(px(0.))
                    .child(
                        div()
                            .id("app-shell")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            // GPUI scrolls one wheel notch by 3 lines of the scroll container's
                            // line height; Chromium's line is 40 px (a notch = 120 px).
                            .line_height(px(40.))
                            .child(
                                div()
                                    .w_full()
                                    .line_height(relative(1.5))
                                    .flex()
                                    .flex_col()
                                    .pt(px(24.))
                                    .pb(px(24.))
                                    .pl(px(pad_x))
                                    .pr(px(pad_x + scrollbar_w))
                                    .child(hero(
                                        busy,
                                        shuffling,
                                        Box::new({
                                            let view = view.clone();
                                            move |_, _, cx| view.update(cx, |v, cx| v.choose_folder(cx))
                                        }),
                                        Box::new({
                                            let view = view.clone();
                                            move |_, _, cx| {
                                                view.update(cx, |v, cx| {
                                                    v.run(Command::Refresh, Some("Library refreshed."), false, cx)
                                                })
                                            }
                                        }),
                                        Box::new({
                                            let view = view.clone();
                                            move |_, _, cx| {
                                                view.update(cx, |v, cx| {
                                                    v.run(Command::Shuffle, Some("Wallpaper shuffled."), true, cx)
                                                })
                                            }
                                        }),
                                    ))
                                    .children(status.map(|(m, k)| status_line(m, k)))
                                    .child(
                                        // `.layout`: sidebar column, then the gallery (Task 14).
                                        div()
                                            .flex()
                                            .items_start()
                                            .gap(px(40.))
                                            .child(div().w(px(sidebar::WIDTH)).flex_none().child(self.sidebar.clone()))
                                            .child(div().flex_1().min_w(px(0.)).child(self.gallery.clone())),
                                    ),
                            ),
                    )
                    .child(page_scrollbar(&self.scroll)),
            )
            .children(resize_edges(window, overflowing))
    }
}

#[cfg(test)]
mod tests {
    use super::{file_uri_path, new_update_error};

    #[test]
    fn update_errors_announce_once() {
        let mut seen = None;
        assert_eq!(new_update_error(&mut seen, None), None);
        assert_eq!(new_update_error(&mut seen, Some("x".into())), Some("x".into()));
        assert_eq!(new_update_error(&mut seen, Some("x".into())), None);
        assert_eq!(new_update_error(&mut seen, None), None); // cleared: nothing to show
        assert_eq!(new_update_error(&mut seen, Some("x".into())), Some("x".into()));
    }

    #[test]
    fn portal_uri_to_path() {
        assert_eq!(file_uri_path("file:///home/a/My%20Pics").as_deref(), Some("/home/a/My Pics"));
        assert_eq!(file_uri_path("file://localhost/x").as_deref(), Some("/x"));
        assert_eq!(file_uri_path("http://x/y"), None);
    }
}
