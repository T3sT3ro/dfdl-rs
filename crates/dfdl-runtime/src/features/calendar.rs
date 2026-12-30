//! Calendars in text representation (spec 13.11): dates and times read with a
//! dfdl:calendarPattern, or with the XML Schema forms when the pattern is implicit.
//!
//! The data is first read into separate fields (year, month, day of week, ...). The
//! fields are then combined into a date and time following the rules of ICU's Calendar.

use crate::expr_ctx::{self, NodeRef};
use crate::state::{PResult, PState};
use dfdl_core::props::{CalendarPatternKind, CheckPolicy};
use dfdl_core::value::{civil_from_days, days_from_civil, days_in_month};
use dfdl_core::{Calendar, PrimType, Value};
use dfdl_ir::calendar_pattern::Token;
use dfdl_ir::text::TextCalendar;
use dfdl_ir::time_zone::Daylight::{self, Always, ByDate, Never};
use dfdl_ir::time_zone::TimeZone;

mod names;
mod zones;

use zones::{GENERIC_NAMES, SPECIFIC_NAMES, ZONES};

/// The value of dfdl:calendarLanguage for an element.
pub fn language(st: &PState<'_>, c: &TextCalendar, cur: Option<NodeRef>, what: &str) -> PResult<String> {
    expr_ctx::prop(st, &c.language, cur, what, |v| dfdl_ir::text::calendar_language(&v.to_canonical_string()))
}

/// Checks that the year of a parsed date or date and time is in the range of the tunables
/// minValidYear and maxValidYear. As in Daffodil, the range is for the year of the era, so
/// that it also applies to years before the common era.
pub fn check_year(st: &PState<'_>, v: &Value, what: &str) -> PResult<()> {
    let (Value::Date(c) | Value::DateTime(c)) = v else { return Ok(()) };
    let t = &st.schema.tunables;
    let year_of_era = if c.year < 1 { 1 - c.year } else { c.year };
    if (t.min_valid_year..=t.max_valid_year).contains(&year_of_era) {
        return Ok(());
    }
    Err(st.limit(
        what,
        format!(
            "Tunable Limit Exceeded: the year {} is not within the limits of the tunables minValidYear ({}) and \
             maxValidYear ({})",
            c.year, t.min_valid_year, t.max_valid_year
        ),
    ))
}

/// Parses the text of a calendar. `language` is the dfdl:calendarLanguage.
pub fn parse(text: &str, prim: PrimType, c: &TextCalendar, language: &str) -> Result<Value, String> {
    let implicit =
        c.pattern_kind == CalendarPatternKind::Implicit || c.tokens.iter().any(|t| matches!(t, Token::Field('I', _)));
    let tokens = if implicit { implicit_tokens(prim) } else { c.tokens.clone() };
    let strict = c.check == CheckPolicy::Strict;
    let fail = |m: String| {
        if implicit {
            format!("Unable to parse {prim} from text '{text}': {m}")
        } else {
            format!("Unable to parse {prim} from text '{text}' using pattern '{}': {m}", c.pattern)
        }
    };
    let fields = read_fields(text, &tokens, c, names::names(language), strict).map_err(fail)?;
    let mut cal = resolve(&fields, c, prim, strict).map_err(fail)?;
    // Daffodil does not give times the UTC zone from calendarTimeZone, only other zones.
    let default = c.time_zone.as_ref().filter(|z| prim != PrimType::Time || **z != TimeZone::Offset(0));
    if let Some(zone) = fields.tz.as_ref().or(default) {
        cal = in_zone(cal, zone, prim, strict).map_err(fail)?;
    }
    Ok(match prim {
        PrimType::Date => Value::Date(Calendar { hour: 0, minute: 0, second: 0, nanos: 0, ..cal }),
        PrimType::Time => Value::Time(Calendar { year: 0, month: 0, day: 0, ..cal }),
        _ => Value::DateTime(cal),
    })
}

/// The XML Schema lexical forms as patterns. A field count of 0 marks an optional
/// part: fractional seconds, or the time zone.
fn implicit_tokens(prim: PrimType) -> Vec<Token> {
    let f = Token::Field;
    let lit = |s: &str| Token::Literal(s.into());
    let date = [f('u', 4), lit("-"), f('M', 2), lit("-"), f('d', 2)];
    let time = [f('H', 2), lit(":"), f('m', 2), lit(":"), f('s', 2), f('S', 0)];
    let mut t: Vec<Token> = Vec::new();
    match prim {
        PrimType::Date => t.extend(date),
        PrimType::Time => t.extend(time),
        _ => {
            t.extend(date);
            t.push(lit("T"));
            t.extend(time);
        }
    }
    // Like ICU's 'xxx', the date forms do not accept the offset -00:00; times do.
    t.push(f(if prim == PrimType::Time { 'X' } else { 'x' }, 0));
    t
}

