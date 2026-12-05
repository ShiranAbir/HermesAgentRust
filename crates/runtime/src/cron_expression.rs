//! Side-effect-free cron occurrence calculation for a deliberately limited croniter subset.
//! Five fields accept numeric values, stable three-letter month/weekday aliases,
//! wildcards, lists, ascending ranges and steps. Seconds, years, and croniter's
//! special day modifiers are rejected.
use chrono::{
    DateTime, Datelike, Duration, FixedOffset, LocalResult, NaiveDateTime, Offset, TimeZone,
    Timelike,
};
use chrono_tz::Tz;
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CronError {
    #[error("unsupported or invalid cron expression")]
    InvalidExpression,
    #[error("no occurrence found within 50 years")]
    NoOccurrence,
    #[error("date or timezone is out of range")]
    OutOfRange,
    #[error("cron cadence crosses an ambiguous or nonexistent local time")]
    UnsupportedCadence,
}

#[derive(Debug, Clone)]
struct Field {
    values: Vec<u32>,
    wildcard: bool,
}
impl Field {
    fn parse(
        raw: &str,
        min: u32,
        max: u32,
        dow: bool,
        aliases: Option<&[(&str, u32)]>,
    ) -> Result<Self, CronError> {
        let mut values = Vec::new();
        for part in raw.split(',') {
            let (base, step) = match part.split_once('/') {
                Some((b, s)) => (
                    b,
                    if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) {
                        return Err(CronError::InvalidExpression);
                    } else {
                        s.parse::<u32>()
                            .ok()
                            .filter(|n| *n > 0)
                            .ok_or(CronError::InvalidExpression)?
                    },
                ),
                None => (part, 1),
            };
            let parse = |s: &str| -> Result<u32, CronError> {
                if s.bytes().all(|b| b.is_ascii_digit()) && !s.is_empty() {
                    return s
                        .parse::<u32>()
                        .ok()
                        .filter(|n| *n >= min && *n <= max)
                        .ok_or(CronError::InvalidExpression);
                }
                aliases
                    .and_then(|names| {
                        names.iter().find_map(|(name, value)| {
                            name.eq_ignore_ascii_case(s).then_some(*value)
                        })
                    })
                    .filter(|n| *n >= min && *n <= max)
                    .ok_or(CronError::InvalidExpression)
            };
            if dow
                && part.contains('/')
                && base.bytes().all(|c| c.is_ascii_digit())
                && base.parse::<u32>() == Ok(7)
            {
                return Err(CronError::InvalidExpression);
            }
            let (start, end) = if base == "*" {
                (min, if dow && part.contains('/') { 6 } else { max })
            } else if let Some((a, b)) = base.split_once('-') {
                (parse(a)?, parse(b)?)
            } else {
                let a = parse(base)?;
                if part.contains('/') && a == if dow { 6 } else { max } {
                    return Err(CronError::InvalidExpression);
                }
                (
                    a,
                    if part.contains('/') {
                        if dow { 6 } else { max }
                    } else {
                        a
                    },
                )
            };
            if base.contains('-') && start == end {
                return Err(CronError::InvalidExpression);
            }
            if start > end {
                return Err(CronError::InvalidExpression);
            }
            let mut n = start;
            while n <= end {
                values.push(if dow && n == 7 { 0 } else { n });
                match n.checked_add(step) {
                    Some(next) => n = next,
                    None => break,
                }
            }
        }
        values.sort_unstable();
        values.dedup();
        Ok(Self {
            values,
            wildcard: raw.split(',').any(|part| part == "*"),
        })
    }
    fn contains(&self, value: u32) -> bool {
        self.values.binary_search(&value).is_ok()
    }
}

