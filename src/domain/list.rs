//! The collection of countdowns.

use std::time::{Duration, Instant};

use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;

use super::countdown::{Countdown, Kind, Now};
use super::repeat::Repeat;

/// What the user asks a countdown to be, already validated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spec {
    Timer {
        name: String,
        duration: Duration,
        repeat: Repeat,
    },
    Date {
        name: String,
        target: Timestamp,
        /// The local date and time typed, when a clock change skips it and
        /// `target` is therefore reached later. `None` when `target` is reached at
        /// the time typed.
        written: Option<DateTime>,
        repeat: Repeat,
    },
}

/// The earliest pending expiry on each clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Deadlines {
    pub mono: Option<Instant>,
    pub utc: Option<Timestamp>,
}

#[derive(Debug, Default)]
pub struct Countdowns {
    items: Vec<Countdown>,
    last_id: u64,
}

impl Countdowns {
    pub fn from_items(items: Vec<Countdown>) -> Self {
        let last_id = items.iter().map(Countdown::id).max().unwrap_or(0);
        Self { items, last_id }
    }

    /// The countdowns in the order they were added.
    pub fn items(&self) -> &[Countdown] {
        &self.items
    }

    pub fn get(&self, id: u64) -> Option<&Countdown> {
        self.items.iter().find(|item| item.id() == id)
    }

    fn get_mut(&mut self, id: u64) -> Option<&mut Countdown> {
        self.items.iter_mut().find(|item| item.id() == id)
    }

    pub fn add(&mut self, spec: Spec, now: Now) -> u64 {
        self.last_id = self.last_id.saturating_add(1);
        self.items.push(build(self.last_id, spec, now));
        self.last_id
    }

    /// Applies `spec`. A timer that is still going to ring keeps its duration;
    /// any other one given a new duration is left stopped. A date starts again
    /// only if it changes. The same instant typed as another local time, which
    /// only a clock change allows, makes a repeating date count from the time
    /// typed. A dismissed date that now repeats moves to its next occurrence; a
    /// dismissed timer waits for the user to restart it.
    pub fn edit(&mut self, id: u64, spec: Spec, now: Now, zone: &TimeZone) -> bool {
        let Some(item) = self.get_mut(id) else {
            return false;
        };
        match (item.kind(), spec) {
            (
                Kind::Timer { duration: old, .. },
                Spec::Timer {
                    name,
                    duration,
                    repeat,
                },
            ) => {
                item.rename(name);
                if duration != old {
                    item.set_duration(duration);
                }
                item.set_repeat(repeat);
            }
            (
                Kind::Date,
                Spec::Date {
                    name,
                    target,
                    written,
                    repeat,
                },
            ) if item.target_utc() == target => {
                item.rename(name);
                let local = written.unwrap_or_else(|| zone.to_datetime(target));
                if item.written_local(zone) == local {
                    item.change_repeat(repeat, zone);
                } else {
                    // The same instant typed as another local time, which only a clock
                    // change allows: the series is now counted from the time typed.
                    item.set_repeat(repeat);
                    item.count_from(written);
                }
                item.rearm(now, zone);
            }
            (_, spec) => *item = build(id, spec, now),
        }
        true
    }

    pub fn pause(&mut self, id: u64, now: Now) -> bool {
        self.get_mut(id).is_some_and(|item| item.pause(now))
    }

    pub fn resume(&mut self, id: u64, now: Now) -> bool {
        self.get_mut(id).is_some_and(|item| item.resume(now))
    }

    pub fn restart(&mut self, id: u64, now: Now) -> bool {
        self.get_mut(id).is_some_and(|item| item.restart(now))
    }

