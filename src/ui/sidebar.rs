//! The left column (`index.html:59-146`, `style.css:480-760`): current wallpaper, rotation rules
//! and the library panel.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, ClickEvent, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ObjectFit, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled,
    StyledImage, Subscription, WeakEntity, Window, div, img, linear_color_stop, linear_gradient,
    px, relative,
};

use super::controls::button::{ButtonKind, button};
use super::controls::number_input::{NumberEvent, NumberInput};
use super::controls::select::{Select, SelectEvent};
use super::controls::slider::{self, Slider, SliderEvent};
use super::controls::switch::switch;
use super::main_view::MainView;
use super::text::tracked;
use super::theme::*;
use crate::core::format::{countdown_note, format_bytes, format_minutes, format_timestamp};
use crate::ipc::proto::{Command, ConfigView, SettingsPatchView};
use crate::window::model::ClientModel;

pub const WIDTH: f32 = 300.0;

const MODES: [(&str, &str); 2] = [("shuffle", "Smart shuffle"), ("sequential", "Sequential")];
const SORTS: [(&str, &str); 4] = [
    ("name-asc", "Name A to Z"),
    ("name-desc", "Name Z to A"),
    ("newest", "Newest first"),
    ("oldest", "Oldest first"),
];

/// `renderStats` cards: `(label, value, note)`.
pub fn stat_cards(
    count: usize,
    total_size: u64,
    config: &ConfigView,
    armed: bool,
    current_name: Option<&str>,
    tz: &jiff::tz::TimeZone,
) -> [(String, String, String); 4] {
    [
        (
            "Images".into(),
            count.to_string(),
            if count == 1 { "1 wallpaper ready" } else { "Library items ready" }.into(),
        ),
        ("Size".into(), format_bytes(Some(total_size as f64)), "Total source folder payload".into()),
        (
            "Interval".into(),
            format_minutes(config.interval_minutes),
            if armed { "Auto-rotate armed" } else { "Manual until enabled" }.into(),
        ),
        (
            "Last Apply".into(),
            format_timestamp(config.last_applied_at, tz),
            current_name.unwrap_or("No wallpaper applied").into(),
        ),
    ]
}

/// A patch with only one field set.
fn patch(f: impl FnOnce(&mut SettingsPatchView)) -> SettingsPatchView {
    let mut p = SettingsPatchView::default();
    f(&mut p);
    p
}

pub struct Sidebar {
    main: WeakEntity<MainView>,
    model: Entity<ClientModel>,
    slider: Entity<Slider>,
    number: Entity<NumberInput>,
    mode: Entity<Select<&'static str>>,
    sort: Entity<Select<&'static str>>,
    /// The minutes shown in the label, slider and field (`syncFrequencyDisplays`).
    freq: i64,
    /// Config values last pushed into the controls; a snapshot that changes them is applied.
    seen: ConfigView,
    /// Re-apply the interval once the user lets go (a snapshot arrived mid-edit) or after a reply.
    resync_interval: bool,
    _subs: Vec<Subscription>,
}

