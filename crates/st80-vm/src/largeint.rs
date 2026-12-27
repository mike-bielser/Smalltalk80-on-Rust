//! The optional LargePositiveInteger primitives of the Blue Book (21-37):
//! arithmetic, comparison and bit operations with a LargePositiveInteger
//! receiver. The image has Smalltalk code for all of them (`Integer` and
//! `LargePositiveInteger` in `Smalltalk-80.sources`), which runs when a
//! primitive fails.
//!
//! The book's primitives only take integers below 65536; these take any
//! size, and answer exactly what the Smalltalk code answers: a SmallInteger
//! when the result fits, otherwise a LargePositiveInteger without leading
//! zero bytes (what `LargePositiveInteger>>truncated` makes). They fail, so
//! that the Smalltalk code runs, when:
//!
//! * the argument is not a SmallInteger or a LargePositiveInteger, or the
//!   receiver or argument is a LargePositiveInteger with leading zero bytes
//!   or a value that fits a SmallInteger (the Smalltalk code compares digit
//!   lengths, so such numbers behave differently there);
//! * the result is a negative number below SmallInteger's range (a
//!   LargeNegativeInteger; the VM does not know that class), a Fraction
//!   (`/` that does not divide exactly), or division by zero;
//! * the result would be larger than `MAX_RESULT_BYTES`.
//!
//! The same arithmetic also answers when a SmallInteger primitive for
//! `+ - < > <= >= = ~= * bitShift:` fails because the result overflows or
//! the argument is a LargePositiveInteger: the image's fallback there is
//! `super`, the same Integer code (`small_integer_overflow`).

use crate::interpreter::{Interpreter, VmResult};
use crate::memory::Body;
use crate::oop::{self, int_oop, int_value, is_int, Oop};
use std::cmp::Ordering;

/// The largest result, in bytes, that the primitives build; larger ones
/// (from `bitShift:`) are left to the Smalltalk code.
const MAX_RESULT_BYTES: usize = 8192;

/// An integer as a sign and a magnitude in 32-bit limbs, least
/// significant first, without high zero limbs (zero has no limbs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Int {
    neg: bool,
    mag: Vec<u32>,
}

impl Int {
    pub(crate) fn from_i64(v: i64) -> Int {
        let mut m = v.unsigned_abs();
        let mut mag = Vec::new();
        while m != 0 {
            mag.push(m as u32);
            m >>= 32;
        }
        Int { neg: v < 0, mag }
    }

    /// From the little-endian bytes of a magnitude.
    pub(crate) fn from_bytes(bytes: &[u8]) -> Int {
        let mut mag: Vec<u32> = bytes
            .chunks(4)
            .map(|c| c.iter().rev().fold(0u32, |a, &b| a << 8 | b as u32))
            .collect();
        trim(&mut mag);
        Int { neg: false, mag }
    }

    /// The magnitude's little-endian bytes, without high zero bytes.
    pub(crate) fn magnitude_bytes(&self) -> Vec<u8> {
        let mut b: Vec<u8> = self.mag.iter().flat_map(|l| l.to_le_bytes()).collect();
        while b.last() == Some(&0) {
            b.pop();
        }
        b
    }

    fn new(neg: bool, mut mag: Vec<u32>) -> Int {
        trim(&mut mag);
        let neg = neg && !mag.is_empty();
        Int { neg, mag }
    }

    pub(crate) fn is_zero(&self) -> bool {
        self.mag.is_empty()
    }

    /// The value as an i64, if it fits.
    pub(crate) fn to_i64(&self) -> Option<i64> {
        if self.mag.len() > 2 {
            return None;
        }
        let m = self.mag.iter().rev().fold(0u64, |a, &l| a << 32 | l as u64);
        if self.neg {
            (m <= 1 << 63).then(|| (m as i64).wrapping_neg())
        } else {
            i64::try_from(m).ok()
        }
    }

