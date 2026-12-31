// implements: phone-push/live-activity-counts
//! When each phone is told this Mac's counts, and what the report says.
use alondra_core::clock::Instant;
use alondra_domain_model::ActivityCounts;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

/// Changes come in bursts (an answer closes a task and its node): one report for all.
const SETTLE: Duration = Duration::from_secs(5);
/// A new card waits only this long: its notification is already on the phone, and the Live Activity
/// under it must not go on showing the count from before.
const GROWTH_SETTLE: Duration = Duration::from_secs(1);
/// How long the Mac stays active once everything is back to zero, so the Live Activity does not
/// leave and come back between one task ending and the next one starting.
const GRACE: Duration = Duration::from_secs(15 * 60);
/// While active, the last state goes out again this often, so the Live Activity never looks
/// stale while nothing changes.
pub(super) const REPEAT: Duration = Duration::from_secs(15 * 60);
/// A relay without the route, or without the phone's registration, is asked again this often.
const DORMANT: Duration = Duration::from_secs(60 * 60);
const MAX_BACKOFF: Duration = Duration::from_secs(300);

/// What the relay answered to one report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sent {
    Accepted,
    /// It did not answer, failed (5xx) or asked to slow down (429): the state of then goes again.
    Retry,
    /// A relay older than the route.
    Missing,
    /// The relay no longer has a Live Activity registration for this phone.
    Gone,
}

/// The state a phone is told: the counts and whether the Mac is active.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Report {
    counts: ActivityCounts,
    active: bool,
}

/// A report due for one phone.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Due {
    pub(super) phone: String,
    pub(super) binding: String,
    pub(super) counts: ActivityCounts,
    pub(super) active: bool,
    pub(super) urgent: bool,
}

#[derive(Debug)]
struct Phone {
    binding: String,
    key: String,
    told: Option<Report>,
    told_at: Option<Instant>,
    failures: u32,
    retry_at: Option<Instant>,
    gone_until: Option<Instant>,
}

impl Phone {
    fn new(binding: String, key: String) -> Self {
        Phone { binding, key, told: None, told_at: None, failures: 0, retry_at: None, gone_until: None }
    }
}

/// When each phone is told what: the clock is the caller's, so tests drive it.
pub(super) struct Schedule {
    counts: ActivityCounts,
    /// While everything is at zero, when the Mac stops being active.
    active_until: Option<Instant>,
    /// The first change no phone was told of yet.
    changed: Option<Instant>,
    /// The first of those changes in which the Inbox grew.
    grew: Option<Instant>,
    dormant_until: Option<Instant>,
    phones: BTreeMap<String, Phone>,
}

impl Schedule {
    /// The first report after a start tells every phone where things stand, even at zero: the
    /// relay may still hold a report from before the restart.
    pub(super) fn new(counts: ActivityCounts, now: Instant) -> Self {
        Schedule { counts, active_until: None, changed: Some(now), grew: None, dormant_until: None, phones: BTreeMap::new() }
    }

    pub(super) fn observe(&mut self, counts: ActivityCounts, now: Instant) {
        if counts == self.counts {
            return;
        }
        if !counts.any() && self.counts.any() {
            self.active_until = Some(now + GRACE);
        } else if counts.any() {
            self.active_until = None;
        }
        if counts.inbox > self.counts.inbox {
            self.grew.get_or_insert(now);
        }
        self.counts = counts;
        self.changed.get_or_insert(now);
    }

    /// When the changes no phone was told of go out.
    fn settled_at(&self) -> Option<Instant> {
        let grown = self.grew.map(|grew| grew + GROWTH_SETTLE);
        self.changed.map(|changed| changed + SETTLE).into_iter().chain(grown).min()
    }

    fn active(&self, now: Instant) -> bool {
        self.counts.any() || self.active_until.is_some_and(|until| now < until)
    }

    fn report(&self, now: Instant) -> Report {
        Report { counts: self.counts, active: self.active(now) }
    }