impl Sidebar {
    pub fn new(
        main: WeakEntity<MainView>,
        model: Entity<ClientModel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let cfg = model.read(cx).snap.config.clone();
        let slider = cx.new(|cx| Slider::new(cfg.interval_minutes, slider::MIN, slider::MAX, cx));
        let number = cx.new(|cx| NumberInput::new(cfg.interval_minutes, window, cx));
        let opts = |list: &[(&'static str, &str)]| -> Vec<(&'static str, SharedString)> {
            list.iter().map(|(v, l)| (*v, SharedString::from(l.to_string()))).collect()
        };
        let pick = |list: &[(&'static str, &str)], v: &str| list.iter().find(|(k, _)| *k == v).map_or(list[0].0, |(k, _)| *k);
        let mode_v = pick(&MODES, &cfg.rotation_mode);
        let sort_v = pick(&SORTS, &cfg.sort_mode);
        let mode = cx.new(|cx| Select::new("rotation-mode", opts(&MODES), mode_v, cx));
        let sort = cx.new(|cx| Select::new("sort-mode", opts(&SORTS), sort_v, cx));
        let subs = vec![
            cx.observe(&model, |_, _, cx| cx.notify()),
            cx.observe(&slider, |_, _, cx| cx.notify()),
            cx.observe(&number, |_, _, cx| cx.notify()),
            cx.observe(&mode, |_, _, cx| cx.notify()),
            cx.observe(&sort, |_, _, cx| cx.notify()),
            cx.subscribe(&slider, |this, _, ev: &SliderEvent, cx| match *ev {
                SliderEvent::Input(v) => {
                    this.freq = v;
                    this.number.update(cx, |n, cx| n.show_value(v, cx));
                    cx.notify();
                }
                SliderEvent::Change(v) => {
                    this.freq = v;
                    this.number.update(cx, |n, cx| n.set_value(v, cx));
                    this.send_interval(v, cx);
                }
            }),
            cx.subscribe(&number, |this, _, ev: &NumberEvent, cx| match *ev {
                NumberEvent::Input(v) => {
                    this.freq = v;
                    this.slider.update(cx, |s, cx| s.set_value(v, cx));
                    cx.notify();
                }
                NumberEvent::Change(v) => {
                    this.freq = v;
                    this.slider.update(cx, |s, cx| s.set_value(v, cx));
                    this.send_interval(v, cx);
                }
            }),
            cx.subscribe(&mode, |this, _, ev: &SelectEvent<&'static str>, cx| {
                let SelectEvent::Change(v) = *ev;
                this.send(patch(|p| p.rotation_mode = Some(v.to_string())), "Rotation mode updated.", cx);
            }),
            cx.subscribe(&sort, |this, _, ev: &SelectEvent<&'static str>, cx| {
                let SelectEvent::Change(v) = *ev;
                this.send(patch(|p| p.sort_mode = Some(v.to_string())), "Library sort updated.", cx);
            }),
        ];
        // The countdown: repaint once a second while the timer is armed. The task ends with the
        // view.
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let alive = this.update(cx, |s, cx| {
                    if s.model.read(cx).snap.next_run_at.is_some() {
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            main,
            model,
            slider,
            number,
            mode,
            sort,
            freq: cfg.interval_minutes,
            seen: cfg,
            resync_interval: false,
            _subs: subs,
        }
    }

    /// `updateSettings(patch, message)`.
    fn send(&mut self, p: SettingsPatchView, ok: &'static str, cx: &mut Context<Self>) {
        let Some(main) = self.main.upgrade() else { return };
        let task = main.update(cx, |m, cx| m.dispatch(Command::UpdateSettings { patch: p }, Some(ok), false, false, cx));
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            task.await;
            // `syncState` re-renders the controls from the reply's state.
            let _ = this.update(cx, |s, cx| {
                s.resync_interval = true;
                cx.notify();
            });
        })
        .detach();
    }

    fn send_interval(&mut self, v: i64, cx: &mut Context<Self>) {
        self.send(patch(|p| p.interval_minutes = Some(v)), "Rotation frequency updated.", cx);
    }

    fn cycle(&mut self, direction: i64, ok: &'static str, cx: &mut Context<Self>) {
        if let Some(main) = self.main.upgrade() {
            main.update(cx, |m, cx| m.run_cycle(direction, ok, cx));
        }
    }

    /// `renderControls`: push the snapshot into the controls. The interval is left alone while
    /// the field has focus or the slider is being dragged.
    fn sync(&mut self, window: &Window, cx: &mut Context<Self>) {
        let cfg = self.model.read(cx).snap.config.clone();
        let editing = self.number.read(cx).is_focused(window, cx) || self.slider.read(cx).dragging;
        if (cfg.interval_minutes != self.seen.interval_minutes || self.resync_interval) && !editing {
            self.freq = cfg.interval_minutes;
            let v = cfg.interval_minutes;
            self.slider.update(cx, |s, cx| s.set_value(v, cx));
            self.number.update(cx, |n, cx| n.set_value(v, cx));
            self.seen.interval_minutes = v;
            self.resync_interval = false;
        }
        if cfg.rotation_mode != self.seen.rotation_mode || self.resync_interval {
            if let Some((k, _)) = MODES.iter().find(|(k, _)| *k == cfg.rotation_mode) {
                self.mode.update(cx, |s, cx| s.set_value(*k, cx));
            }
            self.seen.rotation_mode = cfg.rotation_mode.clone();
        }
        if cfg.sort_mode != self.seen.sort_mode || self.resync_interval {
            if let Some((k, _)) = SORTS.iter().find(|(k, _)| *k == cfg.sort_mode) {
                self.sort.update(cx, |s, cx| s.set_value(*k, cx));
            }
            self.seen.sort_mode = cfg.sort_mode.clone();
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// `section.panel.surface`: heading plus body, 32 px below.
fn panel(kicker: &'static str, title: &'static str, body: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .mb(px(32.))
        // `contain: layout paint`
        .overflow_hidden()
        .child(
            div()
                .mb(px(16.))
                .child(div().mb(px(4.)).child(tracked(kicker, px(12.), FontWeight::MEDIUM, TEXT_MUTED.into(), 0.05)))
                .child(div().text_size(px(16.)).line_height(px(24.)).font_weight(FontWeight::MEDIUM).text_color(TEXT_MAIN).child(title)),
        )
        .child(body)
}

/// `label.toggle-row`: the whole row toggles the switch.
fn toggle_row(
    id: &'static str,
    title: &'static str,
    hint: &'static str,
    checked: bool,
    // The first row's 16 px margin collapses with the heading's 16 px margin-bottom.
    first: bool,
    on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let on_toggle = std::rc::Rc::new(on_toggle);
    div()
        .id(id)
        .focusable()
        .tab_stop(true)
        // GPUI turns Space/Enter on a focused element into a click, which toggles.
        .mt(px(if first { 0. } else { 16. }))
        .flex()
        .justify_between()
        .items_center()
        .gap(px(16.))
        .on_click({
            let on_toggle = on_toggle.clone();
            move |_: &ClickEvent, window, cx| on_toggle(!checked, window, cx)
        })
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .child(
                    div()
                        .mb(px(2.))
                        .text_size(px(14.4))
                        .line_height(px(21.6))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(TEXT_MAIN)
                        .child(title),
                )
                .child(div().text_size(px(12.8)).line_height(px(12.8 * 1.3)).text_color(TEXT_FAINT).child(hint)),
        )
        // The row owns the click; the switch just shows the state.
        // Chromium's default checkbox margin: 3px 3px 3px 4px.
        .child(
            div()
                .flex_none()
                .ml(px(4.))
                .mr(px(3.))
                .my(px(3.))
                .child(switch(SharedString::from(format!("{id}-switch")), checked, |_, _, _| {})),
        )
}

/// `label.field` holding a select: caption, then the box.
fn select_field<T: Copy + PartialEq + 'static>(caption: &'static str, select: &Entity<Select<T>>) -> impl IntoElement {
    div()
        .mt(px(16.))
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .mb(px(4.))
                .text_size(px(13.6))
                .line_height(px(20.4))
                .text_color(TEXT_MUTED)
                .child(caption),
        )
        .child(select.clone())
}

fn stat_card(label: String, value: String, note: String) -> impl IntoElement {
    div()
        .w(px((WIDTH - 8.0) / 2.0))
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(2.))
        .p(px(10.))
        .bg(SURFACE_STRONG)
        .border_1()
        .border_color(BORDER)
        .rounded(px(6.))
        .child(tracked(label.to_uppercase(), px(11.2), FontWeight::NORMAL, TEXT_FAINT.into(), 0.05))
        .child(div().text_size(px(16.)).line_height(px(24.)).font_weight(FontWeight::MEDIUM).text_color(TEXT_MAIN).child(value))
        .child(div().text_size(px(12.8)).line_height(px(12.8 * 1.3)).text_color(TEXT_FAINT).child(note))
}

