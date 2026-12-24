//! Language tags after UTS 35: their syntax, canonical form and likely subtags.

use crate::locale_data::{
    CALENDARS, COLLATIONS, HOUR_CYCLES, LANGUAGE_ALIASES, LIKELY_SUBTAGS, NUMBERING_SYSTEMS, REGION_ALIASES, REGION_ZONES, SCRIPT_DIRECTION, SPECIAL_ALIASES,
    SUBDIVISION_ALIASES, SUPPORTED_VALUES, WEEK, ZONE_ALIASES,
};

/// The value of `key` in a text of the form ` key=value key=value `
fn lookup(table: &'static str, key: &str) -> Option<&'static str> {
    let start = table.find(&format!(" {key}="))? + key.len() + 2;
    let rest = &table[start..];
    Some(&rest[..rest.find(' ')?])
}

/// `language ["-" script] ["-" region] *("-" variant)`
#[derive(Clone, Default, PartialEq, Debug)]
pub struct LanguageId {
    pub language: String,
    pub script: String,
    pub region: String,
    pub variants: Vec<String>,
}

fn is_alpha(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_alphabetic())
}
fn is_digit(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit())
}
fn is_language(s: &str) -> bool {
    is_alpha(s) && matches!(s.len(), 2 | 3 | 5..=8)
}
fn is_script(s: &str) -> bool {
    s.len() == 4 && is_alpha(s)
}
fn is_region(s: &str) -> bool {
    (s.len() == 2 && is_alpha(s)) || (s.len() == 3 && is_digit(s))
}
fn is_variant(s: &str) -> bool {
    matches!(s.len(), 5..=8) || (s.len() == 4 && s.as_bytes()[0].is_ascii_digit())
}
fn title(s: &str) -> String {
    s[..1].to_ascii_uppercase() + &s[1..]
}

impl LanguageId {
    /// Takes the identifier from the start of `parts`, which are in lower case.
    fn parse(parts: &mut &[&str]) -> Option<LanguageId> {
        let mut take = |test: fn(&str) -> bool| match parts.first() {
            Some(first) if test(first) => {
                *parts = &parts[1..];
                Some(*first)
            }
            _ => None,
        };
        let language = take(is_language)?.to_string();
        let script = take(is_script).map(title).unwrap_or_default();
        let region = take(is_region).map(|r| r.to_ascii_uppercase()).unwrap_or_default();
        let mut variants: Vec<String> = Vec::new();
        while let Some(variant) = take(is_variant) {
            if variants.iter().any(|v| v == variant) {
                return None;
            }
            variants.push(variant.to_string());
        }
        Some(LanguageId { language, script, region, variants })
    }

    pub fn to_tag(&self) -> String {
        let mut tag = self.language.clone();
        for part in [&self.script, &self.region].into_iter().chain(&self.variants) {
            if !part.is_empty() {
                tag.push('-');
                tag.push_str(part);
            }
        }
        tag
    }

    /// Replaces the language and fills the empty fields from an alias
    fn replace_language(&mut self, alias: &str) {
        let mut parts = alias.split('-');
        self.language = parts.next().unwrap_or("und").to_string();
        for part in parts {
            let field = if part.len() == 4 { &mut self.script } else { &mut self.region };
            if field.is_empty() {
                *field = part.to_string();
            }
        }
    }

    fn canonicalize(&mut self) {
        if !self.variants.is_empty() {
            // `arm-arevmda` is `hy-arevmda`
            if let Some(alias) = lookup(LANGUAGE_ALIASES, &self.language).filter(|a| !a.contains('-')) {
                self.language = alias.to_string();
            }
        }
        let special = |key: &str| lookup(SPECIAL_ALIASES, key);
        if let Some(i) = (0..self.variants.len()).find(|&i| special(&format!("{}-{}", self.language, self.variants[i])).is_some()) {
            let variant = self.variants.remove(i);
            self.replace_language(special(&format!("{}-{variant}", self.language)).unwrap_or("und"));
        }
        if self.language == "sgn" && !self.region.is_empty() {
            if let Some(alias) = special(&format!("sgn-{}", self.region)) {
                self.region.clear();
                self.replace_language(alias);
            }
        }
        if let Some(alias) = lookup(LANGUAGE_ALIASES, &self.language) {
            self.replace_language(alias);
        }
        if self.script == "Qaai" {
            self.script = "Zinh".to_string();
        }
        if let Some(choices) = lookup(REGION_ALIASES, &self.region) {
            let id = LanguageId { language: self.language.clone(), script: self.script.clone(), ..Default::default() };
            let likely = id.maximize().region;
            let choice = choices.split(',').find(|c| *c == likely);
            self.region = choice.or(choices.split(',').next()).unwrap_or("").to_string();
        }
        if self.variants.iter().any(|v| v == "heploc") {
            self.variants.retain(|v| v != "hepburn" && v != "alalc97");
        }
        for variant in &mut self.variants {
            match variant.as_str() {
                "heploc" => *variant = "alalc97".to_string(),
                "polytoni" => *variant = "polyton".to_string(),
                "aaland" if self.region.is_empty() => {
                    self.region = "AX".to_string();
                    variant.clear();
                }
                "arevela" | "arevmda" | "aaland" => variant.clear(),
                _ => {}
            }
        }
        self.variants.retain(|v| !v.is_empty());
        self.variants.sort();
        self.variants.dedup();
    }