    pub fn stop(&mut self, id: u64) -> bool {
        self.get_mut(id).is_some_and(Countdown::stop)
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|item| item.id() != id);
        self.items.len() != before
    }

    /// Soonest first; expired ones lead, the oldest expiry at the top.
    pub fn sorted(&self, now: Now) -> Vec<&Countdown> {
        let mut sorted: Vec<&Countdown> = self.items.iter().collect();
        sorted.sort_by_key(|item| (item.remaining(now), item.target_utc()));
        sorted
    }

    /// Returns the ids of the countdowns that have just expired.
    pub fn poll_expired(&mut self, now: Now) -> Vec<u64> {
        self.items
            .iter_mut()
            .filter_map(|item| item.poll_expired(now).then(|| item.id()))
            .collect()
    }

    /// Countdowns whose alarm is pending, the oldest expiry first.
    pub fn ringing(&self) -> Vec<&Countdown> {
        let mut ringing: Vec<&Countdown> =
            self.items.iter().filter(|item| item.is_ringing()).collect();
        ringing.sort_by_key(|item| item.target_utc());
        ringing
    }

    /// Stops every pending alarm. Returns `false` if there was none.
    pub fn dismiss_ringing(&mut self, now: Now, zone: &TimeZone) -> bool {
        self.items
            .iter_mut()
            .fold(false, |any, item| item.dismiss(now, zone) | any)
    }

    /// Snoozes every pending alarm. Returns `false` if there was none.
    pub fn snooze_ringing(&mut self, now: Now, delay: Duration) -> bool {
        self.items
            .iter_mut()
            .fold(false, |any, item| item.snooze(now, delay) | any)
    }

    pub fn next_deadlines(&self) -> Deadlines {
        let pending = || self.items.iter().filter(|item| item.is_counting());

        Deadlines {
            mono: pending()
                .filter_map(|item| match item.kind() {
                    Kind::Timer { deadline, .. } => Some(deadline),
                    Kind::Date => None,
                })
                .min(),
            utc: pending()
                .filter(|item| item.kind() == Kind::Date)
                .map(Countdown::target_utc)
                .chain(self.items.iter().filter_map(Countdown::snoozed_until))
                .min(),
        }
    }
}