    /// The phones that may hear from this Mac now, by id with their push binding and Live
    /// Activity key. A new binding or key is a new start for its phone, one the relay had ended
    /// included: what it was told before it could not open.
    pub(super) fn phones(&mut self, phones: Vec<(String, String, String)>) {
        let phones: BTreeMap<String, (String, String)> = phones.into_iter().map(|(id, binding, key)| (id, (binding, key))).collect();
        self.phones.retain(|id, _| phones.contains_key(id));
        for (id, (binding, key)) in phones {
            match self.phones.get(&id) {
                Some(phone) if phone.binding == binding && phone.key == key => {}
                _ => {
                    self.phones.insert(id, Phone::new(binding, key));
                }
            }
        }
    }

    fn due_at(&self, phone: &Phone, now: Instant) -> Option<Instant> {
        if phone.gone_until.is_some() {
            return phone.gone_until;
        }
        let report = self.report(now);
        let at = if let Some(retry) = phone.retry_at {
            retry
        } else if phone.told != Some(report) {
            self.settled_at().unwrap_or(now)
        } else if report.active {
            phone.told_at? + REPEAT
        } else {
            return None;
        };
        Some(self.dormant_until.map_or(at, |until| at.max(until)))
    }

    /// When to look again: the next report due, or the moment the Mac stops being active.
    pub(super) fn next(&self, now: Instant) -> Option<Instant> {
        let expiry = self.active_until.filter(|until| *until > now);
        self.phones.values().filter_map(|phone| self.due_at(phone, now)).chain(expiry).min()
    }

    /// The reports due now. The burst they carry counts as told; a phone that fails gets the
    /// state of its retry.
    pub(super) fn take(&mut self, now: Instant) -> Vec<Due> {
        if self.dormant_until.is_some_and(|until| now < until) {
            return Vec::new();
        }
        let report = self.report(now);
        let due: Vec<Due> = self.phones.iter()
            .filter(|(_, phone)| self.due_at(phone, now).is_some_and(|at| at <= now))
            .map(|(id, phone)| Due {
                phone: id.clone(),
                binding: phone.binding.clone(),
                counts: report.counts,
                active: report.active,
                urgent: report.counts.inbox > phone.told.map_or(0, |told| told.counts.inbox),
            })
            .collect();
        if self.settled_at().is_some_and(|at| at <= now) {
            self.changed = None;
            self.grew = None;
        }
        due
    }

    /// Records what the relay answered; false when nothing more should go out now.
    pub(super) fn record(&mut self, due: &Due, sent: Sent, now: Instant) -> bool {
        let Some(phone) = self.phones.get_mut(&due.phone).filter(|phone| phone.binding == due.binding) else {
            return true;
        };
        match sent {
            Sent::Accepted => {
                self.dormant_until = None;
                phone.told = Some(Report { counts: due.counts, active: due.active });
                phone.told_at = Some(now);
                phone.failures = 0;
                phone.retry_at = None;
                phone.gone_until = None;
            }
            Sent::Retry => {
                phone.retry_at = Some(now + backoff(phone.failures));
                phone.failures = phone.failures.saturating_add(1);
            }
            Sent::Missing => {
                self.dormant_until = Some(now + DORMANT);
                phone.retry_at = None;
                return false;
            }
            Sent::Gone => {
                phone.gone_until = Some(now + DORMANT);
                phone.retry_at = None;
            }
        }
        true
    }
}

/// The wait before retry `n` (from 0): `min(5·2^n, 300)` seconds, as the push registration.
fn backoff(failures: u32) -> Duration {
    Duration::from_secs(5u64.saturating_mul(1u64 << failures.min(16))).min(MAX_BACKOFF)
}

