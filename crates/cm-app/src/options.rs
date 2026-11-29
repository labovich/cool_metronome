//! The options window: a separate OS window with tabs (Interface, Audio,
//! Volume). It edits the settings in place; the app applies the changes.

use crate::i18n::I18n;
use crate::player::Player;
use crate::settings::{
    AudioSettings, FlasherSettings, InterfaceSettings, SoundSettings, ThemeChoice, VolumeSettings,
    color_hex,
};
use crate::theme::{self, Palette};
use egui::{ComboBox, DragValue, Grid, Key, RichText, Slider, Ui, ViewportBuilder, ViewportId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Interface,
    Audio,
    Volume,
    Sound,
}

impl Tab {
    const ALL: [Tab; 4] = [Self::Interface, Self::Audio, Self::Volume, Self::Sound];

    fn id(self) -> &'static str {
        match self {
            Self::Interface => "options-tab-interface",
            Self::Audio => "options-tab-audio",
            Self::Volume => "options-tab-volume",
            Self::Sound => "options-tab-sound",
        }
    }
}

/// The settings the window edits.
pub struct Editable<'a> {
    pub interface: &'a mut InterfaceSettings,
    pub audio: &'a mut AudioSettings,
    pub volume: &'a mut VolumeSettings,
    pub sounds: &'a mut SoundSettings,
    pub flasher: &'a mut FlasherSettings,
}

#[derive(Debug, Default)]
pub struct OptionsWindow {
    pub open: bool,
    tab: Tab,
    /// Output device names, listed when the Audio tab is first shown.
    devices: Option<Vec<String>>,
}

impl OptionsWindow {
    /// Shows the window while it is open. `on_top` follows the main window.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        mut edit: Editable<'_>,
        player: &mut Player,
        i18n: &I18n,
        on_top: bool,
    ) {
        if !self.open {
            self.devices = None;
            return;
        }
        let title = i18n.tr("options-title");
        let mut builder = ViewportBuilder::default()
            .with_title(&title)
            .with_inner_size([480.0, 430.0])
            .with_min_inner_size([420.0, 300.0]);
        if on_top {
            builder = builder.with_window_level(egui::WindowLevel::AlwaysOnTop);
        }
        ctx.show_viewport_immediate(ViewportId::from_hash_of("options"), builder, |ui, _| {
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
                    self.tabs(ui, i18n, &p);
                    ui.add_space(10.0);
                    egui::ScrollArea::vertical().show(ui, |ui| match self.tab {
                        Tab::Interface => {
                            interface_tab(ui, edit.interface, i18n);
                            flasher_section(ui, edit.flasher, i18n, &p);
                        }
                        Tab::Audio => self.audio_tab(ui, edit.audio, player, i18n, &p),
                        Tab::Volume => volume_tab(ui, &mut edit, player, i18n),
                        Tab::Sound => sound_tab(ui, edit.sounds, player, i18n, &p),
                    });
                });
        });
        if !self.open {
            // Let the main window drop the closed viewport.
            ctx.request_repaint();
        }
    }

    fn tabs(&mut self, ui: &mut Ui, i18n: &I18n, p: &Palette) {
        ui.horizontal(|ui| {
            for tab in Tab::ALL {
                let text = RichText::new(i18n.tr(tab.id())).font(theme::bold(13.0));
                let text = if tab == self.tab {
                    text.color(p.text)
                } else {
                    text.color(p.text2)
                };
                if ui.selectable_label(tab == self.tab, text).clicked() {
                    self.tab = tab;
                }
            }
        });
    }

    fn audio_tab(
        &mut self,
        ui: &mut Ui,
        audio: &mut AudioSettings,
        player: &Player,
        i18n: &I18n,
        p: &Palette,
    ) {
        let devices = self
            .devices
            .get_or_insert_with(cm_audio::output_device_names);
        let default_name = i18n.tr("options-device-default");
        let mut refresh = false;
        Grid::new("audio")
            .num_columns(2)
            .spacing([16.0, 12.0])
            .show(ui, |ui| {
                ui.label(i18n.tr("options-device"));
                ui.horizontal(|ui| {
                    let shown = audio.device.clone().unwrap_or_else(|| default_name.clone());
                    ComboBox::from_id_salt("device")
                        .selected_text(shown)
                        .width(230.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut audio.device, None, &default_name);
                            for name in devices.iter() {
                                ui.selectable_value(&mut audio.device, Some(name.clone()), name);
                            }
                        });
                    refresh = ui.button(i18n.tr("options-refresh")).clicked();
                });
                ui.end_row();

                ui.label(i18n.tr("options-buffer"));
                ui.horizontal(|ui| {
                    let default = i18n.tr("options-buffer-default");
                    let label = |n: Option<u32>| match n {
                        None => default.clone(),
                        Some(n) => format!("{n}"),
                    };
                    ComboBox::from_id_salt("buffer")
                        .selected_text(label(audio.buffer()))
                        .width(120.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut audio.buffer, None, label(None));
                            for n in AudioSettings::BUFFERS {
                                ui.selectable_value(&mut audio.buffer, Some(n), label(Some(n)));
                            }
                        });
                    if let Some((frames, rate)) = player.block() {
                        let ms = f64::from(frames) * 1000.0 / f64::from(rate);
                        let text = i18n.tr_args(
                            "options-buffer-now",
                            &[("frames", frames.into()), ("ms", format!("{ms:.1}").into())],
                        );
                        ui.label(RichText::new(text).color(p.text2));
                    }
                });
                ui.end_row();

                ui.label(i18n.tr("options-now-playing"));
                match player.output_info() {
                    Some(info) => ui
                        .add(egui::Label::new(RichText::new(&info).color(p.text2)).truncate())
                        .on_hover_text(info),
                    None => {
                        ui.label(RichText::new(i18n.tr("options-no-output")).color(theme::ACCENT))
                    }
                };
                ui.end_row();
            });
        let refused = audio
            .buffer()
            .zip(player.block())
            .is_some_and(|(asked, (got, _))| asked != got);
        if refused {
            ui.add_space(8.0);
            ui.label(RichText::new(i18n.tr("options-buffer-refused")).color(p.text2));
        }
        if player.on_fallback() {
            ui.add_space(8.0);
            ui.label(RichText::new(i18n.tr("options-device-missing")).color(theme::ACCENT));
        }
        if refresh {
            self.devices = None;
        }
    }
}