/// A parsed five-field croniter expression with numeric fields and stable month/weekday aliases.
/// Unsupported syntax fails closed.
#[derive(Debug, Clone)]
pub struct CronExpression {
    minute: Field,
    hour: Field,
    day: Field,
    month: Field,
    weekday: Field,
}
impl CronExpression {
    pub fn parse(expr: &str) -> Result<Self, CronError> {
        // cron/jobs.py trims the user-entered schedule before storing it, and croniter's
        // named schedules are case-insensitive. Keep only the aliases that expand to
        // expressions supported by this five-field parser.
        let expr = expr.trim();
        let expr = if expr.eq_ignore_ascii_case("@yearly") || expr.eq_ignore_ascii_case("@annually")
        {
            "0 0 1 1 *"
        } else if expr.eq_ignore_ascii_case("@monthly") {
            "0 0 1 * *"
        } else if expr.eq_ignore_ascii_case("@weekly") {
            "0 0 * * 0"
        } else if expr.eq_ignore_ascii_case("@daily") || expr.eq_ignore_ascii_case("@midnight") {
            "0 0 * * *"
        } else if expr.eq_ignore_ascii_case("@hourly") {
            "0 * * * *"
        } else {
            expr
        };
        let fields: Vec<_> = expr.split_whitespace().collect();
        if fields.len() != 5 {
            return Err(CronError::InvalidExpression);
        }
        const MONTHS: &[(&str, u32)] = &[
            ("jan", 1),
            ("feb", 2),
            ("mar", 3),
            ("apr", 4),
            ("may", 5),
            ("jun", 6),
            ("jul", 7),
            ("aug", 8),
            ("sep", 9),
            ("oct", 10),
            ("nov", 11),
            ("dec", 12),
        ];
        const WEEKDAYS: &[(&str, u32)] = &[
            ("sun", 0),
            ("mon", 1),
            ("tue", 2),
            ("wed", 3),
            ("thu", 4),
            ("fri", 5),
            ("sat", 6),
        ];
        let mut day = Field::parse(fields[2], 1, 31, false, None)?;
        let mut weekday = Field::parse(fields[4], 0, 7, true, Some(WEEKDAYS))?;
        if day.values.len() == 31 && fields[4].contains('*') {
            day.wildcard = true;
        }
        if weekday.values.len() == 7 && fields[2].contains('*') {
            weekday.wildcard = true;
        }
        Ok(Self {
            minute: Field::parse(fields[0], 0, 59, false, None)?,
            hour: Field::parse(fields[1], 0, 23, false, None)?,
            day,
            month: Field::parse(fields[3], 1, 12, false, Some(MONTHS))?,
            weekday,
        })
    }
    fn next_wall(&self, base: NaiveDateTime) -> Result<NaiveDateTime, CronError> {
        if !self.day.wildcard && !self.weekday.wildcard {
            let day = self.next_wall_branch(base, true, false)?;
            let weekday = self.next_wall_branch(base, false, true)?;
            return Ok(day.min(weekday));
        }
        self.next_wall_branch(base, !self.day.wildcard, !self.weekday.wildcard)
    }
    fn next_wall_branch(
        &self,
        base: NaiveDateTime,
        check_day: bool,
        check_weekday: bool,
    ) -> Result<NaiveDateTime, CronError> {
        let mut date = base.date();
        let limit = base.year().checked_add(50).ok_or(CronError::OutOfRange)?;
        while date.year() <= limit {
            let matches_day = (!check_day || self.day.contains(date.day()))
                && (!check_weekday || self.weekday.contains(date.weekday().num_days_from_sunday()));
            if self.month.contains(date.month()) && matches_day {
                for &hour in &self.hour.values {
                    for &minute in &self.minute.values {
                        let candidate = date
                            .and_hms_opt(hour, minute, 0)
                            .ok_or(CronError::OutOfRange)?;
                        if candidate > base {
                            return Ok(candidate);
                        }
                    }
                }
            }
            date = date.succ_opt().ok_or(CronError::OutOfRange)?;
        }
        Err(CronError::NoOccurrence)
    }
    /// Match in the job's IANA wall clock, following pinned Python's fold order.
    /// A spring gap retains its pre-transition offset, as Python's `fold=0` does.
    pub fn next_after(
        &self,
        base: DateTime<FixedOffset>,
        zone: Tz,
    ) -> Result<DateTime<FixedOffset>, CronError> {
        let utc = base.naive_utc();
        let offset = zone.offset_from_utc_datetime(&utc).fix();
        let mut wall = utc
            .checked_add_offset(offset)
            .ok_or(CronError::OutOfRange)?;
        for _ in 0..2 {
            wall = self.next_wall(wall)?;
            for candidate in candidates(zone, wall)? {
                if candidate > base {
                    return Ok(candidate);
                }
            }
        }
        // Mirrors upstream's fallback after two wall candidates.
        wall = self.next_wall(wall)?;
        Ok(candidates(zone, wall)?[0])
    }

