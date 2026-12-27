# Design Note: macOS Host Integration

Status: proposal, 17 December 2026. Steps 1 (the `st80-host` crate with
`winit` and `softbuffer`), 2 (native cursor and event-driven mouse) and 3
(plain-text clipboard) are built; the rest is not. Step 3 settled the
clipboard's open points: primitives 166-168 (the third asks the host to
send the Command keys), and key codes 127, 10 and 2 for cut, paste and copy
(see the README's "Clipboard" section). Step 2 differs from the text below in one detail:
while the image leaves more than 64 input words unread (a long
computation), mouse movements are merged until the next frame, so the
input queue keeps room for buttons and keys.

Section 3 (native windows) and step 4 are superseded by
[native-windows.md](native-windows.md).

This note covers three extensions, in the order we plan to build them:

1. Native pointer and mouse integration.
2. Plain-text clipboard exchange between the image and the host.
3. Native host windows.

Rich text on the clipboard is out of scope.

## Decided

- **Same repository.** Each extension gets its own branch and pull request.
- **The VM core stays host-independent.** `st80-vm` keeps no dependencies
  and `#![forbid(unsafe_code)]`. It talks to the host through the interface
  it already has (`Interpreter::display`, `cursor`, `mouse_moved`,
  `mouse_button`, `key_code`) plus one small new trait for requests that
  come *from* the image (see below).
- **Host code moves into a new workspace crate, `st80-host`.** It holds
  the window, input, cursor and clipboard code. The `st80` runner keeps the
  command line and calls into it. A headless build (`--no-default-features`)
  still has no dependencies.

## Where We Are Today

What the code does now, which shapes everything below:

- **Window:** `crates/st80/src/window.rs`, using `minifb` 0.29.1. It opens
  one window the size of the image's display form, scaled 1, 2 or 4 times.
  The 1-bit display is converted to a 32-bit buffer and presented at about
  60 Hz, only when something changed or every 500 ms.
- **Cursor:** the macOS cursor is hidden (`set_cursor_visibility(false)`).
  The image's 16x16 cursor form (primitive 101, `beCursor`) is drawn by us
  into the pixel buffer, top-left corner at the mouse point. So the cursor
  moves only when a frame is presented and can lag the real mouse by up to
  a frame plus a 14 ms Smalltalk slice.
- **Input is polled, not event-driven.** After each `window.update()`,
  `read_input` asks minifb for the mouse position, the button state and the
  keys pressed, and turns the differences into input words
  (`crates/st80-vm/src/io.rs`). Mouse movement between two polls is lost.
  Buttons: left is red, right is yellow, middle is blue; Option-click gives
  yellow and Command-click gives blue.
- **Input words** follow the Xerox image's `InputState`: type in the top 4
  bits (1 = x, 2 = y, 3 = down, 4 = up), parameter in the low 12. One
  Semaphore signal per word (primitives 93 and 95).
- **Clipboard:** none. The image keeps its own copy buffer in the class
  variable `CurrentSelection` of `ParagraphEditor`, used by `copySelection`,
  `cut` and `paste` (checked in `Smalltalk-80.sources`, V2).
- **minifb's limits:** it can only choose among a few built-in cursor
  shapes (`CursorStyle`: arrow, I-beam, crosshair, hands, resize arrows),
  not a custom bitmap. It reports input by polling. It has no clipboard.

## The Host Crate

`st80-host` would replace `minifb` with:

| Need | Crate (current version) | macOS API underneath |
|---|---|---|
| Windows, event loop, custom cursor | `winit` 0.30.13 | AppKit `NSWindow`, `NSCursor` |
| Presenting a pixel buffer | `softbuffer` 0.4.8 | Core Graphics |
| Clipboard text | `arboard` 3.7.0 | `NSPasteboard` |

All three reach macOS through the `objc2` crates. That keeps `unsafe` out
of our own code, and Linux keeps working (X11 and Wayland) for tests and
for anyone without a Mac. I checked in the crate sources that `winit` 0.30
has `CustomCursor::from_rgba(rgba, w, h, hotspot_x, hotspot_y)` and that
`arboard` has `get_text` and `set_text`.

**Trade-off:** `winit` brings many more dependencies than `minifb`. The
alternative is to call AppKit ourselves through `objc2-app-kit` (0.3.2).
That means fewer crates but more `unsafe` code of our own, and macOS only. I
recommend `winit`. If its weight turns out to matter, we can swap in
`objc2-app-kit` later behind the same `st80-host` API.

**The new trait in `st80-vm`.** Display and input keep today's push and
pull interface. Requests the image makes *during* a primitive need a
callback into the host. Sketch, not final:

```rust
pub trait Host {
    fn clipboard_text(&mut self) -> Option<Vec<u8>> { None }
    fn set_clipboard_text(&mut self, _text: &[u8]) -> bool { false }
    // native windows (part 3) would add methods here
}
```

Without a host, or with the defaults, the new primitives fail and the
image falls back to its own behaviour, as with primitive 162 today.

## 1. Pointer And Mouse

**Goal:** the real macOS cursor, showing the image's cursor shape, with no
lag, and every mouse movement delivered to the image.

- **Native cursor.** When the image sends `beCursor` (primitive 101), the
  host converts the 16x16 form into an RGBA image (1 bits black, 0 bits
  transparent), creates a `winit` custom cursor and shows it. The pointer
  then moves with the hardware, independent of our frame rate. The
  software cursor goes away. The `bits` of a cursor form are cached by
  content, so redrawing the same cursor costs nothing.
- **Hot spot.** A Smalltalk `Cursor` has an `offset` (`Form` field 3, for
  example `-7@-7` for the crosshair). The image treats the mouse point as
  the cursor's top-left corner (`InputSensor>>cursorPoint` answers
  `mousePoint - CurrentCursor offset`). So the native hot spot is
  `-offset`, and the host reports `pointer + offset` as the mouse point.
  That gives the same picture as today, and macOS sees the true click
  point. To check: whether any image cursor has an offset outside the form.
