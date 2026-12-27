//! The host's settings file as the window sees it ([`Prefs`]), and the
//! default window sizes of the Settings window. Portable: on every system
//! the window keeps the font the image uses, and the size of new windows,
//! in the settings file; only the Settings window itself is the Mac's
//! (`settings_window.rs`).

/// The runner's settings file (`crates/st80/src/settings.rs`): settings
/// by the names the file uses, such as `font-family`, as text. Setting one
/// writes the file.
pub trait Prefs {
    fn get(&self, name: &str) -> Option<String>;
    fn set(&mut self, name: &str, value: &str);
}

/// Settings kept nowhere, for a window run without a settings file.
#[derive(Default)]
pub struct NoPrefs;

impl Prefs for NoPrefs {
    fn get(&self, _name: &str) -> Option<String> {
        None
    }
    fn set(&mut self, _name: &str, _value: &str) {}
}

/// The name that stands for the image's own fonts, as the image's
/// `FontFamily` setting and in the settings file
/// (`smalltalk/HostPreferences.st`).
pub const IMAGE_FONTS: &str = "Smalltalk-80 fonts";

/// The fixed default window sizes: key in the settings file, name, width
/// and height in points. The other key is `max`, the largest that fits.
pub const WINDOW_SIZES: [(&str, &str, u32, u32); 4] = [
    ("vga", "VGA", 640, 480),
    ("pal", "PAL", 768, 576),
    ("svga", "SVGA", 800, 600),
    ("xga", "XGA", 1024, 768),
];

/// The default window size when the settings file names none.
pub const DEFAULT_WINDOW_SIZE: &str = "xga";

/// Room for a window's title bar, in points.
const TITLE_BAR: f64 = 28.0;

/// The largest window that fits in `usable` (the screen's area for
/// windows, in points), title bar included: its inside, in points.
pub fn max_window(usable: (f64, f64)) -> (u32, u32) {
    let w = usable.0.max(0.0) as u32;
    let h = (usable.1 - TITLE_BAR).max(0.0) as u32;
    (w, h)
}

/// For each of [`WINDOW_SIZES`], whether it fits in `usable`.
pub fn fitting(usable: (f64, f64)) -> [bool; 4] {
    let (w, h) = max_window(usable);
    WINDOW_SIZES.map(|(_, _, sw, sh)| sw <= w && sh <= h)
}

/// The inside of a new window for the size `key`, in Smalltalk pixels at
/// `scale` points a pixel: the size in points over the scale. A size that
/// does not fit, and `max` or an unknown key, give the largest that fits.
pub fn window_extent(key: &str, scale: usize, usable: (f64, f64)) -> (u32, u32) {
    let fits = fitting(usable);
    let points = WINDOW_SIZES
        .iter()
        .zip(fits)
        .find(|((k, ..), fits)| *k == key && *fits)
        .map(|((_, _, w, h), _)| (*w, *h))
        .unwrap_or_else(|| max_window(usable));
    let scale = scale.max(1) as u32;
    ((points.0 / scale).max(1), (points.1 / scale).max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAPTOP: (f64, f64) = (1512.0, 920.0);

    #[test]
    fn sizes_in_points_over_the_scale() {
        assert_eq!(window_extent("vga", 2, LAPTOP), (320, 240));
        assert_eq!(window_extent("xga", 1, LAPTOP), (1024, 768));
        assert_eq!(window_extent("pal", 4, LAPTOP), (192, 144));
    }

    #[test]
    fn too_big_gives_the_largest() {
        let small = (1000.0, 700.0);
        assert_eq!(fitting(small), [true, true, true, false]);
        assert_eq!(max_window(small), (1000, 672));
        assert_eq!(window_extent("xga", 2, small), (500, 336));
        assert_eq!(window_extent("max", 1, LAPTOP), (1512, 892));
        assert_eq!(window_extent("nonsense", 1, small), (1000, 672));
    }
}