fn build(id: u64, spec: Spec, now: Now) -> Countdown {
    let (mut countdown, repeat, written) = match spec {
        Spec::Timer {
            name,
            duration,
            repeat,
        } => (Countdown::timer(id, name, duration, now), repeat, None),
        Spec::Date {
            name,
            target,
            written,
            repeat,
        } => (Countdown::date(id, name, target), repeat, written),
    };
    countdown.set_repeat(repeat);
    countdown.count_from(written);
    countdown
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start() -> Now {
        Now {
            mono: Instant::now(),
            utc: "2026-01-01T10:00:00Z".parse().unwrap(),
        }
    }

    fn later(from: Now, seconds: u64) -> Now {
        Now {
            mono: from.mono + Duration::from_secs(seconds),
            utc: from.utc + Duration::from_secs(seconds),
        }
    }

    fn timer(name: &str, seconds: u64) -> Spec {
        Spec::Timer {
            repeat: Repeat::Never,
            name: name.into(),
            duration: Duration::from_secs(seconds),
        }
    }

    fn names(list: &Countdowns, now: Now) -> Vec<&str> {
        list.sorted(now).into_iter().map(Countdown::name).collect()
    }

    #[test]
    fn orders_by_soonest() {
        let start = start();
        let mut list = Countdowns::default();
        list.add(timer("late", 300), start);
        list.add(
            Spec::Date {
                repeat: Repeat::Never,
                name: "soon".into(),
                target: start.utc + Duration::from_secs(30),
                written: None,
            },
            start,
        );
        list.add(timer("middle", 60), start);

        assert_eq!(names(&list, start), ["soon", "middle", "late"]);

        list.poll_expired(later(start, 100));

        assert_eq!(names(&list, later(start, 100)), ["soon", "middle", "late"]);
    }

    #[test]
    fn rename_keeps_target() {
        let start = start();
        let mut list = Countdowns::default();
        let id = list.add(timer("Pasta", 60), start);

        assert!(list.edit(id, timer("Rice", 60), later(start, 20), &TimeZone::UTC));

        let countdown = list.get(id).unwrap();
        assert_eq!(countdown.name(), "Rice");
        assert_eq!(
            countdown.remaining(later(start, 20)),
            Duration::from_secs(40)
        );
    }

    #[test]
    fn removes_by_id() {
        let start = start();
        let mut list = Countdowns::default();
        let first = list.add(timer("first", 60), start);
        list.add(timer("second", 60), start);

        assert!(list.remove(first));
        assert!(!list.remove(first));
        assert_eq!(names(&list, start), ["second"]);
    }

    #[test]
    fn reports_newly_expired() {
        let start = start();
        let mut list = Countdowns::default();
        let short = list.add(timer("short", 10), start);
        list.add(timer("long", 60), start);

        assert_eq!(list.poll_expired(later(start, 10)), [short]);
        assert!(list.poll_expired(later(start, 11)).is_empty());
    }

    #[test]
    fn reports_next_deadline() {
        let start = start();
        let mut list = Countdowns::default();
        list.add(timer("late", 300), start);
        list.add(timer("soon", 60), start);
        list.add(
            Spec::Date {
                repeat: Repeat::Never,
                name: "date".into(),
                target: start.utc + Duration::from_secs(120),
                written: None,
            },
            start,
        );

        let deadlines = list.next_deadlines();

        assert_eq!(deadlines.mono, Some(start.mono + Duration::from_secs(60)));
        assert_eq!(deadlines.utc, Some(start.utc + Duration::from_secs(120)));

        list.poll_expired(later(start, 300));

        assert_eq!(list.next_deadlines(), Deadlines::default());
    }

    #[test]
    fn ringing_lists_oldest_first() {
        let start = start();
        let mut list = Countdowns::default();
        list.add(timer("second", 20), start);
        list.add(timer("first", 10), start);
        list.add(timer("pending", 300), start);

        list.poll_expired(later(start, 30));

        let ringing: Vec<&str> = list.ringing().into_iter().map(Countdown::name).collect();
        assert_eq!(ringing, ["first", "second"]);
    }

    #[test]
    fn dismiss_all_silences_every_alarm() {
        let start = start();
        let mut list = Countdowns::default();
        list.add(timer("a", 10), start);
        list.add(timer("b", 20), start);
        list.add(timer("pending", 300), start);
        list.poll_expired(later(start, 30));

        assert!(list.dismiss_ringing(start, &TimeZone::UTC));

        assert!(list.ringing().is_empty());
        assert!(!list.dismiss_ringing(start, &TimeZone::UTC));
        assert!(!list.get(3).unwrap().is_finished());
    }

    #[test]
    fn editing_the_target_clears_the_alarm() {
        let start = start();
        let spec = |name: &str, seconds: u64| Spec::Date {
            name: name.into(),
            target: start.utc + Duration::from_secs(seconds),
            written: None,
            repeat: Repeat::Never,
        };
        let mut list = Countdowns::default();
        let id = list.add(spec("Pasta", 10), start);
        list.poll_expired(later(start, 10));

        list.edit(id, spec("Rice", 10), later(start, 11), &TimeZone::UTC);
        assert_eq!(list.ringing().len(), 1, "renaming keeps the alarm");

        list.snooze_ringing(later(start, 11), Duration::from_secs(60));
        list.edit(id, spec("Rice", 20), later(start, 12), &TimeZone::UTC);
        assert!(list.ringing().is_empty());
        assert_eq!(list.get(id).unwrap().snoozed_until(), None);
    }

    #[test]
    fn paused_has_no_deadline_and_never_expires() {
        let start = start();
        let mut list = Countdowns::default();
        let id = list.add(timer("Pasta", 60), start);

        assert!(list.pause(id, later(start, 10)));

        assert_eq!(list.next_deadlines(), Deadlines::default());
        assert!(list.poll_expired(later(start, 3_600)).is_empty());

        assert!(list.resume(id, later(start, 3_600)));
        assert_eq!(list.next_deadlines().mono, Some(later(start, 3_650).mono));
        assert!(list.restart(id, later(start, 3_600)));
        assert!(!list.pause(99, start), "unknown id");
    }

    #[test]
    fn rename_keeps_pause() {
        let start = start();
        let mut list = Countdowns::default();
        let id = list.add(timer("Pasta", 60), start);
        list.pause(id, later(start, 10));

        list.edit(id, timer("Rice", 60), later(start, 30), &TimeZone::UTC);

        let countdown = list.get(id).unwrap();
        assert!(countdown.is_paused());
        assert_eq!(
            countdown.remaining(later(start, 30)),
            Duration::from_secs(50)
        );
    }

    #[test]
    fn snooze_is_next_deadline() {
        let start = start();
        let mut list = Countdowns::default();
        list.add(timer("a", 10), start);
        list.add(timer("b", 20), start);
        list.poll_expired(later(start, 30));

        assert!(list.snooze_ringing(later(start, 30), Duration::from_secs(60)));

        assert!(list.ringing().is_empty());
        assert_eq!(list.next_deadlines().utc, Some(later(start, 90).utc));
        assert_eq!(list.poll_expired(later(start, 90)), [1, 2]);
        assert_eq!(list.ringing().len(), 2);
        list.dismiss_ringing(start, &TimeZone::UTC);
        assert!(!list.snooze_ringing(later(start, 91), Duration::from_secs(60)));
    }

    #[test]
    fn restart_clears_snooze() {
        let start = start();
        let mut list = Countdowns::default();
        let id = list.add(timer("Pasta", 10), start);
        list.poll_expired(later(start, 10));
        list.snooze_ringing(later(start, 10), Duration::from_secs(60));

        list.edit(id, timer("Rice", 10), later(start, 11), &TimeZone::UTC);
        assert!(list.get(id).unwrap().snoozed_until().is_some(), "renamed");

        list.restart(id, later(start, 12));
        assert_eq!(list.get(id).unwrap().snoozed_until(), None);
    }

    fn zone() -> TimeZone {
        TimeZone::get("Europe/Madrid").unwrap()
    }

    /// Both clocks at the given instant.
    fn at(utc: &str) -> Now {
        Now {
            mono: Instant::now(),
            utc: utc.parse().unwrap(),
        }
    }

    fn date(target: &str, repeat: Repeat) -> Spec {
        Spec::Date {
            name: "Basura".into(),
            target: target.parse().unwrap(),
            written: None,
            repeat,
        }
    }

    fn repeating_timer(seconds: u64) -> Spec {
        Spec::Timer {
            name: "Pomodoro".into(),
            duration: Duration::from_secs(seconds),
            repeat: Repeat::Restart,
        }
    }

    /// Lets the countdown expire at `now` and stops its alarm.
    fn ring_and_stop(list: &mut Countdowns, now: Now) {
        list.poll_expired(now);
        assert!(list.dismiss_ringing(now, &zone()));
    }

    fn target(list: &Countdowns) -> String {
        list.get(1).unwrap().target_utc().to_string()
    }

    #[test]
    fn stopping_repeating_timer_restarts_it() {
        let start = start();
        let mut list = Countdowns::default();
        list.add(repeating_timer(60), start);

        let stopped = later(start, 90);
        ring_and_stop(&mut list, stopped);

        let timer = list.get(1).unwrap();
        assert!(!timer.is_finished());
        assert_eq!(timer.remaining(stopped), Duration::from_secs(60));
    }

    #[test]
    fn stopping_daily_date_moves_to_next_day() {
        let mut list = Countdowns::default();
        let created = at("2026-01-01T10:00:00Z");
        list.add(date("2026-01-01T20:00:00Z", Repeat::Daily), created);

        ring_and_stop(&mut list, at("2026-01-01T20:00:05Z"));

        assert_eq!(target(&list), "2026-01-02T20:00:00Z");
        assert!(!list.get(1).unwrap().is_finished());
    }

    #[test]
    fn weekly_date_skips_missed_occurrences() {
        let mut list = Countdowns::default();
        let created = at("2026-01-01T10:00:00Z");
        list.add(date("2026-01-01T20:00:00Z", Repeat::Weekly), created);

        ring_and_stop(&mut list, at("2026-01-25T09:00:00Z"));

        assert_eq!(target(&list), "2026-01-29T20:00:00Z");
        assert!(list.ringing().is_empty(), "one notice only");
    }

    #[test]
    fn daily_date_keeps_local_time_across_dst() {
        let mut list = Countdowns::default();
        // 08:00 in Madrid, the day before the clocks go forward.
        let created = at("2026-03-27T10:00:00Z");
        list.add(date("2026-03-28T07:00:00Z", Repeat::Daily), created);

        ring_and_stop(&mut list, at("2026-03-28T07:00:01Z"));

        assert_eq!(target(&list), "2026-03-29T06:00:00Z");
    }

    #[test]
    fn nonexistent_local_time_does_not_drift() {
        let mut list = Countdowns::default();
        // 02:30 in Madrid, which does not exist on 29 March 2026.
        let created = at("2026-03-27T10:00:00Z");
        list.add(date("2026-03-28T01:30:00Z", Repeat::Daily), created);

        ring_and_stop(&mut list, at("2026-03-28T01:30:01Z"));
        assert_eq!(target(&list), "2026-03-29T01:30:00Z", "03:30 that day");

        ring_and_stop(&mut list, at("2026-03-29T01:30:01Z"));
        assert_eq!(target(&list), "2026-03-30T00:30:00Z", "02:30 again");
    }

    #[test]
    fn switching_daily_to_weekly_keeps_a_skipped_time() {
        let mut list = Countdowns::default();
        let created = at("2026-03-27T10:00:00Z");
        list.add(date("2026-03-28T01:30:00Z", Repeat::Daily), created);
        ring_and_stop(&mut list, at("2026-03-28T01:30:01Z"));
        assert_eq!(target(&list), "2026-03-29T01:30:00Z");

        // The editor shows the series time, 02:30, and only the repeat changes.
        list.edit(
            1,
            skipped(Repeat::Weekly),
            at("2026-03-28T12:00:00Z"),
            &zone(),
        );
        ring_and_stop(&mut list, at("2026-03-29T01:30:01Z"));

        assert_eq!(target(&list), "2026-04-05T00:30:00Z", "02:30 a week later");
    }

    #[test]
    fn switching_to_weekly_follows_the_current_day() {
        let mut list = Countdowns::default();
        let created = at("2026-01-01T10:00:00Z");
        list.add(date("2026-01-01T20:00:00Z", Repeat::Daily), created);
        ring_and_stop(&mut list, at("2026-01-01T20:00:01Z"));
        ring_and_stop(&mut list, at("2026-01-02T20:00:01Z"));
        assert_eq!(target(&list), "2026-01-03T20:00:00Z");

        list.edit(
            1,
            date("2026-01-03T20:00:00Z", Repeat::Weekly),
            at("2026-01-03T10:00:00Z"),
            &zone(),
        );
        ring_and_stop(&mut list, at("2026-01-03T20:00:01Z"));

        assert_eq!(target(&list), "2026-01-10T20:00:00Z");
    }

    #[test]
    fn snooze_does_not_advance_the_series() {
        let mut list = Countdowns::default();
        let created = at("2026-01-01T10:00:00Z");
        list.add(date("2026-01-01T20:00:00Z", Repeat::Daily), created);
        let rang = at("2026-01-01T20:00:00Z");
        list.poll_expired(rang);

        list.snooze_ringing(rang, Duration::from_secs(300));
        assert_eq!(target(&list), "2026-01-01T20:00:00Z");

        ring_and_stop(&mut list, at("2026-01-01T20:05:00Z"));
        assert_eq!(target(&list), "2026-01-02T20:00:00Z");
    }

    #[test]
    fn changing_only_repeat_keeps_the_countdown_running() {
        let start = start();
        let mut list = Countdowns::default();
        list.add(timer("Pomodoro", 60), start);

        let edited = later(start, 20);
        list.edit(1, repeating_timer(60), edited, &zone());

        let countdown = list.get(1).unwrap();
        assert_eq!(countdown.repeat(), Repeat::Restart);
        assert_eq!(countdown.remaining(edited), Duration::from_secs(40));
    }

    #[test]
    fn enabling_repeat_on_stopped_countdown_rearms_it() {
        let mut list = Countdowns::default();
        let created = at("2026-01-01T10:00:00Z");
        list.add(date("2026-01-01T20:00:00Z", Repeat::Never), created);
        ring_and_stop(&mut list, at("2026-01-01T20:00:00Z"));

        let edited = at("2026-01-03T09:00:00Z");
        list.edit(
            1,
            date("2026-01-01T20:00:00Z", Repeat::Daily),
            edited,
            &zone(),
        );

        assert_eq!(target(&list), "2026-01-03T20:00:00Z");
        assert!(!list.get(1).unwrap().is_finished());
    }

    #[test]
    fn enabling_repeat_on_stopped_timer_keeps_it_stopped() {
        let start = start();
        let mut list = Countdowns::default();
        list.add(timer("Pomodoro", 60), start);
        ring_and_stop(&mut list, later(start, 60));

        let edited = later(start, 90);
        list.edit(1, repeating_timer(60), edited, &zone());

        let countdown = list.get(1).unwrap();
        assert_eq!(countdown.repeat(), Repeat::Restart);
        assert!(countdown.is_finished() && countdown.is_fired());
        assert_eq!(countdown.remaining(edited), Duration::ZERO);
        assert_eq!(list.next_deadlines().mono, None);

        list.restart(1, later(start, 100));
        ring_and_stop(&mut list, later(start, 160));

        let countdown = list.get(1).unwrap();
        assert!(!countdown.is_finished());
        assert_eq!(
            countdown.remaining(later(start, 160)),
            Duration::from_secs(60)
        );
    }

    #[test]
    fn out_of_range_next_occurrence_stays_stopped() {
        let mut list = Countdowns::default();
        let created = at("2026-01-01T10:00:00Z");
        let last = Timestamp::MAX.to_string();
        list.add(date(&last, Repeat::Daily), created);

        ring_and_stop(&mut list, at(&last));

        let countdown = list.get(1).unwrap();
        assert!(countdown.is_finished() && countdown.is_fired());
    }

    /// 02:30 in Madrid on 29 March 2026, which the clocks skip.
    fn skipped(repeat: Repeat) -> Spec {
        Spec::Date {
            name: "Basura".into(),
            target: "2026-03-29T01:30:00Z".parse().unwrap(),
            written: Some(jiff::civil::date(2026, 3, 29).at(2, 30, 0, 0)),
            repeat,
        }
    }

    #[test]
    fn skipped_time_at_creation_does_not_drift() {
        for (repeat, next) in [
            (Repeat::Daily, "2026-03-30T00:30:00Z"),
            (Repeat::Weekly, "2026-04-05T00:30:00Z"),
        ] {
            let mut list = Countdowns::default();
            list.add(skipped(repeat), at("2026-03-27T10:00:00Z"));

            ring_and_stop(&mut list, at("2026-03-29T01:30:01Z"));

            assert_eq!(target(&list), next, "02:30 again");
        }
    }

    #[test]
    fn renaming_keeps_a_skipped_time() {
        let mut list = Countdowns::default();
        list.add(skipped(Repeat::Daily), at("2026-03-27T10:00:00Z"));

        let mut renamed = skipped(Repeat::Daily);
        if let Spec::Date { name, .. } = &mut renamed {
            *name = "Reciclaje".into();
        }
        list.edit(1, renamed, at("2026-03-28T12:00:00Z"), &zone());
        ring_and_stop(&mut list, at("2026-03-29T01:30:01Z"));

        assert_eq!(list.get(1).unwrap().name(), "Reciclaje");
        assert_eq!(target(&list), "2026-03-30T00:30:00Z");
    }

    #[test]
    fn typing_the_shifted_time_counts_from_it() {
        let mut list = Countdowns::default();
        list.add(skipped(Repeat::Daily), at("2026-03-27T10:00:00Z"));

        // The same instant, typed as 03:30.
        list.edit(
            1,
            date("2026-03-29T01:30:00Z", Repeat::Daily),
            at("2026-03-28T12:00:00Z"),
            &zone(),
        );
        ring_and_stop(&mut list, at("2026-03-29T01:30:01Z"));

        assert_eq!(target(&list), "2026-03-30T01:30:00Z", "03:30");
    }

    #[test]
    fn editing_a_series_to_a_skipped_time_keeps_it() {
        let mut list = Countdowns::default();
        let created = at("2026-03-27T10:00:00Z");
        list.add(date("2026-03-28T07:00:00Z", Repeat::Daily), created);

        list.edit(
            1,
            skipped(Repeat::Daily),
            at("2026-03-27T12:00:00Z"),
            &zone(),
        );
        ring_and_stop(&mut list, at("2026-03-29T01:30:01Z"));

        assert_eq!(target(&list), "2026-03-30T00:30:00Z");
    }

    #[test]
    fn retyping_a_stopped_date_keeps_it_stopped() {
        let mut list = Countdowns::default();
        list.add(skipped(Repeat::Never), at("2026-03-27T10:00:00Z"));
        ring_and_stop(&mut list, at("2026-03-29T01:30:01Z"));

        list.edit(
            1,
            date("2026-03-29T01:30:00Z", Repeat::Never),
            at("2026-03-30T10:00:00Z"),
            &zone(),
        );

        let countdown = list.get(1).unwrap();
        assert!(countdown.is_finished() && countdown.is_fired());
        assert!(list.ringing().is_empty());
    }

    #[test]
    fn stopped_has_no_deadline() {
        let start = start();
        let mut list = Countdowns::default();
        let id = list.add(timer("Pasta", 60), start);

        assert!(list.stop(id));

        assert_eq!(list.next_deadlines(), Deadlines::default());
        assert!(list.poll_expired(later(start, 3_600)).is_empty());
        assert!(!list.stop(99), "unknown id");
    }

    /// One list for each way a timer can still be going to ring.
    fn active_timers(start: Now) -> [(&'static str, Countdowns); 4] {
        let build = || {
            let mut list = Countdowns::default();
            list.add(timer("Pasta", 60), start);
            list
        };
        let running = build();
        let mut paused = build();
        paused.pause(1, later(start, 10));
        let mut ringing = build();
        ringing.poll_expired(later(start, 60));
        let mut snoozed = build();
        snoozed.poll_expired(later(start, 60));
        snoozed.snooze_ringing(later(start, 60), Duration::from_secs(300));
        [
            ("running", running),
            ("paused", paused),
            ("ringing", ringing),
            ("snoozed", snoozed),
        ]
    }

    fn duration_of(countdown: &Countdown) -> Option<Duration> {
        match countdown.kind() {
            Kind::Timer { duration, .. } => Some(duration),
            Kind::Date => None,
        }
    }

    #[test]
    fn active_timer_keeps_its_duration() {
        let start = start();
        let edited = later(start, 70);
        for (state, mut list) in active_timers(start) {
            let before = list.get(1).unwrap().clone();

            assert!(list.edit(1, timer("Pasta", 90), edited, &TimeZone::UTC));

            let after = list.get(1).unwrap();
            assert_eq!(duration_of(after), Some(Duration::from_secs(60)), "{state}");
            assert_eq!(after.remaining(edited), before.remaining(edited), "{state}");
            assert_eq!(after.is_paused(), before.is_paused(), "{state}");
            assert_eq!(after.is_ringing(), before.is_ringing(), "{state}");
            assert_eq!(after.snoozed_until(), before.snoozed_until(), "{state}");
        }
    }

    #[test]
    fn locked_edit_still_renames() {
        let start = start();
        for (state, mut list) in active_timers(start) {
            let spec = Spec::Timer {
                name: "Rice".into(),
                duration: Duration::from_secs(90),
                repeat: Repeat::Restart,
            };

            list.edit(1, spec, later(start, 70), &TimeZone::UTC);

            let countdown = list.get(1).unwrap();
            assert_eq!(countdown.name(), "Rice", "{state}");
            assert_eq!(countdown.repeat(), Repeat::Restart, "{state}");
            assert_eq!(
                duration_of(countdown),
                Some(Duration::from_secs(60)),
                "{state}"
            );
        }
    }

    #[test]
    fn new_duration_leaves_timer_stopped() {
        let start = start();
        let mut stopped = Countdowns::default();
        stopped.add(timer("Pasta", 60), start);
        stopped.stop(1);
        let mut finished = Countdowns::default();
        finished.add(timer("Pasta", 60), start);
        ring_and_stop(&mut finished, later(start, 60));

        for mut list in [stopped, finished] {
            let edited = later(start, 70);
            list.edit(1, timer("Pasta", 90), edited, &TimeZone::UTC);

            let countdown = list.get(1).unwrap();
            assert!(countdown.is_stopped());
            assert_eq!(countdown.remaining(edited), Duration::from_secs(90));
            assert_eq!(list.next_deadlines(), Deadlines::default());
        }
    }
}
