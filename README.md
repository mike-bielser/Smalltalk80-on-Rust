# Smalltalk-80 on Rust

A minimal Smalltalk-80 VM written from scratch, following the Blue Book
(Goldberg & Robson, *Smalltalk-80: The Language and its Implementation*, Part
Four). The VM provides object memory, the bytecode interpreter and primitives;
everything above it is meant to be Smalltalk in the image.

## Layout

- `crates/st80-vm`: the VM library (no dependencies, `#![forbid(unsafe_code)]`)
  - `oop.rs`: 16-bit object pointers, SmallIntegers, guaranteed oops, field indices
  - `memory.rs`: object table, bounds-checked field access, mark-and-sweep GC
  - `image.rs`: loader for the Xerox interchange image format
  - `interpreter.rs`: bytecodes 0-255, sends, returns, method cache, process scheduling
  - `primitives.rs`: primitives from chapter 29
  - `bitblt.rs`: BitBlt `copyBits` (chapter 18, primitive 96)
  - `io.rs`: input, clocks, timer, cursor and display primitives (90-102),
    the host's offset from UTC (162) and the host interface (display and
    cursor forms out, mouse and keys in)
  - `files.rs`: host files confined to one directory (primitives 150-161)
    and the snapshot primitive (97)
  - `filein.rs`: hands Smalltalk source to a running image (`--file-in`)
- `smalltalk/HostFiles.st`: the image's file system for host files, in
  Smalltalk (`HostFileDirectory`, `HostFile`, `HostFilePage`)
- `smalltalk/HostVM.st`: VM settings kept in the image (`HostVM`):
  generational GC and method frames
- `smalltalk/HostFonts.st`: sets the text in a bitmap font family kept in
  the image (`HostFonts`)
- `smalltalk/HostBitmapFonts.st`, `HostBitmapSpleen.st`,
  `HostBitmapCozette.st`, `HostBitmapTamsyn.st`, `HostBitmapGohuFont.st`:
  the bitmap families Smalltalk Mono, Spleen, Cozette, Tamsyn and
  GohuFont, converted from open-licensed BDF fonts (`fonts/`) by
  `tools/bdf_to_smalltalk.py`
- `smalltalk/HostTime.st`: makes the image's clock show the host's local
  time (`Time class>>currentTime:`)
- `crates/st80-host`: the display window and input (`winit` and
  `softbuffer`), the native cursor, the clipboard, and on the Mac the menu
  bar, dialogs and Settings window
- `crates/st80`: command-line runner with a display window (see below)
- `docs/milestones/`: what each milestone delivered, its design choices,
  how it was tested and its limits; `CHANGELOG.md` lists every change since
- `docs/design/`: design notes for the Mac features, such as
  [macOS host integration](docs/design/host-integration.md)

## Milestones

| Milestone | What it delivered | Details |
|---|---|---|
| 1. Bytecode interpreter | All Blue Book bytecodes, object memory with mark-and-sweep GC, the image loader and core primitives. The original Xerox image matches the tape's reference traces. | [docs](docs/milestones/01-bytecode-interpreter.md) |
| 2. BitBlt, display and input | `copyBits`, the input, clock and display primitives, and a window. The Xerox image boots to its desktop and works with mouse and keyboard. | [docs](docs/milestones/02-bitblt-display.md) |
| 3. Files, snapshot, idle | Host files confined to one directory with a file system in Smalltalk, saving the image, `--file-in`, and an idle window that no longer uses a whole core. | [docs](docs/milestones/03-files-snapshot.md) |

The three together were version 0.3.0. What changed since
is in the [changelog](CHANGELOG.md) and in the sections below.

Not implemented: the stream primitives 65-67 (the image's Smalltalk code
does that work) and the Alto disk primitive 128 (host files replace it).

## Using Files With The Xerox Image

Put `Smalltalk-80.sources` next to the image (or in the `--files`
directory) and file the host file system in once:

    cargo run --release -p st80 -- path/to/VirtualImage --file-in smalltalk/HostFiles.st

When it has loaded, the System Transcript shows "Host files ready
(Smalltalk-80.changes).": it has set `Disk` to a `HostFileDirectory` and
opened `Smalltalk-80.sources` and `Smalltalk-80.changes` (created if
missing), as the System Workspace's
"Create File System" section does with `AltoFileDirectory`. Browsers now show
the original source and comments, and `(FileStream oldFileNamed: 'x.st')
fileIn` works. Choose "save" from the yellow-button (right-click) menu on
the desktop background and accept the name `snapshot` (or evaluate
`Smalltalk snapshot`) to write `snapshot.im` with all of this in it, then
start that image from now on. Another name, say `mine`, writes `mine.im`
and copies the changes file to `mine.changes` for it, as the image's
`SystemDictionary>>saveAs:thenQuit:` does.

    cargo run --release -p st80 -- path/to/snapshot.im

Notes:
- The first time, the host file classes are compiled before the sources
  and changes files are open, so their own source is not recorded and
  browsers show them decompiled (`t1`, `t2`, no comments). To record it,
  file `HostFiles.st` in twice in the same run, before saving:
  `--file-in smalltalk/HostFiles.st --file-in smalltalk/HostFiles.st`.
- One `--file-in` file is at most 65535 bytes: the image's `String`s and
  streams count to 65535, and the VM refuses a larger file instead of
  leaving the image spinning. Split a larger file.
- Filed in again into an image already on host files, `HostFiles.st`
  keeps that image's changes file (for example `mine.changes`), so the
  source of everything filed in stays readable. Keep the image, its
  `.changes` file and `Smalltalk-80.sources` together.
- The other lines of the System Workspace that mention `AltoFileDirectory`
  still do; type `HostFileDirectory` there instead.

## Work Since Milestone 3

### Context Recycling (Removed)

Earlier versions freed a method context the moment it returned, when only
the call chain could have reached it (primitive 163, `HostVM
recycleContexts:`). Method frames replaced it: with frames on, such a
method never gets a context object at all, so recycling found nothing
left to free (0 contexts recycled on every bench scenario), and it was the
riskiest code in the VM. The VM still accepts primitive 163 from images
whose `HostVM` calls it; it does nothing and answers false.