/// The values read from the data, before they are combined.
#[derive(Debug, Default)]
struct Fields {
    bc: bool,
    year: Option<i64>,
    month: Option<i64>,
    day: Option<i64>,
    day_of_year: Option<i64>,
    /// 1 for Sunday to 7 for Saturday.
    day_of_week: Option<i64>,
    /// 1 to 7, counted from dfdl:calendarFirstDayOfWeek.
    local_day_of_week: Option<i64>,
    day_of_week_in_month: Option<i64>,
    week_of_year: Option<i64>,
    week_of_month: Option<i64>,
    hour: Option<i64>,
    /// Hour of the half day ('h' and 'K'), combined with `pm`.
    half_day_hour: Option<i64>,
    pm: Option<bool>,
    /// Whether 'h', 'K' or 'a' came after the last 'H' or 'k'. Like ICU, the fields that
    /// were read last give the hour.
    half_day_last: bool,
    minute: Option<i64>,
    second: Option<i64>,
    nanos: Option<u32>,
    tz: Option<TimeZone>,
}

/// Compares without regard to case.
fn same_letter(a: char, b: char) -> bool {
    if a.is_ascii() && b.is_ascii() { a.eq_ignore_ascii_case(&b) } else { a.to_lowercase().eq(b.to_lowercase()) }
}

/// True for fields that are read as digits.
fn is_numeric(c: char, n: usize) -> bool {
    match c {
        'M' | 'e' => n <= 2,
        'y' | 'u' | 'Y' | 'd' | 'D' | 'F' | 'w' | 'W' | 'h' | 'H' | 'k' | 'K' | 'm' | 's' | 'S' => true,
        _ => false,
    }
}

/// Abbreviations that the English names of CLDR do not have, as in [`SPECIFIC_NAMES`].
const ABBREVIATIONS: &[(&str, &str, Daylight)] = &[
    ("AEDT", "Australia/Sydney", Always),
    ("AEST", "Australia/Sydney", Never),
    ("BST", "Europe/London", Always),
    ("CEST", "Europe/Paris", Always),
    ("CET", "Europe/Paris", Never),
    ("EEST", "Europe/Bucharest", Always),
    ("EET", "Europe/Bucharest", Never),
    ("IST", "Asia/Calcutta", Never),
    ("JST", "Asia/Tokyo", Never),
    ("WEST", "Atlantic/Canary", Always),
    ("WET", "Atlantic/Canary", Never),
];

struct Reader<'a> {
    s: &'a [char],
    j: usize,
}

