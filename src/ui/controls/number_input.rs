//! The minutes field (`input[type=number]`, `style.css:703-722`): a `TextInput` that accepts
//! `0-9 + - . e E`, is rewritten to `normalize_minutes_input` on each keystroke (as v2.2.0's
//! `syncFrequencyDisplays` does), steps with Up/Down (clamped 1..=1440) and shows Chromium's
//! spin buttons (15x20 px, `#424242`, white 7x4 triangles) while hovered or focused.

use gpui::prelude::FluentBuilder;
use gpui::{
    AppContext, Context, CursorStyle, Entity, EventEmitter, Focusable, InteractiveElement,
    IntoElement, MouseButton, ParentElement, PathBuilder, Render, StatefulInteractiveElement,
    Styled, Subscription, Window,
    canvas, div, point, px,
};

use super::slider::{MAX, MIN};
use super::text_input::{InputEvent, TextInput};
use crate::ui::theme::*;

/// `Math.max(1, Number.parseInt(text, 10) || 1)`.
pub fn normalize_minutes_input(text: &str) -> i64 {
    parse_int(text).max(1)
}

/// `Number.parseInt(text, 10) || 1` before the `max`: 0 for anything without leading digits
/// (JS `NaN || 1` and `0 || 1` both give 1), saturating at `i64::MAX`.
fn parse_int(text: &str) -> i64 {
    let t = text.trim_start();
    let (neg, rest) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let digits: &str = &rest[..rest.bytes().take_while(u8::is_ascii_digit).count()];
    if digits.is_empty() {
        return 0;
    }
    let n = digits.parse::<i64>().unwrap_or(i64::MAX);
    if neg { -n } else { n }
}

/// `input[type=number]` accepts these characters only.
fn accepts(c: char) -> bool {
    c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | 'e' | 'E')
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberEvent {
    /// `input`: the text changed (already normalized).
    Input(i64),
    /// `change`: Enter, blur or a step with a new value.
    Change(i64),
}

pub struct NumberInput {
    input: Entity<TextInput>,
    hovered: bool,
    /// Text at the last `change` (or set from outside).
    committed: String,
    _subs: Vec<Subscription>,
}

impl EventEmitter<NumberEvent> for NumberInput {}

impl NumberInput {
    pub fn new(value: i64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            let mut t = TextInput::new("", cx).filter(accepts);
            t.set_text_silent(value.to_string(), cx);
            t
        });
        let focus = input.read(cx).focus_handle(cx);
        let subs = vec![
            cx.subscribe(&input, |this, input, ev: &InputEvent, cx| match ev {
                InputEvent::Changed => {
                    let text = input.read(cx).text().to_string();
                    let v = normalize_minutes_input(&text);
                    let norm = v.to_string();
                    if text != norm {
                        input.update(cx, |t, cx| t.set_text_silent(norm, cx));
                    }
                    cx.emit(NumberEvent::Input(v));
                    cx.notify();
                }
                InputEvent::Submit => this.commit(cx),
                InputEvent::Up => this.step(1, cx),
                InputEvent::Down => this.step(-1, cx),
            }),
            cx.on_blur(&focus, window, |this, _, cx| this.commit(cx)),
        ];
        Self { input, hovered: false, committed: value.to_string(), _subs: subs }
    }

    pub fn text(&self, cx: &gpui::App) -> String {
        self.input.read(cx).text().to_string()
    }

    pub fn is_focused(&self, window: &Window, cx: &gpui::App) -> bool {
        self.input.read(cx).is_focused(window)
    }

    /// Set from outside (no events).
    pub fn set_value(&mut self, value: i64, cx: &mut Context<Self>) {
        let s = value.to_string();
        self.committed = s.clone();
        self.input.update(cx, |t, cx| t.set_text_silent(s, cx));
        cx.notify();
    }

    /// Same, but only the text shown changes: the `change` baseline stays (live sync while
    /// typing or dragging).
    pub fn show_value(&mut self, value: i64, cx: &mut Context<Self>) {
        self.input.update(cx, |t, cx| t.set_text_silent(value.to_string(), cx));
        cx.notify();
    }

    fn commit(&mut self, cx: &mut Context<Self>) {
        let text = self.text(cx);
        if text != self.committed {
            self.committed = text.clone();
            cx.emit(NumberEvent::Change(normalize_minutes_input(&text)));
        }
    }

    fn step(&mut self, dir: i64, cx: &mut Context<Self>) {
        let v = (normalize_minutes_input(&self.text(cx)) + dir).clamp(MIN, MAX);
        self.input.update(cx, |t, cx| t.set_text_silent(v.to_string(), cx));
        cx.emit(NumberEvent::Input(v));
        self.committed = v.to_string();
        cx.emit(NumberEvent::Change(v));
        cx.notify();
    }
}