    pub(crate) fn add(&self, o: &Int) -> Int {
        if self.neg == o.neg {
            return Int::new(self.neg, add_mag(&self.mag, &o.mag));
        }
        match cmp_mag(&self.mag, &o.mag) {
            Ordering::Less => Int::new(o.neg, sub_mag(&o.mag, &self.mag)),
            _ => Int::new(self.neg, sub_mag(&self.mag, &o.mag)),
        }
    }

    pub(crate) fn negated(&self) -> Int {
        Int::new(!self.neg, self.mag.clone())
    }

    pub(crate) fn sub(&self, o: &Int) -> Int {
        self.add(&o.negated())
    }

    pub(crate) fn mul(&self, o: &Int) -> Int {
        Int::new(self.neg != o.neg, mul_mag(&self.mag, &o.mag))
    }

    pub(crate) fn cmp(&self, o: &Int) -> Ordering {
        match (self.neg, o.neg) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => cmp_mag(&self.mag, &o.mag),
            (true, true) => cmp_mag(&o.mag, &self.mag),
        }
    }

    /// Quotient rounded towards zero and remainder (with the dividend's
    /// sign); `None` when dividing by zero.
    pub(crate) fn quo_rem(&self, o: &Int) -> Option<(Int, Int)> {
        if o.is_zero() {
            return None;
        }
        let (q, r) = divmod_mag(&self.mag, &o.mag);
        Some((Int::new(self.neg != o.neg, q), Int::new(self.neg, r)))
    }

    /// Quotient rounded towards negative infinity (`//`) and the matching
    /// remainder, which has the divisor's sign (`\\`).
    pub(crate) fn div_mod(&self, o: &Int) -> Option<(Int, Int)> {
        let (q, r) = self.quo_rem(o)?;
        if !r.is_zero() && r.neg != o.neg {
            Some((q.sub(&Int::from_i64(1)), r.add(o)))
        } else {
            Some((q, r))
        }
    }

    /// Two's-complement bit operation; `op` combines two limbs.
    pub(crate) fn bit_op(&self, o: &Int, op: fn(u32, u32) -> u32) -> Int {
        let n = self.mag.len().max(o.mag.len()) + 1;
        let (a, b) = (self.twos(n), o.twos(n));
        let r: Vec<u32> = a.iter().zip(&b).map(|(&x, &y)| op(x, y)).collect();
        Int::from_twos(r)
    }

    /// `n` limbs of the two's complement, enough for the sign to show in
    /// the top limb.
    fn twos(&self, n: usize) -> Vec<u32> {
        let mut v = self.mag.clone();
        v.resize(n, 0);
        if self.neg {
            negate_twos(&mut v);
        }
        v
    }

    fn from_twos(mut v: Vec<u32>) -> Int {
        let neg = v.last().is_some_and(|&l| l & 0x8000_0000 != 0);
        if neg {
            negate_twos(&mut v);
        }
        Int::new(neg, v)
    }

    /// Shifted left by `n` bits (right if negative), rounding towards
    /// negative infinity. `None` if the result would have more than
    /// `max_bytes` bytes.
    pub(crate) fn shift(&self, n: i64, max_bytes: usize) -> Option<Int> {
        if n >= 0 {
            if self.is_zero() {
                return Some(self.clone());
            }
            let bits = self.bit_length() as i64 + n;
            if bits > max_bytes as i64 * 8 {
                return None;
            }
            Some(Int::new(self.neg, shl_mag(&self.mag, n as usize)))
        } else {
            let k = n.unsigned_abs();
            if self.neg {
                // floor(-m / 2^k) = -ceil(m / 2^k) = -floor((m + 2^k - 1) / 2^k)
                let one = Int::from_i64(1);
                let bump = if k >= self.bit_length() as u64 {
                    return Some(Int::from_i64(-1));
                } else {
                    Int::new(false, shl_mag(&one.mag, k as usize)).sub(&one)
                };
                let m = Int::new(false, self.mag.clone()).add(&bump);
                Some(Int::new(true, shr_mag(&m.mag, k as usize)))
            } else if k >= self.bit_length() as u64 {
                Some(Int::from_i64(0))
            } else {
                Some(Int::new(false, shr_mag(&self.mag, k as usize)))
            }
        }
    }

    fn bit_length(&self) -> usize {
        match self.mag.last() {
            None => 0,
            Some(&top) => (self.mag.len() - 1) * 32 + (32 - top.leading_zeros() as usize),
        }
    }
}

