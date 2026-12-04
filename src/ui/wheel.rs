//! Stepping the numbers of the form with the mouse wheel.

use eframe::egui::{self, DragValue, Event, MouseWheelUnit, Response};

use super::editor::{Editor, Field, YEARS};

/// Collects wheel movement, in notches, until it makes whole steps. A touchpad
/// reports many small fractions of one.
#[derive(Clone, Copy, Debug, Default)]
pub struct Accumulator {
    rest: f32,
}

impl Accumulator {
    /// Returns the whole steps completed by `notches`.
    pub fn add(&mut self, notches: f32) -> i32 {
        // Turning back starts afresh.
        if notches * self.rest < 0.0 {
            self.rest = 0.0;
        }
        self.rest += notches;
        // Fractions such as ten tenths fall just short of a whole.
        let steps = (self.rest + self.rest.signum() * 1e-4).trunc();
        self.rest -= steps;
        steps as i32
    }
}

/// A number of the form, which can be dragged, typed or turned with the wheel.
pub fn number(ui: &mut egui::Ui, editor: &mut Editor, field: Field) -> Response {
    let drag = match field {
        Field::Hours => DragValue::new(&mut editor.hours)
            .range(0..=999)
            .suffix(" h"),
        Field::Minutes => DragValue::new(&mut editor.minutes)
            .range(0..=59)
            .suffix(" min"),
        Field::Seconds => DragValue::new(&mut editor.seconds)
            .range(0..=59)
            .suffix(" s"),
        Field::Day => DragValue::new(&mut editor.day).range(1..=31),
        Field::Month => DragValue::new(&mut editor.month).range(1..=12),
        Field::Year => DragValue::new(&mut editor.year).range(YEARS),
        Field::Hour => DragValue::new(&mut editor.hour).range(0..=23),
        Field::Minute => DragValue::new(&mut editor.minute).range(0..=59),
    };
    let response = ui.add(drag);
    let steps = turned(ui, &response);
    if steps != 0 {
        editor.step(field, steps);
        // The field has already been drawn with the old value.
        ui.ctx().request_repaint();
    }
    response
}

