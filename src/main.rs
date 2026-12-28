mod format;
mod github;
mod local;
mod login;
mod panel;
mod preferences;
mod settings;
mod store;
mod tray;

use std::time::{Duration, Instant};

use futures::StreamExt as _;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, DisplayId, Entity, Pixels, Size,
    WindowBounds, WindowKind, WindowOptions, point, px, size,
};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSEvent, NSScreen};
use objc2_foundation::{NSNumber, ns_string};

use crate::{
    panel::{Page, Panel, panel_size},
    settings::Settings,
    store::Store,
    tray::{Tray, TrayAction},
};

struct Onyx {
    store: Entity<Store>,
    tray: Tray,
    panel: Option<AnyWindowHandle>,
    closed_at: Option<Instant>,
}

impl Onyx {
    fn new(settings: Settings, tray: Tray, cx: &mut Context<Self>) -> Self {
        let store = cx.new(|cx| Store::new(settings, cx));
        cx.observe(&store, |this, store, cx| {
            let store = store.read(cx);
            let count = if store.settings().features.menu_bar_count {
                store.active_count()
            } else {
                0
            };
            this.tray.update(store.overall(), count);
        })
        .detach();
        Self {
            store,
            tray,
            panel: None,
            closed_at: None,
        }
    }

    fn handle(&mut self, action: TrayAction, cx: &mut Context<Self>) {
        match action {
            TrayAction::Toggle => self.toggle(cx),
            TrayAction::Refresh => self.store.update(cx, Store::refresh),
            TrayAction::Settings => self.open(Page::Settings, cx),
            TrayAction::Quit => cx.quit(),
        }
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        if self.close(cx) {
            return;
        }
        // The click that lands on the icon has already closed the panel by taking its focus.
        let just_closed = self
            .closed_at
            .is_some_and(|at| at.elapsed() < Duration::from_millis(300));
        if !just_closed {
            self.open(Page::Runs, cx);
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) -> bool {
        self.panel.take().is_some_and(|panel| {
            panel
                .update(cx, |_, window, _| window.remove_window())
                .is_ok()
        })
    }

    fn open(&mut self, page: Page, cx: &mut Context<Self>) {
        self.close(cx);
        let (display_id, bounds) =
            panel_bounds(panel_size(self.store.read(cx).settings().scale), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id,
            titlebar: None,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            ..Default::default()
        };
        let onyx = cx.entity();
        let store = self.store.clone();
        // Building the panel reads entities, so wait until this update ends.
        cx.defer(move |cx| {
            store.update(cx, Store::refresh);
            let on_close = {
                let onyx = onyx.clone();
                move |cx: &mut App| {
                    onyx.update(cx, |onyx, _| {
                        onyx.panel = None;
                        onyx.closed_at = Some(Instant::now());
                    });
                }
            };
            let opened = gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| Panel::new(store, page, on_close, window, cx))
            });
            cx.spawn(async move |cx| match opened.await {
                Ok((window, _)) => onyx.update(cx, |onyx, cx| {
                    onyx.panel = Some(window);
                    cx.activate(true);
                }),
                Err(error) => eprintln!("panel: {error:#}"),
            })
            .detach();
        });
    }
}

/// Below the menu bar of the screen with the pointer, centered on it. The coordinates are
/// relative to that screen, as GPUI expects.
fn panel_bounds(panel: Size<Pixels>, cx: &App) -> (Option<DisplayId>, Bounds<Pixels>) {
    let (width, height) = (f64::from(panel.width), f64::from(panel.height));
    let mouse = NSEvent::mouseLocation();
    let screen = MainThreadMarker::new().and_then(|marker| {
        NSScreen::screens(marker).into_iter().find(|screen| {
            let frame = screen.frame();
            (frame.origin.x..=frame.origin.x + frame.size.width).contains(&mouse.x)
                && (frame.origin.y..=frame.origin.y + frame.size.height).contains(&mouse.y)
        })
    });
    let Some(screen) = screen else {
        return (None, Bounds::centered(None, panel, cx));
    };
    let display = screen
        .deviceDescription()
        .objectForKey(ns_string!("NSScreenNumber"))
        .and_then(|number| number.downcast::<NSNumber>().ok())
        .map(|number| DisplayId::new(number.unsignedIntValue().into()));
    let (frame, visible) = (screen.frame(), screen.visibleFrame());
    let menu_bar = (frame.origin.y + frame.size.height) - (visible.origin.y + visible.size.height);
    let x = (mouse.x - frame.origin.x - width / 2.0)
        .min(frame.size.width - width - 8.0)
        .max(8.0);
    let height = height.min(visible.size.height - 16.0);
    let bounds = Bounds::new(
        point(px(x as f32), px(menu_bar as f32 + 6.0)),
        size(panel.width, px(height as f32)),
    );
    (display, bounds)
}

fn hide_dock_icon() {
    if let Some(marker) = MainThreadMarker::new() {
        NSApplication::sharedApplication(marker)
            .setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    }
}

fn main() {
    // The store loads the file again and reports its errors.
    let settings = Settings::load().unwrap_or_default();
    let open_at_start = settings.repos.is_empty() || std::env::args().any(|arg| arg == "--open");
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            hide_dock_icon();
            cx.set_app_identity(settings::APP_ID, "Onyx");
            cx.on_system_notification_response(|response, cx| cx.open_url(&response.tag));
            let (tray, mut actions) = match Tray::new() {
                Ok(tray) => tray,
                Err(error) => {
                    eprintln!("menu bar icon: {error:#}");
                    return cx.quit();
                }
            };
            let onyx = cx.new(|cx| Onyx::new(settings, tray, cx));
            if open_at_start {
                onyx.update(cx, |onyx, cx| onyx.open(Page::Runs, cx));
            }
            // This task owns the app state, icon included, for the whole run.
            cx.spawn(async move |cx| {
                while let Some(action) = actions.next().await {
                    onyx.update(cx, |onyx, cx| onyx.handle(action, cx));
                }
            })
            .detach();
        });
}
