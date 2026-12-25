//! Support for `Intl` and `Temporal`

use super::*;

/// What the JS versions of `Intl` and `Temporal` need: language data, time zones and calendars
pub(super) fn call_intl(
    id: u16,
    _this_val: JsValue,
    args: &[JsValue],
    heap: &mut Heap,
    strings: &mut StringPool,
    _symbols: &mut SymbolTable,
    _wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    let arg = |i: usize| args.get(i).copied().unwrap_or(JsValue::UNDEFINED);
    match id {
        B_VM_COLLATE => {
            let bits = value_to_f64(arg(1), strings) as u32;
            let options = crate::text::Options { sensitivity: bits & 3, ignores_punctuation: bits & 4 != 0, numeric: bits & 8 != 0, case_first: bits >> 4 };
            let text = |i| arg(i).as_str().map(|s| strings.get(s).to_utf16()).unwrap_or_default();
            let name = String::from_utf16_lossy(&text(0));
            Ok(JsValue::from_i32(crate::text::compare(&name, &text(2), &text(3), &options) as i32))
        }
        B_VM_SEGMENTS => {
            let units = arg(1).as_str().map(|s| strings.get(s).to_utf16()).unwrap_or_default();
            let ends = crate::text::segments(value_to_f64(arg(0), strings) as u32, &units);
            let values: Vec<JsValue> = ends.into_iter().map(|(end, is_word)| JsValue::from_number((end * 2 + is_word as u32) as f64)).collect();
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(values, Some(realm.array_proto))))))
        }
        B_VM_LOCALE_CASE => {
            let text = |i| arg(i).as_str().map(|s| strings.get(s).to_utf16()).unwrap_or_default();
            let result = crate::text::locale_case(&text(0), &String::from_utf16_lossy(&text(1)), arg(2) == JsValue::TRUE);
            Ok(JsValue::from_str(strings.intern_utf16(&result)))
        }
        // --- For temporal.js and intl.js ---
        B_VM_LOCALE_TAG => {
            // __vm__.localeTag(tag): the canonical form, or undefined
            let tag = arg(0).as_str().map(|s| strings.get(s).to_rust_string()).unwrap_or_default();
            Ok(crate::locale::canonicalize(&tag).map_or(JsValue::UNDEFINED, |t| JsValue::from_str(strings.intern_str(&t))))
        }
        B_VM_LIKELY_SUBTAGS => {
            // __vm__.likelySubtags(canonicalTag, add)
            let tag = arg(0).as_str().map(|s| strings.get(s).to_rust_string()).unwrap_or_default();
            let tag = crate::locale::change_likely_subtags(&tag, arg(1) == JsValue::TRUE);
            Ok(JsValue::from_str(strings.intern_str(&tag)))
        }
        B_VM_INTL_DATA => {
            // __vm__.intlData(section): JSON, or undefined
            let name = arg(0).as_str().map(|s| strings.get(s).to_rust_string()).unwrap_or_default();
            Ok(crate::intl_data::section(&name).map_or(JsValue::UNDEFINED, |t| JsValue::from_str(strings.intern_str(&t))))
        }
        B_VM_LOCALE_DATA => {
            // __vm__.localeData(table, key): a string, or undefined
            let [table, key] = [arg(0), arg(1)].map(|v| v.as_str().map(|s| strings.get(s).to_rust_string()).unwrap_or_default());
            Ok(crate::locale::data(&table, &key).map_or(JsValue::UNDEFINED, |t| JsValue::from_str(strings.intern_str(&t))))
        }
        B_VM_FIND_ZONE => {
            // __vm__.findZone(name) => [index, name, primary name]
            let name = arg(0).as_str().map(|s| strings.get(s).to_rust_string()).unwrap_or_default();
            let Some(index) = crate::temporal::find_zone(&name) else { return Ok(JsValue::UNDEFINED) };
            let zone = crate::time_data::ZONE_NAMES[index];
            let primary = crate::time_data::ZONE_NAMES[zone.1 as usize].0;
            let elements = vec![
                JsValue::from_i32(index as i32),
                JsValue::from_str(strings.intern_str(zone.0)),
                JsValue::from_str(strings.intern_str(primary)),
            ];
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(elements, None)))))
        }
        // __vm__.timeZone(): the name of the session's own zone
        B_VM_TIME_ZONE => {
            let name = heap.time_zone.map_or("UTC", |index| crate::time_data::ZONE_NAMES[index].0);
            Ok(JsValue::from_str(strings.intern_str(name)))
        }
        B_VM_ZONE_OFFSET => {
            // (index, epoch seconds) => seconds east of UTC
            let offset = heap.zones.offset(value_to_f64(arg(0), strings) as usize, value_to_f64(arg(1), strings) as i64);
            Ok(offset.map_or(JsValue::UNDEFINED, |n| JsValue::from_f64(n as f64)))
        }
        B_VM_ZONE_TRANSITION => {
            // (index, epoch seconds, forward) => epoch seconds of the next or previous transition
            let at = heap.zones.transition(value_to_f64(arg(0), strings) as usize, value_to_f64(arg(1), strings) as i64, arg(2) == JsValue::TRUE);
            Ok(at.map_or(JsValue::UNDEFINED, |n| JsValue::from_f64(n as f64)))
        }
        B_VM_CALENDAR_DATE | B_VM_CALENDAR_YEAR => {
            // calendarDate(calendar, epoch day) => [year, month, day, days in month, day of year, ...year]
            // calendarYear(calendar, year) => [epoch day of the new year, leap month, days, months, ...month lengths]
            use crate::temporal::{calendar_date, calendar_year, Calendar};
            let Some(calendar) = Calendar::from_index(value_to_f64(arg(0), strings) as i32) else { return Ok(JsValue::UNDEFINED) };
            let n = value_to_f64(arg(1), strings) as i64;
            let mut out = Vec::new();
            let year = if id == B_VM_CALENDAR_DATE {
                let (number, year, month, day) = calendar_date(calendar, n);
                out.extend([number, month, day, year.lengths[month as usize - 1], n - year.start + 1]);
                year
            } else {
                calendar_year(calendar, n)
            };
            out.extend([year.start, year.leap, year.days(), year.lengths.len() as i64]);
            if id == B_VM_CALENDAR_YEAR {
                out.extend(&year.lengths);
            }
            let elements = out.into_iter().map(|n| JsValue::from_number(n as f64)).collect();
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(elements, None)))))
        }
        B_VM_PARSE_DATE => {
            // (string, accepted formats) => [year, month, day, time, has Z, offset, zone, calendar]
            let text = arg(0).as_str().map(|s| strings.get(s).to_rust_string()).unwrap_or_default();
            let Some(p) = crate::temporal::parse_date_time(&text, value_to_f64(arg(1), strings) as u32) else { return Ok(JsValue::UNDEFINED) };
            let time = p.time.map_or(JsValue::UNDEFINED, |time| {
                let elements = time.iter().map(|&n| JsValue::from_i32(n as i32)).collect();
                JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(elements, None))))
            });
            let mut text = |s: Option<String>| s.map_or(JsValue::UNDEFINED, |s| JsValue::from_str(strings.intern_str(&s)));
            let elements = vec![
                p.year.map_or(JsValue::UNDEFINED, |y| JsValue::from_i32(y as i32)),
                JsValue::from_i32(p.month as i32),
                JsValue::from_i32(p.day as i32),
                time,
                JsValue::from_bool(p.z),
                text(p.offset),
                text(p.zone),
                text(p.calendar),
            ];
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(elements, None)))))
        }
        B_VM_PARSE_DURATION => {
            let text = arg(0).as_str().map(|s| strings.get(s).to_rust_string()).unwrap_or_default();
            let Some(parts) = crate::temporal::parse_duration(&text) else { return Ok(JsValue::UNDEFINED) };
            let elements = parts.iter().map(|&n| JsValue::from_number(n)).collect();
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(elements, None)))))
        }
        B_VM_PARSE_OFFSET => {
            // "+01:30" => [nanoseconds, has seconds]
            let text = arg(0).as_str().map(|s| strings.get(s).to_rust_string()).unwrap_or_default();
            let Some((nanos, seconds)) = crate::temporal::parse_offset(&text) else { return Ok(JsValue::UNDEFINED) };
            let elements = vec![JsValue::from_f64(nanos as f64), JsValue::from_bool(seconds)];
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(elements, None)))))
        }
        _ => unreachable!(),
    }
}
