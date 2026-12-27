//! The optional text and line primitives of the Blue Book (103-105):
//! `CharacterScanner>>scanCharactersFrom:to:in:rightX:stopConditions:displaying:`,
//! `BitBlt>>drawLoopX:Y:` and the byte and word `replaceFrom:to:with:startingAt:`
//! family. The image has Smalltalk code for all three, which runs when a
//! primitive fails; each primitive here does exactly what that code does
//! (`Smalltalk-80.sources`), only faster.
//!
//! A primitive that fails falls back to that Smalltalk code from the start,
//! so these primitives check everything before they change anything: a
//! scan that drew half a line and then failed would draw it twice.

use crate::interpreter::{Interpreter, VmResult};
use crate::io::Blt;
use crate::memory::Body;
use crate::oop::{self, int_oop, int_value, is_int, is_int_value, Oop};

// CharacterScanner's instance variables after BitBlt's fourteen.
const SCANNER_LAST_INDEX: usize = 14;
const SCANNER_X_TABLE: usize = 15;
const SCANNER_STOP_CONDITIONS: usize = 16;
// BitBlt fields the primitives update.
const BITBLT_DEST_X: usize = 4;
const BITBLT_DEST_Y: usize = 5;
const BITBLT_WIDTH: usize = 6;
const BITBLT_SOURCE_X: usize = 8;
// TextConstants EndOfRun and CrossedX: indices into the stop conditions.
const END_OF_RUN: i32 = 257;
const CROSSED_X: i32 = 258;

impl Interpreter {
    pub(crate) fn primitive_scanning(&mut self, index: usize) -> VmResult<bool> {
        match index {
            103 => self.prim_scan_characters(),
            104 => self.prim_draw_loop(),
            105 => self.prim_replace_from(),
            _ => Ok(false),
        }
    }

    /// Symbol, the class of the selectors the VM knows by oop.
    fn symbol_class(&self) -> VmResult<Oop> {
        Ok(self.mem.class_of(oop::DOES_NOT_UNDERSTAND_SELECTOR)?)
    }

    fn small_int_at(&self, offset: usize) -> VmResult<Option<i32>> {
        let v = self.stack_value(offset)?;
        Ok(is_int(v).then(|| int_value(v)))
    }

    fn int_field(&self, oop: Oop, index: usize) -> VmResult<Option<i32>> {
        let v = self.mem.fetch_pointer(oop, index)?;
        Ok(is_int(v).then(|| int_value(v)))
    }

    /// A pointer object's field `index` (from 1, as `at:`), if in range.
    fn array_at(&self, array: Oop, index: i32) -> VmResult<Option<Oop>> {
        if is_int(array) || !self.mem.is_pointers(array) || index < 1 {
            return Ok(None);
        }
        let i = index as usize - 1;
        if i >= self.mem.length_of(array)? {
            return Ok(None);
        }
        Ok(Some(self.mem.fetch_pointer(array, i)?))
    }

