# Design Note: Smalltalk Windows As Native Mac Windows

Status: proposal, 18 December 2026. W1 (scroll bars, `HostScrolling.st`)
is built; W2 needed no work (the window already draws each Smalltalk pixel
as a whole block of device pixels); W3 and W4 are built in Rust as
`HostWindows.st` with primitives 170-175 (see the README's "Host Windows").
W3 settled two details: window events have their own queue, read with
primitive 174 and signalled on their own semaphore, instead of new input
word types, so `InputState` is unchanged; and `copyBits` into a window's
form marks it changed, as it does for the display. W5 is built as
`HostWindowing.st` with primitive 176 (see "How W5 Is Built" below). W6
is built as `HostMenuBar.st` with primitive 178 (see "How W6 Is Built").
W7 is built as native pop-up menus in `HostMenuBar.st` with primitive 180
(see "How W7 Is Built"); its optional native scroll bars (S2) are not
built, and the scroll bars of W1 stay.
This note replaces section 3 ("Native Windows") and step 4 of
[host-integration.md](host-integration.md), whose options A-D it builds on.

## Goal

Every top-level Smalltalk window (System Transcript, System Workspace,
System Browser, notifiers, and so on) becomes an independent macOS window:

- the usual title bar with the three traffic-light buttons (close,
  minimize, zoom), moved and resized the Mac way;
- scroll bars inside the window, always visible where a pane can scroll,
  looking and acting like Mac scroll bars;
- no grey Smalltalk "desktop": the background is the Mac desktop.

Unchanged images must keep working as today (one window holding the whole
Smalltalk screen).

**Decided (18 December 2026): macOS only from here on.** The
`st80-vm` crate stays free of platform code, so someone else can still
write a Linux or Windows front end for it; we do not test or build one.

## What The Image Does Today

Facts below come from the original source in `Smalltalk-80.sources`
(V2, 1 April 1983) and from snapshotFinal, read headless with probe
file-ins (`sourceCodeAt:`, `allCallsOn:`). Quotes are the Xerox source.

- **One screen.** All views draw into one form, the global `Display` (a
  `DisplayScreen`). `Smalltalk allCallsOn: (Smalltalk associationAt:
  #Display)` lists **113 methods**. About 20 are examples and
  benchmarks; the rest are real drawing code: `View displayBorder`,
  `StandardSystemView displayView`, `ListView`, `ParagraphEditor`,
  `PopUpMenu`, `ScrollController`, `FillInTheBlank`, `NotifierView` and
  others.
- **No backing store.** Overlapping views overwrite each other's pixels.
  `ControlManager restore` redraws every scheduled view from the bottom up.
- **Window management is Smalltalk code.** `ScheduledControllers` (a
  `ControlManager`) polls for the view under the cursor
  (`searchForActiveController`, `isControlWanted`). Move, frame, collapse
  and close are in `StandardSystemController`'s blue-button menu. `move`
  picks up the label with `Form fromDisplay:` and drags it; `resize` and
  `getFrame` make the user draw a new rectangle and then call
  `window:viewport:`, which re-lays-out all subviews. So the layout code
  for resizing already exists.
- **Why scroll bars are outside and come and go.**
  `ScrollController>>controlInitialize` starts with the comment "The
  scrollbar has a two-pixel border, and for alignment it assumes that this
  sub-view has a one-pixel border and shares another one-pixel border from
  its neighbor/super view". It builds a 32-pixel-wide bar,
  aligns its top right with the view's top left (so it sits *outside* the
  view, to the left), saves the screen under it (`savedArea _ Form
  fromDisplay: scrollBar`) and draws it. `controlTerminate` puts the saved
  pixels back. The bar exists only while the pane's controller is active.
  15 controller classes inherit this, including `ParagraphEditor`,
  `ListController` and `CodeController`.
- **The grey background** is the `screenController` view, which owns the
  screen menu (restore display, open workspace, browser, save, quit).

## Decision 1: VM Or Image?

Neither the VM nor the image can do it alone; the question is where to draw the line.