/// The envelope's plaintext: the counts, which Mac they are from and when they were measured.
/// `seq` grows with every report of this Mac, across restarts too, so the extension keeps the
/// newest one.
pub(crate) fn payload(counts: ActivityCounts, mac_name: &str, measured_at_ms: u64, seq: u64) -> Value {
    json!({
        "inbox": counts.inbox,
        "waiting": counts.needs_you,
        "needs_you": counts.needs_you,
        "working": counts.working,
        "queued": counts.queued,
        "mac_name": mac_name,
        "measured_at_ms": measured_at_ms,
        "seq": seq,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(inbox: u32, needs_you: u32, working: u32) -> ActivityCounts {
        ActivityCounts { inbox, needs_you, working, ..ActivityCounts::default() }
    }

    fn phone() -> Vec<(String, String, String)> {
        vec![("phone".into(), "binding".into(), "key".into())]
    }

    /// Takes what is due at `at` and answers each with `answer`.
    fn tick(schedule: &mut Schedule, at: Instant, answer: Sent) -> Vec<Due> {
        let due = schedule.take(at);
        for one in &due {
            if !schedule.record(one, answer, at) {
                break;
            }
        }
        due
    }

    /// A schedule that already told the phone `start`.
    fn told(start: ActivityCounts, at: Instant) -> Schedule {
        let mut schedule = Schedule::new(start, at);
        schedule.phones(phone());
        assert_eq!(tick(&mut schedule, at + SETTLE, Sent::Accepted).len(), 1);
        schedule
    }

    // spec: phone-push/live-activity-counts/a-new-card-reaches-the-live-activity-with-its-notification
    #[test]
    fn a_new_card_goes_out_one_second_after_it_arrives() {
        let start = Instant::now();
        let mut schedule = told(counts(0, 0, 1), start);
        let at = start + Duration::from_secs(60);
        schedule.observe(counts(1, 1, 1), at);
        assert_eq!(schedule.next(at), Some(at + Duration::from_secs(1)));
        assert!(tick(&mut schedule, at + Duration::from_millis(999), Sent::Accepted).is_empty());
        let due = tick(&mut schedule, at + Duration::from_secs(1), Sent::Accepted);
        assert_eq!(due, vec![Due { phone: "phone".into(), binding: "binding".into(), counts: counts(1, 1, 1), active: true, urgent: true }]);
    }

    // spec: phone-push/live-activity-counts/cards-that-arrive-together-go-as-one-report
    #[test]
    fn cards_that_arrive_within_a_second_go_as_one_report() {
        let start = Instant::now();
        let mut schedule = told(counts(0, 0, 1), start);
        let at = start + Duration::from_secs(60);
        for (inbox, after) in [(1, 0), (2, 400), (3, 900)] {
            let now = at + Duration::from_millis(after);
            schedule.observe(counts(inbox, 1, 1), now);
            assert!(tick(&mut schedule, now, Sent::Accepted).is_empty(), "card {inbox}");
        }
        let due = tick(&mut schedule, at + Duration::from_secs(1), Sent::Accepted);
        assert_eq!(due.iter().map(|due| due.counts.inbox).collect::<Vec<_>>(), vec![3]);
        assert!(tick(&mut schedule, at + SETTLE, Sent::Accepted).is_empty(), "nothing is left of the burst");
    }

    #[test]
    fn a_new_card_takes_along_the_changes_that_were_waiting() {
        let start = Instant::now();
        let mut schedule = told(counts(0, 0, 1), start);
        let at = start + Duration::from_secs(60);
        schedule.observe(counts(0, 0, 2), at);
        schedule.observe(counts(1, 0, 2), at + Duration::from_secs(2));
        assert_eq!(schedule.next(at + Duration::from_secs(2)), Some(at + Duration::from_secs(3)));
        assert_eq!(tick(&mut schedule, at + Duration::from_secs(3), Sent::Accepted)[0].counts, counts(1, 0, 2));
        assert!(tick(&mut schedule, at + SETTLE, Sent::Accepted).is_empty());
    }

    // spec: phone-push/live-activity-counts/a-change-that-adds-no-card-waits-5-seconds
    #[test]
    fn a_burst_of_changes_that_add_no_card_is_one_report_after_five_seconds() {
        let start = Instant::now();
        let mut schedule = told(counts(2, 0, 3), start);
        let at = start + Duration::from_secs(60);
        schedule.observe(counts(2, 0, 4), at);
        schedule.observe(counts(2, 1, 4), at + Duration::from_secs(2));
        schedule.observe(counts(1, 1, 5), at + Duration::from_secs(4));
        assert!(tick(&mut schedule, at + Duration::from_millis(4_999), Sent::Accepted).is_empty(), "the burst settles first");
        assert_eq!(schedule.next(at + Duration::from_secs(4)), Some(at + SETTLE), "from its first change, not its last");
        let due = tick(&mut schedule, at + SETTLE, Sent::Accepted);
        assert_eq!(due, vec![Due { phone: "phone".into(), binding: "binding".into(), counts: counts(1, 1, 5), active: true, urgent: false }]);
        assert!(tick(&mut schedule, at + SETTLE + Duration::from_secs(1), Sent::Accepted).is_empty());
    }

    #[test]
    fn the_mac_stays_active_fifteen_minutes_after_everything_is_back_to_zero_and_not_one_moment_more() {
        let start = Instant::now();
        let mut schedule = told(counts(0, 0, 1), start);
        let zero = start + Duration::from_secs(60);
        schedule.observe(counts(0, 0, 0), zero);
        let due = tick(&mut schedule, zero + SETTLE, Sent::Accepted);
        assert_eq!(due.len(), 1);
        assert!(due[0].active, "still active in its grace");
        assert_eq!(schedule.next(zero + SETTLE), Some(zero + GRACE), "it wakes when the grace ends");
        assert!(tick(&mut schedule, zero + GRACE - Duration::from_millis(1), Sent::Accepted).is_empty());
        let due = tick(&mut schedule, zero + GRACE, Sent::Accepted);
        assert_eq!(due.len(), 1);
        assert!(!due[0].active, "inactive exactly at the end of the grace");
        assert_eq!(schedule.next(zero + GRACE), None, "nothing more while inactive");
    }

    #[test]
    fn a_task_that_starts_within_the_grace_keeps_the_mac_active() {
        let start = Instant::now();
        let mut schedule = told(counts(0, 0, 1), start);
        let zero = start + Duration::from_secs(60);
        schedule.observe(counts(0, 0, 0), zero);
        tick(&mut schedule, zero + SETTLE, Sent::Accepted);
        schedule.observe(counts(0, 0, 1), zero + Duration::from_secs(120));
        let due = tick(&mut schedule, zero + Duration::from_secs(125), Sent::Accepted);
        assert!(due[0].active);
        assert!(tick(&mut schedule, zero + GRACE, Sent::Accepted).is_empty(), "the old grace no longer ends it");
    }

    #[test]
    fn the_last_state_is_repeated_every_fifteen_minutes_while_active_and_never_while_inactive() {
        let start = Instant::now();
        let mut schedule = told(counts(1, 0, 0), start);
        let told_at = start + SETTLE;
        assert_eq!(schedule.next(told_at), Some(told_at + REPEAT));
        assert!(tick(&mut schedule, told_at + REPEAT - Duration::from_millis(1), Sent::Accepted).is_empty());
        let due = tick(&mut schedule, told_at + REPEAT, Sent::Accepted);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].counts, counts(1, 0, 0));
        assert!(!due[0].urgent, "a repeat is not news");
        assert_eq!(schedule.next(told_at + REPEAT), Some(told_at + 2 * REPEAT));

        let idle = told(counts(0, 0, 0), start);
        assert!(!idle.phones["phone"].told.unwrap().active);
        assert_eq!(idle.next(told_at), None, "an inactive Mac says nothing more");
    }

    #[test]
    fn urgent_only_when_the_inbox_grew_since_the_phone_last_heard() {
        let start = Instant::now();
        let mut schedule = told(counts(2, 0, 1), start);
        let mut at = start + Duration::from_secs(60);
        for (next, urgent) in [(counts(2, 1, 3), false), (counts(1, 1, 3), false), (counts(3, 1, 3), true), (counts(3, 0, 0), false)] {
            schedule.observe(next, at);
            let due = tick(&mut schedule, at + SETTLE, Sent::Accepted);
            assert_eq!(due[0].urgent, urgent, "{next:?}");
            at += Duration::from_secs(60);
        }
    }

    #[test]
    fn a_failing_relay_gets_only_the_latest_state_with_the_registration_backoff() {
        let start = Instant::now();
        let mut schedule = told(counts(1, 0, 0), start);
        let mut at = start + Duration::from_secs(60);
        schedule.observe(counts(2, 0, 0), at);
        at += SETTLE;
        let mut tries = Vec::new();
        for n in 0..8u32 {
            let due = tick(&mut schedule, at, Sent::Retry);
            assert_eq!(due.len(), 1, "try {n}");
            tries.push(due[0].counts.inbox);
            if n == 2 {
                schedule.observe(counts(3, 0, 0), at + Duration::from_secs(1));
                schedule.observe(counts(4, 1, 0), at + Duration::from_secs(2));
            }
            let wait = schedule.next(at).unwrap() - at;
            assert_eq!(wait, Duration::from_secs((5u64 << n).min(300)), "try {n}");
            assert!(schedule.take(at + wait - Duration::from_millis(1)).is_empty(), "nothing before the backoff, try {n}");
            at += wait;
        }
        assert_eq!(tries, vec![2, 2, 2, 4, 4, 4, 4, 4], "never a queue: the state of each try");
        let due = tick(&mut schedule, at, Sent::Accepted);
        assert_eq!(due, vec![Due { phone: "phone".into(), binding: "binding".into(), counts: counts(4, 1, 0), active: true, urgent: true }]);
        assert_eq!(schedule.next(at), Some(at + REPEAT), "back to the repeat once the relay answers");
    }

    #[test]
    fn a_relay_without_the_route_puts_the_reports_to_sleep_and_is_asked_again_in_an_hour() {
        let start = Instant::now();
        let mut schedule = Schedule::new(counts(1, 0, 0), start);
        schedule.phones(vec![("a".into(), "binding-a".into(), "key".into()), ("b".into(), "binding-b".into(), "key".into())]);
        let due = tick(&mut schedule, start + SETTLE, Sent::Missing);
        assert_eq!(due.len(), 2);
        assert!(schedule.phones.values().all(|phone| phone.told.is_none()), "the first 404 stops the round");
        let asleep = start + SETTLE;
        assert_eq!(schedule.next(asleep), Some(asleep + DORMANT));
        schedule.observe(counts(5, 0, 0), asleep + Duration::from_secs(60));
        assert!(schedule.take(asleep + DORMANT - Duration::from_millis(1)).is_empty(), "changes do not wake it");
        let due = tick(&mut schedule, asleep + DORMANT, Sent::Accepted);
        assert_eq!(due.iter().map(|due| due.counts.inbox).collect::<Vec<_>>(), vec![5, 5], "the state of then, to every phone");
        assert_eq!(schedule.next(asleep + DORMANT), Some(asleep + DORMANT + REPEAT));
    }

    #[test]
    fn a_gone_registration_stops_that_phone_for_an_hour_or_until_it_sends_a_new_binding() {
        let start = Instant::now();
        let mut schedule = Schedule::new(counts(1, 0, 0), start);
        schedule.phones(vec![("a".into(), "binding-a".into(), "key".into()), ("b".into(), "binding-b".into(), "key".into())]);
        let due = schedule.take(start + SETTLE);
        schedule.record(&due[0], Sent::Gone, start + SETTLE);
        schedule.record(&due[1], Sent::Accepted, start + SETTLE);
        let at = start + Duration::from_secs(60);
        schedule.observe(counts(2, 0, 0), at);
        let due = tick(&mut schedule, at + SETTLE, Sent::Accepted);
        assert_eq!(due.iter().map(|due| due.phone.as_str()).collect::<Vec<_>>(), vec!["b"]);
        assert!(tick(&mut schedule, at + SETTLE + REPEAT, Sent::Accepted).iter().all(|due| due.phone == "b"));

        schedule.phones(vec![("a".into(), "binding-a".into(), "key".into()), ("b".into(), "binding-b".into(), "key".into())]);
        assert!(schedule.phones["a"].gone_until.is_some(), "the same binding is the same ended registration");
        schedule.phones(vec![("a".into(), "binding-a2".into(), "key".into()), ("b".into(), "binding-b".into(), "key".into())]);
        let later = at + SETTLE + REPEAT + Duration::from_secs(1);
        let due = tick(&mut schedule, later, Sent::Accepted);
        assert_eq!(due.iter().map(|due| due.phone.as_str()).collect::<Vec<_>>(), vec!["a"], "a new binding starts again");
    }

    #[test]
    fn a_new_key_starts_its_phone_over_with_the_same_binding() {
        let start = Instant::now();
        let mut schedule = Schedule::new(counts(1, 0, 0), start);
        schedule.phones(vec![("a".into(), "binding-a".into(), "key".into())]);
        tick(&mut schedule, start + SETTLE, Sent::Accepted);
        let later = start + SETTLE + Duration::from_secs(1);
        assert!(schedule.take(later).is_empty(), "the phone was told");
        schedule.phones(vec![("a".into(), "binding-a".into(), "rotated".into())]);
        assert_eq!(schedule.take(later).len(), 1, "what it was told before it can no longer open");
    }

    #[test]
    fn a_phone_that_comes_back_with_the_same_binding_hears_again_within_the_hour() {
        let start = Instant::now();
        let mut schedule = Schedule::new(counts(1, 0, 0), start);
        schedule.phones(vec![("a".into(), "binding-a".into(), "key".into())]);
        let due = schedule.take(start + SETTLE);
        schedule.record(&due[0], Sent::Gone, start + SETTLE);
        assert!(schedule.take(start + SETTLE + DORMANT - Duration::from_secs(1)).is_empty());
        let back = start + SETTLE + DORMANT;
        let due = tick(&mut schedule, back, Sent::Accepted);
        assert_eq!(due.iter().map(|due| due.phone.as_str()).collect::<Vec<_>>(), vec!["a"]);
        assert_eq!(schedule.phones["a"].gone_until, None);
    }

    #[test]
    fn a_start_tells_every_phone_where_things_stand_even_at_zero() {
        let start = Instant::now();
        let mut schedule = Schedule::new(counts(0, 0, 0), start);
        schedule.phones(phone());
        let due = tick(&mut schedule, start + SETTLE, Sent::Accepted);
        assert_eq!(due.len(), 1);
        assert!(!due[0].active);
        assert_eq!(schedule.next(start + SETTLE), None);
    }

    /// The report carries what the header counts, under the keys the installed apps already read: those
    /// from before the Live Activity dropped its Waiting count open no report without `waiting`.
    // spec: phone-push/live-activity-counts/an-app-from-before-this-change-still-reads-the-reports
    #[test]
    fn the_live_activity_carries_the_three_counts_of_the_header() {
        let counts = ActivityCounts { inbox: 5, needs_you: 2, working: 3, queued: 4 };
        let body = payload(counts, "Mac mini", 1, 2);
        assert_eq!((body["inbox"].clone(), body["waiting"].clone(), body["needs_you"].clone(), body["working"].clone(), body["queued"].clone()),
            (json!(5), json!(2), json!(2), json!(3), json!(4)));
        assert!(body.get("paused").is_none() && body.get("other_waiting").is_none(), "{body}");
    }
}
