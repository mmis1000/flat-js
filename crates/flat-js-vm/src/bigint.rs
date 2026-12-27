//! Arbitrary-precision signed integer for ECMAScript `BigInt` (zero external dependencies).

use core::cmp::Ordering;

/// Quadratic algorithms count their steps. False means that the run is over and any result will do.
fn spend(steps: u64) -> bool {
    steps < crate::limits::LONG as u64 || crate::limits::spend(steps)
}

/// How many zeros `<<` and the like may add
pub const MAX_SHIFT: usize = 1_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsBigInt {
    /// `true` if strictly negative (0 always has `neg == false` and `limbs.is_empty()`).
    pub neg: bool,
    /// Little-endian base-2^32 magnitude limbs with no trailing zeros.
    pub limbs: Vec<u32>,
}

impl JsBigInt {
    pub fn zero() -> Self {
        Self { neg: false, limbs: Vec::new() }
    }

    pub fn from_i64(v: i64) -> Self {
        if v == 0 {
            return Self::zero();
        }
        let neg = v < 0;
        let mag = v.unsigned_abs();
        let lo = mag as u32;
        let hi = (mag >> 32) as u32;
        let limbs = if hi != 0 { vec![lo, hi] } else { vec![lo] };
        Self { neg, limbs }
    }

    pub fn from_u64(v: u64) -> Self {
        if v == 0 {
            return Self::zero();
        }
        let lo = v as u32;
        let hi = (v >> 32) as u32;
        let limbs = if hi != 0 { vec![lo, hi] } else { vec![lo] };
        Self { neg: false, limbs }
    }

    /// Exact conversion of a finite integer `f64` (i.e. `f.is_finite() && f.fract() == 0.0`) to `JsBigInt`.
    pub fn from_finite_integer_f64(f: f64) -> Self {
        if f == 0.0 {
            return Self::zero();
        }
        let bits = f.to_bits();
        let neg = (bits >> 63) != 0;
        let exp = ((bits >> 52) & 0x7FF) as i32 - 1023;
        let mantissa = (bits & 0x000F_FFFF_FFFF_FFFF) | 0x0010_0000_0000_0000;
        let shift = exp - 52;
        let mut out = if shift >= 0 {
            Self::from_u64(mantissa).shl_bits(shift as usize)
        } else if shift > -53 {
            Self::from_u64(mantissa >> ((-shift) as u32))
        } else {
            Self::zero()
        };
        if !out.limbs.is_empty() {
            out.neg = neg;
        }
        out
    }

