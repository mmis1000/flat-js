//! `Date`

use super::*;

/// `Date`
pub(super) fn call_date(
    id: u16,
    this_val: JsValue,
    args: &[JsValue],
    heap: &mut Heap,
    strings: &mut StringPool,
    _symbols: &mut SymbolTable,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    let arg = |i: usize| args.get(i).copied().unwrap_or(JsValue::UNDEFINED);
    match id {
        B_DATE_CTOR => {
            // `new Date()` is a JS fallback, which asks the host for the time
            let ms = if args.len() == 1 {
                if let Some(sr) = arg(0).as_str() {
                    let s = strings.get(sr).to_rust_string();
                    parse_date_string(&s, heap)
                } else {
                    time_clip(value_to_f64(arg(0), strings))
                }
            } else {
                local_to_utc(make_date_from_args(args, false, strings), heap)
            };
            let mut obj = JsObject::new_boxed(Some(realm.date_proto), JsValue::from_number(ms));
            obj.cls = CLS_DATE;
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(obj))))
        }
        B_DATE_UTC => Ok(JsValue::from_number(time_clip(make_date_from_args(args, false, strings)))),
        // (seven fields, whether 0 to 99 are those years, whether the time is in UTC)
        B_VM_LOCAL_TIME => {
            let ms = make_date_from_args(&args[..args.len().min(7)], arg(7) == JsValue::TRUE, strings);
            Ok(JsValue::from_number(if arg(8) == JsValue::TRUE { time_clip(ms) } else { local_to_utc(ms, heap) }))
        }
        B_DATE_PARSE => {
            let sr = value_to_string(arg(0), heap, strings, wk);
            let s = strings.get(sr).to_rust_string();
            Ok(JsValue::from_number(parse_date_string(&s, heap)))
        }
        B_DATE_VALUE_OF => {
            let ms = date_this_ms(this_val, heap, strings, wk, realm)?;
            Ok(JsValue::from_number(ms))
        }
        B_DATE_SET_TIME => {
            let ms = time_clip(value_to_f64(arg(0), strings));
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Object(o) = heap.get_mut(r) {
                    if o.cls == CLS_DATE {
                        o.primitive = Some(JsValue::from_number(ms));
                        return Ok(JsValue::from_number(ms));
                    }
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "this is not a Date object"))
        }
        B_DATE_GET_TZ_OFFSET => {
            let ms = date_this_ms(this_val, heap, strings, wk, realm)?;
            if ms.is_nan() { Ok(JsValue::NAN) } else { Ok(JsValue::from_number(0.0 - offset_at(ms, heap) as f64 / 60.0)) }
        }
        B_DATE_GET_YEAR | B_DATE_GET_MONTH | B_DATE_GET_DATE | B_DATE_GET_DAY
        | B_DATE_GET_HOURS | B_DATE_GET_MINUTES | B_DATE_GET_SECONDS | B_DATE_GET_MS
        | B_DATE_GET_LOCAL_YEAR | B_DATE_GET_LOCAL_MONTH | B_DATE_GET_LOCAL_DATE | B_DATE_GET_LOCAL_DAY
        | B_DATE_GET_LOCAL_HOURS | B_DATE_GET_LOCAL_MINUTES | B_DATE_GET_LOCAL_SECONDS | B_DATE_GET_LOCAL_MS => {
            let ms = date_this_ms(this_val, heap, strings, wk, realm)?;
            if !ms.is_finite() {
                return Ok(JsValue::NAN);
            }
            let is_local = id >= B_DATE_GET_LOCAL_YEAR;
            let ms = if is_local { ms + offset_at(ms, heap) as f64 * 1000.0 } else { ms };
            let id = if is_local { id - B_DATE_GET_LOCAL_YEAR + B_DATE_GET_YEAR } else { id };
            let (y, m, d, dow, h, min, sec, milli) = split_utc_ms(ms);
            let out = match id {
                B_DATE_GET_YEAR => y as f64,
                B_DATE_GET_MONTH => m as f64,
                B_DATE_GET_DATE => d as f64,
                B_DATE_GET_DAY => dow as f64,
                B_DATE_GET_HOURS => h as f64,
                B_DATE_GET_MINUTES => min as f64,
                B_DATE_GET_SECONDS => sec as f64,
                _ => milli as f64,
            };
            Ok(JsValue::from_number(out))
        }
        B_DATE_TO_ISO_STRING => {
            let ms = date_this_ms(this_val, heap, strings, wk, realm)?;
            if !ms.is_finite() {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid time value"));
            }
            let s = date_to_iso(ms).unwrap_or_default();
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        B_DATE_TO_UTC_STRING | B_DATE_TO_STRING | B_DATE_TO_DATE_STRING | B_DATE_TO_TIME_STRING => {
            let ms = date_this_ms(this_val, heap, strings, wk, realm)?;
            if !ms.is_finite() {
                return Ok(JsValue::from_str(strings.intern_str("Invalid Date")));
            }
            let offset = if id == B_DATE_TO_UTC_STRING { 0 } else { offset_at(ms, heap) };
            let (y, m, d, dow, h, min, sec, _) = split_utc_ms(ms + offset as f64 * 1000.0);
            let (day, month) = (DATE_DAYS[dow as usize], DATE_MONTHS[m as usize]);
            let year = if y < 0 { format!("-{:04}", -y) } else { format!("{y:04}") };
            let time = format!("{h:02}:{min:02}:{sec:02} GMT");
            let minutes = offset.abs() / 60;
            let sign = if offset < 0 { '-' } else { '+' };
            let name = heap.time_zone.map_or("Coordinated Universal Time", |index| crate::time_data::ZONE_NAMES[index].0);
            let zone = format!("{sign}{:02}{:02} ({name})", minutes / 60, minutes % 60);
            let s = match id {
                B_DATE_TO_UTC_STRING => format!("{day}, {d:02} {month} {year} {time}"),
                B_DATE_TO_DATE_STRING => format!("{day} {month} {d:02} {year}"),
                B_DATE_TO_TIME_STRING => format!("{time}{zone}"),
                _ => format!("{day} {month} {d:02} {year} {time}{zone}"),
            };
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        _ => unreachable!(),
    }
}