fn interface_tab(ui: &mut Ui, s: &mut InterfaceSettings, i18n: &I18n) {
    Grid::new("interface")
        .num_columns(2)
        .spacing([16.0, 12.0])
        .show(ui, |ui| {
            ui.label(i18n.tr("options-theme"));
            ui.horizontal(|ui| {
                let current = s.theme();
                for t in ThemeChoice::ALL {
                    let label = i18n.tr(&format!("theme-{}", t.id()));
                    if ui.selectable_label(current == t, label).clicked() {
                        s.theme = t.id().to_owned();
                    }
                }
            });
            ui.end_row();

            ui.label(i18n.tr("options-slider-range"));
            ui.horizontal(|ui| {
                let (mut min, mut max) = s.slider_range();
                let bpm = format!(" {}", i18n.tr("bpm"));
                ui.add(DragValue::new(&mut min).range(1.0..=998.0).speed(1.0));
                ui.label("–");
                ui.add(
                    DragValue::new(&mut max)
                        .range(2.0..=999.0)
                        .speed(1.0)
                        .suffix(bpm),
                );
                s.slider_min = min;
                s.slider_max = max.max(min + 1.0);
            });
            ui.end_row();

            ui.label(i18n.tr("options-quick-jump"));
            ui.horizontal(|ui| {
                ui.add(
                    DragValue::new(&mut s.quick_jump)
                        .range(0.1..=100.0)
                        .speed(0.1)
                        .max_decimals(1),
                );
                ui.selectable_value(&mut s.quick_jump_percent, false, i18n.tr("bpm"));
                ui.selectable_value(&mut s.quick_jump_percent, true, "%");
            });
            ui.end_row();

            ui.label(i18n.tr("options-tap"));
            ui.checkbox(&mut s.tap_fractional, i18n.tr("options-tap-fractional"));
            ui.end_row();
        });
    ui.add_space(14.0);
    if ui.button(i18n.tr("options-defaults")).clicked() {
        *s = InterfaceSettings::default();
    }
}

