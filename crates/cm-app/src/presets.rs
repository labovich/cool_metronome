//! Presets: named tempo + meter + subdivision, kept in `presets.toml` next
//! to the settings, and the window that manages them.

use crate::i18n::I18n;
use crate::player::Player;
use crate::settings::{self, load_file, save_file};
use crate::theme::{self, ACCENT, Palette};
use crate::view::meter_label;
use cm_core::{Meter, Rhythm, Subdivision, Tempo};
use egui::{Key, RichText, TextEdit, Ui, ViewportBuilder, ViewportId};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const FILE_NAME: &str = "presets.toml";
const SCHEMA_VERSION: u32 = 1;

/// One preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preset {
    pub name: String,
    /// BPM.
    pub tempo: f64,
    /// Cells per beat ("divisor").
    pub subunits: u8,
    /// Meter cells, see `Meter::from_grid`.
    pub grid: String,
    /// `Subdivision::id`.
    pub subdivision: String,
}

impl Default for Preset {
    fn default() -> Self {
        Self::new(
            String::new(),
            Tempo::DEFAULT,
            &Meter::default(),
            Subdivision::None,
        )
    }
}

impl Preset {
    pub fn new(name: String, tempo: Tempo, meter: &Meter, subdivision: Subdivision) -> Self {
        Self {
            name,
            tempo: tempo.bpm(),
            subunits: meter.subunits(),
            grid: meter.grid(),
            subdivision: subdivision.id().to_owned(),
        }
    }

    /// The preset made from what is playing now.
    pub fn current(name: String, player: &Player) -> Self {
        Self::new(name, player.tempo(), player.meter(), player.subdivision())
    }

    pub fn tempo(&self) -> Tempo {
        Tempo::from_bpm(self.tempo)
    }

    pub fn meter(&self) -> Meter {
        Meter::from_grid(self.subunits, &self.grid).unwrap_or_default()
    }

    pub fn subdivision(&self) -> Subdivision {
        Subdivision::from_id(&self.subdivision).unwrap_or_default()
    }

    /// True when `player` plays exactly this preset.
    pub fn is_playing_on(&self, player: &Player) -> bool {
        self.tempo() == player.tempo()
            && &self.meter() == player.meter()
            && self.subdivision() == player.subdivision()
    }

    pub fn apply(&self, player: &mut Player) {
        player.set_tempo(self.tempo());
        player.set_bar(self.meter(), self.subdivision());
    }

