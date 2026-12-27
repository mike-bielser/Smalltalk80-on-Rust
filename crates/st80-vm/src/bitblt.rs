//! BitBlt, the single graphics primitive of Smalltalk-80 (Blue Book chapter
//! 18, primitive 96 `copyBits`).
//!
//! The reference is the Smalltalk simulation of BitBlt in the Blue Book, which
//! the Xerox tape also ships as `VMsrc/BitBlt`: `clipRange`, `computeMasks`,
//! `checkOverlap`, `calculateOffsets`, `copyLoop` and `merge:with:`. This
//! module computes the same result in a simpler way that is easy to check:
//!
//! * Clipping is the book's `clipRange`, followed by an extra clip to the
//!   destination form's own bounds. The book trusts the clipping rectangle to
//!   lie inside the destination; a bad one there writes outside the form. Here
//!   it cannot.
//! * Each destination word is produced from the 16 source bits that land on
//!   it, instead of the book's preloaded shifter, skew masks and direction
//!   flags. Those exist so that overlapping copies within one form read
//!   every source word before it is overwritten. When source and destination
//!   are the same form, the caller hands in a copy of the source bits, which
//!   gives that same result.
//!
//! The tests compare this against a direct port of the book's word loop.

/// The bits and extent of a Form (Blue Book: `bits width height offset`).
#[derive(Clone, Copy)]
pub struct FormBits<'a> {
    pub bits: &'a [u16],
    pub width: i32,
    pub height: i32,
}

/// Words per scan line: the book's `width - 1 // 16 + 1`.
pub fn raster(width: i32) -> i32 {
    (width - 1).div_euclid(16) + 1
}

/// Whether `bits` holds at least `height` scan lines of `width` pixels.
pub fn bits_fit(len: usize, width: i32, height: i32) -> bool {
    width >= 0 && height >= 0 && (raster(width) as i64) * (height as i64) <= len as i64
}

/// The integer fields of a BitBlt, in the order of its instance variables
/// after the three forms.
#[derive(Clone, Copy, Debug, Default)]
pub struct Params {
    pub rule: u16,
    pub dest_x: i32,
    pub dest_y: i32,
    pub width: i32,
    pub height: i32,
    pub source_x: i32,
    pub source_y: i32,
    pub clip_x: i32,
    pub clip_y: i32,
    pub clip_width: i32,
    pub clip_height: i32,
}

/// A rectangle of affected destination pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// The 16 combination rules (`merge:with:`).
#[inline]
pub fn merge(rule: u16, s: u16, d: u16) -> u16 {
    match rule {
        0 => 0,
        1 => s & d,
        2 => s & !d,
        3 => s,
        4 => !s & d,
        5 => d,
        6 => s ^ d,
        7 => s | d,
        8 => !s & !d,
        9 => !s ^ d,
        10 => !d,
        11 => s | !d,
        12 => !s,
        13 => !s | d,
        14 => !s | !d,
        _ => 0xFFFF,
    }
}

/// The clipped operation: destination origin, source origin and extent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Clipped {
    sx: i32,
    sy: i32,
    dx: i32,
    dy: i32,
    w: i32,
    h: i32,
}

/// The book's `clipRange`, then a clip to the destination form.
fn clip(p: &Params, source: Option<(i32, i32)>, dest: (i32, i32)) -> Clipped {
    let (mut sx, mut dx, mut w);
    if p.dest_x >= p.clip_x {
        sx = p.source_x;
        dx = p.dest_x;
        w = p.width;
    } else {
        sx = p.source_x + (p.clip_x - p.dest_x);
        w = p.width - (p.clip_x - p.dest_x);
        dx = p.clip_x;
    }
    if dx + w > p.clip_x + p.clip_width {
        w -= (dx + w) - (p.clip_x + p.clip_width);
    }
    let (mut sy, mut dy, mut h);
    if p.dest_y >= p.clip_y {
        sy = p.source_y;
        dy = p.dest_y;
        h = p.height;
    } else {
        sy = p.source_y + p.clip_y - p.dest_y;
        h = p.height - (p.clip_y - p.dest_y);
        dy = p.clip_y;
    }
    if dy + h > p.clip_y + p.clip_height {
        h -= (dy + h) - (p.clip_y + p.clip_height);
    }
    // The book clips against the source unconditionally; with no source form
    // there is nothing to clip against.
    if let Some((src_w, src_h)) = source {
        if sx < 0 {
            dx -= sx;
            w += sx;
            sx = 0;
        }
        if sx + w > src_w {
            w -= sx + w - src_w;
        }
        if sy < 0 {
            dy -= sy;
            h += sy;
            sy = 0;
        }
        if sy + h > src_h {
            h -= sy + h - src_h;
        }
    }
    // Not in the book: keep the destination inside its form.
    let (dest_w, dest_h) = dest;
    if dx < 0 {
        sx -= dx;
        w += dx;
        dx = 0;
    }
    if dx + w > dest_w {
        w = dest_w - dx;
    }
    if dy < 0 {
        sy -= dy;
        h += dy;
        dy = 0;
    }
    if dy + h > dest_h {
        h = dest_h - dy;
    }
    Clipped {
        sx,
        sy,
        dx,
        dy,
        w,
        h,
    }
}

