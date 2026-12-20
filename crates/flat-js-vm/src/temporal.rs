//! ES2026 `Temporal` namespace (pure Rust, `wasm32`-compatible).

use crate::builtins::{
    make_error_obj, value_to_f64, value_to_string, Realm, WellKnownStrings,
};
use crate::heap::{
    prop_list_define, prop_list_get, Heap, HeapObj, JsObject, PropDesc, PropKey, PropKind,
    StringPool,
};
use crate::value::{GcRef, JsValue};

fn is_leap_year(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
}

pub fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if is_leap_year(y) { 29 } else { 28 },
        _ => 30,
    }
}

fn day_of_year(y: i64, m: i64, d: i64) -> i64 {
    let mut total = d;
    for mm in 1..m {
        total += days_in_month(y, mm);
    }
    total
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn set_i32(obj: &mut JsObject, strings: &mut StringPool, k: &str, v: i32) {
    let pk = PropKey::Str(strings.intern_str(k));
    prop_list_define(&mut obj.props, pk, PropDesc::data(JsValue::from_i32(v)));
}

fn set_num(obj: &mut JsObject, strings: &mut StringPool, k: &str, v: f64) {
    let pk = PropKey::Str(strings.intern_str(k));
    prop_list_define(&mut obj.props, pk, PropDesc::data(JsValue::from_number(v)));
}

fn set_str(obj: &mut JsObject, strings: &mut StringPool, k: &str, v: &str) {
    let pk = PropKey::Str(strings.intern_str(k));
    let sv = JsValue::from_str(strings.intern_str(v));
    prop_list_define(&mut obj.props, pk, PropDesc::data(sv));
}

fn set_bool(obj: &mut JsObject, strings: &mut StringPool, k: &str, v: bool) {
    let pk = PropKey::Str(strings.intern_str(k));
    prop_list_define(&mut obj.props, pk, PropDesc::data(JsValue::from_bool(v)));
}

fn get_prop_f64(heap: &Heap, r: GcRef, strings: &mut StringPool, name: &str) -> Option<f64> {
    let pk = PropKey::Str(strings.intern_str(name));
    heap.own_props(r).and_then(|p| prop_list_get(p, pk)).and_then(|d| match d.kind {
        PropKind::Data { value, .. } if !value.is_undefined() => Some(value_to_f64(value, strings)),
        _ => None,
    })
}

fn get_prop_str(heap: &Heap, r: GcRef, strings: &mut StringPool, name: &str) -> Option<String> {
    let pk = PropKey::Str(strings.intern_str(name));
    heap.own_props(r).and_then(|p| prop_list_get(p, pk)).and_then(|d| match d.kind {
        PropKind::Data { value, .. } => value.as_str().map(|sr| strings.get(sr).to_rust_string()),
        _ => None,
    })
}

pub fn make_plain_date(
    y: i64,
    m: i64,
    d: i64,
    cal: &str,
    proto: GcRef,
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    if !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m) {
        return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid PlainDate"));
    }
    let mut obj = JsObject::new(Some(proto));
    set_num(&mut obj, strings, "year", y as f64);
    set_i32(&mut obj, strings, "month", m as i32);
    set_str(&mut obj, strings, "monthCode", &format!("M{:02}", m));
    set_i32(&mut obj, strings, "day", d as i32);
    let days = days_from_civil(y, m, d);
    let dow = ((days + 3).rem_euclid(7)) + 1; // ISO: 1=Mon..7=Sun
    set_i32(&mut obj, strings, "dayOfWeek", dow as i32);
    set_i32(&mut obj, strings, "dayOfYear", day_of_year(y, m, d) as i32);
    set_i32(&mut obj, strings, "daysInMonth", days_in_month(y, m) as i32);
    set_i32(&mut obj, strings, "daysInYear", if is_leap_year(y) { 366 } else { 365 });
    set_i32(&mut obj, strings, "monthsInYear", 12);
    set_i32(&mut obj, strings, "daysInWeek", 7);
    set_bool(&mut obj, strings, "inLeapYear", is_leap_year(y));
    set_str(&mut obj, strings, "calendarId", cal);
    Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(obj))))
}

pub fn parse_iso_date_parts(s: &str) -> Option<(i64, i64, i64)> {
    let core = s.split('T').next()?.split('[').next()?;
    let mut parts = core.split('-');
    let (y_str, m_str, d_str) = if core.starts_with('-') || core.starts_with('+') {
        let sign = if core.starts_with('-') { -1i64 } else { 1i64 };
        let rest = &core[1..];
        let mut p = rest.split('-');
        let y = sign * p.next()?.parse::<i64>().ok()?;
        let m = p.next()?.parse::<i64>().ok()?;
        let d = p.next()?.parse::<i64>().ok()?;
        return Some((y, m, d));
    } else {
        (parts.next()?, parts.next()?, parts.next()?)
    };
    Some((y_str.parse().ok()?, m_str.parse().ok()?, d_str.parse().ok()?))
}