    /// scanCharactersFrom: startIndex to: stopIndex in: sourceString
    /// rightX: rightX stopConditions: stops displaying: display
    fn prim_scan_characters(&mut self) -> VmResult<bool> {
        let scanner = self.stack_value(6)?;
        let (Some(start), Some(stop)) = (self.small_int_at(5)?, self.small_int_at(4)?) else {
            return Ok(false);
        };
        let source = self.stack_value(3)?;
        let Some(right_x) = self.small_int_at(2)? else {
            return Ok(false);
        };
        let stops = self.stack_value(1)?;
        let display = match self.stack_value(0)? {
            oop::TRUE => true,
            oop::FALSE => false,
            _ => return Ok(false),
        };
        if is_int(scanner)
            || !self.mem.is_pointers(scanner)
            || self.mem.length_of(scanner)? <= SCANNER_STOP_CONDITIONS
        {
            return Ok(false);
        }
        // `at:` must answer Characters, so a String or a Symbol.
        if is_int(source) {
            return Ok(false);
        }
        let class = self.mem.class_of(source)?;
        if class != oop::CLASS_STRING && class != self.symbol_class()? {
            return Ok(false);
        }
        let chars = match &self.mem.get(source)?.body {
            Body::Bytes(v) => v.clone(),
            _ => return Ok(false),
        };
        let x_table = self.mem.fetch_pointer(scanner, SCANNER_X_TABLE)?;
        let stop_conditions = self.mem.fetch_pointer(scanner, SCANNER_STOP_CONDITIONS)?;
        let Some(mut dest_x) = self.int_field(scanner, BITBLT_DEST_X)? else {
            return Ok(false);
        };
        // sourceX and width are only written, and may be nil until then.
        let mut glyph: Option<(i32, i32)> = None;
        let blt = if display {
            match self.load_blt_setting(scanner, &[BITBLT_SOURCE_X, BITBLT_WIDTH])? {
                Some(b) => Some(b),
                None => return Ok(false),
            }
        } else {
            None
        };

        // First pass: run the Smalltalk loop without drawing, failing on
        // anything that would make it fail or leave SmallIntegers.
        let mut last_index = start;
        let mut glyphs: Vec<(i32, i32, i32)> = Vec::new(); // dest x, source x, width
        let end_stop = loop {
            if last_index > stop {
                last_index = stop;
                break END_OF_RUN;
            }
            if last_index < 1 || last_index as usize > chars.len() {
                return Ok(false);
            }
            let ascii = chars[last_index as usize - 1] as i32;
            let Some(condition) = self.array_at(stop_conditions, ascii + 1)? else {
                return Ok(false);
            };
            if condition != oop::NIL {
                break ascii + 1;
            }
            let (Some(x0), Some(x1)) = (
                self.array_at(x_table, ascii + 1)?,
                self.array_at(x_table, ascii + 2)?,
            ) else {
                return Ok(false);
            };
            if !is_int(x0) || !is_int(x1) {
                return Ok(false);
            }
            let source_x = int_value(x0);
            let width = int_value(x1) - source_x;
            let next_dest_x = dest_x + width;
            if !is_int_value(width) || !is_int_value(next_dest_x) {
                return Ok(false);
            }
            glyph = Some((source_x, width));
            if next_dest_x > right_x {
                break CROSSED_X;
            }
            if display {
                glyphs.push((dest_x, source_x, width));
            }
            dest_x = next_dest_x;
            last_index += 1;
            if !is_int_value(last_index) {
                return Ok(false);
            }
        };
        let Some(answer) = self.array_at(stops, end_stop)? else {
            return Ok(false);
        };

        // Second pass: draw. Nothing below can fail the primitive.
        if let Some(mut blt) = blt {
            for (x, sx, w) in glyphs {
                blt.p.dest_x = x;
                blt.p.source_x = sx;
                blt.p.width = w;
                if !self.run_blt(&blt)? {
                    // Cannot happen: load_blt checked the forms.
                    break;
                }
            }
        }
        let mut fields = vec![(SCANNER_LAST_INDEX, last_index), (BITBLT_DEST_X, dest_x)];
        if let Some((source_x, width)) = glyph {
            fields.push((BITBLT_SOURCE_X, source_x));
            fields.push((BITBLT_WIDTH, width));
        }
        for (field, v) in fields {
            self.mem
                .store_pointer(scanner, field, int_oop(v).expect("checked above"))?;
        }
        self.finish(7, answer)
    }

