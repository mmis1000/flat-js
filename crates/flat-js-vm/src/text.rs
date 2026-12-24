//! `Intl.Collator` and `Intl.Segmenter`: the order of strings, and the boundaries in them. The data comes from
//! `scripts/intl-text-data.cjs`.

use core::cell::RefCell;
use core::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;
use unicode_normalization::char::{canonical_combining_class, decompose_canonical, decompose_compatible};

/// Numbers with seven bits per byte
struct Numbers {
    data: Vec<u8>,
    at: usize,
}

impl Numbers {
    fn of(section: &str) -> Option<Numbers> {
        Some(Numbers { data: crate::intl_data::bytes(section)?, at: 0 })
    }

    fn next(&mut self) -> u32 {
        let (mut value, mut shift) = (0u32, 0);
        while let Some(&byte) = self.data.get(self.at) {
            self.at += 1;
            value |= ((byte & 127) as u32) << shift;
            shift += 7;
            if byte < 128 {
                break;
            }
        }
        value
    }

    fn signed(&mut self) -> i32 {
        let n = self.next() as i32;
        if n & 1 == 1 { -(n >> 1) - 1 } else { n >> 1 }
    }

    fn text(&mut self) -> Vec<u32> {
        (0..self.next()).map(|_| self.next()).collect()
    }
}

// --- Order ---

#[derive(Clone, Copy, Default, PartialEq)]
struct Weight {
    primary: u32,
    secondary: u16,
    tertiary: u16,
}

/// The distance between two weights of the root order, so that a language can put others there
const PRIMARY_STEP: u32 = 1 << 12;
const STEP: u16 = 1 << 5;
/// Ideographs: those that a language orders itself, then the rest
const HAN_LISTED: u32 = 0x0800_0000;
const HAN: u32 = 0x0801_0000;
const UNKNOWN: u32 = 0x0850_0000;

const IGNORED: u32 = 0;
const ACCENT: u32 = 1;
const PRIMARY: u32 = 2;
const SECONDARY: u32 = 3;
const TERTIARY: u32 = 4;
const EXPANSION: u32 = 6;

#[derive(Default, Clone)]
struct Order {
    /// The last primary weight of punctuation
    variable: u32,
    /// By code point
    single: Vec<(u32, Weight)>,
    latin: Vec<Option<Weight>>,
    /// Strings with a weight of their own, and what characters sort as
    strings: HashMap<Vec<u32>, Vec<Weight>>,
    /// Which characters begin such a string, or are in one
    starts: Vec<u32>,
    /// The scripts that come first, and where scripts begin
    groups: Vec<(u32, u32)>,
    letters: u32,
}

fn advance(last: Weight, relation: u32, primary: u32, step: u16) -> Weight {
    match relation {
        PRIMARY => Weight { primary: last.primary + primary, secondary: STEP, tertiary: STEP },
        SECONDARY => Weight { secondary: last.secondary + step, tertiary: STEP, ..last },
        TERTIARY => Weight { tertiary: last.tertiary + step, ..last },
        _ => last,
    }
}

impl Order {
    fn root() -> Option<Order> {
        let mut data = Numbers::of("collation/root")?;
        let mut order = Order { variable: data.next() * PRIMARY_STEP, ..Order::default() };
        let mut expansions = Vec::new();
        for _ in 0..data.next() {
            expansions.push((vec![data.next()], data.text()));
        }
        let mut last = Weight { primary: 0, secondary: STEP, tertiary: STEP };
        let (mut at, mut accent) = (0, 0x4000);
        for _ in 0..data.next() {
            let entry = data.next();
            let delta = entry >> 3;
            at += if delta & 1 == 1 { -((delta >> 1) as i32) - 1 } else { (delta >> 1) as i32 };
            let weight = match entry & 7 {
                IGNORED => Weight::default(),
                ACCENT => {
                    accent += 1;
                    Weight { primary: 0, secondary: accent, tertiary: STEP }
                }
                relation => {
                    last = advance(last, relation, PRIMARY_STEP, STEP);
                    last
                }
            };
            let parts = decomposed(at as u32);
            if parts.len() == 1 { order.single.push((at as u32, weight)) } else { order.define(parts, vec![weight]) }
        }
        order.single.sort_unstable_by_key(|e| e.0);
        order.latin = (0..0x250).map(|c| order.find(c)).collect();
        for (string, sorts_as) in expansions {
            order.expand(string, &sorts_as, false);
        }
        order.letters = order.weight(97).primary;
        Some(order)
    }