impl Reader<'_> {
    fn rest(&self) -> String {
        self.s[self.j..].iter().collect()
    }

    /// Matches one of `names` without regard to case; returns its index.
    fn name<'n>(&mut self, names: impl IntoIterator<Item = &'n str>) -> Option<usize> {
        self.named(names.into_iter().enumerate().map(|(i, n)| (n, i)))
    }

    /// Matches the longest of `names` that fits, without regard to case; returns its value.
    fn named<'n, T>(&mut self, names: impl IntoIterator<Item = (&'n str, T)>) -> Option<T> {
        let rest = &self.s[self.j..];
        let mut best: Option<(T, usize)> = None;
        for (name, value) in names {
            let mut len = 0;
            let fits = name.chars().all(|c| {
                len += 1;
                rest.get(len - 1).is_some_and(|t| same_letter(*t, c))
            });
            if fits && len > best.as_ref().map_or(0, |(_, l)| *l) {
                best = Some((value, len));
            }
        }
        let (value, len) = best?;
        self.j += len;
        Some(value)
    }

    /// Reads digits: exactly `width` of them if given, otherwise as many as there are.
    fn digits(&mut self, width: Option<usize>) -> Option<(i64, usize)> {
        let start = self.j;
        while self.j < self.s.len() && self.s[self.j].is_ascii_digit() && width.is_none_or(|w| self.j - start < w) {
            self.j += 1;
        }
        let n = self.j - start;
        if n == 0 || width.is_some_and(|w| n != w) {
            self.j = start;
            return None;
        }
        let s: String = self.s[start..self.j].iter().collect();
        Some((s.parse().ok()?, n))
    }

    fn signed_digits(&mut self, width: Option<usize>) -> Option<i64> {
        let neg = self.s.get(self.j) == Some(&'-');
        if neg {
            self.j += 1;
        }
        let (v, _) = self.digits(width)?;
        Some(if neg { -v } else { v })
    }

    /// An offset such as +05, +0530, +05:30, -8 or Z (if `z_allowed`).
    fn offset(&mut self, z_allowed: bool) -> Option<i32> {
        match self.s.get(self.j) {
            Some('Z') if z_allowed => {
                self.j += 1;
                Some(0)
            }
            Some(c @ ('+' | '-')) => {
                let sign = if *c == '-' { -1 } else { 1 };
                let start = self.j;
                self.j += 1;
                let (h, n) = self.digits(None).or_else(|| {
                    self.j = start;
                    None
                })?;
                let (h, m) = if n > 2 {
                    (h / 100, h % 100)
                } else if self.s.get(self.j) == Some(&':') {
                    self.j += 1;
                    let (m, _) = self.digits(Some(2))?;
                    (h, m)
                } else {
                    (h, 0)
                };
                Some(sign * (h * 60 + m) as i32)
            }
            _ => None,
        }
    }

    /// GMT or UTC with an optional offset, such as GMT-08:00.
    fn gmt(&mut self) -> Option<i32> {
        self.name(["GMT", "UTC", "UT"])?;
        let end = self.j;
        Some(self.offset(false).unwrap_or_else(|| {
            self.j = end;
            0
        }))
    }

    /// The time zone of a pattern letter that is repeated `n` times. Like ICU, all letters
    /// read offsets. If a name fits too, the longer text counts, as "Zurich" starts with 'Z'.
    fn zone(&mut self, letter: char, n: usize) -> Option<TimeZone> {
        let start = self.j;
        let offset = self.offset(letter != 'x').or_else(|| {
            self.j = start;
            self.gmt()
        });
        let end = self.j;
        self.j = start;
        let named = self.named_zone(letter, n);
        match offset {
            Some(o) if named.is_none() || end >= self.j => {
                self.j = end;
                Some(TimeZone::Offset(o))
            }
            _ => named,
        }
    }

    /// The ID, city or name of a time zone, as the pattern letter asks for.
    fn named_zone(&mut self, letter: char, n: usize) -> Option<TimeZone> {
        let (id, daylight) = match (letter, n) {
            ('V', 1) => {
                // ICU's ID of the unknown zone, which has offset 0.
                let unknown = ("unk", ("Etc/UTC", ByDate));
                self.named(ZONES.iter().map(|z| (z.0, (z.1, ByDate))).chain([unknown]))
            }
            ('V', 2) => return self.zone_id(),
            ('V', 3) => self.named(ZONES.iter().map(|z| (z.2, (z.1, ByDate)))),
            ('z' | 'v' | 'V', _) => {
                let specific = SPECIFIC_NAMES.iter().chain(ABBREVIATIONS).map(|(n, id, d)| (*n, (*id, *d)));
                let generic = GENERIC_NAMES.iter().map(|(n, id)| (*n, (*id, ByDate)));
                self.named(specific.chain(generic).chain(ZONES.iter().map(|z| (z.3, (z.1, ByDate)))))
            }
            _ => None,
        }?;
        TimeZone::iana(id, daylight)
    }

    /// The longest text that is an ID of the IANA database.
    fn zone_id(&mut self) -> Option<TimeZone> {
        const LONGEST: usize = "America/Argentina/ComodRivadavia".len();
        let is_id = |c: &&char| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '+' | '-');
        let text: String = self.s[self.j..].iter().take_while(is_id).take(LONGEST).collect();
        let (zone, len) = (1..=text.len()).rev().find_map(|n| Some((TimeZone::iana(&text[..n], ByDate)?, n)))?;
        self.j += len;
        Some(zone)
    }
}

fn range(what: &str, v: i64, lo: i64, hi: i64, strict: bool) -> Result<i64, String> {
    if strict && !(lo..=hi).contains(&v) {
        return Err(format!("the {what} {v} is outside the valid range ({lo} to {hi})"));
    }
    Ok(v)
}

