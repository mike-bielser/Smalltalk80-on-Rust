//! Object pointers and the Blue Book's guaranteed object pointers.
//!
//! An object pointer (oop) is a 16-bit word. If its low-order bit is 1 it is a
//! SmallInteger holding a 15-bit two's-complement value; otherwise it is an even
//! index into the object table (Blue Book, chapter 27 and 30).

/// A 16-bit object pointer.
pub type Oop = u16;

/// Smallest SmallInteger value (-2^14).
pub const MIN_INT: i32 = -16384;
/// Largest SmallInteger value (2^14 - 1).
pub const MAX_INT: i32 = 16383;

#[inline]
pub fn is_int(oop: Oop) -> bool {
    oop & 1 == 1
}

/// The value of a SmallInteger oop. Callers check `is_int` first.
#[inline]
pub fn int_value(oop: Oop) -> i32 {
    ((oop as i16) >> 1) as i32
}

#[inline]
pub fn is_int_value(v: i32) -> bool {
    (MIN_INT..=MAX_INT).contains(&v)
}

/// The SmallInteger oop for `v`, or `None` if `v` does not fit in 15 bits.
#[inline]
pub fn int_oop(v: i32) -> Option<Oop> {
    if is_int_value(v) {
        Some((((v as i16) << 1) | 1) as u16)
    } else {
        None
    }
}

/// Extracts bits `first..=last` of a 16-bit word using the Blue Book's bit
/// numbering, where bit 0 is the most significant bit.
#[inline]
pub fn extract_bits(first: u32, last: u32, word: u16) -> u16 {
    let width = last - first + 1;
    (word >> (15 - last)) & ((1u32 << width) - 1) as u16
}

// --- Guaranteed object pointers (Blue Book chapter 27) ---------------------
// Values confirmed against the Blue Book text: NIL..TRUE, SCHEDULER_ASSOCIATION,
// CLASS_STRING, CLASS_ARRAY, CLASS_METHOD_CONTEXT, CLASS_BLOCK_CONTEXT,
// CLASS_POINT, CLASS_LARGE_POSITIVE_INTEGER, CLASS_MESSAGE, CLASS_CHARACTER,
// the three selectors, SPECIAL_SELECTORS and CHARACTER_TABLE.
pub const MINUS_ONE: Oop = 65535;
pub const ZERO: Oop = 1;
pub const ONE: Oop = 3;
pub const TWO: Oop = 5;
pub const NIL: Oop = 2;
pub const FALSE: Oop = 4;
pub const TRUE: Oop = 6;
pub const SCHEDULER_ASSOCIATION: Oop = 8;
pub const CLASS_STRING: Oop = 14;
pub const CLASS_ARRAY: Oop = 16;
pub const CLASS_METHOD_CONTEXT: Oop = 22;
pub const CLASS_BLOCK_CONTEXT: Oop = 24;
pub const CLASS_POINT: Oop = 26;
pub const CLASS_LARGE_POSITIVE_INTEGER: Oop = 28;
pub const CLASS_MESSAGE: Oop = 32;
pub const CLASS_CHARACTER: Oop = 40;
pub const DOES_NOT_UNDERSTAND_SELECTOR: Oop = 42;
pub const CANNOT_RETURN_SELECTOR: Oop = 44;
pub const SPECIAL_SELECTORS: Oop = 48;
pub const CHARACTER_TABLE: Oop = 50;
pub const MUST_BE_BOOLEAN_SELECTOR: Oop = 52;

// The Blue Book leaves these four undefined (its own simulation code marks
// SmallInteger's and CompiledMethod's class "not defined"); they come from the
// image. The Xerox V2 tape's `class.oops` file confirms these values, and so
// does matching its reference traces. `image::validate` checks only the
// classes of nil, true and false and that every object's class exists; it
// does not check these four, so an image with a different layout would be
// misread rather than refused.
pub const CLASS_SMALL_INTEGER: Oop = 12;
pub const CLASS_FLOAT: Oop = 20;
pub const CLASS_COMPILED_METHOD: Oop = 34;
pub const CLASS_SEMAPHORE: Oop = 38;

/// Highest guaranteed object pointer; all objects up to this are GC roots.
pub const LAST_SPECIAL_OOP: Oop = 52;

// --- Field indices (Blue Book chapters 27 and 29) ---------------------------
pub mod idx {
    // Association
    pub const VALUE: usize = 1;
    // CompiledMethod
    pub const HEADER: usize = 0;
    pub const LITERAL_START: usize = 1;
    // MethodContext
    pub const SENDER: usize = 0;
    pub const INSTRUCTION_POINTER: usize = 1;
    pub const STACK_POINTER: usize = 2;
    pub const METHOD: usize = 3;
    pub const RECEIVER: usize = 5;
    pub const TEMP_FRAME_START: usize = 6;
    // BlockContext
    pub const CALLER: usize = 0;
    pub const BLOCK_ARGUMENT_COUNT: usize = 3;
    pub const INITIAL_IP: usize = 4;
    pub const HOME: usize = 5;
    // Class
    pub const SUPERCLASS: usize = 0;
    pub const MESSAGE_DICTIONARY: usize = 1;
    pub const INSTANCE_SPECIFICATION: usize = 2;
    // MethodDictionary
    pub const METHOD_ARRAY: usize = 1;
    pub const SELECTOR_START: usize = 2;
    // Message
    pub const MESSAGE_SELECTOR: usize = 0;
    pub const MESSAGE_ARGUMENTS: usize = 1;
    pub const MESSAGE_SIZE: usize = 2;
    // ProcessorScheduler
    pub const PROCESS_LISTS: usize = 0;
    pub const ACTIVE_PROCESS: usize = 1;
    // LinkedList
    pub const FIRST_LINK: usize = 0;
    pub const LAST_LINK: usize = 1;
    // Semaphore
    pub const EXCESS_SIGNALS: usize = 2;
    // Link / Process
    pub const NEXT_LINK: usize = 0;
    pub const SUSPENDED_CONTEXT: usize = 1;
    pub const PRIORITY: usize = 2;
    pub const MY_LIST: usize = 3;
    // Point
    pub const X: usize = 0;
    pub const Y: usize = 1;
    pub const CLASS_POINT_SIZE: usize = 2;
    // Character
    pub const CHARACTER_VALUE: usize = 0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_integer_encoding_matches_blue_book_constants() {
        assert_eq!(int_oop(-1), Some(MINUS_ONE));
        assert_eq!(int_oop(0), Some(ZERO));
        assert_eq!(int_oop(1), Some(ONE));
        assert_eq!(int_oop(2), Some(TWO));
        assert_eq!(int_value(MINUS_ONE), -1);
        assert_eq!(int_oop(MAX_INT).map(int_value), Some(MAX_INT));
        assert_eq!(int_oop(MIN_INT).map(int_value), Some(MIN_INT));
        assert_eq!(int_oop(MAX_INT + 1), None);
        assert_eq!(int_oop(MIN_INT - 1), None);
    }

    #[test]
    fn extract_bits_uses_msb_zero_numbering() {
        assert_eq!(extract_bits(0, 0, 0x8000), 1);
        assert_eq!(extract_bits(0, 2, 0xE000), 7);
        assert_eq!(extract_bits(15, 15, 0x0001), 1);
        assert_eq!(extract_bits(9, 14, 0b0000_0001_0000_0010), 0b000001);
    }
}
