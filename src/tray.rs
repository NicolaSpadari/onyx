use std::sync::Arc;

use anyhow::{Context as _, Result};
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use gpui_kit::{
    AssetSource as _,
    assets::{AllAssets, IconName},
};
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::{Options, Tree},
};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

use crate::github::RunState;

/// Pixels of the image, drawn at half the size.
const SIZE: u32 = 36;
/// Pixels of the icon inside it: the margin matches the other menu bar icons.
const GLYPH: f32 = 25.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    Toggle,
    Refresh,
    Settings,
    Quit,
}

pub struct Tray {
    icon: TrayIcon,
    shown: (Option<RunState>, usize),
}

impl Tray {
    pub fn new() -> Result<(Self, UnboundedReceiver<TrayAction>)> {
        let (sender, receiver) = unbounded();
        let menu = Menu::with_items(&[
            &MenuItem::with_id("open", "Open Onyx", true, None),
            &MenuItem::with_id("refresh", "Refresh Now", true, None),
            &MenuItem::with_id("settings", "Settings…", true, None),
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id("quit", "Quit Onyx", true, None),
        ])?;
        MenuEvent::set_event_handler(Some({
            let sender = sender.clone();
            Arc::new(move |event: MenuEvent| {
                let action = match event.id().as_ref() {
                    "open" => TrayAction::Toggle,
                    "refresh" => TrayAction::Refresh,
                    "settings" => TrayAction::Settings,
                    _ => TrayAction::Quit,
                };
                sender.unbounded_send(action).ok();
            })
        }));
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                sender.unbounded_send(TrayAction::Toggle).ok();
            }
        }));
        let icon = TrayIconBuilder::new()
            .with_tooltip("Onyx")
            .with_icon_templated(icon(None)?)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()?;
        let tray = Self {
            icon,
            shown: (None, 0),
        };
        Ok((tray, receiver))
    }

    pub fn update(&mut self, state: Option<RunState>, active: usize) {
        if self.shown == (state, active) {
            return;
        }
        self.shown = (state, active);
        match icon(state) {
            Ok(icon) => {
                self.icon.set_icon_templated(Some(icon)).ok();
            }
            Err(error) => eprintln!("tray icon: {error:#}"),
        }
        self.icon
            .set_title((active > 0).then(|| active.to_string()));
    }
}

/// A Lucide icon as a template image, so macOS draws it like the rest of the menu bar.
fn icon(state: Option<RunState>) -> Result<Icon> {
    let name = match state {
        Some(RunState::Running | RunState::Queued) => IconName::CircleDotDashed,
        Some(RunState::Failure) => IconName::CircleX,
        Some(RunState::Success | RunState::Neutral) | None => IconName::CircleDot,
    };
    let svg = AllAssets
        .load(&name.path())?
        .context("the icon is not bundled")?;
    // Lucide strokes get too thin at this size.
    let svg = str::from_utf8(&svg)?.replace("stroke-width=\"2\"", "stroke-width=\"2.6\"");
    let tree = Tree::from_str(&svg, &Options::default())?;
    let mut pixels = Pixmap::new(SIZE, SIZE).context("empty icon")?;
    let scale = GLYPH / tree.size().width();
    let margin = (SIZE as f32 - GLYPH) / 2.0;
    resvg::render(
        &tree,
        Transform::from_row(scale, 0.0, 0.0, scale, margin, margin),
        &mut pixels.as_mut(),
    );
    Ok(Icon::from_rgba(pixels.take_demultiplied(), SIZE, SIZE)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_state_has_an_icon() {
        for state in [None, Some(RunState::Running), Some(RunState::Failure)] {
            assert!(icon(state).is_ok(), "{state:?}");
        }
    }
}