- **Event-driven input.** Every `CursorMoved` and `MouseInput` event from
  `winit` becomes input words when it arrives, instead of being sampled
  once per frame. The idle logic (`Interpreter::is_idle`) stays: the event
  loop sleeps until the next event or the next timer (`timer_due_in`).
- **Scaling and Retina.** `winit` reports physical pixels. The host
  divides by the scale factor and the `--scale` factor before calling
  `mouse_moved`.
- **Cases that keep the old path:** when the image unlinks the cursor
  from the mouse (primitive 92, `cursorLink: false`), the native cursor is
  hidden and the software cursor is drawn again. When the image moves the
  cursor (primitive 91, `primCursorLocPut:`), the host warps the pointer
  with `Window::set_cursor_position`. I have not tested how macOS handles
  warping (it may need the window to be focused), so this needs a test.
- **Not planned:** the scroll wheel. Smalltalk-80 V2 has no scroll
  events. It could later be mapped to scrolling in Smalltalk, through a new
  input code, if wanted.

**VM changes:** almost none. `io.rs` needs a way to tell the host the
cursor form and its offset changed. The rest is host code.

## 2. Clipboard (Plain Text)

**Goal:** copy and cut in the image put text on the macOS clipboard. Paste
in the image takes text from it. Command-C, Command-X and Command-V work.

**Primitives** (numbers to be confirmed by scanning the Xerox image's
method headers, as was done for 150-161; 166 and 167 are the next free
ones in this VM):

- `primClipboardText` answers a new `String` with the host's clipboard
  text, or fails.
- `primClipboardText: aString` puts the string on the host clipboard, or
  fails.

**Conversion, in the VM** (so the image only ever sees bytes it can show):

- Host to image: UTF-8 to bytes. Line feeds and CR LF become CR, the
  image's line end. Tabs stay. Other characters outside printable ASCII
  become `?`. The VM's 16-bit object memory caps the length; I suggest a
  limit of 32 KB and failing above it. That number is a guess to tune.
- Image to host: CR becomes LF, and bytes outside ASCII become `?`.

**Smalltalk side** (`smalltalk/HostClipboard.st`, filed in like
`HostFiles.st`): `ParagraphEditor>>copySelection` and `cut` also write
`CurrentSelection asString` to the host. `paste` reads the host text.
When it equals what the image itself last wrote, it pastes
`CurrentSelection` as before, which keeps fonts and emphasis inside the
image. Otherwise it pastes the host text as a plain `Text`. If the
primitives fail, everything behaves as today.

**Keys.** Command plus a key currently does nothing (Command only changes
the mouse button). The host would send Command-C, X and V to the image as
the editor's copy, cut and paste commands. The original keyboard table
(`ParagraphEditor class>>initialize`) has keys for cut and paste
(`TextConstants` `Cut` and `Paste`), but no key for copy, and `Cut` is
character 173, above the 0-127 range the input words carry for
characters. So the exact mapping is still open: probably
`HostClipboard.st` adds entries to the keyboard table, and the host sends
the codes it chooses. This needs a closer look at `InputState`'s keyboard
mapping before building.