    fn matches_wall(&self, wall: NaiveDateTime) -> bool {
        let day_matches = self.day.contains(wall.day());
        let weekday_matches = self.weekday.contains(wall.weekday().num_days_from_sunday());
        let date_matches = match (self.day.wildcard, self.weekday.wildcard) {
            (false, false) => day_matches || weekday_matches,
            (false, true) => day_matches,
            (true, false) => weekday_matches,
            (true, true) => true,
        };
        self.minute.contains(wall.minute())
            && self.hour.contains(wall.hour())
            && self.month.contains(wall.month())
            && date_matches
    }

    /// Measure the next-two-occurrence wall gap used by croniter's grace heuristic.
    /// DST gap/fold cases whose aware iteration differs from this parser are refused.
    /// This is deliberately uncached; upstream's per-expression cache is scheduler state.
    pub fn cadence_seconds(
        &self,
        base: DateTime<FixedOffset>,
        zone: Tz,
    ) -> Result<Option<i64>, CronError> {
        let anchor_wall = base.with_timezone(&zone).naive_local();
        if anchor_wall.second() == 0
            && anchor_wall.nanosecond() == 0
            && self.matches_wall(anchor_wall)
            && let LocalResult::Ambiguous(early, late) = zone.from_local_datetime(&anchor_wall)
            && base == early.fixed_offset()
            && base != late.fixed_offset()
        {
            // croniter can return the later fold of this same wall slot next; the
            // wall-only `next_wall` iteration cannot represent that extra occurrence.
            return Err(CronError::UnsupportedCadence);
        }

        let first = match self.next_after(base, zone) {
            Ok(next) => next,
            Err(CronError::NoOccurrence) => return Ok(None),
            Err(error) => return Err(error),
        };
        let second = match self.next_after(first, zone) {
            Ok(next) => next,
            Err(CronError::NoOccurrence) => return Ok(None),
            Err(error) => return Err(error),
        };
        let local_wall = |occurrence: DateTime<FixedOffset>| {
            let raw_wall = occurrence.naive_local();
            match zone.from_local_datetime(&raw_wall) {
                LocalResult::Single(_) => {
                    let projected = occurrence.with_timezone(&zone).naive_local();
                    if projected == raw_wall {
                        Ok(raw_wall)
                    } else {
                        Err(CronError::UnsupportedCadence)
                    }
                }
                LocalResult::Ambiguous(_, _) | LocalResult::None => {
                    Err(CronError::UnsupportedCadence)
                }
            }
        };
        let first_wall = local_wall(first)?;
        let second_wall = local_wall(second)?;
        let gap = second_wall.signed_duration_since(first_wall).num_seconds();
        Ok((gap > 0).then_some(gap))
    }
}
fn candidates(zone: Tz, wall: NaiveDateTime) -> Result<Vec<DateTime<FixedOffset>>, CronError> {
    let convert = |d: DateTime<Tz>| d.fixed_offset();
    match zone.from_local_datetime(&wall) {
        LocalResult::Single(d) => Ok(vec![convert(d)]),
        LocalResult::Ambiguous(a, b) => Ok(vec![convert(a), convert(b)]),
        LocalResult::None => {
            // ZoneInfo assigns the offsets on either side of a gap to folds 0 and 1.
            let offset = |direction: i64| -> Result<FixedOffset, CronError> {
                for minute in 1..=2880 {
                    let nearby = wall
                        .checked_add_signed(Duration::minutes(direction * minute))
                        .ok_or(CronError::OutOfRange)?;
                    match zone.from_local_datetime(&nearby) {
                        LocalResult::Single(d) => return Ok(d.offset().fix()),
                        LocalResult::Ambiguous(a, _) => return Ok(a.offset().fix()),
                        LocalResult::None => (),
                    }
                }
                Err(CronError::OutOfRange)
            };
            let before = offset(-1)?;
            let after = offset(1)?;
            Ok(vec![
                before
                    .from_local_datetime(&wall)
                    .single()
                    .ok_or(CronError::OutOfRange)?,
                after
                    .from_local_datetime(&wall)
                    .single()
                    .ok_or(CronError::OutOfRange)?,
            ])
        }
    }
}
