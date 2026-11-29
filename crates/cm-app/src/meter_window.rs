//! The meter constructor: a separate window that edits the current meter
//! live (formula, cells per beat, length, the grid of cells).

use crate::i18n::I18n;
use crate::player::Player;
use crate::theme::{self, ACCENT, Palette};
use cm_core::{BeatLevel, Meter};
use egui::{
    Color32, CursorIcon, Grid, Id, Key, Pos2, Rect, RichText, Sense, Stroke, TextEdit, Ui,
    ViewportBuilder, ViewportId, pos2, vec2,
};
use std::time::Instant;

/// Cell circle size, gap between cells and extra gap between beats.
const CELL: f32 = 22.0;
const GAP: f32 = 6.0;
const BEAT_GAP: f32 = 10.0;

#[derive(Debug, Default)]
pub struct MeterWindow {
    pub open: bool,
    /// The formula being typed, and whether it parses.
    formula: String,
    formula_ok: bool,
    /// The meter the formula text was made for (to follow outside changes).
    formula_for: Option<Meter>,
}

impl MeterWindow {
    pub fn show(&mut self, ctx: &egui::Context, player: &mut Player, i18n: &I18n, on_top: bool) {
        if !self.open {
            self.formula_for = None;
            return;
        }
        let title = i18n.tr("meter-title");
        let mut builder = ViewportBuilder::default()
            .with_title(&title)
            .with_inner_size([480.0, 380.0])
            .with_min_inner_size([400.0, 300.0]);
        if on_top {
            builder = builder.with_window_level(egui::WindowLevel::AlwaysOnTop);
        }
        ctx.show_viewport_immediate(ViewportId::from_hash_of("meter"), builder, |ui, _| {
            let close = ui
                .ctx()
                .input(|i| i.viewport().close_requested() || i.key_pressed(Key::Escape));
            if close {
                self.open = false;
            }
            let p = Palette::of(ui.ctx().theme());
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(p.bg).inner_margin(16))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| self.contents(ui, player, i18n, &p));
                });
        });
        if !self.open {
            ctx.request_repaint();
        }
    }

    fn contents(&mut self, ui: &mut Ui, player: &mut Player, i18n: &I18n, p: &Palette) {
        let meter = player.meter().clone();
        // Follow changes made elsewhere (keys, menus, presets).
        if self.formula_for.as_ref() != Some(&meter) {
            self.formula = meter.groups().unwrap_or_default();
            self.formula_ok = true;
            self.formula_for = Some(meter.clone());
        }
        let mut new: Option<Meter> = None;

        Grid::new("meter-form")
            .num_columns(2)
            .spacing([16.0, 12.0])
            .show(ui, |ui| {
                ui.label(i18n.tr("meter-formula"));
                ui.horizontal(|ui| {
                    let edit = ui.add(TextEdit::singleline(&mut self.formula).desired_width(140.0));
                    if edit.changed() {
                        match Meter::from_groups(meter.subunits(), &self.formula) {
                            Ok(m) => {
                                self.formula_ok = true;
                                self.formula_for = Some(m.clone());
                                new = Some(m);
                            }
                            Err(_) => self.formula_ok = false,
                        }
                    }
                    let hint = if self.formula_ok {
                        RichText::new(i18n.tr("meter-formula-hint")).color(p.text2)
                    } else {
                        RichText::new(i18n.tr("meter-formula-bad")).color(ACCENT)
                    };
                    ui.label(hint);
                });
                ui.end_row();

                ui.label(i18n.tr("meter-subunits"));
                ui.horizontal(|ui| {
                    let s = meter.subunits();
                    if ui.add_enabled(s > 1, egui::Button::new("−")).clicked() {
                        new = meter.with_subunits(s - 1).ok();
                    }
                    ui.label(RichText::new(s.to_string()).font(theme::bold(14.0)));
                    if ui
                        .add_enabled(s < Meter::MAX_SUBUNITS, egui::Button::new("+"))
                        .clicked()
                    {
                        new = meter.with_subunits(s + 1).ok();
                    }
                });
                ui.end_row();

                ui.label(i18n.tr("meter-length"));
                ui.horizontal(|ui| {
                    let len = meter.len();
                    let s = usize::from(meter.subunits());
                    ui.label(i18n.tr("meter-beat"));
                    if ui.add_enabled(len > s, egui::Button::new("−")).clicked() {
                        new = meter.with_len(len - s).ok();
                    }
                    if ui
                        .add_enabled(len + s <= Meter::MAX_CELLS, egui::Button::new("+"))
                        .clicked()
                    {
                        new = meter.with_len(len + s).ok();
                    }
                    ui.add_space(8.0);
                    ui.label(i18n.tr("meter-cell"));
                    if ui.add_enabled(len > 1, egui::Button::new("−")).clicked() {
                        new = meter.with_len(len - 1).ok();
                    }
                    if ui
                        .add_enabled(len < Meter::MAX_CELLS, egui::Button::new("+"))
                        .clicked()
                    {
                        new = meter.with_len(len + 1).ok();
                    }
                });
                ui.end_row();
            });

        ui.add_space(6.0);
        let beats = format_beats(meter.bar_beats());
        let info = i18n.tr_args(
            "meter-info",
            &[("cells", meter.len().into()), ("beats", beats.into())],
        );
        ui.label(RichText::new(info).color(p.text2));
        ui.add_space(10.0);

        if let Some(i) = cell_grid(ui, &meter, player.audible_cell(Instant::now()), i18n, p) {
            let mut m = meter.clone();
            if let Some(level) = m.cells().get(i).copied() {
                m.set_level(i, level.cycled());
                new = Some(m);
            }
        }
        ui.add_space(6.0);
        ui.label(RichText::new(i18n.tr("meter-grid-hint")).color(p.text2));
        ui.add_space(12.0);
        if ui.button(i18n.tr("meter-reset")).clicked() {
            new = Some(Meter::default());
        }

        if let Some(m) = new
            && m != meter
        {
            player.set_meter(m);
        }
    }
}