pub fn parse_iso_time_parts(s: &str) -> Option<(i64, i64, i64, i64, i64, i64)> {
    let time_part = if let Some((_, rhs)) = s.split_once('T') { rhs } else { s };
    let core = time_part.split('Z').next()?.split('[').next()?.split('+').next()?.split('-').next()?;
    let mut p = core.split(':');
    let h: i64 = p.next()?.parse().ok()?;
    let min: i64 = p.next().unwrap_or("0").parse().ok()?;
    let sec_full = p.next().unwrap_or("0");
    let (sec_s, frac_s) = sec_full.split_once('.').unwrap_or((sec_full, ""));
    let sec: i64 = sec_s.parse().ok()?;
    let mut ns_total = 0i64;
    let mut mul = 100_000_000i64;
    for b in frac_s.bytes().take(9) {
        if !b.is_ascii_digit() { return None; }
        ns_total += ((b - b'0') as i64) * mul;
        mul /= 10;
    }
    let ms = ns_total / 1_000_000;
    let us = (ns_total / 1_000) % 1_000;
    let ns = ns_total % 1_000;
    Some((h, min, sec, ms, us, ns))
}

pub fn make_plain_time(
    h: i64,
    min: i64,
    sec: i64,
    ms: i64,
    us: i64,
    ns: i64,
    proto: GcRef,
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    if !(0..=23).contains(&h) || !(0..=59).contains(&min) || !(0..=59).contains(&sec)
        || !(0..=999).contains(&ms) || !(0..=999).contains(&us) || !(0..=999).contains(&ns)
    {
        return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid PlainTime"));
    }
    let mut obj = JsObject::new(Some(proto));
    set_i32(&mut obj, strings, "hour", h as i32);
    set_i32(&mut obj, strings, "minute", min as i32);
    set_i32(&mut obj, strings, "second", sec as i32);
    set_i32(&mut obj, strings, "millisecond", ms as i32);
    set_i32(&mut obj, strings, "microsecond", us as i32);
    set_i32(&mut obj, strings, "nanosecond", ns as i32);
    Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(obj))))
}

pub fn make_duration(
    vals: [f64; 10],
    proto: GcRef,
    heap: &mut Heap,
    strings: &mut StringPool,
) -> JsValue {
    let names = [
        "years", "months", "weeks", "days", "hours", "minutes", "seconds",
        "milliseconds", "microseconds", "nanoseconds",
    ];
    let mut obj = JsObject::new(Some(proto));
    let mut sign = 0i32;
    for (n, v) in names.iter().zip(vals.iter()) {
        let clean = if *v == 0.0 { 0.0 } else { v.trunc() };
        if sign == 0 && clean != 0.0 {
            sign = if clean > 0.0 { 1 } else { -1 };
        }
        set_num(&mut obj, strings, n, clean);
    }
    set_i32(&mut obj, strings, "sign", sign);
    set_bool(&mut obj, strings, "blank", sign == 0);
    JsValue::from_obj(heap.alloc(HeapObj::Object(obj)))
}

pub fn temporal_plain_date_from(
    arg0: JsValue,
    proto: GcRef,
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    if let Some(sr) = arg0.as_str() {
        let s = strings.get(sr).to_rust_string();
        let Some((y, m, d)) = parse_iso_date_parts(&s) else {
            return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid ISO date string"));
        };
        return make_plain_date(y, m, d, "iso8601", proto, heap, strings, wk, realm);
    }
    if let Some(r) = arg0.as_obj() {
        let Some(y) = get_prop_f64(heap, r, strings, "year") else {
            return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Missing year property"));
        };
        let m = get_prop_f64(heap, r, strings, "month").unwrap_or(1.0);
        let d = get_prop_f64(heap, r, strings, "day").unwrap_or(1.0);
        let cal = get_prop_str(heap, r, strings, "calendar")
            .or_else(|| get_prop_str(heap, r, strings, "calendarId"))
            .unwrap_or_else(|| "iso8601".to_string());
        return make_plain_date(y as i64, m as i64, d as i64, &cal, proto, heap, strings, wk, realm);
    }
    Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Invalid PlainDate input"))
}

