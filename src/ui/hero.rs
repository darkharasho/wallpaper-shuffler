//! The hero (`index.html:40-56`) and the status toast between hero and layout.

use gpui::{
    App, ClickEvent, FontWeight, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div,
    px,
};
use gpui::prelude::FluentBuilder;

use super::controls::button::{ButtonKind, button};
use super::text::{tracked, tracked_lh};
use super::theme::*;

/// `showStatus` hides the message after this many milliseconds.
pub const STATUS_MS: i64 = 4200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusKind {
    Success,
    Error,
}

/// The status line's content and when it was shown.
#[derive(Default)]
pub struct StatusModel {
    current: Option<(SharedString, StatusKind, i64)>,
}

impl StatusModel {
    /// Replaces any visible message and restarts the 4200 ms window.
    pub fn show(&mut self, msg: SharedString, kind: StatusKind, now_ms: i64) {
        self.current = Some((msg, kind, now_ms));
    }

    /// The message to draw at `now_ms`; hidden from `shown_at + 4200`.
    pub fn visible(&self, now_ms: i64) -> Option<(&SharedString, StatusKind)> {
        self.current
            .as_ref()
            .filter(|(_, _, at)| now_ms < at + STATUS_MS)
            .map(|(m, k, _)| (m, *k))
    }

    /// When the current message hides (for scheduling the repaint).
    pub fn hide_at(&self) -> Option<i64> {
        self.current.as_ref().map(|(_, _, at)| at + STATUS_MS)
    }
}

/// `Shuffle Now` label (`setBusy(true, "Shuffling...")`).
pub fn shuffle_label(shuffling: bool) -> &'static str {
    if shuffling { "Shuffling..." } else { "Shuffle Now" }
}

type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// `header.hero`: title block left, the three actions right. While `busy` the actions are
/// dimmed and inert.
pub fn hero(busy: bool, shuffling: bool, on_browse: Click, on_refresh: Click, on_shuffle: Click) -> impl IntoElement {
    let copy = div()
        .flex()
        .flex_none()
        .flex_col()
        .child(div().mb(px(4.)).child(tracked(
            "DESKTOP WALLPAPER CONTROL CENTER",
            px(12.),
            FontWeight::MEDIUM,
            TEXT_MUTED.into(),
            0.05,
        )))
        .child(tracked_lh("Wallpaper Shuffler", px(32.), FontWeight::SEMIBOLD, TEXT_MAIN.into(), -0.02, 1.2));
    let actions = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            button("browse-btn", "Choose Folder", ButtonKind::Secondary, busy)
                .when(!busy, |b| b.on_click(on_browse)),
        )
        .child(
            button("refresh-btn", "Refresh Library", ButtonKind::Ghost, busy)
                .when(!busy, |b| b.on_click(on_refresh)),
        )
        .child(
            button("shuffle-btn", shuffle_label(shuffling), ButtonKind::Primary, busy)
                .when(!busy, |b| b.on_click(on_shuffle)),
        );
    div()
        .flex()
        .flex_none()
        .justify_between()
        .items_center()
        .gap(px(16.))
        .pb(px(32.))
        .mb(px(32.))
        .border_b_1()
        .border_color(BORDER)
        .child(copy)
        // `top(1)`: Chromium rounds the fractional centring offset (87.7 -> 88), GPUI floors it.
        .child(div().relative().top(px(1.)).flex().items_center().mt(px(8.)).child(actions))
}

/// `section.status`.
pub fn status_line(msg: SharedString, kind: StatusKind) -> impl IntoElement {
    let (color, bg) = match kind {
        StatusKind::Success => (SUCCESS, SUCCESS_BG),
        StatusKind::Error => (DANGER, DANGER_BG),
    };
    div()
        .flex_none()
        .mb(px(24.))
        .px(px(16.))
        .py(px(12.))
        .rounded(px(6.))
        .border_1()
        .border_color(color)
        .bg(bg)
        .text_color(color)
        .text_size(px(14.))
        .line_height(px(21.))
        .child(msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_hides_after_4200ms() {
        let mut s = StatusModel::default();
        assert!(s.visible(0).is_none());
        s.show("one".into(), StatusKind::Success, 0);
        assert_eq!(s.visible(4199).map(|(m, k)| (m.to_string(), k)), Some(("one".into(), StatusKind::Success)));
        assert!(s.visible(4200).is_none());
        assert_eq!(s.hide_at(), Some(4200));

        let mut s = StatusModel::default();
        s.show("one".into(), StatusKind::Success, 0);
        s.show("two".into(), StatusKind::Error, 3000);
        assert_eq!(s.visible(7199).map(|(m, k)| (m.to_string(), k)), Some(("two".into(), StatusKind::Error)));
        assert!(s.visible(7200).is_none());
        assert_eq!(s.hide_at(), Some(7200));
    }

    #[test]
    fn shuffle_button_label() {
        assert_eq!(shuffle_label(false), "Shuffle Now");
        assert_eq!(shuffle_label(true), "Shuffling...");
    }
}
