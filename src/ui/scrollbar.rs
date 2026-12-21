//! The page scrollbar, matching what Electron v2.2.0 actually renders. `style.css` sets
//! `scrollbar-color` and `scrollbar-width: thin` on `:root`, which current Chromium lets override
//! the `::-webkit-scrollbar` rules. Measured headlessly in the 1380x920 reference with 24 images:
//! - layout width reserved while overflowing: 15 px (track), content box shrinks by that much;
//! - transparent track; arrow buttons 15 px tall at both ends with a 7x4 px filled triangle
//!   (rows of 1/3/5/7 px) 6 px below the top button's top and 4 px below the bottom button's top, colour = idle thumb colour (51,51,51), no
//!   visible hover change;
//! - thumb: 11 px wide, inset 2 px each side, square corners, starts below the top arrow and ends
//!   above the bottom arrow, idle rgba(255,255,255,0.2) = (51,51,51), hovered (225,225,226);
//! - not measurable in the reference: minimum thumb length (20 px assumed), pressed colour
//!   (the hover colour is used), key-repeat on the arrows (single 40 px step per click).

use gpui::{
    Bounds, DispatchPhase, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, ScrollHandle, Styled, canvas, point, px, size,
};

use super::theme::rgba;
use gpui::{PathBuilder, Rgba};

pub const WIDTH: f32 = 15.0;
/// Height of each arrow button.
pub const ARROW: f32 = 15.0;
const THUMB_W: f32 = 11.0;
const THUMB_INSET: f32 = 2.0;
const MIN_THUMB: f32 = 20.0;
/// Scroll distance of one arrow click (Chromium's line step).
const STEP: f32 = 40.0;
const THUMB_IDLE: Rgba = rgba(255, 255, 255, 0.2);
const THUMB_HOVER: Rgba = Rgba { r: 225.0 / 255.0, g: 225.0 / 255.0, b: 226.0 / 255.0, a: 1.0 };

#[derive(Default)]
struct DragState {
    hover: bool,
    /// Distance from the thumb's top to the grabbed point.
    grab: Option<Pixels>,
}

/// Pure thumb geometry: `(top, height)` inside a track of `track_h` for a page that scrolls
/// `max` further and currently sits `offset` (0..=max) down.
pub fn thumb_metrics(track_h: f32, max: f32, offset: f32) -> (f32, f32) {
    let content = track_h + max;
    let height = (track_h * track_h / content).clamp(MIN_THUMB.min(track_h), track_h);
    let frac = if max > 0.0 { (offset / max).clamp(0.0, 1.0) } else { 0.0 };
    (frac * (track_h - height), height)
}

