//! The native half of `builtins-js/temporal.js`: time zones, calendars, and the parsing of date strings.

use crate::time_data::{
    CHINESE, DANGI, PERSIAN_EPOCH, PERSIAN_EXCEPTIONS, UMALQURA, UMALQURA_START, ZONE_DATA, ZONE_NAMES,
};

// --- Days ---

/// Days since 1970 of a proleptic Gregorian date. The day may be outside its month.
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, doy - (153 * mp + 2) / 5 + 1)
}

fn is_leap(y: i64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        2 => 28 + i64::from(is_leap(y)),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

// --- Time zones ---

struct Rule {
    month: i64,
    week: i64,
    weekday: i64,
    seconds: i64,
    offset: i64,
}

impl Rule {
    /// The transition of a year in seconds since 1970, in the local time before it
    fn local(&self, year: i64) -> i64 {
        let first = days_from_civil(year, self.month, 1);
        // 1970-01-01 was a Thursday
        let mut day = first + (self.weekday - (first + 4)).rem_euclid(7) + (self.week - 1) * 7;
        while day >= first + days_in_month(year, self.month) {
            day -= 7;
        }
        day * 86_400 + self.seconds
    }
}

struct Zone {
    first: i64,
    /// `(epoch seconds, offset from then on)`
    transitions: Vec<(i64, i64)>,
    /// What repeats every year after the transitions
    rule: Vec<Rule>,
}

impl Zone {
    fn read(at: usize) -> Zone {
        let mut data = &ZONE_DATA[at..];
        let mut byte = || {
            let b = data[0];
            data = &data[1..];
            b
        };
        let mut varint = || {
            let (mut n, mut shift) = (0u64, 0);
            loop {
                let b = byte();
                n |= u64::from(b & 127) << shift;
                shift += 7;
                if b < 128 {
                    return n as i64;
                }
            }
        };
        let signed = |n: i64| if n & 1 == 1 { -(n + 1) / 2 } else { n / 2 };
        let count = varint();
        let offsets: Vec<i64> = (0..count).map(|_| signed(varint())).collect();
        let rule = if varint() == 1 {
            // The first three numbers are below 128, so they are bytes and varints at the same time
            (0..2)
                .map(|_| Rule {
                    month: varint(),
                    week: varint(),
                    weekday: varint(),
                    seconds: signed(varint()),
                    offset: offsets[varint() as usize],
                })
                .collect()
        } else {
            Vec::new()
        };
        let mut transitions = Vec::with_capacity(varint() as usize);
        let mut last = 0;
        for i in 0..transitions.capacity() {
            if i == 0 {
                last = signed(varint());
                transitions.push((last, offsets[varint() as usize]));
                continue;
            }
            let n = varint();
            let delta = (n >> 1) / count;
            last += if n & 1 == 0 { delta * 900 } else { delta };
            transitions.push((last, offsets[((n >> 1) % count) as usize]));
        }
        Zone { first: offsets[0], transitions, rule }
    }

    /// The transitions that the rule makes around a year, and the offset before each
    fn repeated(&self, year: i64) -> Vec<(i64, i64)> {
        let last = self.transitions.last().map_or(i64::MIN, |t| t.0);
        let mut list = Vec::new();
        for y in year - 1..=year + 1 {
            for (i, rule) in self.rule.iter().enumerate() {
                let at = rule.local(y) - self.rule[1 - i].offset;
                if at > last {
                    list.push((at, rule.offset));
                }
            }
        }
        list
    }

    fn offset(&self, epoch: i64) -> i64 {
        if !self.rule.is_empty() && self.transitions.last().map_or(true, |t| epoch > t.0) {
            let year = civil_from_days(epoch.div_euclid(86_400)).0;
            if let Some(t) = self.repeated(year).iter().rev().find(|t| t.0 <= epoch) {
                return t.1;
            }
        }
        let i = self.transitions.partition_point(|t| t.0 <= epoch);
        if i == 0 { self.first } else { self.transitions[i - 1].1 }
    }

    /// The first transition after `epoch`
    fn next(&self, epoch: i64) -> Option<i64> {
        let i = self.transitions.partition_point(|t| t.0 <= epoch);
        if let Some(t) = self.transitions.get(i) {
            return Some(t.0);
        }
        let from = self.transitions.last().map_or(epoch, |t| epoch.max(t.0));
        self.repeated(civil_from_days(from.div_euclid(86_400)).0).iter().find(|t| t.0 > epoch).map(|t| t.0)
    }

    /// The last transition before `epoch`
    fn previous(&self, epoch: i64) -> Option<i64> {
        if let Some(t) = self.repeated(civil_from_days(epoch.div_euclid(86_400)).0).iter().rev().find(|t| t.0 < epoch) {
            return Some(t.0);
        }
        let i = self.transitions.partition_point(|t| t.0 < epoch);
        i.checked_sub(1).map(|i| self.transitions[i].0)
    }
}

/// The zones that were used last
#[derive(Default)]
pub struct ZoneCache(Vec<(u32, Zone)>);

impl ZoneCache {
    fn with<R>(&mut self, index: usize, run: impl FnOnce(&Zone) -> R) -> Option<R> {
        let place = ZONE_NAMES.get(index)?.2;
        let at = self.0.iter().position(|z| z.0 == place).unwrap_or_else(|| {
            if self.0.len() >= 8 {
                self.0.remove(0);
            }
            self.0.push((place, Zone::read(place as usize)));
            self.0.len() - 1
        });
        Some(run(&self.0[at].1))
    }

    /// Seconds east of UTC
    pub fn offset(&mut self, index: usize, epoch: i64) -> Option<i64> {
        self.with(index, |zone| zone.offset(epoch))
    }

    /// Seconds east of UTC at a local time. In a gap, and when a time repeats, the offset before the change counts.
    pub fn local_offset(&mut self, index: usize, local: i64) -> Option<i64> {
        self.with(index, |zone| {
            let (before, after) = (zone.offset(local - 86_400), zone.offset(local + 86_400));
            if zone.offset(local - before) != before && zone.offset(local - after) == after { after } else { before }
        })
    }

    pub fn transition(&mut self, index: usize, epoch: i64, forward: bool) -> Option<i64> {
        self.with(index, |zone| if forward { zone.next(epoch) } else { zone.previous(epoch) })?
    }
}

/// The index of a zone name in any case
pub fn find_zone(name: &str) -> Option<usize> {
    let lower = name.to_ascii_lowercase();
    ZONE_NAMES.binary_search_by(|z| z.0.bytes().map(|b| b.to_ascii_lowercase()).cmp(lower.bytes())).ok()
}

// --- Calendars ---

/// The calendars with their own years and months. The others are the ISO calendar with other year numbers.
#[derive(Clone, Copy, PartialEq)]
pub enum Calendar {
    Iso,
    Coptic,
    Ethiopic,
    Indian,
    IslamicCivil,
    IslamicTabular,
    UmmAlQura,
    Persian,
    Hebrew,
    Chinese,
    Dangi,
}

impl Calendar {
    pub fn from_index(i: i32) -> Option<Calendar> {
        use Calendar::*;
        [Iso, Coptic, Ethiopic, Indian, IslamicCivil, IslamicTabular, UmmAlQura, Persian, Hebrew, Chinese, Dangi].get(i as usize).copied()
    }

    /// Average length of a year in 10000ths of a day
    fn average(self) -> i64 {
        match self {
            Calendar::Coptic | Calendar::Ethiopic => 3_652_500,
            Calendar::IslamicCivil | Calendar::IslamicTabular | Calendar::UmmAlQura => 3_543_667,
            _ => 3_652_425,
        }
    }
}

pub struct CalendarYear {
    /// Days from 1970 to the new year
    pub start: i64,
    pub lengths: Vec<i64>,
    /// The position of the leap month, or 0
    pub leap: i64,
}

impl CalendarYear {
    pub fn days(&self) -> i64 {
        self.lengths.iter().sum()
    }
}

fn hebrew_new_year(year: i64) -> i64 {
    let months = (235 * year - 234).div_euclid(19);
    let parts = 12_084 + 13_753 * months;
    let mut day = 29 * months + parts.div_euclid(25_920);
    if (3 * (day + 1)).rem_euclid(7) < 3 {
        day += 1;
    }
    day
}

fn hebrew_start(year: i64) -> i64 {
    let [before, this, after] = [year - 1, year, year + 1].map(hebrew_new_year);
    let correction = if after - this == 356 { 2 } else { i64::from(this - before == 382) };
    // Tishri 1 of year 1 is 3761-10-07 BCE of the Julian calendar
    this + correction - 2_092_590
}

/// Years that the tables of the lunisolar calendars don't cover: months of average length, and seven leap months in
/// 19 years. No one can predict them exactly.
fn average_lunisolar(year: i64) -> CalendarYear {
    const MONTH: i64 = 29_530_588; // millionths of a day
    // `phase` makes the leap years next to the tables the real ones: 1898, 1895, 1892 and 2101, 2104, 2107
    let (first_year, first_day, phase) =
        if year < 1900 { (1900, days_from_civil(1900, 1, 31), 12) } else { (2101, days_from_civil(2101, 1, 29), 13) };
    let month_of = |year: i64| (235 * (year - first_year) + phase).div_euclid(19);
    let day_of = |month: i64| first_day + (month * MONTH).div_euclid(1_000_000);
    let (from, to) = (month_of(year), month_of(year + 1));
    CalendarYear {
        start: day_of(from),
        lengths: (from..to).map(|m| day_of(m + 1) - day_of(m)).collect(),
        leap: if to - from == 13 { 7 } else { 0 },
    }
}

pub fn calendar_year(calendar: Calendar, year: i64) -> CalendarYear {
    let plain = |start, lengths| CalendarYear { start, lengths, leap: 0 };
    let thirteen = |epoch: i64| {
        let mut lengths = vec![30; 13];
        lengths[12] = 5 + i64::from(year.rem_euclid(4) == 3);
        plain(epoch + 365 * (year - 1) + year.div_euclid(4), lengths)
    };
    let islamic = |epoch: i64| {
        let mut lengths: Vec<i64> = (0..12).map(|m| 30 - m % 2).collect();
        lengths[11] += i64::from((14 + 11 * year).rem_euclid(30) < 11);
        plain(epoch + (year - 1) * 354 + (3 + 11 * year).div_euclid(30), lengths)
    };
    match calendar {
        Calendar::Iso => plain(days_from_civil(year, 1, 1), (1..=12).map(|m| days_in_month(year, m)).collect()),
        Calendar::Coptic => thirteen(-615_558),
        Calendar::Ethiopic => thirteen(-716_367),
        Calendar::Indian => {
            let leap = is_leap(year + 78);
            let mut lengths = vec![30; 12];
            lengths[1..6].fill(31);
            lengths[0] += i64::from(leap);
            plain(days_from_civil(year + 78, 3, 22 - i64::from(leap)), lengths)
        }
        Calendar::IslamicCivil => islamic(-492_148),
        Calendar::IslamicTabular => islamic(-492_149),
        Calendar::UmmAlQura => {
            let Some(i) = usize::try_from(year - 1300).ok().filter(|&i| i < UMALQURA.len()) else { return islamic(-492_148) };
            let length = |bits: u16| 348 + i64::from(bits.count_ones());
            let start = UMALQURA_START + UMALQURA[..i].iter().map(|&bits| length(bits)).sum::<i64>();
            plain(start, (0..12).map(|m| 29 + i64::from(UMALQURA[i] >> m & 1)).collect())
        }
        Calendar::Persian => {
            let start = |year: i64| {
                let early = u16::try_from(year).map_or(false, |y| PERSIAN_EXCEPTIONS.binary_search(&y).is_ok());
                PERSIAN_EPOCH + 365 * (year - 1) + (8 * year + 21).div_euclid(33) - i64::from(early)
            };
            let mut lengths = vec![31; 12];
            lengths[6..].fill(30);
            lengths[11] = start(year + 1) - start(year) - 336;
            plain(start(year), lengths)
        }
        Calendar::Hebrew => {
            let start = hebrew_start(year);
            let days = hebrew_start(year + 1) - start;
            let leap = days > 360;
            // Heshvan and Kislev make the year deficient, regular or complete
            let extra = days % 10 - 3;
            let mut lengths = vec![30, 29 + i64::from(extra == 2), 29 + i64::from(extra >= 1), 29, 30];
            if leap {
                lengths.push(30);
            }
            lengths.extend([29, 30, 29, 30, 29, 30, 29]);
            CalendarYear { start, lengths, leap: if leap { 6 } else { 0 } }
        }
        Calendar::Chinese | Calendar::Dangi => {
            let table = if calendar == Calendar::Chinese { CHINESE } else { DANGI };
            let Some(&bits) = usize::try_from(year - 1900).ok().and_then(|i| table.get(i)) else { return average_lunisolar(year) };
            let leap = i64::from(bits >> 13 & 15);
            CalendarYear {
                start: days_from_civil(year, 1, 19) + i64::from(bits >> 17),
                lengths: (0..if leap > 0 { 13 } else { 12 }).map(|m| 29 + i64::from(bits >> m & 1)).collect(),
                leap,
            }
        }
    }
}

/// `(year number, year, month, day)`
pub fn calendar_date(calendar: Calendar, days: i64) -> (i64, CalendarYear, i64, i64) {
    if calendar == Calendar::Iso {
        let (y, m, d) = civil_from_days(days);
        return (y, calendar_year(calendar, y), m, d);
    }
    let known = calendar_year(calendar, 2000).start;
    let mut number = 2000 + ((days - known) * 10_000).div_euclid(calendar.average());
    let mut year = calendar_year(calendar, number);
    while year.start > days {
        number -= 1;
        year = calendar_year(calendar, number);
    }
    loop {
        let next = calendar_year(calendar, number + 1);
        if next.start > days {
            break;
        }
        number += 1;
        year = next;
    }
    let mut day = days - year.start;
    let mut month = 0;
    while month + 1 < year.lengths.len() && day >= year.lengths[month] {
        day -= year.lengths[month];
        month += 1;
    }
    (number, year, month as i64 + 1, day + 1)
}

// --- Strings ---

/// Which strings `parse_date_time` accepts
pub const DATE_TIME: u32 = 1;
pub const ZONED: u32 = 2;
pub const INSTANT: u32 = 4;
pub const TIME: u32 = 8;
pub const MONTH_DAY: u32 = 16;
pub const YEAR_MONTH: u32 = 32;

#[derive(Default, Clone)]
pub struct Parsed {
    pub year: Option<i64>,
    pub month: i64,
    pub day: i64,
    /// Hour to nanosecond
    pub time: Option<[i64; 6]>,
    pub z: bool,
    pub offset: Option<String>,
    pub zone: Option<String>,
    pub calendar: Option<String>,
}

struct Reader<'a> {
    text: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn peek(&self) -> u8 {
        self.text.get(self.at).copied().unwrap_or(0)
    }

    fn eat(&mut self, b: u8) -> bool {
        let found = self.peek() == b && self.at < self.text.len();
        self.at += usize::from(found);
        found
    }

    fn digits(&mut self, n: usize) -> Option<i64> {
        let part = self.text.get(self.at..self.at + n)?;
        if !part.iter().all(u8::is_ascii_digit) {
            return None;
        }
        self.at += n;
        Some(part.iter().fold(0, |sum, b| sum * 10 + i64::from(b - b'0')))
    }

    fn number(&mut self, n: usize, min: i64, max: i64) -> Option<i64> {
        self.digits(n).filter(|v| (min..=max).contains(v))
    }

    fn done(&self) -> bool {
        self.at == self.text.len()
    }

    fn year(&mut self) -> Option<i64> {
        let sign = self.peek();
        if sign != b'+' && sign != b'-' {
            return self.digits(4);
        }
        self.at += 1;
        let n = self.digits(6)?;
        match (sign, n) {
            (b'-', 0) => None,
            (b'-', _) => Some(-n),
            _ => Some(n),
        }
    }

    fn date(&mut self) -> Option<(i64, i64, i64)> {
        let year = self.year()?;
        let dash = self.eat(b'-');
        let month = self.number(2, 1, 12)?;
        if self.eat(b'-') != dash {
            return None;
        }
        Some((year, month, self.number(2, 1, days_in_month(year, month))?))
    }

    /// Up to nine digits after `.` or `,` as nanoseconds
    fn fraction(&mut self) -> Option<i64> {
        self.at += 1;
        let (mut n, mut count) = (0, 0);
        while self.peek().is_ascii_digit() {
            n = n * 10 + self.digits(1)?;
            count += 1;
        }
        (1..=9).contains(&count).then(|| n * 10i64.pow(9 - count))
    }

    /// Minutes, seconds and nanoseconds after the hour. Also whether there were seconds.
    fn after_hour(&mut self, max_second: i64) -> Option<([i64; 3], bool)> {
        let colon = self.eat(b':');
        if !colon && !self.peek().is_ascii_digit() {
            return Some(([0; 3], false));
        }
        let minute = self.number(2, 0, 59)?;
        if if colon { !self.eat(b':') } else { !self.peek().is_ascii_digit() } {
            return Some(([minute, 0, 0], false));
        }
        let second = self.number(2, 0, max_second)?;
        let nanos = if matches!(self.peek(), b'.' | b',') { self.fraction()? } else { 0 };
        Some(([minute, second, nanos], true))
    }

    fn time(&mut self) -> Option<[i64; 6]> {
        let hour = self.number(2, 0, 23)?;
        let ([minute, second, nanos], _) = self.after_hour(60)?;
        Some([hour, minute, second.min(59), nanos / 1_000_000, nanos / 1000 % 1000, nanos % 1000])
    }

    /// Nanoseconds east of UTC, and whether there were seconds
    fn offset(&mut self) -> Option<(i64, bool)> {
        let sign = match self.peek() {
            b'+' => 1,
            b'-' => -1,
            _ => return None,
        };
        self.at += 1;
        let hour = self.number(2, 0, 23)?;
        let ([minute, second, nanos], seconds) = self.after_hour(59)?;
        Some((sign * ((hour * 3600 + minute * 60 + second) * 1_000_000_000 + nanos), seconds))
    }

    /// `[Zone]`, then `[key=value]`
    fn annotations(&mut self, out: &mut Parsed) -> Option<()> {
        let mut calendars = 0;
        let mut critical_calendar = false;
        let mut first = true;
        while self.eat(b'[') {
            let critical = self.eat(b'!');
            let length = self.text[self.at..].iter().position(|&b| b == b']')?;
            let body = core::str::from_utf8(&self.text[self.at..self.at + length]).ok()?;
            self.at += length + 1;
            let Some((key, value)) = body.split_once('=') else {
                if !first || !is_zone_text(body) {
                    return None;
                }
                out.zone = Some(body.to_string());
                first = false;
                continue;
            };
            first = false;
            let mut chars = key.bytes();
            let key_ok = chars.next().map_or(false, |b| b.is_ascii_lowercase() || b == b'_')
                && chars.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'));
            if !key_ok || !value.split('-').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric())) {
                return None;
            }
            if key == "u-ca" {
                calendars += 1;
                critical_calendar |= critical;
                if calendars == 1 {
                    out.calendar = Some(value.to_string());
                } else if critical_calendar {
                    return None;
                }
            } else if critical {
                return None;
            }
        }
        self.done().then_some(())
    }

    /// `Z` or an offset
    fn designator(&mut self, out: &mut Parsed) -> Option<()> {
        if self.eat(b'Z') || self.eat(b'z') {
            out.z = true;
        } else if matches!(self.peek(), b'+' | b'-') {
            let from = self.at;
            self.offset()?;
            out.offset = Some(String::from_utf8_lossy(&self.text[from..self.at]).into_owned());
        }
        Some(())
    }
}

