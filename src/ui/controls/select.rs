//! The dropdown (`select`, `style.css:703-740`): a box like the number input with a chevron, and
//! a popup shaped like the one Chromium draws in Electron v2.2.0 (measured: 1 px #858585 border,
//! 24 px rows, text inset 12 px, the hovered or selected row `#99c8ff` with `#3b3b3b` text).

use gpui::prelude::FluentBuilder;
use gpui::{
    Anchor, Bounds, ClickEvent, Context, CursorStyle, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, LineCap, LineJoin, MouseButton, MouseDownEvent, ParentElement,
    PathBuilder, PathStyle, Pixels, Render, SharedString, StatefulInteractiveElement,
    StrokeOptions, Styled, Window, anchored, canvas, deferred, div, point, px,
};

use crate::ui::theme::*;

/// The value a closed select moves to on Up (`dir < 0`) or Down (`dir > 0`); `None` at an end.
pub fn step_value<T: Copy + PartialEq>(options: &[(T, &str)], value: T, dir: i32) -> Option<T> {
    let at = options.iter().position(|(v, _)| *v == value);
    let next = match (at, dir.signum()) {
        (_, 0) => return None,
        (Some(i), 1) => i + 1,
        (Some(i), _) => i.checked_sub(1)?,
        // Not an option: Down lands on the first one, Up on nothing.
        (None, 1) => 0,
        (None, _) => return None,
    };
    options.get(next).map(|(v, _)| *v)
}

/// Native popup colours.
const POPUP_BORDER: gpui::Rgba = rgba(0x85, 0x85, 0x85, 1.0);
const POPUP_HIGHLIGHT: gpui::Rgba = rgba(0x99, 0xc8, 0xff, 1.0);
const POPUP_HIGHLIGHT_TEXT: gpui::Rgba = rgba(0x3b, 0x3b, 0x3b, 1.0);
const ROW_H: f32 = 24.0;

pub struct Select<T: Copy + PartialEq + 'static> {
    pub options: Vec<(T, SharedString)>,
    pub value: T,
    pub open: bool,
    /// The row the popup highlights (hover or keyboard).
    highlighted: usize,
    focus: FocusHandle,
    bounds: Bounds<Pixels>,
    id: SharedString,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectEvent<T> {
    Change(T),
}

impl<T: Copy + PartialEq + 'static> EventEmitter<SelectEvent<T>> for Select<T> {}

impl<T: Copy + PartialEq + 'static> Select<T> {
    pub fn new(
        id: impl Into<SharedString>,
        options: Vec<(T, SharedString)>,
        value: T,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            options,
            value,
            open: false,
            highlighted: 0,
            focus: cx.focus_handle().tab_stop(true),
            bounds: Bounds::default(),
            id: id.into(),
        }
    }

    fn index(&self) -> Option<usize> {
        self.options.iter().position(|(v, _)| *v == self.value)
    }

    /// Set from outside (no event).
    pub fn set_value(&mut self, value: T, cx: &mut Context<Self>) {
        if self.value != value {
            self.value = value;
            cx.notify();
        }
    }

    fn label(&self) -> SharedString {
        self.index()
            .map(|i| self.options[i].1.clone())
            .unwrap_or_default()
    }

    fn choose(&mut self, value: T, cx: &mut Context<Self>) {
        self.open = false;
        if value != self.value {
            self.value = value;
            cx.emit(SelectEvent::Change(value));
        }
        cx.notify();
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        self.open = !self.open;
        self.highlighted = self.index().unwrap_or(0);
        cx.notify();
    }

    fn key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        if self.open {
            let last = self.options.len().saturating_sub(1);
            match key {
                "down" => self.highlighted = (self.highlighted + 1).min(last),
                "up" => self.highlighted = self.highlighted.saturating_sub(1),
                "home" => self.highlighted = 0,
                "end" => self.highlighted = last,
                "enter" | "space" => {
                    if let Some((v, _)) = self.options.get(self.highlighted) {
                        let v = *v;
                        self.choose(v, cx);
                    }
                    return true;
                }
                "escape" => self.open = false,
                // Tab closes the popup and moves on.
                "tab" => {
                    self.open = false;
                    cx.notify();
                    return false;
                }
                _ => return false,
            }
            cx.notify();
            return true;
        }
        match key {
            "down" | "up" => {
                let opts: Vec<(T, &str)> =
                    self.options.iter().map(|(v, s)| (*v, s.as_ref())).collect();
                if let Some(v) = step_value(&opts, self.value, if key == "down" { 1 } else { -1 }) {
                    self.choose(v, cx);
                }
                true
            }
            "enter" | "space" => {
                self.toggle(cx);
                true
            }
            _ => false,
        }
    }
}

impl<T: Copy + PartialEq + 'static> Focusable for Select<T> {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

