//! The collection of countdowns.

use std::time::{Duration, Instant};

use jiff::Timestamp;

use super::countdown::{Countdown, Kind, Now};

/// What the user asks a countdown to be, already validated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spec {
    Timer { name: String, duration: Duration },
    Date { name: String, target: Timestamp },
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

    /// Applies `spec`, starting the countdown again only if its duration or date changes.
    pub fn edit(&mut self, id: u64, spec: Spec, now: Now) -> bool {
        let Some(item) = self.get_mut(id) else {
            return false;
        };
        match (item.kind(), spec) {
            (Kind::Timer { duration: old, .. }, Spec::Timer { name, duration })
                if old == duration =>
            {
                item.rename(name);
            }
            (Kind::Date, Spec::Date { name, target }) if item.target_utc() == target => {
                item.rename(name);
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
    pub fn dismiss_ringing(&mut self) -> bool {
        self.items
            .iter_mut()
            .fold(false, |any, item| item.dismiss() | any)
    }

    /// Snoozes every pending alarm. Returns `false` if there was none.
    pub fn snooze_ringing(&mut self, now: Now, delay: Duration) -> bool {
        self.items
            .iter_mut()
            .fold(false, |any, item| item.snooze(now, delay) | any)
    }

    pub fn next_deadlines(&self) -> Deadlines {
        let pending = || {
            self.items
                .iter()
                .filter(|item| !item.is_finished() && !item.is_paused())
        };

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
    match spec {
        Spec::Timer { name, duration } => Countdown::timer(id, name, duration, now),
        Spec::Date { name, target } => Countdown::date(id, name, target),
    }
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
                name: "soon".into(),
                target: start.utc + Duration::from_secs(30),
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

        assert!(list.edit(id, timer("Rice", 60), later(start, 20)));

        let countdown = list.get(id).unwrap();
        assert_eq!(countdown.name(), "Rice");
        assert_eq!(
            countdown.remaining(later(start, 20)),
            Duration::from_secs(40)
        );
    }

    #[test]
    fn new_duration_restarts() {
        let start = start();
        let mut list = Countdowns::default();
        let id = list.add(timer("Pasta", 60), start);
        list.poll_expired(later(start, 60));

        assert!(list.edit(id, timer("Pasta", 90), later(start, 70)));

        let countdown = list.get(id).unwrap();
        assert!(!countdown.is_finished());
        assert_eq!(
            countdown.remaining(later(start, 70)),
            Duration::from_secs(90)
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
                name: "date".into(),
                target: start.utc + Duration::from_secs(120),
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

        assert!(list.dismiss_ringing());

        assert!(list.ringing().is_empty());
        assert!(!list.dismiss_ringing());
        assert!(!list.get(3).unwrap().is_finished());
    }

    #[test]
    fn editing_the_target_clears_the_alarm() {
        let start = start();
        let mut list = Countdowns::default();
        let id = list.add(timer("Pasta", 10), start);
        list.poll_expired(later(start, 10));

        list.edit(id, timer("Rice", 10), later(start, 11));
        assert_eq!(list.ringing().len(), 1, "renaming keeps the alarm");

        list.edit(id, timer("Rice", 20), later(start, 12));
        assert!(list.ringing().is_empty());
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

        list.edit(id, timer("Rice", 60), later(start, 30));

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
        list.dismiss_ringing();
        assert!(!list.snooze_ringing(later(start, 91), Duration::from_secs(60)));
    }

    #[test]
    fn restart_and_edit_clear_snooze() {
        let start = start();
        let mut list = Countdowns::default();
        let id = list.add(timer("Pasta", 10), start);
        list.poll_expired(later(start, 10));
        list.snooze_ringing(later(start, 10), Duration::from_secs(60));

        list.edit(id, timer("Rice", 10), later(start, 11));
        assert!(list.get(id).unwrap().snoozed_until().is_some(), "renamed");

        list.restart(id, later(start, 12));
        assert_eq!(list.get(id).unwrap().snoozed_until(), None);

        list.poll_expired(later(start, 22));
        list.snooze_ringing(later(start, 22), Duration::from_secs(60));
        list.edit(id, timer("Rice", 20), later(start, 23));
        assert_eq!(list.get(id).unwrap().snoozed_until(), None);
    }
}
