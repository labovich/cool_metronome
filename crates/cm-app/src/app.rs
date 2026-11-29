//! The eframe application: state, window chrome, keyboard and wheel,
//! settings, housekeeping, repaint scheduling, zoom.

use crate::flasher::Flasher;
use crate::i18n::I18n;
use crate::keymap::{self, Action, Wheel};
use crate::meter_window::MeterWindow;
use crate::options::{Editable, OptionsWindow};
use crate::player::Player;
use crate::presets::{Presets, PresetsWindow};
use crate::settings::{
    AudioSettings, FlasherSettings, InterfaceSettings, MetronomeState, Settings, SoundSettings,
    Store, ThemeChoice, VolumeSettings, WindowState,
};
use crate::theme::{self, Palette};
use crate::tray::{Tray, TrayCommand};
use crate::view::{TITLE_H, TempoEdit, View, WindowAction, window_menu};
use cm_core::{Meter, Rhythm};
use egui::{
    CursorIcon, Event, Id, Key, Modifiers, Rect, ResizeDirection, Sense, Stroke, StrokeKind, Vec2,
    ViewportCommand, WindowLevel, pos2, vec2,
};
use std::time::Instant;

/// Default window size in logical points (scaled by the OS display scale).
pub const DEFAULT_SIZE: Vec2 = vec2(440.0, 320.0);
/// Smallest full window.
pub const MIN_SIZE: Vec2 = vec2(380.0, 280.0);
/// The compact strip.
pub const COMPACT_SIZE: Vec2 = vec2(440.0, 96.0);
/// Window corner radius and resize grip width.
const RADIUS: f32 = 10.0;
const GRIP: f32 = 5.0;

/// UI zoom range on top of the OS display scale.
const ZOOM_MIN: f32 = 0.8;
const ZOOM_MAX: f32 = 2.0;
const ZOOM_STEP: f32 = 0.1;

#[derive(Debug)]
pub struct MetronomeApp {
    player: Player,
    i18n: I18n,
    rhythms: Vec<Rhythm>,
    tempo_edit: Option<TempoEdit>,
    wheel: Wheel,
    compact: bool,
    pinned: bool,
    /// Full window size to restore when leaving compact mode.
    full_size: Option<Vec2>,
    store: Store,
    /// Last good window position and full size (kept while minimized).
    placement: WindowState,
    interface: InterfaceSettings,
    audio: AudioSettings,
    volume: VolumeSettings,
    sounds: SoundSettings,
    options: OptionsWindow,
    meter_window: MeterWindow,
    presets: Presets,
    presets_window: PresetsWindow,
    tray: Option<Tray>,
    flasher: Flasher,
    flasher_settings: FlasherSettings,
    /// When the flasher must be redrawn to end its flash.
    flasher_wake: Option<std::time::Duration>,
    /// The window is hidden to the tray.
    hidden: bool,
    /// The theme last handed to egui.
    applied_theme: Option<ThemeChoice>,
}

impl MetronomeApp {
    /// `settings` were loaded by `store`; the window was already created
    /// with their size, position, level and compact size (see `main`).
    pub fn new(cc: &eframe::CreationContext<'_>, store: Store, settings: &Settings) -> Self {
        let ctx = cc.egui_ctx.clone();
        theme::install_fonts(&ctx);
        theme::install_visuals(&ctx);
        // Own zoom shortcuts (limited range; Ctrl+0 is reserved for subdivisions).
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        ctx.set_zoom_factor(settings.window.zoom.clamp(ZOOM_MIN, ZOOM_MAX));
        let m = &settings.metronome;
        let i18n = I18n::english();
        let tray = Tray::new(&ctx, &i18n, (crate::icons::app_icon_rgba(32), 32));
        let waker = cm_audio::Waker::new(move || ctx.request_repaint());
        Self {
            player: Player::new(waker, m.tempo(), m.meter(), m.subdivision(), m.volume()),
            i18n,
            tray,
            flasher: Flasher::default(),
            flasher_settings: settings.flasher.clone(),
            flasher_wake: None,
            hidden: false,
            rhythms: Rhythm::builtin(),
            tempo_edit: None,
            wheel: Wheel::default(),
            compact: settings.window.compact,
            pinned: settings.window.pinned,
            full_size: settings.window.size(MIN_SIZE.into()).map(Vec2::from),
            store,
            placement: settings.window.clone(),
            interface: settings.interface.clone(),
            audio: settings.audio.clone(),
            volume: settings.volume.clone(),
            sounds: settings.sounds.clone(),
            options: OptionsWindow::default(),
            meter_window: MeterWindow::default(),
            presets: Presets::open(),
            presets_window: PresetsWindow::default(),
            applied_theme: None,
        }
    }