    /// drawLoopX: xDelta Y: yDelta, Bresenham's line with copyBits at
    /// every point.
    fn prim_draw_loop(&mut self) -> VmResult<bool> {
        let bb = self.stack_value(2)?;
        let (Some(x_delta), Some(y_delta)) = (self.small_int_at(1)?, self.small_int_at(0)?) else {
            return Ok(false);
        };
        let Some(mut blt) = self.load_blt(bb)? else {
            return Ok(false);
        };
        let (x0, y0) = (blt.p.dest_x, blt.p.dest_y);
        if !is_int_value(x0 + x_delta) || !is_int_value(y0 + y_delta) {
            return Ok(false);
        }
        let dx = x_delta.signum();
        let dy = y_delta.signum();
        let px = y_delta.abs();
        let py = x_delta.abs();
        self.draw_at(&mut blt, x0, y0)?;
        let (mut x, mut y) = (x0, y0);
        if py > px {
            // More horizontal.
            let mut p = py / 2;
            for _ in 0..py {
                x += dx;
                p -= px;
                if p < 0 {
                    y += dy;
                    p += py;
                }
                self.draw_at(&mut blt, x, y)?;
            }
        } else {
            // More vertical.
            let mut p = px / 2;
            for _ in 0..px {
                y += dy;
                p -= py;
                if p < 0 {
                    x += dx;
                    p += px;
                }
                self.draw_at(&mut blt, x, y)?;
            }
        }
        self.mem
            .store_pointer(bb, BITBLT_DEST_X, int_oop(x).expect("checked above"))?;
        self.mem
            .store_pointer(bb, BITBLT_DEST_Y, int_oop(y).expect("checked above"))?;
        self.pop_n(2)?;
        Ok(true)
    }

    fn draw_at(&mut self, blt: &mut Blt, x: i32, y: i32) -> VmResult<()> {
        blt.p.dest_x = x;
        blt.p.dest_y = y;
        self.run_blt(blt)?;
        Ok(())
    }

    /// replaceFrom: start to: stop with(String:|ByteArray:|:) replacement
    /// startingAt: repStart, between byte objects or between word objects,
    /// element by element from the first as the Smalltalk loop does.
    fn prim_replace_from(&mut self) -> VmResult<bool> {
        let receiver = self.stack_value(4)?;
        let (Some(start), Some(stop)) = (self.small_int_at(3)?, self.small_int_at(2)?) else {
            return Ok(false);
        };
        let replacement = self.stack_value(1)?;
        let Some(rep_start) = self.small_int_at(0)? else {
            return Ok(false);
        };
        // Symbols are not to be changed (Symbol>>at:put: refuses).
        if is_int(receiver)
            || is_int(replacement)
            || self.mem.class_of(receiver)? == self.symbol_class()?
        {
            return Ok(false);
        }
        if stop >= start {
            let len = |b: &Body| match b {
                Body::Bytes(v) => Some((true, v.len())),
                Body::Words(v) => Some((false, v.len())),
                _ => None,
            };
            let (Some((bytes, size)), Some((rep_bytes, rep_size))) = (
                len(&self.mem.get(receiver)?.body),
                len(&self.mem.get(replacement)?.body),
            ) else {
                return Ok(false);
            };
            let count = (stop - start + 1) as usize;
            if bytes != rep_bytes
                || start < 1
                || stop as usize > size
                || rep_start < 1
                || rep_start as usize - 1 + count > rep_size
            {
                return Ok(false);
            }
            let (to, from) = (start as usize - 1, rep_start as usize - 1);
            if receiver == replacement {
                // The Smalltalk loop copies forwards one element at a time,
                // which repeats elements when the ranges overlap that way.
                match &mut self.mem.get_mut(receiver)?.body {
                    Body::Bytes(v) => (0..count).for_each(|i| v[to + i] = v[from + i]),
                    Body::Words(v) => (0..count).for_each(|i| v[to + i] = v[from + i]),
                    _ => unreachable!("checked above"),
                }
            } else {
                let copied: Body = match &self.mem.get(replacement)?.body {
                    Body::Bytes(v) => Body::Bytes(v[from..from + count].to_vec()),
                    Body::Words(v) => Body::Words(v[from..from + count].to_vec()),
                    _ => unreachable!("checked above"),
                };
                match (&mut self.mem.get_mut(receiver)?.body, copied) {
                    (Body::Bytes(v), Body::Bytes(c)) => v[to..to + count].copy_from_slice(&c),
                    (Body::Words(v), Body::Words(c)) => v[to..to + count].copy_from_slice(&c),
                    _ => unreachable!("checked above"),
                }
            }
        }
        self.pop_n(4)?;
        Ok(true)
    }
}
