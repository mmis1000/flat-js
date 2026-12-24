//! Reads `intl_data.bin`, which `scripts/build-intl-data.cjs` writes.

static DATA: &[u8] = include_bytes!("intl_data.bin");

/// A section that is not text
pub fn bytes(name: &str) -> Option<Vec<u8>> {
    unpack(name, &[])
}

/// The JSON text of a section
pub fn section(name: &str) -> Option<String> {
    // The other languages use the English section as their dictionary
    let english = match name.split_once('/') {
        Some((locale, kind)) if locale != "en" => unpack(&format!("en/{kind}"), &[])?,
        _ => Vec::new(),
    };
    String::from_utf8(unpack(name, &english[english.len().saturating_sub(32768)..])?).ok()
}

fn unpack(name: &str, dictionary: &[u8]) -> Option<Vec<u8>> {
    let end = DATA.iter().position(|&b| b == 0)?;
    let index = core::str::from_utf8(&DATA[..end]).ok()?;
    let start = index.find(&format!(" {name}:"))? + name.len() + 2;
    let entry = index[start..].split(' ').next()?;
    let (offset, length) = entry.split_once(':')?;
    let offset = end + 1 + offset.parse::<usize>().ok()?;
    let blob = DATA.get(offset..offset + length.parse::<usize>().ok()?)?;
    inflate(blob, dictionary)
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    buffer: u32,
    count: u32,
}

impl Bits<'_> {
    fn take(&mut self, n: u32) -> Option<u32> {
        while self.count < n {
            self.buffer |= (*self.data.get(self.at)? as u32) << self.count;
            self.at += 1;
            self.count += 8;
        }
        let value = self.buffer & ((1 << n) - 1);
        self.buffer >>= n;
        self.count -= n;
        Some(value)
    }
}

/// A canonical Huffman code: how many codes each length has, and the symbols in the order of their codes
struct Huffman {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Huffman {
        let mut counts = [0; 16];
        for &length in lengths {
            counts[length as usize] += 1;
        }
        counts[0] = 0;
        let mut symbols = Vec::with_capacity(lengths.len());
        for length in 1..16 {
            symbols.extend((0..lengths.len()).filter(|&i| lengths[i] == length).map(|i| i as u16));
        }
        Huffman { counts, symbols }
    }

    fn decode(&self, bits: &mut Bits) -> Option<u16> {
        let (mut code, mut first, mut index) = (0, 0, 0);
        for length in 1..16 {
            code |= bits.take(1)? as i32;
            let count = self.counts[length] as i32;
            if code - first < count {
                return self.symbols.get((index + code - first) as usize).copied();
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

/// Unpacks raw DEFLATE data (RFC 1951) that can refer to text in a dictionary
fn inflate(data: &[u8], dictionary: &[u8]) -> Option<Vec<u8>> {
    let mut bits = Bits { data, at: 0, buffer: 0, count: 0 };
    let mut out: Vec<u8> = Vec::with_capacity(dictionary.len() + data.len() * 5);
    out.extend(dictionary);
    loop {
        let last = bits.take(1)? == 1;
        let (literals, distances) = match bits.take(2)? {
            0 => {
                bits.take(bits.count % 8)?;
                let length = bits.take(16)?;
                bits.take(16)?;
                for _ in 0..length {
                    out.push(bits.take(8)? as u8);
                }
                if last {
                    return Some(out.split_off(dictionary.len()));
                }
                continue;
            }
            1 => {
                let mut lengths = [8; 288];
                lengths[144..256].fill(9);
                lengths[256..280].fill(7);
                (Huffman::new(&lengths), Huffman::new(&[5; 30]))
            }
            2 => {
                let (literals, distances) = (bits.take(5)? as usize + 257, bits.take(5)? as usize + 1);
                let mut lengths = [0; 19];
                for i in 0..bits.take(4)? as usize + 4 {
                    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
                    lengths[ORDER[i]] = bits.take(3)? as u8;
                }
                let code = Huffman::new(&lengths);
                let mut lengths: Vec<u8> = Vec::new();
                while lengths.len() < literals + distances {
                    let (value, repeat) = match code.decode(&mut bits)? {
                        16 => (*lengths.last()?, 3 + bits.take(2)?),
                        17 => (0, 3 + bits.take(3)?),
                        18 => (0, 11 + bits.take(7)?),
                        length => (length as u8, 1),
                    };
                    lengths.extend((0..repeat).map(|_| value));
                }
                (Huffman::new(&lengths[..literals]), Huffman::new(&lengths[literals..literals + distances]))
            }
            _ => return None,
        };
        loop {
            let symbol = literals.decode(&mut bits)? as usize;
            match symbol {
                0..=255 => out.push(symbol as u8),
                256 => break,
                _ => {
                    // Both lengths and distances double their step after every few codes
                    let i = symbol - 257;
                    let length = match i {
                        0..=7 => i + 3,
                        28 => 258,
                        _ => {
                            let extra = (i as u32 - 4) / 4;
                            ((4 + i % 4) << extra) + 3 + bits.take(extra)? as usize
                        }
                    };
                    let i = distances.decode(&mut bits)? as usize;
                    let distance = match i {
                        0..=3 => i + 1,
                        _ => {
                            let extra = (i as u32 - 2) / 2;
                            ((2 + i % 2) << extra) + 1 + bits.take(extra)? as usize
                        }
                    };
                    let start = out.len().checked_sub(distance)?;
                    for k in start..start + length {
                        out.push(out[k]);
                    }
                }
            }
        }
        if last {
            return Some(out.split_off(dictionary.len()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_section_unpacks() {
        let end = DATA.iter().position(|&b| b == 0).unwrap();
        let index = core::str::from_utf8(&DATA[..end]).unwrap();
        for entry in index.split_whitespace() {
            if entry.starts_with("collation/") || entry.starts_with("segment/") {
                assert!(!bytes(entry.split(':').next().unwrap()).unwrap().is_empty(), "{entry}");
                continue;
            }
            let text = section(entry.split(':').next().unwrap()).unwrap();
            assert!(text.starts_with('{') && text.ends_with('}'), "{entry}");
        }
    }
}
