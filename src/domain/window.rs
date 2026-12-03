//! How and where the user left the window. Positions and sizes are in logical
//! points, as `[x, y]`.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Normal,
    Widget,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NormalPlacement {
    pub position: Option<[f32; 2]>,
    pub size: Option<[f32; 2]>,
    pub maximised: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Preferences {
    pub mode: Mode,
    pub normal: NormalPlacement,
    /// The widget's position; its size follows its content.
    pub widget: Option<[f32; 2]>,
}

impl Preferences {
    /// Forgets positions that would leave the window out of reach, for example
    /// after a monitor is unplugged.
    pub fn discard_offscreen(&mut self, visible: impl Fn([f32; 2]) -> bool) {
        self.normal.position = self.normal.position.filter(|&position| visible(position));
        self.widget = self.widget.filter(|&position| visible(position));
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
                position: Some([-5000.0, 0.0]),
                size: Some([500.0, 600.0]),
                maximised: false,
            },
            widget: Some([100.0, 100.0]),
        };

        prefs.discard_offscreen(|position| position[0] >= 0.0);

        assert_eq!(prefs.normal.position, None);
        assert_eq!(prefs.normal.size, Some([500.0, 600.0]));
        assert_eq!(prefs.widget, Some([100.0, 100.0]));
    }
}
