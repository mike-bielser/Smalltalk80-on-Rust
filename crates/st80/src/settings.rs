//! The runner's settings file: plain `name = value` lines, one per setting,
//! kept between runs. The same file on every system, so that a port needs
//! no platform code to keep settings:
//!
//! * macOS: `~/Library/Application Support/ch.phoenix-rising.st80/settings`
//! * elsewhere: `$XDG_CONFIG_HOME/st80/settings`, or `~/.config/st80/settings`
//!
//! Lines starting with `#` and blank lines are ignored, as are names this
//! version does not know, which are kept when the file is written again.
//! Command-line arguments win over the file.

use std::path::{Path, PathBuf};

/// The setting for what to do when no image is given: `last` reopens the
/// image opened last (the default), `ask` always asks for one.
pub const ON_START: &str = "on-start";
/// The image opened last, as an absolute path.
pub const LAST_IMAGE: &str = "last-image";

/// Settings read from the file, in its order.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Settings {
    entries: Vec<(String, String)>,
}

impl Settings {
    /// Reads `text` in the file's format.
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((name, value)) = line.split_once('=') {
                s.set(name.trim(), value.trim());
            }
        }
        s
    }

    /// The file's text.
    pub fn to_text(&self) -> String {
        let mut out = String::from("# st80 settings, written by st80\n");
        for (name, value) in &self.entries {
            out.push_str(&format!("{name} = {value}\n"));
        }
        out
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    /// Sets `name` to `value`. A value is one line: line breaks are
    /// dropped.
    pub fn set(&mut self, name: &str, value: &str) {
        let value: String = value.chars().filter(|c| *c != '\n' && *c != '\r').collect();
        match self.entries.iter_mut().find(|(n, _)| n == name) {
            Some(entry) => entry.1 = value,
            None => self.entries.push((name.to_string(), value)),
        }
    }

    /// Whether to ask for an image instead of reopening the last one.
    pub fn ask_on_start(&self) -> bool {
        self.get(ON_START) == Some("ask")
    }

    /// The last image, if it is still there.
    pub fn last_image(&self) -> Option<PathBuf> {
        let path = PathBuf::from(self.get(LAST_IMAGE)?);
        path.is_file().then_some(path)
    }
}

/// Where the settings file is, if the home folder is known.
pub fn file() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        return Some(home?.join("Library/Application Support/ch.phoenix-rising.st80/settings"));
    }
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| Some(home?.join(".config")))?;
    Some(config.join("st80/settings"))
}

/// Reads the settings file; no file means no settings.
pub fn load() -> Settings {
    file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .map(|t| Settings::parse(&t))
        .unwrap_or_default()
}

/// Writes the settings file, making its folder if needed.
pub fn save(settings: &Settings) -> Result<(), String> {
    let file = file().ok_or("no home folder")?;
    write_to(&file, settings)
}

fn write_to(file: &Path, settings: &Settings) -> Result<(), String> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
    }
    // Written beside it first, so that a failed write leaves the old file.
    let new = file.with_extension("new");
    std::fs::write(&new, settings.to_text())
        .and_then(|_| std::fs::rename(&new, file))
        .map_err(|e| format!("cannot write {}: {e}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_write() {
        let s = Settings::parse("# comment\n\non-start = ask\nlast-image=/a b/c.im\nfuture = 1\n");
        assert!(s.ask_on_start());
        assert_eq!(s.get(LAST_IMAGE), Some("/a b/c.im"));
        assert_eq!(s.get("future"), Some("1"));
        assert_eq!(Settings::parse(&s.to_text()), s);
    }

    #[test]
    fn set_replaces_and_keeps_one_line() {
        let mut s = Settings::default();
        assert!(!s.ask_on_start());
        s.set(LAST_IMAGE, "/x.im");
        s.set(LAST_IMAGE, "/y\n.im");
        assert_eq!(s.get(LAST_IMAGE), Some("/y.im"));
        assert_eq!(s.entries.len(), 1);
    }

    #[test]
    fn last_image_must_exist() {
        let dir = std::env::temp_dir().join(format!("st80-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let image = dir.join("a.im");
        let mut s = Settings::default();
        s.set(LAST_IMAGE, image.to_str().unwrap());
        assert_eq!(s.last_image(), None);
        std::fs::write(&image, b"").unwrap();
        assert_eq!(s.last_image(), Some(image));
        let file = dir.join("sub/settings");
        write_to(&file, &s).unwrap();
        let read = Settings::parse(&std::fs::read_to_string(&file).unwrap());
        assert_eq!(read, s);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