fn read_fields(
    text: &str,
    tokens: &[Token],
    c: &TextCalendar,
    names: &names::Names,
    strict: bool,
) -> Result<Fields, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut r = Reader { s: &chars, j: 0 };
    let mut f = Fields::default();
    let unexpected = |r: &Reader<'_>, what: &str| {
        if r.j >= r.s.len() {
            format!("the text ended where the pattern expects {what}")
        } else {
            format!("expected {what} at '{}'", r.rest())
        }
    };
    for (i, t) in tokens.iter().enumerate() {
        let (letter, n) = match t {
            Token::Literal(l) => {
                let lc: Vec<char> = l.chars().collect();
                if r.s.get(r.j..r.j + lc.len()) != Some(lc.as_slice()) {
                    return Err(unexpected(&r, &format!("'{l}'")));
                }
                r.j += lc.len();
                continue;
            }
            Token::Field(c, n) => (*c, *n),
        };
        // ICU skips spaces and tabs before a field.
        while matches!(r.s.get(r.j), Some(' ' | '\t')) {
            r.j += 1;
        }
        // Numbers that directly precede another number have a fixed width.
        let abutting = matches!(tokens.get(i + 1), Some(Token::Field(c2, n2)) if is_numeric(*c2, *n2));
        let width = if abutting && is_numeric(letter, n) { Some(n) } else { None };
        let num = |r: &mut Reader<'_>, what: &str| r.digits(width).map(|(v, _)| v).ok_or_else(|| unexpected(r, what));
        match letter {
            'y' | 'Y' | 'u' => {
                let start = r.j;
                let v = if letter == 'u' { r.signed_digits(width) } else { r.digits(width).map(|(v, _)| v) };
                let v = v.ok_or_else(|| unexpected(&r, "a year"))?;
                let len = r.j - start;
                // Two-digit years fall in the century that starts at calendarCenturyStart.
                let y = if n == 2 && len == 2 {
                    let cs = c.century_start as i64;
                    if v < cs { 2000 + v } else { 1900 + v }
                } else {
                    v
                };
                f.year = Some(y);
            }
            'M' if n >= 3 => {
                let i = r.name(names.month_candidates()).ok_or_else(|| unexpected(&r, "a month name"))?;
                f.month = Some((i % 12) as i64 + 1);
            }
            'M' => f.month = Some(range("month", num(&mut r, "a month")?, 1, 12, strict)?),
            'd' => f.day = Some(range("day", num(&mut r, "a day")?, 1, 31, strict)?),
            'D' => f.day_of_year = Some(range("day of year", num(&mut r, "a day of the year")?, 1, 366, strict)?),
            'F' => {
                f.day_of_week_in_month = Some(range("day of week in month", num(&mut r, "a number")?, 1, 5, strict)?)
            }
            'w' => f.week_of_year = Some(range("week of year", num(&mut r, "a week")?, 1, 53, strict)?),
            'W' => f.week_of_month = Some(range("week of month", num(&mut r, "a week")?, 0, 6, strict)?),
            'E' | 'e' if letter == 'E' || n >= 3 => {
                let i = r.name(names.day_candidates()).ok_or_else(|| unexpected(&r, "a day name"))?;
                f.day_of_week = Some((i % 7) as i64 + 1);
            }
            'e' => f.local_day_of_week = Some(range("day of week", num(&mut r, "a day of the week")?, 1, 7, strict)?),
            'G' => {
                let i = r.name(["AD", "BC", "Anno Domini", "Before Christ"]).ok_or_else(|| unexpected(&r, "an era"))?;
                f.bc = i % 2 == 1;
            }
            'a' => {
                f.pm = Some(r.name(["AM", "PM"]).ok_or_else(|| unexpected(&r, "AM or PM"))? == 1);
                f.half_day_last = true;
            }
            'H' => {
                f.hour = Some(range("hour", num(&mut r, "an hour")?, 0, 23, strict)?);
                f.half_day_last = false;
            }
            'k' => {
                f.hour = Some(range("hour", num(&mut r, "an hour")?, 0, 24, strict)? % 24);
                f.half_day_last = false;
            }
            'h' => {
                let h = range("hour", num(&mut r, "an hour")?, 0, 12, strict)?;
                f.half_day_hour = Some(if h == 12 { 0 } else { h });
                f.half_day_last = true;
            }
            'K' => {
                f.half_day_hour = Some(range("hour", num(&mut r, "an hour")?, 0, 11, strict)?);
                f.half_day_last = true;
            }
            'm' => f.minute = Some(range("minute", num(&mut r, "a minute")?, 0, 59, strict)?),
            's' => f.second = Some(range("second", num(&mut r, "a second")?, 0, 59, strict)?),
            'S' => {
                // n == 0: an optional '.' and fraction, as in the XML Schema forms.
                if n == 0 {
                    if r.s.get(r.j) != Some(&'.') {
                        continue;
                    }
                    r.j += 1;
                }
                let start = r.j;
                r.digits(width).ok_or_else(|| unexpected(&r, "fractional seconds"))?;
                let digits: String = r.s[start..r.j].iter().collect();
                let nine: String = digits.chars().chain(std::iter::repeat('0')).take(9).collect();
                f.nanos = Some(nine.parse().expect("digits"));
            }
            'X' | 'x' | 'Z' | 'O' | 'z' | 'v' | 'V' => {
                let z = if n == 0 {
                    // The XML Schema forms: Z or an offset, which may be missing.
                    if r.j == r.s.len() {
                        continue;
                    }
                    let negative_zero = r.s[r.j..].iter().collect::<String>().starts_with("-00:00");
                    if letter == 'x' && negative_zero {
                        return Err("the time zone offset -00:00 is not allowed".into());
                    }
                    // The implicit pattern of xs:time ends with a zone (spec 13.11, 'HH:mm:ssZ'),
                    // and like ICU's lenient parsing, lax checking also reads GMT and UTC there.
                    match r.offset(true) {
                        None if !strict && letter == 'X' => r.gmt(),
                        z => z,
                    }
                    .map(TimeZone::Offset)
                } else {
                    r.zone(letter, n)
                };
                let z = z.ok_or_else(|| unexpected(&r, "a time zone"))?;
                f.tz = Some(z);
            }
            other => return Err(format!("the pattern letter '{other}' is not supported yet")),
        }
    }
    if r.j != r.s.len() {
        return Err(format!("unexpected text '{}' after the end of the pattern", r.rest()));
    }
    Ok(f)
}