| | In the VM and host (Rust) | In the image (Smalltalk) |
|---|---|---|
| Can do | Create, show, move, resize, minimize macOS windows; deliver events per window; draw a form into a window | Decide which views get windows; lay out subviews after a resize; draw scroll bars; menus |
| Cannot do | Know where one Smalltalk window ends and the next begins, or redraw a covered area | Create an OS window |

**Pure VM** (cut the one `Display` into several macOS windows, option B in
the old note) fails because of the "no backing store" fact above: two
Smalltalk windows that overlap in Smalltalk coordinates destroy each
other's pixels, even when their Mac windows do not overlap. **Rejected.**

**Recommendation: mechanism in the VM, policy in the image.**

- The VM and host offer a small, general service: host windows that each
  show one `Form`, events tagged with a window number, and window events
  (resized, moved, close clicked, minimized, became key window). This is
  option D from the old note.
- The image decides everything else: each `StandardSystemView` gets a
  host window and its own form, resizing calls the existing
  `window:viewport:`, scroll bars move inside the view.

This keeps the VM core free of MVC knowledge, keeps `st80-vm` free of
dependencies and `unsafe`, and lets an unchanged image run as today.

### How existing drawing code finds the right form

Rewriting about 90 methods to take a target form is risky. Instead, use
the fact that `Display` is a global variable: compiled methods reach it
through its association in `Smalltalk`, so storing another form there
(`Smalltalk at: #Display put: aForm`) changes what every one of those
methods draws on. While a window's controller runs, or while the window
redraws, `Display` is that window's form, in window-local coordinates
(0@0 is the window's top left). Code that says `Display` then draws into
the right window without change.

Not `DisplayScreen class currentDisplay:`: in the Xerox source it does
`Display become: form` and then `Display beDisplay`, which swaps the two
objects' identities and makes the VM show that form as the one screen.
That is right for changing the screen, and wrong for switching between
windows many times a second.

Risks, to check first in a prototype:

- **Drawing from other processes.** The Transcript can be written from any
  process while another window is active. Every such path must switch
  `Display` around its drawing (`TextCollectorController`, notifiers,
  `forkEmergencyEvaluatorAt:`). Missing one draws into the wrong window.
- **Pop-up menus** draw at the cursor into `Display`. In a small window
  they would be clipped. Fix: menus become native (see Decision 4), or a
  menu opens its own borderless host window.
- **Screen-wide code** (`Rectangle fromUser`, `Form fromDisplay:` for
  screen grabs, `FillInTheBlank` centring on the screen) needs the Mac
  screen size and global coordinates from the host.

## Decision 2: Rust Or Swift?

| | Stay with Rust (winit + softbuffer, AppKit through `objc2-app-kit` where needed) | Move the Mac front end to Swift (AppKit), keep the Rust VM behind a C interface | Rewrite everything in Swift |
|---|---|---|---|
| Native windows, traffic lights, move, resize, minimize, zoom, full screen | Yes: winit gives these for every window, and supports many windows | Yes, directly | Yes |
| Native scroll bars (`NSScroller`), menu bar, context menus | Possible through `objc2-app-kit` / `muda`, but more verbose than Swift and partly `unsafe` | Easiest | Easiest |
| Linux and Windows | Would keep working, but no longer a goal | Lost for the front end (VM stays portable) | Lost |
| Existing work | Kept: 81 tests, VM, host crate | VM kept; host crate redone in Swift; a C interface to design and keep in step | All 8,400 lines redone |
| Build | `cargo` only | Xcode or SwiftPM plus `cargo`, two languages | Xcode / SwiftPM |

**Recommendation, now that the project is macOS only:** keep the VM in
Rust in any case (tested, safe, portable, so others can port it). The
front end is a real choice now, because Swift's main drawback (losing
Linux and Windows) is gone:

- **Rust front end** (today's `st80-host`): everything in the Goal except
  truly native scroll bars comes from winit as it is, one winit window per
  Smalltalk window. One language, one build, nothing to redo.
- **Swift front end** over the Rust VM: better if we want many native
  AppKit controls (real `NSScroller`s, menus, text fields), because then
  most of the front end is AppKit calls. Costs a C interface between the
  two, two toolchains, and redoing `st80-host` (cursor, input, clipboard).

The choice is needed only before W3 (the host window service). W1 is
Smalltalk only, and W2 is small in either. Lean: Rust, unless we choose
native scroll bars (S2) or other AppKit controls.

Crates named here exist today (`objc2-app-kit` 0.3.x, `muda` for menus);
check their current versions when we use them.

## Decision 3: Scroll Bars

**Option S1: Smalltalk draws them, inside, always visible.** Change
`ScrollController` (one class, 15 subclasses inherit it): reserve a strip
on the right of each scrolling pane, draw the bar there whenever the pane
is displayed, and drop `savedArea`. Draw it in the Mac style (thin track,
rounded thumb). Mouse wheel and trackpad scrolling become events the VM
passes in.
- For: image-only; works in today's single window too, so you get it
  first.
- Against: Mac-like, not the real `NSScroller` (no overlay fading,
  no system accent colour).

**Option S2: real `NSScroller`s.** The image tells the host each
scrolling pane's rectangle and scroll position; the host places native
scroll bars there and sends scroll events back.
- For: truly native.
- Against: the image must keep the host told of every pane's
  geometry and position; much more code on both sides.

**Recommendation: S1 now.** S2 can come later on top of the host windows if
S1 does not feel right.

## Decision 4: The Screen Menu And Pop-Up Menus

With no grey background, the screen menu needs a new home. Recommendation:
the **Mac menu bar** (a "Smalltalk" menu: Open Workspace, Browser, File
List, Save, Save As, Quit), built with `muda` or `objc2-app-kit`, sending
a menu choice to the image as an event. Pop-up menus (yellow and blue
button) can stay Smalltalk-drawn at first and become native context menus
later; `PopUpMenu`'s three entry points (`startUp:`, `startUp:withHeading:`,
`startUpAndWaitForSelectionAt:`) are the places to change.

## Order Of Work

Each step is its own branch and pull request, and each leaves everything
working.

| Step | What | Where | Image change |
|---|---|---|---|
| W1 | Scroll bars inside the pane, always visible, Mac style; mouse wheel / trackpad scrolling | `ScrollController` and the scrolling views; VM primitive 169 for the wheel (no input event needed) | file-in `HostScrolling.st` |
| W2 | Retina: draw each Smalltalk pixel as 2x2 device pixels (bitmap fonts stay bitmaps) | host | no |
| W3 | Host window service: open/close/title/show a form; per-form changed regions; events tagged with a window number; window events (resized, moved, close, minimize, key window). Switched on by a primitive, so an unchanged image never sees it | VM, host | no |
| W4 | Prototype: one `HostWindow` class showing a test form and echoing events | image | file-in |
| W5 | `StandardSystemView` on host windows: own form, `Display` switching, resize via `window:viewport:`, close and minimize from the traffic lights, key window = active controller | image; VM and host route input (primitive 176) | file-in `HostWindowing.st` |
| W6 | Mac menu bar replaces the screen menu; no grey background | host, image | file-in |
| W7 | Optional: native pop-up menus; native scroll bars (S2) | host, image | file-in |

The old "Step 4: resizable main window" is dropped: once each Smalltalk
window is a Mac window, the one big window no longer matters. Its Retina
part survives as W2.

## How W5 Is Built

`smalltalk/HostWindowing.st` (after `HostWindows.st`), started with
`HostViewWindow start` when it is filed in:

- Each scheduled `StandardSystemView` except the screen gets a
  `DisplayScreen` of its own, the size of the view, with the view moved so
  its top left corner is at 0@0, shown in a host window. New views get one
  as they are scheduled (`ControlManager>>schedulePassive:`), with a
  default size instead of the rubber-band frame (`StandardSystemView>>
  resize`).
- Input: such a window feeds the image's ordinary input words (primitive
  176), in its form's coordinates, instead of window events, so
  controllers, menus and the scroll bars work unchanged. The host passes
  on the mouse of the key window only, and the keys of whichever window
  has them; close requests, resizing and focus still come as window
  events. The display window reports its focus as window 0.
- `Display` names the form of the window whose controller runs: set in
  `ControlManager>>activeController:` and in `searchForActiveController`.
  The real display keeps the grey background and the screen menu.