    /// The order of a language. The root order has what is not in it.
    fn tailored(&self, name: &str) -> Option<Order> {
        let mut data = Numbers::of(&format!("collation/{name}"))?;
        let mut order = self.clone();
        let mut last = Weight::default();
        for _ in 0..data.next() {
            let relation = data.next();
            if relation == EXPANSION {
                let (sorts_as, string) = (data.text(), data.text());
                order.expand(string, &sorts_as, data.next() == 1);
                continue;
            }
            match data.next() {
                0 => {}
                anchor => last = self.weight(anchor),
            }
            last = advance(last, relation, 1, 1);
            order.define(data.text(), vec![last]);
        }
        let mut at = 0x4e00;
        for i in 0..data.next() {
            at += data.signed();
            order.single.push((at as u32, Weight { primary: HAN_LISTED + i, secondary: STEP, tertiary: STEP }));
        }
        order.single.sort_unstable_by_key(|e| e.0);
        for _ in 0..data.next() {
            let (first, last) = (data.next(), data.next());
            order.groups.push(match first {
                0x4e00 => (HAN_LISTED, UNKNOWN - 1),
                _ => (self.weight(first).primary, self.weight(last).primary + PRIMARY_STEP - 1),
            });
        }
        Some(order)
    }

    fn define(&mut self, string: Vec<u32>, weights: Vec<Weight>) {
        if !self.starts.contains(&string[0]) {
            self.starts.push(string[0]);
            self.starts.sort_unstable();
        }
        self.strings.insert(string, weights);
    }

    fn expand(&mut self, string: Vec<u32>, sorts_as: &[u32], is_upper: bool) {
        let mut weights: Vec<_> = sorts_as.iter().map(|&c| self.weight(c)).collect();
        for weight in &mut weights {
            weight.secondary += 1;
            weight.tertiary += is_upper as u16 * STEP;
        }
        self.define(string, weights);
    }

    fn find(&self, c: u32) -> Option<Weight> {
        match self.latin.get(c as usize) {
            Some(&weight) => weight,
            None => self.single.binary_search_by_key(&c, |e| e.0).ok().map(|i| self.single[i].1),
        }
    }

    fn weight(&self, c: u32) -> Weight {
        self.find(c).unwrap_or_else(|| {
            let primary = match c {
                0x4e00..=0x9fff => HAN + c - 0x4e00,
                0xfa0e | 0xfa0f | 0xfa11 | 0xfa13 | 0xfa14 | 0xfa1f | 0xfa21 | 0xfa23 | 0xfa24 | 0xfa27..=0xfa29 => HAN + c - 0xfa0e + 0x5200,
                0x3400..=0x4dbf => HAN + c - 0x3400 + 0x6000,
                0x20000..=0x3ffff => HAN + c - 0x20000 + 0x8000,
                _ => UNKNOWN + c,
            };
            Weight { primary, secondary: STEP, tertiary: STEP }
        })
    }

    /// The primary weight after some scripts moved to the front
    fn reordered(&self, primary: u32) -> u32 {
        if primary < self.letters || self.groups.is_empty() {
            return primary;
        }
        let mut offset = self.letters;
        for &(first, last) in &self.groups {
            if (first..=last).contains(&primary) {
                return offset + primary - first;
            }
            offset += last - first + 1;
        }
        // Later than all of the groups
        offset + primary
    }
}

fn decomposed(c: u32) -> Vec<u32> {
    let mut out = Vec::new();
    decompose_canonical(char::from_u32(c).unwrap_or('\u{fffd}'), |c| out.push(c as u32));
    out
}

