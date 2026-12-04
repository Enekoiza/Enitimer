//! The settings panel: starting with Windows, the alarm sound and updates.

use eframe::egui::{self, ComboBox, Id, Modal};

use crate::domain::window::AlarmSound;
use crate::platform::Autostart;
use crate::update::{Status, UpdateError};

/// What the open panel shows besides the preferences.
pub struct Panel {
    /// `None` if the setting cannot be changed.
    pub autostart: Option<bool>,
    /// The last change to it was refused.
    pub failed: bool,
}

pub enum SettingsAction {
    Autostart(bool),
    Sound(AlarmSound),
    Preview,
    CheckUpdate,
    Close,
}

#[derive(Default)]
pub struct Settings {
    autostart: Option<Box<dyn Autostart>>,
    panel: Option<Panel>,
}

impl Settings {
    pub fn new(autostart: Option<Box<dyn Autostart>>) -> Self {
        Self {
            autostart,
            panel: None,
        }
    }

    #[cfg(test)]
    pub fn panel(&self) -> Option<&Panel> {
        self.panel.as_ref()
    }

    /// Reads the setting again, as it can be changed outside the app.
    pub fn open(&mut self) {
        self.panel = Some(Panel {
            autostart: self.autostart.as_ref().map(|it| it.is_enabled()),
            failed: false,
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
                    .selected_text(label(sound))
                    .show_ui(ui, |ui| {
                        for number in AlarmSound::MIN..=AlarmSound::MAX {
                            let option = AlarmSound::new(number.into());
                            ui.selectable_value(&mut chosen, option, label(option));
                        }
                    });
                if chosen != sound {
                    action = Some(SettingsAction::Sound(chosen));
                }
                if ui.button("Probar").clicked() {
                    action = Some(SettingsAction::Preview);
                }
            });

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

fn label(sound: AlarmSound) -> String {
    format!("Alarma {}", sound.get())
}
