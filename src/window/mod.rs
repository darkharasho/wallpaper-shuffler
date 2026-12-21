//! The `--window` process: a GPUI window attached to the daemon over the instance socket.

pub mod client;
pub mod model;

use std::process::ExitCode;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;

use gpui::{
    App, AppContext, Bounds, Entity, QuitMode, TitlebarOptions, WindowBounds, WindowDecorations,
    WindowOptions, point, px, size,
};

use self::client::{ClientAction, CoreClient, on_client_event};
use self::model::ClientModel;
use crate::core::paths::Paths;
use crate::ipc::instance::{runtime_dir, socket_path};
use crate::ipc::proto::{BoundsView, WindowMemory};
use crate::ui::main_view::MainView;

/// Exit status of the process; set before `cx.quit()`.
static EXIT_CODE: AtomicI32 = AtomicI32::new(0);

pub const DEFAULT_SIZE: (f32, f32) = (1380.0, 920.0);
pub const MIN_SIZE: (f32, f32) = (1080.0, 760.0);

/// The `--window` entry point.
pub fn run() -> ExitCode {
    // Keep the heap small: big decode buffers go through mmap (returned on free) and the
    // few threads share two arenas instead of one each. First thing, before the client's
    // reader thread or any GPUI thread exists.
    // SAFETY: mallopt only sets allocator parameters; no other thread exists yet.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 128 * 1024);
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
    let path = socket_path(&runtime_dir(), &Paths::from_env().config_dir);
    let (client, snapshot, memory, rx) = match CoreClient::connect(&path) {
        Ok(v) => v,
        Err(e) => {
            return match e.kind() {
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused => {
                    eprintln!("wallpaper-shuffler: no running instance");
                    ExitCode::from(1)
                }
                // The daemon refused the attach (a window is already open, version mismatch).
                std::io::ErrorKind::PermissionDenied => {
                    eprintln!("wallpaper-shuffler: {e}");
                    ExitCode::SUCCESS
                }
                _ => {
                    eprintln!("wallpaper-shuffler: cannot attach to the running instance: {e}");
                    ExitCode::from(1)
                }
            };
        }
    };
    gpui_platform::application().with_quit_mode(QuitMode::Explicit).run(move |cx: &mut App| {
        // Chromium draws greyscale text; GPUI's Linux default is subpixel (colour fringes).
        cx.set_text_rendering_mode(gpui::TextRenderingMode::Grayscale);
        cx.bind_keys(crate::ui::controls::text_input::key_bindings());
        let model = cx.new(|_| ClientModel::new(client, snapshot));
        let memory = memory.unwrap_or_default();
        open_main_window(cx, model.clone(), &memory);
        cx.spawn(async move |cx| {
            while let Ok(ev) = rx.recv().await {
                let lost = matches!(ev, client::ClientEvent::Closed);
                match on_client_event(ev) {
                    ClientAction::Apply(msg) => {
                        model.update(cx, |m, cx| m.apply_msg(msg, cx));
                    }
                    ClientAction::Activate => {
                        cx.update(|cx| {
                            if let Some(w) = cx.windows().first() {
                                let _ = w.update(cx, |_, window, _| window.activate_window());
                            }
                        });
                    }
                    ClientAction::Exit(c) => {
                        EXIT_CODE.store(c, Ordering::Relaxed);
                        if lost {
                            model.update(cx, |m, cx| m.connection_lost(cx));
                        }
                        cx.update(|cx| cx.quit());
                        break;
                    }
                }
            }
        })
        .detach();
    });
    ExitCode::from(EXIT_CODE.load(Ordering::Relaxed) as u8)
}

/// Bounds of the window to restore or the centred default.
fn initial_bounds(cx: &App, memory: &WindowMemory) -> Bounds<gpui::Pixels> {
    match &memory.bounds {
        Some(b) => Bounds::new(
            point(px(b.x), px(b.y)),
            size(px(b.width.max(MIN_SIZE.0)), px(b.height.max(MIN_SIZE.1))),
        ),
        None => Bounds::centered(None, size(px(DEFAULT_SIZE.0), px(DEFAULT_SIZE.1)), cx),
    }
}

fn window_icon() -> Option<Arc<image::RgbaImage>> {
    image::load_from_memory_with_format(
        include_bytes!("../../assets/icons/icon_128.png"),
        image::ImageFormat::Png,
    )
    .ok()
    .map(|i| Arc::new(i.into_rgba8()))
}

pub fn open_main_window(cx: &mut App, model: Entity<ClientModel>, memory: &WindowMemory) {
    let bounds = initial_bounds(cx, memory);
    let options = WindowOptions {
        window_bounds: Some(if memory.maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        }),
        titlebar: Some(TitlebarOptions {
            title: Some("Wallpaper Shuffler".into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        window_decorations: Some(WindowDecorations::Client),
        window_min_size: Some(size(px(MIN_SIZE.0), px(MIN_SIZE.1))),
        app_id: Some("wallpaper-shuffler".into()),
        icon: window_icon(),
        ..Default::default()
    };
    let memory = memory.clone();
    let opening = cx.open_window(options, move |window, cx| {
        let view = cx.new(|cx| MainView::new(model, &memory, window, cx));
        let closing = view.clone();
        window.on_window_should_close(cx, move |window, cx| {
            closing.update(cx, |v, cx| v.detach_and_quit(window, cx));
            true
        });
        window.activate_window();
        view
    });
    cx.spawn(async move |cx| {
        if let Err(e) = opening.await {
            eprintln!("wallpaper-shuffler: cannot open the window: {e}");
            EXIT_CODE.store(1, Ordering::Relaxed);
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}

/// What the daemon should remember about this window.
pub fn bounds_memory(window: &gpui::Window, search: String, scroll_y: f32) -> WindowMemory {
    let (bounds, maximized) = match window.window_bounds() {
        WindowBounds::Windowed(b) => (b, false),
        WindowBounds::Maximized(b) => (b, true),
        WindowBounds::Fullscreen(b) => (b, false),
    };
    WindowMemory {
        bounds: Some(BoundsView {
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            width: f32::from(bounds.size.width),
            height: f32::from(bounds.size.height),
        }),
        maximized,
        search,
        scroll_y,
    }
}
