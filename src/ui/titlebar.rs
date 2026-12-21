//! Custom title bar (`style.css` "Titlebar", `index.html` `<header class="titlebar">`).

use gpui::{
    AnyElement, BoxShadow, ClickEvent, CursorStyle, Decorations, FontWeight, InteractiveElement,
    IntoElement, MouseButton, ParentElement, PathBuilder, Pixels, ResizeEdge, Rgba, SharedString,
    StatefulInteractiveElement, Styled, Window, WindowControlArea, canvas, div, point, px,
};
use gpui::prelude::FluentBuilder;
use super::controls::tooltip::with_tooltip;

use super::text::tracked;
use super::theme::{
    ACCENT_TEXT, BG_BASE, BORDER, BORDER_STRONG, DANGER, SURFACE_STRONG, TEXT_MAIN, TEXT_MUTED, rgba,
};
use crate::ipc::proto::UpdaterView;

/// Width of the invisible resize band along each edge (client-side decorations).
const EDGE: f32 = 5.0;
/// Title bar height: 48 content + 1 border.
const TITLEBAR_H: f32 = 49.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PillClass {
    Default,
    Checking,
    Ready,
    Error,
    Disabled,
}

/// Label, tooltip and style of the update pill (`renderUpdatePanel` in renderer.js).
pub fn pill(u: &UpdaterView) -> (SharedString, SharedString, PillClass) {
    let percent = u.progress_percent.map(|p| p.round().clamp(0.0, 100.0) as i64);
    let (label, tip, class): (SharedString, SharedString, PillClass) = if !u.is_supported {
        (
            "Updates unavailable".into(),
            "Install a packaged build to check GitHub releases.".into(),
            PillClass::Disabled,
        )
    } else if u.update_downloaded {
        (
            "Restart to update".into(),
            "Restart and install the downloaded update".into(),
            PillClass::Ready,
        )
    } else if let Some(error) = &u.error {
        ("Update error".into(), error.clone().into(), PillClass::Error)
    } else if let Some(p) = percent {
        (format!("{p}%").into(), format!("{p}% downloaded").into(), PillClass::Default)
    } else {
        match u.status.as_str() {
            "App is up to date." => (
                "Up to date".into(),
                "You are already on the latest published release".into(),
                PillClass::Default,
            ),
            "Checking for updates..." => {
                ("Checking...".into(), "Checking for updates".into(), PillClass::Checking)
            }
            "Update available." => {
                ("Downloading...".into(), "Downloading update".into(), PillClass::Default)
            }
            _ => (
                "Check updates".into(),
                "Check GitHub releases for updates".into(),
                PillClass::Default,
            ),
        }
    };
    (label, tip, class)
}


#[derive(Clone, Copy)]
enum Glyph {
    Minimize,
    Maximize,
    Close,
}

/// A 10x10 icon box stroked 1px in the inherited text colour (`currentColor`).
fn icon(glyph: Glyph) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let color = window.text_style().color;
            let o = bounds.origin;
            let p = |x: f32, y: f32| point(o.x + px(x), o.y + px(y));
            let mut b = PathBuilder::stroke(px(1.));
            match glyph {
                // `bottom: 2px; height: 1px; left/right: 0`: the line's centre is at y = 7.5.
                Glyph::Minimize => {
                    b.move_to(p(0., 7.5));
                    b.line_to(p(10., 7.5));
                }
                // `inset: 1px; border: 1px`: an 8x8 outline whose stroke centre is inset 1.5.
                Glyph::Maximize => {
                    b.move_to(p(1.5, 1.5));
                    b.line_to(p(8.5, 1.5));
                    b.line_to(p(8.5, 8.5));
                    b.line_to(p(1.5, 8.5));
                    b.close();
                }
                // Two 12px lines through the box centre at +-45 degrees.
                Glyph::Close => {
                    // 12px per CSS; the butt caps of a 1px stroke fade at the ends, so lengthen by 1px.
                    let d = 6.5 * std::f32::consts::FRAC_1_SQRT_2;
                    b.move_to(p(5. - d, 5. - d));
                    b.line_to(p(5. + d, 5. + d));
                    b.move_to(p(5. - d, 5. + d));
                    b.line_to(p(5. + d, 5. - d));
                }
            }
            if let Ok(path) = b.build() {
                window.paint_path(path, color);
            }
        },
    )
    .size(px(10.))
}