fn trim(v: &mut Vec<u32>) {
    while v.last() == Some(&0) {
        v.pop();
    }
}

fn negate_twos(v: &mut [u32]) {
    let mut carry = true;
    for l in v.iter_mut() {
        let (s, c) = (!*l).overflowing_add(carry as u32);
        *l = s;
        carry = c;
    }
}

fn cmp_mag(a: &[u32], b: &[u32]) -> Ordering {
    a.len()
        .cmp(&b.len())
        .then_with(|| a.iter().rev().cmp(b.iter().rev()))
}

fn add_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let (a, b) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    let mut out = Vec::with_capacity(a.len() + 1);
    let mut carry = 0u64;
    for (i, &x) in a.iter().enumerate() {
        let s = x as u64 + *b.get(i).unwrap_or(&0) as u64 + carry;
        out.push(s as u32);
        carry = s >> 32;
    }
    if carry != 0 {
        out.push(carry as u32);
    }
    out
}

/// a - b, with a >= b.
fn sub_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len());
    let mut borrow = 0i64;
    for (i, &x) in a.iter().enumerate() {
        let mut d = x as i64 - *b.get(i).unwrap_or(&0) as i64 - borrow;
        borrow = 0;
        if d < 0 {
            d += 1 << 32;
            borrow = 1;
        }
        out.push(d as u32);
    }
    trim(&mut out);
    out
}

fn mul_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    if a.is_empty() || b.is_empty() {
        return Vec::new();
    }
    let mut out = vec![0u32; a.len() + b.len()];
    for (i, &x) in a.iter().enumerate() {
        let mut carry = 0u64;
        for (j, &y) in b.iter().enumerate() {
            let t = x as u64 * y as u64 + out[i + j] as u64 + carry;
            out[i + j] = t as u32;
            carry = t >> 32;
        }
        out[i + b.len()] = carry as u32;
    }
    trim(&mut out);
    out
}

fn shl_mag(a: &[u32], n: usize) -> Vec<u32> {
    let (limbs, bits) = (n / 32, n % 32);
    let mut out = vec![0u32; limbs];
    let mut carry = 0u32;
    for &x in a {
        if bits == 0 {
            out.push(x);
        } else {
            out.push(x << bits | carry);
            carry = x >> (32 - bits);
        }
    }
    if carry != 0 {
        out.push(carry);
    }
    trim(&mut out);
    out
}

fn shr_mag(a: &[u32], n: usize) -> Vec<u32> {
    let (limbs, bits) = (n / 32, n % 32);
    if limbs >= a.len() {
        return Vec::new();
    }
    let a = &a[limbs..];
    let mut out: Vec<u32> = (0..a.len())
        .map(|i| {
            if bits == 0 {
                a[i]
            } else {
                a[i] >> bits | a.get(i + 1).map_or(0, |&h| h << (32 - bits))
            }
        })
        .collect();
    trim(&mut out);
    out
}

/// Quotient and remainder of magnitudes; `b` is not zero.
fn divmod_mag(a: &[u32], b: &[u32]) -> (Vec<u32>, Vec<u32>) {
    if cmp_mag(a, b) == Ordering::Less {
        return (Vec::new(), a.to_vec());
    }
    if b.len() == 1 {
        // One limb: the common case (printing divides by 10).
        let d = b[0] as u64;
        let mut q = vec![0u32; a.len()];
        let mut r = 0u64;
        for i in (0..a.len()).rev() {
            let cur = r << 32 | a[i] as u64;
            q[i] = (cur / d) as u32;
            r = cur % d;
        }
        trim(&mut q);
        let mut rem = vec![r as u32];
        trim(&mut rem);
        return (q, rem);
    }
    // Bit by bit: shift the remainder left and subtract when it fits.
    let bits = a.len() * 32;
    let mut q = vec![0u32; a.len()];
    let mut r: Vec<u32> = Vec::new();
    for i in (0..bits).rev() {
        r = shl_mag(&r, 1);
        if a[i / 32] >> (i % 32) & 1 == 1 {
            if r.is_empty() {
                r.push(1);
            } else {
                r[0] |= 1;
            }
        }
        if cmp_mag(&r, b) != Ordering::Less {
            r = sub_mag(&r, b);
            q[i / 32] |= 1 << (i % 32);
        }
    }
    trim(&mut q);
    (q, r)
}