fn volume_tab(ui: &mut Ui, edit: &mut Editable<'_>, player: &mut Player, i18n: &I18n) {
    let v = &mut *edit.volume;
    Grid::new("volume")
        .num_columns(2)
        .spacing([16.0, 10.0])
        .show(ui, |ui| {
            let slots = [
                ("options-slot-accent", &mut v.accent_db),
                ("options-slot-normal", &mut v.normal_db),
                ("options-slot-sub", &mut v.sub_db),
                ("options-slot-bell", &mut v.bell_db),
            ];
            let try_label = i18n.tr("options-try");
            for (slot, (id, db)) in slots.into_iter().enumerate() {
                ui.label(i18n.tr(id));
                ui.horizontal(|ui| {
                    ui.add(
                        Slider::new(db, VolumeSettings::MIN_DB..=0.0)
                            .step_by(0.5)
                            .suffix(" dB"),
                    );
                    if ui.button(&try_label).clicked() {
                        player.preview(slot);
                    }
                });
                ui.end_row();
            }

            let off = i18n.tr("options-off");
            ui.label(i18n.tr("options-pan"));
            let (left, right, center) = (
                i18n.tr("options-pan-left"),
                i18n.tr("options-pan-right"),
                i18n.tr("options-pan-center"),
            );
            ui.add(
                Slider::new(&mut v.pan, -1.0..=1.0)
                    .step_by(0.05)
                    .custom_formatter(move |x, _| {
                        #[allow(clippy::cast_possible_truncation)]
                        let pct = (x.abs() * 100.0).round() as i32;
                        match x {
                            x if x < -0.001 => format!("{left} {pct}"),
                            x if x > 0.001 => format!("{right} {pct}"),
                            _ => center.clone(),
                        }
                    }),
            );
            ui.end_row();

            ui.label(i18n.tr("options-fade-in"));
            ui.add(
                Slider::new(&mut v.fade_in, 0.0..=VolumeSettings::MAX_FADE)
                    .step_by(0.5)
                    .custom_formatter(move |x, _| {
                        if x <= 0.0 {
                            off.clone()
                        } else {
                            format!("{x:.1} s")
                        }
                    }),
            );
            ui.end_row();

            ui.label("");
            ui.checkbox(&mut v.boost, i18n.tr("options-boost"));
            ui.end_row();
            ui.label("");
            ui.checkbox(&mut v.accent_mix, i18n.tr("options-accent-mix"));
            ui.end_row();
            ui.label("");
            ui.checkbox(&mut v.bell, i18n.tr("options-bell"));
            ui.end_row();
        });
    ui.add_space(14.0);
    if ui.button(i18n.tr("options-defaults")).clicked() {
        *v = VolumeSettings::default();
    }
}

