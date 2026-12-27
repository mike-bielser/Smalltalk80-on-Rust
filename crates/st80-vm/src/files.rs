//! Host files for the image, confined to one directory (primitives 150-161).
//!
//! The Xerox image reaches files through an abstract framework (`File`,
//! `FilePage`, `FileDirectory` in `Smalltalk-80.sources`) with the Alto file
//! system as its one concrete example (`AltoFile`, primitive 128, which drives
//! Alto disk hardware). This VM does not emulate the Alto disk. Instead the
//! image gets a second concrete example written in Smalltalk
//! (`smalltalk/HostFiles.st`: `HostFileDirectory`, `HostFile`,
//! `HostFilePage`) on top of the small set of primitives here.
//!
//! Security: every name the image passes is checked by `check_name`: 1 to
//! 100 characters from a fixed set, no path separators, not starting with a
//! dot. A name always means a regular file directly inside the root
//! directory the host chose; symbolic links and anything that is not a
//! regular file are refused. (The symlink check and the open are separate
//! steps, so a process on the host that swaps a file for a link in between
//! could still redirect one open. That needs write access to the root
//! directory on the host already.) Open handles are limited to `MAX_OPEN`.
//!
//! Primitive numbers 150-161 are not used by any method in the Xerox V2
//! image (checked by scanning its method headers).

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Most files the image may have open at once.
pub const MAX_OPEN: usize = 32;
/// Longest file name accepted, in bytes.
pub const MAX_NAME: usize = 100;
/// Largest file the image may write, in bytes.
pub const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// Whether `name` may be used as a file name: 1 to `MAX_NAME` characters
/// from `A-Z a-z 0-9 . - _ + $`, not starting with a dot.
pub fn check_name(name: &[u8]) -> Option<&str> {
    if name.is_empty() || name.len() > MAX_NAME || name[0] == b'.' {
        return None;
    }
    if !name
        .iter()
        .all(|&c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_' | b'+' | b'$'))
    {
        return None;
    }
    std::str::from_utf8(name).ok()
}

struct OpenFile {
    file: File,
    writable: bool,
}

/// The files of one root directory, and the image's open handles on them.
pub struct HostFiles {
    root: PathBuf,
    open: Vec<Option<OpenFile>>,
    /// Added to every handle. It differs from run to run (taken from the
    /// clock), so that a handle saved in a snapshot by mistake is unlikely
    /// to name a file opened in a later run.
    base: u16,
}

/// Number of distinct handle bases; `BASES * MAX_OPEN` stays a SmallInteger.
const BASES: u32 = 500;

impl HostFiles {
    /// Gives the image access to the regular files directly inside `root`.
    pub fn new(root: impl AsRef<Path>) -> io::Result<Self> {
        let root = fs::canonicalize(root)?;
        if !fs::metadata(&root)?.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a directory",
            ));
        }
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        Ok(HostFiles {
            root,
            open: Vec::new(),
            base: ((nanos / 1000 % BASES) as usize * MAX_OPEN) as u16,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The path of `name` inside the root, if the name is allowed.
    fn path(&self, name: &[u8]) -> Option<PathBuf> {
        check_name(name).map(|n| self.root.join(n))
    }

    /// The path of an existing regular file (not a link) called `name`.
    fn existing(&self, name: &[u8]) -> Option<PathBuf> {
        let path = self.path(name)?;
        let meta = fs::symlink_metadata(&path).ok()?;
        meta.file_type().is_file().then_some(path)
    }

    pub fn exists(&self, name: &[u8]) -> bool {
        self.existing(name).is_some()
    }

    /// Creates an empty file. Fails if the name is taken.
    pub fn create(&self, name: &[u8]) -> bool {
        let Some(path) = self.path(name) else {
            return false;
        };
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .is_ok()
    }

    pub fn delete(&mut self, name: &[u8]) -> bool {
        match self.existing(name) {
            Some(path) => fs::remove_file(path).is_ok(),
            None => false,
        }
    }

    /// Renames a file. Fails if the new name is taken.
    pub fn rename(&mut self, old: &[u8], new: &[u8]) -> bool {
        let (Some(from), Some(to)) = (self.existing(old), self.path(new)) else {
            return false;
        };
        if fs::symlink_metadata(&to).is_ok() {
            return false;
        }
        fs::rename(from, to).is_ok()
    }

    /// The names of the regular files in the root that the image may use, sorted.
    pub fn names(&self) -> Vec<String> {
        let Ok(dir) = fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let mut names: Vec<String> = dir
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| check_name(n.as_bytes()).is_some())
            .collect();
        names.sort();
        names
    }

    /// Opens an existing file, for reading and writing if the host allows,
    /// else read-only. Answers a handle, a positive SmallInteger.
    pub fn open(&mut self, name: &[u8]) -> Option<u16> {
        let path = self.existing(name)?;
        let (file, writable) = match OpenOptions::new().read(true).write(true).open(&path) {
            Ok(f) => (f, true),
            Err(_) => (OpenOptions::new().read(true).open(&path).ok()?, false),
        };
        let slot = match self.open.iter().position(Option::is_none) {
            Some(i) => i,
            None if self.open.len() < MAX_OPEN => {
                self.open.push(None);
                self.open.len() - 1
            }
            None => return None,
        };
        self.open[slot] = Some(OpenFile { file, writable });
        Some(self.base + slot as u16 + 1)
    }

    fn slot(&self, handle: u16) -> Option<usize> {
        let i = handle.checked_sub(self.base + 1)? as usize;
        (i < MAX_OPEN).then_some(i)
    }

    fn handle(&mut self, handle: u16) -> Option<&mut OpenFile> {
        let i = self.slot(handle)?;
        self.open.get_mut(i)?.as_mut()
    }

    pub fn close(&mut self, handle: u16) -> bool {
        let Some(i) = self.slot(handle) else {
            return false;
        };
        match self.open.get_mut(i) {
            Some(slot @ Some(_)) => {
                *slot = None;
                true
            }
            _ => false,
        }
    }

    pub fn size(&mut self, handle: u16) -> Option<u64> {
        Some(self.handle(handle)?.file.metadata().ok()?.len())
    }

    /// Reads into `buf` from byte `offset`, as much as the file holds up to
    /// the buffer's length. Answers the number of bytes read.
    pub fn read_at(&mut self, handle: u16, offset: u64, buf: &mut [u8]) -> Option<usize> {
        let f = &mut self.handle(handle)?.file;
        f.seek(SeekFrom::Start(offset)).ok()?;
        let mut done = 0;
        while done < buf.len() {
            match f.read(&mut buf[done..]) {
                Ok(0) => break,
                Ok(n) => done += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return None,
            }
        }
        Some(done)
    }

    pub fn write_at(&mut self, handle: u16, offset: u64, data: &[u8]) -> bool {
        if offset.saturating_add(data.len() as u64) > MAX_FILE_BYTES {
            return false;
        }
        let Some(OpenFile { file, writable }) = self.handle(handle) else {
            return false;
        };
        *writable && file.seek(SeekFrom::Start(offset)).is_ok() && file.write_all(data).is_ok()
    }

    pub fn truncate(&mut self, handle: u16, size: u64) -> bool {
        if size > MAX_FILE_BYTES {
            return false;
        }
        match self.handle(handle) {
            Some(OpenFile { file, writable }) => *writable && file.set_len(size).is_ok(),
            None => false,
        }
    }

    /// Writes `bytes` as file `name`, replacing it, through a temporary file
    /// so that a failed write leaves the old file intact.
    pub fn replace(&self, name: &[u8], bytes: &[u8]) -> io::Result<()> {
        let bad = || io::Error::new(io::ErrorKind::InvalidInput, "bad file name");
        let path = self.path(name).ok_or_else(bad)?;
        if let Ok(meta) = fs::symlink_metadata(&path) {
            if !meta.file_type().is_file() {
                return Err(bad());
            }
        }
        let mut tmp = path.clone().into_os_string();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        let mut f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, &path)
    }
}

