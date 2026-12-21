//! Hover label for icon-like controls (the update pill's `title`). Based on sai-rs'
//! `crates/ui/src/tooltip.rs`; colours and size follow the Chromium tooltip measured in Electron
//! v2.2.0.

use gpui::{
    AnyView, App, AppContext, Context, Div, IntoElement, ParentElement, Render,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::ui::theme::*;

/// Tooltip surface, border and text, as sampled from Electron v2.2.0's native tooltip (bg #24272c, 1 px #eff0f1 border, text #eff0f1,
/// 292x27 for the default pill text).
pub const TIP_BG: gpui::Rgba = rgba(0x24, 0x27, 0x2c, 1.0);
pub const TIP_BORDER: gpui::Rgba = rgba(0xef, 0xf0, 0xf1, 1.0);
pub const TIP_TEXT: gpui::Rgba = rgba(0xef, 0xf0, 0xf1, 1.0);

// GPUI puts the tooltip's corner 1 px right/below the pointer; Chromium's native one sits at
// (+10, +15), hence the margins on the root below.
/// Chromium draws native tooltips with the system UI font (fontconfig `system-ui` is Noto Sans
/// here); Noto Sans at 12.6 px gives the 276 px the pill text measures in Electron.
pub const TIP_FONT: &str = "Noto Sans";

pub struct Tooltip {
    text: SharedString,
}

impl Tooltip {
    fn build(text: SharedString) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        move |_, cx| cx.new(|_| Tooltip { text: text.clone() }).into()
    }
}

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .ml(px(9.))
            .mt(px(14.))
            .px(px(7.))
            .pt(px(5.))
            .pb(px(5.))
            .bg(TIP_BG)
            .border_1()
            .border_color(TIP_BORDER)
            .text_color(TIP_TEXT)
            .font_family(TIP_FONT)
            .text_size(px(12.6))
            .line_height(px(15.))
            .child(self.text.clone())
    }
}

/// Shows `text` in a tooltip while `el` is hovered.
pub fn with_tooltip(el: Stateful<Div>, text: SharedString) -> Stateful<Div> {
    el.tooltip(Tooltip::build(text))
}
