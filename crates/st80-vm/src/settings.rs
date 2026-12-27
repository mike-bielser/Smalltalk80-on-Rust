//! Host settings (primitive 177, used by class `HostSettings` in
//! `smalltalk/HostScrolling.st`;
//! unused by the Xerox image): named values the host reads from its own
//! preferences when it starts, such as the Mac's "Show scroll bars", for
//! the image to follow. The VM only keeps them, as text; the image decides
//! what they mean.
//!
//! The image can set them too (primitive 187, `smalltalk/HostPreferences.st`),
//! to tell the host about a change the image made, such as the font the
//! Format menu chose; the host takes those with
//! [`Interpreter::take_changed_host_settings`].

use crate::interpreter::{Interpreter, VmResult};
use crate::memory::Body;
use crate::oop;

/// Most settings kept; more are ignored.
pub const MAX_SETTINGS: usize = 64;
/// Longest name and value kept, in bytes; longer ones are ignored.
pub const MAX_SETTING_BYTES: usize = 256;

impl Interpreter {
    /// Gives the image the host setting `name` with `value`, replacing an
    /// earlier value. Ignored past [`MAX_SETTINGS`] settings or
    /// [`MAX_SETTING_BYTES`] bytes.
    pub fn set_host_setting(&mut self, name: &str, value: &str) {
        if name.len() > MAX_SETTING_BYTES || value.len() > MAX_SETTING_BYTES {
            return;
        }
        if let Some(s) = self.host_settings.iter_mut().find(|(n, _)| n == name) {
            s.1 = value.to_string();
        } else if self.host_settings.len() < MAX_SETTINGS {
            self.host_settings
                .push((name.to_string(), value.to_string()));
        }
    }

    /// The settings the image set (primitive 187) since the last call, with
    /// their values now, in the order first set.
    pub fn take_changed_host_settings(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.host_settings_changed)
            .into_iter()
            .filter_map(|name| {
                let value = self.host_setting(&name)?.to_string();
                Some((name, value))
            })
            .collect()
    }

    /// The host setting `name`, if the host gave one.
    pub fn host_setting(&self, name: &str) -> Option<&str> {
        self.host_settings
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    /// Primitive 177, `primHostSetting: aString`: a new String with the
    /// value of the setting named aString; fails if the host gave none.
    pub(crate) fn prim_host_setting(&mut self) -> VmResult<bool> {
        let arg = self.stack_value(0)?;
        if oop::is_int(arg) || self.mem.class_of(arg)? != oop::CLASS_STRING {
            return Ok(false);
        }
        let name = match &self.mem.get(arg)?.body {
            Body::Bytes(b) => String::from_utf8_lossy(b).into_owned(),
            _ => return Ok(false),
        };
        let Some(value) = self.host_setting(&name).map(|v| v.as_bytes().to_vec()) else {
            return Ok(false);
        };
        let string = self.allocate(oop::CLASS_STRING, Body::Bytes(value), &[])?;
        self.finish(2, string)
    }

    /// Primitive 187, `primSetHostSetting: aString to: anotherString`: sets
    /// the host setting named aString, for the host to take
    /// ([`Interpreter::take_changed_host_settings`]). Fails unless both are
    /// Strings within [`MAX_SETTING_BYTES`], or past [`MAX_SETTINGS`].
    pub(crate) fn prim_set_host_setting(&mut self) -> VmResult<bool> {
        let (Some(name), Some(value)) = (self.string_at(1)?, self.string_at(0)?) else {
            return Ok(false);
        };
        if name.len() > MAX_SETTING_BYTES || value.len() > MAX_SETTING_BYTES {
            return Ok(false);
        }
        if self.host_setting(&name).is_none() && self.host_settings.len() >= MAX_SETTINGS {
            return Ok(false);
        }
        self.set_host_setting(&name, &value);
        if !self.host_settings_changed.contains(&name) {
            self.host_settings_changed.push(name);
        }
        self.finish(3, oop::TRUE)
    }

    /// The String `depth` from the top of the stack, as text; `None` for
    /// anything else.
    fn string_at(&self, depth: usize) -> VmResult<Option<String>> {
        let v = self.stack_value(depth)?;
        if oop::is_int(v) || self.mem.class_of(v)? != oop::CLASS_STRING {
            return Ok(None);
        }
        Ok(match &self.mem.get(v)?.body {
            Body::Bytes(b) => Some(String::from_utf8_lossy(b).into_owned()),
            _ => None,
        })
    }
}