pub struct Options {
    /// 0 base, 1 accent, 2 case, 3 variant
    pub sensitivity: u32,
    pub ignores_punctuation: bool,
    pub numeric: bool,
    /// 0 as in the order, 1 upper, 2 lower
    pub case_first: u32,
}

/// The value of a decimal digit, which has ten of its kind in a row
fn digit_value(c: u32) -> Option<u32> {
    if c < 128 {
        return (48..58).contains(&c).then(|| c - 48);
    }
    if !char::from_u32(c)?.is_numeric() {
        return None;
    }
    let mut kind = String::new();
    decompose_compatible(char::from_u32(c)?, |c| kind.push(c));
    let mut parts = kind.chars();
    parts.next()?.to_digit(10).filter(|_| parts.next().is_none())
}

fn is_upper(c: u32) -> bool {
    char::from_u32(c).is_some_and(char::is_uppercase)
}

/// The weights of a string, and whether each is of an uppercase letter
fn weights(order: &Order, units: &[u16], options: &Options) -> Vec<(Weight, bool)> {
    let mut chars: Vec<u32> = Vec::with_capacity(units.len());
    if units.iter().all(|&u| u < 128) {
        chars.extend(units.iter().map(|&u| u as u32));
    } else {
        for c in char::decode_utf16(units.iter().copied()) {
            decompose_canonical(c.unwrap_or('\u{fffd}'), |c| chars.push(c as u32));
        }
        // Canonical order of the marks
        let class = |c: u32| char::from_u32(c).map_or(0, canonical_combining_class);
        let mut i = 0;
        while i < chars.len() {
            let start = i;
            while i < chars.len() && chars[i] >= 0x300 && class(chars[i]) != 0 {
                i += 1;
            }
            chars[start..i].sort_by_key(|&c| class(c));
            i += (i == start) as usize;
        }
        // Thai and Lao write some vowels before the consonant that they belong to
        for i in 1..chars.len() {
            if matches!(chars[i - 1], 0xe40..=0xe44 | 0xec0..=0xec4) && matches!(chars[i], 0xe01..=0xe2e | 0xe81..=0xeae | 0xedc..=0xedf)
                && (i < 2 || !matches!(chars[i - 2], 0xe40..=0xe44 | 0xec0..=0xec4)) {
                chars.swap(i - 1, i);
            }
        }
    }
    let mut out = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if options.numeric && digit_value(c).is_some() {
            let mut digits = Vec::new();
            while let Some(value) = chars.get(i).and_then(|&c| digit_value(c)) {
                if value != 0 || !digits.is_empty() {
                    digits.push(value);
                }
                i += 1;
            }
            out.push((order.weight(48), false));
            let mut add = |primary| out.push((Weight { primary, secondary: STEP, tertiary: STEP }, false));
            add(1 + digits.len() as u32);
            digits.into_iter().for_each(|d| add(1 + d));
            continue;
        }
        let mut found = None;
        if order.starts.binary_search(&c).is_ok() {
            // The longest string that begins here
            let mut end = (i + 4).min(chars.len());
            while end > i && found.is_none() {
                found = order.strings.get(&chars[i..end]).map(|w| (w, end));
                end -= 1;
            }
            // A mark can belong to the letter with another one between them
            if found.is_none_or(|f| f.1 == i + 1) {
                let class = |c: u32| char::from_u32(c).map_or(0, canonical_combining_class);
                let mut k = i + 1;
                while k < chars.len() && class(chars[k]) != 0 {
                    if let Some(w) = order.strings.get(&[c, chars[k]][..]).filter(|_| class(chars[k - 1]) != class(chars[k])) {
                        chars[i + 1..=k].rotate_right(1);
                        found = Some((w, i + 2));
                        break;
                    }
                    k += 1;
                }
            }
        }
        let upper = is_upper(c);
        if let Some((list, end)) = found {
            out.extend(list.iter().map(|&w| (w, upper)));
            i = end;
            continue;
        }
        i += 1;
        if order.find(c).is_none() {
            // Another form of some characters
            let mut parts = Vec::new();
            decompose_compatible(char::from_u32(c).unwrap_or('\u{fffd}'), |c| parts.push(c as u32));
            if parts.len() > 1 {
                out.extend(parts.into_iter().map(|p| {
                    let weight = order.weight(p);
                    (Weight { tertiary: weight.tertiary + 1, ..weight }, is_upper(p))
                }));
                continue;
            }
        }
        out.push((order.weight(c), upper));
    }
    if options.ignores_punctuation {
        // Along with the marks on it
        let mut after = false;
        out.retain(|(w, _)| {
            if w.primary != 0 {
                after = w.primary <= order.variable && w.primary >= PRIMARY_STEP;
            }
            !after
        });
    }
    out
}

