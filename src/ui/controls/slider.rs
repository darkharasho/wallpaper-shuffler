//! The frequency slider (`input[type=range]`, `style.css:660-700`), measured on Electron v2.2.0:
//! the box is 20 px tall with Chromium's 2 px margin (24 px of layout); the track is 4 px in
//! total (1 px border, border-box), 8 px below the box top; the thumb is 14 px, 5 px above the
//! track's top edge, and travels inside the track's content box (the box minus its 1 px
//! borders), so its left edge runs from box+1 to box+width-1-14. Keyboard focus draws Chromium's
//! 2 px white ring around the box.

use gpui::prelude::FluentBuilder;
use gpui::{
    Bounds, BoxShadow, Context, CursorStyle, DispatchPhase, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, Render, Styled, Window, canvas, div, point, px,
};

use crate::ui::theme::*;

/// The thumb's diameter.
pub const THUMB: f32 = 14.0;
/// `style.css`: `min="1" max="1440"`.
pub const MIN: i64 = 1;
pub const MAX: i64 = 1440;

pub struct Slider {
    pub value: i64,
    pub min: i64,
    pub max: i64,
    pub dragging: bool,
    focus: FocusHandle,
    /// Outer box from the last paint.
    bounds: Bounds<Pixels>,
    /// Distance from the thumb's centre to the pointer when the thumb was grabbed.
    grab_dx: f32,
    /// Value when the press started (a `change` fires on release only if it moved).
    start: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SliderEvent {
    /// `input`: the value moved (while dragging, or per key press).
    Input(i64),
    /// `change`: the interaction ended with a new value.
    Change(i64),
}

impl EventEmitter<SliderEvent> for Slider {}

impl Slider {
    pub fn new(value: i64, min: i64, max: i64, cx: &mut Context<Self>) -> Self {
        Self {
            value: value.clamp(min, max),
            min,
            max,
            dragging: false,
            focus: cx.focus_handle().tab_stop(true),
            bounds: Bounds::default(),
            grab_dx: 0.0,
            start: value,
        }
    }

    /// The frequency slider's value under pointer `x` for a track whose content box starts at
    /// `track_x` and is `track_w` wide: the thumb's centre travels `THUMB / 2` in from each end,
    /// the result is rounded to the step of 1 and clamped to 1..=1440.
    pub fn value_at(x: f32, track_x: f32, track_w: f32) -> i64 {
        Self::value_at_range(x, track_x, track_w, MIN, MAX)
    }

    pub fn value_at_range(x: f32, track_x: f32, track_w: f32, min: i64, max: i64) -> i64 {
        let travel = (track_w - THUMB) as f64;
        if travel <= 0.0 {
            return min;
        }
        let frac = ((x - track_x - THUMB / 2.0) as f64 / travel).clamp(0.0, 1.0);
        (min as f64 + frac * (max - min) as f64).round() as i64
    }

    /// Thumb left edge relative to the track's content box.
    pub fn thumb_left(value: i64, min: i64, max: i64, track_w: f32) -> f32 {
        let frac = if max > min { (value.clamp(min, max) - min) as f32 / (max - min) as f32 } else { 0.0 };
        frac * (track_w - THUMB).max(0.0)
    }