/// An IANA name or an offset without seconds
fn is_zone_text(text: &str) -> bool {
    if parse_offset(text).map_or(false, |(_, seconds)| !seconds) {
        return true;
    }
    text.split('/').all(|part| {
        let mut bytes = part.bytes();
        bytes.next().map_or(false, |b| b.is_ascii_alphabetic() || matches!(b, b'.' | b'_'))
            && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+'))
    })
}

/// Nanoseconds east of UTC, and whether there were seconds
pub fn parse_offset(text: &str) -> Option<(i64, bool)> {
    let mut r = Reader { text: text.as_bytes(), at: 0 };
    let offset = r.offset()?;
    r.done().then_some(offset)
}

fn parse_full(text: &[u8], accept: u32) -> Option<Parsed> {
    let mut r = Reader { text, at: 0 };
    let mut out = Parsed::default();
    let (year, month, day) = r.date()?;
    (out.year, out.month, out.day) = (Some(year), month, day);
    if matches!(r.peek(), b'T' | b't' | b' ') {
        r.at += 1;
        out.time = Some(r.time()?);
        r.designator(&mut out)?;
    }
    r.annotations(&mut out)?;
    let instant = accept & INSTANT != 0 && out.time.is_some() && (out.z || out.offset.is_some());
    let zoned = accept & ZONED != 0 && out.zone.is_some();
    let plain = accept & (DATE_TIME | MONTH_DAY | YEAR_MONTH) != 0 || accept & TIME != 0 && out.time.is_some();
    (instant || zoned || plain && !out.z).then_some(out)
}