// --- Primitives ---------------------------------------------------------------

use crate::interpreter::{Interpreter, VmResult};
use crate::memory::Body;
use crate::oop::{self, idx, int_oop, is_int, Oop};

/// Default name of the snapshot file, until the image names one with
/// primitive 161 (`HostFile>>beSnapshotFile`).
pub const DEFAULT_SNAPSHOT_NAME: &[u8] = b"snapshot.im";

impl Interpreter {
    /// Gives the image access to the files in one directory. Without this,
    /// the file primitives and snapshot fail.
    pub fn set_files(&mut self, files: HostFiles) {
        self.files = Some(files);
    }

    pub fn files(&self) -> Option<&HostFiles> {
        self.files.as_ref()
    }

    /// The name the next snapshot is written under, inside the files directory.
    pub fn snapshot_name(&self) -> &[u8] {
        &self.snapshot_name
    }

    /// The bytes of a String, Symbol or ByteArray on the stack.
    fn bytes_at(&self, offset: usize) -> VmResult<Option<Vec<u8>>> {
        let v = self.stack_value(offset)?;
        if is_int(v) {
            return Ok(None);
        }
        Ok(match &self.mem.get(v)?.body {
            Body::Bytes(b) => Some(b.clone()),
            _ => None,
        })
    }