### Generational Garbage Collection

Most objects die young. With generational GC on, the VM marks each new object young, and when space
runs low it first collects only the young objects: it traces from the
roots and from the old objects that were changed since the last
collection (the remembered set, kept by a write barrier in `Memory`),
frees the unreachable young objects and promotes the rest to old. Nothing
moves, so oops stay the same. A full mark-and-sweep still runs when a
young collection leaves too little space.

On the Xerox image with method frames on, garbage collection's share of
the time drops from about 10% to about 2%, and a pause from about 0.7 ms
to about 0.12 ms; whole runs are about 3-9% faster (measured on Linux;
numbers vary between runs and machines).

The setting lives in the image: the VM starts with it off, and
`smalltalk/HostVM.st` adds a class `HostVM` that keeps it and gives it to
the VM (primitive 164) when filed in and every time the image starts, from
`SystemDictionary>>install`. Filing it in turns generational GC and method
frames (below) on:

    cargo run --release -p st80 -- path/to/snapshot.im --file-in smalltalk/HostVM.st

The System Transcript shows "Generational GC on, stack contexts on.";
save the image to keep it. `HostVM generationalGC: false` turns it off.
With the `stats` feature, `Stats::check_young_every` checks one young
collection in that many against a full trace and counts any live object
it would have freed; `tests/xerox_young_gc.rs` checks every young
collection of a session with frames off and on, and
`tests/xerox_gc_frames.rs` checks that the display is the same with it
on and off.

### The Active Context's Buffer

Every push, pop and temporary access used to go through the object memory
(a table lookup, a format check and the write barrier). Now the running
context's fields are kept in a buffer in the interpreter, and the
context's body in the object memory is brought up to date only at these
sync points:

* a context switch (a send, a return, a block starting, a process
  switch): the outgoing context is written back and the incoming one
  loaded;
* a garbage collection, which a snapshot also runs first;
* a primitive whose receiver or argument is the running context itself:
  `at:`, `at:put:`, `size`, `instVarAt:` and `instVarAt:put:` (as in
  `thisContext at: 1`); after one that stores, the buffer is loaded again.
  `become:` with the running context fails;
* `run` and `step` returning, so that code outside the interpreter sees a
  current memory (they load the buffer again when called).

Only the context access layer (`src/interpreter/context.rs`) reads or
writes context fields; the rest of the VM uses its named accessors
(`sender_of`, `home_of`, `temporary`, `push`, `start_block`,
`leave_context`, ...), which use the buffer for the running context. This
keeps the way contexts are held in one place, so that later they can also
be stack frames. Debug builds make `Memory::fetch_pointer` and
`store_pointer` panic on the buffered context, which finds any access that
misses the buffer. To run the tests that way:

    ST80_IMAGE_DIR=/path/to/tape CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true \
        cargo test --release --features st80-vm/stats

On the headless bench scenarios this made whole runs about 1.2 times faster
(with context recycling, since removed, and generational GC on). It is the first step towards stack-allocated contexts.

### Method Frames (Stack Contexts)

With stack contexts on, a send makes no MethodContext object: the method
runs as a frame inside the VM (its fields in the interpreter's buffer
while it runs, in a stack of suspended frames while it waits for a
callee). A frame becomes a real MethodContext only when the image could
see it: `thisContext`
(which every block creation uses), starting a block, a process switch, a
snapshot or `cannotReturn:`. Then the frame and every frame below it are
made heap contexts with the right sender links, so the image never sees a
frame. Frames are garbage collection roots. Past 4096 frames the chain is
made heap contexts, so that a runaway recursion meets the object memory's
limits as before. See `src/interpreter/context.rs`.

Primitive 165 turns it on or off (`HostVM stackContexts:`, in
`smalltalk/HostVM.st`). The VM starts with it off, so an image that does
not know about it runs as before; filing `HostVM.st` in turns it on, and
the image keeps the setting (`HostVM stackContexts: false` turns it off). On the headless bench scenarios, with generational GC on (and context
recycling, since removed), it makes about ten times fewer contexts and runs about 1.25 times
faster (by instruction count and by time). Two things differ while it is
on: between `run` calls the frames are not in the object memory (and
`Interpreter::active_context` answers 0 while a frame runs), and
`someInstance` does not find a running frame, only heap contexts.

`tests/xerox_processes.rs` runs processes on the Xerox image with frames
off and on and checks that they give the same results: two processes
taking turns on semaphores 40 and 60 sends deep, a timer-driven process
preempting a deep recursion, `Processor yield` deep in recursion,
`terminate` of a waiting process and of the active one, `suspend` and
`resume` of a process that yielded, and a snapshot taken 30 sends deep
while another process waits 45 sends deep. `ST80_PROCESS_IMAGE` runs the
same workload on another image, such as a saved snapshot.

`tests/xerox_contexts.rs` does the same for unusual returns and context
introspection: walking the sender chain from deep in frames, a non-local
return out of frames made after its block, `cannotReturn:`, storing into a
sender's temporaries, `swapSender:` skipping a frame, a frame reading its
own fields with `instVarAt:`, and reading another process's stack. In
debug builds (or with `CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true`),
every time frames are made heap contexts the VM also checks each new
context against the frame it came from: class, size, every field, the
sender links, and the receiver and method registers.

### Text And Line Primitives

The Blue Book lists three primitives as optional, and the image has
Smalltalk code that runs when they are missing: 103, the inner loop of
text display (`CharacterScanner>>scanCharactersFrom:to:in:rightX:stopConditions:displaying:`),
104, line drawing (`BitBlt>>drawLoopX:Y:`), and 105, copying a range
between strings and byte arrays (`replaceFrom:to:with...startingAt:`).
`crates/st80-vm/src/scanning.rs` implements all three, each doing exactly
what the image's Smalltalk code does. `copyBits` (96) also does the
image's rule 16, Form paint, which Pens draw with and which used to fall
back to `BitBlt>>paintBits`.

