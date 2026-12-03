//! The shapes the single window takes, and how it moves between them.

use std::time::{Duration, Instant};

use eframe::egui::{Pos2, Vec2, ViewportCommand, ViewportInfo, WindowLevel, pos2, vec2};

use crate::domain::window::{Mode, Preferences};

pub const NORMAL_SIZE: Vec2 = vec2(420.0, 560.0);
pub const NORMAL_MIN_SIZE: Vec2 = vec2(360.0, 480.0);
pub const WIDGET_WIDTH: f32 = 200.0;
pub const ALERT_SIZE: Vec2 = vec2(400.0, 200.0);
/// Gap between the screen edge and a widget that was never moved.
const WIDGET_MARGIN: f32 = 16.0;
/// Height of each countdown in the widget.
pub const WIDGET_ROW: f32 = 48.0;
/// Space around the widget's content.
pub const WIDGET_PADDING: i8 = 12;

/// What the window shows right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Normal,
    Widget,
    Alert,
}

/// Follows the number of countdowns, up to what the screen can hold.
pub fn widget_height(countdowns: usize, monitor: Option<Vec2>) -> f32 {
    let rows = countdowns.max(1) as f32;
    let height = rows * WIDGET_ROW + 2.0 * f32::from(WIDGET_PADDING);
    monitor.map_or(height, |screen| height.min(screen.y - 2.0 * WIDGET_MARGIN))
}

/// A pending alarm takes over; the chosen mode comes back once it stops.
pub fn view(mode: Mode, ringing: bool) -> View {
    match (ringing, mode) {
        (true, _) => View::Alert,
        (false, Mode::Normal) => View::Normal,
        (false, Mode::Widget) => View::Widget,
    }
}

/// What to ask of the window to turn it into `to`. `from` is `None` when the
/// app has just started.
pub fn commands(
    from: Option<View>,
    to: View,
    prefs: &Preferences,
    monitor: Option<Vec2>,
    widget_height: f32,
) -> Vec<ViewportCommand> {
    let mut commands = Vec::new();
    if from == Some(View::Normal) && to != View::Normal {
        commands.push(ViewportCommand::Maximized(false));
    }

    match to {
        View::Normal => normal(&mut commands, from, prefs, monitor),
        View::Widget => {
            let size = vec2(WIDGET_WIDTH, widget_height);
            floating(&mut commands, size);
            let position = prefs.widget.map(Pos2::from).or_else(|| {
                monitor.map(|screen| pos2(screen.x - WIDGET_WIDTH - WIDGET_MARGIN, WIDGET_MARGIN))
            });
            commands.extend(position.map(ViewportCommand::OuterPosition));
        }
        View::Alert => {
            commands.push(ViewportCommand::Minimized(false));
            floating(&mut commands, ALERT_SIZE);
            let position = monitor.map(|screen| centred(screen, ALERT_SIZE));
            commands.extend(position.map(ViewportCommand::OuterPosition));
            commands.push(ViewportCommand::Focus);
        }
    }
    commands
}

/// A small window without borders, above the others.
fn floating(commands: &mut Vec<ViewportCommand>, size: Vec2) {
    commands.extend([
        ViewportCommand::Decorations(false),
        ViewportCommand::Resizable(false),
        ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop),
        ViewportCommand::MinInnerSize(size),
        ViewportCommand::InnerSize(size),
    ]);
}

fn normal(
    commands: &mut Vec<ViewportCommand>,
    from: Option<View>,
    prefs: &Preferences,
    monitor: Option<Vec2>,
) {
    // At startup the window already has its default shape.
    let changing = from.is_some();
    let saved = prefs.normal;
    let size = saved
        .size
        .map(Vec2::from)
        .or(changing.then_some(NORMAL_SIZE));
    let position = saved.position.map(Pos2::from).or_else(|| {
        monitor
            .filter(|_| changing)
            .map(|screen| centred(screen, size.unwrap_or(NORMAL_SIZE)))
    });

    commands.extend([
        ViewportCommand::Decorations(true),
        ViewportCommand::Resizable(true),
        ViewportCommand::WindowLevel(WindowLevel::Normal),
        ViewportCommand::MinInnerSize(NORMAL_MIN_SIZE),
    ]);
    commands.extend(size.map(ViewportCommand::InnerSize));
    commands.extend(position.map(ViewportCommand::OuterPosition));
    if saved.maximised {
        commands.push(ViewportCommand::Maximized(true));
    }
}