thread_local! {
    static ORDERS: RefCell<Vec<(String, Rc<Order>)>> = const { RefCell::new(Vec::new()) };
    static BREAKS: RefCell<Option<Rc<Breaks>>> = const { RefCell::new(None) };
}

fn order_of(name: &str) -> Rc<Order> {
    let known = |name: &str| ORDERS.with(|o| o.borrow().iter().find(|e| e.0 == name).map(|e| e.1.clone()));
    if let Some(order) = known(name) {
        return order;
    }
    let order = if name == "root" {
        Rc::new(Order::root().unwrap_or_default())
    } else {
        let root = order_of("root");
        root.tailored(name).map_or(root, Rc::new)
    };
    ORDERS.with(|o| o.borrow_mut().push((name.into(), order.clone())));
    order
}

pub fn compare(name: &str, a: &[u16], b: &[u16], options: &Options) -> Ordering {
    if a == b {
        return Ordering::Equal;
    }
    let order = order_of(name);
    let (a, b) = (weights(&order, a, options), weights(&order, b, options));
    // Weights of zero don't count at their level
    fn by<'a, T: Ord, F: Fn(&(Weight, bool)) -> Option<T> + Copy>(a: &'a [(Weight, bool)], b: &'a [(Weight, bool)], f: F) -> Ordering {
        a.iter().filter_map(f).cmp(b.iter().filter_map(f))
    }
    let mut result = by(&a, &b, |(w, _)| (w.primary != 0).then(|| order.reordered(w.primary)));
    if options.sensitivity & 1 == 1 {
        result = result.then_with(|| by(&a, &b, |(w, _)| (w.secondary != 0).then_some(w.secondary)));
    }
    if options.sensitivity >= 2 && (options.sensitivity == 2 || options.case_first != 0) {
        let upper_first = options.case_first == 1;
        result = result.then_with(|| by(&a, &b, |&(w, upper)| (w.primary != 0).then_some(upper != upper_first)));
    }
    if options.sensitivity == 3 {
        result = result.then_with(|| by(&a, &b, |(w, _)| (w.tertiary != 0).then_some(w.tertiary)));
    }
    result
}

// --- Boundaries ---

/// Where each class of characters begins: graphemes, words, sentences, and the clusters of Indian scripts
struct Breaks([Vec<(u32, u8)>; 4]);

impl Breaks {
    fn load() -> Rc<Breaks> {
        BREAKS.with(|b| b.borrow_mut().get_or_insert_with(|| {
            let mut data = Numbers::of("segment/breaks").unwrap_or(Numbers { data: Vec::new(), at: 0 });
            Rc::new(Breaks(core::array::from_fn(|_| {
                let mut at = 0;
                let mut runs = vec![(0, 0)];
                for _ in 0..data.next() {
                    at += data.next();
                    runs.push((at, data.next() as u8));
                }
                runs
            })))
        }).clone())
    }

    fn class(&self, table: usize, c: u32) -> u8 {
        let runs = &self.0[table];
        runs[runs.partition_point(|r| r.0 <= c) - 1].1
    }
}