A primitive that fails falls back to the Smalltalk code from the start,
so these check everything before they draw anything. On the Xerox image,
drawing paragraphs takes about 1.6 times less time and redrawing all
windows (`ScheduledControllers restore`) about 1.25 times less (measured
headless on one machine; approximate). `tests/xerox_text.rs` draws text,
lines and string copies with the primitives and with the Smalltalk code
and checks that the pixels are the same. `Interpreter::set_text_primitives`
turns them off for such comparisons.

### Large Integer Primitives

The Blue Book's primitives 21-37 (arithmetic, comparisons and bit
operations with a LargePositiveInteger receiver) are optional too, and
the image's `Integer` code does the work when they are missing.
`crates/st80-vm/src/largeint.rs` implements them for integers of any size
(the book only asks for values below 65536), answering exactly what the
image's code answers: a SmallInteger when the result fits, otherwise a
LargePositiveInteger without leading zero bytes. They fail, and leave the
work to the image, for negative results below SmallInteger's range
(LargeNegativeInteger), Fractions, division by zero and arguments of
other classes. When a SmallInteger `+ - * < > <= >= = ~= bitShift:`
overflows or gets a LargePositiveInteger argument, the image falls back
to the same `Integer` code, so the same arithmetic answers there.

`300 factorial` runs about 60 times faster this way (headless, one
machine; approximate). Everyday user-interface work rarely touches large
integers, so it gains little. `tests/xerox_large_integers.rs` prints the
results of every operation over a table of small, large, positive and
negative integers with the primitives and with the image's code and
checks that they are identical; `Interpreter::set_large_integer_primitives`
turns them off for such comparisons. The reference trace tests turn both
groups of optional primitives off, since the traces came from an
interpreter without them.

### Local Time

The image's clock is UTC, and the Xerox image converts it to California
time with the US daylight saving rule of 1983 (see the verification notes).
`smalltalk/HostTime.st` changes `Time class>>currentTime:` to ask the VM for
the host's current offset from UTC, daylight saving time included
(primitive 162, which no method in the Xerox image uses), and to fall back
to the original method if the VM does not know it. The runner takes the
offset from the host's time zone (with the `time-zone` feature, on by
default), asking each time so that a switch to or from daylight saving time
while the image runs is followed; `--utc-offset +HHMM` gives a fixed offset
instead. File it in once, together with the host files or on its own, and
save the image:

    cargo run --release -p st80 -- path/to/snapshot.im --file-in smalltalk/HostTime.st

The System Transcript then shows "Host time:" with the local time and date.

### Clipboard

`smalltalk/HostClipboard.st` connects the text editors to the host
clipboard, plain text only. Copy and cut (the yellow-button menu, or
Command-C and Command-X) still fill the image's own copy buffer and also put
the selection on the host clipboard. Paste (the menu or Command-V) takes the
host clipboard's text when it holds something other than what the image
last put there; otherwise it pastes the image's own buffer, which keeps
fonts and emphasis. File it in once and save the image:

    cargo run --release -p st80 -- path/to/snapshot.im --file-in smalltalk/HostClipboard.st

The System Transcript then shows "Host clipboard ready.".

- The VM converts the text both ways (`crates/st80-vm/src/clipboard.rs`):
  host line ends become carriage returns, tabs stay, and characters the
  image's fonts cannot show become `?`. Text over 32 KB is not pasted (the
  image keeps its own buffer); the limit is a guess to tune.
- Primitives 166-168, unused by the Xerox image (checked over every method
  of a snapshot of it): read the clipboard, write it, and ask the host to send
  Command-C, -X and -V. The host sends those keys only once the image asked,
  and `HostClipboard.st` asks again whenever the image starts
  (`InputState>>install`), so an image without the file never sees them.
- The keys arrive as codes the image's keyboard map (`InputSensor`'s
  `DefaultKeyboardMap`, made for the Alto keyboard) already understands:
  127 becomes its Cut character and 10 its Paste character. The Alto map has
  no copy key, so the file maps code 2 to character 2, which no key
  produces, and that to `ParagraphEditor>>copyKey:`. (Code 127 is also what
  the Delete key sends, so Delete has always cut in this image.)
- The image can read the host clipboard whenever it runs primitive 166,
  which may hold passwords. In `HostClipboard.st` that happens only when
  you paste. `st80 --no-clipboard` gives the image no clipboard at all, and
  headless runs never have one.

### Scroll Bars

`smalltalk/HostScrolling.st` gives every scrolling pane (text, code and
lists) a Mac-style scroll bar inside the pane, on its right edge, always
visible: a white track with a black thumb whose size and position show how
much of the contents is visible and where. Drag the thumb to scroll; press
above or below it to page up or down (it repeats while the button is held).
The scroll wheel and trackpad scroll the pane under the cursor in the
active window, in whole lines. File it in once and save the image:

    cargo run --release -p st80 -- path/to/snapshot.im --file-in smalltalk/HostScrolling.st

The System Transcript then shows "Host scrolling ready.".

- The original `ScrollController` drew a 32-pixel bar to the left of the
  active pane only, over whatever was there, and put the saved pixels back
  when the pane became inactive. The file keeps a 12-pixel strip on the
  right of each pane instead (`View>>computeInsetDisplayBox`), so text and
  lists lay themselves out narrower, and draws the bar whenever the pane is
  drawn.
- Primitive 169, unused by the Xerox image: the wheel and trackpad movement
  since the last call, in pixels. No input word is involved, so an image
  without the file is unaffected. One wheel step is 48 pixels (three lines
  of the usual text); trackpads report pixels. Both are guesses to tune on
  the Mac.
- Inactive windows do not scroll with the wheel: in Smalltalk-80 only
  the active window's panes run.
- The Mac's System Settings > Appearance are followed (class
  `HostSettings`, primitive 177). "Show scroll bars: Always" draws the
  thumb all the time. "When scrolling" and "Automatically" (taken as a
  trackpad) show only the empty track until the wheel or trackpad scrolls
  or the cursor is on the bar. "Click in the scroll bar to: Jump to the
  spot that's clicked" moves the thumb there and lets it be dragged; "Jump
  to the next page" pages. The runner reads the two settings with
  `defaults read -g` (`AppleShowScrollBars`, `AppleScrollerPagingBehavior`)
  each time it starts, so a change applies at the next start. On other
  systems, or to try them, give them yourself, for example
  `--setting AppleShowScrollBars=WhenScrolling --setting
  AppleScrollerPagingBehavior=1`. Without either, the image keeps the
  values it last got.