impl Render for Sidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync(window, cx);
        let busy = self.main.read_with(cx, |m, _| m.busy).unwrap_or(false);
        let m = self.model.read(cx);
        let snap = &m.snap;
        let cfg = snap.config.clone();
        let current = m.current.clone();
        let count = m.library.len();
        let (total, armed, next_run) = (snap.folder_total_size, snap.next_run_at.is_some(), snap.next_run_at);
        let deps = snap.deps.message.clone();
        let tz = jiff::tz::TimeZone::system();
        let cards = stat_cards(count, total, &cfg, armed, current.as_ref().map(|c| c.name.as_str()), &tz);
        let view = cx.entity();

        // Current wallpaper.
        let preview: AnyElement = {
            let base = div()
                .relative()
                .flex()
                .items_end()
                .min_h(px(180.))
                .rounded(px(8.))
                .p(px(16.))
                .bg(SURFACE_STRONG)
                .overflow_hidden();
            match &current {
                None => base
                    .child(overlay("Nothing applied yet".into(), "Pick a folder and apply a wallpaper to get started.".into()))
                    .into_any_element(),
                Some(c) => {
                    let meta = format!(
                        "{} • {}",
                        format_bytes(c.size.map(|s| s as f64)),
                        countdown_note(next_run, armed, now_ms())
                    );
                    base.when_some(c.thumb.clone(), |d, t| {
                        d.child(img(t).absolute().top_0().left_0().size_full().rounded(px(8.)).object_fit(ObjectFit::Cover))
                    })
                    .child(
                        div().absolute().top(px(-1.)).left(px(-1.)).right(px(-1.)).bottom(px(-1.)).rounded(px(8.)).bg(
                            linear_gradient(
                                0.,
                                linear_color_stop(rgba(0, 0, 0, 0.9), 0.),
                                linear_color_stop(rgba(0, 0, 0, 0.0), 0.7),
                            ),
                        ),
                    )
                    .child(overlay(c.name.clone().into(), meta.into()))
                    .into_any_element()
                }
            }
        };
        let nav = div()
            .mt(px(12.))
            .flex()
            .gap(px(8.))
            .child(
                button("prev-btn", "Previous", ButtonKind::GhostBordered, busy)
                    .flex_1()
                    .when(!busy, |b| {
                        let v = view.clone();
                        b.on_click(move |_, _, cx| v.update(cx, |s, cx| s.cycle(-1, "Moved to previous wallpaper.", cx)))
                    }),
            )
            .child(
                button("next-btn", "Next", ButtonKind::GhostBordered, busy)
                    .flex_1()
                    .when(!busy, |b| {
                        let v = view.clone();
                        b.on_click(move |_, _, cx| v.update(cx, |s, cx| s.cycle(1, "Moved to next wallpaper.", cx)))
                    }),
            );

        let toggles = |f: fn(&mut SettingsPatchView, bool), ok: [&'static str; 2]| {
            let v = view.clone();
            move |on: bool, _: &mut Window, cx: &mut App| {
                v.update(cx, |s, cx| s.send(patch(|p| f(p, on)), ok[on as usize], cx));
            }
        };

        let automation = div()
            .child(toggle_row(
                "auto-rotate",
                "Auto-rotate",
                "Run rotation on the interval configured below.",
                cfg.auto_rotate,
                true,
                toggles(|p, on| p.auto_rotate = Some(on), ["Auto-rotate paused.", "Auto-rotate enabled."]),
            ))
            .child(
                div()
                    .mt(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(12.8))
                            .line_height(px(19.2))
                            .text_color(TEXT_MUTED)
                            .child("Frequency")
                            .child(
                                div()
                                    .mb(px(4.))
                                    .text_size(px(13.6))
                                    .line_height(px(20.4))
                                    .text_color(TEXT_MAIN)
                                    .child(format_minutes(self.freq)),
                            ),
                    )
                    .child(self.slider.clone())
                    .child(self.number.clone()),
            )
            .child(
                div()
                    .mt(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(select_field("Rotation mode", &self.mode))
                    .child(select_field("Library sorting", &self.sort)),
            )
            .child(toggle_row(
                "avoid-repeats",
                "Avoid immediate repeats",
                "Keep shuffle from landing on the same wallpaper twice in a row.",
                cfg.avoid_immediate_repeats,
                false,
                toggles(
                    |p, on| p.avoid_immediate_repeats = Some(on),
                    ["Shuffle repeat guard updated.", "Shuffle repeat guard updated."],
                ),
            ))
            .child(toggle_row(
                "start-on-login",
                "Start on login",
                "Launch hidden in the tray at login and keep rotating.",
                cfg.autostart,
                false,
                toggles(
                    |p, on| p.autostart = Some(on),
                    ["Start on login disabled.", "Start on login enabled."],
                ),
            ));

        let folder = if cfg.wallpaper_dir.is_empty() { "No folder selected".to_string() } else { cfg.wallpaper_dir.clone() };
        let library = div()
            .child(
                div()
                    .px(px(12.))
                    .py(px(10.))
                    .bg(SURFACE_STRONG)
                    .border_1()
                    .border_color(BORDER)
                    .rounded(px(6.))
                    .text_size(px(13.6))
                    .line_height(px(20.4))
                    .text_color(TEXT_MUTED)
                    .children(folder_lines(window, &folder).into_iter().map(|l| div().whitespace_nowrap().child(l))),
            )
            .child(
                div()
                    .mt(px(12.))
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .children(cards.into_iter().map(|(l, v, n)| stat_card(l, v, n))),
            )
            .child(
                div()
                    .mt(px(12.))
                    .text_size(px(12.8))
                    .line_height(px(19.2))
                    .text_color(TEXT_MUTED)
                    .child(deps),
            );

        div()
            .w(relative(1.))
            .flex()
            .flex_col()
            .child(panel("CURRENT", "Active wallpaper", div().child(preview).child(nav)))
            .child(panel("AUTOMATION", "Rotation rules", automation))
            .child(panel("LIBRARY", "Source folder", library))
    }
}