/// Own sound files per slot: choose, back to built-in, try.
fn sound_tab(
    ui: &mut Ui,
    sounds: &mut SoundSettings,
    player: &mut Player,
    i18n: &I18n,
    p: &Palette,
) {
    const SLOTS: [&str; 4] = [
        "options-slot-accent",
        "options-slot-normal",
        "options-slot-sub",
        "options-slot-bell",
    ];
    let builtin = i18n.tr("options-sound-builtin");
    let mut try_slot = None;
    Grid::new("sounds")
        .num_columns(2)
        .spacing([16.0, 12.0])
        .show(ui, |ui| {
            for (slot, file) in sounds.slots_mut().into_iter().enumerate() {
                ui.label(i18n.tr(SLOTS[slot]));
                ui.vertical(|ui| {
                    let name = file
                        .as_deref()
                        .and_then(|f| std::path::Path::new(f).file_name())
                        .map_or_else(|| builtin.clone(), |n| n.to_string_lossy().into_owned());
                    ui.set_max_width(280.0);
                    let shown = egui::Label::new(RichText::new(&name).color(p.text)).truncate();
                    let resp = ui.add(shown);
                    if let Some(full) = file.as_deref() {
                        resp.on_hover_text(full);
                    }
                    ui.horizontal(|ui| {
                        if ui.button(i18n.tr("options-sound-choose")).clicked()
                            && let Some(path) = pick_sound(i18n)
                        {
                            *file = Some(path.to_string_lossy().into_owned());
                        }
                        if file.is_some() && ui.button(&builtin).clicked() {
                            *file = None;
                        }
                        if ui.button(i18n.tr("options-try")).clicked() {
                            try_slot = Some(slot);
                        }
                    });
                    if let Some(e) = player.sound_error(slot) {
                        let text = i18n.tr_args(
                            "options-sound-error",
                            &[("reason", sound_error_text(i18n, e).into())],
                        );
                        ui.label(RichText::new(text).color(theme::ACCENT));
                    }
                });
                ui.end_row();
            }
        });
    ui.add_space(10.0);
    let hint = i18n.tr_args(
        "options-sound-hint",
        &[("seconds", format!("{}", cm_audio::MAX_SECONDS).into())],
    );
    ui.label(RichText::new(hint).color(p.text2));
    if let Some(slot) = try_slot {
        // The chosen file is applied before the next frame; try it then too.
        player.preview(slot);
    }
}

/// The system file dialog for a sound file (blocks until closed).
fn pick_sound(i18n: &I18n) -> Option<std::path::PathBuf> {
    rfd::FileDialog::new()
        .set_title(i18n.tr("options-sound-choose-title"))
        .add_filter(i18n.tr("options-sound-files"), &cm_audio::EXTENSIONS)
        .pick_file()
}

fn sound_error_text(i18n: &I18n, e: &cm_audio::SampleError) -> String {
    use cm_audio::SampleError as E;
    match e {
        E::Io(d) => i18n.tr_args("sound-error-io", &[("detail", d.as_str().into())]),
        E::UnknownFormat => i18n.tr("sound-error-format"),
        E::Decode(d) => i18n.tr_args("sound-error-decode", &[("detail", d.as_str().into())]),
        E::Empty => i18n.tr("sound-error-empty"),
    }
}

/// Options → Interface: the beat flasher and the visual offset.
fn flasher_section(ui: &mut Ui, f: &mut FlasherSettings, i18n: &I18n, p: &Palette) {
    ui.add_space(18.0);
    ui.label(RichText::new(i18n.tr("flasher-section")).font(theme::bold(14.0)));
    ui.add_space(8.0);
    Grid::new("flasher")
        .num_columns(2)
        .spacing([16.0, 12.0])
        .show(ui, |ui| {
            ui.label(i18n.tr("flasher-window"));
            ui.horizontal(|ui| {
                ui.checkbox(&mut f.open, i18n.tr("flasher-show"));
                ui.label(RichText::new(i18n.tr("flasher-key-hint")).color(p.text2));
            });
            ui.end_row();

            ui.label(i18n.tr("flasher-colors"));
            ui.horizontal(|ui| {
                let mut colors = [
                    ("flasher-downbeat", f.downbeat_color()),
                    ("flasher-beat", f.beat_color()),
                    ("flasher-tap", f.tap_color()),
                ];
                for (id, color) in &mut colors {
                    ui.color_edit_button_srgba(color);
                    ui.label(i18n.tr(id));
                    ui.add_space(6.0);
                }
                f.downbeat = color_hex(colors[0].1);
                f.beat = color_hex(colors[1].1);
                f.tap = color_hex(colors[2].1);
            });
            ui.end_row();

            ui.label("");
            ui.checkbox(&mut f.number, i18n.tr("flasher-number"));
            ui.end_row();

            ui.label(i18n.tr("flasher-offset"));
            let max = FlasherSettings::MAX_OFFSET_MS;
            ui.add(
                Slider::new(&mut f.offset_ms, -max..=max)
                    .step_by(5.0)
                    .suffix(" ms"),
            )
            .on_hover_text(i18n.tr("flasher-offset-hint"));
            ui.end_row();
        });
}