### Host Windows

`smalltalk/HostWindows.st` lets the image open extra windows on the host's
screen, each showing one Form, with the host's own title bar, close button,
moving, resizing and full screen (step W3/W4 of
`docs/design/native-windows.md`; the browsers and workspaces stay in the
display window for now). Try it:

    cargo run --release -p st80 -- path/to/snapshot.im --file-in smalltalk/HostWindows.st

then evaluate `HostScribbleWindow open` in a workspace: draw with the left
button, type, clear with the right button, resize the window, close it.

- Primitives 170-175, unused by the Xerox image: open a window on a form
  with a title (answering its number), close it, set its title, give it
  another form, read the next event, and register a semaphore signalled
  once for each event. The VM only keeps the list (`windows.rs`); the host
  opens, draws and closes the real windows to match once a frame
  (`crates/st80-host/src/extra.rs`) and reads the forms, never writes them.
  `copyBits` into a window's form marks the window to be drawn again.
- Events: close requested, resized (in form pixels), mouse moved, button
  down and up (1 left, 2 right, 3 middle), key typed, focus. They have
  their own queue rather than the image's input words, so `InputState` is
  unchanged and an image without the file never sees them.
- Host windows are not saved in a snapshot. After a restart evaluate
  `HostWindow reset` before opening new ones (the Smalltalk windows of
  `HostWindowing.st` below come back by themselves).

### Smalltalk Windows As Host Windows

`smalltalk/HostWindowing.st` moves every browser, workspace, transcript,
inspector, debugger and notifier into a window of its own on the host's
screen (step W5 of `docs/design/native-windows.md`). The display window
keeps only the grey background and its menu (to open new windows, save,
quit). Try it:

    cargo run --release -p st80 -- path/to/snapshot.im --file-in smalltalk/HostWindows.st --file-in smalltalk/HostWindowing.st

- Click a window to work in it: only the key window's Smalltalk
  controller runs. Its mouse and keys reach the image as ordinary input,
  in the window's own coordinates (primitive 176), so menus, scroll bars
  and typing work as before.
- Move, resize, minimize, full screen and close with the host's title bar
  and edges. The close button asks first if a text was not accepted, as
  the window menu's close does. The window menu's under, move, frame and
  collapse do nothing.
- New windows open in host windows of a default size, instead of asking
  for a frame.
- Saving keeps them: after a restart each comes back in a host window.
  `HostViewWindow stop` puts them back into the display window.
- On the Mac, "Prefer tabs" in System Settings > Desktop & Dock decides
  whether the windows open as tabs of one window. The close button always
  asks before losing text that was not accepted, whatever "Ask to keep
  changes when closing documents" says, since Smalltalk does not save
  texts by itself. Windows always come back after a restart, whatever
  "Close windows when quitting an application" says, since they are part
  of the saved image.
- Limits: pop-up menus and prompts are drawn inside their window, so a
  big menu in a small window is cut off; projects are not supported;
  windows open at the host's default place after a restart (macOS may
  put them back where they were).

### The Mac Menu Bar Instead Of The Grey Screen

`smalltalk/HostMenuBar.st`, filed in after `HostWindowing.st`, hides the
grey display window for good and moves its menu to the Mac menu bar (step
W6 and W7 of `docs/design/native-windows.md`, primitives 177-182):

    cargo run --release -p st80 -- path/to/snapshot.im --file-in smalltalk/HostWindows.st --file-in smalltalk/HostWindowing.st --file-in smalltalk/HostMenuBar.st

| Menu | Item | What it does |
|---|---|---|
| Smalltalk-80 | Quit Smalltalk-80 (Command-Q) | asks in a Mac alert: Save, Don't Save or Cancel |
| File | New Workspace (Command-N), File List | the screen menu's workspace and file list |
| File | Close Window (Command-W) | the window's close button |
| Edit | Undo (Command-Z), Redo (Shift-Command-Z) | Smalltalk's undo; redo is a second undo, since Smalltalk's undo swaps the text back and forth |
| Edit | Cut, Copy, Paste, Paste and Match Style (Command-X, -C, -V, Option-Shift-Command-V) | as Command-X, -C and -V (`HostClipboard.st`); paste is always plain text |
| Edit | Delete, Select All (Command-A) | remove the selection without copying it; select the whole text |
| Edit | Find > Find... (Command-F), Find Next (Command-G) | asks for the text in a Mac alert with a text field, starting with the selected text (else the last text looked for), and selects it after the selection |
| Format | Choose Font... (Command-T), Bigger (Command-=), Smaller (Command-minus); Smooth Pixels | the text's font family and size, with `HostFonts.st` (see "Bitmap Fonts For The Text"); smoothing on the screen, by the host, for any image (see "Smooth Pixels") |
| Image | Open Image... (Command-O) | picks an image in the Mac open panel, asks the same question, then opens it in place of this one |
| Image | Save Image (Command-S) | saves under the image's name, without asking |
| Image | Save Image As... (Shift-Command-S) | saves under a name from the Mac save panel |
| Image | Close Image | quits without saving and without asking |
| Smalltalk | Browser (Command-B), System Transcript, System Workspace, Restore Display | the screen menu's commands |
| Window | Minimize, Zoom, Full Screen, Bring All to Front, the window list | (macOS) |

- The menus come in the Mac's usual order: Smalltalk-80, File, Edit,
  Format, Image, Smalltalk, Window. The Edit menu works on the text pane you are
  typing in: it sends key codes as Command-C, -X and -V do (3 undo, 4
  redo, 5 delete, 6 select all, 14 find, 16 find next, mapped by
  `HostMenuBar.st`).