    /// Hides the window to the tray, or shows it again in front.
    fn set_hidden(&mut self, ctx: &egui::Context, hidden: bool) {
        self.hidden = hidden;
        ctx.send_viewport_cmd(ViewportCommand::Visible(!hidden));
        if !hidden {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
    }

    /// Commands from the tray menu and icon (also while hidden).
    fn handle_tray(&mut self, ctx: &egui::Context) {
        let Some(tray) = &self.tray else {
            return;
        };
        let commands: Vec<TrayCommand> = tray.commands().collect();
        for command in commands {
            match command {
                TrayCommand::ToggleWindow => self.set_hidden(ctx, !self.hidden),
                TrayCommand::TogglePlay => self.player.toggle(),
                TrayCommand::Options => {
                    self.set_hidden(ctx, false);
                    self.options.open = true;
                }
                TrayCommand::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
            }
        }
        if let Some(tray) = &mut self.tray {
            tray.update(!self.hidden, self.player.is_playing(), &self.i18n);
        }
    }

    /// Hands the option values to the player and egui (setters ignore
    /// unchanged values, so this is cheap every frame).
    fn apply_options(&mut self, ctx: &egui::Context) {
        let p = &mut self.player;
        for (slot, db) in self.volume.slots_db().into_iter().enumerate() {
            p.set_slot_db(slot, db);
        }
        p.set_pan(self.volume.pan());
        p.set_bell(self.volume.bell);
        p.set_boost(self.volume.boost);
        p.set_fade_in(self.volume.fade_in());
        p.set_accent_mix(self.volume.accent_mix);
        p.set_tap_fractional(self.interface.tap_fractional);
        p.set_visual_offset(self.flasher_settings.offset_ms());
        p.set_device(self.audio.device.clone());
        p.set_buffer(self.audio.buffer());
        for slot in 0..4 {
            p.set_sound(slot, self.sounds.path(slot));
        }
        let theme = self.interface.theme();
        if self.applied_theme != Some(theme) {
            self.applied_theme = Some(theme);
            ctx.set_theme(theme.preference());
        }
    }

    /// The settings as they are now.
    fn snapshot(&mut self, ctx: &egui::Context) -> Settings {
        // Window geometry is only trusted while the window is shown normally.
        let (minimized, inner, outer) = ctx.input(|i| {
            let v = i.viewport();
            (v.minimized == Some(true), v.inner_rect, v.outer_rect)
        });
        if !minimized {
            if let Some(outer) = outer {
                self.placement.position = Some(outer.min.into());
            }
            let full = if self.compact {
                self.full_size
            } else {
                inner.map(|r| r.size())
            };
            if let Some(size) = full {
                self.placement.size = Some(size.into());
            }
        }
        let p = &self.player;
        Settings {
            metronome: MetronomeState::new(p.tempo(), p.meter(), p.subdivision(), p.volume()),
            window: WindowState {
                compact: self.compact,
                pinned: self.pinned,
                zoom: ctx.zoom_factor(),
                ..self.placement.clone()
            },
            interface: self.interface.clone(),
            audio: self.audio.clone(),
            volume: self.volume.clone(),
            sounds: self.sounds.clone(),
            flasher: self.flasher_settings.clone(),
            ..Settings::default()
        }
    }

    /// Asks for the next frame only when something will change by itself.
    fn schedule_repaint(&self, ctx: &egui::Context) {
        let now = Instant::now();
        let next = [
            self.player.next_tick(),
            self.player.next_visual_change(now),
            self.store.next_due(now),
            self.flasher_wake,
        ]
        .into_iter()
        .flatten()
        .min();
        if let Some(after) = next {
            ctx.request_repaint_after(after);
        }
    }

    /// Takes the shortcut and wheel events of this frame and applies them.
    /// Nothing is taken while a text field (the typed tempo) has the keyboard.
    fn handle_input(&mut self, ctx: &egui::Context) {
        let keys = !ctx.egui_wants_keyboard_input();
        // Menus and the volume popup keep the wheel for themselves.
        let wheel = !egui::Popup::is_any_open(ctx) && ctx.is_pointer_over_egui();
        let mut actions = Vec::new();
        ctx.input_mut(|i| {
            i.events.retain(|e| match e {
                Event::Key { .. } if keys => match keymap::key_action(keymap::DEFAULT_KEYMAP, e) {
                    Some(a) => {
                        actions.push(a);
                        false
                    }
                    None => true,
                },
                Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } if wheel => {
                    self.wheel.actions(*unit, *delta, *modifiers, &mut actions);
                    false
                }
                _ => true,
            });
        });
        let now = Instant::now();
        for action in actions {
            self.apply(action, now);
        }
    }

