//! The settings panel: starting with Windows, the alarm sound and updates.

use std::path::PathBuf;

use eframe::egui::{self, ComboBox, Id, Modal, Slider};

use crate::domain::window::{AlarmSound, Volume};
use crate::platform::{self, Autostart};
use crate::update::{Status, UpdateError};

/// What the open panel shows besides the preferences.
pub struct Panel {
    /// `None` if the setting cannot be changed.
    pub autostart: Option<bool>,
    /// The last change to it was refused.
    pub failed: bool,
    /// The user's own sound file can be played.
    pub custom: bool,
    /// The user's own file always plays at full volume.
    pub full_volume: bool,
}

pub enum SettingsAction {
    Autostart(bool),
    Sound(AlarmSound),
    Preview,
    /// The slider has moved. `released` once it is let go.
    Volume {
        volume: Volume,
        released: bool,
    },
    CheckUpdate,
    Close,
}

#[derive(Default)]
pub struct Settings {
    autostart: Option<Box<dyn Autostart>>,
    /// Where the user's own sound file would be.
    custom_sound: Option<PathBuf>,
    panel: Option<Panel>,
}

impl Settings {
    pub fn new(autostart: Option<Box<dyn Autostart>>) -> Self {
        Self {
            autostart,
            custom_sound: None,
            panel: None,
        }
    }

    #[cfg(test)]
    pub fn panel(&self) -> Option<&Panel> {
        self.panel.as_ref()
    }

    pub fn set_custom_sound(&mut self, path: Option<PathBuf>) {
        self.custom_sound = path;
    }

    /// Reads the settings again, as they can be changed outside the app.
    pub fn open(&mut self) {
        let custom = self
            .custom_sound
            .as_deref()
            .is_some_and(platform::is_playable);
        self.panel = Some(Panel {
            autostart: self.autostart.as_ref().map(|it| it.is_enabled()),
            failed: false,
            custom,
            full_volume: custom
                && !self
                    .custom_sound
                    .as_deref()
                    .is_some_and(platform::follows_volume),
        });
    }

    pub fn close(&mut self) {
        self.panel = None;
    }

    pub fn set_autostart(&mut self, enabled: bool) {
        if let (Some(autostart), Some(panel)) = (&mut self.autostart, &mut self.panel) {
            panel.failed = autostart.set(enabled).is_err();
            panel.autostart = Some(autostart.is_enabled());
        }
    }

    /// Draws the panel if it is open. `update` is `None` if this copy cannot
    /// update itself.
    pub fn show(
        &self,
        ctx: &egui::Context,
        sound: AlarmSound,
        volume: Volume,
        update: Option<Status>,
    ) -> Option<SettingsAction> {
        let panel = self.panel.as_ref()?;
        let mut action = None;
        let modal = Modal::new(Id::unique("settings")).show(ctx, |ui| {
            ui.set_width(280.0);
            ui.heading("Ajustes");

            let mut enabled = panel.autostart.unwrap_or(false);
            let checkbox = egui::Checkbox::new(&mut enabled, "Iniciar con Windows");
            if ui
                .add_enabled(panel.autostart.is_some(), checkbox)
                .changed()
            {
                action = Some(SettingsAction::Autostart(enabled));
            }
            if panel.failed {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    "No se ha podido cambiar el inicio con Windows.",
                );
            }

            ui.separator();
            ui.label("Sonido de la alarma");
            ui.horizontal(|ui| {
                let mut chosen = sound;
                ComboBox::from_id_salt("sound")
                    .selected_text(label(sound, panel.custom))
                    .show_ui(ui, |ui| {
                        for option in sound_options(panel.custom) {
                            let text = label(option, panel.custom);
                            ui.selectable_value(&mut chosen, option, text);
                        }
                    });
                if chosen != sound {
                    action = Some(SettingsAction::Sound(chosen));
                }
                if ui.button("Probar").clicked() {
                    action = Some(SettingsAction::Preview);
                }
            });
            ui.label("Volumen");
            let mut percent = volume.get();
            let slider = ui.add(Slider::new(&mut percent, Volume::MIN..=Volume::MAX).suffix(" %"));
            if slider.changed() || slider.drag_stopped() {
                action = Some(SettingsAction::Volume {
                    volume: Volume::new(percent.into()),
                    released: !slider.dragged(),
                });
            }
            if sound == AlarmSound::CUSTOM && panel.custom && panel.full_volume {
                ui.weak(
                    "Este archivo suena siempre al 100 %. \
                     El volumen solo se aplica a archivos WAV de 16 bits de hasta 16 MB.",
                );
            }

            ui.separator();
            ui.label(concat!("Versión ", env!("CARGO_PKG_VERSION")));
            let idle = update.is_some_and(|status| {
                !matches!(
                    status,
                    Status::Checking | Status::Downloading | Status::Ready
                )
            });
            let search = egui::Button::new("Buscar actualizaciones");
            if ui.add_enabled(idle, search).clicked() {
                action = Some(SettingsAction::CheckUpdate);
            }
            match update {
                Some(Status::Failed(error)) => {
                    ui.colored_label(ui.visuals().error_fg_color, failure(error));
                }
                Some(status) => {
                    if let Some(text) = progress(status) {
                        ui.label(text);
                    }
                }
                None => {}
            }

            ui.separator();
            if ui.button("Cerrar").clicked() {
                action = Some(SettingsAction::Close);
            }
        });