/// Seconds east of UTC in the session's zone
fn offset_at(ms: f64, heap: &mut Heap) -> i64 {
    heap.time_zone.and_then(|index| heap.zones.offset(index, (ms / 1000.0).floor() as i64)).unwrap_or(0)
}

/// A time in the session's zone, as UTC
fn local_to_utc(ms: f64, heap: &mut Heap) -> f64 {
    // Further away it is not a valid time in any zone
    let Some(index) = heap.time_zone.filter(|_| ms.abs() < 8.65e15) else { return time_clip(ms) };
    let offset = heap.zones.local_offset(index, (ms / 1000.0).floor() as i64).unwrap_or(0);
    time_clip(ms - offset as f64 * 1000.0)
}

pub(crate) fn time_clip(t: f64) -> f64 {
    if !t.is_finite() || t.abs() > 8.64e15 {
        return f64::NAN;
    }
    let tr = t.trunc();
    if tr == 0.0 { 0.0 } else { tr }
}

/// `None` for an invalid date
pub(crate) fn date_to_iso(ms: f64) -> Option<String> {
    if !ms.is_finite() {
        return None;
    }
    let (y, m, d, _, h, min, sec, milli) = split_utc_ms(ms);
    let year = match y {
        0..=9999 => format!("{y:04}"),
        _ if y < 0 => format!("-{:06}", -y),
        _ => format!("+{y:06}"),
    };
    Some(format!("{year}-{:02}-{d:02}T{h:02}:{min:02}:{sec:02}.{milli:03}Z", m + 1))
}

