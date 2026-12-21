//! The StatusNotifierItem tray (ksni, blocking API: no async runtime in the daemon).

use std::sync::mpsc::Sender;

use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::{CheckmarkItem, StandardItem};
use ksni::{Icon, MenuItem, ToolTip};

use crate::daemon::state::{DaemonEvent, TrayCommand, TrayState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuEntry {
    Item(&'static str, TrayCommand),
    Check(&'static str, bool, TrayCommand),
    Separator,
}

pub fn menu_spec(s: &TrayState) -> Vec<MenuEntry> {
    use MenuEntry::*;
    use TrayCommand::*;
    vec![
        Item("Show Wallpaper Shuffler", Show),
        Item("Shuffle now", ShuffleNow),
        Item(
            if s.auto_rotate {
                "Pause rotation"
            } else {
                "Resume rotation"
            },
            ToggleRotation,
        ),
        Separator,
        Check("Start on login", s.autostart, SetAutostart(!s.autostart)),
        Separator,
        Item("Quit", Quit),
    ]
}

const ICONS: [&[u8]; 3] = [
    include_bytes!("../../assets/icons/icon_32.png"),
    include_bytes!("../../assets/icons/icon_64.png"),
    include_bytes!("../../assets/icons/icon_128.png"),
];

/// StatusNotifierItem pixmaps are ARGB32 in network byte order.
fn argb32(rgba: &[u8]) -> Vec<u8> {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[3], p[0], p[1], p[2]])
        .collect()
}

fn load_icons() -> Vec<Icon> {
    ICONS
        .iter()
        .filter_map(|png| {
            let img = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?;
            let rgba = img.into_rgba8();
            Some(Icon {
                width: rgba.width() as i32,
                height: rgba.height() as i32,
                data: argb32(rgba.as_raw()),
            })
        })
        .collect()
}

pub struct Tray {
    tx: Sender<DaemonEvent>,
    state: TrayState,
    icons: Vec<Icon>,
}

impl Tray {
    fn send(&self, cmd: TrayCommand) {
        let _ = self.tx.send(DaemonEvent::Tray(cmd));
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "wallpaper-shuffler".into()
    }

    fn title(&self) -> String {
        "Wallpaper Shuffler".into()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        self.icons.clone()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            title: "Wallpaper Shuffler".into(),
            ..Default::default()
        }
    }

    /// A left click shows the window (main.js:964).
    fn activate(&mut self, _x: i32, _y: i32) {
        self.send(TrayCommand::Show);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        menu_spec(&self.state)
            .into_iter()
            .map(|e| match e {
                MenuEntry::Item(label, cmd) => StandardItem {
                    label: label.into(),
                    activate: Box::new(move |t: &mut Tray| t.send(cmd)),
                    ..Default::default()
                }
                .into(),
                MenuEntry::Check(label, checked, cmd) => CheckmarkItem {
                    label: label.into(),
                    checked,
                    activate: Box::new(move |t: &mut Tray| t.send(cmd)),
                    ..Default::default()
                }
                .into(),
                MenuEntry::Separator => MenuItem::Separator,
            })
            .collect()
    }
}

/// Starts the tray; None when it cannot (no session bus), and with
/// `WALLPAPER_SHUFFLER_NO_TRAY=1` (real-session smoke runs).
pub fn spawn_tray(tx: Sender<DaemonEvent>, s: TrayState) -> Option<Handle<Tray>> {
    if std::env::var_os("WALLPAPER_SHUFFLER_NO_TRAY").is_some_and(|v| v == "1") {
        return None;
    }
    let tray = Tray {
        tx,
        state: s,
        icons: load_icons(),
    };
    // Assume a watcher: Plasma's may not be up yet when this starts at login.
    match tray.assume_sni_available(true).spawn() {
        Ok(h) => Some(h),
        Err(e) => {
            eprintln!("wallpaper-shuffler: tray unavailable: {e}");
            None
        }
    }
}

pub fn refresh_tray(handle: &Handle<Tray>, s: TrayState) {
    handle.update(|t| t.state = s);
}

#[cfg(test)]
mod tests {
    use super::*;
    use MenuEntry::*;
    use TrayCommand::*;

    #[test]
    fn menu_order_matches_v2() {
        let spec = menu_spec(&TrayState {
            auto_rotate: true,
            autostart: true,
        });
        assert_eq!(
            spec,
            vec![
                Item("Show Wallpaper Shuffler", Show),
                Item("Shuffle now", ShuffleNow),
                Item("Pause rotation", ToggleRotation),
                Separator,
                Check("Start on login", true, SetAutostart(false)),
                Separator,
                Item("Quit", Quit),
            ]
        );
        let spec = menu_spec(&TrayState {
            auto_rotate: false,
            autostart: false,
        });
        assert_eq!(spec[2], Item("Resume rotation", ToggleRotation));
        assert_eq!(spec[4], Check("Start on login", false, SetAutostart(true)));
    }

    #[test]
    fn argb_is_network_order() {
        assert_eq!(
            argb32(&[1, 2, 3, 4, 5, 6, 7, 8]),
            vec![4, 1, 2, 3, 8, 5, 6, 7]
        );
    }

    #[test]
    fn embedded_icons_decode() {
        let icons = load_icons();
        assert_eq!(
            icons.iter().map(|i| i.width).collect::<Vec<_>>(),
            [32, 64, 128]
        );
        assert!(
            icons
                .iter()
                .all(|i| i.data.len() == (i.width * i.height * 4) as usize)
        );
    }
}