pub fn temporal_plain_date_to_string(
    this_val: JsValue,
    heap: &Heap,
    strings: &mut StringPool,
) -> JsValue {
    if let Some(r) = this_val.as_obj() {
        let y = get_prop_f64(heap, r, strings, "year").unwrap_or(1970.0) as i64;
        let m = get_prop_f64(heap, r, strings, "month").unwrap_or(1.0) as i64;
        let d = get_prop_f64(heap, r, strings, "day").unwrap_or(1.0) as i64;
        let s = format!("{:04}-{:02}-{:02}", y, m, d);
        return JsValue::from_str(strings.intern_str(&s));
    }
    JsValue::from_str(strings.intern_str("1970-01-01"))
}

pub fn temporal_plain_time_to_string(
    this_val: JsValue,
    heap: &Heap,
    strings: &mut StringPool,
) -> JsValue {
    if let Some(r) = this_val.as_obj() {
        let h = get_prop_f64(heap, r, strings, "hour").unwrap_or(0.0) as i64;
        let min = get_prop_f64(heap, r, strings, "minute").unwrap_or(0.0) as i64;
        let sec = get_prop_f64(heap, r, strings, "second").unwrap_or(0.0) as i64;
        let s = format!("{:02}:{:02}:{:02}", h, min, sec);
        return JsValue::from_str(strings.intern_str(&s));
    }
    JsValue::from_str(strings.intern_str("00:00:00"))
}

pub fn make_plain_datetime(
    y: i64, m: i64, d: i64,
    h: i64, min: i64, sec: i64, ms: i64, us: i64, ns: i64,
    cal: &str,
    proto: GcRef,
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    if !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m)
        || !(0..=23).contains(&h) || !(0..=59).contains(&min) || !(0..=59).contains(&sec)
        || !(0..=999).contains(&ms) || !(0..=999).contains(&us) || !(0..=999).contains(&ns)
    {
        return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid PlainDateTime"));
    }
    let val = make_plain_date(y, m, d, cal, proto, heap, strings, wk, realm)?;
    if let Some(r) = val.as_obj() {
        if let HeapObj::Object(o) = heap.get_mut(r) {
            set_i32(o, strings, "hour", h as i32);
            set_i32(o, strings, "minute", min as i32);
            set_i32(o, strings, "second", sec as i32);
            set_i32(o, strings, "millisecond", ms as i32);
            set_i32(o, strings, "microsecond", us as i32);
            set_i32(o, strings, "nanosecond", ns as i32);
        }
    }
    Ok(val)
}

pub fn temporal_plain_dt_to_string(
    this_val: JsValue,
    heap: &Heap,
    strings: &mut StringPool,
) -> JsValue {
    if let Some(r) = this_val.as_obj() {
        let y = get_prop_f64(heap, r, strings, "year").unwrap_or(1970.0) as i64;
        let m = get_prop_f64(heap, r, strings, "month").unwrap_or(1.0) as i64;
        let d = get_prop_f64(heap, r, strings, "day").unwrap_or(1.0) as i64;
        let h = get_prop_f64(heap, r, strings, "hour").unwrap_or(0.0) as i64;
        let min = get_prop_f64(heap, r, strings, "minute").unwrap_or(0.0) as i64;
        let sec = get_prop_f64(heap, r, strings, "second").unwrap_or(0.0) as i64;
        let s = format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", y, m, d, h, min, sec);
        return JsValue::from_str(strings.intern_str(&s));
    }
    JsValue::from_str(strings.intern_str("1970-01-01T00:00:00"))
}

pub fn temporal_duration_to_string(
    this_val: JsValue,
    heap: &Heap,
    strings: &mut StringPool,
) -> JsValue {
    if let Some(r) = this_val.as_obj() {
        let y = get_prop_f64(heap, r, strings, "years").unwrap_or(0.0);
        let mo = get_prop_f64(heap, r, strings, "months").unwrap_or(0.0);
        let w = get_prop_f64(heap, r, strings, "weeks").unwrap_or(0.0);
        let d = get_prop_f64(heap, r, strings, "days").unwrap_or(0.0);
        let h = get_prop_f64(heap, r, strings, "hours").unwrap_or(0.0);
        let mi = get_prop_f64(heap, r, strings, "minutes").unwrap_or(0.0);
        let s = get_prop_f64(heap, r, strings, "seconds").unwrap_or(0.0);
        let sign = get_prop_f64(heap, r, strings, "sign").unwrap_or(0.0) as i32;
        if sign == 0 {
            return JsValue::from_str(strings.intern_str("PT0S"));
        }
        let mut out = String::new();
        if sign < 0 { out.push('-'); }
        out.push('P');
        if y != 0.0 { out.push_str(&format!("{}Y", y.abs() as i64)); }
        if mo != 0.0 { out.push_str(&format!("{}M", mo.abs() as i64)); }
        if w != 0.0 { out.push_str(&format!("{}W", w.abs() as i64)); }
        if d != 0.0 { out.push_str(&format!("{}D", d.abs() as i64)); }
        if h != 0.0 || mi != 0.0 || s != 0.0 {
            out.push('T');
            if h != 0.0 { out.push_str(&format!("{}H", h.abs() as i64)); }
            if mi != 0.0 { out.push_str(&format!("{}M", mi.abs() as i64)); }
            if s != 0.0 { out.push_str(&format!("{}S", s.abs() as i64)); }
        }
        return JsValue::from_str(strings.intern_str(&out));
    }
    JsValue::from_str(strings.intern_str("PT0S"))
}