**Security:** the image can read the clipboard whenever it runs the
primitive, which may hold passwords. I suggest a `--no-clipboard` flag and
the size limit. I am not certain whether recent macOS versions show a
privacy prompt when an app reads the clipboard without a paste command;
that should be checked on the macOS version in use.

## 3. Native Windows

**The problem:** Smalltalk-80 has one display. Every view draws straight
into the `Display` form, and `ScheduledControllers` (a `ControlManager`)
decides which view is active. Overlapping views have no backing store: a
covered part is lost and redrawn when the view comes to the front. Many
methods name `Display` directly (for example `paragraph displayOn:
Display`). macOS windows, in contrast, each have their own content and can
overlap freely.

### Options

**A. One host window, made better.** Keep today's model: the whole
Smalltalk desktop in one macOS window. Add resizing (the display form
follows the window size), sharp Retina scaling and full screen.
- For: small, keeps the original image working unchanged.
- Against: Smalltalk windows are not macOS windows (no Mission Control, no
  moving them to another screen separately).
- Open: whether the V2 image copes with the display extent changing while
  it runs. I have not checked which methods it would need.

**B. Cut the one display into several host windows.** The image tells the
host each top-level view's rectangle, and the host shows each rectangle
of the one display bitmap in its own macOS window.
- For: no changes to how views draw.
- Against: two views that overlap on the Smalltalk display overwrite each
  other's pixels even if their macOS windows do not overlap. Fixing that
  means keeping views from ever overlapping in Smalltalk coordinates,
  which fights the whole MVC model. **Not recommended.**

**C. Every top-level view draws on its own form.** Each
`StandardSystemView` gets its own `Form`, the host shows each form in its
own macOS window, and `Display` refers to the active window's form.
- For: real native windows for the existing tools.
- Against: the largest change, all in Smalltalk: every place that draws
  on `Display` must draw on the right window's form, including background
  processes (such as the Transcript) that draw into a window that is not
  active. Hard to get fully right in the existing image.

**D. Host windows as a new VM service, used by new Smalltalk code.** The
VM offers a few primitives: open a host window showing a given `Form`,
close it, set its title, and show a changed rectangle. Input words gain a
window number so the image knows where an event happened. The main window
stays as in A. New Smalltalk classes (say `HostWindow`) use this, and
existing tools stay in the main window until they are moved over.
- For: small and safe in the VM (a form is only read, never written, by
  the host). Everything above it is Smalltalk, as the project wants. It is
  exactly the mechanism C needs, so it does not close that door.
- Against: by itself, the existing browsers and workspaces stay in the
  main window.

### Recommendation

Do **A** first, then **D**. Then decide, with D working, whether to move
the MVC tools over in Smalltalk (option C, built on D) or to keep host
windows for new tools only.

**Details of D to settle when we build it:**

- **Primitive numbers:** a small block after the clipboard primitives,
  confirmed against the image like the others.
- **Window number in the input stream:** a new input word type (6: "the
  following events belong to window n", 0 is the main window), and type 7
  for window events (close requested, resized, focused). The Xerox
  `InputState` only knows types 0-5. I have not checked what it does with
  others, so the VM sends types 6 and 7 only after the image switches them
  on through a primitive. An unchanged image never sees them.
- **Changed regions:** today the VM tracks one "display changed" flag,
  set by `copyBits` into the display form. D needs a changed rectangle per
  form that is shown in a host window.
- **Limits:** a maximum number of host windows and a maximum form size,
  as with open files.

## Order Of Work

| Step | Pull request | Changes the image? |
|---|---|---|
| 1 | `st80-host` crate with `winit` and `softbuffer`, same behaviour as today, and the `Host` trait (holding the offset from UTC for now) | no |
| 2 | Native cursor and event-driven mouse | no |
| 3 | Clipboard primitives (new `Host` methods), `HostClipboard.st` | yes, filed in |
| 4 | Option A: resizable, Retina-sharp main window | maybe (display extent) |
| 5 | Option D: host window primitives, then `HostWindows.st` | yes, filed in |

## Open Questions

- Whether the V2 image handles a display extent change at run time
  (option A).
- What `InputState` does with input word types above 5 (option D).
- Primitive numbers above 168: confirm they are unused by the Xerox image
  (166-168 were checked for the clipboard).
- Pointer warping and clipboard privacy prompts on the macOS version in use.