/// Records where the user has put the window while showing `view`.
pub fn observe(prefs: &mut Preferences, view: View, info: &ViewportInfo) {
    // A minimised window reports a position far outside the screen.
    if info.minimized == Some(true) {
        return;
    }
    let position = info.outer_rect.map(|rect| rect.min.into());
    match view {
        View::Normal => {
            prefs.normal.maximised = info.maximized == Some(true);
            // Keep the shape to go back to when it is no longer maximised.
            if !prefs.normal.maximised {
                prefs.normal.position = position.or(prefs.normal.position);
                prefs.normal.size = info
                    .inner_rect
                    .map(|rect| rect.size().into())
                    .or(prefs.normal.size);
            }
        }
        View::Widget => prefs.widget = position.or(prefs.widget),
        View::Alert => {}
    }
}

/// How long the window has to stay still before its placement is written.
const SETTLE: Duration = Duration::from_millis(500);

/// Delays saving until the window stops moving.
#[derive(Default)]
pub struct Settle(Option<Instant>);

impl Settle {
    pub fn changed(&mut self, now: Instant) {
        self.0 = Some(now);
    }

    /// `true` once per series of changes, when it has been quiet long enough.
    pub fn is_due(&mut self, now: Instant) -> bool {
        let due = self
            .0
            .is_some_and(|changed| now.saturating_duration_since(changed) >= SETTLE);
        if due {
            self.0 = None;
        }
        due
    }

    /// Time left before `is_due`, if there is anything waiting.
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        self.0
            .map(|changed| SETTLE.saturating_sub(now.saturating_duration_since(changed)))
    }
}

fn centred(screen: Vec2, size: Vec2) -> Pos2 {
    ((screen - size) / 2.0).to_pos2()
}

#[cfg(test)]
mod tests {
    use eframe::egui::Rect;

    use crate::domain::window::NormalPlacement;

    use super::*;

    const SCREEN: Vec2 = vec2(1920.0, 1080.0);

    fn prefs() -> Preferences {
        Preferences {
            mode: Mode::Normal,
            normal: NormalPlacement {
                position: Some([100.0, 80.0]),
                size: Some([500.0, 600.0]),
                maximised: false,
            },
            widget: Some([1500.0, 40.0]),
        }
    }

    fn change(from: View, to: View, prefs: &Preferences) -> Vec<ViewportCommand> {
        commands(Some(from), to, prefs, Some(SCREEN), 150.0)
    }

    fn assert_has(commands: &[ViewportCommand], expected: &[ViewportCommand]) {
        for command in expected {
            assert!(commands.contains(command), "{command:?} in {commands:?}");
        }
    }

    #[test]
    fn ringing_overrides_current_mode() {
        assert_eq!(view(Mode::Normal, true), View::Alert);
        assert_eq!(view(Mode::Widget, true), View::Alert);
        assert_eq!(view(Mode::Normal, false), View::Normal);
    }

    #[test]
    fn stopping_returns_to_previous_mode() {
        assert_eq!(view(Mode::Widget, false), View::Widget);

        let commands = change(View::Alert, View::Widget, &prefs());

        assert_has(
            &commands,
            &[ViewportCommand::OuterPosition(pos2(1500.0, 40.0))],
        );
    }

    #[test]
    fn widget_is_borderless_and_on_top() {
        let commands = change(View::Normal, View::Widget, &prefs());

        assert_has(
            &commands,
            &[
                ViewportCommand::Decorations(false),
                ViewportCommand::Resizable(false),
                ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop),
                ViewportCommand::InnerSize(vec2(200.0, 150.0)),
                ViewportCommand::OuterPosition(pos2(1500.0, 40.0)),
            ],
        );
        // The minimum has to shrink before the window can.
        let index = |wanted: fn(&ViewportCommand) -> bool| commands.iter().position(wanted);
        assert!(
            index(|c| matches!(c, ViewportCommand::MinInnerSize(_)))
                < index(|c| matches!(c, ViewportCommand::InnerSize(_)))
        );