/// 1 for Sunday to 7 for Saturday.
fn weekday(days: i64) -> i64 {
    // 1970-01-01 was a Thursday.
    (days + 4).rem_euclid(7) + 1
}

/// Combines the fields into a date and time. In lax mode values out of range carry over
/// into the next larger field; in strict mode they are errors.
fn resolve(f: &Fields, c: &TextCalendar, prim: PrimType, strict: bool) -> Result<Calendar, String> {
    let mut year = f.year.unwrap_or(1970);
    if f.bc {
        year = 1 - year;
    }
    let month0 = f.month.unwrap_or(1) - 1;
    let year = year + month0.div_euclid(12);
    let month = month0.rem_euclid(12) as u32 + 1;
    let first_of_month = days_from_civil(year, month, 1);
    let first_dow = c.first_day_of_week as i64;
    // The wanted day of the week, counted from the first day of the week (0 to 6).
    let local_dow = match (f.day_of_week, f.local_day_of_week) {
        (Some(d), _) => (d - first_dow).rem_euclid(7),
        (None, Some(l)) => (l - 1).rem_euclid(7),
        (None, None) => 0,
    };
    // ICU's rule for weeks: the first week of a month or year is the first one with at
    // least calendarDaysInFirstWeek days in it.
    let in_week = |start: i64, week: i64| {
        let first = (weekday(start) - first_dow).rem_euclid(7);
        let mut date = 1 - first + local_dow;
        if 7 - first < c.days_in_first_week as i64 {
            date += 7;
        }
        start + date - 1 + 7 * (week - 1)
    };
    let has_weekday = f.day_of_week.is_some() || f.local_day_of_week.is_some();
    let days = if let Some(d) = f.day {
        let dim = days_in_month(year, month as u8) as i64;
        if strict && d > dim {
            return Err(format!("the day {d} is outside the valid range (1 to {dim}) for {year:04}-{month:02}"));
        }
        first_of_month + d - 1
    } else if let Some(d) = f.day_of_year {
        let jan1 = days_from_civil(year, 1, 1);
        let len = days_from_civil(year + 1, 1, 1) - jan1;
        if strict && d > len {
            return Err(format!("the day of year {d} is outside the valid range (1 to {len}) for {year}"));
        }
        jan1 + d - 1
    } else if let Some(w) = f.week_of_month {
        in_week(first_of_month, w)
    } else if let Some(w) = f.week_of_year {
        in_week(days_from_civil(year, 1, 1), w)
    } else if f.day_of_week_in_month.is_some() || has_weekday {
        let first = (weekday(first_of_month) - first_dow).rem_euclid(7);
        let mut date = 1 - first + local_dow;
        if date < 1 {
            date += 7;
        }
        first_of_month + date - 1 + 7 * (f.day_of_week_in_month.unwrap_or(1) - 1)
    } else {
        first_of_month
    };
    let hour = if f.half_day_last {
        f.half_day_hour.unwrap_or(0) + if f.pm == Some(true) { 12 } else { 0 }
    } else {
        f.hour.unwrap_or(0)
    };
    let secs = hour * 3600 + f.minute.unwrap_or(0) * 60 + f.second.unwrap_or(0);
    let days = if prim == PrimType::Time { days } else { days + secs.div_euclid(86_400) };
    let secs = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    Ok(Calendar {
        year: y,
        month: m,
        day: d,
        hour: (secs / 3600) as u8,
        minute: (secs / 60 % 60) as u8,
        second: (secs % 60) as u8,
        nanos: f.nanos.unwrap_or(0),
        tz_minutes: None,
    })
}

/// Gives a local time the offset that a time zone has at that time. A time that the clocks
/// skipped is an error in strict mode. In lax mode it moves forward, as in ICU.
fn in_zone(local: Calendar, zone: &TimeZone, prim: PrimType, strict: bool) -> Result<Calendar, String> {
    let offset = zone.offset_at(&local);
    let cal = if offset.skipped == 0 || prim == PrimType::Date {
        local
    } else if strict {
        let time = format!("{:02}:{:02}", local.hour, local.minute);
        return Err(format!("the time {time} does not exist on this day, because the clocks were set forward"));
    } else {
        local.plus_seconds(offset.skipped as i64 * 60, 0)
    };
    Ok(Calendar { tz_minutes: Some(offset.minutes), ..cal })
}