    /// Set from outside (no events); out-of-range values are clamped for display.
    pub fn set_value(&mut self, value: i64, cx: &mut Context<Self>) {
        let v = value.clamp(self.min, self.max);
        if v != self.value {
            self.value = v;
            cx.notify();
        }
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    fn track(&self) -> (f32, f32) {
        (f32::from(self.bounds.origin.x) + 1.0, (f32::from(self.bounds.size.width) - 2.0).max(0.0))
    }

    fn move_to(&mut self, v: i64, cx: &mut Context<Self>) {
        let v = v.clamp(self.min, self.max);
        if v != self.value {
            self.value = v;
            cx.emit(SliderEvent::Input(v));
            cx.notify();
        }
    }

    fn press(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let (tx, tw) = self.track();
        let x = f32::from(ev.position.x);
        let left = tx + Self::thumb_left(self.value, self.min, self.max, tw);
        let centre = left + THUMB / 2.0;
        self.dragging = true;
        self.start = self.value;
        if (x - centre).abs() <= THUMB / 2.0 {
            // Grabbing the thumb keeps its offset from the pointer.
            self.grab_dx = x - centre;
        } else {
            self.grab_dx = 0.0;
            self.move_to(Self::value_at_range(x, tx, tw, self.min, self.max), cx);
        }
        cx.notify();
    }

    fn drag(&mut self, x: f32, cx: &mut Context<Self>) {
        let (tx, tw) = self.track();
        self.move_to(Self::value_at_range(x - self.grab_dx, tx, tw, self.min, self.max), cx);
    }

    fn release(&mut self, cx: &mut Context<Self>) {
        if self.dragging {
            self.dragging = false;
            if self.value != self.start {
                cx.emit(SliderEvent::Change(self.value));
            }
            cx.notify();
        }
    }

    fn key(&mut self, ks: &Keystroke, cx: &mut Context<Self>) -> bool {
        let page = ((self.max - self.min) / 10).max(1);
        let v = match ks.key.as_str() {
            "left" | "down" => self.value - 1,
            "right" | "up" => self.value + 1,
            "pagedown" => self.value - page,
            "pageup" => self.value + page,
            "home" => self.min,
            "end" => self.max,
            _ => return false,
        };
        let before = self.value;
        self.move_to(v, cx);
        if self.value != before {
            cx.emit(SliderEvent::Change(self.value));
        }
        true
    }
}

impl Focusable for Slider {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Slider {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (_, tw) = self.track();
        let tw = if tw > 0.0 { tw } else { 298.0 };
        let left = Self::thumb_left(self.value, self.min, self.max, tw);
        let ring = self.focus.is_focused(window) && window.last_input_was_keyboard();
        let view = cx.entity();
        let cursor = if self.dragging { CursorStyle::ClosedHand } else { CursorStyle::OpenHand };
        // `input[type=range]` has `margin: 2px`: 24 px of layout, the 300 px box overhangs by 2.
        div().relative().w_full().h(px(24.)).flex_none().child(
            div()
                .id("frequency-range")
                .absolute()
                .left(px(2.))
                .top(px(2.))
                .w_full()
                .h(px(20.))
                .track_focus(&self.focus)
                .tab_stop(true)
                .on_mouse_down(MouseButton::Left, cx.listener(|s, ev: &MouseDownEvent, window, cx| s.press(ev, window, cx)))
                .on_key_down(cx.listener(|s, ev: &gpui::KeyDownEvent, _, cx| {
                    if s.key(&ev.keystroke, cx) {
                        cx.stop_propagation();
                    }
                }))
                .child(
                    canvas(
                        {
                            let view = view.clone();
                            move |bounds, _, cx| {
                                view.update(cx, |s, _| s.bounds = bounds);
                            }
                        },
                        {
                            let view = view.clone();
                            move |_, _, window, _| {
                                let v = view.clone();
                                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                                    if phase != DispatchPhase::Bubble {
                                        return;
                                    }
                                    let x = f32::from(ev.position.x);
                                    v.update(cx, |s, cx| {
                                        if s.dragging {
                                            s.drag(x, cx);
                                        }
                                    });
                                });
                                let v = view.clone();
                                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                                    if phase == DispatchPhase::Bubble {
                                        v.update(cx, |s, cx| s.release(cx));
                                    }
                                });
                            }
                        },
                    )
                    .absolute()
                    .size_full(),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(8.))
                        .left_0()
                        .w_full()
                        .h(px(4.))
                        .rounded(px(2.))
                        .border_1()
                        .border_color(BORDER)
                        .bg(SURFACE_STRONG),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(3.))
                        .left(px(1. + left.round()))
                        .size(px(THUMB))
                        .rounded_full()
                        .bg(TEXT_MAIN)
                        .cursor(cursor)
                        .shadow(vec![BoxShadow {
                            color: rgba(0, 0, 0, 0.5).into(),
                            offset: point(px(0.), px(1.)),
                            blur_radius: crate::ui::theme::css_blur(3.),
                            spread_radius: px(0.),
                            inset: false,
                        }]),
                )
                .when(ring, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(-1.))
                            .left(px(-1.))
                            .w_full()
                            .h(px(22.))
                            .rounded(px(4.))
                            .border_2()
                            .border_color(rgba(255, 255, 255, 1.0)),
                    )
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_value_from_x() {
        // Track ends map to the extremes; the thumb centre travels 7 px in from each side.
        assert_eq!(Slider::value_at(100.0, 100.0, 300.0), 1);
        assert_eq!(Slider::value_at(400.0, 100.0, 300.0), 1440);
        assert_eq!(Slider::value_at(107.0, 100.0, 300.0), 1);
        assert_eq!(Slider::value_at(393.0, 100.0, 300.0), 1440);
        // Midpoint rounds to the nearest step.
        assert_eq!(Slider::value_at(250.0, 100.0, 300.0), 721);
        // Quarter: 1 + 0.25 * 1439 = 360.75 -> 361.
        assert_eq!(Slider::value_at(100.0 + 7.0 + 0.25 * 286.0, 100.0, 300.0), 361);
        // Outside the track clamps.
        assert_eq!(Slider::value_at(-50.0, 100.0, 300.0), 1);
        assert_eq!(Slider::value_at(9999.0, 100.0, 300.0), 1440);
        // A degenerate track never divides by zero.
        assert_eq!(Slider::value_at(5.0, 0.0, 0.0), 1);
    }

    #[test]
    fn thumb_position_matches_electron() {
        // Measured: content box 298 wide, thumb left 0 at value 1, 284 at 1440, 5.7 at 30.
        assert_eq!(Slider::thumb_left(1, 1, 1440, 298.0), 0.0);
        assert_eq!(Slider::thumb_left(1440, 1, 1440, 298.0), 284.0);
        assert!((Slider::thumb_left(30, 1, 1440, 298.0) - 5.72).abs() < 0.01);
        // Values beyond the range pin the thumb at the end.
        assert_eq!(Slider::thumb_left(2000, 1, 1440, 298.0), 284.0);
    }
}