- The key window decides who runs (this answers the open question about
  `searchForActiveController`): a focus event only sets `Key`. A
  controller whose window is no longer the key window sees the cursor far
  away (`InputSensor>>cursorPoint`) and so gives up control the way it
  would when the cursor leaves its view; `StandardSystemController>>
  isControlActive` and `isControlWanted` ask for the key window. The
  scheduler then starts the key window's controller. A long computation
  in one window therefore finishes before another window takes over, as
  before.
- Close requests and resizes wait in a queue until the scheduler runs
  them, in the user interface process, never under a running controller.
  A resize calls `window:viewport:` and gives the window a new form; a
  close request asks `model changeRequest` (the "contents not saved"
  confirmer) and then `closeAndUnschedule`, which closes the host window.
- Background drawing: the Transcript draws into its own form while
  another window's controller runs (`TextCollectorController>>
  appendEntry`). Other background drawing is not known to exist in the
  Xerox image.
- Snapshots: `snapshotAs:thenQuit:` and `DisplayScreen class>>
  displayExtent:` act on the real display, not a window's form (both
  replace the form they find in `Display`). After a restart,
  `SystemDictionary>>install` reopens a host window for each view.
- The view's own label is not drawn, the title bar shows it; the window
  menu's under, move, frame and collapse do nothing.

## How W6 Is Built

`smalltalk/HostMenuBar.st` (after `HostWindowing.st`), started with
`HostMenuBar start` when it is filed in, and the host's `menubar.rs` and
`dialogs.rs`:

- The host builds the Mac menu bar with `muda` when its event loop
  starts (winit's default menu is turned off): an Image menu, File,
  Smalltalk and Window. The screen menu's commands are numbered as the
  VM's `MenuItem` (1 restore display, 2 file list, 3 browser, 4
  workspace, 5 system transcript, 6 system workspace; 7 save, 8 quit, 9
  save and quit); projects are left out. Hide, the Window menu and full
  screen are the system's own items, and Close Window sends the key
  window's close request.
- Primitive 178 `primMenuBar: aBoolean` asks for the menu bar instead of
  the display window: the host hides the display window and enables the
  items that need the image. It fails where the host has no menu bar
  (anything but macOS), so the grey screen stays. The VM does not keep
  the setting in a snapshot; `SystemDictionary>>install` asks again after
  a restart. The display window opens hidden and is shown half a second
  later unless the image asked for the menu bar by then, so a restart
  does not flash the grey screen.
- A chosen command reaches the frame loop through a channel (waking it
  with the event loop's proxy) and the image as a window event of kind 8
  for window 0, the display window. `HostScreenWindow` hands it to
  `HostMenuBar class>>chosen:`, which puts it in `HostViewWindow`'s
  queue, so it runs in the user interface process with no controller
  running, as the screen menu's commands ran in the screen controller.
- The host handles the Image menu and Quit with native dialogs (NSAlert
  made with `objc2-app-kit`; NSOpenPanel and NSSavePanel from `rfd`), run
  modally on the main thread;
  winit queues the events that come meanwhile. The image only saves: it
  saves under the host setting `ImageName` (primitive 177), which the
  runner sets to the image file's name and Save Image As changes. Save
  Image As accepts only the files directory, where the sources and
  changes files are. Open Image ends this run (after saving, if chosen)
  and starts the program again with the chosen image. Close Image ends
  the run without asking.
- Alerts are sheets on the key Smalltalk window, or windows of their own
  when there is none. They show the st80 icon (`assets/st80.png`), which
  the host also makes the application's icon for the Dock: a program
  outside an application bundle has none, and alerts would show a generic
  one. (They were `rfd`'s at first, which can set neither the icon nor a
  text field.) At the start the
  host brings the last Smalltalk window to the front every quarter second
  until one of them is the key window, for at most three seconds: started
  from a terminal, the application is activated only after its windows
  open, and with the display window hidden nothing else brings them in
  front of the terminal.
- The Edit menu reaches the text being edited as key codes, the way
  Command-C, -X and -V already did (`HostClipboard.st`): the host types
  the code, the image's keyboard map turns it into a character of its own
  and `ParagraphEditor`'s keyboard table into a method (`undoKey:`,
  `deleteKey:`, `selectAllKey:`, `findKey:`, `findNextKey:`). Undo and
  Redo are caught in `processKeyboard`, before `readKeyboard` starts a
  type-in, which would replace the text undo puts back.
- Primitive 179 `primConfirm: aString` asks a yes-or-no question in a
  host alert (`Host::confirm`); `Object>>confirm:` uses it and falls
  back to Smalltalk's `BinaryChoice` where it fails. The System
  Transcript's close button no longer asks.

Known limits after W6: pop-up menus and prompts are drawn inside
the window they belong to, so a big menu in a small window is cut off;
projects are not supported; a window does not remember where it was on
the screen after a restart. W7 fixes the pop-up menus and the prompts.

## How W7 Is Built

Native pop-up menus, in `smalltalk/HostMenuBar.st` and the host's
`popup.rs`. Native scroll bars (option S2) are left out: they were
optional, and the scroll bars of W1 work.

- Primitive 180 `primPopUp: labelString lines: lineArray heading:
  aString` shows a pop-up menu of the host's own (`Host::pop_up_menu`)
  and answers the number of the item chosen, 0 for none. The items are
  `labelString`'s lines; a line follows each item numbered in
  `lineArray`; the heading, if any, is a dimmed first item. It fails
  where the host has no pop-up menus (anything but macOS).
- `PopUpMenu>>startUp:` and `startUp:withHeading:` try the host's menu
  first and draw Smalltalk's own where the primitive fails. All of the
  image's menus come through these two, the yellow- and blue-button
  menus, `ActionMenu`s and the screen menu among them.
- The host builds the menu with `muda` and shows it as an NSMenu at the
  mouse on the key Smalltalk window (the window alerts appear on).
  Showing it waits until the user chooses or dismisses it; the choice
  comes through `muda`'s menu event handler, which the menu bar sets and
  which hands pop-up items, told apart by their ids, to the menu showing.
  This is the one place `st80-host` uses `unsafe`: `muda` takes the
  window's NSView as a raw pointer.
- The menu takes the mouse button's release, so the window never reports
  it. The VM reports the release of all three buttons to the image after
  the menu, and the frame loop forgets the buttons it had seen pressed;
  otherwise the controller would see the button still down and open the
  menu again.
- A host window has no blue-button menu (`StandardSystemController>>
  blueButtonActivity` waits for the button to go up): under, move,
  frame and collapse did nothing there since W5, and close is the
  window's close button.
- Prompts follow the menus out of the window: primitive 181
  `primRequest: aString initialAnswer: anotherString` asks in a host
  alert with a text field (`Host::request`), and `FillInTheBlank
  class>>request:displayAt:centered:action:initialAnswer:useCRController:`,
  which all of `FillInTheBlank`'s requests reach, uses it before drawing
  its own: an NSAlert with an NSTextField as its accessory view, shown
  as a sheet like the other alerts (`dialogs.rs`, with `objc2-app-kit`,
  already in the build through `muda` and `rfd`). Cancel answers an empty
  string.
- A question is asked on the window it is about: before `confirm:` or a
  prompt, `HostMenuBar` names the host window whose form is `Display`
  (the window being worked in) with primitive 182, and the host shows
  the sheet on that window, brought to the front (in a tab group, its tab
  selected).
- Close Window and the red close button on a tab group send every tab a
  close request, and on the Mac they come spread over a short while,
  some while an earlier tab's question is showing. `HostMenuBar` gathers
  them (`closeRequested:`) until none has come for 0.3 seconds, then
  asks each window, the key window first, whether it may close
  (`HostViewWindow>>mayClose`, which asks the user only when its contents
  changed) and closes all of them, or none after a No. Requests that come within a second of a No
  are ignored, as the rest of the same tab group.

## Open Questions

- What the Xerox `InputState` does with input word types above 5 (W3).
  Plan: the VM sends new types only after the image asks for them.
  (Not needed: W3 uses its own event queue, W5 the existing input words.)
- Rust or Swift front end (Decision 2): settled, Rust.
