//! The shapes the single window takes, and how it moves between them.

use std::time::{Duration, Instant};

use eframe::egui::{Pos2, Rect, Vec2, ViewportCommand, ViewportInfo, WindowLevel, pos2, vec2};

use crate::domain::window::{Mode, Position, Preferences};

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

/// A rectangle in physical pixels, `[left, top, right, bottom]`, as egui points.
pub fn area_in_points([left, top, right, bottom]: [i32; 4], pixels_per_point: f32) -> Rect {
    Rect::from_min_max(
        pos2(left as f32, top as f32),
        pos2(right as f32, bottom as f32),
    ) / pixels_per_point
}

/// Follows the number of countdowns, up to what the screen can hold.
pub fn widget_height(countdowns: usize, area: Option<Rect>) -> f32 {
    let rows = countdowns.max(1) as f32;
    let height = rows * WIDGET_ROW + 2.0 * f32::from(WIDGET_PADDING);
    area.map_or(height, |area| {
        height.min(area.height() - 2.0 * WIDGET_MARGIN)
    })
}

/// How far down the content starts when the title bar is drawn over it, as
/// `measured` by the system. Only the normal view has a title bar.
pub fn top_inset(view: View, measured: f32) -> f32 {
    match view {
        View::Normal => measured,
        View::Widget | View::Alert => 0.0,
    }
}