impl Render for NumberInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.is_focused(window, cx);
        let show_spin = self.hovered || focused;
        let focus = self.input.read(cx).focus_handle(cx);
        let half = |id: &'static str, dir: i64, top: f32| {
            let focus = focus.clone();
            div()
                .id(id)
                .absolute()
                .left_0()
                .top(px(top))
                .w_full()
                .h(px(10.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, _, window, cx| {
                        window.focus(&focus, cx);
                        s.step(dir, cx);
                        cx.stop_propagation();
                    }),
                )
        };
        div()
            .id("frequency-input")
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
            .when(show_spin, |d| {
                d.child(
                    div()
                        .absolute()
                        .right(px(12.))
                        .top(px(8.))
                        .w(px(15.))
                        .h(px(20.))
                        .bg(rgba(0x42, 0x42, 0x42, 1.0))
                        .cursor(CursorStyle::Arrow)
                        .child(
                            canvas(
                                |_, _, _| {},
                                |b, _, window, _| {
                                    // 7x4 triangles, 4 px below the top and 3 px above the bottom
                                    // (measured in Electron v2.2.0).
                                    let cx_mid = b.origin.x + px(7.5);
                                    let tri = |tip: gpui::Pixels, base: gpui::Pixels| {
                                        let mut p = PathBuilder::fill();
                                        p.move_to(point(cx_mid, tip));
                                        p.line_to(point(cx_mid + px(3.5), base));
                                        p.line_to(point(cx_mid - px(3.5), base));
                                        p.close();
                                        p.build().ok()
                                    };
                                    let white = rgba(255, 255, 255, 1.0);
                                    if let Some(p) = tri(b.origin.y + px(4.), b.origin.y + px(8.)) {
                                        window.paint_path(p, white);
                                    }
                                    if let Some(p) = tri(b.origin.y + px(17.), b.origin.y + px(13.)) {
                                        window.paint_path(p, white);
                                    }
                                },
                            )
                            .absolute()
                            .size_full(),
                        )
                        .child(half("freq-up", 1, 0.))
                        .child(half("freq-down", -1, 10.)),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_minutes() {
        assert_eq!(normalize_minutes_input(""), 1);
        assert_eq!(normalize_minutes_input("0"), 1);
        assert_eq!(normalize_minutes_input("-5"), 1);
        assert_eq!(normalize_minutes_input("45x"), 45);
        assert_eq!(normalize_minutes_input("2000"), 2000);
        assert_eq!(normalize_minutes_input("  12"), 12);
        assert_eq!(normalize_minutes_input("+7"), 7);
        assert_eq!(normalize_minutes_input("1e3"), 1);
        assert_eq!(normalize_minutes_input("."), 1);
        assert_eq!(normalize_minutes_input("99999999999999999999999"), i64::MAX);
    }

    #[test]
    fn number_field_accepts_only_number_characters() {
        assert!("0123456789+-.eE".chars().all(accepts));
        assert!(!"x 、/".chars().any(accepts));
    }
}