fn parse_month_day(text: &[u8]) -> Option<Parsed> {
    let mut r = Reader { text, at: 0 };
    let mut out = Parsed::default();
    if r.eat(b'-') && !r.eat(b'-') {
        return None;
    }
    out.month = r.number(2, 1, 12)?;
    r.eat(b'-');
    out.day = r.number(2, 1, days_in_month(1972, out.month))?;
    r.annotations(&mut out)?;
    Some(out)
}

fn parse_year_month(text: &[u8]) -> Option<Parsed> {
    let mut r = Reader { text, at: 0 };
    let mut out = Parsed::default();
    out.year = Some(r.year()?);
    r.eat(b'-');
    out.month = r.number(2, 1, 12)?;
    out.day = 1;
    r.annotations(&mut out)?;
    Some(out)
}

fn parse_time(text: &[u8]) -> Option<Parsed> {
    let mut r = Reader { text, at: 0 };
    let mut out = Parsed { year: None, month: 1, day: 1, ..Parsed::default() };
    let designated = r.eat(b'T') || r.eat(b't');
    out.time = Some(r.time()?);
    r.designator(&mut out)?;
    let end = r.at;
    r.annotations(&mut out)?;
    // A time that could be a month and day or a year and month needs the `T`
    if out.z || !designated && (parse_month_day(&text[..end]).is_some() || parse_year_month(&text[..end]).is_some()) {
        return None;
    }
    Some(out)
}