    fn u16_at(&self, offset: usize) -> VmResult<Option<u16>> {
        self.positive_16bit_value(self.stack_value(offset)?)
    }

    /// A SmallInteger or a LargePositiveInteger for `value`, as the image's
    /// `LargePositiveInteger` stores it (bytes low-order first, no leading zero
    /// bytes).
    pub(crate) fn positive_32bit_for(&mut self, value: u32, live: &[Oop]) -> VmResult<Oop> {
        if let Some(v) = int_oop(value as i32).filter(|_| value <= oop::MAX_INT as u32) {
            return Ok(v);
        }
        let mut bytes = value.to_le_bytes().to_vec();
        while bytes.len() > 1 && bytes.last() == Some(&0) {
            bytes.pop();
        }
        self.allocate(oop::CLASS_LARGE_POSITIVE_INTEGER, Body::Bytes(bytes), live)
    }

    fn boolean(b: bool) -> Oop {
        if b {
            oop::TRUE
        } else {
            oop::FALSE
        }
    }

    /// Primitives 150-161. The receiver is ignored; arguments are checked
    /// before anything happens, and a bad argument or a host failure makes
    /// the primitive fail, so the image's Smalltalk code reports the error.
    pub(crate) fn primitive_files(&mut self, index: usize) -> VmResult<bool> {
        if self.files.is_none() {
            return Ok(false);
        }
        match index {
            150 => {
                // primExists: name
                let Some(name) = self.bytes_at(0)? else {
                    return Ok(false);
                };
                let r = self.files.as_ref().is_some_and(|f| f.exists(&name));
                self.finish(2, Self::boolean(r))
            }
            151 | 152 => {
                // primCreate: name, primDelete: name
                let Some(name) = self.bytes_at(0)? else {
                    return Ok(false);
                };
                let files = self.files.as_mut().expect("checked");
                let ok = if index == 151 {
                    files.create(&name)
                } else {
                    files.delete(&name)
                };
                if !ok {
                    return Ok(false);
                }
                self.pop_n(1)?;
                Ok(true)
            }
            153 => {
                // primRename: old to: new
                let (Some(old), Some(new)) = (self.bytes_at(1)?, self.bytes_at(0)?) else {
                    return Ok(false);
                };
                if !self.files.as_mut().expect("checked").rename(&old, &new) {
                    return Ok(false);
                }
                self.pop_n(2)?;
                Ok(true)
            }
            154 => {
                // primNames: an Array of Strings
                let names = self.files.as_ref().expect("checked").names();
                let mut strings = Vec::with_capacity(names.len());
                for n in names {
                    let s =
                        self.allocate(oop::CLASS_STRING, Body::Bytes(n.into_bytes()), &strings)?;
                    strings.push(s);
                }
                let array = self.allocate(oop::CLASS_ARRAY, Body::Pointers(strings), &[])?;
                self.finish(1, array)
            }
            155 => {
                // primOpen: name
                let Some(name) = self.bytes_at(0)? else {
                    return Ok(false);
                };
                let Some(h) = self.files.as_mut().expect("checked").open(&name) else {
                    return Ok(false);
                };
                self.finish(2, int_oop(h as i32).expect("handles are small"))
            }
            156 => {
                // primClose: handle
                let Some(h) = self.u16_at(0)? else {
                    return Ok(false);
                };
                if !self.files.as_mut().expect("checked").close(h) {
                    return Ok(false);
                }
                self.pop_n(1)?;
                Ok(true)
            }
            157 => {
                // primSize: handle
                let Some(h) = self.u16_at(0)? else {
                    return Ok(false);
                };
                let Some(size) = self.files.as_mut().expect("checked").size(h) else {
                    return Ok(false);
                };
                let Ok(size) = u32::try_from(size) else {
                    return Ok(false);
                };
                let v = self.positive_32bit_for(size, &[])?;
                self.finish(2, v)
            }
            158 => {
                // primRead: handle page: n pageSize: s into: buffer
                let (Some(h), Some(page), Some(page_size)) =
                    (self.u16_at(3)?, self.u16_at(2)?, self.u16_at(1)?)
                else {
                    return Ok(false);
                };
                let buffer = self.stack_value(0)?;
                if page == 0 || is_int(buffer) {
                    return Ok(false);
                }
                let mut data = match &mut self.mem.get_mut(buffer)?.body {
                    Body::Bytes(b) if b.len() >= page_size as usize => std::mem::take(b),
                    _ => return Ok(false),
                };
                let offset = (page as u64 - 1) * page_size as u64;
                let n = self.files.as_mut().expect("checked").read_at(
                    h,
                    offset,
                    &mut data[..page_size as usize],
                );
                if let Body::Bytes(b) = &mut self.mem.get_mut(buffer)?.body {
                    *b = data;
                }
                let Some(n) = n else {
                    return Ok(false);
                };
                self.finish(5, int_oop(n as i32).expect("n <= page size"))
            }
            159 => {
                // primWrite: handle page: n pageSize: s from: buffer count: c
                let (Some(h), Some(page), Some(page_size), Some(count)) = (
                    self.u16_at(4)?,
                    self.u16_at(3)?,
                    self.u16_at(2)?,
                    self.u16_at(0)?,
                ) else {
                    return Ok(false);
                };
                let Some(data) = self.bytes_at(1)? else {
                    return Ok(false);
                };
                if page == 0 || count > page_size || count as usize > data.len() {
                    return Ok(false);
                }
                let offset = (page as u64 - 1) * page_size as u64;
                let files = self.files.as_mut().expect("checked");
                if !files.write_at(h, offset, &data[..count as usize]) {
                    return Ok(false);
                }
                self.pop_n(5)?;
                Ok(true)
            }
            160 => {
                // primTruncate: handle page: n pageSize: s size: c
                let (Some(h), Some(page), Some(page_size), Some(count)) = (
                    self.u16_at(3)?,
                    self.u16_at(2)?,
                    self.u16_at(1)?,
                    self.u16_at(0)?,
                ) else {
                    return Ok(false);
                };
                if page == 0 || count > page_size {
                    return Ok(false);
                }
                let size = (page as u64 - 1) * page_size as u64 + count as u64;
                if !self.files.as_mut().expect("checked").truncate(h, size) {
                    return Ok(false);
                }
                self.pop_n(4)?;
                Ok(true)
            }
            161 => {
                // primSnapshotName: name
                let Some(name) = self.bytes_at(0)? else {
                    return Ok(false);
                };
                if check_name(&name).is_none() {
                    return Ok(false);
                }
                self.snapshot_name = name;
                self.pop_n(1)?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// Primitive 97, `SystemDictionary>>snapshotPrimitive`: writes the object
    /// memory as an image file in the files directory.
    ///
    /// The image (`SystemDictionary>>snapshotAs:thenQuit:`) tells the two
    /// returns apart with `self snapshotPrimitive isNil`: true right after
    /// writing, false when the saved image is resumed. So the image is saved
    /// with the receiver still on the stack (it becomes the answer when the
    /// saved image resumes), and the running image gets nil.
    pub(crate) fn prim_snapshot(&mut self) -> VmResult<bool> {
        if self.files.is_none() || self.new_process_waiting {
            return Ok(false);
        }
        let context = self.escape_active()?;
        self.store_context_registers()?;
        let process = self.active_process()?;
        self.mem
            .store_pointer(process, idx::SUSPENDED_CONTEXT, context)?;
        self.collect_garbage(&[])?;
        let bytes = match crate::image::save(&self.mem) {
            Ok(b) => b,
            Err(_) => return Ok(false),
        };
        let files = self.files.as_ref().expect("checked");
        if files.replace(&self.snapshot_name, &bytes).is_err() {
            return Ok(false);
        }
        self.finish(1, oop::NIL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("st80-files-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn names_are_confined_to_the_root() {
        for bad in [
            &b""[..],
            b"..",
            b".hidden",
            b"a/b",
            b"../x",
            b"a\\b",
            b"a b",
            b"x\0",
            &[b'a'; 101][..],
        ] {
            assert!(check_name(bad).is_none(), "{bad:?}");
        }
        for good in [
            &b"Smalltalk-80.sources"[..],
            b"snapshot.im",
            b"a$",
            b"x_1+2",
        ] {
            assert!(check_name(good).is_some());
        }
    }

    #[test]
    fn create_write_read_truncate_rename_delete() {
        let dir = scratch("rw");
        let mut h = HostFiles::new(&dir).unwrap();
        assert!(h.create(b"a.st"));
        assert!(!h.create(b"a.st"), "create does not overwrite");
        let f = h.open(b"a.st").unwrap();
        assert!(h.write_at(f, 510, b"hello"));
        assert_eq!(h.size(f), Some(515));
        let mut buf = [0u8; 8];
        assert_eq!(h.read_at(f, 512, &mut buf), Some(3));
        assert_eq!(&buf[..3], b"llo");
        assert!(h.truncate(f, 511));
        assert_eq!(h.size(f), Some(511));
        assert!(h.close(f));
        assert!(!h.close(f));
        assert!(!h.close(0) && !h.close(u16::MAX));
        assert!(h.rename(b"a.st", b"b.st"));
        assert_eq!(h.names(), vec!["b.st".to_string()]);
        assert!(h.delete(b"b.st"));
        assert!(h.names().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_refused() {
        let dir = scratch("link");
        let outside = scratch("outside");
        fs::write(outside.join("secret"), b"x").unwrap();
        std::os::unix::fs::symlink(outside.join("secret"), dir.join("link")).unwrap();
        let mut h = HostFiles::new(&dir).unwrap();
        assert!(!h.exists(b"link"));
        assert!(h.open(b"link").is_none());
        assert!(h.replace(b"link", b"y").is_err());
        assert!(h.names().is_empty());
        assert_eq!(fs::read(outside.join("secret")).unwrap(), b"x");
        fs::remove_dir_all(dir).unwrap();
        fs::remove_dir_all(outside).unwrap();
    }

    #[test]
    fn handles_are_limited() {
        let dir = scratch("limit");
        let mut h = HostFiles::new(&dir).unwrap();
        assert!(h.create(b"f"));
        let handles: Vec<_> = (0..MAX_OPEN).map(|_| h.open(b"f").unwrap()).collect();
        assert!(h.open(b"f").is_none());
        assert!(h.close(handles[3]));
        assert_eq!(h.open(b"f"), Some(handles[3]));
        fs::remove_dir_all(dir).unwrap();
    }
}
