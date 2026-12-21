//! The page scrollbar: Chromium's classic 8px bar with a transparent track and a rounded thumb
//! (`::-webkit-scrollbar` in `style.css`).

use gpui::{
    Bounds, DispatchPhase, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, ScrollHandle, Styled, canvas, point, px, size,
};

use super::theme::rgba;

pub const WIDTH: f32 = 8.0;
const MIN_THUMB: f32 = 20.0;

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
            let track_h = f32::from(bounds.size.height);
            let offset = (-f32::from(handle.offset().y)).clamp(0.0, max);
            let (top, height) = thumb_metrics(track_h, max, offset);
            let thumb = Bounds::new(
                point(bounds.origin.x, bounds.origin.y + px(top)),
                size(bounds.size.width, px(height)),
            );
            let (hover, dragging) = {
                let s = state.read(cx);
                (s.hover, s.grab.is_some())
            };
            let alpha = if hover || dragging { 0.25 } else { 0.15 };
            window.paint_quad(gpui::quad(
                thumb,
                px(4.),
                rgba(255, 255, 255, alpha),
                0.,
                gpui::transparent_black(),
                gpui::BorderStyle::default(),
            ));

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
                if thumb.contains(&ev.position) {
                    st.update(cx, |s, _| s.grab = Some(ev.position.y - thumb.origin.y));
                } else {
                    // Track click: one viewport up or down, like a classic scrollbar.
                    let page = bounds.size.height;
                    let cur = h.offset();
                    let down = ev.position.y > thumb.origin.y;
                    let y = (cur.y + if down { -page } else { page }).clamp(-h.max_offset().y, px(0.));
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
                    let want = f32::from(ev.position.y - grab - bounds.origin.y);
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
