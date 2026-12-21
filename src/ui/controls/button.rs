//! `.button` and its variants (`style.css:392-445`).

use gpui::prelude::FluentBuilder;
use gpui::{
    BoxShadow, ElementId, FontWeight, InteractiveElement, ParentElement, SharedString, StatefulInteractiveElement,
    Stateful, Div, Styled, div, point, px,
};

use crate::ui::theme::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Ghost,
    GhostBordered,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonPaint {
    pub bg: gpui::Rgba,
    pub text: gpui::Rgba,
    pub border: gpui::Rgba,
    /// (blur, colour); `None` = no shadow.
    pub glow: Option<(f32, gpui::Rgba)>,
}

pub fn paint(kind: ButtonKind, hovered: bool) -> ButtonPaint {
    let clear = rgba(0, 0, 0, 0.0);
    match kind {
        ButtonKind::Primary => ButtonPaint {
            bg: if hovered { ACCENT_LIGHT } else { ACCENT },
            text: ACCENT_TEXT,
            border: clear,
            glow: Some(if hovered { (20.0, rgba(99, 102, 241, 0.6)) } else { (12.0, rgba(67, 56, 202, 0.4)) }),
        },
        ButtonKind::Secondary => ButtonPaint {
            bg: if hovered { SURFACE_HOVER } else { SURFACE_STRONG },
            text: TEXT_MAIN,
            border: if hovered { BORDER_STRONG } else { BORDER },
            glow: None,
        },
        ButtonKind::Ghost | ButtonKind::GhostBordered => ButtonPaint {
            bg: if hovered { rgba(255, 255, 255, 0.05) } else { clear },
            text: if hovered { TEXT_MAIN } else { TEXT_MUTED },
            border: if kind == ButtonKind::GhostBordered { BORDER } else { clear },
            glow: None,
        },
    }
}

fn glow(g: Option<(f32, gpui::Rgba)>) -> Vec<BoxShadow> {
    g.map(|(blur, c)| BoxShadow {
        color: c.into(),
        offset: point(px(0.), px(0.)),
        blur_radius: crate::ui::theme::css_blur(blur),
        spread_radius: px(0.),
        inset: false,
    })
    .into_iter()
    .collect()
}

fn focus_ring() -> BoxShadow {
    BoxShadow {
        color: rgba(255, 255, 255, 0.9).into(),
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(2.),
        inset: false,
    }
}

/// A `.button`. Attach `.on_click` only when enabled; a disabled button is dimmed, has no hover
/// and keeps the default cursor (`pointer-events: none`).
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    kind: ButtonKind,
    disabled: bool,
) -> Stateful<Div> {
    let idle = paint(kind, false);
    let hot = paint(kind, true);
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .px(px(16.))
        .py(px(8.))
        .rounded(px(6.))
        .border_1()
        .border_color(idle.border)
        .bg(idle.bg)
        .text_color(idle.text)
        .text_size(px(14.))
        .line_height(px(21.))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .shadow(glow(idle.glow))
        .when(disabled, |d| d.opacity(0.5))
        // A `<button>` is a Tab stop (a disabled one is not); the keyboard ring is Chromium's
        // `:focus-visible` outline approximated.
        .when(!disabled, |d| {
            d.cursor_pointer()
                .focusable()
                .tab_stop(true)
                .hover(move |s| {
                    s.bg(hot.bg).text_color(hot.text).border_color(hot.border).shadow(glow(hot.glow))
                })
                .focus_visible(|s| s.shadow(vec![focus_ring()]))
        })
        .child(label.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants_idle_and_hover() {
        let p = paint(ButtonKind::Primary, false);
        assert_eq!((p.bg, p.text), (ACCENT, ACCENT_TEXT));
        assert_eq!(p.glow, Some((12.0, rgba(67, 56, 202, 0.4))));
        let p = paint(ButtonKind::Primary, true);
        assert_eq!(p.bg, ACCENT_LIGHT);
        assert_eq!(p.glow, Some((20.0, rgba(99, 102, 241, 0.6))));

        let p = paint(ButtonKind::Secondary, false);
        assert_eq!((p.bg, p.text, p.border), (SURFACE_STRONG, TEXT_MAIN, BORDER));
        let p = paint(ButtonKind::Secondary, true);
        assert_eq!((p.bg, p.border), (SURFACE_HOVER, BORDER_STRONG));

        let p = paint(ButtonKind::Ghost, false);
        assert_eq!((p.text, p.border, p.glow), (TEXT_MUTED, rgba(0, 0, 0, 0.0), None));
        assert_eq!(p.bg.a, 0.0);
        let p = paint(ButtonKind::Ghost, true);
        assert_eq!((p.text, p.bg), (TEXT_MAIN, rgba(255, 255, 255, 0.05)));

        assert_eq!(paint(ButtonKind::GhostBordered, false).border, BORDER);
        assert_eq!(paint(ButtonKind::GhostBordered, true).border, BORDER);
    }
}