fn window_button(id: &'static str, glyph: Glyph, area: WindowControlArea) -> gpui::Stateful<gpui::Div> {
    let close = matches!(glyph, Glyph::Close);
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(px(32.))
        .rounded(px(6.))
        .text_color(TEXT_MUTED)
        .cursor_pointer()
        .window_control_area(area)
        .hover(move |s| {
            if close {
                s.bg(DANGER).text_color(ACCENT_TEXT)
            } else {
                s.bg(SURFACE_STRONG).text_color(TEXT_MAIN)
            }
        })
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(icon(glyph))
}

/// Left button down starts a window move, a double click maximises (as `-webkit-app-region: drag`).
fn draggable(bar: gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div> {
    bar.window_control_area(WindowControlArea::Drag).on_mouse_down(MouseButton::Left, |ev, window, _| {
        if ev.click_count >= 2 {
            window.zoom_window();
        } else {
            window.start_window_move();
        }
    })
}

fn pill_element(
    u: &UpdaterView,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let (label, tooltip, class) = pill(u);
    let (text, bg, border): (Rgba, Rgba, Rgba) = match class {
        PillClass::Default | PillClass::Disabled => (TEXT_MUTED, rgba(255, 255, 255, 0.04), BORDER),
        PillClass::Checking => (TEXT_MAIN, rgba(255, 255, 255, 0.04), BORDER),
        PillClass::Ready => (ACCENT_TEXT, rgba(67, 56, 202, 0.9), rgba(99, 102, 241, 0.8)),
        PillClass::Error => (rgba(254, 202, 202, 1.0), rgba(127, 29, 29, 0.55), rgba(239, 68, 68, 0.5)),
    };
    // `.window-pill:hover` is outranked by the `#update-pill.is-ready/.is-error` rules; for
    // `is-checking` only the colour is outranked, and it already equals the hover colour.
    let hoverable = !matches!(class, PillClass::Ready | PillClass::Error);
    let el = div()
        .id("update-pill")
        .flex()
        .items_center()
        .justify_center()
        .min_h(px(24.))
        .max_w(px(220.))
        .px(px(10.))
        .border_1()
        .border_color(border)
        .rounded(px(999.))
        .bg(bg)
        .text_color(text)
        .text_size(px(10.88))
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .when(hoverable, |d| {
            d.hover(|s| s.text_color(TEXT_MAIN).border_color(BORDER_STRONG).bg(rgba(255, 255, 255, 0.08)))
        })
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(on_click)
        .child(
            div().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(label),
        );
    with_tooltip(el, tooltip)
}

/// The bar: 48px of content plus the 1px bottom border.
pub fn titlebar(
    updater: &UpdaterView,
    version: &str,
    on_pill: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
    on_minimize: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
    on_maximize: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let brand = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .min_w(px(0.))
        .child(
            div().flex_none().size(px(8.)).rounded_full().bg(TEXT_MAIN).shadow(vec![BoxShadow {
                color: rgba(255, 255, 255, 0.5).into(),
                offset: point(px(0.), px(0.)),
                blur_radius: crate::ui::theme::css_blur(8.),
                spread_radius: px(0.),
                inset: false,
            }]),
        )
        .child(tracked("WALLPAPER SHUFFLER", px(12.), FontWeight::MEDIUM, TEXT_MUTED.into(), 0.05));
    let meta = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .min_w(px(0.))
        .ml(px(16.))
        .child(tracked(
            SharedString::from(format!("v{version}")),
            px(11.52),
            FontWeight::SEMIBOLD,
            gpui::Hsla::from(TEXT_MAIN).opacity(0.9),
            0.04,
        ))
        .child(pill_element(updater, on_pill));
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .min_h(px(48.))
        .pl(px(16.))
        .pr(px(12.))
        .bg(BG_BASE)
        .border_b_1()
        .border_color(BORDER)
        .child(
            draggable(div().id("titlebar-drag"))
                .flex()
                .items_center()
                .min_w(px(0.))
                .flex_1()
                .min_h(px(48.))
                .child(brand)
                .child(meta),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(window_button("window-minimize", Glyph::Minimize, WindowControlArea::Min).on_click(on_minimize))
                .child(window_button("window-maximize", Glyph::Maximize, WindowControlArea::Max).on_click(on_maximize))
                .child(window_button("window-close", Glyph::Close, WindowControlArea::Close).on_click(on_close)),
        )
}

/// Invisible resize bands along the window edges (client-side decorations). Render last so they
/// sit above the content. While the page scrollbar shows, the scrollbar wins the right edge: the right
/// band only covers the title bar and the bottom-right corner shrinks to 5 px.
pub fn resize_edges(window: &Window, scrollbar_active: bool) -> Option<AnyElement> {
    let Decorations::Client { tiling } = window.window_decorations() else {
        return None;
    };
    if window.is_maximized() || window.is_fullscreen() {
        return None;
    }
    let band = |id: &'static str, edge: ResizeEdge, cursor: CursorStyle| {
        div().id(id).absolute().cursor(cursor).on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            window.start_window_resize(edge);
        })
    };
    let e: Pixels = px(EDGE);
    let c: Pixels = px(EDGE * 3.);
    Some(
        div()
            .absolute()
            .inset_0()
            .when(!tiling.top, |d| {
                d.child(band("rz-t", ResizeEdge::Top, CursorStyle::ResizeUpDown).top_0().left(c).right(c).h(e))
            })
            .when(!tiling.bottom, |d| {
                d.child(band("rz-b", ResizeEdge::Bottom, CursorStyle::ResizeUpDown).bottom_0().left(c).right(c).h(e))
            })
            .when(!tiling.left, |d| {
                d.child(band("rz-l", ResizeEdge::Left, CursorStyle::ResizeLeftRight).left_0().top(c).bottom(c).w(e))
            })
            .when(!tiling.right, |d| {
                d.child(if scrollbar_active {
                    band("rz-r", ResizeEdge::Right, CursorStyle::ResizeLeftRight).right_0().top(c).h(px(TITLEBAR_H) - c).w(e)
                } else {
                    band("rz-r", ResizeEdge::Right, CursorStyle::ResizeLeftRight).right_0().top(c).bottom(c).w(e)
                })
            })
            .when(!(tiling.top || tiling.left), |d| {
                d.child(band("rz-tl", ResizeEdge::TopLeft, CursorStyle::ResizeUpLeftDownRight).top_0().left_0().size(c))
            })
            .when(!(tiling.top || tiling.right), |d| {
                d.child(band("rz-tr", ResizeEdge::TopRight, CursorStyle::ResizeUpRightDownLeft).top_0().right_0().size(c))
            })
            .when(!(tiling.bottom || tiling.left), |d| {
                d.child(band("rz-bl", ResizeEdge::BottomLeft, CursorStyle::ResizeUpRightDownLeft).bottom_0().left_0().size(c))
            })
            .when(!(tiling.bottom || tiling.right), |d| {
                d.child(band("rz-br", ResizeEdge::BottomRight, CursorStyle::ResizeUpLeftDownRight).bottom_0().right_0().size(if scrollbar_active { e } else { c }))
            })
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(f: impl FnOnce(&mut UpdaterView)) -> UpdaterView {
        let mut v = UpdaterView { is_supported: true, ..Default::default() };
        f(&mut v);
        v
    }

    fn p(v: &UpdaterView) -> (String, String, PillClass) {
        let (a, b, c) = pill(v);
        (a.to_string(), b.to_string(), c)
    }

    #[test]
    fn pill_states() {
        assert_eq!(
            p(&UpdaterView::default()),
            ("Updates unavailable".into(), "Install a packaged build to check GitHub releases.".into(), PillClass::Disabled)
        );
        assert_eq!(
            p(&u(|v| { v.update_downloaded = true; v.error = Some("x".into()); })),
            ("Restart to update".into(), "Restart and install the downloaded update".into(), PillClass::Ready)
        );
        assert_eq!(
            p(&u(|v| { v.error = Some("boom".into()); v.progress_percent = Some(50.0); })),
            ("Update error".into(), "boom".into(), PillClass::Error)
        );
        assert_eq!(p(&u(|v| v.progress_percent = Some(56.6))), ("57%".into(), "57% downloaded".into(), PillClass::Default));
        assert_eq!(p(&u(|v| v.progress_percent = Some(250.0))).0, "100%");
        assert_eq!(p(&u(|v| v.progress_percent = Some(-3.0))).0, "0%");
        assert_eq!(
            p(&u(|v| v.status = "App is up to date.".into())),
            ("Up to date".into(), "You are already on the latest published release".into(), PillClass::Default)
        );
        assert_eq!(
            p(&u(|v| v.status = "Checking for updates...".into())),
            ("Checking...".into(), "Checking for updates".into(), PillClass::Checking)
        );
        assert_eq!(
            p(&u(|v| v.status = "Update available.".into())),
            ("Downloading...".into(), "Downloading update".into(), PillClass::Default)
        );
        // Ruling: the default tooltip no longer names the removed `build:github` script.
        assert_eq!(
            p(&u(|v| v.status = "Update ready to install.".into())),
            ("Check updates".into(), "Check GitHub releases for updates".into(), PillClass::Default)
        );
        assert_eq!(p(&u(|_| {})).0, "Check updates");
    }
}
