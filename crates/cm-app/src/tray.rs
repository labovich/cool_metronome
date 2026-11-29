//! The tray icon and its menu: Show/Hide, Play/Stop, Options…, Quit.
//! A left click on the icon shows or hides the window.
//!
//! Menu and icon events arrive through handlers that queue a command and
//! wake the app, so they work while the window is hidden.

use crate::i18n::I18n;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

/// What the tray asks the app to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    ToggleWindow,
    TogglePlay,
    Options,
    Quit,
}

pub struct Tray {
    _icon: TrayIcon,
    commands: Receiver<TrayCommand>,
    show: MenuItem,
    play: MenuItem,
    /// Labels last shown: (window visible, playing).
    shown: Option<(bool, bool)>,
}

impl std::fmt::Debug for Tray {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Tray")
    }
}

const ID_SHOW: &str = "show";
const ID_PLAY: &str = "play";
const ID_OPTIONS: &str = "options";
const ID_QUIT: &str = "quit";

impl Tray {
    /// Creates the tray icon; `None` where the system has no tray.
    pub fn new(ctx: &egui::Context, i18n: &I18n, icon: (Vec<u8>, u32)) -> Option<Self> {
        let (tx, commands) = channel();
        let show = MenuItem::with_id(ID_SHOW, i18n.tr("tray-hide"), true, None);
        let play = MenuItem::with_id(ID_PLAY, i18n.tr("play"), true, None);
        let options = MenuItem::with_id(ID_OPTIONS, i18n.tr("options-open"), true, None);
        let quit = MenuItem::with_id(ID_QUIT, i18n.tr("tray-quit"), true, None);
        let menu = Menu::new();
        menu.append(&show).ok()?;
        menu.append(&play).ok()?;
        menu.append(&options).ok()?;
        menu.append(&PredefinedMenuItem::separator()).ok()?;
        menu.append(&quit).ok()?;

        let (menu_tx, menu_ctx) = (tx.clone(), ctx.clone());
        MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
            let command = match e.id.0.as_str() {
                ID_SHOW => TrayCommand::ToggleWindow,
                ID_PLAY => TrayCommand::TogglePlay,
                ID_OPTIONS => TrayCommand::Options,
                ID_QUIT => TrayCommand::Quit,
                _ => return,
            };
            send(&menu_tx, &menu_ctx, command);
        })));
        let icon_ctx = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = e
            {
                send(&tx, &icon_ctx, TrayCommand::ToggleWindow);
            }
        }));

        let (rgba, size) = icon;
        let icon = tray_icon::Icon::from_rgba(rgba, size, size).ok()?;
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip(i18n.tr("app-title"))
            .with_icon(icon)
            .build()
            .ok()?;
        Some(Self {
            _icon: tray,
            commands,
            show,
            play,
            shown: None,
        })
    }

    /// Commands queued since the last call.
    pub fn commands(&self) -> impl Iterator<Item = TrayCommand> + '_ {
        self.commands.try_iter()
    }

    /// Keeps the menu labels in step with the window and playback.
    pub fn update(&mut self, visible: bool, playing: bool, i18n: &I18n) {
        if self.shown == Some((visible, playing)) {
            return;
        }
        self.shown = Some((visible, playing));
        self.show
            .set_text(i18n.tr(if visible { "tray-hide" } else { "tray-show" }));
        self.play
            .set_text(i18n.tr(if playing { "stop" } else { "play" }));
    }
}

fn send(tx: &Sender<TrayCommand>, ctx: &egui::Context, command: TrayCommand) {
    let _ = tx.send(command);
    ctx.request_repaint();
}