impl Interpreter {
    pub(crate) fn primitive_large_integer(&mut self, index: usize) -> VmResult<bool> {
        // The methods are LargePositiveInteger's.
        if is_int(self.stack_value(1)?) {
            return Ok(false);
        }
        self.large_integer_op(index)
    }

    /// After a SmallInteger primitive failed (an overflow, or a
    /// LargePositiveInteger argument): `+ - < > <= >= = ~= * bitShift:`
    /// fall back to `super` in the image, that is to the same Integer code
    /// as the LargePositiveInteger methods, so the same arithmetic answers
    /// for them. (`/ // \\ quo:` and the bit operations are left alone:
    /// their fallbacks differ.)
    pub(crate) fn small_integer_overflow(&mut self, index: usize) -> VmResult<bool> {
        if !is_int(self.stack_value(1)?) {
            return Ok(false);
        }
        match index {
            1..=9 | 17 => self.large_integer_op(index + 20),
            _ => Ok(false),
        }
    }

    /// Primitive `index` (21-37) on the receiver and argument as integers.
    fn large_integer_op(&mut self, index: usize) -> VmResult<bool> {
        let receiver = self.stack_value(1)?;
        let argument = self.stack_value(0)?;
        let (Some(a), Some(b)) = (self.large_operand(receiver)?, self.large_operand(argument)?)
        else {
            return Ok(false);
        };
        let boolean = |c: bool| Some(if c { oop::TRUE } else { oop::FALSE });
        let result = match index {
            21 => self.integer_result(&a.add(&b))?,
            22 => self.integer_result(&a.sub(&b))?,
            23 => boolean(a.cmp(&b) == Ordering::Less),
            24 => boolean(a.cmp(&b) == Ordering::Greater),
            25 => boolean(a.cmp(&b) != Ordering::Greater),
            26 => boolean(a.cmp(&b) != Ordering::Less),
            27 => boolean(a.cmp(&b) == Ordering::Equal),
            28 => boolean(a.cmp(&b) != Ordering::Equal),
            29 => self.integer_result(&a.mul(&b))?,
            30 => match a.quo_rem(&b) {
                Some((q, r)) if r.is_zero() => self.integer_result(&q)?,
                _ => None,
            },
            31 => match a.div_mod(&b) {
                Some((_, m)) => self.integer_result(&m)?,
                None => None,
            },
            32 => match a.div_mod(&b) {
                Some((q, _)) => self.integer_result(&q)?,
                None => None,
            },
            33 => match a.quo_rem(&b) {
                Some((q, _)) => self.integer_result(&q)?,
                None => None,
            },
            34 => self.integer_result(&a.bit_op(&b, |x, y| x & y))?,
            35 => self.integer_result(&a.bit_op(&b, |x, y| x | y))?,
            36 => self.integer_result(&a.bit_op(&b, |x, y| x ^ y))?,
            37 => match b.to_i64() {
                Some(n) => match a.shift(n, MAX_RESULT_BYTES) {
                    Some(r) => self.integer_result(&r)?,
                    None => None,
                },
                None => None,
            },
            _ => None,
        };
        match result {
            Some(r) => self.finish(2, r),
            None => Ok(false),
        }
    }