pub(super) fn date_this_ms(
    this_val: JsValue,
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<f64, JsValue> {
    if let Some(r) = this_val.as_obj() {
        if let HeapObj::Object(o) = heap.get(r) {
            if let (CLS_DATE, Some(pv)) = (o.cls, o.primitive) {
                return Ok(pv.to_f64());
            }
        }
    }
    Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "this is not a Date object"))
}

/// Howard Hinnant's civil-to-days algorithm (days since 1970-01-01).
pub(super) fn days_from_civil(y: i64, m_1based: i64, d: i64) -> i64 {
    let y = y - if m_1based <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m_1based + if m_1based > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Split UTC epoch milliseconds into (year, month_0based, day_1based, dow_0sun, hour, min, sec, ms).
pub(super) fn split_utc_ms(ms: f64) -> (i64, i64, i64, i64, i64, i64, i64, i64) {
    let total_ms = ms.trunc() as i64;
    let day = total_ms.div_euclid(86_400_000);
    let rem = total_ms.rem_euclid(86_400_000);
    let h = rem / 3_600_000;
    let rem = rem % 3_600_000;
    let min = rem / 60_000;
    let rem = rem % 60_000;
    let sec = rem / 1_000;
    let milli = rem % 1_000;
    let dow = (day + 4).rem_euclid(7);
    let z = day + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    (y, m - 1, d, dow, h, min, sec, milli)
}

/// The result may be out of range. Unless `exact_year`, the years 0 to 99 are in the 20th century.
pub(super) fn make_date_from_args(args: &[JsValue], exact_year: bool, strings: &StringPool) -> f64 {
    if args.is_empty() {
        return f64::NAN;
    }
    let y_raw = value_to_f64(args[0], strings);
    let m_raw = if args.len() >= 2 { value_to_f64(args[1], strings) } else { 0.0 };
    let d_raw = if args.len() >= 3 { value_to_f64(args[2], strings) } else { 1.0 };
    let h_raw = if args.len() >= 4 { value_to_f64(args[3], strings) } else { 0.0 };
    let min_raw = if args.len() >= 5 { value_to_f64(args[4], strings) } else { 0.0 };
    let s_raw = if args.len() >= 6 { value_to_f64(args[5], strings) } else { 0.0 };
    let ms_raw = if args.len() >= 7 { value_to_f64(args[6], strings) } else { 0.0 };
    if !(y_raw.is_finite() && m_raw.is_finite() && d_raw.is_finite() && h_raw.is_finite() && min_raw.is_finite() && s_raw.is_finite() && ms_raw.is_finite()) {
        return f64::NAN;
    }
    let yi = y_raw.trunc();
    let yr = if !exact_year && (0.0..=99.0).contains(&yi) { 1900.0 + yi } else { yi };
    let mn = m_raw.trunc();
    // Rounded only after the division, unless the number is astronomical
    let years = if mn.abs() < 1e38 { (mn as i128).div_euclid(12) as f64 } else { (mn / 12.0).floor() };
    let ym = yr + years;
    if ym.abs() > MAX_YEAR {
        return f64::NAN;
    }
    let m0 = mn.rem_euclid(12.0) as i64;
    let day = days_from_civil(ym as i64, m0 + 1, 1) as f64 + d_raw.trunc() - 1.0;
    let time = h_raw.trunc() * 3_600_000.0 + min_raw.trunc() * 60_000.0 + s_raw.trunc() * 1_000.0 + ms_raw.trunc();
    day * 86_400_000.0 + time
}

/// Far beyond any valid date, but its days are still exact numbers
const MAX_YEAR: f64 = 1e12;

pub(super) const DATE_DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

pub(super) const DATE_MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// A time without an offset is in the session's zone, but a date in the ISO format without a time is in UTC.
fn parse_date_string(s: &str, heap: &mut Heap) -> f64 {
    // `toString` has the name of the time zone in parentheses, which may be in any language
    let s = s.split('(').next().unwrap_or("").trim();
    if s.is_empty() || !s.is_ascii() { return f64::NAN; }
    let iso = parse_iso_date(s);
    let (ms, is_local) = if iso.0.is_nan() { parse_text_date(s).unwrap_or(iso) } else { iso };
    if is_local { local_to_utc(ms, heap) } else { time_clip(ms) }
}

/// The formats of `toString` and `toUTCString`, and close relatives: `[Tue] Nov 14 2023 [22:13[:20]] [GMT[+0000]] [(zone)]`,
/// `[Tue,] 14 Nov 2023 …` and `11/14/2023 …`
/// Returns the time, and whether it has no offset.
fn parse_text_date(s: &str) -> Option<(f64, bool)> {
    let (mut month, mut day, mut year) = (None::<i64>, None::<i64>, None::<i64>);
    let (mut time, mut offset) = (None::<i64>, None::<i64>);
    let zone = |text: &str| -> Option<i64> {
        let digits: String = text[1..].chars().filter(|c| *c != ':').collect();
        if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let v: i64 = digits.parse().ok()?;
        let minutes = v / 100 * 60 + v % 100;
        Some(if text.starts_with('-') { -minutes } else { minutes })
    };
    let number = |text: &str| -> Option<i64> {
        if text.is_empty() || text.len() > 6 || !text.bytes().all(|b| b.is_ascii_digit()) { return None; }
        text.parse().ok()
    };
    for token in s.split(|c: char| c.is_ascii_whitespace() || c == ',').filter(|t| !t.is_empty()) {
        let first = token.as_bytes()[0];
        if token.contains(':') && first.is_ascii_digit() {
            let mut parts = token.split(':').map(number);
            let (h, m, sec) = (parts.next()??, parts.next()??, parts.next().unwrap_or(Some(0))?);
            if time.is_some() || h > 23 || m > 59 || sec > 59 || parts.next().is_some() { return None; }
            time = Some(h * 3600 + m * 60 + sec);
        } else if first.is_ascii_alphabetic() {
            let name = token.get(..3)?;
            let find = |list: &[&str]| list.iter().position(|n| n.eq_ignore_ascii_case(name));
            if name.eq_ignore_ascii_case("GMT") || name.eq_ignore_ascii_case("UTC") {
                offset = Some(if token.len() > 3 { zone(&token[3..])? } else { 0 });
            } else if let Some(i) = find(&DATE_MONTHS).filter(|_| month.is_none()) {
                month = Some(i as i64 + 1);
            } else if day.is_some() || month.is_some() || find(&DATE_DAYS).is_none() {
                return None;
            }
        } else if token.contains('/') {
            let mut parts = token.split('/').map(number);
            if month.is_some() || day.is_some() { return None; }
            (month, day, year) = (Some(parts.next()??), Some(parts.next()??), Some(parts.next()??));
            if parts.next().is_some() { return None; }
        } else if matches!(first, b'+' | b'-') {
            match year {
                None if day.is_some() => year = Some(number(&token[1..])? * if first == b'-' { -1 } else { 1 }),
                Some(_) if time.is_some() => offset = Some(zone(token)?),
                _ => return None,
            }
        } else if day.is_none() {
            day = Some(number(token)?);
        } else if year.is_none() {
            year = Some(number(token)?);
        } else {
            return None;
        }
    }
    let (month, day, year) = (month?, day?, year?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) { return None; }
    let secs = time.unwrap_or(0) - offset.unwrap_or(0) * 60;
    Some((days_from_civil(year, month, day) as f64 * 86_400_000.0 + secs as f64 * 1000.0, offset.is_none()))
}

/// Unlike `parse`, this takes no sign.
fn digits(text: &str) -> Result<i64, ()> {
    if text.bytes().all(|b| b.is_ascii_digit()) { text.parse().map_err(|_| ()) } else { Err(()) }
}

/// Returns the time, and whether it has no offset.
fn parse_iso_date(s: &str) -> (f64, bool) {
    const INVALID: (f64, bool) = (f64::NAN, false);
    // Parse ISO 8601: YYYY[-MM[-DD]][THH:mm[:ss[.sss]][Z|±HH:mm]]
    let bytes = s.as_bytes();
    let mut pos = 0usize;
    let sign = if bytes[0] == b'+' { pos = 1; 1i64 } else if bytes[0] == b'-' { pos = 1; -1i64 } else { 1i64 };
    let y_digits = if pos == 1 { 6 } else { 4 };
    if bytes.len() < pos + y_digits { return INVALID; }
    let Ok(y_abs) = digits(&s[pos..pos + y_digits]) else { return INVALID; };
    if sign < 0 && y_abs == 0 { return INVALID; }
    let year = sign * y_abs;
    pos += y_digits;
    let mut month = 1i64;
    let mut day = 1i64;
    let mut hour = 0i64;
    let mut min = 0i64;
    let mut sec = 0i64;
    let mut ms = 0i64;
    let mut tz_offset_min = 0i64;
    let mut is_local = false;
    if pos < bytes.len() && bytes[pos] == b'-' {
        pos += 1;
        if pos + 2 > bytes.len() { return INVALID; }
        let Ok(m) = digits(&s[pos..pos + 2]) else { return INVALID; };
        if !(1..=12).contains(&m) { return INVALID; }
        month = m;
        pos += 2;
        if pos < bytes.len() && bytes[pos] == b'-' {
            pos += 1;
            if pos + 2 > bytes.len() { return INVALID; }
            let Ok(d) = digits(&s[pos..pos + 2]) else { return INVALID; };
            if !(1..=31).contains(&d) { return INVALID; }
            day = d;
            pos += 2;
        }
    }
    if pos < bytes.len() && (bytes[pos] == b'T' || bytes[pos] == b' ') {
        pos += 1;
        is_local = true;
        if pos + 5 > bytes.len() || bytes[pos + 2] != b':' { return INVALID; }
        let Ok(h) = digits(&s[pos..pos + 2]) else { return INVALID; };
        let Ok(mi) = digits(&s[pos + 3..pos + 5]) else { return INVALID; };
        if h > 24 || mi > 59 { return INVALID; }
        hour = h; min = mi; pos += 5;
        if pos < bytes.len() && bytes[pos] == b':' {
            pos += 1;
            if pos + 2 > bytes.len() { return INVALID; }
            let Ok(sc) = digits(&s[pos..pos + 2]) else { return INVALID; };
            if sc > 59 { return INVALID; }
            sec = sc; pos += 2;
            if pos < bytes.len() && bytes[pos] == b'.' {
                pos += 1;
                let start = pos;
                while pos < bytes.len() && bytes[pos].is_ascii_digit() { pos += 1; }
                let frac = &s[start..pos];
                if !frac.is_empty() {
                    let mut v = 0i64;
                    for (i, b) in frac.bytes().take(3).enumerate() {
                        v += ((b - b'0') as i64) * match i { 0 => 100, 1 => 10, _ => 1 };
                    }
                    ms = v;
                }
            }
        }
        if pos < bytes.len() {
            is_local = false;
            if bytes[pos] == b'Z' || bytes[pos] == b'z' {
                pos += 1;
            } else if bytes[pos] == b'+' || bytes[pos] == b'-' {
                let tz_sign = if bytes[pos] == b'-' { -1i64 } else { 1i64 };
                pos += 1;
                if pos + 5 <= bytes.len() && bytes[pos + 2] == b':' {
                    let Ok(th) = digits(&s[pos..pos + 2]) else { return INVALID; };
                    let Ok(tm) = digits(&s[pos + 3..pos + 5]) else { return INVALID; };
                    if th > 23 || tm > 59 { return INVALID; }
                    tz_offset_min = tz_sign * (th * 60 + tm);
                    pos += 5;
                }
            }
        }
    }
    if pos != bytes.len() { return INVALID; }
    let days = days_from_civil(year, month, day) as f64;
    let total_ms = days * 86_400_000.0
        + (hour * 3_600_000 + min * 60_000 + sec * 1_000 + ms - tz_offset_min * 60_000) as f64;
    (total_ms, is_local)
}