- Questions such as the close button's "Contents have not been saved" are
  Mac alerts (primitive 179, Smalltalk's `confirm:`), as a sheet on the
  window that asks, brought to the front first (primitive 182).
- Close Window (Shift-Command-W) and the red close button on a tab group
  close every tab, as in other Mac apps; Close Tab (Command-W) and a
  tab's own close button close one. Tabs with unsaved changes ask first,
  the tab you closed from before the others, and a No keeps every tab
  open. (Close requests that come within 0.3
  seconds of each other count as one; after a No, those that follow
  within a second are ignored.) The System
  Transcript closes without asking.
- Save Image As saves only in the folder of the current image (the files
  directory), where the sources and changes files are; it copies the
  changes file to the new name, as Smalltalk's own save as does.
- A menu choice waits until the running window's controller lets go, as a
  close request does: during a long computation it runs afterwards.
- Saving keeps the menu bar: the grey screen stays hidden after a restart.
  The display window opens hidden and only shows if the image has not
  asked for the menu bar within half a second. `HostMenuBar stop` brings
  the grey screen back.
- The yellow- and blue-button menus, and every other Smalltalk pop-up
  menu, are Mac menus at the mouse (primitive 180, step W7): as wide as
  their longest item, never cut off by a small window, and chosen with a
  click.
- Smalltalk's prompts (`FillInTheBlank`: Find, new category, rename and
  the like) ask in a Mac alert with a single-line text field (primitive
  181), as a sheet on the window. Cancel answers an empty string, which
  Smalltalk treats as no answer.
- On the Mac the program has its own icon (`crates/st80-host/assets/st80.png`,
  drawn by `make_icon.py` next to it), which alerts, sheets and the Dock
  show instead of a generic one.
- Command-click (the blue button) opens no window menu in a Mac window:
  the title bar, edges, minimize and close buttons and the Window menu do
  what its under, move, frame, collapse and close did.
- Elsewhere than on the Mac primitives 178-181 fail (182 only notes a
  window): the grey screen,
  its menu, Smalltalk's own confirmers, pop-up menus and prompts stay. For images without
  `HostMenuBar.st`, Quit and Close Image end the run without asking and
  the other items are greyed out.

### Bitmap Fonts For The Text

`smalltalk/HostFonts.st`, filed in after `HostMenuBar.st`, sets the text
of every view in a bitmap font family kept in the image, drawn for black
and white pixels, at a size in points. Five families come with st80, each
in its own file, filed in after `HostFonts.st`:

    cargo run --release -p st80 -- path/to/snapshot.im --file-in smalltalk/HostFonts.st \
        --file-in smalltalk/HostBitmapFonts.st --file-in smalltalk/HostBitmapSpleen.st \
        --file-in smalltalk/HostBitmapCozette.st --file-in smalltalk/HostBitmapTamsyn.st \
        --file-in smalltalk/HostBitmapGohuFont.st

| Family | File | Heights in pixels | From | Licence |
| --- | --- | --- | --- | --- |
| Smalltalk Mono | `smalltalk/HostBitmapFonts.st` | 12, 14, 16, 18, 20, 22, 24; regular and bold | Terminus Font 4.49.1 | SIL Open Font License 1.1 (`fonts/terminus/`) |
| Spleen | `smalltalk/HostBitmapSpleen.st` | 12, 16, 24, 32; regular | Spleen 2.1.0 | BSD 2-clause (`fonts/spleen/`) |
| Cozette | `smalltalk/HostBitmapCozette.st` | 13, and 26 (the 13 doubled); regular | Cozette 1.29.0 | MIT (`fonts/cozette/`) |
| GohuFont | `smalltalk/HostBitmapGohuFont.st` | 11, 14; regular and bold | GohuFont | WTFPL, Version 2 (`fonts/gohufont/`) |
| Tamsyn | `smalltalk/HostBitmapTamsyn.st` | 12, 13, 14, 15, 16, 20; regular and bold; arrows drawn by the tool | Tamsyn 1.11 | Tamsyn's own: free to use, copy, modify and distribute (`fonts/tamsyn/`) |

Filing in `HostBitmapFonts.st` also sets the text in Smalltalk Mono at 14
points; the others only add their family.

- **Kept in the image.** The strikes stay in the image and in every
  snapshot (`HostFonts bitmapFamily:...`), so they need nothing from the
  host and look the same everywhere. Before every snapshot the image's own
  fonts go back into its text styles (`HostFonts releaseForSnapshot`, from
  `snapshotAs:thenQuit:`) and the family comes back when the image starts,
  so an image whose family was removed still opens with readable text.
  The image's `CharacterScanner`s still lay out and draw all text.
- **The 24 fonts of the emphasis keys follow.** The image's text styles
  share one array of 24 fonts, which Control-1 to Control-0, bold, italic
  and underline choose from (`ParagraphEditor>>changeEmphasis:`). Each
  is replaced by the family in the same face and underlining; the image's
  "12 point" fonts by the size two points larger. A face the family lacks
  (italic everywhere, bold in Spleen and Cozette) is made up by
  `StrikeFont`, as the image does for some of its own fonts.
- **Sizes.** The host gives its scale as the `Scale` setting (primitive
  177), host points per Smalltalk pixel, so 14 points are 14 pixels at
  the default `--scale 1`. A size picks the family's strike closest to
  1.2 times that in pixels without going over, or its smallest (14
  points: Smalltalk Mono's 16-pixel strike; the image's "12 point" fonts:
  the 18).
- **Characters.** Codes 32-126 as in ASCII, except 94 and 95, which show
  the up and left arrows of Smalltalk-80 (return and assignment), as the
  image's own fonts do (`tools/bdf_to_smalltalk.py` draws them for a
  font that has none, such as Tamsyn). Codes
  128-255 show a box, as before.
- **Changing it.** The Format menu's Choose Font (Command-T) offers the
  families in the image and the image's own fonts, with a checkmark at
  the one in use (primitive 186 tells the host which pop-up item to
  check). Bigger and Smaller go to the next size that looks different: a
  point, or more where several sizes pick the same strike. From
  Smalltalk: `HostFonts family: 'Spleen' points: 16`, `HostFonts bigger`,
  `HostFonts useImageFonts`, `HostFonts families`, `HostFonts
  bitmapSizes: 'Spleen'`, `HostFonts removeBitmapFamily: 'Cozette'`. Open
  views are laid out again at once.