        if modal.should_close() {
            action = Some(SettingsAction::Close);
        }
        action
    }
}

fn progress(status: Status) -> Option<&'static str> {
    match status {
        Status::Checking => Some("Buscando actualizaciones…"),
        Status::UpToDate => Some("Ya tienes la última versión."),
        Status::Downloading => Some("Descargando la actualización…"),
        Status::Ready => Some("Actualización lista para instalar."),
        Status::Idle | Status::Failed(_) => None,
    }
}

fn failure(error: UpdateError) -> &'static str {
    match error {
        UpdateError::Network => "No se ha podido conectar con GitHub.",
        UpdateError::Invalid => "La última versión publicada no se puede instalar.",
        UpdateError::Corrupt => "La descarga está dañada. Vuelve a intentarlo.",
        UpdateError::Install => "No se ha podido instalar la actualización.",
    }
}

/// The sounds that can be chosen.
fn sound_options(custom: bool) -> impl Iterator<Item = AlarmSound> {
    (AlarmSound::MIN..=AlarmSound::MAX)
        .map(|number| AlarmSound::new(number.into()))
        .chain(custom.then_some(AlarmSound::CUSTOM))
}

fn label(sound: AlarmSound, custom: bool) -> String {
    match (sound == AlarmSound::CUSTOM, custom) {
        (false, _) => format!("Alarma {}", sound.get()),
        (true, true) => "Personalizada".to_owned(),
        (true, false) => "Personalizada (no encontrada)".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opens the panel with the user's own file expected at `path`.
    fn open_panel(path: Option<std::path::PathBuf>) -> Panel {
        let mut settings = Settings::default();
        settings.set_custom_sound(path);
        settings.open();
        settings.panel.unwrap()
    }

    fn offers_custom(path: Option<std::path::PathBuf>) -> bool {
        open_panel(path).custom
    }

    #[cfg(not(windows))]
    #[test]
    fn custom_option_needs_an_existing_file() {
        let file = std::env::temp_dir().join(format!("enitimer-option-{}.wav", std::process::id()));
        let _ = std::fs::remove_file(&file);
        assert!(!offers_custom(None));
        assert!(!offers_custom(Some(file.clone())));

        std::fs::write(&file, b"audio").unwrap();
        assert!(offers_custom(Some(file.clone())));
        // The player scales any file.
        assert!(!open_panel(Some(file.clone())).full_volume);
        std::fs::remove_file(&file).unwrap();
        assert!(!offers_custom(Some(file)));

        assert_eq!(sound_options(false).count(), 10);
        assert_eq!(sound_options(true).last(), Some(AlarmSound::CUSTOM));
    }

    // Windows plays only PCM WAV files, and can only scale 16-bit ones.
    #[cfg(windows)]
    #[test]
    fn custom_option_needs_a_playable_file() {
        let file = std::env::temp_dir().join(format!("enitimer-option-{}.wav", std::process::id()));
        let _ = std::fs::remove_file(&file);
        assert!(!offers_custom(None));
        assert!(!offers_custom(Some(file.clone())));

        std::fs::write(
            &file,
            b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\
              \x02\0\x10\0data\x02\0\0\0\0\0",
        )
        .unwrap();
        assert!(offers_custom(Some(file.clone())));
        assert!(!open_panel(Some(file.clone())).full_volume);

        std::fs::write(
            &file,
            b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\
              \x01\0\x08\0data\x02\0\0\0\0\0",
        )
        .unwrap();
        assert!(open_panel(Some(file.clone())).full_volume);
        std::fs::remove_file(&file).unwrap();
        assert!(!open_panel(Some(file.clone())).full_volume);

        assert_eq!(sound_options(false).count(), 10);
        assert!(sound_options(false).all(|sound| sound != AlarmSound::CUSTOM));
        assert_eq!(sound_options(true).count(), 11);
        assert_eq!(sound_options(true).last(), Some(AlarmSound::CUSTOM));
    }

    #[test]
    fn missing_custom_choice_says_so() {
        assert_eq!(label(AlarmSound::new(3), false), "Alarma 3");
        assert_eq!(label(AlarmSound::CUSTOM, true), "Personalizada");
        assert_eq!(
            label(AlarmSound::CUSTOM, false),
            "Personalizada (no encontrada)"
        );
    }
}
