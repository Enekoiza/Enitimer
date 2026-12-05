//! How and where the user left the window. Positions and sizes are in logical
//! points, as `[x, y]`; positions also carry the scale of their monitor.

use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Normal,
    Widget,
}

/// A window's top-left corner in logical points, with the pixels per point
/// of the monitor it was on, which fixes where it is in physical pixels.
/// The scale is `None` for positions saved before it was recorded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position {
    pub points: [f32; 2],
    pub pixels_per_point: Option<f32>,
}

impl Position {
    pub fn new(points: [f32; 2], pixels_per_point: f32) -> Self {
        Self {
            points,
            pixels_per_point: Some(pixels_per_point),
        }
    }

    /// Physical pixels; `current` stands in for an unrecorded scale.
    pub fn pixels(self, current: f32) -> [f32; 2] {
        let scale = self.pixels_per_point.unwrap_or(current);
        self.points.map(|point| point * scale)
    }

    /// The same physical place in points of a window whose scale is `current`.
    pub fn points_at(self, current: f32) -> [f32; 2] {
        match self.pixels_per_point {
            Some(scale) => self.points.map(|point| point * scale / current),
            None => self.points,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NormalPlacement {
    pub position: Option<Position>,
    pub size: Option<[f32; 2]>,
    pub maximised: bool,
}

/// How long "Posponer" silences the alarm, in whole minutes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnoozeMinutes(u32);

impl SnoozeMinutes {
    pub const MIN: u32 = 1;
    pub const MAX: u32 = 120;

    /// Values out of range are brought to the nearest limit.
    pub fn new(minutes: u32) -> Self {
        Self(minutes.clamp(Self::MIN, Self::MAX))
    }

    pub fn get(self) -> u32 {
        self.0
    }

    pub fn duration(self) -> Duration {
        Duration::from_secs(u64::from(self.0) * 60)
    }
}

impl Default for SnoozeMinutes {
    fn default() -> Self {
        Self(5)
    }
}

/// Which sound the alarm plays: one of the Windows alarm sounds, `Alarm01` to
/// `Alarm10`, or the user's own file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AlarmSound(u8);

impl AlarmSound {
    pub const MIN: u8 = 1;
    /// The last of the Windows sounds.
    pub const MAX: u8 = 10;
    /// The user's own file.
    pub const CUSTOM: Self = Self(Self::MAX + 1);

    /// Values out of range are brought to the nearest limit.
    pub fn new(number: u32) -> Self {
        Self(number.clamp(Self::MIN.into(), Self::CUSTOM.0.into()) as u8)
    }

    pub fn get(self) -> u8 {
        self.0
    }
}

impl Default for AlarmSound {
    fn default() -> Self {
        Self(Self::MIN)
    }
}

/// How loud the alarm plays, as a percentage of the Windows volume. It cannot
/// be silenced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volume(u8);

impl Volume {
    pub const MIN: u8 = 10;
    pub const MAX: u8 = 100;

    /// Values out of range are brought to the nearest limit.
    pub fn new(percent: u32) -> Self {
        Self(percent.clamp(Self::MIN.into(), Self::MAX.into()) as u8)
    }

    pub fn get(self) -> u8 {
        self.0
    }
}

impl Default for Volume {
    fn default() -> Self {
        Self(Self::MAX)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Preferences {
    pub mode: Mode,
    pub normal: NormalPlacement,
    /// The widget's position; its size follows its content.
    pub widget: Option<Position>,
    /// The last snooze length chosen.
    pub snooze: SnoozeMinutes,
    pub sound: AlarmSound,
    pub volume: Volume,
}

impl Preferences {
    /// Forgets positions that would leave the window out of reach, for example
    /// after a monitor is unplugged. `visible` receives physical pixels;
    /// `pixels_per_point` is used for positions without a recorded scale.
    pub fn discard_offscreen(&mut self, pixels_per_point: f32, visible: impl Fn([f32; 2]) -> bool) {
        let reachable = |position: &Position| visible(position.pixels(pixels_per_point));
        self.normal.position = self.normal.position.filter(reachable);
        self.widget = self.widget.filter(reachable);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offscreen_position_is_discarded() {
        let mut prefs = Preferences {
            mode: Mode::Widget,
            normal: NormalPlacement {
                position: Some(Position::new([-5000.0, 0.0], 1.0)),
                size: Some([500.0, 600.0]),
                maximised: false,
            },
            widget: Some(Position::new([100.0, 100.0], 1.0)),
            snooze: SnoozeMinutes::default(),
            sound: AlarmSound::default(),
            volume: Volume::default(),
        };

        prefs.discard_offscreen(1.0, |p| p[0] >= 0.0);

        assert_eq!(prefs.normal.position, None);
        assert_eq!(prefs.normal.size, Some([500.0, 600.0]));
        assert_eq!(prefs.widget, Some(Position::new([100.0, 100.0], 1.0)));
    }

    #[test]
    fn offscreen_check_uses_the_recorded_scale() {
        let unscaled = Position {
            points: [1000.0, 0.0],
            pixels_per_point: None,
        };
        let mut prefs = Preferences {
            mode: Mode::Widget,
            normal: NormalPlacement {
                position: Some(unscaled),
                size: None,
                maximised: false,
            },
            widget: Some(Position::new([1000.0, 0.0], 2.0)),
            snooze: SnoozeMinutes::default(),
            sound: AlarmSound::default(),
            volume: Volume::default(),
        };

        prefs.discard_offscreen(1.0, |[x, _]| x < 1500.0);

        assert_eq!(prefs.widget, None, "2000 px");
        assert_eq!(prefs.normal.position, Some(unscaled));
    }

    #[test]
    fn position_keeps_its_physical_place() {
        let position = Position::new([1000.0, 500.0], 2.0);

        assert_eq!(position.points_at(1.0), [2000.0, 1000.0]);
        assert_eq!(position.points_at(2.0), [1000.0, 500.0]);

        let unscaled = Position {
            pixels_per_point: None,
            ..position
        };
        assert_eq!(unscaled.points_at(1.5), [1000.0, 500.0]);
    }

    #[test]
    fn snooze_minutes_stay_in_range() {
        assert_eq!(SnoozeMinutes::default().get(), 5);
        assert_eq!(SnoozeMinutes::new(0).get(), 1);
        assert_eq!(SnoozeMinutes::new(999).get(), 120);
        assert_eq!(
            SnoozeMinutes::new(2).duration(),
            std::time::Duration::from_secs(120)
        );
    }

    #[test]
    fn sound_out_of_range_is_clamped() {
        assert_eq!(AlarmSound::default().get(), 1);
        assert_eq!(AlarmSound::new(0).get(), 1);
        assert_eq!(AlarmSound::new(7).get(), 7);
        assert_eq!(AlarmSound::new(99).get(), 11);
    }

    #[test]
    fn custom_sound_is_a_valid_choice() {
        assert_eq!(AlarmSound::new(11), AlarmSound::CUSTOM);
        assert_ne!(AlarmSound::new(10), AlarmSound::CUSTOM);
    }

    #[test]
    fn volume_is_kept_in_range() {
        assert_eq!(Volume::default().get(), 100);
        assert_eq!(Volume::new(0).get(), 10);
        assert_eq!(Volume::new(55).get(), 55);
        assert_eq!(Volume::new(1_000).get(), 100);
    }
}
