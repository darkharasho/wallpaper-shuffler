//! Letter-spaced text. GPUI 0.3 has no `letter-spacing`, so each grapheme is shaped on its own and
//! advanced by its glyph width plus `tracking_em * size` (CSS adds the spacing after every
//! character, the last one included).

use std::rc::Rc;

use gpui::{
    App, Bounds, FontWeight, Hsla, IntoElement, Pixels, RenderOnce, ShapedLine, SharedString, Styled,
    TextAlign, TextRun, Window, canvas, px,
};
use unicode_segmentation::UnicodeSegmentation;

use super::theme::ui_font;

/// CSS `line-height: 1.5` of `body`.
const LINE_HEIGHT_FACTOR: f32 = 1.5;

pub fn tracked(
    text: impl Into<SharedString>,
    size: Pixels,
    weight: FontWeight,
    color: Hsla,
    tracking_em: f32,
) -> impl IntoElement {
    tracked_lh(text, size, weight, color, tracking_em, LINE_HEIGHT_FACTOR)
}

/// `tracked` with an explicit CSS `line-height` factor (the hero `h1` uses 1.2).
pub fn tracked_lh(
    text: impl Into<SharedString>,
    size: Pixels,
    weight: FontWeight,
    color: Hsla,
    tracking_em: f32,
    line_height: f32,
) -> impl IntoElement {
    Tracked { text: text.into(), size, weight, color, tracking_em, line_height }
}

#[derive(IntoElement)]
struct Tracked {
    text: SharedString,
    size: Pixels,
    weight: FontWeight,
    color: Hsla,
    tracking_em: f32,
    line_height: f32,
}

struct Glyphs {
    lines: Vec<ShapedLine>,
    advance: Pixels,
}

fn shape(
    window: &Window,
    text: &str,
    size: Pixels,
    weight: FontWeight,
    color: Hsla,
    tracking_em: f32,
) -> Glyphs {
    let font = gpui::Font { weight, ..ui_font() };
    let advance = size * tracking_em;
    let lines = text
        .graphemes(true)
        .map(|g| {
            let run = TextRun {
                len: g.len(),
                font: font.clone(),
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window.text_system().shape_line(g.to_string().into(), size, &[run], None)
        })
        .collect();
    Glyphs { lines, advance }
}

impl Glyphs {
    fn width(&self) -> Pixels {
        self.lines.iter().map(|l| l.width + self.advance).sum()
    }
}

impl RenderOnce for Tracked {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let Tracked { text, size, weight, color, tracking_em, line_height } = self;
        let glyphs = shape(window, &text, size, weight, color, tracking_em);
        let natural = glyphs.width();
        let ellipsis = Rc::new(shape(window, "\u{2026}", size, weight, color, tracking_em));
        let line_height = size * line_height;
        // The canvas may be squeezed by its flex parent; the paint closure then truncates.
        canvas(
            |_, _, _| {},
            move |bounds: Bounds<Pixels>, _, window, cx| {
                let max = bounds.size.width;
                let mut x = bounds.origin.x;
                let mut shown: &[ShapedLine] = &glyphs.lines;
                let mut truncated = false;
                // Layout rounds sizes to whole pixels, so allow a pixel of slack before truncating.
                if natural > max + px(1.0) {
                    // Keep as many graphemes as fit next to the ellipsis.
                    let room = max - ellipsis.width();
                    let mut used = px(0.);
                    let mut keep = 0;
                    for l in &glyphs.lines {
                        let w = l.width + glyphs.advance;
                        if used + w > room {
                            break;
                        }
                        used += w;
                        keep += 1;
                    }
                    shown = &glyphs.lines[..keep];
                    truncated = true;
                }
                for l in shown {
                    let _ = l.paint(
                        gpui::point(x, bounds.origin.y),
                        line_height,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                    x += l.width + glyphs.advance;
                }
                if truncated {
                    for l in &ellipsis.lines {
                        let _ = l.paint(
                            gpui::point(x, bounds.origin.y),
                            line_height,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                        x += l.width + ellipsis.advance;
                    }
                }
            },
        )
        .w(natural)
        .h(line_height)
        .flex_shrink(1.)
        .min_w(px(0.))
    }
}