    /// Adds the likely subtags. An identifier that nothing is known about stays the same.
    pub fn maximize(&self) -> LanguageId {
        let language = self.language.as_str();
        if language != "und" && !self.script.is_empty() && !self.region.is_empty() {
            return self.clone();
        }
        let script = if self.script == "Zzzz" { "" } else { self.script.as_str() };
        let region = if self.region == "ZZ" { "" } else { self.region.as_str() };
        let mut result = self.clone();
        result.script = script.to_string();
        result.region = region.to_string();
        let keys = [
            (language == "und" && !script.is_empty() && !region.is_empty()).then(|| format!("und-{script}-{region}")),
            (!script.is_empty()).then(|| format!("{language}-{script}")),
            (!region.is_empty()).then(|| format!("{language}-{region}")),
            Some(language.to_string()).filter(|_| language != "und"),
        ];
        let known = keys.into_iter().flatten().find_map(|key| lookup(LIKELY_SUBTAGS, &key));
        let known = match known {
            Some(known) => known,
            None if language == "und" => "en-Latn-US",
            None if self.region == "ZZ" || self.script == "Zzzz" => return result,
            None => return self.clone(),
        };
        let mut parts = known.split('-');
        let mut fill = |field: &mut String| {
            let part = parts.next().unwrap_or("");
            if field.is_empty() || field == "und" {
                *field = part.to_string();
            }
        };
        fill(&mut result.language);
        fill(&mut result.script);
        fill(&mut result.region);
        result
    }

    /// Removes the subtags that `maximize` would add again
    pub fn minimize(&self) -> LanguageId {
        let max = self.maximize();
        let (script, region) = (max.script.clone(), max.region.clone());
        let trials = [(String::new(), String::new()), (String::new(), region), (script, String::new())];
        for (script, region) in trials {
            let trial = LanguageId { script, region, ..max.clone() };
            if trial.maximize() == max {
                return trial;
            }
        }
        max
    }
}

/// Appends `-key-value` for each keyword in the order of the keys. The first of several equal keys counts.
fn push_keywords(out: &mut String, mut keywords: Vec<(&str, String)>) {
    keywords.sort_by(|a, b| a.0.cmp(b.0));
    keywords.dedup_by(|b, a| a.0 == b.0);
    for (key, value) in keywords {
        out.push('-');
        out.push_str(key);
        if !value.is_empty() {
            out.push('-');
            out.push_str(&value);
        }
    }
}

/// The canonical value of a keyword of the `u` extension
pub fn canonical_type(key: &str, value: &str) -> String {
    let alias = match (key, value) {
        (_, "true") => Some(""),
        ("kb" | "kc" | "kh" | "kk" | "kn", "yes") => Some(""),
        ("ca", "ethiopic-amete-alem") => Some("ethioaa"),
        ("ca", "islamicc") => Some("islamic-civil"),
        ("ks", "primary") => Some("level1"),
        ("ks", "tertiary") => Some("level3"),
        ("ms", "imperial") => Some("uksystem"),
        ("rg" | "sd", _) => lookup(SUBDIVISION_ALIASES, value),
        ("tz", _) => lookup(ZONE_ALIASES, value),
        _ => None,
    };
    alias.unwrap_or(value).to_string()
}

fn canonical_extension(singleton: &str, mut parts: &[&str]) -> Option<String> {
    let mut out = singleton.to_string();
    let mut keywords = Vec::new();
    match singleton {
        "u" => {
            let is_key = |p: &str| p.len() == 2;
            let count = parts.iter().take_while(|p| !is_key(p)).count();
            let mut attributes = parts[..count].to_vec();
            attributes.sort_unstable();
            attributes.dedup();
            for attribute in attributes {
                out.push('-');
                out.push_str(attribute);
            }
            parts = &parts[count..];
            while let Some(key) = parts.first() {
                if !key.as_bytes()[1].is_ascii_alphabetic() {
                    return None;
                }
                let count = parts[1..].iter().take_while(|p| !is_key(p)).count();
                keywords.push((*key, canonical_type(key, &parts[1..1 + count].join("-"))));
                parts = &parts[1 + count..];
            }
        }
        "t" => {
            let is_key = |p: &str| p.len() == 2 && p.as_bytes()[0].is_ascii_alphabetic() && p.as_bytes()[1].is_ascii_digit();
            if !is_key(parts[0]) {
                let mut id = LanguageId::parse(&mut parts)?;
                id.canonicalize();
                out.push('-');
                out.push_str(&id.to_tag().to_ascii_lowercase());
            }
            while let Some(key) = parts.first() {
                let count = parts[1..].iter().take_while(|p| p.len() > 2).count();
                if !is_key(key) || count == 0 {
                    return None;
                }
                let value = parts[1..1 + count].join("-");
                let value = match (*key, value.as_str()) {
                    ("d0", "name") => "charname".to_string(),
                    ("m0", "names") => "prprname".to_string(),
                    _ => value,
                };
                if keywords.iter().any(|(k, _)| k == key) {
                    return None;
                }
                keywords.push((*key, value));
                parts = &parts[1 + count..];
            }
        }
        _ => {
            out.push('-');
            out.push_str(&parts.join("-"));
        }
    }
    push_keywords(&mut out, keywords);
    Some(out)
}