/// The ends of the segments of a text. For words, whether each is one follows.
pub fn segments(kind: u32, units: &[u16]) -> Vec<(u32, bool)> {
    let breaks = Breaks::load();
    let mut at = 0;
    let chars: Vec<(u32, u32)> = char::decode_utf16(units.iter().copied()).map(|c| {
        let c = c.map_or_else(|e| e.unpaired_surrogate() as u32, |c| c as u32);
        let start = at;
        at += 1 + (c > 0xffff) as u32;
        (c, start)
    }).collect();
    let classes: Vec<u8> = chars.iter().map(|c| breaks.class(kind as usize, c.0)).collect();
    let is_boundary = match kind {
        0 => graphemes(&classes, &chars.iter().map(|c| if c.0 == 0x200c { 9 } else { breaks.class(3, c.0) }).collect::<Vec<_>>()),
        1 => words(&classes, &chars),
        _ => sentences(&classes),
    };
    let mut out = Vec::new();
    let mut is_word = false;
    for i in 0..chars.len() {
        if i > 0 && is_boundary[i] {
            out.push((chars[i].1, is_word));
            is_word = false;
        }
        is_word |= matches!(classes[i], word::NUMERIC | word::COMPLEX | word::KATAKANA | word::HEBREW | word::IDEOGRAPHIC | word::LETTER | word::HANGUL);
    }
    if at > 0 {
        out.push((at, is_word));
    }
    out
}

fn graphemes(classes: &[u8], conjunct: &[u8]) -> Vec<bool> {
    const CR: u8 = 1;
    const LF: u8 = 2;
    const ZWJ: u8 = 3;
    const PREPEND: u8 = 4;
    const EXTEND: u8 = 5;
    const CONTROL: u8 = 6;
    const REGIONAL: u8 = 7;
    const SPACING: u8 = 8;
    const PICTOGRAPHIC: u8 = 9;
    const L: u8 = 10;
    const V: u8 = 11;
    const T: u8 = 12;
    const LV: u8 = 13;
    const LVT: u8 = 14;
    let is_control = |c| matches!(c, CR | LF | CONTROL);
    // Whether a pictograph is before, how many regional indicators, and a consonant (1) with a linker (2)
    let (mut pictograph, mut regional, mut consonant) = (false, 0, 0);
    let mut out = Vec::with_capacity(classes.len());
    for (i, &c) in classes.iter().enumerate() {
        let before = if i == 0 { CONTROL } else { classes[i - 1] };
        out.push(match (before, c) {
            (CR, LF) => false,
            _ if is_control(before) || is_control(c) => true,
            (_, EXTEND | ZWJ | SPACING) | (PREPEND, _) => false,
            (L, L | V | LV | LVT) | (LV | V, V | T) | (LVT | T, T) => false,
            (ZWJ, PICTOGRAPHIC) if pictograph => false,
            (REGIONAL, REGIONAL) => regional % 2 == 0,
            _ => !(consonant == 2 && conjunct[i] == 2),
        });
        pictograph = c == PICTOGRAPHIC || (pictograph && (c == EXTEND || (c == ZWJ && before != ZWJ)));
        regional = if c == REGIONAL { regional + 1 } else { 0 };
        consonant = match conjunct[i] {
            2 => 1,
            1 if consonant > 0 => 2,
            0 if c == EXTEND || c == ZWJ => consonant,
            _ => 0,
        };
    }
    out
}

mod word {
    pub const CR: u8 = 1;
    pub const LF: u8 = 2;
    pub const NEWLINE: u8 = 3;
    pub const ZWJ: u8 = 4;
    pub const NUMERIC: u8 = 5;
    pub const COMPLEX: u8 = 6;
    pub const EXTEND: u8 = 7;
    pub const FORMAT: u8 = 8;
    pub const KATAKANA: u8 = 9;
    pub const HEBREW: u8 = 10;
    pub const REGIONAL: u8 = 11;
    pub const IDEOGRAPHIC: u8 = 12;
    pub const LETTER: u8 = 13;
    pub const MID_LETTER: u8 = 14;
    pub const MID_NUMBER: u8 = 15;
    pub const MID_BOTH: u8 = 16;
    pub const SINGLE: u8 = 17;
    pub const DOUBLE: u8 = 18;
    pub const CONNECTOR: u8 = 19;
    pub const SPACE: u8 = 20;
    pub const PICTOGRAPHIC: u8 = 21;
    pub const HANGUL: u8 = 22;
}