/// Formats a calendar value as text (unparsing), the inverse of [`parse`].
pub fn format(v: &Value, prim: PrimType, c: &TextCalendar, language: &str) -> Result<String, String> {
    let names = names::names(language);
    let cal = match v {
        Value::Date(c) | Value::Time(c) | Value::DateTime(c) => c.clone(),
        other => return Err(format!("Cannot format {} as {prim}", other.prim_type())),
    };
    let implicit =
        c.pattern_kind == CalendarPatternKind::Implicit || c.tokens.iter().any(|t| matches!(t, Token::Field('I', _)));
    if implicit {
        // The inverse of the parse, which gives a value without a time zone the zone of
        // dfdl:calendarTimeZone.
        let default = c.time_zone.as_ref().map(|z| z.offset_at(&cal).minutes);
        if cal.tz_minutes.is_some() && cal.tz_minutes == default {
            let local = Calendar { tz_minutes: None, ..cal };
            let v = match v {
                Value::Date(_) => Value::Date(local),
                Value::Time(_) => Value::Time(local),
                _ => Value::DateTime(local),
            };
            return Ok(v.to_canonical_string());
        }
        return Ok(v.to_canonical_string());
    }
    let days = days_from_civil(cal.year, cal.month as u32, cal.day as u32);
    let mut out = String::new();
    let num = |out: &mut String, n: i64, width: usize| out.push_str(&format!("{n:0width$}"));
    for t in &c.tokens {
        match t {
            Token::Literal(s) => out.push_str(s),
            Token::Field(letter, n) => {
                let n = *n;
                match letter {
                    'G' => out.push_str(if cal.year > 0 { "AD" } else { "BC" }),
                    // 'y' is the year of the era: year 0 is 1 BC.
                    'y' if cal.year <= 0 => num(&mut out, 1 - cal.year, n),
                    'y' | 'u' | 'Y' if n == 2 => num(&mut out, cal.year.rem_euclid(100), 2),
                    'y' | 'u' | 'Y' => num(&mut out, cal.year, n),
                    'M' | 'L' if n >= 4 => out.push_str(names.months[cal.month as usize - 1]),
                    'M' | 'L' if n == 3 => out.push_str(names.months_short[cal.month as usize - 1]),
                    'M' | 'L' => num(&mut out, cal.month as i64, n),
                    'd' => num(&mut out, cal.day as i64, n),
                    'D' => num(&mut out, days - days_from_civil(cal.year, 1, 1) + 1, n),
                    'F' => num(&mut out, (cal.day as i64 - 1) / 7 + 1, n),
                    'W' => num(&mut out, week(c, days_from_civil(cal.year, cal.month as u32, 1), days), n),
                    'w' => num(&mut out, week_of_year(c, cal.year, days), n),
                    'E' if n >= 4 => out.push_str(names.days[weekday(days) as usize - 1]),
                    'E' => out.push_str(names.days_short[weekday(days) as usize - 1]),
                    'e' => {
                        let local = (weekday(days) - c.first_day_of_week as i64).rem_euclid(7) + 1;
                        num(&mut out, local, n)
                    }
                    'H' => num(&mut out, cal.hour as i64, n),
                    'k' => num(&mut out, if cal.hour == 0 { 24 } else { cal.hour as i64 }, n),
                    'K' => num(&mut out, (cal.hour % 12) as i64, n),
                    'h' => num(&mut out, if cal.hour % 12 == 0 { 12 } else { (cal.hour % 12) as i64 }, n),
                    'a' => out.push_str(if cal.hour < 12 { "AM" } else { "PM" }),
                    'm' => num(&mut out, cal.minute as i64, n),
                    's' => num(&mut out, cal.second as i64, n),
                    'S' => {
                        let digits = format!("{:09}", cal.nanos);
                        let mut s: String = digits.chars().take(n).collect();
                        while s.len() < n {
                            s.push('0');
                        }
                        out.push_str(&s);
                    }
                    'z' | 'Z' | 'O' | 'v' | 'V' | 'x' | 'X' => out.push_str(&zone(&cal, *letter, n)),
                    other => return Err(format!("Pattern letter '{other}' is not supported when unparsing")),
                }
            }
        }
    }
    Ok(out)
}

/// The first day of week 1 of a month or year that starts on day `start`: the first week
/// with at least calendarDaysInFirstWeek days in it, as in ICU.
fn week_one(c: &TextCalendar, start: i64) -> i64 {
    let first = (weekday(start) - c.first_day_of_week as i64).rem_euclid(7);
    if 7 - first < c.days_in_first_week as i64 { start - first + 7 } else { start - first }
}

/// The week of a month or year that starts on day `start` (pattern letter 'W'); 0 before
/// week 1.
fn week(c: &TextCalendar, start: i64, days: i64) -> i64 {
    (days - week_one(c, start)).div_euclid(7) + 1
}

/// The week of the year (pattern letter 'w'). Days before week 1 belong to the last week
/// of the year before, and days from week 1 of the next year to that week.
fn week_of_year(c: &TextCalendar, year: i64, days: i64) -> i64 {
    if days >= week_one(c, days_from_civil(year + 1, 1, 1)) {
        return 1;
    }
    let w = week(c, days_from_civil(year, 1, 1), days);
    if w >= 1 { w } else { week(c, days_from_civil(year - 1, 1, 1), days) }
}

