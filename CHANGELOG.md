# Changelog

What each version changed. The milestone documents in
[`docs/milestones/`](docs/milestones/) describe the first three milestones
in detail: what they delivered, the design choices, how they were tested
and their limits. Speed figures are approximate and were measured on one
machine.

## 1.0.0 (December 27, 2026)

Licences and app:
- BSD 2-Clause licence (`LICENSE`), and a notice naming the methods that
  keep Xerox source text (`NOTICE.md`).
- The Mac app and disk image carry the licence texts of the Rust crates and
  standard library (`tools/third_party_licenses.py`), and the program no
  longer holds paths from the home folder of the Mac that built it.
- GohuFont's licence text added.
- About Smalltalk-80 shows the st80 icon, the version with the git commit it
  was built from, and the copyright.

Interpreter and memory:
- Allocation and garbage collection made cheaper.
- Generational garbage collection, off unless the image turns it on
  through `smalltalk/HostVM.st`.
- Method contexts recycled as they return; removed again once method frames
  made it unnecessary.
- Stack contexts in steps: the running context's fields in an interpreter
  buffer, all context access in one layer, methods run as frames behind a
  switch, tests for processes, snapshots, unusual returns and introspection
  with frames, and `HostVM.st` turning frames on.
- Images load in linear time, about 168 ms to about 2 ms.

Host:
- The display window moved into a new crate, `st80-host`, and from minifb
  to winit 0.30 and softbuffer 0.4, with the same frame timing and input
  handling. First step of the
  [host integration](docs/design/host-integration.md).
- The VM gained a `Host` trait for requests from the image. It replaces the
  `UtcOffset` callback (`Interpreter::set_utc_offset` is now
  `Interpreter::set_host`); the clipboard will add to it.
- The image's cursor is shown as the host's native pointer, with its hot
  spot from the cursor's offset, so it moves with the hardware and the
  host's arrow comes back outside the window. Mouse and keyboard events
  reach the image as they arrive instead of once per frame, so quick
  clicks are no longer lost. The VM tells the host the cursor's offset,
  whether it is linked to the mouse and where the image moved it.
- Plain-text clipboard exchange with the host: primitives 166-168, text
  conversion in the VM, `arboard` in `st80-host`, Command-C, -X and -V, and
  `smalltalk/HostClipboard.st`, which hooks `ParagraphEditor`'s copy, cut
  and paste. `--no-clipboard` turns it off.
- Fixed `FileStream newFileNamed:` (and `FileDirectory>>newFile:`) failing
  with "Message not understood: fileName" when the file already existed:
  `HostFileDirectory` now has its own `remove:ifAbsentDo:`. Existing images
  get the fix by filing `smalltalk/HostFiles.st` in again.
- Paste works as on the Mac (`HostClipboard.st`): after typing, it goes in
  at the caret instead of replacing the text just typed, characters typed
  just before Command-V are kept, the caret ends after the pasted text, and
  copying an empty selection leaves the host clipboard alone.
- Mac-style scroll bars (`smalltalk/HostScrolling.st`): inside each
  scrolling pane on the right, always visible, drag the thumb or page by
  pressing the track; scroll wheel and trackpad through primitive 169.
- Host windows (`smalltalk/HostWindows.st`, primitives 170-175): extra
  native windows that each show a Form, with resizing, close requests,
  mouse, keys and focus as events; `HostScribbleWindow` as an example.
- Scroll bars follow the Mac's System Settings (primitive 177, class
  `HostSettings` in `HostScrolling.st`, `st80 --setting`): the thumb shows
  always or only while scrolling, and a click in the bar pages or jumps to
  the spot.
- Smalltalk windows as host windows (`smalltalk/HostWindowing.st`,
  primitive 176): every browser, workspace, transcript, debugger and
  notifier in a native window of its own, resized, moved, minimized and
  closed with the host's title bar; the key window's controller runs; the
  windows come back after a restart. On the Mac they follow the "Prefer tabs"
  setting (the display window never joins their tabs), open one step apart, come to the
  front at start, and keep their pixels unstretched while being resized.
- The Mac menu bar instead of the grey screen (`smalltalk/HostMenuBar.st`,
  primitive 178, `muda` in `st80-host` on macOS only): the screen menu's
  commands as File and Smalltalk menus with Command-N, -S, -B, -W and -Q,
  the system's Window menu, and the display window hidden. Elsewhere the
  grey screen stays.
- An Image menu (Open Image..., Save Image, Save Image As..., Close Image)
  with native Mac open and save panels and alerts (`rfd`); Quit asks in a
  Mac alert whether to save; Smalltalk's `confirm:` is a Mac alert
  (primitive 179); the grey screen no longer comes back for questions and
  no longer flashes at start; the System Transcript closes without asking.
- Mac alerts are sheets on the Smalltalk window instead of system
  notification alerts, and the Smalltalk windows come in front of the
  terminal they were started from.
- An Edit menu (Undo, Redo, Cut, Copy, Paste, Paste and Match Style,
  Delete, Select All, Find, Find Next) for the text being edited, and the
  menus in the Mac's order: File, Edit, Image, Smalltalk, Window.
- Native Mac pop-up menus for the yellow- and blue-button menus and every
  other Smalltalk `PopUpMenu` (step W7, primitive 180); elsewhere
  Smalltalk's own menus stay. `st80-host` now allows `unsafe` in one
  place, to hand the window's NSView to `muda`.
- No blue-button window menu in Mac windows: the window's own title bar
  and buttons do what it did.
- Smalltalk's prompts (`FillInTheBlank`, Find among them) are Mac alerts
  with a text field, as sheets (primitive 181), built with AppKit directly
  since `rfd` has no text field dialog.