/// The canonical form of a language tag, or `None` for an invalid one
pub fn canonicalize(tag: &str) -> Option<String> {
    let tag = tag.to_ascii_lowercase();
    let all: Vec<&str> = tag.split('-').collect();
    if !all.iter().all(|p| matches!(p.len(), 1..=8) && p.bytes().all(|b| b.is_ascii_alphanumeric())) {
        return None;
    }
    let mut parts = &all[..];
    let mut id = LanguageId::parse(&mut parts)?;
    let mut extensions: Vec<String> = Vec::new();
    let mut private = String::new();
    while let Some(singleton) = parts.first() {
        if singleton.len() != 1 {
            return None;
        }
        if *singleton == "x" {
            if parts.len() == 1 {
                return None;
            }
            private = format!("-{}", parts.join("-"));
            break;
        }
        let count = parts[1..].iter().take_while(|p| p.len() > 1).count();
        if count == 0 || extensions.iter().any(|e| e.starts_with(singleton)) {
            return None;
        }
        extensions.push(canonical_extension(singleton, &parts[1..1 + count])?);
        parts = &parts[1 + count..];
    }
    id.canonicalize();
    extensions.sort();
    let mut out = id.to_tag();
    for extension in extensions {
        out.push('-');
        out.push_str(&extension);
    }
    Some(out + &private)
}

/// `Intl.Locale.prototype.maximize` and `minimize` for a canonical tag
pub fn change_likely_subtags(tag: &str, add: bool) -> String {
    let end = tag.as_bytes().windows(3).position(|w| w[0] == b'-' && w[2] == b'-').unwrap_or(tag.len());
    let lower = tag[..end].to_ascii_lowercase();
    let parts: Vec<&str> = lower.split('-').collect();
    match LanguageId::parse(&mut &parts[..]) {
        Some(id) => (if add { id.maximize() } else { id.minimize() }).to_tag() + &tag[end..],
        None => tag.to_string(),
    }
}

/// An entry of the tables that intl.js reads
pub fn data(table: &str, key: &str) -> Option<String> {
    let table = match table {
        "week" => WEEK,
        "hourCycles" => HOUR_CYCLES,
        "calendars" => CALENDARS,
        "zones" => REGION_ZONES,
        "direction" => SCRIPT_DIRECTION,
        "numberingSystems" => NUMBERING_SYSTEMS,
        "collations" => COLLATIONS,
        "values" if key == "timeZone" => {
            let names = crate::time_data::ZONE_NAMES.iter().enumerate();
            let mut primary: Vec<&str> = names.filter(|(i, zone)| zone.1 as usize == *i).map(|(_, zone)| zone.0).collect();
            primary.sort_unstable();
            return Some(primary.join(","));
        }
        "values" => SUPPORTED_VALUES,
        _ => return None,
    };
    lookup(table, key).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each line of the file has a tag, its canonical form, and that with the likely subtags added and removed.
    #[test]
    fn matches_icu() {
        let Ok(path) = std::env::var("LOCALE_CASES") else { return };
        let text = std::fs::read_to_string(path).unwrap();
        let mut wrong = 0;
        for line in text.lines() {
            let fields: Vec<&str> = line.split('\t').collect();
            let canonical = canonicalize(fields[0]);
            let ours = match &canonical {
                Some(c) => format!("{c}\t{}\t{}", change_likely_subtags(c, true), change_likely_subtags(c, false)),
                None => "invalid".to_string(),
            };
            let expected = fields[1..].join("\t");
            if ours != expected {
                wrong += 1;
                if wrong <= 40 {
                    println!("{}\n  ours {ours}\n  icu  {expected}", fields[0]);
                }
            }
        }
        assert_eq!(wrong, 0, "of {}", text.lines().count());
    }

    #[test]
    fn canonical_forms() {
        for (tag, expected) in [
            ("EN-latn-us", Some("en-Latn-US")),
            ("sh", Some("sr-Latn")),
            ("cmn-hans-cn", Some("zh-Hans-CN")),
            ("sgn-gr", Some("gss")),
            ("ru-172", Some("ru-RU")),
            ("hy-su", Some("hy-AM")),
            ("ja-latn-hepburn-heploc", Some("ja-Latn-alalc97")),
            ("en-u-kn-true-ca-islamicc", Some("en-u-ca-islamic-civil-kn")),
            ("en-t-iw-m0-names", Some("en-t-he-m0-prprname")),
            ("de-x-U-CO", Some("de-x-u-co")),
            ("en-u", None),
            ("x-private", None),
            ("zh-min", None),
            ("en-a-bb-a-cc", None),
        ] {
            assert_eq!(canonicalize(tag).as_deref(), expected, "{tag}");
        }
    }
}
