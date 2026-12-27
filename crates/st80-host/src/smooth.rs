//! Smoothing for the one-bit forms (Format menu, Smooth Pixels;
//! `st80 --smooth`). A form shown at `per` screen pixels per form pixel is
//! first doubled with the Scale2x rule (Andrea Mazzoleni's form of Eric
//! Johnston's EPX), which fills in the inside corner of each stair step of
//! a slanted or curved edge and cuts off the outer corner of a shape. The
//! smoothing takes those changed half-pixels half-way, as grey, and keeps
//! every other pixel black or white; the result is then brought from twice
//! the form's size to `per` times by averaging.
//!
//! So steps and the outer corners of shapes get grey, while straight
//! edges, lines, lone pixels and the grey patterns of the Smalltalk screen
//! stay exactly as the image drew them. The image is not involved: it
//! still draws in black and white, and the smoothing happens only on the
//! way to the screen.

/// The doubled form's half-pixels per form pixel.
const SUPER: usize = 2;
/// The grey of a half-pixel Scale2x changed: half-way.
const CHANGED: u32 = 128;

/// The black and white form `src` (`width` x `height`, true for black)
/// smoothed at `per` screen pixels per form pixel: `width * per` x
/// `height * per` grey levels, 0 for white to 255 for black.
pub(crate) fn smooth(src: &[bool], width: usize, height: usize, per: usize) -> Vec<u8> {
    let per = per.max(1);
    let doubled = scale2x(src, width, height);
    let w2 = width * SUPER;
    // Each half-pixel's grey level.
    let level = |x2: usize, y2: usize| -> u32 {
        let was = src[(y2 / SUPER) * width + x2 / SUPER];
        let now = doubled[y2 * w2 + x2];
        match (was, now) {
            (true, true) => 255,
            (false, false) => 0,
            _ => CHANGED,
        }
    };
    let (out_w, out_h) = (width * per, height * per);
    let mut out = vec![0u8; out_w * out_h];
    // Each output pixel covers SUPER/per half-pixels in each direction;
    // each half-pixel counts by how much of it the output pixel covers,
    // in units of 1/per of a half-pixel, SUPER in all along an axis.
    let spans: Vec<Vec<(usize, usize)>> = (0..per).map(|i| span(i, per)).collect();
    let full = (SUPER * SUPER) as u32;
    for oy in 0..out_h {
        let (fy, iy) = (oy / per, oy % per);
        for ox in 0..out_w {
            let (fx, ix) = (ox / per, ox % per);
            let mut sum = 0u32;
            for &(sy, wy) in &spans[iy] {
                for &(sx, wx) in &spans[ix] {
                    sum += level(fx * SUPER + sx, fy * SUPER + sy) * (wy * wx) as u32;
                }
            }
            out[oy * out_w + ox] = ((sum + full / 2) / full) as u8;
        }
    }
    out
}

/// The half-pixels, within one form pixel's SUPER, that output pixel
/// `i` of `per` covers, each with how much it covers it in units of 1/per
/// of a half-pixel: SUPER in all.
fn span(i: usize, per: usize) -> Vec<(usize, usize)> {
    // In units of 1/per of a half-pixel the output pixel runs from
    // i*SUPER to (i+1)*SUPER, and half-pixel s from s*per to (s+1)*per.
    let (start, end) = (i * SUPER, (i + 1) * SUPER);
    (0..SUPER)
        .filter_map(|s| {
            let (a, b) = (s * per, (s + 1) * per);
            let covered = end.min(b).saturating_sub(start.max(a));
            (covered > 0).then_some((s, covered))
        })
        .collect()
}

/// Doubles `src` (`width` x `height`) with the Scale2x rule: each pixel
/// becomes four, and a corner takes the colour of the two neighbours that
/// meet there when they agree with each other and not with the other two.
fn scale2x(src: &[bool], width: usize, height: usize) -> Vec<bool> {
    let w2 = width * 2;
    let mut out = vec![false; w2 * height * 2];
    for y in 0..height {
        let (up, down) = (before(y, height), after(y, height));
        for x in 0..width {
            let (left, right) = (before(x, width), after(x, width));
            let e = src[y * width + x];
            let b = src[up * width + x];
            let h = src[down * width + x];
            let d = src[y * width + left];
            let f = src[y * width + right];
            let (e0, e1, e2, e3) = if b != h && d != f {
                (
                    if d == b { d } else { e },
                    if b == f { f } else { e },
                    if d == h { d } else { e },
                    if h == f { f } else { e },
                )
            } else {
                (e, e, e, e)
            };
            let at = y * 2 * w2 + x * 2;
            out[at] = e0;
            out[at + 1] = e1;
            out[at + w2] = e2;
            out[at + w2 + 1] = e3;
        }
    }
    out
}