/// `word-break: break-all`: fill each line up to `max` wide, then break between any two
/// characters. GPUI's wrapper prefers word boundaries (after `/`), which gives shorter lines.
pub fn wrap_chars(text: &str, max: f32, width: impl Fn(char) -> f32) -> Vec<String> {
    let mut lines = vec![String::new()];
    let mut used = 0.0;
    for c in text.chars() {
        let w = width(c);
        if used + w > max && !lines.last().is_some_and(String::is_empty) {
            lines.push(String::new());
            used = 0.0;
        }
        lines.last_mut().unwrap().push(c);
        used += w;
    }
    lines
}

/// Inner width of the folder box: the sidebar minus 2 px of border and 2 x 12 px of padding.
const FOLDER_TEXT_W: f32 = WIDTH - 2.0 - 24.0;

fn folder_lines(window: &Window, text: &str) -> Vec<String> {
    let ts = window.text_system();
    let font = ui_font();
    let id = ts.resolve_font(&font);
    let size = px(13.6);
    wrap_chars(text, FOLDER_TEXT_W, |c| ts.advance(id, size, c).map_or(0.0, |a| f32::from(a.width)))
}

/// Name and meta line over the preview.
fn overlay(name: SharedString, meta: SharedString) -> impl IntoElement {
    div()
        .relative()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .text_size(px(15.2))
                .line_height(px(22.8))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgba(255, 255, 255, 1.0))
                .child(name),
        )
        .child(div().text_size(px(12.8)).line_height(px(19.2)).text_color(rgba(255, 255, 255, 0.7)).child(meta))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(interval: i64, last: Option<f64>) -> ConfigView {
        ConfigView {
            wallpaper_dir: "/w".into(),
            auto_rotate: false,
            interval_minutes: interval,
            rotation_mode: "shuffle".into(),
            avoid_immediate_repeats: true,
            autostart: false,
            sort_mode: "name-asc".into(),
            last_applied_at: last,
        }
    }

    #[test]
    fn stat_cards_match_render_stats() {
        let utc = jiff::tz::TimeZone::UTC;
        let c = stat_cards(1, 2048, &cfg(90, None), true, Some("a.png"), &utc);
        assert_eq!(c[0], ("Images".into(), "1".into(), "1 wallpaper ready".into()));
        assert_eq!(c[1], ("Size".into(), "2.0 KB".into(), "Total source folder payload".into()));
        assert_eq!(c[2], ("Interval".into(), "1.5 hours".into(), "Auto-rotate armed".into()));
        assert_eq!(c[3], ("Last Apply".into(), "Never".into(), "a.png".into()));
        let c = stat_cards(24, 0, &cfg(30, Some(0.0)), false, None, &utc);
        assert_eq!(c[0].2, "Library items ready");
        assert_eq!(c[2].2, "Manual until enabled");
        assert_eq!(c[3], ("Last Apply".into(), "Jan 1, 12:00 AM".into(), "No wallpaper applied".into()));
    }

    #[test]
    fn folder_path_breaks_anywhere() {
        // 10 px per character, 35 px wide: three characters per line.
        let l = wrap_chars("/a/b/c/d", 35.0, |_| 10.0);
        assert_eq!(l, vec!["/a/", "b/c", "/d"]);
        assert_eq!(wrap_chars("", 35.0, |_| 10.0), vec![""]);
    }
}