    /// Case-insensitive match on the name.
    fn matches(&self, query: &str) -> bool {
        query.is_empty() || self.name.to_lowercase().contains(&query.to_lowercase())
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct PresetFile {
    version: u32,
    preset: Vec<Preset>,
}

/// The preset list and its file; every change is written at once.
#[derive(Debug)]
pub struct Presets {
    items: Vec<Preset>,
    path: Option<PathBuf>,
    error: Option<String>,
}

impl Presets {
    /// The presets in the user profile.
    pub fn open() -> Self {
        Self::open_at(settings::settings_dir().map(|d| d.join(FILE_NAME)))
    }

    pub fn open_at(path: Option<PathBuf>) -> Self {
        let file: PresetFile = path.as_deref().map(load_file).unwrap_or_default();
        Self {
            items: file.preset,
            path,
            error: None,
        }
    }

    pub fn items(&self) -> &[Preset] {
        &self.items
    }

    pub fn add(&mut self, preset: Preset) {
        self.items.push(preset);
        self.save();
    }

    /// Replaces preset `i` (keeping its place).
    pub fn replace(&mut self, i: usize, preset: Preset) {
        if let Some(p) = self.items.get_mut(i) {
            *p = preset;
            self.save();
        }
    }

    pub fn rename(&mut self, i: usize, name: String) {
        if let Some(p) = self.items.get_mut(i) {
            p.name = name;
            self.save();
        }
    }

    pub fn remove(&mut self, i: usize) {
        if i < self.items.len() {
            self.items.remove(i);
            self.save();
        }
    }

    fn save(&mut self) {
        let Some(path) = &self.path else {
            return;
        };
        let file = PresetFile {
            version: SCHEMA_VERSION,
            preset: self.items.clone(),
        };
        self.error = save_file(path, &file).err().map(|e| e.to_string());
    }
}

/// The presets window.
#[derive(Debug, Default)]
pub struct PresetsWindow {
    pub open: bool,
    search: String,
    new_name: String,
    /// Preset being renamed, and the name typed so far.
    renaming: Option<(usize, String)>,
    /// Preset whose Delete was clicked once (a second click deletes).
    confirm_delete: Option<usize>,
}

impl PresetsWindow {
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        presets: &mut Presets,
        player: &mut Player,
        rhythms: &[Rhythm],
        i18n: &I18n,
        on_top: bool,
    ) {
        if !self.open {
            self.renaming = None;
            self.confirm_delete = None;
            return;
        }
        let title = i18n.tr("presets-title");
        let mut builder = ViewportBuilder::default()
            .with_title(&title)
            .with_inner_size([460.0, 440.0])
            .with_min_inner_size([380.0, 300.0]);
        if on_top {
            builder = builder.with_window_level(egui::WindowLevel::AlwaysOnTop);
        }
        ctx.show_viewport_immediate(ViewportId::from_hash_of("presets"), builder, |ui, _| {
            let close = ui.ctx().input(|i| i.viewport().close_requested());
            // Esc cancels a rename first, then closes the window.
            if ui.ctx().input(|i| i.key_pressed(Key::Escape)) && self.renaming.take().is_none() {
                self.open = false;
            }
            if close {
                self.open = false;
            }
            let p = Palette::of(ui.ctx().theme());
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(p.bg).inner_margin(16))
                .show(ui, |ui| {
                    self.contents(ui, presets, player, rhythms, i18n, &p)
                });
        });
        if !self.open {
            ctx.request_repaint();
        }
    }