    fn apply(&mut self, action: Action, now: Instant) {
        let p = &mut self.player;
        match action {
            Action::TogglePlay => p.toggle(),
            Action::Tempo(d) => p.set_tempo(p.tempo().offset(d)),
            Action::TempoJump(n) => p.set_tempo(self.interface.quick_jump(p.tempo(), n)),
            Action::TempoScale(f) => p.set_tempo(p.tempo().scaled(f)),
            Action::Volume(d) => p.set_volume(p.volume() + d),
            Action::Tap => p.tap(now),
            Action::Meter(n) => p.set_meter(meter_for_key(n)),
            Action::Subdivision(s) => p.set_subdivision(s),
            Action::OpenOptions => self.options.open = true,
            Action::OpenMeter => self.meter_window.open = true,
            Action::OpenPresets => self.presets_window.open = true,
            Action::ToggleFlasher => self.flasher_settings.open ^= true,
        }
    }

    fn window_action(&mut self, ctx: &egui::Context, action: WindowAction) {
        match action {
            WindowAction::Drag => ctx.send_viewport_cmd(ViewportCommand::StartDrag),
            WindowAction::Minimize => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
            WindowAction::Close => ctx.send_viewport_cmd(ViewportCommand::Close),
            WindowAction::OpenOptions => self.options.open = true,
            WindowAction::OpenMeter => self.meter_window.open = true,
            WindowAction::OpenPresets => self.presets_window.open = true,
            WindowAction::HideToTray => self.set_hidden(ctx, true),
            WindowAction::ToggleFlasher => self.flasher_settings.open ^= true,
            WindowAction::TogglePin => {
                self.pinned = !self.pinned;
                let level = if self.pinned {
                    WindowLevel::AlwaysOnTop
                } else {
                    WindowLevel::Normal
                };
                ctx.send_viewport_cmd(ViewportCommand::WindowLevel(level));
            }
            WindowAction::ToggleCompact => {
                self.compact = !self.compact;
                if self.compact {
                    self.full_size = ctx.input(|i| i.viewport().inner_rect.map(|r| r.size()));
                    self.tempo_edit = None;
                    ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(COMPACT_SIZE));
                    ctx.send_viewport_cmd(ViewportCommand::InnerSize(COMPACT_SIZE));
                } else {
                    let size = self.full_size.unwrap_or(DEFAULT_SIZE).max(MIN_SIZE);
                    ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
                    ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(MIN_SIZE));
                }
            }
        }
    }
}

impl eframe::App for MetronomeApp {
    /// Runs on every pass, also while the window is minimized or hidden
    /// (then `ui` is skipped), so the audio housekeeping never stalls.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_tray(ctx);
        self.player.tick();
        let now = Instant::now();
        let settings = self.snapshot(ctx);
        self.store.update(settings, now);
        self.store.save_if_due(now);
        self.schedule_repaint(ctx);
    }

    /// Writes changes that are still waiting for the save delay.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.store.flush();
    }

    /// The window is transparent outside its rounded frame.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        handle_zoom(&ctx);
        self.handle_input(&ctx);
        let p = Palette::of(ctx.theme());
        let mut action = None;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let rect = ui.max_rect();
                ui.painter().rect(
                    rect,
                    RADIUS,
                    p.bg,
                    Stroke::new(1.0, p.border),
                    StrokeKind::Inside,
                );
                // Empty areas of the window: right-click menu.
                let bg = ui.interact(rect, Id::unique("window-bg"), Sense::click());
                if let Some(pick) = window_menu(&bg, &self.i18n) {
                    action = Some(pick);
                }
                let mut view = View {
                    player: &mut self.player,
                    i18n: &self.i18n,
                    rhythms: &self.rhythms,
                    tempo_edit: &mut self.tempo_edit,
                    slider_range: self.interface.slider_range(),
                    p,
                    now: Instant::now(),
                };
                if self.compact {
                    action = view.show_compact(ui, rect).or(action);
                } else {
                    let (title, content) = rect.split_top_bottom_at_y(rect.top() + TITLE_H);
                    let tray = self.tray.is_some();
                    action = view.title_bar(ui, title, self.pinned, tray).or(action);
                    action = view.show(ui, content).or(action);
                    resize_grips(ui, rect);
                }
            });
        if let Some(action) = action {
            self.window_action(&ctx, action);
        }
        self.options.show(
            &ctx,
            Editable {
                interface: &mut self.interface,
                audio: &mut self.audio,
                volume: &mut self.volume,
                sounds: &mut self.sounds,
                flasher: &mut self.flasher_settings,
            },
            &mut self.player,
            &self.i18n,
            self.pinned,
        );
        self.meter_window
            .show(&ctx, &mut self.player, &self.i18n, self.pinned);
        self.presets_window.show(
            &ctx,
            &mut self.presets,
            &mut self.player,
            &self.rhythms,
            &self.i18n,
            self.pinned,
        );
        // The flasher opens next to the main window.
        let anchor = ctx
            .input(|i| i.viewport().outer_rect)
            .map_or(egui::pos2(100.0, 100.0), |r| {
                r.right_top() + vec2(12.0, 0.0)
            });
        let (wake, actions) = self.flasher.show(
            &ctx,
            &mut self.flasher_settings,
            &self.player,
            &self.i18n,
            anchor,
        );
        self.flasher_wake = wake;
        let now = Instant::now();
        for action in actions {
            self.apply(action, now);
        }
        self.apply_options(&ctx);
        // Commands sent above may need a follow-up tick.
        self.schedule_repaint(&ctx);
    }
}