fn words(classes: &[u8], chars: &[(u32, u32)]) -> Vec<bool> {
    use word::*;
    let is_skipped = |c| matches!(c, EXTEND | FORMAT | ZWJ);
    let is_newline = |c| matches!(c, CR | LF | NEWLINE);
    let is_letter = |c| matches!(c, LETTER | HEBREW);
    // The last two characters that count, and how many regional indicators
    let (mut before, mut second, mut regional) = (0, 0, 0);
    let mut out = Vec::with_capacity(classes.len());
    for (i, &c) in classes.iter().enumerate() {
        let direct = if i == 0 { NEWLINE } else { classes[i - 1] };
        let next = || classes[i + 1..].iter().copied().find(|&c| !is_skipped(c)).unwrap_or(0);
        out.push(match (direct, c) {
            (CR, LF) => false,
            _ if is_newline(direct) || is_newline(c) => true,
            (SPACE, SPACE) => false,
            _ if is_skipped(c) => false,
            // Letters like Ⓜ are pictographs too
            (ZWJ, _) if c == PICTOGRAPHIC || matches!(chars[i].0, 0x24c2 | 0x2139 | 0x1f170..=0x1f189) => false,
            _ => match (before, c) {
                (LETTER | HEBREW, LETTER | HEBREW | NUMERIC) | (NUMERIC, LETTER | HEBREW | NUMERIC) => false,
                (HEBREW, SINGLE) => false,
                (LETTER | HEBREW, MID_LETTER | MID_BOTH | SINGLE) => !is_letter(next()),
                (MID_LETTER | MID_BOTH | SINGLE, LETTER | HEBREW) if is_letter(second) => false,
                (HEBREW, DOUBLE) => next() != HEBREW,
                (DOUBLE, HEBREW) => second != HEBREW,
                (NUMERIC, MID_NUMBER | MID_BOTH | SINGLE) => next() != NUMERIC,
                (MID_NUMBER | MID_BOTH | SINGLE, NUMERIC) => second != NUMERIC,
                (KATAKANA, KATAKANA) | (COMPLEX, COMPLEX) | (HANGUL, HANGUL) => false,
                (LETTER | HEBREW | NUMERIC | KATAKANA | CONNECTOR, CONNECTOR) => false,
                (CONNECTOR, LETTER | HEBREW | NUMERIC | KATAKANA) => false,
                (REGIONAL, REGIONAL) => regional % 2 == 0,
                _ => true,
            },
        });
        if !is_skipped(c) || is_newline(direct) {
            second = before;
            before = c;
            regional = if c == REGIONAL { regional + 1 } else { 0 };
        }
    }
    out
}

fn sentences(classes: &[u8]) -> Vec<bool> {
    const CR: u8 = 1;
    const LF: u8 = 2;
    const SEPARATOR: u8 = 3;
    const EXTEND: u8 = 4;
    const NUMERIC: u8 = 5;
    const FORMAT: u8 = 6;
    const SPACE: u8 = 7;
    const LOWER: u8 = 8;
    const UPPER: u8 = 9;
    const LETTER: u8 = 10;
    const A_TERM: u8 = 11;
    const CONTINUE: u8 = 12;
    const S_TERM: u8 = 13;
    const CLOSE: u8 = 14;
    let is_separator = |c| matches!(c, CR | LF | SEPARATOR);
    let is_skipped = |c| matches!(c, EXTEND | FORMAT);
    // The end of a sentence that may be before: its class, and whether closing marks (1) or spaces (2) follow
    let mut end: Option<(u8, u8)> = None;
    let (mut before, mut second) = (0, 0);
    let mut out = Vec::with_capacity(classes.len());
    for (i, &c) in classes.iter().enumerate() {
        let direct = if i == 0 { 0 } else { classes[i - 1] };
        out.push(match end {
            _ if direct == CR && c == LF => false,
            _ if is_separator(direct) => true,
            _ if is_skipped(c) => false,
            None => false,
            Some((term, stage)) => {
                let continues = || classes[i..].iter().copied().find(|&c| {
                    is_separator(c) || matches!(c, LOWER | UPPER | LETTER | A_TERM | S_TERM)
                }) == Some(LOWER);
                match c {
                    NUMERIC if term == A_TERM && stage == 0 => false,
                    UPPER if term == A_TERM && stage == 0 && matches!(second, UPPER | LOWER) => false,
                    CONTINUE | A_TERM | S_TERM | SPACE | CR | LF | SEPARATOR => false,
                    CLOSE if stage < 2 => false,
                    _ => term != A_TERM || !continues(),
                }
            }
        });
        if is_skipped(c) && i > 0 && !is_separator(direct) {
            continue;
        }
        end = match (c, end) {
            (A_TERM | S_TERM, _) => Some((c, 0)),
            (CLOSE, Some((term, stage))) if stage < 2 => Some((term, 1)),
            (SPACE, Some((term, _))) => Some((term, 2)),
            _ => None,
        };
        second = before;
        before = c;
    }
    out
}

