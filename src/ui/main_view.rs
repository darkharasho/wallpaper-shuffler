//! The window's root view: title bar over the scrolling `app-shell`.

use gpui::{
    App, ClickEvent, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, ScrollHandle, StatefulInteractiveElement, Styled, Window, div, px, relative,
};

use super::geometry::shell_padding_x;
use super::scrollbar::{self, page_scrollbar};
use super::theme::{BG_BASE, TEXT_MAIN, rem, ui_font};
use super::titlebar::{resize_edges, titlebar};
use crate::ipc::proto::{Command, WindowMemory};
use crate::window::bounds_memory;
use crate::window::model::ClientModel;

pub struct MainView {
    pub model: Entity<ClientModel>,
    pub scroll: ScrollHandle,
}

impl MainView {
    pub fn new(model: Entity<ClientModel>, memory: &WindowMemory, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |_, _, cx| cx.notify()).detach();
        // Task 14 restores `memory.search` and `memory.scroll_y`.
        let _ = memory;
        Self { model, scroll: ScrollHandle::new() }
    }

    /// What to hand the daemon on close. Task 14 adds the search text.
    pub fn window_memory(&self, window: &Window) -> WindowMemory {
        bounds_memory(window, String::new(), f32::from(-self.scroll.offset().y).max(0.0))
    }

    pub fn detach_and_quit(&mut self, window: &Window, cx: &mut Context<Self>) {
        let memory = self.window_memory(window);
        self.model.read(cx).detach(memory);
        cx.quit();
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .pt(px(24.))
                                    .pb(px(24.))
                                    .pl(px(pad_x))
                                    .pr(px(pad_x + scrollbar_w)),
                            ),
                    )
                    .child(page_scrollbar(&self.scroll)),
            )
            .children(resize_edges(window, overflowing))
    }
}