pub fn parse_date_time(text: &str, accept: u32) -> Option<Parsed> {
    let bytes = text.as_bytes();
    let iso = |p: &Parsed| p.calendar.as_ref().map_or(true, |c| c.eq_ignore_ascii_case("iso8601"));
    parse_full(bytes, accept)
        .or_else(|| (accept & TIME != 0).then(|| parse_time(bytes))?)
        .or_else(|| (accept & YEAR_MONTH != 0).then(|| parse_year_month(bytes).filter(iso))?)
        .or_else(|| (accept & MONTH_DAY != 0).then(|| parse_month_day(bytes).filter(iso))?)
}

/// Years to nanoseconds
pub fn parse_duration(text: &str) -> Option<[f64; 10]> {
    let mut rest = text;
    let sign = match rest.as_bytes().first()? {
        b'-' => -1.0,
        _ => 1.0,
    };
    rest = rest.strip_prefix(['+', '-']).unwrap_or(rest);
    rest = rest.strip_prefix(['P', 'p'])?;
    let mut out = [0.0f64; 10];
    let mut any = false;
    let (mut next, mut in_time) = (0, false);
    while !rest.is_empty() {
        if let Some(time) = rest.strip_prefix(['T', 't']) {
            if in_time || time.is_empty() {
                return None;
            }
            (rest, in_time, next) = (time, true, 4);
        }
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        let value: f64 = rest[..digits].parse().ok()?;
        rest = &rest[digits..];
        let mut nanos = None;
        if rest.starts_with(['.', ',']) {
            let mut r = Reader { text: rest.as_bytes(), at: 0 };
            nanos = Some(r.fraction()?);
            rest = &rest[r.at..];
        }
        let unit = rest.bytes().next()?.to_ascii_uppercase();
        let units: &[u8] = if in_time { b"HMS" } else { b"YMWD" };
        let index = units.iter().position(|&u| u == unit)? + if in_time { 4 } else { 0 };
        if index < next {
            return None;
        }
        rest = &rest[1..];
        out[index] = value;
        (any, next) = (true, index + 1);
        if let Some(fraction) = nanos {
            // Only the last unit of time may have one
            if !in_time || !rest.is_empty() {
                return None;
            }
            let mut left = fraction * [3600, 60, 1][index - 4];
            for (i, size) in [(5, 60_000_000_000), (6, 1_000_000_000), (7, 1_000_000), (8, 1000), (9, 1)] {
                if i > index {
                    out[i] = (left / size) as f64;
                    left %= size;
                }
            }
        }
    }
    any.then(|| out.map(|v| if v == 0.0 { 0.0 } else { v * sign }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_calendar_round_trips() {
        for i in 0..11 {
            let calendar = Calendar::from_index(i).unwrap();
            for days in (-800_000..800_000).step_by(97).chain([-100_000_001, 100_000_000]) {
                let (_, year, month, day) = calendar_date(calendar, days);
                let before: i64 = year.lengths[..month as usize - 1].iter().sum();
                assert_eq!(year.start + before + day - 1, days, "calendar {i}");
                assert!(day >= 1 && day <= year.lengths[month as usize - 1], "calendar {i}, day {days}");
            }
        }
    }

    #[test]
    fn zones_follow_their_rules() {
        let mut cache = ZoneCache::default();
        let paris = find_zone("europe/PARIS").unwrap();
        assert_eq!(cache.offset(paris, 4_102_444_800), Some(3600)); // 2100-01-01
        assert_eq!(cache.offset(paris, 4_118_083_200), Some(7200)); // 2100-07-01
        assert_eq!(cache.transition(paris, 4_102_444_800, true), Some(4_109_878_800)); // 2100-03-28T01:00Z
        assert_eq!(cache.transition(paris, 4_109_878_800, false), Some(4_096_573_200));
    }
}