// --- Case ---

/// Prepares a text for a change of case in Turkish, Azeri or Lithuanian, whose `i` differs
pub fn locale_case(units: &[u16], language: &str, to_upper: bool) -> Vec<u16> {
    const DOT: char = '\u{307}';
    let text: Vec<Result<char, u16>> = char::decode_utf16(units.iter().copied()).map(|c| c.map_err(|e| e.unpaired_surrogate())).collect();
    // The class of the first mark after `i` that is above or no mark, and the mark
    let above = |i: usize| text[i + 1..].iter().map(|c| c.map_or((0, 'x'), |c| (canonical_combining_class(c), c))).find(|c| c.0 == 0 || c.0 == 230);
    let mut out: Vec<Result<char, u16>> = Vec::with_capacity(text.len());
    // Whether the dot of a letter before is still to come
    let mut dotted = false;
    let is_dotted = |c: char| "ij\u{12f}\u{249}\u{268}\u{29d}\u{2b2}\u{3f3}\u{456}\u{458}\u{1d62}\u{1d96}\u{1da4}\u{1da8}\u{1e2d}\u{1ecb}\u{2071}\u{2148}\u{2149}\u{2c7c}"
        .contains(c) || (0x1d422..=0x1d693).contains(&(c as u32)) && matches!((c as u32 - 0x1d422) % 52, 0 | 1);
    for (i, &unit) in text.iter().enumerate() {
        let Ok(c) = unit else {
            dotted = false;
            out.push(unit);
            continue;
        };
        let class = canonical_combining_class(c);
        match (language, to_upper, c) {
            ("lt", true, DOT) if dotted => {
                dotted = false;
                continue;
            }
            ("lt", true, _) => out.push(Ok(c)),
            ("lt", false, 'I' | 'J' | '\u{12e}') if above(i).is_some_and(|m| m.0 == 230) => out.extend([Ok(c), Ok(DOT)]),
            ("lt", false, '\u{cc}') => out.extend(['i', DOT, '\u{300}'].map(Ok)),
            ("lt", false, '\u{cd}') => out.extend(['i', DOT, '\u{301}'].map(Ok)),
            ("lt", false, '\u{128}') => out.extend(['i', DOT, '\u{303}'].map(Ok)),
            ("tr" | "az", true, 'i') => out.push(Ok('\u{130}')),
            ("tr" | "az", false, '\u{130}') => out.push(Ok('i')),
            ("tr" | "az", false, 'I') => {
                dotted = above(i).is_some_and(|m| m.1 == DOT);
                out.push(Ok(if dotted { 'i' } else { '\u{131}' }));
                continue;
            }
            ("tr" | "az", false, DOT) if dotted => {
                dotted = false;
                continue;
            }
            _ => out.push(Ok(c)),
        }
        if class == 0 || class == 230 {
            dotted = language == "lt" && to_upper && is_dotted(c);
        }
    }
    let mut result = Vec::with_capacity(units.len());
    for c in out {
        match c {
            Ok(c) => result.extend(c.encode_utf16(&mut [0; 2]).iter()),
            Err(unit) => result.push(unit),
        }
    }
    result
}