/// The neighbour before `i` of `n` along an axis. Past the edge the form
/// is taken as mirrored, so that an edge looks like neither a corner nor a
/// step.
fn before(i: usize, n: usize) -> usize {
    if i > 0 {
        i - 1
    } else {
        1.min(n - 1)
    }
}

/// The neighbour after `i` of `n`, mirrored past the edge.
fn after(i: usize, n: usize) -> usize {
    if i + 1 < n {
        i + 1
    } else {
        i.saturating_sub(1)
    }
}

/// The screen colour (0x00RRGGBB) of a grey level from [`smooth`].
pub(crate) fn colour(level: u8) -> u32 {
    let v = u32::from(255 - level);
    (v << 16) | (v << 8) | v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(rows: &[&str]) -> (Vec<bool>, usize, usize) {
        let w = rows[0].len();
        let bits = rows
            .iter()
            .flat_map(|r| r.bytes().map(|c| c == b'#'))
            .collect();
        (bits, w, rows.len())
    }

    #[test]
    fn lines_pixels_and_patterns_stay_black_and_white() {
        // A line with its ends, a lone pixel, and the screen's grey
        // checkerboard.
        for rows in [
            &["......", ".####.", "......"][..],
            &["...", ".#.", "..."][..],
            &["#.#.", ".#.#", "#.#.", ".#.#"][..],
        ] {
            let (src, w, h) = form(rows);
            for per in [2usize, 4] {
                let out = smooth(&src, w, h, per);
                for (i, &level) in out.iter().enumerate() {
                    let (x, y) = (i % (w * per) / per, i / (w * per) / per);
                    let want = if src[y * w + x] { 255 } else { 0 };
                    assert_eq!(level, want, "{rows:?} at {per}: pixel {i}");
                }
            }
        }
    }

    #[test]
    fn steps_get_grey() {
        // A diagonal: where two pixels touch at a corner, the half-pixels
        // between them turn half grey, at 2 screen pixels per form pixel.
        let (src, w, h) = form(&[".....", ".#...", "..#..", "...#.", "....."]);
        let out = smooth(&src, w, h, 2);
        let at = |x: usize, y: usize| out[y * w * 2 + x];
        // Form pixels (1,1) and (2,2) touch at a corner: the white pixels
        // beside the joint, (2,1) and (1,2), get their half-pixel nearest
        // to it filled half-way.
        assert_eq!((at(4, 3), at(3, 4)), (128, 128));
        // The pixels themselves stay black, away from the line white.
        assert_eq!((at(2, 2), at(4, 4), at(0, 8)), (255, 255, 0));
    }

    #[test]
    fn corners_turn_grey_but_edges_stay() {
        // A 2x2 block: each of its pixels has one outer corner, which
        // turns half grey; the others stay black.
        let (src, w, h) = form(&["....", ".##.", ".##.", "...."]);
        let out = smooth(&src, w, h, 2);
        let at = |x: usize, y: usize| out[y * w * 2 + x];
        assert_eq!(
            (at(2, 2), at(3, 2), at(2, 3), at(3, 3)),
            (128, 255, 255, 255)
        );
        assert_eq!((at(5, 5), at(4, 4)), (128, 255));
    }

    #[test]
    fn other_scales_average() {
        for per in 1..=6 {
            for i in 0..per {
                let total: usize = span(i, per).iter().map(|&(_, c)| c).sum();
                assert_eq!(total, SUPER, "per {per}, pixel {i}");
            }
        }
        // All black stays black at any scale; at 1 a block's corner pixel
        // is a quarter grey lighter.
        assert!(smooth(&[true; 6], 3, 2, 3).iter().all(|&l| l == 255));
        let (src, w, h) = form(&["....", ".##.", ".##.", "...."]);
        let out = smooth(&src, w, h, 1);
        assert_eq!((out[5], out[6]), (223, 223));
    }

    #[test]
    fn colours_run_from_white_to_black() {
        assert_eq!(colour(0), 0xFFFFFF);
        assert_eq!(colour(255), 0x000000);
        assert_eq!(colour(128), 0x7F7F7F);
    }
}