/// Meter preset keys 1–8: N beats, 5 is 3+2.
fn meter_for_key(n: u8) -> Meter {
    if n == 5 {
        Meter::from_formula("3+2").expect("valid preset")
    } else {
        Meter::simple(usize::from(n.max(1))).expect("1..=8 beats")
    }
}

/// Invisible grips along the window edges that start a native resize.
/// Added last, so they win over the widgets near the edges.
pub fn resize_grips(ui: &egui::Ui, rect: Rect) {
    use ResizeDirection as D;
    let (l, r, t, b) = (rect.left(), rect.right(), rect.top(), rect.bottom());
    let c = RADIUS;
    let grips = [
        (
            D::North,
            Rect::from_min_max(pos2(l + c, t), pos2(r - c, t + GRIP)),
        ),
        (
            D::South,
            Rect::from_min_max(pos2(l + c, b - GRIP), pos2(r - c, b)),
        ),
        (
            D::West,
            Rect::from_min_max(pos2(l, t + c), pos2(l + GRIP, b - c)),
        ),
        (
            D::East,
            Rect::from_min_max(pos2(r - GRIP, t + c), pos2(r, b - c)),
        ),
        (
            D::NorthWest,
            Rect::from_min_max(pos2(l, t), pos2(l + c, t + c)),
        ),
        (
            D::NorthEast,
            Rect::from_min_max(pos2(r - c, t), pos2(r, t + c)),
        ),
        (
            D::SouthWest,
            Rect::from_min_max(pos2(l, b - c), pos2(l + c, b)),
        ),
        (
            D::SouthEast,
            Rect::from_min_max(pos2(r - c, b - c), pos2(r, b)),
        ),
    ];
    for (dir, grip) in grips {
        let cursor = match dir {
            D::North | D::South => CursorIcon::ResizeVertical,
            D::East | D::West => CursorIcon::ResizeHorizontal,
            D::NorthWest | D::SouthEast => CursorIcon::ResizeNwSe,
            D::NorthEast | D::SouthWest => CursorIcon::ResizeNeSw,
        };
        let resp = ui
            .interact(
                grip,
                Id::unique(("grip", format!("{dir:?}"))),
                Sense::drag(),
            )
            .on_hover_cursor(cursor);
        if resp.drag_started() {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::BeginResize(dir));
        }
    }
}

/// Ctrl+= / Ctrl+− zoom by 10 % within 80–200 %, Ctrl+Shift+0 resets.
fn handle_zoom(ctx: &egui::Context) {
    let zoom = ctx.zoom_factor();
    let new = if take_key(ctx, Key::Num0, Modifiers::COMMAND | Modifiers::SHIFT) {
        1.0
    } else if take_key(ctx, Key::Equals, Modifiers::COMMAND)
        || take_key(ctx, Key::Plus, Modifiers::COMMAND)
    {
        zoom + ZOOM_STEP
    } else if take_key(ctx, Key::Minus, Modifiers::COMMAND) {
        zoom - ZOOM_STEP
    } else {
        return;
    };
    let new = ((new * 10.0).round() / 10.0).clamp(ZOOM_MIN, ZOOM_MAX);
    ctx.set_zoom_factor(new);
}

/// Consumes a press of `key` with exactly `mods` (Ctrl/Shift/Alt; Cmd on
/// macOS). Matches the physical key too, so it works with any keyboard
/// layout and with Shift changing the symbol (Shift+0 is ")").
fn take_key(ctx: &egui::Context, key: Key, mods: Modifiers) -> bool {
    ctx.input_mut(|i| {
        let before = i.events.len();
        i.events.retain(|e| {
            !matches!(
                e,
                Event::Key { key: k, physical_key, pressed: true, modifiers, .. }
                    if (*k == key || *physical_key == Some(key))
                        && modifiers.command == mods.command
                        && modifiers.shift == mods.shift
                        && modifiers.alt == mods.alt
            )
        });
        i.events.len() != before
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meter_keys() {
        assert_eq!(meter_for_key(1).label(), "1");
        assert_eq!(meter_for_key(4).label(), "4");
        assert_eq!(meter_for_key(5).label(), "3+2");
        assert_eq!(meter_for_key(8).len(), 8);
    }
}
