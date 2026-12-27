//! The host's clipboard, plain text only, through `arboard` (NSPasteboard on
//! macOS, the X11 CLIPBOARD selection on Linux). The VM converts the text
//! for the image (`st80_vm::clipboard`); the runner hands this to the VM
//! through its `st80_vm::Host`.

/// The host clipboard, opened on first use.
#[derive(Default)]
pub struct Clipboard {
    inner: Option<arboard::Clipboard>,
}

impl Clipboard {
    pub fn new() -> Self {
        Self::default()
    }

    fn open(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.inner.is_none() {
            self.inner = arboard::Clipboard::new().ok();
        }
        self.inner.as_mut()
    }

    /// The clipboard's text, or `None` if it holds no text or cannot be
    /// reached.
    pub fn text(&mut self) -> Option<String> {
        self.open()?.get_text().ok()
    }

    /// Puts `text` on the clipboard. Answers whether it did.
    pub fn set_text(&mut self, text: &str) -> bool {
        self.open().is_some_and(|c| c.set_text(text).is_ok())
    }
}