/// The text of a time zone field.
fn zone(cal: &Calendar, letter: char, n: usize) -> String {
    let m = cal.tz_minutes.unwrap_or(0);
    let sign = if m < 0 { '-' } else { '+' };
    let (h, mm) = (m.abs() / 60, m.abs() % 60);
    // ICU's localized GMT formats, as in "GMT-5" and "GMT-05:00".
    let short_gmt = || match (m, mm) {
        (0, _) => "GMT".to_string(),
        (_, 0) => format!("GMT{sign}{h}"),
        _ => format!("GMT{sign}{h}:{mm:02}"),
    };
    let long_gmt = || if m == 0 { "GMT".to_string() } else { format!("GMT{sign}{h:02}:{mm:02}") };
    let iso = |colon: bool, short: bool| match (short && mm == 0, colon) {
        (true, _) => format!("{sign}{h:02}"),
        (false, true) => format!("{sign}{h:02}:{mm:02}"),
        (false, false) => format!("{sign}{h:02}{mm:02}"),
    };
    match (letter, n) {
        ('X', _) if m == 0 => "Z".to_string(),
        ('z' | 'O' | 'v', 4) | ('V', 2 | 4) | ('Z', 4) => long_gmt(),
        ('z' | 'O' | 'v', _) => short_gmt(),
        // The short time zone ID: values carry only an offset.
        ('V', 1) => if m == 0 { "gmt" } else { "unk" }.to_string(),
        ('V', _) => "Unknown City".to_string(),
        ('Z', 5) => {
            if m == 0 {
                "Z".to_string()
            } else {
                iso(true, false)
            }
        }
        ('Z', _) => iso(false, false),
        ('x' | 'X', 1) => iso(false, true),
        ('x' | 'X', 2 | 4) => iso(false, false),
        _ => iso(true, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dfdl_ir::calendar_pattern;

    fn cal(pattern: &str, check: CheckPolicy) -> TextCalendar {
        TextCalendar {
            pattern_kind: if pattern.is_empty() {
                CalendarPatternKind::Implicit
            } else {
                CalendarPatternKind::Explicit
            },
            pattern: pattern.into(),
            tokens: if pattern.is_empty() {
                vec![]
            } else {
                calendar_pattern::parse(pattern, calendar_pattern::Kind::DateTime, "", false).unwrap()
            },
            check,
            time_zone: None,
            first_day_of_week: 1,
            days_in_first_week: 1,
            century_start: 53,
            language: dfdl_ir::Prop::Const("en".into()),
        }
    }

    fn date(pattern: &str, text: &str) -> Result<String, String> {
        parse(text, PrimType::Date, &cal(pattern, CheckPolicy::Strict), "en").map(|v| v.to_canonical_string())
    }

    #[test]
    fn explicit_patterns() {
        assert_eq!(
            date("'Today is the 'dd'th day of 'MMMM', year 'yyyy", "Today is the 25th day of January, year 2013")
                .unwrap(),
            "2013-01-25"
        );
        assert_eq!(date("EEEE, MMM d, ''yy", "Wednesday, July 10, '96").unwrap(), "1996-07-10");
        assert_eq!(date("D yyyy", "100 2012").unwrap(), "2012-04-09");
        assert_eq!(date("F MM yyyy", "2 02 2013").unwrap(), "2013-02-10");
        assert_eq!(date("MMddyy", "081748").unwrap(), "2048-08-17");
        assert!(date("yyyy-MM-dd", "2013-02-30").unwrap_err().contains("valid range"));
    }

    #[test]
    fn calendar_languages() {
        let c = cal("EEEE d MMMM yyyy", CheckPolicy::Strict);
        let v = parse("Freitag 1 März 2013", PrimType::Date, &c, "de-1996").unwrap();
        assert_eq!(v.to_canonical_string(), "2013-03-01");
        // Names are read without regard to case, and in their short forms too.
        let v = parse("Lunes 4 Nov 2013", PrimType::Date, &c, "es_MX").unwrap();
        assert_eq!(v.to_canonical_string(), "2013-11-04");
        // Russian month names in a date are inflected. The names on their own are read too.
        assert_eq!(format(&v, PrimType::Date, &c, "ru-RU").unwrap(), "понедельник 4 ноября 2013");
        let v = parse("понедельник 4 ноябрь 2013", PrimType::Date, &c, "ru").unwrap();
        assert_eq!(v.to_canonical_string(), "2013-11-04");
        // Other languages use the English names.
        assert_eq!(format(&v, PrimType::Date, &c, "xx").unwrap(), "Monday 4 November 2013");
    }

    #[test]
    fn implicit_and_lax() {
        let lax = cal("", CheckPolicy::Lax);
        let v = parse("2000-12-45", PrimType::Date, &lax, "en").unwrap();
        assert_eq!(v.to_canonical_string(), "2001-01-14");
        let v = parse("28:62:90+00:00", PrimType::Time, &lax, "en").unwrap();
        assert_eq!(v.to_canonical_string(), "05:03:30Z");
        let strict = cal("", CheckPolicy::Strict);
        assert!(parse("13:99:50-0800", PrimType::Time, &strict, "en").unwrap_err().contains("valid range"));
        let v = parse("2013-01-31T23:12:30.5Z", PrimType::DateTime, &strict, "en").unwrap();
        assert_eq!(v.to_canonical_string(), "2013-01-31T23:12:30.5Z");
    }

    /// Reads a time zone after the local time `at`.
    fn zoned(at: &str, field: &str, zone: &str, check: CheckPolicy) -> Result<String, String> {
        let c = cal(&format!("yyyy-MM-dd HH:mm {field}"), check);
        parse(&format!("{at} {zone}"), PrimType::DateTime, &c, "en").map(|v| v.to_canonical_string())
    }

    #[test]
    fn time_zone_examples_of_the_spec() {
        for (field, zone, winter, summer) in [
            ("z", "PDT", "-07:00", "-07:00"),
            ("zzzz", "Pacific Daylight Time", "-07:00", "-07:00"),
            ("zzzz", "Pacific Standard Time", "-08:00", "-08:00"),
            ("v", "PT", "-08:00", "-07:00"),
            ("vvvv", "Pacific Time", "-08:00", "-07:00"),
            ("V", "uslax", "-08:00", "-07:00"),
            ("VV", "America/Los_Angeles", "-08:00", "-07:00"),
            ("VVV", "Los Angeles", "-08:00", "-07:00"),
            ("VVVV", "Los Angeles Time", "-08:00", "-07:00"),
        ] {
            for (month, offset) in [("01", winter), ("07", summer)] {
                let expected = format!("2026-{month}-01T08:43:00{offset}");
                let read = zoned(&format!("2026-{month}-01 08:43"), field, zone, CheckPolicy::Strict);
                assert_eq!(read, Ok(expected), "{field} {zone}");
            }
        }
        let time = |field: &str, zone: &str| {
            let c = cal(&format!("HH:mm {field}"), CheckPolicy::Strict);
            parse(&format!("08:43 {zone}"), PrimType::Time, &c, "en").unwrap().to_canonical_string()
        };
        assert_eq!(time("V", "uslax"), "08:43:00-08:00", "a time has the date 1970-01-01");
        assert_eq!(time("zzzz", "British Summer Time"), "08:43:00+01:00");
    }

    #[test]
    fn time_zone_with_the_longest_name_counts() {
        let summer = |field: &str, zone: &str| zoned("2026-07-01 08:43", field, zone, CheckPolicy::Strict);
        assert_eq!(summer("VVV", "Zurich").unwrap(), "2026-07-01T08:43:00+02:00", "not 'Z'");
        assert_eq!(summer("VV", "GMT-08:00").unwrap(), "2026-07-01T08:43:00-08:00", "not the ID 'GMT-0'");
        assert_eq!(summer("VV", "GMT0").unwrap(), "2026-07-01T08:43:00Z");
        assert_eq!(summer("VV", "europe/warsaw").unwrap(), "2026-07-01T08:43:00+02:00");
        assert!(summer("VV", "Europe/Atlantis").unwrap_err().contains("expected a time zone at 'Europe/Atlantis'"));
        assert!(summer("VV", "Warsaw").is_err());
    }

    #[test]
    fn times_that_the_clocks_skip() {
        let gap = |check| zoned("2026-03-08 02:30", "VV", "America/New_York", check);
        assert_eq!(gap(CheckPolicy::Lax).unwrap(), "2026-03-08T03:30:00-04:00");
        assert!(gap(CheckPolicy::Strict).unwrap_err().contains("the time 02:30 does not exist on this day"));
        // A date has no time that could be skipped, although this day began at 01:00.
        let c = cal("yyyy-MM-dd VV", CheckPolicy::Strict);
        let v = parse("2018-11-04 America/Sao_Paulo", PrimType::Date, &c, "en").unwrap();
        assert_eq!(v.to_canonical_string(), "2018-11-04-02:00");
    }

    #[test]
    fn time_zone_tables() {
        let ids = ZONES.iter().map(|z| z.1).chain(GENERIC_NAMES.iter().map(|n| n.1));
        let ids = ids.chain(SPECIFIC_NAMES.iter().chain(ABBREVIATIONS).map(|n| n.1));
        let unknown: Vec<_> = ids.filter(|id| TimeZone::iana(id, ByDate).is_none()).collect();
        assert_eq!(unknown, Vec::<&str>::new());
        let names = SPECIFIC_NAMES.iter().chain(ABBREVIATIONS).map(|n| n.0);
        let mut names: Vec<_> = names.chain(GENERIC_NAMES.iter().map(|n| n.0)).collect();
        names.extend(ZONES.iter().map(|z| z.3).filter(|n| !n.is_empty()));
        names.sort();
        let count = names.len();
        names.dedup();
        assert_eq!(names.len(), count, "a name has two meanings");
    }
}