- **New windows grow with the text.** A new window's default size,
  480 by 320 pixels with the image's 16-pixel lines, grows with the line
  grid (540 by 360 at 18 pixels), so its panes hold as many lines as
  before. Windows already open keep their size, and their fixed-share
  panes (a browser's instance/class switch, its lists) show fewer lines
  until the window is made larger at its edges.
- **Licences.** Each file starts with its font's notice and licence
  (`fonts/*/NOTE.txt`). Terminus Font has "Terminus Font" as a Reserved
  Font Name, so the converted font is a Modified Version under another
  name, Smalltalk Mono.
- **Making them again**, or another BDF font: `tools/bdf_to_smalltalk.py
  [--use=POINTS] FAMILY OUT.st NOTE.txt FONT.bdf...` (each `NOTE.txt`
  names the BDF files). One file must stay under 65535 bytes, the limit
  of one `--file-in`; Terminus 28 and 32 are left out for that.
- Before this, the text was drawn from the Mac's own fixed-width fonts
  with Core Text (primitives 183-185, now gone). Cut to black and white
  pixels, fonts drawn for grey edges looked ragged or lost strokes, so
  only bitmap fonts remain. An image that still has the old
  `HostFonts.st` keeps its own fonts until the new one is filed in.
- `tests/xerox_fonts.rs` checks that the text takes Smalltalk Mono, keeps
  it after a snapshot, steps through its sizes, and that Choose Font
  checks the family in use.

### Smooth Pixels

The Format menu's Smooth Pixels (or `st80 --smooth`) shows the Smalltalk
windows smoothed: the image still draws in black and white, and the host
adds grey on the way to the screen (`crates/st80-host/src/smooth.rs`).
Choose it again to turn it off; it works for any image.

    cargo run --release -p st80 -- path/to/snapshot.im --smooth

- **How.** Each form is doubled with the Scale2x rule (Andrea
  Mazzoleni's form of Eric Johnston's EPX), which fills in the inside
  corner of each stair step of a slanted or curved edge and cuts off the
  outer corner of a shape. Those changed half-pixels are shown half-way,
  in grey, and every other pixel stays as the image drew it; the result
  is averaged to the screen's pixels per Smalltalk pixel (2 on a Retina
  screen at the default `--scale 1`).
- **What changes.** Steps along slanted and curved edges and the outer
  corners of shapes (letters, borders, the cursor drawn into the display)
  get grey. Straight edges, lines, lone pixels and the grey patterns of
  the screen stay exactly as they were. It cannot add detail the image
  did not draw, and it applies to everything in the windows, not only
  text.
- **Where.** The image's host windows and the display window. It is
  redone only when a window's form changes. With `--scale 2` on a Retina
  screen (4 screen pixels per Smalltalk pixel) the doubled form is shown
  with each half-pixel as 2 by 2 screen pixels.
- **Kept.** For this run, and for an image opened from the Image menu;
  not saved in the image. Start with `--smooth` to have it on from the
  beginning.

## Licence

st80 is under the [BSD 2-Clause License](LICENSE), Copyright (c) 2026 Mike
Bielser. Two parts of the repository are not:

- Some methods in `smalltalk/*.st` are changed versions of methods of the
  Xerox Smalltalk-80 image and keep Xerox source text. [NOTICE.md](NOTICE.md)
  names them.
- The bitmap fonts (`fonts/`, `smalltalk/HostBitmap*.st`) are under their own
  licences.

The Mac app also contains Rust crates under their own licences
([THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt)) and the Rust standard
library ([RUST-LICENSES.txt](RUST-LICENSES.txt)).

## Verification Notes

- The image header layout, and the oops of SmallInteger (12), Float (20),
  CompiledMethod (34) and Semaphore (38), are confirmed by the tape's
  `class.oops` file and by matching the reference traces. The Blue Book itself
  leaves the SmallInteger and CompiledMethod class oops undefined.
- Even-length byte objects look like word objects in the object table; the
  loader uses the class's instance specification to tell them apart.
- The Xerox reference VM used the Blue Book's pre-errata `primitiveMakePoint`
  (primitive 18), which fails unless both coordinates are in 0..8191.
  `Interpreter::xerox_trace_compat` reproduces that quirk so traces match; it is
  off by default.
- Still unverified: the result of `Float>>exponent` (primitive 53).
- Input words follow what the image's `InputState` decodes (in
  `Smalltalk-80.sources`): type in the top 4 bits; 1 and 2 are mouse x and y,
  3 and 4 key or button down and up. Buttons are 128 (blue), 129 (yellow) and
  130 (red), confirmed by `InputSensor>>redButtonPressed` testing for 4.
  Characters are sent as their ASCII code and the image maps them. Time-stamp
  words (types 0 and 5) are not sent: the image only uses them for
  `InputState>>currentTime`, which nothing calls.
- `InputState>>run` waits on the input semaphore once for every word it reads,
  so the VM keeps one signal per queued word. Words queued before the image
  registers its semaphore (the window reports the mouse while the image is
  still starting) are signalled when `InputState>>install` registers it
  (primitive 93); without that, the image stayed two words behind for good,
  never idled, and read each key only when later input arrived. A full queue
  (4096 words) drops new words, not ones already signalled.
- The seconds clock (primitive 98) counts from 1 January 1901 in UTC. The
  image converts that to local time itself, with time-zone constants for
  California (`Time class>>currentTime:`, "m570 and m571 are time zone
  specific parameters, set for California"), so it shows US Pacific time.
  Decoded, the constants say 8 hours west of UTC, with daylight saving
  time from the Sunday on or before day 121 to the Sunday on or before day
  305 of the year (the US rule of 1983). The image's own comment on
  `Time class>>timeWords` calls the clock "seconds (in GMT)", so the VM
  keeps it UTC, and `smalltalk/HostTime.st` does the conversion with the
  host's offset instead (see "Local time"). (Milestone 2 described the
  clock as local time; that was wrong. Until this change `--utc-offset`
  was added to the clock itself; it now sets the offset primitive 162
  answers, so an image without `HostTime.st` shows California time
  whatever it says.)