    #[inline]
    pub fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }

    fn normalize(&mut self) {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
        if self.limbs.is_empty() {
            self.neg = false;
        }
    }

    pub fn parse_str(s: &str) -> Option<Self> {
        let mut t = crate::value::js_trim(s);
        if t.is_empty() {
            return Some(Self::zero());
        }
        let mut neg = false;
        let signed = t.starts_with(['-', '+']);
        if let Some(r) = t.strip_prefix('-') {
            neg = true;
            t = r;
        } else if let Some(r) = t.strip_prefix('+') {
            t = r;
        }
        let (radix, digits) = if let Some(r) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
            (16u32, r)
        } else if let Some(r) = t.strip_prefix("0b").or_else(|| t.strip_prefix("0B")) {
            (2u32, r)
        } else if let Some(r) = t.strip_prefix("0o").or_else(|| t.strip_prefix("0O")) {
            (8u32, r)
        } else {
            (10u32, t)
        };
        if digits.is_empty() || (signed && radix != 10) {
            return None;
        }
        let mut acc = Self::zero();
        if !spend((digits.len() as u64).pow(2) / 16) {
            return Some(acc);
        }
        for ch in digits.chars() {
            let d = ch.to_digit(radix)?;
            acc.mul_u32_add(radix, d);
        }
        acc.neg = neg && !acc.is_zero();
        Some(acc)
    }

    pub(crate) fn mul_u32_add(&mut self, mul: u32, add: u32) {
        let mut carry = add as u64;
        for limb in &mut self.limbs {
            let prod = (*limb as u64) * (mul as u64) + carry;
            *limb = prod as u32;
            carry = prod >> 32;
        }
        if carry != 0 {
            self.limbs.push(carry as u32);
        }
    }

    fn div_rem_u32(&self, div: u32) -> (Self, u32) {
        let mut q = vec![0u32; self.limbs.len()];
        let mut rem = 0u64;
        let d = div as u64;
        for i in (0..self.limbs.len()).rev() {
            let cur = (rem << 32) | (self.limbs[i] as u64);
            q[i] = (cur / d) as u32;
            rem = cur % d;
        }
        let mut out = Self { neg: false, limbs: q };
        out.normalize();
        (out, rem as u32)
    }

    pub fn to_radix_string(&self, radix: u32) -> String {
        if self.is_zero() {
            return "0".to_string();
        }
        const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
        let mut tmp = Self { neg: false, limbs: self.limbs.clone() };
        let mut buf = Vec::new();
        // Take off as many digits at a time as fit into a limb
        let mut chunk = radix;
        let mut chunk_digits = 1;
        while let Some(next) = chunk.checked_mul(radix) {
            chunk = next;
            chunk_digits += 1;
        }
        while !tmp.is_zero() && spend(tmp.limbs.len() as u64 * 4) {
            let (q, mut r) = tmp.div_rem_u32(chunk);
            tmp = q;
            for _ in 0..chunk_digits {
                if r == 0 && tmp.is_zero() {
                    break;
                }
                buf.push(DIGITS[(r % radix) as usize]);
                r /= radix;
            }
        }
        if self.neg {
            buf.push(b'-');
        }
        buf.reverse();
        String::from_utf8(buf).unwrap()
    }

    pub fn to_decimal_string(&self) -> String {
        self.to_radix_string(10)
    }

    /// Nearest `f64`, ties to even.
    pub fn to_f64(&self) -> f64 {
        let Some(&top) = self.limbs.last() else { return 0.0 };
        let bits = self.limbs.len() * 32 - top.leading_zeros() as usize;
        let bit = |i: usize| (self.limbs[i / 32] >> (i % 32)) & 1 == 1;
        let mag = if bits <= 64 {
            self.limbs.iter().rev().fold(0u64, |acc, &l| (acc << 32) | l as u64) as f64
        } else if bits > 1024 {
            f64::INFINITY
        } else {
            // 53 significant bits, then the rounding bit, then the sticky rest
            let low = bits - 53;
            let mut m = (low..bits).rev().fold(0u64, |acc, i| (acc << 1) | bit(i) as u64);
            if bit(low - 1) && (m & 1 == 1 || (0..low - 1).any(bit)) {
                m += 1;
            }
            m as f64 * 2f64.powi(low as i32)
        };
        if self.neg { -mag } else { mag }
    }

    /// Whether the magnitude needs at most `bits` bits.
    pub fn fits_bits(&self, bits: u64) -> bool {
        match self.limbs.last() {
            None => true,
            Some(top) => self.limbs.len() as u64 * 32 - top.leading_zeros() as u64 <= bits,
        }
    }

    /// ES262 BigInt.asUintN / BigInt.asIntN; `None` if the result would be too large to store.
    pub fn wrap_bits(&self, bits: u64, signed: bool) -> Option<Self> {
        if bits == 0 {
            return Some(Self::zero());
        }
        if self.fits_bits(bits - 1) && (signed || !self.neg) {
            return Some(self.clone());
        }
        if !self.neg && !signed && self.fits_bits(bits) {
            return Some(self.clone());
        }
        // The result can only be longer than the number if that is negative
        if bits > (self.limbs.len() as u64 * 32).max(MAX_SHIFT as u64) {
            return None;
        }
        let one = Self::from_u64(1);
        let modulus = one.shl_bits(bits as usize);
        let low = self.bitand(&modulus.sub(&one));
        Some(if signed && !low.fits_bits(bits - 1) { low.sub(&modulus) } else { low })
    }

    pub fn to_i64_wrapping(&self) -> i64 {
        let lo = self.limbs.first().copied().unwrap_or(0) as u64;
        let hi = self.limbs.get(1).copied().unwrap_or(0) as u64;
        let mag = lo | (hi << 32);
        if self.neg { (mag as i64).wrapping_neg() } else { mag as i64 }
    }

    fn cmp_mag(a: &[u32], b: &[u32]) -> Ordering {
        if a.len() != b.len() {
            return a.len().cmp(&b.len());
        }
        for i in (0..a.len()).rev() {
            if a[i] != b[i] {
                return a[i].cmp(&b[i]);
            }
        }
        Ordering::Equal
    }

    fn add_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
        let n = a.len().max(b.len());
        let mut out = Vec::with_capacity(n + 1);
        let mut carry = 0u64;
        for i in 0..n {
            let av = a.get(i).copied().unwrap_or(0) as u64;
            let bv = b.get(i).copied().unwrap_or(0) as u64;
            let sum = av + bv + carry;
            out.push(sum as u32);
            carry = sum >> 32;
        }
        if carry != 0 {
            out.push(carry as u32);
        }
        out
    }

    // Assumes a >= b
    fn sub_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
        let mut out = Vec::with_capacity(a.len());
        let mut borrow = 0i64;
        for i in 0..a.len() {
            let av = a[i] as i64;
            let bv = b.get(i).copied().unwrap_or(0) as i64;
            let mut diff = av - bv - borrow;
            if diff < 0 {
                diff += 1i64 << 32;
                borrow = 1;
            } else {
                borrow = 0;
            }
            out.push(diff as u32);
        }
        while out.last() == Some(&0) {
            out.pop();
        }
        out
    }

    pub fn neg(&self) -> Self {
        if self.is_zero() {
            Self::zero()
        } else {
            Self { neg: !self.neg, limbs: self.limbs.clone() }
        }
    }

    pub fn add(&self, other: &Self) -> Self {
        if self.neg == other.neg {
            let mut out = Self { neg: self.neg, limbs: Self::add_mag(&self.limbs, &other.limbs) };
            out.normalize();
            out
        } else {
            match Self::cmp_mag(&self.limbs, &other.limbs) {
                Ordering::Equal => Self::zero(),
                Ordering::Greater => {
                    let mut out = Self { neg: self.neg, limbs: Self::sub_mag(&self.limbs, &other.limbs) };
                    out.normalize();
                    out
                }
                Ordering::Less => {
                    let mut out = Self { neg: other.neg, limbs: Self::sub_mag(&other.limbs, &self.limbs) };
                    out.normalize();
                    out
                }
            }
        }
    }

    pub fn sub(&self, other: &Self) -> Self {
        self.add(&other.neg())
    }

    pub fn mul(&self, other: &Self) -> Self {
        if self.is_zero() || other.is_zero() {
            return Self::zero();
        }
        if !spend(self.limbs.len() as u64 * other.limbs.len() as u64) {
            return Self::zero();
        }
        let mut out = vec![0u32; self.limbs.len() + other.limbs.len()];
        for (i, &a) in self.limbs.iter().enumerate() {
            let mut carry = 0u64;
            for (j, &b) in other.limbs.iter().enumerate() {
                let cur = out[i + j] as u64 + (a as u64) * (b as u64) + carry;
                out[i + j] = cur as u32;
                carry = cur >> 32;
            }
            if carry != 0 {
                out[i + other.limbs.len()] = carry as u32;
            }
        }
        let mut res = Self { neg: self.neg != other.neg, limbs: out };
        res.normalize();
        res
    }

    pub fn div_rem(&self, other: &Self) -> Option<(Self, Self)> {
        if other.is_zero() {
            return None;
        }
        if self.is_zero() {
            return Some((Self::zero(), Self::zero()));
        }
        if other.limbs.len() == 1 {
            let (mut q, r) = self.div_rem_u32(other.limbs[0]);
            q.neg = (self.neg != other.neg) && !q.is_zero();
            let mut rem = Self::from_u64(r as u64);
            rem.neg = self.neg && !rem.is_zero();
            return Some((q, rem));
        }
        // Binary long division on magnitudes
        let mut q = Self::zero();
        let mut rem = Self::zero();
        let total_bits = self.limbs.len() * 32;
        if !spend(total_bits as u64 * (other.limbs.len() as u64 * 2 + 30)) {
            return Some((q, rem));
        }
        for bit in (0..total_bits).rev() {
            rem = rem.shl_bits(1);
            if ((self.limbs[bit / 32] >> (bit % 32)) & 1) != 0 {
                if rem.limbs.is_empty() {
                    rem.limbs.push(1);
                } else {
                    rem.limbs[0] |= 1;
                }
            }
            if Self::cmp_mag(&rem.limbs, &other.limbs) != Ordering::Less {
                rem.limbs = Self::sub_mag(&rem.limbs, &other.limbs);
                rem.normalize();
                let w = bit / 32;
                if q.limbs.len() <= w {
                    q.limbs.resize(w + 1, 0);
                }
                q.limbs[w] |= 1u32 << (bit % 32);
            }
        }
        q.neg = (self.neg != other.neg) && !q.is_zero();
        rem.neg = self.neg && !rem.is_zero();
        q.normalize();
        rem.normalize();
        Some((q, rem))
    }

    pub fn pow(&self, exp: &Self) -> Option<Self> {
        if exp.neg {
            return None;
        }
        if exp.is_zero() {
            return Some(Self::from_i64(1));
        }
        if self.limbs.len() <= 1 && self.limbs.first().map_or(true, |&l| l <= 1) {
            // 0, 1 and -1 stay small for any exponent
            return Some(if self.neg && exp.limbs[0] & 1 == 0 { Self::from_i64(1) } else { self.clone() });
        }
        if exp.limbs.len() > 1 {
            return None; // exponent too large
        }
        let mut e = exp.limbs[0];
        let mut base = self.clone();
        let mut res = Self::from_i64(1);
        while e > 0 {
            if (e & 1) != 0 {
                res = res.mul(&base);
            }
            e >>= 1;
            if e > 0 {
                base = base.mul(&base);
            }
        }
        Some(res)
    }

    pub fn shl_bits(&self, bits: usize) -> Self {
        if self.is_zero() || bits == 0 {
            return self.clone();
        }
        let word_shift = bits / 32;
        let bit_shift = bits % 32;
        let mut out = vec![0u32; self.limbs.len() + word_shift + 1];
        if bit_shift == 0 {
            for (i, &l) in self.limbs.iter().enumerate() {
                out[i + word_shift] = l;
            }
        } else {
            let mut carry = 0u32;
            for (i, &l) in self.limbs.iter().enumerate() {
                out[i + word_shift] = (l << bit_shift) | carry;
                carry = l >> (32 - bit_shift);
            }
            out[self.limbs.len() + word_shift] = carry;
        }
        let mut res = Self { neg: self.neg, limbs: out };
        res.normalize();
        res
    }

    /// Arithmetic right shift (floor division by `2^bits`, matching ES BigInt `>>`).
    pub fn shr_arith(&self, bits: usize) -> Self {
        if self.is_zero() || bits == 0 {
            return self.clone();
        }
        let word_shift = bits / 32;
        let bit_shift = bits % 32;
        if word_shift >= self.limbs.len() {
            return if self.neg { Self::from_i64(-1) } else { Self::zero() };
        }
        let mut has_rem = false;
        if self.neg {
            for &w in &self.limbs[..word_shift] {
                if w != 0 {
                    has_rem = true;
                    break;
                }
            }
            if !has_rem && bit_shift > 0 && (self.limbs[word_shift] & ((1u32 << bit_shift) - 1)) != 0 {
                has_rem = true;
            }
        }
        let rem_len = self.limbs.len() - word_shift;
        let mut out = vec![0u32; rem_len];
        if bit_shift == 0 {
            for i in 0..rem_len {
                out[i] = self.limbs[i + word_shift];
            }
        } else {
            for i in 0..rem_len {
                let lo = self.limbs[i + word_shift] >> bit_shift;
                let hi = if i + word_shift + 1 < self.limbs.len() {
                    self.limbs[i + word_shift + 1] << (32 - bit_shift)
                } else {
                    0
                };
                out[i] = lo | hi;
            }
        }
        let mut res = Self { neg: self.neg, limbs: out };
        res.normalize();
        if self.neg && has_rem {
            res = res.sub(&Self::from_i64(1));
        }
        res
    }

    pub fn bitnot(&self) -> Self {
        // ~x == -(x + 1)
        self.add(&Self::from_i64(1)).neg()
    }

    fn to_twos_complement(&self, len: usize) -> Vec<u32> {
        let mut out = vec![0u32; len];
        for i in 0..self.limbs.len().min(len) {
            out[i] = self.limbs[i];
        }
        if self.neg {
            let mut carry = 1u64;
            for w in &mut out {
                let v = (!*w) as u64 + carry;
                *w = v as u32;
                carry = v >> 32;
            }
        }
        out
    }

    fn from_twos_complement(mut words: Vec<u32>, neg: bool) -> Self {
        if neg {
            let mut carry = 1u64;
            for w in &mut words {
                let v = (!*w) as u64 + carry;
                *w = v as u32;
                carry = v >> 32;
            }
        }
        let mut res = Self { neg, limbs: words };
        res.normalize();
        res
    }

    pub fn bitand(&self, other: &Self) -> Self {
        let len = self.limbs.len().max(other.limbs.len()) + 1;
        let a = self.to_twos_complement(len);
        let b = other.to_twos_complement(len);
        let words: Vec<u32> = a.iter().zip(&b).map(|(x, y)| x & y).collect();
        Self::from_twos_complement(words, self.neg && other.neg)
    }

    pub fn bitor(&self, other: &Self) -> Self {
        let len = self.limbs.len().max(other.limbs.len()) + 1;
        let a = self.to_twos_complement(len);
        let b = other.to_twos_complement(len);
        let words: Vec<u32> = a.iter().zip(&b).map(|(x, y)| x | y).collect();
        Self::from_twos_complement(words, self.neg || other.neg)
    }

    pub fn bitxor(&self, other: &Self) -> Self {
        let len = self.limbs.len().max(other.limbs.len()) + 1;
        let a = self.to_twos_complement(len);
        let b = other.to_twos_complement(len);
        let words: Vec<u32> = a.iter().zip(&b).map(|(x, y)| x ^ y).collect();
        Self::from_twos_complement(words, self.neg ^ other.neg)
    }
}

impl Ord for JsBigInt {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.neg, other.neg) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => Self::cmp_mag(&self.limbs, &other.limbs),
            (true, true) => Self::cmp_mag(&other.limbs, &self.limbs),
        }
    }
}

impl PartialOrd for JsBigInt {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
