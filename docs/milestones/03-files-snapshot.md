# Milestone 3: Files, Snapshot And Idle

Finished 11 December 2026. Part of version 0.3.0.

## What It Delivered

- **Host files** for the image (`crates/st80-vm/src/files.rs`, primitives
  150-161) and a file system written in Smalltalk on top of them
  (`smalltalk/HostFiles.st`: `HostFileDirectory`, `HostFile`,
  `HostFilePage`). Browsers show the original source and comments from
  `Smalltalk-80.sources`, and `fileIn` and writing files work.
- **Snapshot** (primitive 97): saves the whole image; a saved image resumes
  where it was saved, redraws its desktop and reopens its sources and
  changes files.
- **`--file-in FILE.st`** (`crates/st80-vm/src/filein.rs`): hands
  chunk-format Smalltalk source to the running image.
- **Idle detection**: an idle desktop went from 100% of a core to about 7%
  (measured under a virtual X server on Linux; approximate).

## Design Choices

- **A second file system in Smalltalk instead of an Alto disk.** The image's
  file classes are an abstract framework (`File`, `FilePage`,
  `FileDirectory`) whose one concrete example is the Alto file system
  (`AltoFile`, which drives Alto disk hardware through the Xerox-specific
  primitive 128). Emulating that disk would put a lot of Xerox hardware
  into the VM. Instead the image gets a second concrete file system written
  in Smalltalk, and the VM only adds twelve small primitives: exists,
  create, delete, rename, list, open, close, size, read page, write page,
  truncate and name the snapshot file. No method in the Xerox image uses
  these numbers. This keeps to the project's rule that everything above the
  VM is Smalltalk.
- **A sandbox.** The image sees only the regular files directly inside one
  directory: `--files DIR` (default: the image's directory), or none with
  `--no-files`. Every name is checked (1 to 100 characters from
  `A-Z a-z 0-9 . - _ + $`, no path separators, no leading dot). Symbolic
  links and anything that is not a regular file are refused, at most 32
  files can be open, and writes past 64 MB are refused.
- **Safe snapshots.** The snapshot runs a garbage collection, then writes
  the object memory in the same interchange format the loader reads
  (`image::save`), through a temporary file and a rename, so a failed write
  keeps the old file. The file name is the one the image gives with
  `beSnapshotFile` (`snapshot.im` by default). The primitive's answer
  convention (`snapshotPrimitive isNil` after resuming) is taken from the
  image's `SystemDictionary>>snapshotAs:thenQuit:`.
- **File-in without a compiler in the VM.** The VM cannot compile Smalltalk;
  the image's compiler does. `--file-in` builds one small CompiledMethod
  that runs `(ReadWriteStream with: '...') reset; fileIn` in a new process,
  so the image files the source in itself. Line feeds are converted to the
  carriage returns the image uses.
- **Idle detection from the outside.** The image has no idle process: its
  user interface polls the mouse in a loop. The VM counts the image as idle
  after 64 mouse polls in a row with no input and nothing drawn
  (`Interpreter::is_idle`); the window then stops running Smalltalk for the
  rest of the frame and redraws only when something changed. A computation
  does not poll the mouse, so it still runs at full speed.

## How It Was Verified

- Unit tests in `files.rs` and `image.rs`: names confined to the root,
  create, write, read, truncate, rename and delete, symlink refusal, the
  open-file limit, and a save and load round trip.
- `tests/xerox_files.rs` runs the real image: it reads a method's source
  and comment from `Smalltalk-80.sources`, writes a file, lists the
  directory, saves a snapshot, resumes it and reads sources again, and
  checks that a name with a path in it is refused.

With the tape files (and `Smalltalk-80.sources`) in place:

    ST80_IMAGE_DIR=/path/to/tape cargo test --release --test xerox_files

To set an image up with host files and save it, see "Using Files With The
Xerox Image" in the README:

    cargo run --release -p st80 -- path/to/VirtualImage --file-in smalltalk/HostFiles.st
    cargo run --release -p st80 -- path/to/snapshot.im

## Known Limits

- The symlink check and the open are two steps, so another program on the
  host that can already write to the files directory could swap a file for
  a link between them.
- `HostFiles.st` is filed in before the sources file is open, so its own
  source is not in the changes file and browsers show those classes
  decompiled. Filing it in again from inside the image fixes that, but the
  file must then use carriage returns as line ends. (Later: filing it in
  twice in one run with `--file-in` also works, and since 18 December
  2026 a second file-in keeps the image's own changes file; see the
  README.)
- Lines in the System Workspace that mention `AltoFileDirectory` still do;
  type `HostFileDirectory` there instead.
- The idle measurement was made under a virtual X server, not on macOS.

## Later Changes To This Code

- Snapshots keep working with method frames on: frames are made heap
  contexts before the snapshot writes memory.
- `smalltalk/HostTime.st` and `smalltalk/HostVM.st` are filed in with the
  same `--file-in` mechanism.
- Input is collected every 2 ms while the window waits, so it reaches the
  image within a few milliseconds.
