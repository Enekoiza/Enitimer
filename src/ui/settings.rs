//! The settings panel: starting with Windows, the alarm sound and updates.

use std::path::PathBuf;

use crate::domain::window::AlarmSound;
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
}

pub fn progress(status: Status) -> Option<&'static str> {
    match status {
        Status::Checking => Some("Buscando actualizaciones…"),
        Status::UpToDate => Some("Ya tienes la última versión."),
        Status::Downloading => Some("Descargando la actualización…"),
        Status::Ready => Some("Actualización lista para instalar."),
        Status::Idle | Status::Failed(_) => None,
    }
}

pub fn failure(error: UpdateError) -> &'static str {
    match error {
        UpdateError::Network => "No se ha podido conectar con GitHub.",
        UpdateError::Invalid => "La última versión publicada no se puede instalar.",
        UpdateError::Corrupt => "La descarga está dañada. Vuelve a intentarlo.",
        UpdateError::Install => "No se ha podido instalar la actualización.",
    }
}

/// The sounds that can be chosen.
pub fn sound_options(custom: bool) -> impl Iterator<Item = AlarmSound> {
    (AlarmSound::MIN..=AlarmSound::MAX)
        .map(|number| AlarmSound::new(number.into()))
        .chain(custom.then_some(AlarmSound::CUSTOM))
}

pub fn label(sound: AlarmSound, custom: bool) -> String {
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