pub fn temporal_plain_ym_to_string(
    this_val: JsValue,
    heap: &Heap,
    strings: &mut StringPool,
) -> JsValue {
    if let Some(r) = this_val.as_obj() {
        let y = get_prop_f64(heap, r, strings, "year").unwrap_or(1970.0) as i64;
        let m = get_prop_f64(heap, r, strings, "month").unwrap_or(1.0) as i64;
        return JsValue::from_str(strings.intern_str(&format!("{:04}-{:02}", y, m)));
    }
    JsValue::from_str(strings.intern_str("1970-01"))
}

pub fn temporal_plain_md_to_string(
    this_val: JsValue,
    heap: &Heap,
    strings: &mut StringPool,
) -> JsValue {
    if let Some(r) = this_val.as_obj() {
        let m = get_prop_f64(heap, r, strings, "month").unwrap_or(1.0) as i64;
        let d = get_prop_f64(heap, r, strings, "day").unwrap_or(1.0) as i64;
        return JsValue::from_str(strings.intern_str(&format!("{:02}-{:02}", m, d)));
    }
    JsValue::from_str(strings.intern_str("01-01"))
}

pub fn make_zoned_datetime(
    ms: f64,
    tz: &str,
    cal: &str,
    proto: GcRef,
    heap: &mut Heap,
    strings: &mut StringPool,
) -> JsValue {
    let mut obj = JsObject::new(Some(proto));
    set_num(&mut obj, strings, "epochMilliseconds", ms.trunc());
    set_str(&mut obj, strings, "timeZoneId", tz);
    set_str(&mut obj, strings, "calendarId", cal);
    JsValue::from_obj(heap.alloc(HeapObj::Object(obj)))
}

pub fn temporal_plain_date_compare(
    a: JsValue,
    b: JsValue,
    proto: GcRef,
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    let da = temporal_plain_date_from(a, proto, heap, strings, wk, realm)?;
    let db = temporal_plain_date_from(b, proto, heap, strings, wk, realm)?;
    let (ra, rb) = match (da.as_obj(), db.as_obj()) {
        (Some(ra), Some(rb)) => (ra, rb),
        _ => return Ok(JsValue::from_i32(0)),
    };
    let ya = get_prop_f64(heap, ra, strings, "year").unwrap_or(0.0) as i64;
    let ma = get_prop_f64(heap, ra, strings, "month").unwrap_or(1.0) as i64;
    let d_a = get_prop_f64(heap, ra, strings, "day").unwrap_or(1.0) as i64;
    let yb = get_prop_f64(heap, rb, strings, "year").unwrap_or(0.0) as i64;
    let mb = get_prop_f64(heap, rb, strings, "month").unwrap_or(1.0) as i64;
    let d_b = get_prop_f64(heap, rb, strings, "day").unwrap_or(1.0) as i64;
    let ord = (ya, ma, d_a).cmp(&(yb, mb, d_b));
    Ok(JsValue::from_i32(match ord {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }))
}

pub fn temporal_plain_date_equals(
    this_val: JsValue,
    other: JsValue,
    proto: GcRef,
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    let cmp = temporal_plain_date_compare(this_val, other, proto, heap, strings, wk, realm)?;
    Ok(JsValue::from_bool(cmp.to_f64() == 0.0))
}

pub fn temporal_instant_from_ms(
    ms: f64,
    proto: GcRef,
    heap: &mut Heap,
    strings: &mut StringPool,
) -> JsValue {
    let mut obj = JsObject::new(Some(proto));
    set_num(&mut obj, strings, "epochMilliseconds", ms.trunc());
    JsValue::from_obj(heap.alloc(HeapObj::Object(obj)))
}

pub fn temporal_value_of_err(
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    Err(make_error_obj(
        heap, strings, wk, realm.type_error_proto, "TypeError",
        "Temporal objects do not support valueOf()",
    ))
}

pub fn temporal_str_or_empty(
    v: JsValue,
    heap: &Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
) -> String {
    let sr = value_to_string(v, heap, strings, wk);
    strings.get(sr).to_rust_string()
}
