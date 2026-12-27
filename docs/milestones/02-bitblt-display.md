# Milestone 2: BitBlt, Display And Input

Finished 11 December 2026. Part of version 0.3.0.

## What It Delivered

The Xerox Smalltalk-80 V2 image boots to its 640x480 desktop (System
Transcript, System Workspace, System Browser) and responds to the mouse and
keyboard: typing `3 + 4`, selecting it and choosing "print it" from the
yellow-button menu inserts `7`.

- **BitBlt** (`crates/st80-vm/src/bitblt.rs`): `copyBits` (primitive 96)
  with all 16 combination rules, halftones, clipping and overlapping copies.
- **I/O primitives** (`crates/st80-vm/src/io.rs`): 90-95 and 98-102, that is
  mouse point, cursor location and link, input semaphore and input words,
  sample interval, the seconds and millisecond clocks, the millisecond
  timer, `beCursor` and `beDisplay`.
- **A host interface** in `io.rs`: a host reads the display and cursor forms
  (`Interpreter::display`, `Interpreter::cursor`) and feeds input in
  (`mouse_moved`, `mouse_button`, `key`). The VM itself has no window.
- **A display window** in the `st80` runner (`crates/st80/src/window.rs`),
  behind the optional `window` feature (on by default), using
  [minifb](https://crates.io/crates/minifb). New flags: `--headless`,
  `--scale 1|2|4`, `--utc-offset`, `--dump-display`.

## Design Choices

- **BitBlt computed differently from the book, with the same result.** Each
  destination word is built from the 16 source bits that land on it,
  instead of the book's preloaded shifter, skew masks and direction flags.
  This is simpler to check. The book's machinery exists so that overlapping
  copies within one form read every source word before it is overwritten;
  here, when source and destination are the same form, `copyBits` works from
  a copy of the source bits, which gives the same result.
- **Extra clipping.** After the book's `clipRange`, `copyBits` also clips to
  the destination form's own bounds. The book trusts the clipping rectangle
  to lie inside the destination; here a bad BitBlt cannot write outside its
  form.
- **The VM crate stays dependency-free.** The window lives in the runner,
  behind a feature. `cargo build -p st80 --no-default-features` builds a
  headless runner with no dependencies at all.
- **minifb for the window**, because it does one thing: it opens a window
  and shows a pixel buffer through a small safe API with few dependencies.
- **Input words follow the image, not guesses.** The codes are the ones the
  image's `InputState` decodes (in `Smalltalk-80.sources`): type in the top
  4 bits; 1 and 2 are mouse x and y, 3 and 4 key or button down and up.
  Buttons are 128 (blue), 129 (yellow) and 130 (red). Characters are sent as
  their ASCII code. Time-stamp words are not sent, because nothing in the
  image uses them.
- **Mouse buttons.** Left is red (select), right is yellow (text and list
  menus), middle is blue (window menu). Without a middle button,
  Option-click gives yellow and Command-click gives blue.

## How It Was Verified

- `copyBits` was compared with a direct port of the Blue Book's word loop
  (the version on the Xerox tape, `VMsrc/BitBlt`) on 20,000 random cases,
  and with a pixel-by-pixel definition; further unit tests in `bitblt.rs`
  check that it never writes outside the destination and that it copies a
  glyph to an unaligned position.
- Hand-built tests in `tests/interpreter.rs` cover `copyBits` success and
  failure, input words and the millisecond timer.
- `tests/xerox_display.rs` runs headless on the real image: the boot to the
  640x480 desktop and the print-it scenario.

To run them with the tape files:

    ST80_IMAGE_DIR=/path/to/tape cargo test --release

To run the image in the window, or headless with a screen dump:

    cargo run --release -p st80 -- path/to/VirtualImage
    cargo run --release -p st80 -- path/to/VirtualImage --headless \
        --bytecodes 5000000 --dump-display screen.pbm

## Limits At The End Of The Milestone

- No snapshot (primitive 97) and no files: the image could not open its
  sources or file code in (milestone 3).
- The window used a whole core even when the image was idle, because the
  image's user interface polls the mouse in a loop (fixed in milestone 3).
- The optional primitives 21-37, 65-67 and 103-105 fell back to Smalltalk.
- At the time the window had only run under a virtual X server on Linux.
- Speed: about 28 million bytecodes a second when idle (release build, one
  core of the cloud machine it was measured on; approximate).
- This milestone first described the seconds clock as local time. That was
  wrong: the image expects UTC and converts to California time itself.
  Milestone 3 corrected the note, and `smalltalk/HostTime.st` later made the
  image show the host's local time.

## Later Changes To This Code

- Mouse and keyboard handling was tested by hand on macOS.
- Input reaches the image as soon as it arrives, and one semaphore signal is
  kept per queued input word, which fixed typing lag.
- `copyBits` also does the image's rule 16 (Form paint), and the text and
  line primitives 103-105 were added.
- The window got a frame trace (`--trace frames.csv`).