/// The steps the wheel has been turned over `response` in this frame.
fn turned(ui: &egui::Ui, response: &Response) -> i32 {
    let id = response.id.with("wheel");
    if !response.enabled() || !response.contains_pointer() {
        ui.data_mut(|data| data.remove::<Accumulator>(id));
        return 0;
    }
    let points_per_notch = ui
        .ctx()
        .options(|options| options.input_options.line_scroll_speed);
    let notches: f32 = ui.input(|input| {
        input
            .events
            .iter()
            .filter_map(|event| match *event {
                // With Ctrl the wheel zooms.
                Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } if !modifiers.ctrl && !modifiers.command => Some(match unit {
                    MouseWheelUnit::Point => delta.y / points_per_notch,
                    MouseWheelUnit::Line | MouseWheelUnit::Page => delta.y,
                }),
                _ => None,
            })
            .sum()
    });
    ui.data_mut(|data| data.get_temp_mut_or_default::<Accumulator>(id).add(notches))
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Event, Modifiers, MouseWheelSource, Pos2, RawInput, TouchPhase, pos2};
    use jiff::tz::TimeZone;

    use super::*;

    /// The minutes field of a new timer, alone in a window.
    struct Form {
        ctx: egui::Context,
        editor: Editor,
        enabled: bool,
        centre: Pos2,
    }

    impl Form {
        fn new(enabled: bool) -> Self {
            let now = "2026-01-01T10:00:00Z".parse().unwrap();
            let mut form = Self {
                ctx: egui::Context::default(),
                editor: Editor::new(now, &TimeZone::UTC),
                enabled,
                centre: Pos2::ZERO,
            };
            form.frame(Vec::new());
            form
        }

        fn frame(&mut self, events: Vec<Event>) {
            let input = RawInput {
                events,
                ..Default::default()
            };
            self.ctx
                .run_ui(input, |ui| {
                    ui.add_enabled_ui(self.enabled, |ui| {
                        let field = number(ui, &mut self.editor, Field::Minutes);
                        self.centre = field.rect.center();
                    });
                })
                .drop_without_applying_deltas();
        }

        fn point_at(&mut self, position: Pos2) {
            self.frame(vec![Event::PointerMoved(position)]);
            self.frame(Vec::new());
        }

        fn turn(&mut self, notches: f32, modifiers: Modifiers) {
            self.frame(vec![Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: egui::vec2(0.0, notches),
                phase: TouchPhase::Move,
                source: MouseWheelSource::Wheel,
                modifiers,
            }]);
        }

        fn click(&mut self) {
            for pressed in [true, false] {
                self.frame(vec![Event::PointerButton {
                    pos: self.centre,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }]);
            }
            self.frame(Vec::new());
        }
    }

    #[test]
    fn wheel_over_a_field_steps_it() {
        let mut form = Form::new(true);
        form.point_at(form.centre);

        form.turn(1.0, Modifiers::NONE);
        assert_eq!(form.editor.minutes, 6);
        form.turn(-1.0, Modifiers::NONE);
        form.turn(-1.0, Modifiers::NONE);
        assert_eq!(form.editor.minutes, 4);
        form.turn(0.5, Modifiers::NONE);
        assert_eq!(form.editor.minutes, 4);
        form.turn(0.5, Modifiers::NONE);
        assert_eq!(form.editor.minutes, 5);
    }

    #[test]
    fn wheel_elsewhere_does_nothing() {
        let mut form = Form::new(true);
        form.point_at(pos2(500.0, 500.0));

        form.turn(1.0, Modifiers::NONE);

        assert_eq!(form.editor.minutes, 5);
    }

    #[test]
    fn disabled_field_ignores_the_wheel() {
        let mut form = Form::new(false);
        form.point_at(form.centre);

        form.turn(1.0, Modifiers::NONE);

        assert_eq!(form.editor.minutes, 5);
    }

    #[test]
    fn ctrl_wheel_is_ignored() {
        let mut form = Form::new(true);
        form.point_at(form.centre);

        form.turn(1.0, Modifiers::CTRL);

        assert_eq!(form.editor.minutes, 5);
    }

    #[test]
    fn wheel_while_typing_is_not_overwritten() {
        let mut form = Form::new(true);
        form.point_at(form.centre);
        form.click();
        form.frame(vec![Event::Text("7".into())]);
        assert_eq!(form.editor.minutes, 7, "typing");

        form.turn(1.0, Modifiers::NONE);
        form.frame(Vec::new());
        assert_eq!(form.editor.minutes, 8);

        // Leaving the field must not bring the typed text back.
        form.ctx.memory_mut(|memory| {
            if let Some(id) = memory.focused() {
                memory.surrender_focus(id);
            }
        });
        form.frame(Vec::new());
        form.frame(Vec::new());
        assert_eq!(form.editor.minutes, 8);
    }

    #[test]
    fn one_notch_is_one_step() {
        let mut wheel = Accumulator::default();

        assert_eq!(wheel.add(1.0), 1);
        assert_eq!(wheel.add(-1.0), -1);
        assert_eq!(wheel.add(3.0), 3);
        assert_eq!(wheel.add(0.0), 0);
    }

    #[test]
    fn fractions_add_up() {
        let mut wheel = Accumulator::default();

        let steps: Vec<i32> = (0..20).map(|_| wheel.add(0.1)).collect();

        assert_eq!(steps.iter().sum::<i32>(), 2);
        assert_eq!(steps[9], 1);
        assert_eq!(steps[19], 1);
    }

    #[test]
    fn reversing_drops_the_remainder() {
        let mut wheel = Accumulator::default();
        assert_eq!(wheel.add(0.9), 0);

        assert_eq!(wheel.add(-0.5), 0);
        assert_eq!(wheel.add(-0.5), -1);
    }
}