/// Overlay for the scroll viewport; draws nothing while the content fits.
pub fn page_scrollbar(handle: &ScrollHandle) -> impl IntoElement {
    let handle = handle.clone();
    canvas(
        |bounds, window, cx| {
            let state = window.use_keyed_state("page-scrollbar", cx, |_, _| DragState::default());
            (bounds, state)
        },
        move |_, (bounds, state), window, cx| {
            let max = f32::from(handle.max_offset().y);
            if max <= 0.0 {
                return;
            }
            // The thumb runs between the two arrow buttons.
            let track = Bounds::new(
                point(bounds.origin.x, bounds.origin.y + px(ARROW)),
                size(bounds.size.width, bounds.size.height - px(2. * ARROW)),
            );
            let track_h = f32::from(track.size.height);
            let offset = (-f32::from(handle.offset().y)).clamp(0.0, max);
            let (top, height) = thumb_metrics(track_h, max, offset);
            let thumb = Bounds::new(
                point(track.origin.x + px(THUMB_INSET), track.origin.y + px(top)),
                size(px(THUMB_W), px(height)),
            );
            let (hover, dragging) = {
                let s = state.read(cx);
                (s.hover, s.grab.is_some())
            };
            let color: Rgba = if hover || dragging { THUMB_HOVER } else { THUMB_IDLE };
            window.paint_quad(gpui::fill(thumb, color));
            // Arrow glyphs: 7 px wide, 4 px tall, centred in their buttons.
            let cx_mid = bounds.origin.x + bounds.size.width / 2.0;
            let tri = |top_y: Pixels, up: bool| {
                let (tip, base) = if up { (top_y, top_y + px(4.)) } else { (top_y + px(4.), top_y) };
                let mut b = PathBuilder::fill();
                b.move_to(point(cx_mid, tip));
                b.line_to(point(cx_mid + px(3.5), base));
                b.line_to(point(cx_mid - px(3.5), base));
                b.close();
                b.build().ok()
            };
            // Chromium puts the glyphs 6 px below the top and 4 px below the bottom button's top.
            if let Some(p) = tri(bounds.origin.y + px(6.), true) {
                window.paint_path(p, THUMB_IDLE);
            }
            if let Some(p) = tri(bounds.origin.y + bounds.size.height - px(ARROW) + px(4.), false) {
                window.paint_path(p, THUMB_IDLE);
            }

            let h = handle.clone();
            let st = state.clone();
            window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || ev.button != MouseButton::Left {
                    return;
                }
                if !bounds.contains(&ev.position) {
                    return;
                }
                cx.stop_propagation();
                let cur = h.offset();
                let limit = -h.max_offset().y;
                if ev.position.y < bounds.origin.y + px(ARROW) {
                    h.set_offset(point(cur.x, (cur.y + px(STEP)).clamp(limit, px(0.))));
                } else if ev.position.y > bounds.origin.y + bounds.size.height - px(ARROW) {
                    h.set_offset(point(cur.x, (cur.y - px(STEP)).clamp(limit, px(0.))));
                } else if thumb.contains(&ev.position) {
                    st.update(cx, |s, _| s.grab = Some(ev.position.y - thumb.origin.y));
                } else {
                    // Track click: one viewport up or down, like a classic scrollbar.
                    let page = bounds.size.height;
                    let down = ev.position.y > thumb.origin.y;
                    let y = (cur.y + if down { -page } else { page }).clamp(limit, px(0.));
                    h.set_offset(point(cur.x, y));
                }
                window.refresh();
            });
            let h = handle.clone();
            let st = state.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, _, window, cx| {
                let (hovered, grab) = {
                    let s = st.read(cx);
                    (s.hover, s.grab)
                };
                let now = thumb.contains(&ev.position);
                if now != hovered {
                    st.update(cx, |s, _| s.hover = now);
                    window.refresh();
                }
                if let Some(grab) = grab {
                    if ev.pressed_button != Some(MouseButton::Left) {
                        st.update(cx, |s, _| s.grab = None);
                        return;
                    }
                    let room = (track_h - height).max(1.0);
                    let want = f32::from(ev.position.y - grab - track.origin.y);
                    let frac = (want / room).clamp(0.0, 1.0);
                    let cur = h.offset();
                    h.set_offset(point(cur.x, px(-max * frac)));
                    window.refresh();
                }
            });
            let st = state.clone();
            window.on_mouse_event(move |_: &MouseUpEvent, _, window, cx| {
                if st.read(cx).grab.is_some() {
                    st.update(cx, |s, _| s.grab = None);
                    window.refresh();
                }
            });
        },
    )
    .absolute()
    .top_0()
    .right_0()
    .bottom_0()
    .w(px(WIDTH))
}

#[cfg(test)]
mod tests {
    use super::thumb_metrics;

    #[test]
    fn thumb_tracks_scroll_position() {
        // Viewport 800, content 1600: half-height thumb.
        assert_eq!(thumb_metrics(800.0, 800.0, 0.0), (0.0, 400.0));
        assert_eq!(thumb_metrics(800.0, 800.0, 800.0), (400.0, 400.0));
        assert_eq!(thumb_metrics(800.0, 800.0, 400.0), (200.0, 400.0));
        // Very long content: the thumb keeps a minimum length.
        assert_eq!(thumb_metrics(800.0, 1_000_000.0, 0.0).1, 20.0);
    }
}