- How the original hardware combined the cursor with the display is not
  stated in the book; the cursor's 1 bits are shown black and its 0 bits
  transparent. The window shows the cursor as the host's own pointer, with
  its hot spot at minus the cursor's `offset` (the image treats the mouse
  point as the cursor's top-left corner and subtracts the offset to get the
  point the cursor designates), and reports the pointer minus that hot spot
  as the mouse point. When the image unlinks the cursor from the mouse
  (`cursorLink:`, primitive 92), the window hides the pointer and draws the
  cursor into the display; when the image moves the cursor (primitive 91),
  the window moves the pointer.

## The Original Image

The Xerox Version 2 image is not included. Mario Wolczko's site
(http://www.wolczko.com/st80/) hosts the tape contents. The files carry the
notice "Copyright (c) 1983 Xerox Corp. All rights reserved.", so load them from
a local path and do not commit them.

To run the trace tests, point `ST80_IMAGE_DIR` at the unpacked tape files:

    ST80_IMAGE_DIR=/path/to/tape cargo test --release --test xerox_traces

To run the display tests too, point the same variable at the folder:

    ST80_IMAGE_DIR=/path/to/tape cargo test --release

## Building And Running

    cargo test
    cargo run --release -p st80 -- path/to/VirtualImage

The window shows one Smalltalk pixel per point, two by two screen pixels on
a Retina screen (`--scale 1|2|4`; 2 doubles it, the size the Xerox
fonts were made for).
Mouse buttons: left is red (select), right is yellow (text and list menus),
middle is blue (window menu). Without a middle button, Option-click gives
yellow and Command-click gives blue. Control works as in the image (for
example Control-C interrupts). The pointer shows the image's cursor shape
over the window and the host's arrow outside it.

Headless, without a window:

    cargo run --release -p st80 -- path/to/VirtualImage --headless \
        --bytecodes 5000000 --dump-display screen.pbm

`cargo build -p st80 --no-default-features` builds a headless runner with no
dependencies at all.

### Starting Without An Image

With the window, the image can be left out:

    cargo run --release -p st80

The runner then reopens the image it ran in the window last. If there is
none, or that file is gone, it shows an open panel on a Mac (Cancel quits)
and stops with a message elsewhere. Any file can be chosen in the panel,
because the Xerox tape's image, `VirtualImage`, has no `.im` ending. Each
image run in the window becomes the last image, including one opened with
the Image menu's Open Image... (Command-O). Headless runs leave it alone.

The last image is kept in a settings file of plain `name = value` lines:

- macOS: `~/Library/Application Support/ch.phoenix-rising.st80/settings`
- Linux and others: `$XDG_CONFIG_HOME/st80/settings`, by default
  `~/.config/st80/settings`

| Setting | Values |
|---|---|
| `on-start` | `last` (the default) reopens the last image; `ask` always shows the open panel |
| `last-image` | the image run last, an absolute path, written by the runner |
| `scale` | `1`, `2` or `4`: window points per Smalltalk pixel, as `--scale` |
| `smooth` | `on` or `off`: Smooth Pixels, as `--smooth` |
| `font-family` | the bitmap family of the text, or `Smalltalk-80 fonts` for the image's own |
| `font-points` | the size of the text in points, 6 to 48 |
| `window-size` | the size of a new window: `vga` (640 x 480 points), `pal` (768 x 576), `svga` (800 x 600), `xga` (1024 x 768, the default) or `max` |
| `clipboard` | `off` gives the image no clipboard, as `--no-clipboard` |
| `files` | `off` gives the image no files, as `--no-files` |
| `files-folder` | the folder for the image's files, as `--files`; empty for the image's folder |

Lines starting with `#` are comments. Names the runner does not know are
kept when it writes the file again. An image given on the command line
always wins, and so does every other argument over its setting. Headless
runs ignore the file.

### The Settings Window

On a Mac the app menu has Settings... (Command-,), a window for the
settings above. On start, Scale pixels, Clipboard and Files take effect the
next time the app starts; Smooth Pixels, the font, its size and the size of
new windows at once. The window, the settings file and the image stay in
step: the Format menu's Choose Font, Bigger and Smaller change the font in
the Settings window and the file too, and the file's font is the image's
when it starts. The window sizes are in screen points, so at scale 2 VGA
is a 320 x 240 Smalltalk window. Sizes larger than the screen are
disabled; Maximum is the screen's area for windows, worked out at every
start. A new window opens at the chosen size and does not grow with the
font.

The font and the window size need `smalltalk/HostPreferences.st` in the
image (after `HostFonts.st`); without it the Settings window cannot change
the font. It uses a new primitive, 187, to tell the host the font in use
and the bitmap families the image has:

    cargo run --release -p st80 -- path/to/snapshot.im --file-in smalltalk/HostPreferences.st

Then save the image. On other systems there is no Settings window, but
the settings file works the same: edit it, and the image keeps the font
in it in step.

### The Mac App

`scripts/make-app.sh` builds `target/mac/st80.app` on an Apple silicon Mac.
It uses only tools that come with macOS and Xcode: `sips` and `iconutil`
for the icon, `codesign`, `hdiutil`, `notarytool` and `stapler`. Started
from Finder or the Dock, the app comes to the front with its windows, which
a program started from a terminal does not always do. Without an image it
reopens the last one or asks (see above). The app holds no image,
`.changes` or `.sources` file. It holds the licence texts of st80, its Rust
crates and the Rust standard library, in `Contents/Resources/Licenses`; the
disk image shows them in its `Licenses` folder. After changing dependencies or
updating Rust, run `tools/third_party_licenses.py`, which writes
`THIRD-PARTY-LICENSES.txt` and `RUST-LICENSES.txt` (`--release` stops if one is
out of date).

    scripts/make-app.sh            # st80.app, signed ad hoc: for this Mac only
    scripts/make-app.sh --dmg      # and target/mac/st80-VERSION.dmg
    scripts/make-app.sh --release  # signed, notarized and stapled disk image

`--release` needs a Developer ID Application certificate in the keychain
and notary credentials stored once:

    xcrun notarytool store-credentials st80-notary \
        --apple-id YOU@EXAMPLE.COM --team-id TEAMID --password APP-SPECIFIC-PASSWORD
    export ST80_SIGN_IDENTITY="Developer ID Application: Your Name (TEAMID)"
    export ST80_NOTARY_PROFILE=st80-notary
    scripts/make-app.sh --release

The app registers `.im` files as Smalltalk-80 images. Double-clicking one
in Finder, dropping one on the app's Dock icon or `open -a st80 FILE.im`
starts the app with that image. While an image runs, it asks whether to
save it and then opens the other one, as the Image menu's Open Image...
does. An image that is already running is not opened again. The Xerox
tape's `VirtualImage` has no `.im` ending: open it once with the open
panel, then save it under a name ending in `.im`. Finder may need a moment,
or a first start of the app, before it shows the icon on `.im` files.

`security find-identity -v -p codesigning` lists the certificate's exact
name. The app is signed with the hardened runtime and a secure timestamp,
which notarization requires, and needs no entitlements.

### A Fresh Image

`scripts/make-image.sh` builds `st80.im` from the Xerox tape, with none of
an image used before: no old windows, classes or Transcript text, and a
changes file holding only the source of the `smalltalk/*.st` files.

    scripts/make-image.sh path/to/tape            # into target/image
    scripts/make-image.sh path/to/tape OUT_DIR

The tape folder holds `VirtualImage` and `Smalltalk-80.sources` from the
Xerox tape (see The Original Image). The script
copies them and the `smalltalk/*.st` files into `OUT_DIR/build` and runs
`VirtualImage` in the window with `HostFiles.st` and
`scripts/make-image.st` filed in. That one files in every host file, in
the order of this README, empties the System Transcript, saves the image
as `st80` and quits. The script then moves `st80.im`, `st80.changes` and
`Smalltalk-80.sources` to `OUT_DIR` and removes the build folder. The
image is for your own use and is not published: it is the Xerox image
with st80's files in it, and the Xerox files carry Xerox's copyright. The image opens with
the windows of the Xerox image, now host windows, in the font and window
size of the settings file. Since the run used the build folder's
`VirtualImage`, which is gone afterwards, the next start without an image
asks for one.

### Making A Release

1. Set `version` in `Cargo.toml`; the app and the disk image take their
   version from it.
2. `cargo clean`, then `scripts/make-image.sh path/to/tape`. Open
   `target/image/st80.im` with the new build to check it.
3. `scripts/make-app.sh --release` (with `ST80_SIGN_IDENTITY` and
   `ST80_NOTARY_PROFILE` set, see above). Check the disk image from another
   user account, where Gatekeeper sees it as a download would.
4. Create a GitHub release tagged `VERSION` and attach
   `target/mac/st80-VERSION.dmg` only. The release holds no image,
   `.changes` or `.sources` file (see The Original Image): its notes point
   to Mario Wolczko's site for the tape and to `scripts/make-image.sh`, so
   that each user builds their own image.

### Measuring

Two opt-in tools, for comparing before and after a change on the same
machine:

- A frame trace of the window: `--trace frames.csv` writes one line per
  frame (input events handed to the image, how old that input was, time
  running Smalltalk and bytecodes run, whether the image was idle, time
  converting pixels, presenting and sleeping, and the delay from sampling
  input to the present that shows it). Closing the window prints a summary.
  Input carries no usable time stamps, so the delays are measured from when
  the window pumped the host's events; the time before that pump and what
  the window system adds after the present are not included.

      cargo run --release -p st80 -- path/to/VirtualImage --trace frames.csv

- A headless benchmark with interpreter counters (garbage collections and
  their time, allocations, contexts, method-cache misses, primitive calls
  and failures). The counters exist only with the VM's `stats` feature, so
  normal builds do not pay for them.

      cargo run --release -p st80-vm --features stats --example bench -- path/to/VirtualImage

  `--generational` and `--frames` turn those on for the run; `--check`
  checks young collections against a full trace (slow, so not for
  timing).

### Dependencies

- The VM crate has none.
- The clipboard uses [arboard](https://crates.io/crates/arboard) 3.7 without
  its default features (text only): NSPasteboard on macOS, the X11
  CLIPBOARD selection on Linux.
- The runner reads the host's time zone with [jiff](https://crates.io/crates/jiff)
  1.1 (the optional `time-zone` feature, on by default), built with only the
  system time zone database (`/usr/share/zoneinfo` on macOS and Linux); it
  brings `jiff-core`. Windows has no such database and this build bundles
  none; it has not been tried there, so use `--utc-offset` on Windows.
- The window (`crates/st80-host`, the runner's `window` feature, on by
  default) uses [winit](https://crates.io/crates/winit) 0.30 for the window
  and its events and [softbuffer](https://crates.io/crates/softbuffer) 0.4
  to show the pixel buffer. Both reach the operating system through safe
  APIs; the crate's own `unsafe` code is limited to its Mac dialogs, menus and
  windows. They replaced minifb
  as the first step of the [host integration](docs/design/host-integration.md),
  because minifb cannot show a custom cursor, reports input only by polling
  and has no clipboard. The cost is more dependencies: about 45 crates on
  macOS (mostly the `objc2` bindings to AppKit, Core Graphics and Quartz
  Core) and about 48 on Linux.
  - On Linux only the X11 backend is built, as before. libX11, libxcb,
    libxkbcommon-x11 and a few X extension libraries are loaded at run
    time, so building needs no system libraries, but running the window
    needs them installed (`libxkbcommon-x11-0` is the one minifb did not
    need; that is its Debian and Ubuntu package name). The window has been run
    there under a virtual X server, where it opened, ran its frame loop and
    passed mouse moves, button presses and keys to the VM.
  - On macOS it has been run by hand, from Terminal and as an app. On
    Windows it has not been run.

