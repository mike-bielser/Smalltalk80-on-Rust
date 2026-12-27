# Porting st80 To Another System

st80 is developed on macOS, but most of it does not depend on the Mac.
This note says which parts do, and what a port to Linux (or another
system) would change.

## What Is Portable

- **The VM** (`crates/st80-vm`): plain Rust with no dependencies and no
  platform code. It runs any Smalltalk-80 image headless, and it is what
  the tests exercise.
- **The Smalltalk code** (`smalltalk/*.st`): it talks to the host only
  through primitives (see the list at the top of
  `crates/st80-vm/src/primitives.rs`) and host settings (primitives 177
  and 187). It never asks which system it runs on.
- **The runner** (`crates/st80`): command-line arguments, the settings
  file (`crates/st80/src/settings.rs`, kept in `$XDG_CONFIG_HOME/st80/` on
  Linux) and reopening the last image.
- **The window** (`crates/st80-host`): winit and softbuffer, with only the
  X11 backend built on Linux. It has run under a virtual X server. The
  window size and the font sync with the settings file (`prefs.rs`) work
  everywhere.

`cargo check -p st80` builds on Linux, and `cargo build -p st80
--no-default-features` builds a headless runner with no dependencies at
all.

## What Is The Mac's

Each of these is behind `#[cfg(target_os = "macos")]` in `crates/st80-host`.
On other systems the image falls back to its own Smalltalk equivalents:

| Mac part | File | Without it |
|---|---|---|
| Menu bar instead of the grey screen | `menubar.rs` | the image's screen menu on the grey screen |
| Alerts, open and save panels | `dialogs.rs` | the image's own `confirm:` and `FillInTheBlank` |
| Pop-up menus | `popup.rs` | the image's own pop-up menus |
| Images opened from Finder | `launch.rs` | the image as an argument, or the last one |
| Settings window | `settings_window.rs` | edit the settings file by hand, or use arguments |
| App bundle, icon, signing, notarized dmg | `scripts/make-app.sh`, `scripts/Info.plist` | the plain `st80` program |

## What A Port Would Add

- **Packaging**: the equivalent of `scripts/make-app.sh`, for example a
  `.desktop` file with the icon (`crates/st80-host/assets/st80.png`) and a
  MIME type for `.im` files, or a Flatpak.
- **Optional native parts**, each one replacing a Mac file above with the
  system's own, for example a GTK settings window or native file dialogs.
  None of them is needed for the image to run, and none of them needs a
  change to the VM or to the Smalltalk code.
- **Wayland**: winit supports it, but only X11 is built today (see
  `crates/st80-host/Cargo.toml`), to keep the dependencies small.
