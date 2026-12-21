//! The iOS-style toggle (`input[type=checkbox]`, `style.css:603-640`).

use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::{
    Animation, AnimationExt, App, BoxShadow, ClickEvent, ElementId, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, Rgba, StatefulInteractiveElement, Styled, Window, div, point, px,
};

use crate::ui::theme::*;

/// Knob offset from the outer edge: 2 px `left` inside a 1 px border.
pub const KNOB_X_OFF: f32 = 3.0;
pub const KNOB_TRAVEL: f32 = 16.0;

pub fn knob_x(checked: bool) -> f32 {
    KNOB_X_OFF + if checked { KNOB_TRAVEL } else { 0.0 }
}

/// Progress of the 0.2 s `cubic-bezier(0.4, 0, 0.2, 1)` transition at `t` in 0..=1.
pub fn ease(t: f32) -> f32 {
    // Solve x(s) = t for the bezier (0,0)(0.4,0)(0.2,1)(1,1), then evaluate y(s).
    let t = t.clamp(0.0, 1.0);
    let bez = |a: f32, b: f32, s: f32| {
        let u = 1.0 - s;
        3.0 * u * u * s * a + 3.0 * u * s * s * b + s * s * s
    };
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if bez(0.4, 0.2, mid) < t { lo = mid } else { hi = mid }
    }
    bez(0.0, 1.0, (lo + hi) / 2.0)
}

/// Component-wise blend of two premultiplied colours (CSS transitions interpolate premultiplied).
pub fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let (pa, pb) = (a.a, b.a);
    let alpha = pa + (pb - pa) * t;
    let ch = |x: f32, y: f32| {
        let v = x * pa + (y * pb - x * pa) * t;
        if alpha > 0.0 { v / alpha } else { 0.0 }
    };
    Rgba { r: ch(a.r, b.r), g: ch(a.g, b.g), b: ch(a.b, b.b), a: alpha }
}

/// What the switch looks like at `p` (0 = unchecked, 1 = checked).
fn frame(p: f32) -> (Rgba, Rgba, Rgba, Rgba, f32) {
    let bg = mix(SURFACE_STRONG, ACCENT, p);
    let border = mix(BORDER_STRONG, ACCENT, p);
    let glow = mix(rgba(67, 56, 202, 0.0), rgba(67, 56, 202, 0.5), p);
    let knob = mix(TEXT_MUTED, BG_BASE, p);
    (bg, border, glow, knob, knob_x(false) + (knob_x(true) - knob_x(false)) * p)
}

fn shadow(c: Rgba) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: c.into(),
        offset: point(px(0.), px(0.)),
        blur_radius: crate::ui::theme::css_blur(12.),
        spread_radius: px(0.),
        inset: false,
    }]
}

/// The 36x20 switch. Clicking calls `on_toggle(!checked)`; the knob and colours animate over
/// 200 ms when `checked` changes (not on first paint).
pub fn switch(
    id: impl Into<ElementId>,
    checked: bool,
    on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    Switch { id: id.into(), checked, on_toggle: Box::new(on_toggle) }
}

#[derive(IntoElement)]
struct Switch {
    id: ElementId,
    checked: bool,
    on_toggle: Box<Toggle>,
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Switch { id, checked, on_toggle } = self;
        // (last checked value, number of changes seen): the count keys the animation so each
        // change replays it, and 0 means "never changed" so first paint is static.
        let state = window.use_keyed_state(gpui::SharedString::from(format!("{id}-state")), cx, |_, _| (checked, 0u32));
        let (last, gen_) = *state.read(cx);
        let gen_ = if last != checked {
            state.update(cx, |s, _| *s = (checked, gen_ + 1));
            gen_ + 1
        } else {
            gen_
        };
        let on_toggle = Rc::new(on_toggle);
        let click: Click = Rc::new(move |window, cx| on_toggle(!checked, window, cx));
        if gen_ == 0 {
            body(id, if checked { 1.0 } else { 0.0 }, click).into_any_element()
        } else {
            let el = body(id.clone(), if checked { 1.0 } else { 0.0 }, click.clone());
            el.with_animation(
                (gpui::SharedString::from(format!("{id}-anim")), gen_ as usize),
                Animation::new(Duration::from_millis(200)).with_easing(ease),
                move |_, t| body(id.clone(), if checked { t } else { 1.0 - t }, click.clone()),
            )
            .into_any_element()
        }
    }
}

type Toggle = dyn Fn(bool, &mut Window, &mut App);
type Click = Rc<dyn Fn(&mut Window, &mut App)>;

fn body(id: ElementId, p: f32, click: Click) -> gpui::Stateful<gpui::Div> {
    let (bg, border, glow, knob, x) = frame(p);
    div()
        .id(id)
        .relative()
        .flex_none()
        .w(px(36.))
        .h(px(20.))
        .rounded(px(20.))
        .border_1()
        .border_color(border)
        .bg(bg)
        .cursor_pointer()
        .when(glow.a > 0.0, |d| d.shadow(shadow(glow)))
        .on_click(move |_: &ClickEvent, window, cx| click(window, cx))
        .child(div().absolute().top(px(2.)).left(px(x - 1.)).size(px(14.)).rounded_full().bg(knob))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knob_positions() {
        assert_eq!(knob_x(false), 3.0);
        assert_eq!(knob_x(true), 19.0);
    }

    #[test]
    fn ease_is_the_css_curve() {
        assert!(ease(0.0).abs() < 1e-4);
        assert!((ease(1.0) - 1.0).abs() < 1e-4);
        // cubic-bezier(0.4,0,0.2,1) at x=0.5 gives y = 0.7756 (solved independently in Python).
        assert!((ease(0.5) - 0.7756).abs() < 0.002, "{}", ease(0.5));
        assert!(ease(0.25) < ease(0.5));
    }
}