    fn contents(
        &mut self,
        ui: &mut Ui,
        presets: &mut Presets,
        player: &mut Player,
        rhythms: &[Rhythm],
        i18n: &I18n,
        p: &Palette,
    ) {
        // Save the current settings under a new name.
        ui.horizontal(|ui| {
            let edit = ui.add(
                TextEdit::singleline(&mut self.new_name)
                    .hint_text(i18n.tr("presets-new-name"))
                    .desired_width(220.0),
            );
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let name = self.new_name.trim().to_owned();
            let save = ui
                .add_enabled(!name.is_empty(), egui::Button::new(i18n.tr("presets-save")))
                .clicked();
            if (save || enter) && !name.is_empty() {
                presets.add(Preset::current(name, player));
                self.new_name.clear();
            }
        });
        ui.add_space(8.0);
        ui.add(
            TextEdit::singleline(&mut self.search)
                .hint_text(i18n.tr("presets-search"))
                .desired_width(f32::INFINITY),
        );
        ui.add_space(8.0);
        if let Some(e) = &presets.error {
            let text = i18n.tr_args("presets-save-error", &[("detail", e.as_str().into())]);
            ui.label(RichText::new(text).color(ACCENT));
        }
        if presets.items().is_empty() {
            ui.label(RichText::new(i18n.tr("presets-empty")).color(p.text2));
            return;
        }

        enum Act {
            Apply(usize),
            Update(usize),
            Rename(usize, String),
            Delete(usize),
        }
        let mut act = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (i, preset) in presets.items().iter().enumerate() {
                if !preset.matches(self.search.trim()) {
                    continue;
                }
                ui.horizontal(|ui| {
                    if let Some((r, name)) = &mut self.renaming
                        && *r == i
                    {
                        let edit = ui.add(TextEdit::singleline(name).desired_width(200.0));
                        edit.request_focus();
                        if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            let name = name.trim().to_owned();
                            if !name.is_empty() {
                                act = Some(Act::Rename(i, name));
                            }
                        }
                        return;
                    }
                    let current = preset.is_playing_on(player);
                    let (label, _) = meter_label(&preset.meter(), rhythms, i18n);
                    let sub = i18n.tr(&format!("subdivision-{}", preset.subdivision().id()));
                    let details = format!("{} BPM · {label} · {sub}", preset.tempo());
                    let name = RichText::new(&preset.name).font(theme::bold(13.0));
                    // Buttons on the right first; the name and details take the rest.
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let delete = if self.confirm_delete == Some(i) {
                            RichText::new(i18n.tr("presets-delete-confirm")).color(ACCENT)
                        } else {
                            RichText::new(i18n.tr("presets-delete"))
                        };
                        if ui.button(delete).clicked() {
                            if self.confirm_delete == Some(i) {
                                act = Some(Act::Delete(i));
                            } else {
                                self.confirm_delete = Some(i);
                            }
                        }
                        if ui.button(i18n.tr("presets-rename")).clicked() {
                            self.renaming = Some((i, preset.name.clone()));
                        }
                        let update = ui
                            .add_enabled(!current, egui::Button::new(i18n.tr("presets-update")))
                            .on_hover_text(i18n.tr("presets-update-hint"));
                        if update.clicked() {
                            act = Some(Act::Update(i));
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.vertical(|ui| {
                                if ui.selectable_label(current, name).clicked() {
                                    act = Some(Act::Apply(i));
                                }
                                let details = RichText::new(details).color(p.text2).size(11.5);
                                ui.add(egui::Label::new(details).truncate());
                            });
                        });
                    });
                });
            }
        });
        match act {
            Some(Act::Apply(i)) => {
                if let Some(preset) = presets.items().get(i) {
                    preset.apply(player);
                }
                self.confirm_delete = None;
            }
            Some(Act::Update(i)) => {
                if let Some(old) = presets.items().get(i) {
                    let name = old.name.clone();
                    presets.replace(i, Preset::current(name, player));
                }
            }
            Some(Act::Rename(i, name)) => {
                presets.rename(i, name);
                self.renaming = None;
            }
            Some(Act::Delete(i)) => {
                presets.remove(i);
                self.confirm_delete = None;
                self.renaming = None;
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("cm-presets-{}-{name}.toml", std::process::id()))
    }

    fn sample(name: &str, bpm: f64) -> Preset {
        Preset::new(
            name.into(),
            Tempo::from_bpm(bpm),
            &Meter::from_groups(2, "2+2+3").unwrap(),
            Subdivision::Triple,
        )
    }

    #[test]
    fn list_round_trips_through_the_file() {
        let path = tmp("roundtrip");
        let _ = std::fs::remove_file(&path);
        let mut p = Presets::open_at(Some(path.clone()));
        assert!(p.items().is_empty());
        p.add(sample("Balkan 7/8", 132.0));
        p.add(sample("Slow", 60.0));
        p.rename(1, "Slow practice".into());
        p.replace(0, sample("Balkan 7/8", 140.0));
        let again = Presets::open_at(Some(path.clone()));
        assert_eq!(again.items().len(), 2);
        assert_eq!(again.items()[0].tempo(), Tempo::from_bpm(140.0));
        assert_eq!(
            again.items()[0].meter(),
            Meter::from_groups(2, "2+2+3").unwrap()
        );
        assert_eq!(again.items()[0].subdivision(), Subdivision::Triple);
        assert_eq!(again.items()[1].name, "Slow practice");
        let mut again = again;
        again.remove(0);
        assert_eq!(Presets::open_at(Some(path.clone())).items().len(), 1);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn search_ignores_case() {
        let p = sample("Son Clave practice", 100.0);
        assert!(p.matches(""));
        assert!(p.matches("clave"));
        assert!(p.matches("SON"));
        assert!(!p.matches("rumba"));
    }

    #[test]
    fn bad_values_fall_back() {
        let p = Preset {
            grid: "Xo".into(),
            subdivision: "nope".into(),
            tempo: f64::NAN,
            ..Preset::default()
        };
        assert_eq!(p.meter(), Meter::default());
        assert_eq!(p.subdivision(), Subdivision::None);
        assert_eq!(p.tempo(), Tempo::DEFAULT);
    }
}