/// The 16 source bits starting at pixel `x` of source line `y`. Pixels
/// outside the line read as 0; the caller masks them off.
#[inline]
fn source_word(src: &FormBits, raster: i32, x: i32, y: i32) -> u16 {
    let word = |i: i32| -> u16 {
        if i < 0 || i >= raster {
            0
        } else {
            src.bits
                .get((y * raster + i) as usize)
                .copied()
                .unwrap_or(0)
        }
    };
    let i = x.div_euclid(16);
    let shift = x.rem_euclid(16);
    if shift == 0 {
        word(i)
    } else {
        ((word(i) as u32) << shift | (word(i + 1) as u32) >> (16 - shift)) as u16
    }
}

/// Performs `copyBits`. `dest` holds the destination form's bits; `source`
/// must not alias it (pass a copy when the source form is the destination
/// form). The caller checks that every form's bits are large enough with
/// `bits_fit` and that a halftone has at least 16 words. Returns the
/// destination rectangle that was written, if any.
pub fn copy_bits(
    dest: &mut [u16],
    dest_width: i32,
    dest_height: i32,
    source: Option<FormBits>,
    halftone: Option<&[u16]>,
    p: &Params,
) -> Option<Rect> {
    let c = clip(
        p,
        source.map(|s| (s.width, s.height)),
        (dest_width, dest_height),
    );
    if c.w <= 0 || c.h <= 0 {
        return None;
    }
    let dest_raster = raster(dest_width);
    let source_raster = source.map_or(0, |s| raster(s.width));
    let first = c.dx >> 4;
    let last = (c.dx + c.w - 1) >> 4;
    for row in 0..c.h {
        let y = c.dy + row;
        let halftone_word = match halftone {
            Some(h) => h.get((y & 15) as usize).copied().unwrap_or(0xFFFF),
            None => 0xFFFF,
        };
        let line = (y * dest_raster) as usize;
        for k in first..=last {
            let lo = c.dx.max(k * 16) - k * 16;
            let hi = (c.dx + c.w).min(k * 16 + 16) - k * 16;
            let mask = ((0xFFFFu32 >> lo) & (0xFFFFu32 << (16 - hi))) as u16;
            let s = match &source {
                Some(src) => {
                    source_word(src, source_raster, c.sx + (k * 16 - c.dx), c.sy + row)
                        & halftone_word
                }
                None => halftone_word,
            };
            let Some(d) = dest.get_mut(line + k as usize) else {
                continue;
            };
            let m = merge(p.rule, s, *d);
            *d = (m & mask) | (*d & !mask);
        }
    }
    Some(Rect {
        x: c.dx,
        y: c.dy,
        width: c.w,
        height: c.h,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A direct port of the Blue Book's word loop (tape `VMsrc/BitBlt`),
    /// for comparison. Out-of-range reads give 0 (the book's last-word fetch
    /// can read one word past the source); the tests keep the clipping
    /// rectangle inside the destination, as the book assumes.
    #[allow(clippy::too_many_arguments)]
    fn blue_book(
        dest: &mut Vec<u16>,
        dest_w: i32,
        source_is_dest: bool,
        source: Option<(Vec<u16>, i32, i32)>,
        halftone: Option<&[u16]>,
        p: &Params,
        dest_h: i32,
    ) {
        const RIGHT_MASKS: [u16; 17] = [
            0, 0x1, 0x3, 0x7, 0xF, 0x1F, 0x3F, 0x7F, 0xFF, 0x1FF, 0x3FF, 0x7FF, 0xFFF, 0x1FFF,
            0x3FFF, 0x7FFF, 0xFFFF,
        ];
        let src_dims = if source_is_dest {
            Some((dest_w, dest_h))
        } else {
            source.as_ref().map(|s| (s.1, s.2))
        };
        // clipRange (without the extra destination clip, which these tests avoid needing).
        let (mut sx, mut dx, mut w);
        if p.dest_x >= p.clip_x {
            sx = p.source_x;
            dx = p.dest_x;
            w = p.width;
        } else {
            sx = p.source_x + (p.clip_x - p.dest_x);
            w = p.width - (p.clip_x - p.dest_x);
            dx = p.clip_x;
        }
        if dx + w > p.clip_x + p.clip_width {
            w -= (dx + w) - (p.clip_x + p.clip_width);
        }
        let (mut sy, mut dy, mut h);
        if p.dest_y >= p.clip_y {
            sy = p.source_y;
            dy = p.dest_y;
            h = p.height;
        } else {
            sy = p.source_y + p.clip_y - p.dest_y;
            h = p.height - (p.clip_y - p.dest_y);
            dy = p.clip_y;
        }
        if dy + h > p.clip_y + p.clip_height {
            h -= (dy + h) - (p.clip_y + p.clip_height);
        }
        if let Some((sw, sh)) = src_dims {
            if sx < 0 {
                dx -= sx;
                w += sx;
                sx = 0;
            }
            if sx + w > sw {
                w -= sx + w - sw;
            }
            if sy < 0 {
                dy -= sy;
                h += sy;
                sy = 0;
            }
            if sy + h > sh {
                h -= sy + h - sh;
            }
        }
        if w <= 0 || h <= 0 {
            return;
        }
        // computeMasks
        let dest_raster = (dest_w - 1).div_euclid(16) + 1;
        let source_raster = src_dims.map_or(0, |(sw, _)| (sw - 1).div_euclid(16) + 1);
        let skew = (sx - dx) & 15;
        let start_bits = 16 - (dx & 15);
        let mut mask1 = RIGHT_MASKS[start_bits as usize];
        let end_bits = 15 - ((dx + w - 1) & 15);
        let mut mask2 = !RIGHT_MASKS[end_bits as usize];
        let mut skew_mask = if skew == 0 {
            0
        } else {
            RIGHT_MASKS[(16 - skew) as usize]
        };
        let n_words;
        if w < start_bits {
            mask1 &= mask2;
            mask2 = 0;
            n_words = 1;
        } else {
            n_words = (w - start_bits - 1).div_euclid(16) + 2;
        }
        // checkOverlap
        let (mut h_dir, mut v_dir) = (1i32, 1i32);
        if source_is_dest && dy >= sy {
            if dy > sy {
                v_dir = -1;
                sy = sy + h - 1;
                dy = dy + h - 1;
            } else if dx > sx {
                h_dir = -1;
                sx = sx + w - 1;
                dx = dx + w - 1;
                skew_mask = !skew_mask;
                // The tape's text swaps the masks unconditionally, which stores
                // nothing when a line is a single word (mask2 is then 0). Only
                // swapping when there are two or more words is what the copy
                // needs; the per-pixel test below confirms it.
                if n_words > 1 {
                    std::mem::swap(&mut mask1, &mut mask2);
                }
            }
        }
        // calculateOffsets
        let has_source = src_dims.is_some();
        let mut preload = has_source && skew != 0 && skew <= (sx & 15);
        if h_dir < 0 {
            preload = !preload;
        }
        let mut source_index = sy * source_raster + sx.div_euclid(16);
        let mut dest_index = dy * dest_raster + dx.div_euclid(16);
        let source_delta = source_raster * v_dir - (n_words + if preload { 1 } else { 0 }) * h_dir;
        let dest_delta = dest_raster * v_dir - n_words * h_dir;
        // copyLoop
        let read_src = |dest: &Vec<u16>, i: i32| -> u16 {
            let v = if source_is_dest {
                dest
            } else {
                &source.as_ref().unwrap().0
            };
            if i < 0 {
                0
            } else {
                v.get(i as usize).copied().unwrap_or(0)
            }
        };
        for _ in 0..h {
            let halftone_word = match halftone {
                Some(hb) => {
                    let v = hb[(dy & 15) as usize];
                    dy += v_dir;
                    v
                }
                None => 0xFFFF,
            };
            let mut skew_word = halftone_word;
            let mut prev_word: u16 = if preload {
                let v = read_src(dest, source_index);
                source_index += h_dir;
                v
            } else {
                0
            };
            let mut merge_mask = mask1;
            for word in 1..=n_words {
                if has_source {
                    prev_word &= skew_mask;
                    let this_word = read_src(dest, source_index);
                    skew_word = prev_word | (this_word & !skew_mask);
                    prev_word = this_word;
                    skew_word = skew_word.rotate_left(skew as u32);
                }
                let d = dest[dest_index as usize];
                let merge_word = merge(p.rule, skew_word & halftone_word, d);
                dest[dest_index as usize] = (merge_mask & merge_word) | (!merge_mask & d);
                source_index += h_dir;
                dest_index += h_dir;
                merge_mask = if word == n_words - 1 { mask2 } else { 0xFFFF };
            }
            source_index += source_delta;
            dest_index += dest_delta;
        }
    }

    /// A small deterministic generator (xorshift), so the tests need no crates.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn range(&mut self, lo: i32, hi: i32) -> i32 {
            lo + (self.next() % (hi - lo + 1) as u64) as i32
        }
        fn words(&mut self, n: usize) -> Vec<u16> {
            (0..n).map(|_| self.next() as u16).collect()
        }
    }

    #[test]
    fn matches_blue_book_word_loop() {
        let mut rng = Rng(0x2545F4914F6CDD1D);
        for case in 0..20000 {
            let dest_w = rng.range(1, 80);
            let dest_h = rng.range(1, 12);
            let dr = raster(dest_w) as usize;
            let mut dest = rng.words(dr * dest_h as usize);
            let kind = rng.range(0, 2); // 0: no source, 1: other form, 2: same form
            let src = match kind {
                1 => {
                    let sw = rng.range(1, 80);
                    let sh = rng.range(1, 12);
                    let bits = rng.words(raster(sw) as usize * sh as usize);
                    Some((bits, sw, sh))
                }
                _ => None,
            };
            let ht = rng.words(16);
            let halftone = (rng.range(0, 2) == 0).then_some(&ht[..]);
            // Clipping rectangle inside the destination, as the book assumes.
            let clip_x = rng.range(0, dest_w - 1);
            let clip_y = rng.range(0, dest_h - 1);
            let p = Params {
                rule: rng.range(0, 15) as u16,
                dest_x: rng.range(-20, dest_w + 5),
                dest_y: rng.range(-5, dest_h + 3),
                width: rng.range(0, 90),
                height: rng.range(0, 14),
                source_x: rng.range(-20, 90),
                source_y: rng.range(-5, 14),
                clip_x,
                clip_y,
                clip_width: rng.range(0, dest_w - clip_x),
                clip_height: rng.range(0, dest_h - clip_y),
            };
            let mut expected = dest.clone();
            blue_book(
                &mut expected,
                dest_w,
                kind == 2,
                src.clone(),
                halftone,
                &p,
                dest_h,
            );
            let copy;
            let source = match kind {
                1 => {
                    let s = src.as_ref().unwrap();
                    Some(FormBits {
                        bits: &s.0,
                        width: s.1,
                        height: s.2,
                    })
                }
                2 => {
                    copy = dest.clone();
                    Some(FormBits {
                        bits: &copy,
                        width: dest_w,
                        height: dest_h,
                    })
                }
                _ => None,
            };
            copy_bits(&mut dest, dest_w, dest_h, source, halftone, &p);
            assert_eq!(
                dest, expected,
                "case {case}: {p:?} kind {kind} dest {dest_w}x{dest_h}"
            );
        }
    }

    fn pixel(bits: &[u16], raster: i32, x: i32, y: i32) -> u16 {
        (bits[(y * raster + x / 16) as usize] >> (15 - x % 16)) & 1
    }

    /// Pixel by pixel, from a snapshot of the source: what copyBits means.
    #[test]
    fn matches_per_pixel_definition() {
        let mut rng = Rng(0xD1B54A32D192ED03);
        for case in 0..5000 {
            let dest_w = rng.range(1, 70);
            let dest_h = rng.range(1, 10);
            let dr = raster(dest_w);
            let mut dest = rng.words((dr * dest_h) as usize);
            let same = rng.range(0, 1) == 1;
            let (src, sw, sh) = if same {
                (dest.clone(), dest_w, dest_h)
            } else {
                let sw = rng.range(1, 70);
                let sh = rng.range(1, 10);
                (rng.words((raster(sw) * sh) as usize), sw, sh)
            };
            let ht = rng.words(16);
            let p = Params {
                rule: rng.range(0, 15) as u16,
                dest_x: rng.range(-20, dest_w + 5),
                dest_y: rng.range(-5, dest_h + 3),
                width: rng.range(0, 90),
                height: rng.range(0, 14),
                source_x: rng.range(-20, 80),
                source_y: rng.range(-5, 12),
                clip_x: rng.range(-10, dest_w),
                clip_y: rng.range(-3, dest_h),
                clip_width: rng.range(0, 100),
                clip_height: rng.range(0, 14),
            };
            let before = dest.clone();
            let source = FormBits {
                bits: &src,
                width: sw,
                height: sh,
            };
            let r = copy_bits(&mut dest, dest_w, dest_h, Some(source), Some(&ht), &p);
            let c = clip(&p, Some((sw, sh)), (dest_w, dest_h));
            for y in 0..dest_h {
                for x in 0..dest_w {
                    let d = pixel(&before, dr, x, y);
                    let inside = c.w > 0
                        && c.h > 0
                        && (c.dx..c.dx + c.w).contains(&x)
                        && (c.dy..c.dy + c.h).contains(&y);
                    let want = if inside {
                        let s = pixel(&src, raster(sw), c.sx + x - c.dx, c.sy + y - c.dy)
                            & (ht[(y & 15) as usize] >> (15 - x % 16))
                            & 1;
                        merge(p.rule, s, d) & 1
                    } else {
                        d
                    };
                    assert_eq!(
                        pixel(&dest, dr, x, y),
                        want,
                        "case {case} at {x},{y}: {p:?}"
                    );
                }
            }
            assert_eq!(r.is_some(), c.w > 0 && c.h > 0);
        }
    }

    #[test]
    fn never_writes_outside_the_destination() {
        let mut rng = Rng(0x9E3779B97F4A7C15);
        for _ in 0..5000 {
            let dest_w = rng.range(1, 40);
            let dest_h = rng.range(1, 8);
            let n = raster(dest_w) as usize * dest_h as usize;
            // Guard words around the destination must stay untouched.
            let mut buf = vec![0u16; n + 8];
            let p = Params {
                rule: 15,
                dest_x: rng.range(-100, 100),
                dest_y: rng.range(-100, 100),
                width: rng.range(-10, 200),
                height: rng.range(-10, 200),
                source_x: 0,
                source_y: 0,
                clip_x: rng.range(-100, 100),
                clip_y: rng.range(-100, 100),
                clip_width: rng.range(-10, 300),
                clip_height: rng.range(-10, 300),
            };
            let (head, rest) = buf.split_at_mut(4);
            let (dest, tail) = rest.split_at_mut(n);
            copy_bits(dest, dest_w, dest_h, None, None, &p);
            assert!(head.iter().chain(tail.iter()).all(|&w| w == 0));
            // Pixels past the form's width in the last word stay clear.
            let pad = raster(dest_w) * 16 - dest_w;
            if pad > 0 {
                for row in 0..dest_h as usize {
                    let last = dest[row * raster(dest_w) as usize + raster(dest_w) as usize - 1];
                    assert_eq!(last & ((1u16 << pad) - 1), 0);
                }
            }
        }
    }

    #[test]
    fn copies_a_glyph_at_an_unaligned_position() {
        // A 3x2 source "glyph" copied with rule 3 (store) to x=14 of a 32-pixel line.
        let src = [0b1010_0000_0000_0000u16, 0b0100_0000_0000_0000];
        let mut dest = vec![0u16; 4];
        let p = Params {
            rule: 3,
            dest_x: 14,
            dest_y: 0,
            width: 3,
            height: 2,
            clip_width: 32,
            clip_height: 2,
            ..Params::default()
        };
        let r = copy_bits(
            &mut dest,
            32,
            2,
            Some(FormBits {
                bits: &src,
                width: 3,
                height: 2,
            }),
            None,
            &p,
        );
        assert_eq!(
            r,
            Some(Rect {
                x: 14,
                y: 0,
                width: 3,
                height: 2
            })
        );
        assert_eq!(dest, vec![0b10, 0b1000_0000_0000_0000, 0b01, 0]);
    }
}