/// `measured` in the system's points as egui points, which differ once the
/// user zooms. Unchanged while the system's scale is unknown.
pub fn to_egui_points(
    measured: f32,
    native_pixels_per_point: Option<f32>,
    pixels_per_point: f32,
) -> f32 {
    native_pixels_per_point.map_or(measured, |native| measured * native / pixels_per_point)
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
/// app has just started. `area` is the work area of the window's monitor, in
/// points, with its origin. `pixels_per_point` is the window's current scale,
/// with which egui-winit converts `OuterPosition`.
pub fn commands(
    from: Option<View>,
    to: View,
    prefs: &Preferences,
    area: Option<Rect>,
    widget_height: f32,
    pixels_per_point: f32,
) -> Vec<ViewportCommand> {
    let mut commands = Vec::new();
    if from == Some(View::Normal) && to != View::Normal {
        commands.push(ViewportCommand::Maximized(false));
    }

    match to {
        View::Normal => normal(&mut commands, from, prefs, area, pixels_per_point),
        View::Widget => {
            let size = vec2(WIDGET_WIDTH, widget_height);
            floating(&mut commands, size);
            let saved = prefs
                .widget
                .map(|p| Pos2::from(p.points_at(pixels_per_point)));
            let position = saved.or_else(|| {
                area.map(|area| {
                    pos2(
                        area.right() - WIDGET_WIDTH - WIDGET_MARGIN,
                        area.top() + WIDGET_MARGIN,
                    )
                })
            });
            commands.extend(position.map(ViewportCommand::OuterPosition));
        }
        View::Alert => {
            commands.push(ViewportCommand::Minimized(false));
            floating(&mut commands, ALERT_SIZE);
            let position = area.map(|area| centred(area, ALERT_SIZE));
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

/// `area` is the work area of the window's monitor, in points, with its origin.
fn normal(
    commands: &mut Vec<ViewportCommand>,
    from: Option<View>,
    prefs: &Preferences,
    area: Option<Rect>,
    pixels_per_point: f32,
) {
    // At startup the window already has its default shape.
    let changing = from.is_some();
    let saved = prefs.normal;
    let size = saved
        .size
        .map(Vec2::from)
        .or(changing.then_some(NORMAL_SIZE));
    let position = saved
        .position
        .map(|p| Pos2::from(p.points_at(pixels_per_point)))
        .or_else(|| {
            area.filter(|_| changing)
                .map(|area| centred(area, size.unwrap_or(NORMAL_SIZE)))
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
pub fn observe(prefs: &mut Preferences, view: View, info: &ViewportInfo, pixels_per_point: f32) {
    // A minimised window reports a position far outside the screen.
    if info.minimized == Some(true) {
        return;
    }
    let position = info
        .outer_rect
        .map(|rect| Position::new(rect.min.into(), pixels_per_point));
    match view {
        View::Normal => {
            // Unknown (only on macOS) keeps what was last seen.
            if let Some(maximised) = info.maximized {
                prefs.normal.maximised = maximised;
            }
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

fn centred(area: Rect, size: Vec2) -> Pos2 {
    area.center() - size / 2.0
}

#[cfg(test)]
mod tests {
    use crate::domain::window::NormalPlacement;

    use super::*;

    const SCREEN: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1920.0, 1080.0));
    /// A larger monitor to the right of the primary one.
    const SECONDARY: Rect = Rect::from_min_max(pos2(1920.0, 0.0), pos2(5760.0, 2160.0));

    fn prefs() -> Preferences {
        Preferences {
            mode: Mode::Normal,
            normal: NormalPlacement {
                position: Some(Position::new([100.0, 80.0], 1.0)),
                size: Some([500.0, 600.0]),
                maximised: false,
            },
            widget: Some(Position::new([1500.0, 40.0], 1.0)),
            snooze: Default::default(),
            sound: Default::default(),
            volume: Default::default(),
        }
    }

    fn change(from: View, to: View, prefs: &Preferences) -> Vec<ViewportCommand> {
        commands(Some(from), to, prefs, Some(SCREEN), 150.0, 1.0)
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
    fn alert_is_centred_on_the_window_monitor() {
        let commands = commands(
            Some(View::Widget),
            View::Alert,
            &prefs(),
            Some(SECONDARY),
            150.0,
            1.0,
        );

        assert_has(
            &commands,
            &[ViewportCommand::OuterPosition(pos2(3640.0, 980.0))],
        );
    }

    #[test]
    fn unplaced_widget_goes_to_corner_of_window_monitor() {
        // Left of and above the primary monitor.
        let area = Rect::from_min_max(pos2(-1280.0, -1024.0), pos2(0.0, 0.0));
        let commands = commands(
            Some(View::Normal),
            View::Widget,
            &Preferences::default(),
            Some(area),
            150.0,
            1.0,
        );

        assert_has(
            &commands,
            &[ViewportCommand::OuterPosition(pos2(-216.0, -1008.0))],
        );
    }

    #[test]
    fn unplaced_normal_window_is_centred_on_window_monitor() {
        let commands = commands(
            Some(View::Widget),
            View::Normal,
            &Preferences::default(),
            Some(SECONDARY),
            150.0,
            1.0,
        );

        assert_has(
            &commands,
            &[ViewportCommand::OuterPosition(pos2(3630.0, 800.0))],
        );
    }

    #[test]
    fn alert_avoids_the_taskbar() {
        let area = Rect::from_min_max(pos2(0.0, 0.0), pos2(1920.0, 1040.0));
        let commands = commands(
            Some(View::Widget),
            View::Alert,
            &prefs(),
            Some(area),
            150.0,
            1.0,
        );

        assert_has(
            &commands,
            &[ViewportCommand::OuterPosition(pos2(760.0, 420.0))],
        );
    }

    #[test]
    fn physical_area_becomes_points() {
        assert_eq!(
            area_in_points([-3840, 0, 0, 2160], 1.5),
            Rect::from_min_max(pos2(-2560.0, 0.0), pos2(0.0, 1440.0))
        );
    }

    #[test]
    fn only_the_normal_view_leaves_room_for_the_titlebar() {
        assert_eq!(top_inset(View::Normal, 28.0), 28.0);
        assert_eq!(top_inset(View::Widget, 28.0), 0.0);
        assert_eq!(top_inset(View::Alert, 28.0), 0.0);
        assert_eq!(top_inset(View::Normal, 0.0), 0.0);
    }

    #[test]
    fn system_points_follow_the_zoom() {
        assert_eq!(to_egui_points(28.0, Some(2.0), 2.0), 28.0);
        assert_eq!(to_egui_points(28.0, Some(2.0), 4.0), 14.0);
        assert_eq!(to_egui_points(28.0, Some(1.0), 0.5), 56.0);
        assert_eq!(to_egui_points(28.0, None, 3.0), 28.0);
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

        observe(&mut prefs, View::Widget, &moved, 1.0);
        assert_eq!(prefs.widget, Some(Position::new([30.0, 40.0], 1.0)));
        assert_eq!(
            prefs.normal.position,
            Some(Position::new([100.0, 80.0], 1.0))
        );

        observe(&mut prefs, View::Normal, &moved, 1.0);
        assert_eq!(
            prefs.normal.position,
            Some(Position::new([30.0, 40.0], 1.0))
        );
        assert_eq!(prefs.normal.size, Some([700.0, 800.0]));

        let before = prefs;
        observe(
            &mut prefs,
            View::Alert,
            &info(pos2(1.0, 1.0), ALERT_SIZE),
            1.0,
        );
        let minimised = ViewportInfo {
            minimized: Some(true),
            ..info(pos2(-32000.0, -32000.0), vec2(0.0, 0.0))
        };
        observe(&mut prefs, View::Normal, &minimised, 1.0);
        assert_eq!(prefs, before);

        let maximised = ViewportInfo {
            maximized: Some(true),
            ..info(pos2(0.0, 0.0), SCREEN.size())
        };
        observe(&mut prefs, View::Normal, &maximised, 1.0);
        assert!(prefs.normal.maximised);
        assert_eq!(prefs.normal.size, Some([700.0, 800.0]));
    }

    #[test]
    fn saved_position_keeps_its_monitor_scale() {
        let mut prefs = prefs();
        prefs.widget = Some(Position::new([1500.0, 40.0], 2.0));
        prefs.normal.position = Some(Position::new([100.0, 80.0], 2.0));

        assert_has(
            &change(View::Normal, View::Widget, &prefs),
            &[ViewportCommand::OuterPosition(pos2(3000.0, 80.0))],
        );
        assert_has(
            &change(View::Widget, View::Normal, &prefs),
            &[ViewportCommand::OuterPosition(pos2(200.0, 160.0))],
        );
    }

    #[test]
    fn observe_records_the_scale() {
        let mut prefs = prefs();
        let moved = info(pos2(30.0, 40.0), vec2(200.0, 150.0));

        observe(&mut prefs, View::Widget, &moved, 1.5);

        assert_eq!(prefs.widget, Some(Position::new([30.0, 40.0], 1.5)));
    }

    #[test]
    fn unknown_maximised_state_is_kept() {
        let mut prefs = prefs();
        prefs.normal.maximised = true;
        let before = prefs;

        observe(
            &mut prefs,
            View::Normal,
            &info(pos2(5.0, 5.0), SCREEN.size()),
            1.0,
        );

        assert!(prefs.normal.maximised);
        assert_eq!(prefs.normal.position, before.normal.position);
        assert_eq!(prefs.normal.size, before.normal.size);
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
        assert_eq!(height(100), SCREEN.height() - 2.0 * WIDGET_MARGIN);
    }
}
