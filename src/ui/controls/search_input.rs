//! The gallery filter (`input#search-input[type=search]`, `style.css:703-722`): a `TextInput` in
//! the number input's shell, with Chromium's clear (x) button while the field has text.

use gpui::prelude::FluentBuilder;
use gpui::{
    AppContext, Context, CursorStyle, Entity, EventEmitter, Focusable, InteractiveElement, IntoElement,
    MouseButton, ParentElement, PathBuilder, Render, StatefulInteractiveElement, Styled, Subscription,
    Window, canvas, div, point, px,
};

use super::text_input::{InputEvent, TextInput};
use crate::ui::theme::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchEvent {
    /// Every edit (typing, paste, clear): the new text.
    Changed(String),
}

pub struct SearchInput {
    input: Entity<TextInput>,
    hovered: bool,
    _subs: Vec<Subscription>,
}

impl EventEmitter<SearchEvent> for SearchInput {}

impl SearchInput {
    pub fn new(placeholder: &'static str, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextInput::new(placeholder, cx));
        let subs = vec![
            cx.subscribe(&input, |_, input, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Changed) {
                    cx.emit(SearchEvent::Changed(input.read(cx).text().to_string()));
                    cx.notify();
                }
            }),
            cx.observe(&input, |_, _, cx| cx.notify()),
        ];
        Self { input, hovered: false, _subs: subs }
    }

    pub fn text(&self, cx: &gpui::App) -> String {
        self.input.read(cx).text().to_string()
    }

    /// Restore remembered text (no event; the owner already knows).
    pub fn set_text_silent(&mut self, text: &str, cx: &mut Context<Self>) {
        self.input.update(cx, |t, cx| t.set_text_silent(text.to_string(), cx));
        cx.notify();
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.input.update(cx, |t, cx| t.set_text("", cx));
    }
}

impl Render for SearchInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input = self.input.read(cx);
        let focused = input.is_focused(window);
        let show_clear = !input.text().is_empty() && (self.hovered || focused);
        div()
            .id("search-input")
            .relative()
            .w_full()
            .px(px(12.))
            .py(px(8.))
            .bg(BG_BASE)
            .border_1()
            .border_color(if focused { TEXT_MUTED } else { BORDER })
            .rounded(px(6.))
            .text_size(px(14.))
            .line_height(px(21.))
            .text_color(TEXT_MAIN)
            .on_hover(cx.listener(|s, h: &bool, _, cx| {
                s.hovered = *h;
                cx.notify();
            }))
            .child(self.input.clone())
            .when(show_clear, |d| {
                d.child(
                    div()
                        .id("search-clear")
                        .absolute()
                        .right(px(12.))
                        .top(px(12.))
                        .w(px(16.))
                        .h(px(16.))
                        .cursor(CursorStyle::Arrow)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|s, _, window, cx| {
                                s.clear(window, cx);
                                cx.stop_propagation();
                            }),
                        )
                        .child(
                            canvas(
                                |_, _, _| {},
                                |b, _, window, _| {
                                    // Chromium's cancel button: a white "x", 10x10 px, strokes 2 px
                                    // (measured in Electron v2.2.0), 3 px inside the hit area.
                                    let c = rgba(255, 255, 255, 1.0);
                                    let (x0, y0) = (b.origin.x + px(4.), b.origin.y + px(4.));
                                    let (x1, y1) = (b.origin.x + px(12.), b.origin.y + px(12.));
                                    for (a, z) in [
                                        (point(x0, y0), point(x1, y1)),
                                        (point(x0, y1), point(x1, y0)),
                                    ] {
                                        let mut p = PathBuilder::stroke(px(2.));
                                        p.move_to(a);
                                        p.line_to(z);
                                        if let Ok(p) = p.build() {
                                            window.paint_path(p, c);
                                        }
                                    }
                                },
                            )
                            .absolute()
                            .size_full(),
                        ),
                )
            })
    }
}
