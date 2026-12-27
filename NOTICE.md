# Notice: Xerox Smalltalk-80 material

st80 is licensed under the BSD 2-Clause License (see `LICENSE`). That licence
covers our own work only. It does not cover the Xerox source text described
here, and we cannot grant rights to it.

The methods below replace methods of the same name in the Xerox Smalltalk-80
Version 2 image. Most are changed versions that keep some or nearly all of the
original source text and comments. The source files of that image carry this
notice:

> Copyright (c) 1983 Xerox Corp. All rights reserved.

We found no licence that covers them. The Xerox image, sources and changes
files themselves are not in this repository or in its releases.

The list comes from comparing `smalltalk/*.st` with the image's own
`Smalltalk-80.sources`.

## smalltalk/HostClipboard.st

- `InputState>>install`
- `ParagraphEditor>>copySelection`
- `ParagraphEditor>>cut`
- `ParagraphEditor>>paste`
- `ParagraphEditor>>paste:`

## smalltalk/HostFonts.st

- `SystemDictionary>>install`
- `SystemDictionary>>snapshotAs:thenQuit:`

## smalltalk/HostMenuBar.st

- `FillInTheBlank class>>request:displayAt:centered:action:initialAnswer:useCRController:`
- `Object>>confirm:`
- `ParagraphEditor>>processKeyboard`
- `PopUpMenu>>startUp:`
- `PopUpMenu>>startUp:withHeading:`
- `SystemDictionary>>install`

## smalltalk/HostScrolling.st

- `ListView>>displayView`
- `ParagraphEditor>>scrollBy:`
- `ScrollController>>controlInitialize`
- `ScrollController>>controlTerminate`
- `ScrollController>>initialize`
- `ScrollController>>isControlWanted`
- `ScrollController>>markerContainsCursor`
- `ScrollController>>markerRegion:`
- `ScrollController>>moveMarker:`
- `ScrollController>>scroll`
- `ScrollController>>scrollBarContainsCursor`
- `SelectionInListView>>displayView`
- `StringHolderView>>displayView`
- `TextView>>displayView`
- `View>>computeInsetDisplayBox`

## smalltalk/HostTime.st

- `Time class>>currentTimeFromConstants:`

## smalltalk/HostVM.st

- `SystemDictionary>>install`

## smalltalk/HostWindowing.st

- `ControlManager>>activeController:`
- `ControlManager>>restore`
- `ControlManager>>schedulePassive:`
- `ControlManager>>scheduled:from:`
- `ControlManager>>searchForActiveController`
- `ControlManager>>unschedule:`
- `DisplayScreen class>>boundingBox`
- `DisplayScreen class>>displayExtent:`
- `InputSensor>>cursorPoint`
- `ScreenController>>isControlWanted`
- `StandardSystemController>>collapse`
- `StandardSystemController>>expand`
- `StandardSystemController>>isControlActive`
- `StandardSystemController>>move`
- `StandardSystemController>>under`
- `StandardSystemView>>displayView`
- `StandardSystemView>>erase`
- `StandardSystemView>>label:`
- `StandardSystemView>>resize`
- `StandardSystemView>>reverseLabel`
- `SystemDictionary>>install`
- `SystemDictionary>>snapshotAs:thenQuit:`
- `TextCollectorController>>appendEntry`

In `HostTime.st`, `currentTimeFromConstants:` is the original
`Time class>>currentTime:` almost unchanged.

## Other excerpts

- `docs/design/native-windows.md` quotes a few lines of Xerox source comments.
- The function `blue_book` in the tests of `crates/st80-vm/src/bitblt.rs` is a
  port to Rust of the BitBlt simulation printed in the Blue Book (Adele
  Goldberg and David Robson, *Smalltalk-80: The Language and its
  Implementation*).