        let first_time = Preferences::default();
        assert_has(
            &change(View::Normal, View::Widget, &first_time),
            &[ViewportCommand::OuterPosition(pos2(1704.0, 16.0))],
        );
    }

    #[test]
    fn alert_is_centred_400_by_200() {
        let commands = change(View::Widget, View::Alert, &prefs());

        assert_has(
            &commands,
            &[
                ViewportCommand::Minimized(false),
                ViewportCommand::Decorations(false),
                ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop),
                ViewportCommand::InnerSize(vec2(400.0, 200.0)),
                ViewportCommand::OuterPosition(pos2(760.0, 440.0)),
                ViewportCommand::Focus,
            ],
        );
    }

    #[test]
    fn normal_restores_decorations_and_size() {
        let commands = change(View::Widget, View::Normal, &prefs());

        assert_has(
            &commands,
            &[
                ViewportCommand::Decorations(true),
                ViewportCommand::Resizable(true),
                ViewportCommand::WindowLevel(WindowLevel::Normal),
                ViewportCommand::InnerSize(vec2(500.0, 600.0)),
                ViewportCommand::MinInnerSize(vec2(360.0, 480.0)),
                ViewportCommand::OuterPosition(pos2(100.0, 80.0)),
            ],
        );

        // Never placed before: centred rather than left where the widget was.
        assert_has(
            &change(View::Widget, View::Normal, &Preferences::default()),
            &[ViewportCommand::OuterPosition(pos2(750.0, 260.0))],
        );
    }

    #[test]
    fn maximised_window_is_restored_around_widget() {
        let mut prefs = prefs();
        prefs.normal.maximised = true;

        let leaving = change(View::Normal, View::Widget, &prefs);
        assert_eq!(leaving.first(), Some(&ViewportCommand::Maximized(false)));

        let returning = change(View::Widget, View::Normal, &prefs);
        assert_eq!(returning.last(), Some(&ViewportCommand::Maximized(true)));
    }

    fn info(position: Pos2, size: Vec2) -> ViewportInfo {
        ViewportInfo {
            outer_rect: Some(Rect::from_min_size(position, size)),
            inner_rect: Some(Rect::from_min_size(position, size)),
            ..Default::default()
        }
    }

    #[test]
    fn observes_placement_of_current_view() {
        let mut prefs = prefs();
        let moved = info(pos2(30.0, 40.0), vec2(700.0, 800.0));

        observe(&mut prefs, View::Widget, &moved);
        assert_eq!(prefs.widget, Some([30.0, 40.0]));
        assert_eq!(prefs.normal.position, Some([100.0, 80.0]));

        observe(&mut prefs, View::Normal, &moved);
        assert_eq!(prefs.normal.position, Some([30.0, 40.0]));
        assert_eq!(prefs.normal.size, Some([700.0, 800.0]));

        let before = prefs;
        observe(&mut prefs, View::Alert, &info(pos2(1.0, 1.0), ALERT_SIZE));
        let minimised = ViewportInfo {
            minimized: Some(true),
            ..info(pos2(-32000.0, -32000.0), vec2(0.0, 0.0))
        };
        observe(&mut prefs, View::Normal, &minimised);
        assert_eq!(prefs, before);

        let maximised = ViewportInfo {
            maximized: Some(true),
            ..info(pos2(0.0, 0.0), SCREEN)
        };
        observe(&mut prefs, View::Normal, &maximised);
        assert!(prefs.normal.maximised);
        assert_eq!(prefs.normal.size, Some([700.0, 800.0]));
    }

    #[test]
    fn saves_once_the_window_settles() {
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        let mut settle = Settle::default();
        assert!(!settle.is_due(at(0)));

        settle.changed(at(0));
        settle.changed(at(400));

        assert!(!settle.is_due(at(800)), "still moving");
        assert!(settle.is_due(at(900)));
        assert!(!settle.is_due(at(2_000)), "only once");
    }

    #[test]
    fn widget_height_follows_count() {
        let height = |rows| widget_height(rows, Some(SCREEN));

        assert_eq!(height(0), height(1), "room for the empty message");
        assert_eq!(height(3) - height(2), WIDGET_ROW);
        assert_eq!(height(100), SCREEN.y - 2.0 * WIDGET_MARGIN);
    }
}
