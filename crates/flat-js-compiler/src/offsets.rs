use oxc_ast::ast::Comment;
use oxc_span::Span;

/// Recover punctuation and leading trivia that are outside an Oxc node's span.
#[derive(Clone, Copy)]
pub(crate) struct Source<'a> {
    pub text: &'a str,
    pub comments: &'a [Comment],
}
fn whitespace(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}
impl Source<'_> {
    pub fn before(self, pos: u32) -> u32 {
        let mut at = self.text[..pos as usize].trim_end_matches(whitespace).len() as u32;
        let limit = self.comments.partition_point(|c| c.span.end <= pos);
        for c in self.comments[..limit].iter().rev() {
            if c.span.end < at {
                break;
            }
            at = self.text[..c.span.start as usize]
                .trim_end_matches(whitespace)
                .len() as u32;
        }
        at
    }
    pub fn after(self, pos: u32) -> u32 {
        let skip = |p: u32| {
            (self.text.len() - self.text[p as usize..].trim_start_matches(whitespace).len()) as u32
        };
        let mut at = skip(pos);
        let first = self.comments.partition_point(|c| c.span.start < pos);
        for c in &self.comments[first..] {
            if c.span.start != at {
                break;
            }
            at = skip(c.span.end);
        }
        at
    }
    pub fn assignment_target(self, start: u32, right: u32, operator: &str) -> Span {
        let end = self.before(right) - operator.len() as u32;
        Span::new(start, self.before(end))
    }
}

/// Sparse adjustments from parser bytes to offsets in the original JS string.
/// An ASCII program without parser insertions has no entries.
pub(crate) struct Offsets {
    points: Vec<(usize, u32)>,
    rewrites: Vec<(usize, usize, Option<u16>)>,
}

impl Offsets {
    pub fn new(text: &str, escapes: &[usize], calls: &[usize]) -> Self {
        let mut points = vec![];
        if !text.is_ascii() {
            for (at, c) in text.char_indices().filter(|(_, c)| !c.is_ascii()) {
                points.push((at + c.len_utf8(), (c.len_utf8() - c.len_utf16()) as u32));
            }
        }
        // Only raw token text and function labels need to undo the parser edits.
        let mut rewrites = vec![];
        for &at in escapes {
            let len = if text.as_bytes()[at] == b'u' { 5 } else { 6 };
            let unit = u16::from_str_radix(&text[at + len - 4..at + len], 16).unwrap();
            points.push((at + len, (len - 1) as u32));
            rewrites.push((at, at + len, Some(unit)));
        }
        for &at in calls {
            points.push((at + 2, 2));
            rewrites.push((at, at + 2, None));
        }
        if !rewrites.is_empty() {
            points.sort_unstable();
            rewrites.sort_unstable();
        }
        let mut total = 0;
        for (_, delta) in &mut points {
            total += *delta;
            *delta = total;
        }
        Self { points, rewrites }
    }

    pub fn raw(&self, text: &str, span: oxc_span::Span) -> Vec<u16> {
        let mut start = span.start as usize;
        let end = span.end as usize;
        let mut units = Vec::with_capacity(end - start);
        let index = self.rewrites.partition_point(|&(at, _, _)| at < start);
        for &(at, after, unit) in &self.rewrites[index..] {
            if at >= end {
                break;
            }
            units.extend(text[start..at].encode_utf16());
            units.extend(unit);
            start = after;
        }
        units.extend(text[start..end].encode_utf16());
        units
    }

    pub fn get(&self, at: u32) -> u32 {
        let i = self.points.partition_point(|&(pos, _)| pos <= at as usize);
        if i == 0 {
            at
        } else {
            at - self.points[i - 1].1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maps_after_astral_and_inserted_units() {
        let map = Offsets::new("é😀\\ud800f().x", &[6], &[15]);
        assert_eq!(
            [0, 2, 6, 12, 15, 17].map(|p| map.get(p)),
            [0, 1, 3, 4, 7, 7]
        );
    }
}