/// `polyline points='3 5 6 8 9 5'` in a 12x12 box, stroke #a1a1aa 2 px, round caps and joins.
fn chevron(bounds: Bounds<Pixels>, window: &mut Window) {
    let o = bounds.origin;
    let mut b = PathBuilder::stroke(px(2.)).with_style(PathStyle::Stroke(StrokeOptions {
        line_width: 2.0,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    }));
    b.move_to(point(o.x + px(3.), o.y + px(5.)));
    b.line_to(point(o.x + px(6.), o.y + px(8.)));
    b.line_to(point(o.x + px(9.), o.y + px(5.)));
    if let Ok(p) = b.build() {
        window.paint_path(p, TEXT_MUTED);
    }
}

impl<T: Copy + PartialEq + 'static> Render for Select<T> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let focused = self.focus.is_focused(window) || self.open;
        let bounds = self.bounds;
        let label = self.label();
        let highlighted = self.highlighted;
        let id = self.id.clone();
        let popup = self.open.then(|| {
            let rows = self.options.iter().enumerate().map(|(i, (v, text))| {
                let v = *v;
                let hot = i == highlighted;
                div()
                    .id(SharedString::from(format!("{id}-opt-{i}")))
                    .h(px(ROW_H))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .text_size(px(14.))
                    .line_height(px(ROW_H))
                    .text_color(if hot { POPUP_HIGHLIGHT_TEXT } else { TEXT_MAIN })
                    .when(hot, |d| d.bg(POPUP_HIGHLIGHT))
                    .cursor(CursorStyle::Arrow)
                    .on_mouse_move(cx.listener(move |s, _, _, cx| {
                        if s.highlighted != i {
                            s.highlighted = i;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| s.choose(v, cx)))
                    .child(text.clone())
            });
            deferred(
                anchored()
                    .anchor(Anchor::TopLeft)
                    .position(point(bounds.origin.x, bounds.origin.y + bounds.size.height))
                    .snap_to_window_with_margin(px(4.))
                    .child(
                        div()
                            .w(bounds.size.width)
                            .bg(BG_BASE)
                            .border_1()
                            .border_color(POPUP_BORDER)
                            .occlude()
                            .on_mouse_down_out(cx.listener(move |s, ev: &MouseDownEvent, _, cx| {
                                // A press on the box itself is the box's toggle.
                                if !s.bounds.contains(&ev.position) {
                                    s.open = false;
                                    cx.notify();
                                }
                            }))
                            .children(rows),
                    ),
            )
            .priority(1)
        });
        div()
            .relative()
            .w_full()
            .child(
                div()
                    .id(SharedString::from(format!("{id}-box")))
                    .relative()
                    .flex()
                    .items_center()
                    .w_full()
                    .py(px(8.))
                    .pl(px(12.))
                    .pr(px(32.))
                    .bg(BG_BASE)
                    .border_1()
                    .border_color(if focused { TEXT_MUTED } else { BORDER })
                    .rounded(px(6.))
                    .text_size(px(14.))
                    .line_height(px(21.))
                    .text_color(TEXT_MAIN)
                    .cursor(CursorStyle::Arrow)
                    .track_focus(&self.focus)
                    .tab_stop(true)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|s, _, window, cx| {
                            window.focus(&s.focus, cx);
                            s.toggle(cx);
                        }),
                    )
                    .on_key_down(cx.listener(|s, ev: &gpui::KeyDownEvent, _, cx| {
                        if s.key(ev.keystroke.key.as_str(), cx) {
                            cx.stop_propagation();
                        }
                    }))
                    .child(div().flex_1().child(label))
                    .child(
                        canvas(
                            |b, _, _| b,
                            |_, b, window, _| {
                                // `background-position: right 12px center`, 12x12: this canvas is
                                // the padding box's right 24 px.
                                let icon = Bounds::new(
                                    point(b.origin.x, b.origin.y + (b.size.height - px(12.)) / 2.0),
                                    gpui::size(px(12.), px(12.)),
                                );
                                chevron(icon, window);
                            },
                        )
                        .absolute()
                        // 12 px from the padding edge: the canvas spans the padding box's right 24 px.
                        .right(px(0.))
                        .top(px(0.))
                        .bottom(px(0.))
                        .w(px(24.)),
                    ),
            )
            .child(
                canvas(
                    {
                        let view = view.clone();
                        move |b, _, cx| {
                            view.update(cx, |s, _| s.bounds = b);
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .children(popup)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_keyboard() {
        let o = [(1, "a"), (2, "b"), (3, "c")];
        assert_eq!(step_value(&o, 1, 1), Some(2));
        assert_eq!(step_value(&o, 2, 1), Some(3));
        assert_eq!(step_value(&o, 3, 1), None);
        assert_eq!(step_value(&o, 1, -1), None);
        assert_eq!(step_value(&o, 3, -1), Some(2));
        // A value that is not an option behaves like "before the first".
        assert_eq!(step_value(&o, 9, 1), Some(1));
        assert_eq!(step_value(&o, 9, -1), None);
        assert_eq!(step_value::<i32>(&[], 1, 1), None);
    }
}
