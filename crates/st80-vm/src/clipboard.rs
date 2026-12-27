//! Plain-text clipboard exchange with the host (primitives 166-168, used by
//! `smalltalk/HostClipboard.st`; unused by the Xerox image).
//!
//! The host's clipboard holds Unicode text with LF or CR LF line ends; the
//! image's Strings hold bytes, with CR as the line end and only the
//! printable ASCII characters in its fonts. The VM converts both ways, so
//! the image only ever sees bytes it can show:
//!
//! * host to image: CR LF and LF become CR; tab stays; every other
//!   character outside printable ASCII becomes `?`. Text longer than
//!   [`MAX_CLIPBOARD_BYTES`] after conversion makes the primitive fail,
//!   since the VM's 16-bit object memory is small.
//! * image to host: CR becomes LF; tab stays; other control bytes and bytes
//!   above 126 become `?`.
//!
//! Without a host clipboard ([`crate::Host`]'s defaults) the primitives
//! fail and the image keeps its own copy buffer.

use crate::interpreter::{Interpreter, VmResult};
use crate::memory::Body;
use crate::oop::{self, is_int};

/// Most bytes the image gets from the host clipboard. A guess to tune: the
/// image's object memory holds about 64 K words in all.
pub const MAX_CLIPBOARD_BYTES: usize = 32 * 1024;

/// Host text as image bytes, or `None` if it is too long.
pub fn text_to_image(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len().min(MAX_CLIPBOARD_BYTES));
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let b = match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                b'\r'
            }
            '\n' => b'\r',
            '\t' => b'\t',
            ' '..='~' => c as u8,
            _ => b'?',
        };
        if out.len() == MAX_CLIPBOARD_BYTES {
            return None;
        }
        out.push(b);
    }
    Some(out)
}

/// Image bytes as host text.
pub fn image_to_text(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| match b {
            b'\r' => '\n',
            b'\t' => '\t',
            b' '..=b'~' => b as char,
            _ => '?',
        })
        .collect()
}

impl Interpreter {
    /// Whether the image asked the host to send Command-C, -X and -V as
    /// key codes (primitive 168). Off until `HostClipboard.st` turns it on,
    /// so an image without it never sees those codes.
    pub fn command_keys(&self) -> bool {
        self.io.command_keys
    }

    pub(crate) fn primitive_clipboard(&mut self, index: usize) -> VmResult<bool> {
        match index {
            166 => {
                // primClipboardText: a new String with the host's text.
                let Some(text) = self.io.host.clipboard_text() else {
                    return Ok(false);
                };
                let Some(bytes) = text_to_image(&text) else {
                    return Ok(false);
                };
                let s = self.allocate(oop::CLASS_STRING, Body::Bytes(bytes), &[])?;
                self.finish(1, s)
            }
            167 => {
                // primClipboardText: aString, answering true.
                let v = self.stack_value(0)?;
                if is_int(v) || self.mem.class_of(v)? != oop::CLASS_STRING {
                    return Ok(false);
                }
                let text = match &self.mem.get(v)?.body {
                    Body::Bytes(b) => image_to_text(b),
                    _ => return Ok(false),
                };
                if !self.io.host.set_clipboard_text(&text) {
                    return Ok(false);
                }
                self.finish(2, oop::TRUE)
            }
            168 => {
                // primCommandKeys: aBoolean, answering the old setting.
                let v = self.stack_value(0)?;
                if v != oop::TRUE && v != oop::FALSE {
                    return Ok(false);
                }
                let old = std::mem::replace(&mut self.io.command_keys, v == oop::TRUE);
                self.finish(2, if old { oop::TRUE } else { oop::FALSE })
            }
            _ => Ok(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_text_becomes_image_bytes() {
        assert_eq!(text_to_image("a\r\nb\nc\rd\te").unwrap(), b"a\rb\rc\rd\te");
        assert_eq!(text_to_image("Grüezi €5").unwrap(), b"Gr?ezi ?5");
        assert_eq!(text_to_image("\u{7}x").unwrap(), b"?x");
        assert_eq!(
            text_to_image(&"x".repeat(MAX_CLIPBOARD_BYTES))
                .unwrap()
                .len(),
            MAX_CLIPBOARD_BYTES
        );
        assert_eq!(text_to_image(&"x".repeat(MAX_CLIPBOARD_BYTES + 1)), None);
    }

    #[test]
    fn image_bytes_become_host_text() {
        assert_eq!(image_to_text(b"a\rb\tc"), "a\nb\tc");
        assert_eq!(image_to_text(&[b'x', 173, 0, b'y']), "x??y");
    }
}
