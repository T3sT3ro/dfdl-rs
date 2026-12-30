//! Time zones whose offset depends on the date. They come from the copy of the IANA
//! database that jiff bundles, so that the results are the same on all systems.

use dfdl_core::Calendar;
use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::{AmbiguousOffset, Offset, TimeZoneDatabase};
use std::sync::LazyLock;

static DATABASE: LazyLock<TimeZoneDatabase> = LazyLock::new(TimeZoneDatabase::bundled);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimeZone {
    /// A fixed offset from UTC in minutes.
    Offset(i32),
    Iana(jiff::tz::TimeZone, Daylight),
}

/// When a time zone has daylight saving time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Daylight {
    /// On the dates of the IANA database.
    ByDate,
    /// Never, as in "Pacific Standard Time".
    Never,
    /// Always, as in "Pacific Daylight Time".
    Always,
}

/// The offset of a time zone at a local time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalOffset {
    /// The offset from UTC in minutes.
    pub minutes: i32,
    /// The number of minutes that the clocks skipped, if they skipped this local time.
    pub skipped: i32,
}

impl TimeZone {
    /// A time zone of the IANA database, such as "America/New_York", in any case.
    pub fn iana(id: &str, daylight: Daylight) -> Option<TimeZone> {
        let zone = DATABASE.get(id).ok().filter(|z| !z.is_unknown())?;
        Some(TimeZone::Iana(zone, daylight))
    }

    /// The offset at a local date and time. As in ICU, a time that occurs twice, because the
    /// clocks were set back, has the later offset. Offsets in XML Schema have no seconds, so
    /// the seconds of historical offsets are dropped.
    pub fn offset_at(&self, local: &Calendar) -> LocalOffset {
        let (zone, daylight) = match self {
            TimeZone::Offset(minutes) => return LocalOffset { minutes: *minutes, skipped: 0 },
            TimeZone::Iana(zone, daylight) => (zone, *daylight),
        };
        let ambiguous = zone.to_ambiguous_timestamp(date_time(local));
        let (offset, skipped) = match ambiguous.offset() {
            AmbiguousOffset::Unambiguous { offset } => (offset, 0),
            AmbiguousOffset::Fold { after, .. } => (after, 0),
            AmbiguousOffset::Gap { before, after } => (after, minutes(after) - minutes(before)),
        };
        match (daylight, ambiguous.later()) {
            (Daylight::Never, Ok(at)) => LocalOffset { minutes: standard_offset(zone, at), skipped: 0 },
            (Daylight::Always, Ok(at)) => LocalOffset { minutes: daylight_offset(zone, at), skipped: 0 },
            _ => LocalOffset { minutes: minutes(offset), skipped },
        }
    }
}

fn minutes(offset: Offset) -> i32 {
    offset.seconds() / 60
}

/// The offset of standard time. While daylight saving time is in effect, it is the nearest
/// offset of standard time that is up to two hours lower.
fn standard_offset(zone: &jiff::tz::TimeZone, at: Timestamp) -> i32 {
    let info = zone.to_offset_info(at);
    let now = minutes(info.offset());
    if !info.dst().is_dst() {
        return now;
    }
    zone.preceding(at)
        .chain(zone.following(at))
        .filter(|t| !t.dst().is_dst())
        .map(|t| minutes(t.offset()))
        .find(|standard| (0..=120).contains(&(now - standard)))
        .unwrap_or(now)
}

/// The offset of daylight saving time: the nearest one, or one hour more than standard time
/// if the zone never had it.
fn daylight_offset(zone: &jiff::tz::TimeZone, at: Timestamp) -> i32 {
    let info = zone.to_offset_info(at);
    if info.dst().is_dst() {
        return minutes(info.offset());
    }
    let nearest = zone.preceding(at).chain(zone.following(at)).find(|t| t.dst().is_dst());
    nearest.map_or(minutes(info.offset()) + 60, |t| minutes(t.offset()))
}

/// The local time for jiff, which has the years -9999 to 9999. The rules of the last known
/// year apply to all later years, and the calendar repeats every 400 years.
fn date_time(c: &Calendar) -> DateTime {
    let year = match c.year {
        y if y > 9999 => 9200 + y.rem_euclid(400),
        y => y.max(-9999),
    };
    // Values of type xs:time have no date, so they get the one of the Unix epoch (spec 13.11).
    let (year, month, day) = if c.month == 0 { (1970, 1, 1) } else { (year as i16, c.month as i8, c.day as i8) };
    jiff::civil::date(year, month, day).at(c.hour as i8, c.minute as i8, c.second as i8, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(zone: &TimeZone, local: &str) -> (i32, i32) {
        let o = zone.offset_at(&Calendar::parse_date_time(local).unwrap());
        (o.minutes, o.skipped)
    }

    #[test]
    fn offsets_follow_the_date() {
        let ny = TimeZone::iana("America/New_York", Daylight::ByDate).unwrap();
        assert_eq!(at(&ny, "2026-01-15T12:00:00"), (-300, 0));
        assert_eq!(at(&ny, "2026-07-15T12:00:00"), (-240, 0));
        assert_eq!(at(&ny, "2026-03-08T02:30:00"), (-240, 60), "the clocks skip this hour");
        assert_eq!(at(&ny, "2026-11-01T01:30:00"), (-300, 0), "this hour occurs twice");
        assert_eq!(at(&ny, "12026-07-15T12:00:00"), (-240, 0));
        assert_eq!(at(&ny, "-12026-07-15T12:00:00"), (-296, 0), "local mean time");
    }

    #[test]
    fn standard_time_all_year() {
        let standard = |id: &str, local: &str| at(&TimeZone::iana(id, Daylight::Never).unwrap(), local);
        assert_eq!(standard("America/New_York", "2026-07-15T12:00:00"), (-300, 0));
        assert_eq!(standard("America/New_York", "2026-03-08T02:30:00"), (-300, 0));
        assert_eq!(standard("Australia/Lord_Howe", "2026-01-15T12:00:00"), (630, 0));
        assert_eq!(standard("Europe/Dublin", "2026-07-15T12:00:00"), (0, 0));
        assert_eq!(standard("Pacific/Apia", "2012-01-15T12:00:00"), (780, 0), "after it crossed the date line");
    }

    #[test]
    fn daylight_saving_time_all_year() {
        let daylight = |id: &str, local: &str| at(&TimeZone::iana(id, Daylight::Always).unwrap(), local);
        assert_eq!(daylight("America/New_York", "2026-01-15T12:00:00"), (-240, 0));
        assert_eq!(daylight("Europe/London", "1970-01-01T12:00:00"), (60, 0), "standard time was the same then");
        assert_eq!(daylight("Australia/Lord_Howe", "2026-07-15T12:00:00"), (660, 0));
        assert_eq!(daylight("Pacific/Apia", "1985-01-15T12:00:00"), (-600, 0), "it began in 2010");
    }

    #[test]
    fn unknown_ids() {
        for id in ["", "5 o'clock somewhere", "Europe/Atlantis", "Etc/Unknown"] {
            assert_eq!(TimeZone::iana(id, Daylight::ByDate), None, "{id}");
        }
    }
}
