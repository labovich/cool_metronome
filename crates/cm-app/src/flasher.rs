//! The beat flasher: a borderless, always-on-top window that lights up on
//! every beat (downbeat, other beats and taps in their own colors) and can
//! show the beat number. Drag to move, edges to resize, right-click for
//! Reset position / Close, Esc closes.

use crate::i18n::I18n;
use crate::keymap::{self, Action};
use crate::player::Player;
use crate::settings::FlasherSettings;
use crate::theme::{self, Palette};
use cm_core::BeatLevel;
use egui::{
    Align2, Color32, Id, Key, Pos2, Sense, Vec2, ViewportBuilder, ViewportCommand, ViewportId, vec2,
};
use std::time::{Duration, Instant};

/// How long a flash stays lit.
const FLASH: Duration = Duration::from_millis(120);
/// Default window size in points.
pub const DEFAULT_SIZE: Vec2 = vec2(200.0, 200.0);

#[derive(Debug, Default)]
pub struct Flasher {
    /// Where the window opens, fixed while it is open (see `show`).
    builder: Option<ViewportBuilder>,
}

impl Flasher {
    /// Shows the window while `s.open`. `anchor` is where a reset puts it
    /// (next to the main window). Returns when it must be redrawn to end a
    /// flash, and the shortcuts pressed while it had the keyboard (they work
    /// as in the main window).
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        s: &mut FlasherSettings,
        player: &Player,
        i18n: &I18n,
        anchor: Pos2,
    ) -> (Option<Duration>, Vec<Action>) {
        if !s.open {
            self.builder = None;
            return (None, Vec::new());
        }
        // Built once per opening: egui turns builder changes into window
        // commands, so a builder that followed the window would fight the user.
        let builder = self
            .builder
            .get_or_insert_with(|| {
                let size = s.size().map_or(DEFAULT_SIZE, Vec2::from);
                let pos = s.position().map_or(anchor, Pos2::from);
                ViewportBuilder::default()
                    .with_title(i18n.tr("flasher-title"))
                    .with_decorations(false)
                    .with_window_level(egui::WindowLevel::AlwaysOnTop)
                    .with_inner_size(size)
                    .with_min_inner_size([60.0, 60.0])
                    .with_position(pos)
                    // Opening (also with the app) must not take the keyboard.
                    .with_active(false)
            })
            .clone();
        let now = Instant::now();
        let mut wake = None;
        let mut actions = Vec::new();
        ctx.show_viewport_immediate(ViewportId::from_hash_of("flasher"), builder, |ui, _| {
            let vctx = ui.ctx().clone();
            vctx.input_mut(|i| {
                i.events
                    .retain(|e| match keymap::key_action(keymap::DEFAULT_KEYMAP, e) {
                        Some(a) => {
                            actions.push(a);
                            false
                        }
                        None => true,
                    });
            });
            let (close, minimized, outer, inner) = vctx.input(|i| {
                let v = i.viewport();
                (
                    v.close_requested() || i.key_pressed(Key::Escape),
                    v.minimized == Some(true),
                    v.outer_rect,
                    v.inner_rect,
                )
            });
            if close {
                s.open = false;
            }
            if !minimized {
                if let Some(r) = outer {
                    s.position = Some(r.min.into());
                }
                if let Some(r) = inner {
                    s.size = Some(r.size().into());
                }
            }

            let p = Palette::of(vctx.theme());
            let (color, number, until) = flash(s, player, now);
            wake = until;
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(color.unwrap_or(p.bg)))
                .show(ui, |ui| {
                    let rect = ui.max_rect();
                    let bg = ui.interact(rect, Id::unique("flasher-bg"), Sense::click_and_drag());
                    if bg.drag_started() {
                        vctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    }
                    egui::Popup::context_menu(&bg).show(|ui| {
                        ui.set_min_width(140.0);
                        if ui.button(i18n.tr("flasher-reset")).clicked() {
                            vctx.send_viewport_cmd(ViewportCommand::OuterPosition(anchor));
                            vctx.send_viewport_cmd(ViewportCommand::InnerSize(DEFAULT_SIZE));
                        }
                        if ui.button(i18n.tr("flasher-close")).clicked() {
                            s.open = false;
                        }
                    });
                    if let Some(n) = number.filter(|_| s.number) {
                        let text_color = match color {
                            Some(c) => contrast(c),
                            None => p.text2,
                        };
                        let size = (rect.height().min(rect.width()) * 0.5).max(10.0);
                        ui.painter().text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            n.to_string(),
                            theme::bold(size),
                            text_color,
                        );
                    }
                    ui.painter().rect_stroke(
                        rect,
                        0.0,
                        egui::Stroke::new(1.0, p.border),
                        egui::StrokeKind::Inside,
                    );
                    crate::app::resize_grips(ui, rect);
                });
        });
        if !s.open {
            ctx.request_repaint();
        }
        (wake, actions)
    }
}

/// The flash color (if lit), the beat number to show, and when the flash ends.
fn flash(
    s: &FlasherSettings,
    player: &Player,
    now: Instant,
) -> (Option<Color32>, Option<usize>, Option<Duration>) {
    let lit = |since: Instant| {
        let age = now.saturating_duration_since(since);
        (age < FLASH).then(|| FLASH - age)
    };
    let beat = player.audible_beat(now);
    let subunits = usize::from(player.meter().subunits());
    let number = beat.map(|(cell, _)| cell / subunits + 1);
    if let Some(left) = player.last_tap().and_then(lit) {
        return (Some(s.tap_color()), number, Some(left));
    }
    if let Some((cell, since)) = beat
        && let Some(left) = lit(since)
    {
        let level = player.meter().cells().get(cell).copied();
        if level != Some(BeatLevel::Mute) {
            let color = if cell == 0 {
                s.downbeat_color()
            } else {
                s.beat_color()
            };
            return (Some(color), number, Some(left));
        }
    }
    (None, number, None)
}

/// Black or white, whichever reads better on `c`.
fn contrast(c: Color32) -> Color32 {
    let l = 0.2126 * f32::from(c.r()) + 0.7152 * f32::from(c.g()) + 0.0722 * f32::from(c.b());
    if l > 140.0 {
        Color32::from_rgb(0x1A, 0x12, 0x05)
    } else {
        Color32::WHITE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readable_numbers() {
        assert_eq!(contrast(theme::ACCENT), Color32::from_rgb(0x1A, 0x12, 0x05));
        assert_eq!(
            contrast(Color32::from_rgb(0x30, 0x30, 0x80)),
            Color32::WHITE
        );
    }
}
