//! Scheduled starts of a blueprint, in the computer's local time: on some days at some times, or
//! every few minutes. The service checks them now and then; a start that fell while the computer
//! was off or asleep is either run once when it comes back, or skipped, as the schedule says.

use std::collections::BTreeMap;

use jiff::Timestamp;
use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

/// A start found this late is a missed one: the service checks far more often than that.
pub const LATE_AFTER_SECONDS: i64 = 5 * 60;

/// How far ahead or back a start is looked for: a week holds every kind of schedule.
const DAYS_LOOKED_AT: i32 = 8;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Schedule {
    pub when: When,
    #[serde(default)]
    pub missed: Missed,
    /// The project folder the run works in.
    pub project: String,
    /// None: the account kindric would pick for a session in that project.
    #[serde(default)]
    pub account: Option<String>,
    /// Values of the Start node's inputs.
    #[serde(default)]
    pub values: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "every", rename_all = "snake_case")]
pub enum When {
    /// On these days, at these times (« 08:00 »).
    Week { days: Vec<Day>, times: Vec<String> },
    /// Every so many minutes, counted from midnight: every 15 is :00, :15, :30, :45.
    Minutes { minutes: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Day {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

impl Day {
    fn weekday(self) -> Weekday {
        match self {
            Day::Mon => Weekday::Monday,
            Day::Tue => Weekday::Tuesday,
            Day::Wed => Weekday::Wednesday,
            Day::Thu => Weekday::Thursday,
            Day::Fri => Weekday::Friday,
            Day::Sat => Weekday::Saturday,
            Day::Sun => Weekday::Sunday,
        }
    }
}

/// What to do with a start that fell while the computer was off or asleep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Missed {
    /// Run once when the computer is back, however many starts were missed.
    #[default]
    Once,
    Skip,
}

/// Reads « 08:00 » as (8, 0).
pub fn parse_time(text: &str) -> Option<(i8, i8)> {
    let (hour, minute) = text.split_once(':')?;
    if hour.len() != 2 || minute.len() != 2 {
        return None;
    }
    let hour: i8 = hour.parse().ok()?;
    let minute: i8 = minute.parse().ok()?;
    ((0..24).contains(&hour) && (0..60).contains(&minute)).then_some((hour, minute))
}

/// What is wrong with `when`, in words for the person who wrote it.
pub fn problems(when: &When) -> Vec<String> {
    let mut problems = Vec::new();
    match when {
        When::Week { days, times } => {
            if days.is_empty() {
                problems.push("The schedule has no day.".to_owned());
            }
            if times.is_empty() {
                problems.push("The schedule has no time.".to_owned());
            }
            for time in times {
                if parse_time(time).is_none() {
                    problems.push(format!("« {time} » is not a time: write it like 08:00."));
                }
            }
        }
        When::Minutes { minutes } => {
            if !(1..=1440).contains(minutes) {
                problems.push("Every so many minutes: from 1 to 1440.".to_owned());
            }
        }
    }
    problems
}

/// The local times `when` starts on `date`, in order.
fn times_on(when: &When, date: Date) -> Vec<(i8, i8)> {
    let mut times: Vec<(i8, i8)> = match when {
        When::Week { days, times } => {
            if !days.iter().any(|day| day.weekday() == date.weekday()) {
                return Vec::new();
            }
            times.iter().filter_map(|time| parse_time(time)).collect()
        }
        When::Minutes { minutes } => {
            let step = (*minutes).clamp(1, 1440);
            (0..1440)
                .step_by(step as usize)
                .filter_map(|minute: u32| {
                    Some((
                        i8::try_from(minute / 60).ok()?,
                        i8::try_from(minute % 60).ok()?,
                    ))
                })
                .collect()
        }
    };
    times.sort_unstable();
    times.dedup();
    times
}

/// The instants `when` starts on `date`. A time skipped by a clock change starts just after it;
/// a time that comes twice starts the first time.
fn starts_on(when: &When, date: Date, tz: &TimeZone) -> Vec<Timestamp> {
    let mut starts: Vec<Timestamp> = times_on(when, date)
        .into_iter()
        .filter_map(|(hour, minute)| {
            tz.to_ambiguous_timestamp(date.at(hour, minute, 0, 0))
                .compatible()
                .ok()
        })
        .collect();
    starts.sort_unstable();
    starts.dedup();
    starts
}

/// The first start strictly after `after`.
pub fn next(when: &When, after: Timestamp, tz: &TimeZone) -> Option<Timestamp> {
    let mut date = tz.to_datetime(after).date().yesterday().ok()?;
    for _ in 0..=DAYS_LOOKED_AT {
        if let Some(start) = starts_on(when, date, tz)
            .into_iter()
            .find(|start| *start > after)
        {
            return Some(start);
        }
        date = date.tomorrow().ok()?;
    }
    None
}

/// The last start at or before `now`.
pub fn previous(when: &When, now: Timestamp, tz: &TimeZone) -> Option<Timestamp> {
    let mut date = tz.to_datetime(now).date().tomorrow().ok()?;
    for _ in 0..=DAYS_LOOKED_AT {
        if let Some(start) = starts_on(when, date, tz)
            .into_iter()
            .rev()
            .find(|start| *start <= now)
        {
            return Some(start);
        }
        date = date.yesterday().ok()?;
    }
    None
}

/// What the service does with a schedule it last looked at at `checked`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    Nothing,
    /// A start fell since, and is being run in time.
    Now(Timestamp),
    /// A start fell since, while the computer was off or asleep, and is run once now.
    Late(Timestamp),
}

pub fn due(when: &When, missed: Missed, checked: Timestamp, now: Timestamp, tz: &TimeZone) -> Due {
    let Some(start) = previous(when, now, tz) else {
        return Due::Nothing;
    };
    if start <= checked {
        return Due::Nothing;
    }
    if now.as_second() - start.as_second() <= LATE_AFTER_SECONDS {
        Due::Now(start)
    } else if missed == Missed::Once {
        Due::Late(start)
    } else {
        Due::Nothing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Paris time, written out so that the tests need no time zone database.
    fn paris() -> TimeZone {
        TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").expect("valid zone")
    }

    fn at(text: &str) -> Timestamp {
        let tz = paris();
        let datetime: jiff::civil::DateTime = text.parse().expect("date and time");
        tz.to_ambiguous_timestamp(datetime)
            .compatible()
            .expect("exists")
    }

    fn local(timestamp: Timestamp) -> String {
        paris()
            .to_datetime(timestamp)
            .strftime("%a %Y-%m-%d %H:%M")
            .to_string()
    }

    fn weekdays_at_eight() -> When {
        When::Week {
            days: vec![Day::Mon, Day::Tue, Day::Wed, Day::Thu, Day::Fri],
            times: vec!["08:00".into()],
        }
    }

    #[test]
    fn times_are_read_strictly() {
        assert_eq!(parse_time("08:00"), Some((8, 0)));
        assert_eq!(parse_time("23:59"), Some((23, 59)));
        for bad in ["8:00", "24:00", "12:60", "12-00", "", "ab:cd"] {
            assert_eq!(parse_time(bad), None, "{bad}");
        }
    }

    #[test]
    fn weekdays_skip_the_weekend() {
        let tz = paris();
        // Friday 2026-12-11 at 09:00: the next is Monday 08:00.
        let next = next(&weekdays_at_eight(), at("2026-12-11T09:00"), &tz).expect("a start");
        assert_eq!(local(next), "Mon 2026-12-14 08:00");
        let previous =
            previous(&weekdays_at_eight(), at("2026-12-13T12:00"), &tz).expect("a start");
        assert_eq!(local(previous), "Fri 2026-12-11 08:00");
    }

    #[test]
    fn a_start_at_the_very_moment_is_not_after_it() {
        let tz = paris();
        let next = next(&weekdays_at_eight(), at("2026-12-14T08:00"), &tz).expect("a start");
        assert_eq!(local(next), "Tue 2026-12-15 08:00");
        let previous =
            previous(&weekdays_at_eight(), at("2026-12-14T08:00"), &tz).expect("a start");
        assert_eq!(local(previous), "Mon 2026-12-14 08:00");
    }

    #[test]
    fn every_few_minutes_counts_from_midnight() {
        let tz = paris();
        let when = When::Minutes { minutes: 25 };
        assert_eq!(
            local(next(&when, at("2026-12-14T00:10"), &tz).expect("a start")),
            "Mon 2026-12-14 00:25"
        );
        // 23:45 is the last of the day; then midnight.
        assert_eq!(
            local(next(&when, at("2026-12-14T23:50"), &tz).expect("a start")),
            "Tue 2026-12-15 00:00"
        );
    }

    #[test]
    fn local_time_follows_the_clock_changes() {
        let tz = paris();
        let every_day = When::Week {
            days: vec![
                Day::Mon,
                Day::Tue,
                Day::Wed,
                Day::Thu,
                Day::Fri,
                Day::Sat,
                Day::Sun,
            ],
            times: vec!["02:30".into(), "08:00".into()],
        };
        // 2027-03-28: 02:00 jumps to 03:00, so 02:30 starts at 03:30.
        let first = next(&every_day, at("2027-03-28T00:00"), &tz).expect("a start");
        assert_eq!(local(first), "Sun 2027-03-28 03:30");
        let second = next(&every_day, first, &tz).expect("a start");
        assert_eq!(local(second), "Sun 2027-03-28 08:00");
        assert_eq!(second.as_second() - first.as_second(), 4 * 3600 + 30 * 60);
        // 2027-10-31: 02:30 comes twice; it starts once.
        let first = next(&every_day, at("2027-10-31T00:00"), &tz).expect("a start");
        let second = next(&every_day, first, &tz).expect("a start");
        assert_eq!(local(second), "Sun 2027-10-31 08:00");
    }

    #[test]
    fn a_start_seen_in_time_runs_now() {
        let tz = paris();
        let when = weekdays_at_eight();
        let due = due(
            &when,
            Missed::Skip,
            at("2026-12-14T07:59:30"),
            at("2026-12-14T08:00:30"),
            &tz,
        );
        assert_eq!(due, Due::Now(at("2026-12-14T08:00")));
        // Already seen: nothing more.
        let again = super::due(
            &when,
            Missed::Skip,
            at("2026-12-14T08:00:30"),
            at("2026-12-14T08:01"),
            &tz,
        );
        assert_eq!(again, Due::Nothing);
    }

    #[test]
    fn missed_starts_run_once_or_are_skipped() {
        let tz = paris();
        let when = weekdays_at_eight();
        // Off from Friday evening to Wednesday noon: three starts missed, one run.
        let checked = at("2026-12-11T20:00");
        let now = at("2026-12-16T12:00");
        assert_eq!(
            due(&when, Missed::Once, checked, now, &tz),
            Due::Late(at("2026-12-16T08:00"))
        );
        assert_eq!(due(&when, Missed::Skip, checked, now, &tz), Due::Nothing);
        // And once it ran, the next look finds nothing.
        assert_eq!(
            due(&when, Missed::Once, now, at("2026-12-16T12:01"), &tz),
            Due::Nothing
        );
    }

    #[test]
    fn written_schedules_are_checked() {
        assert!(problems(&weekdays_at_eight()).is_empty());
        assert_eq!(
            problems(&When::Week {
                days: Vec::new(),
                times: vec!["8h".into()]
            }),
            vec![
                "The schedule has no day.",
                "« 8h » is not a time: write it like 08:00."
            ]
        );
        assert_eq!(
            problems(&When::Minutes { minutes: 0 }),
            vec!["Every so many minutes: from 1 to 1440."]
        );
    }

    #[test]
    fn json_of_a_schedule() {
        let schedule: Schedule = serde_json::from_str(
            r#"{"when":{"every":"week","days":["mon","fri"],"times":["08:00"]},"project":"/p","values":{"x":"1"}}"#,
        )
        .expect("reads");
        assert_eq!(schedule.missed, Missed::Once);
        assert_eq!(schedule.account, None);
        assert_eq!(
            schedule.when,
            When::Week {
                days: vec![Day::Mon, Day::Fri],
                times: vec!["08:00".into()]
            }
        );
    }
}