/// "3.5" or "4".
fn format_beats(beats: f64) -> String {
    let s = format!("{beats:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The cells as clickable circles, beats set apart, wrapping into rows.
/// Returns the index of a clicked cell.
fn cell_grid(
    ui: &mut Ui,
    meter: &Meter,
    current: Option<usize>,
    i18n: &I18n,
    p: &Palette,
) -> Option<usize> {
    let subunits = usize::from(meter.subunits());
    let width = ui.available_width().max(CELL);
    // Positions, with a beat's cells kept on one row when possible.
    let mut pos: Vec<Pos2> = Vec::with_capacity(meter.len());
    let (mut x, mut y) = (0.0_f32, 0.0_f32);
    for i in 0..meter.len() {
        let beat_start = i % subunits == 0;
        if i > 0 && beat_start {
            x += BEAT_GAP;
        }
        let beat_cells = subunits.min(meter.len() - i);
        let need = if beat_start {
            beat_cells as f32 * (CELL + GAP)
        } else {
            CELL
        };
        if x > 0.0 && x + need > width {
            x = 0.0;
            y += CELL + GAP + 8.0;
        }
        pos.push(pos2(x, y));
        x += CELL + GAP;
    }
    let height = y + CELL + 4.0;
    let (area, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let mut clicked = None;
    for (i, (offset, level)) in pos.iter().zip(meter.cells()).enumerate() {
        let rect = Rect::from_min_size(area.min + offset.to_vec2(), vec2(CELL, CELL));
        let resp = ui
            .interact(rect, Id::unique(("meter-cell", i)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let level_id = match level {
            BeatLevel::Accent => "accent",
            BeatLevel::Normal => "normal",
            BeatLevel::Mute => "mute",
        };
        let label = i18n.tr_args(
            "beat-label",
            &[("number", (i + 1).into()), ("level", level_id.into())],
        );
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        let painter = ui.painter();
        let c = rect.center();
        let r = CELL / 2.0 - 2.0;
        // A beat start is drawn slightly larger.
        let r = if i % subunits == 0 { r } else { r - 2.0 };
        match level {
            BeatLevel::Accent => painter.circle_filled(c, r, ACCENT),
            BeatLevel::Normal => painter.circle_filled(c, r, p.beat),
            BeatLevel::Mute => painter.circle_stroke(c, r - 1.0, Stroke::new(2.0, p.border2)),
        };
        if current == Some(i) {
            painter.circle_stroke(c, r + 3.0, Stroke::new(2.0, p.text));
        } else if resp.hovered() {
            painter.circle_stroke(c, r + 3.0, Stroke::new(1.0, Color32::from_gray(128)));
        }
        if resp.clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beats_text() {
        assert_eq!(format_beats(4.0), "4");
        assert_eq!(format_beats(3.5), "3.5");
        assert_eq!(format_beats(2.25), "2.25");
    }
}