- Find starts with the selected text, if any, as modern Mac editors do.
- An st80 icon, in the style of the 1-bit Smalltalk-80 screen, for alerts,
  sheets and the Dock on the Mac, instead of the generic one macOS shows
  for a program outside an application bundle.
- Alerts made with AppKit directly instead of `rfd`, so that they show the
  st80 icon too; Quit's buttons in the Mac's order (Don't Save, Cancel,
  Save).
- A question is a sheet on the window that asks (primitive 182), not on
  the key window: Close Window on a tab group showed the System
  Workspace's question on the System Browser. Closing a tab group now
  closes all its tabs or, when one with unsaved changes is answered No,
  none.
- Closing a tab group asks the tab it was closed from first: the System
  Workspace, which always counts as unsaved, asked before an edited
  System Browser, and after its No the Browser's question never came.
- `HostFiles.st` keeps an image's own changes file when filed in again
  (say `snapshotFinal.changes` after Save As) instead of switching to
  `Smalltalk-80.changes`. Switching left the source of the methods filed
  in since pointing into the wrong file, so browsers showed unrelated text
  or "cannot read page". Filing it in again repairs an affected image.
- Bitmap fonts only: the Mac's own fonts are gone (Core Text code,
  primitives 183-185 and their dependencies), since cut to black and white
  pixels they looked ragged. Four more bitmap families come with st80,
  Spleen (`smalltalk/HostBitmapSpleen.st`, BSD) and Cozette
  (`smalltalk/HostBitmapCozette.st`, MIT) and Tamsyn
  (`smalltalk/HostBitmapTamsyn.st`, its own free licence; the converter
  draws the up and left arrows it lacks) and GohuFont
  (`smalltalk/HostBitmapGohuFont.st`, WTFPL), next to Smalltalk Mono.
- Choose Font puts a checkmark at the family in use (primitive 186: the
  item of the next host pop-up menu to show checked).
- `--scale 1` is the default: one Smalltalk pixel per point, which suits
  the bitmap fonts; `--scale 2` gives the old size.
- Format menu's Bigger and Smaller did nothing for several presses when
  the sizes in points came out the same in Smalltalk pixels (at the
  default `--scale 2`, below 16 points everything was 8 pixels) or picked
  the same strike of Smalltalk Mono. They now go to the next size that
  looks different.
- GitHub counts the `.st` files as Smalltalk (`.gitattributes`), not as
  StringTemplate, and leaves the generated `HostBitmapFonts.st` out of
  the language statistics.
- Smooth Pixels (Format menu, `st80 --smooth`): the Smalltalk windows
  shown smoothed by the host. Scale2x fills in the steps of slanted edges
  and cuts the outer corners of shapes, and those half-pixels are shown
  in grey; everything else stays black and white as the image drew it.
- Smalltalk Mono, a bitmap font drawn for black and white pixels
  (`smalltalk/HostBitmapFonts.st`): Terminus Font 4.49.1 (SIL Open Font
  License, renamed as the licence asks) converted into strikes 12 to 24
  pixels high by `tools/bdf_to_smalltalk.py`. Its strikes stay in the
  image, so it needs no host font; it heads Choose Font, and filing it in
  sets the text in it at 14 points. New windows grow with the text's line
  grid so their panes keep the image's number of lines. `--file-in`
  refuses a file over 65535 bytes, which the image cannot read, instead
  of spinning.
- Mac fonts for the text (`smalltalk/HostFonts.st`, primitives
  183-185, Core Text in `st80-host`): every view's text in a Mac
  font family, Menlo 14 points by default, with all 24 emphasis fonts
  following. The image keeps only the family's name and size, rebuilds
  the fonts each time it starts, and puts its own fonts back before every
  snapshot, so a saved image holds no Mac font data and falls back to its
  own fonts where the family is missing. A Format menu (Choose Font,
  Bigger, Smaller) in the Mac menu bar; the runner gives the image its
  scale as the `Scale` host setting.

Primitives:
- Text and line primitives 103-105 and the paint rule (16) in `copyBits`.
- LargePositiveInteger primitives 21-37.

Window and image:
- Input handed to the image as soon as it arrives, a frame trace
  (`--trace`) and a headless benchmark.
- The host's local time in the image (`smalltalk/HostTime.st`, primitive
  162).
- Typing lag fixed: one semaphore signal kept per queued input word.

## 0.3.0: original Smalltalk-80 state (December 11, 2026)

The VM running the unmodified Xerox Smalltalk-80 V2 image,
before this repository was public.

### Milestone 3: files, snapshot, idle

[Details](docs/milestones/03-files-snapshot.md)

- Host files confined to one directory (primitives 150-161) and a file
  system for them in Smalltalk (`smalltalk/HostFiles.st`).
- Snapshot (primitive 97), written through a temporary file and a rename.
- `--file-in` hands Smalltalk source to the running image.
- Idle detection: an idle desktop went from 100% of a core to about 7%.

### Milestone 2: BitBlt, display and input

[Details](docs/milestones/02-bitblt-display.md)

- BitBlt `copyBits` (primitive 96) with all 16 rules, halftones and
  clipping, also clipped to the destination form.
- Input, clock, timer, cursor and display primitives (90-95, 98-102).
- A display window in the `st80` runner (minifb); the image boots to its
  desktop and "print it" on `3 + 4` inserts `7`.

### Milestone 1: bytecode interpreter

[Details](docs/milestones/01-bytecode-interpreter.md)

- All 256 Blue Book bytecodes, heap contexts, method cache, process
  scheduling, and the core primitives.
- Bounds-checked object memory with mark-and-sweep GC, and a loader for the
  Xerox interchange image.
- The original image loads and matches the tape's reference traces
  `trace2` (499 bytecodes) and `trace3` (357 sends).
