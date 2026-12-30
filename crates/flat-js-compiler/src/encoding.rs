use flat_js_bytecode::{
    is_small_number, literal_kind as kind, literal_pool_word_mask, op, TEXT_DADA_MASK,
};
use std::collections::HashMap;

/// A program with its literal pool, function spans and optional metadata.
#[derive(Debug, Default)]
pub struct Program {
    #[cfg(feature = "modules")]
    pub module: Option<crate::module::Module>,
    #[cfg(feature = "function-table")]
    /// Portable function table in UTF-16, for builds that preserve names.
    pub functions: Option<Vec<u16>>,
    pub words: Vec<i32>,
    /// Word indices of immediate negative zero literals.
    pub negative_zeros: Vec<u32>,
    /// Executable word count before the encoded literal pool.
    pub code_length: u32,
    /// Triples of entry PC, UTF-16 source start, and exclusive source end.
    pub spans: Vec<u32>,
    #[cfg(feature = "debug-info")]
    pub source_map: Vec<[u32; 4]>,
    #[cfg(feature = "debug-info")]
    pub internals: Vec<bool>,
    #[cfg(feature = "debug-info")]
    pub scope_debug_map: Vec<(u32, Vec<String>)>,
}

#[derive(Debug, Eq, Hash, PartialEq)]
pub(crate) enum Literal {
    Number(u64),
    Boolean(bool),
    String(Vec<u16>),
    BigInt(String),
}

impl From<f64> for Literal {
    fn from(value: f64) -> Self {
        Self::Number(value.to_bits())
    }
}
impl From<&str> for Literal {
    fn from(value: &str) -> Self {
        Self::String(value.encode_utf16().collect())
    }
}

impl Literal {
    fn write(&self, out: &mut Vec<i32>) {
        match self {
            Self::Boolean(b) => out.extend([kind::BOOLEAN, 1, i32::from(*b)]),
            Self::Number(n) => out.extend([kind::NUMBER, 2, *n as i32, (*n >> 32) as i32]),
            Self::String(units) => {
                out.extend([kind::STRING, units.len() as i32]);
                out.extend(units.iter().copied().map(i32::from));
            }
            Self::BigInt(digits) => {
                out.extend([kind::BIG_INT, digits.len() as i32]);
                out.extend(digits.bytes().map(i32::from));
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Label(usize);

#[derive(Default)]
pub(crate) struct Encoder {
    pub program: Program,
    pool: Vec<i32>,
    slots: HashMap<Literal, usize>,
    references: Vec<(usize, usize)>,
    labels: Vec<Option<i32>>,
    offsets: Vec<(usize, Label)>,
}

impl Encoder {
    pub fn pc(&self) -> usize {
        self.program.words.len()
    }
    pub fn label(&mut self) -> Label {
        let id = Label(self.labels.len());
        self.labels.push(None);
        id
    }
    pub fn bind(&mut self, label: Label) {
        let pc = self.pc() as i32;
        assert!(self.labels[label.0].replace(pc).is_none());
    }
    pub fn offset(&mut self, label: Label) {
        self.offsets.push((self.pc() + 1, label));
        self.immediate(0);
    }
    pub fn op(&mut self, opcode: i32) {
        self.program.words.push(opcode);
    }
    pub fn immediate(&mut self, n: i32) {
        debug_assert!(n >= 0);
        self.program.words.extend([op::LITERAL, n]);
    }
    pub fn literal(&mut self, value: impl Into<Literal>) {
        let value = value.into();
        let mut unique = false;
        if let Literal::Number(bits) = value {
            let n = f64::from_bits(bits);
            if is_small_number(n) {
                if bits == (-0.0_f64).to_bits() {
                    self.program.negative_zeros.push(self.pc() as u32 + 1);
                }
                self.immediate(n as i32);
                return;
            }
            // Array.indexOf never matches NaN.
            unique = n.is_nan();
        }
        let slot = if let Some(&slot) = self.slots.get(&value) {
            slot
        } else {
            let slot = self.pool.len();
            value.write(&mut self.pool);
            if !unique {
                self.slots.insert(value, slot);
            }
            slot
        };
        self.references.push((self.pc() + 1, slot));
        self.immediate(0);
    }
    pub fn finish(mut self) -> Program {
        let len = self.pc();
        self.program.code_length = len as u32;
        for (at, label) in self.offsets {
            self.program.words[at] = self.labels[label.0].expect("unresolved label");
        }
        for (at, slot) in self.references {
            self.program.words[at] = TEXT_DADA_MASK | (len + slot) as i32;
        }
        self.program.words.extend(
            self.pool
                .into_iter()
                .enumerate()
                .map(|(i, word)| word ^ literal_pool_word_mask(len + i) as i32),
        );
        self.program
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pool_and_offsets() {
        let mut e = Encoder::default();
        let start = e.label();
        let body = e.label();
        e.bind(start);
        e.offset(body);
        e.literal(-0.0);
        e.literal(i32::MAX as f64);
        e.bind(body);
        e.offset(start);
        for n in [2147483648., f64::NAN, f64::NAN, f64::INFINITY, 2147483648.] {
            e.literal(n);
        }
        e.literal("🍐");
        e.literal(Literal::BigInt("10".into()));
        let p = e.finish();
        assert_eq!(p.negative_zeros, [3]);
        assert_eq!(&p.words[..8], &[1, 6, 1, 0, 1, i32::MAX, 1, 0]);
        assert_eq!(p.words[9], p.words[17]);
        assert_ne!(p.words[11], p.words[13]);
        let tail: Vec<_> = p
            .words
            .iter()
            .enumerate()
            .skip(p.code_length as usize)
            .map(|(i, w)| w ^ literal_pool_word_mask(i) as i32)
            .collect();
        assert_eq!(&tail[16..], &[3, 2, 0xd83c, 0xdf50, 4, 2, 49, 48]);
        assert_eq!(&tail[12..16], &[2, 2, 0, 0x7ff00000]);
    }
}