    /// A SmallInteger, or a LargePositiveInteger as the image's own
    /// arithmetic leaves it: no leading zero bytes, too big for a
    /// SmallInteger.
    fn large_operand(&self, v: Oop) -> VmResult<Option<Int>> {
        if is_int(v) {
            return Ok(Some(Int::from_i64(int_value(v) as i64)));
        }
        if self.mem.class_of(v)? != oop::CLASS_LARGE_POSITIVE_INTEGER {
            return Ok(None);
        }
        let Body::Bytes(bytes) = &self.mem.get(v)?.body else {
            return Ok(None);
        };
        if bytes.last().is_none_or(|&b| b == 0) {
            return Ok(None);
        }
        let n = Int::from_bytes(bytes);
        if n.to_i64()
            .and_then(|i| i32::try_from(i).ok())
            .and_then(int_oop)
            .is_some()
        {
            return Ok(None);
        }
        Ok(Some(n))
    }

    /// The result as the image would have it, or `None` (fail) for a
    /// LargeNegativeInteger or an oversized result.
    fn integer_result(&mut self, n: &Int) -> VmResult<Option<Oop>> {
        if let Some(i) = n.to_i64() {
            if let Some(o) = i32::try_from(i).ok().and_then(int_oop) {
                return Ok(Some(o));
            }
        }
        if n.neg {
            return Ok(None);
        }
        let bytes = n.magnitude_bytes();
        if bytes.len() > MAX_RESULT_BYTES {
            return Ok(None);
        }
        Ok(Some(self.allocate(
            oop::CLASS_LARGE_POSITIVE_INTEGER,
            Body::Bytes(bytes),
            &[],
        )?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small deterministic generator for test values.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn value(&mut self) -> i64 {
            let bits = self.next() % 62;
            let v = (self.next() >> 2) as i64 >> (61 - bits);
            if self.next() & 1 == 0 {
                v
            } else {
                -v
            }
        }
    }

    fn int(v: i128) -> Int {
        let neg = v < 0;
        let mut m = v.unsigned_abs();
        let mut mag = Vec::new();
        while m != 0 {
            mag.push(m as u32);
            m >>= 32;
        }
        Int::new(neg, mag)
    }

    #[test]
    fn arithmetic_matches_i128() {
        let mut r = Rng(0x9E37_79B9_7F4A_7C15);
        for _ in 0..20_000 {
            let (x, y) = (r.value() as i128, r.value() as i128);
            let (a, b) = (int(x), int(y));
            assert_eq!(a.add(&b), int(x + y));
            assert_eq!(a.sub(&b), int(x - y));
            assert_eq!(a.mul(&b), int(x * y));
            assert_eq!(a.cmp(&b), x.cmp(&y));
            assert_eq!(a.bit_op(&b, |p, q| p & q), int(x & y));
            assert_eq!(a.bit_op(&b, |p, q| p | q), int(x | y));
            assert_eq!(a.bit_op(&b, |p, q| p ^ q), int(x ^ y));
            if y != 0 {
                let (q, m) = a.quo_rem(&b).unwrap();
                assert_eq!((q, m), (int(x / y), int(x % y)));
                let mut floor = x / y;
                if x % y != 0 && (x < 0) != (y < 0) {
                    floor -= 1;
                }
                assert_eq!(a.div_mod(&b).unwrap(), (int(floor), int(x - y * floor)));
            }
            let s = (r.next() % 120) as i64 - 60;
            let want = if s >= 0 { x << s } else { x >> -s };
            assert_eq!(a.shift(s, 1 << 20), Some(int(want)), "{x} bitShift: {s}");
        }
    }

    #[test]
    fn multi_limb_division_matches_i128() {
        let mut r = Rng(12345);
        for _ in 0..5_000 {
            let x = ((r.next() as i128) << 60 | r.next() as i128) >> (r.next() % 60);
            let y = ((r.next() as i128) << 20 | r.next() as i128) >> (r.next() % 80);
            if y == 0 {
                continue;
            }
            let (q, m) = int(x).quo_rem(&int(y)).unwrap();
            assert_eq!((q, m), (int(x / y), int(x % y)), "{x} quo: {y}");
        }
    }

    #[test]
    fn bytes_round_trip() {
        let n = Int::from_bytes(&[0x01, 0x02, 0x03, 0x04, 0x05]);
        assert_eq!(n.magnitude_bytes(), vec![1, 2, 3, 4, 5]);
        assert_eq!(n.to_i64(), Some(0x05_0403_0201));
    }
}
