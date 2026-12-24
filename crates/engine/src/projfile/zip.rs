//! Zip archives as the project file uses them: reading entries (stored or deflated, Zip64 or
//! not) and writing stored ones, folders included. No encryption or multi-part archives.
//!
//! An archive is read from bytes in memory or from a file a piece at a time (only its list and
//! the entries asked for are read, so a large project file never sits in memory whole); the
//! memory for each piece read from a file is asked for first (see [`crate::memory`]).

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::Mutex;

/// An archive: its entries by name.
pub struct ZipReader<'a> {
    bytes: Bytes<'a>,
    entries: Vec<Entry>,
    /// Where each name's (first) entry is.
    by_name: HashMap<String, usize>,
    /// What its list comes to (see [`ZipReader::known_by`]).
    list: u64,
}

/// A file an archive is read from a piece at a time.
pub struct ZipFile {
    file: Mutex<std::fs::File>,
    len: u64,
}

impl ZipFile {
    pub fn open(path: &std::path::Path) -> std::io::Result<ZipFile> {
        let file = std::fs::File::open(path)?;
        let len = file.metadata()?.len();
        Ok(ZipFile { file: Mutex::new(file), len })
    }

    /// The file's length in bytes.
    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// `len` bytes from `at`; none past the end, when reading fails, or when the system refuses
    /// the memory.
    fn read(&self, at: u64, len: usize) -> Option<Vec<u8>> {
        if at.checked_add(u64::try_from(len).ok()?)? > self.len {
            return None;
        }
        let mut out = crate::memory::zeroed(len)?;
        let mut file = self.file.lock().ok()?;
        file.seek(SeekFrom::Start(at)).ok()?;
        file.read_exact(&mut out).ok()?;
        Some(out)
    }
}

/// Where an archive's bytes are.
#[derive(Clone, Copy)]
enum Bytes<'a> {
    Memory(&'a [u8]),
    File(&'a ZipFile),
}

impl Bytes<'_> {
    fn len(&self) -> u64 {
        match self {
            Bytes::Memory(b) => b.len() as u64,
            Bytes::File(f) => f.len,
        }
    }

    /// `len` bytes from `at`, if there are that many.
    fn at(&self, at: u64, len: usize) -> Option<Cow<'_, [u8]>> {
        match self {
            Bytes::Memory(b) => {
                let at = usize::try_from(at).ok()?;
                b.get(at..at.checked_add(len)?).map(Cow::Borrowed)
            }
            Bytes::File(f) => f.read(at, len).map(Cow::Owned),
        }
    }
}

#[derive(Clone)]
struct Entry {
    name: String,
    method: u16,
    flags: u16,
    compressed: u64,
    size: u64,
    crc: u32,
    local: u64,
    /// The external attributes: a Unix mode in the top half, DOS bits in the bottom.
    attributes: u32,
}

/// What an archive's list says of an entry, before it is read.
#[derive(Clone, Copy, Debug)]
pub struct EntryFacts<'a> {
    pub name: &'a str,
    pub size: u64,
    pub compressed: u64,
    pub encrypted: bool,
    /// A plain file, by its attributes: not a link, a folder or a device.
    pub plain: bool,
}

/// The largest entry read: anything claiming more is refused.
pub const MAX_ENTRY: u64 = 1 << 30;

/// Field values that say "the real one is in the Zip64 extra field".
const FULL16: u16 = 0xFFFF;
const FULL32: u32 = 0xFFFF_FFFF;

impl<'a> ZipReader<'a> {
    /// The archive in `bytes`, if it is one.
    pub fn new(bytes: &'a [u8]) -> Option<ZipReader<'a>> {
        ZipReader::of(Bytes::Memory(bytes))
    }

    /// The archive in `file`, if it is one: its list read now, each entry when it is asked for.
    pub fn in_file(file: &'a ZipFile) -> Option<ZipReader<'a>> {
        ZipReader::of(Bytes::File(file))
    }

    fn of(bytes: Bytes<'a>) -> Option<ZipReader<'a>> {
        let len = bytes.len();
        // the end record and, before it, a Zip64 locator
        let from = len.saturating_sub(TAIL as u64 + LOCATOR as u64);
        let tail = bytes.at(from, usize::try_from(len - from).ok()?)?;
        let skip = tail.len().saturating_sub(TAIL);
        let in_tail = end_record(tail.get(skip..)?)? + skip;
        let (count, at) = match zip64_end(&bytes, &tail, from, in_tail) {
            Some(found) => found,
            None => (u64::from(u16le(&tail, in_tail + 10)?), u64::from(u32le(&tail, in_tail + 16)?)),
        };
        // the list: from its start up to the end records
        let end = from + in_tail as u64;
        let listed = bytes.at(at, usize::try_from(end.checked_sub(at)?).ok()?)?;
        let entries = central_entries(&listed, 0, count)?;
        let list = sum_of(&listed);
        let mut by_name = HashMap::with_capacity(entries.len());
        for (i, e) in entries.iter().enumerate() {
            by_name.entry(e.name.clone()).or_insert(i);
        }
        Some(ZipReader { bytes, entries, by_name, list })
    }

    /// What tells this archive from any other that was ever in its place: its length, and a sum of
    /// its list, which says every entry's name, size, check, place and time.
    pub fn known_by(&self) -> (u64, u64) {
        (self.bytes.len(), self.list)
    }

    /// The check of entry `name`'s contents, as the list says it.
    pub fn check_of(&self, name: &str) -> Option<u32> {
        self.entry(name).map(|e| e.crc)
    }

    /// Whether reading an entry asks the file for it (rather than memory holding it already).
    pub fn reads_a_file(&self) -> bool {
        matches!(self.bytes, Bytes::File(_))
    }

    fn entry(&self, name: &str) -> Option<&Entry> {
        self.by_name.get(name).and_then(|&i| self.entries.get(i))
    }

    /// Every entry's name, folders included, in the archive's order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.name.as_str())
    }

    /// What the list says of each entry, in the archive's order.
    pub fn facts(&self) -> impl Iterator<Item = EntryFacts<'_>> {
        self.entries.iter().map(|e| {
            // the kind of file in a Unix mode, and a DOS folder's bit
            let kind = (e.attributes >> 16) & 0o170_000;
            let plain = (kind == 0 || kind == 0o100_000) && e.attributes & 0x10 == 0 && !e.name.ends_with('/');
            EntryFacts { name: &e.name, size: e.size, compressed: e.compressed, encrypted: e.flags & 1 != 0, plain }
        })
    }

    /// Whether each entry's own header names what the list says it does: two readers of an
    /// archive that doesn't would see different files.
    pub fn names_agree(&self) -> bool {
        self.entries.iter().all(|e| {
            let named = || {
                let head = self.bytes.at(e.local, 30)?;
                (u32le(&head, 0)? == 0x0403_4B50).then_some(())?;
                let len = usize::from(u16le(&head, 26)?);
                self.bytes.at(e.local.checked_add(30)?, len).map(|n| n.into_owned())
            };
            named().is_some_and(|n| String::from_utf8_lossy(&n) == e.name)
        })
    }

    /// The size entry `name` says it has once read (`read` gives no more).
    pub fn size(&self, name: &str) -> Option<u64> {
        self.entry(name).map(|e| e.size)
    }

    /// The contents of entry `name`; `None` if it is missing, damaged, encrypted or of a kind not
    /// read.
    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        let e = self.entry(name)?;
        let start = self.contents_at(e)?;
        let (compressed, size) = (usize::try_from(e.compressed).ok()?, usize::try_from(e.size).ok()?);
        let raw = self.bytes.at(start, compressed)?;
        let data = match (e.method, raw) {
            (0, Cow::Owned(data)) => data,
            (0, Cow::Borrowed(raw)) => crate::memory::copy(raw)?,
            (8, raw) => miniz_oxide::inflate::decompress_to_vec_with_limit(&raw, size).ok()?,
            _ => return None,
        };
        (data.len() == size && crc32(&data) == e.crc).then_some(data)
    }

    /// Where entry `e`'s contents start; none when it is of a kind not read.
    fn contents_at(&self, e: &Entry) -> Option<u64> {
        if e.size > MAX_ENTRY || e.compressed > MAX_ENTRY || e.flags & 1 != 0 {
            return None;
        }
        let head = self.bytes.at(e.local, 30)?;
        if u32le(&head, 0)? != 0x0403_4B50 {
            return None;
        }
        let name_len = u64::from(u16le(&head, 26)?);
        let extra = u64::from(u16le(&head, 28)?);
        e.local.checked_add(30 + name_len + extra)
    }

    /// Hands the contents of entry `name` to `take`, a block of [`BLOCK`] bytes at most at a time
    /// (never a large entry whole), and fails when they aren't what the list says they are: what was
    /// handed over is then not to be kept.
    pub fn blocks(&self, name: &str, take: &mut dyn FnMut(&[u8]) -> std::io::Result<()>) -> std::io::Result<()> {
        let damaged = || std::io::Error::new(std::io::ErrorKind::InvalidData, "a part of the project file is damaged");
        let e = self.entry(name).ok_or_else(damaged)?;
        if e.method != 0 {
            let data = self.read(name).ok_or_else(damaged)?;
            return data.chunks(BLOCK).try_for_each(take);
        }
        if e.size != e.compressed {
            return Err(damaged());
        }
        let start = self.contents_at(e).ok_or_else(damaged)?;
        let mut crc = Crc::default();
        let mut done = 0u64;
        while done < e.size {
            let n = (e.size - done).min(BLOCK as u64);
            let block =
                usize::try_from(n).ok().and_then(|n| self.bytes.at(start.checked_add(done)?, n)).ok_or_else(damaged)?;
            crc.add(&block);
            take(&block)?;
            done += n;
        }
        if crc.sum() == e.crc { Ok(()) } else { Err(damaged()) }
    }
}

/// How much of an entry [`ZipReader::blocks`] hands over at a time.
pub const BLOCK: usize = 1 << 20;

/// A sum of `bytes` to tell them from others: no guard against bytes made to have it, but the same
/// for the same bytes in every version of the app (it is kept in files).
fn sum_of(bytes: &[u8]) -> u64 {
    let mix = |h: u64, v: u64| {
        let h = (h ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h ^ (h >> 29)
    };
    let (words, rest) = bytes.as_chunks::<8>();
    let h = words.iter().fold(0x5CA1_AB1E_u64, |h, w| mix(h, u64::from_le_bytes(*w)));
    let last = rest.iter().fold(0u64, |v, b| (v << 8) | u64::from(*b));
    mix(mix(h, last), bytes.len() as u64)
}

/// The end record is in the last 64 KiB of an archive (its comment can be that long).
const TAIL: usize = 22 + 0xFFFF;
/// A Zip64 locator's length (right before the end record).
const LOCATOR: usize = 20;

/// Where the end record is in `tail`, the archive's last [`TAIL`] bytes (or all of it).
fn end_record(tail: &[u8]) -> Option<usize> {
    (0..tail.len().checked_sub(21)?).rev().find(|&i| tail.get(i..i + 4) == Some(&[0x50, 0x4B, 0x05, 0x06]))
}

/// The entry count and the central directory's offset from the Zip64 end record, when a locator
/// sits right before the end record (at `end` in `tail`, the archive's bytes from `from`).
fn zip64_end(bytes: &Bytes<'_>, tail: &[u8], from: u64, end: usize) -> Option<(u64, u64)> {
    let locator = end.checked_sub(LOCATOR)?;
    if u32le(tail, locator)? != 0x0706_4B50 {
        return None;
    }
    let at = u64le(tail, locator + 8)?;
    // (the record may sit in the tail, or anywhere before it)
    let record = match at.checked_sub(from).and_then(|i| usize::try_from(i).ok()) {
        Some(i) => Cow::Borrowed(tail.get(i..i.checked_add(56)?)?),
        None => bytes.at(at, 56)?,
    };
    if u32le(&record, 0)? != 0x0606_4B50 {
        return None;
    }
    Some((u64le(&record, 32)?, u64le(&record, 48)?))
}

/// The `count` entries the central directory at `at` in `bytes` lists.
fn central_entries(bytes: &[u8], mut at: usize, count: u64) -> Option<Vec<Entry>> {
    let mut entries = Vec::with_capacity(usize::try_from(count.min(65_536)).unwrap_or(0));
    for _ in 0..count {
        if u32le(bytes, at)? != 0x0201_4B50 {
            return None;
        }
        let flags = u16le(bytes, at + 8)?;
        let method = u16le(bytes, at + 10)?;
        let crc = u32le(bytes, at + 16)?;
        let mut compressed = u64::from(u32le(bytes, at + 20)?);
        let mut size = u64::from(u32le(bytes, at + 24)?);
        let name_len = usize::from(u16le(bytes, at + 28)?);
        let extra_len = usize::from(u16le(bytes, at + 30)?);
        let comment = usize::from(u16le(bytes, at + 32)?);
        let attributes = u32le(bytes, at + 38)?;
        let mut local = u64::from(u32le(bytes, at + 42)?);
        let name = String::from_utf8_lossy(bytes.get(at + 46..at + 46 + name_len)?).into_owned();
        // the Zip64 extra field holds, in this order, each of these that is full above
        if size == u64::from(FULL32) || compressed == u64::from(FULL32) || local == u64::from(FULL32) {
            let extra = bytes.get(at + 46 + name_len..at + 46 + name_len + extra_len)?;
            let mut values = zip64_values(extra)?.into_iter();
            if size == u64::from(FULL32) {
                size = values.next()?;
            }
            if compressed == u64::from(FULL32) {
                compressed = values.next()?;
            }
            if local == u64::from(FULL32) {
                local = values.next()?;
            }
        }
        entries.push(Entry { name, method, flags, compressed, size, crc, local, attributes });
        at += 46 + name_len + extra_len + comment;
    }
    Some(entries)
}

/// The eight-byte values of the Zip64 field (id 1) among an entry's extra fields.
fn zip64_values(extra: &[u8]) -> Option<Vec<u64>> {
    let mut at = 0;
    while at + 4 <= extra.len() {
        let id = u16le(extra, at)?;
        let len = usize::from(u16le(extra, at + 2)?);
        let data = extra.get(at + 4..at + 4 + len)?;
        if id == 1 {
            return Some(data.as_chunks::<8>().0.iter().map(|c| u64::from_le_bytes(*c)).collect());
        }
        at += 4 + len;
    }
    None
}

fn u16le(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn u32le(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn u64le(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at.checked_add(8)?)?.try_into().ok()?))
}

/// Writes an archive of stored entries, as the project file is: names in UTF-8, folders as
/// entries of their own, Zip64 fields only where a size, an offset or the count needs them (or
/// everywhere, when asked).
pub struct ZipWriter {
    out: Vec<u8>,
    heads: Heads,
}

/// Writes an archive as [`ZipWriter`] does (the same bytes), handed on to `to` as it goes rather
/// than held whole in memory.
pub struct ZipStream<'w> {
    to: &'w mut dyn Write,
    /// How many bytes went to `to`.
    at: u64,
    heads: Heads,
}

/// What an archive being written keeps of the entries written: its list, and what every entry's
/// headers say alike.
struct Heads {
    central: Vec<u8>,
    count: u64,
    /// The modification time and date every entry carries (DOS format).
    time: u16,
    date: u16,
    zip64: bool,
}

/// The version needed and made by (Unix, spec 4.5).
const NEEDED: u16 = 45;
const MADE_BY: u16 = 0x032D;
/// A folder's attributes: Unix 040755 and the DOS folder bit.
const FOLDER: u32 = 0x41ED_0010;

/// `name` as a folder's entry is called.
fn folder_name(name: &str) -> Cow<'_, str> {
    if name.ends_with('/') { Cow::Borrowed(name) } else { Cow::Owned(format!("{name}/")) }
}

impl Heads {
    fn new(unix_seconds: i64) -> Heads {
        let (time, date) = dos_time(unix_seconds);
        Heads { central: Vec::new(), count: 0, time, date, zip64: false }
    }

    /// The header of the entry `name` whose `size` bytes (checked by `crc`) follow it, `local` bytes
    /// into the archive; the entry is put on the list.
    fn entry(&mut self, name: &str, size: u64, crc: u32, local: u64, attributes: u32) -> Vec<u8> {
        let name = name.as_bytes();
        let big = self.zip64 || size >= u64::from(FULL32) || local >= u64::from(FULL32);
        let clip = |v: u64| if big { FULL32 } else { v as u32 };
        let (time, date) = (self.time, self.date);
        let common = |h: &mut Vec<u8>| {
            h.extend_from_slice(&NEEDED.to_le_bytes());
            h.extend_from_slice(&0x0800u16.to_le_bytes()); // names in UTF-8
            h.extend_from_slice(&0u16.to_le_bytes()); // stored
            h.extend_from_slice(&time.to_le_bytes());
            h.extend_from_slice(&date.to_le_bytes());
            h.extend_from_slice(&crc.to_le_bytes());
            h.extend_from_slice(&clip(size).to_le_bytes());
            h.extend_from_slice(&clip(size).to_le_bytes());
            h.extend_from_slice(&(name.len() as u16).to_le_bytes());
        };
        // the local header: both sizes in its Zip64 field
        let mut h = Vec::with_capacity(30 + name.len() + 20);
        h.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        common(&mut h);
        h.extend_from_slice(&(if big { 20u16 } else { 0 }).to_le_bytes());
        h.extend_from_slice(name);
        if big {
            h.extend_from_slice(&1u16.to_le_bytes());
            h.extend_from_slice(&16u16.to_le_bytes());
            h.extend_from_slice(&size.to_le_bytes());
            h.extend_from_slice(&size.to_le_bytes());
        }
        // the central entry: both sizes and the offset in its Zip64 field
        let c = &mut self.central;
        c.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        c.extend_from_slice(&MADE_BY.to_le_bytes());
        common(c);
        c.extend_from_slice(&(if big { 28u16 } else { 0 }).to_le_bytes());
        c.extend_from_slice(&0u16.to_le_bytes()); // comment
        c.extend_from_slice(&0u16.to_le_bytes()); // disk
        c.extend_from_slice(&0u16.to_le_bytes()); // internal attributes
        c.extend_from_slice(&attributes.to_le_bytes());
        c.extend_from_slice(&clip(local).to_le_bytes());
        c.extend_from_slice(name);
        if big {
            c.extend_from_slice(&1u16.to_le_bytes());
            c.extend_from_slice(&24u16.to_le_bytes());
            c.extend_from_slice(&size.to_le_bytes());
            c.extend_from_slice(&size.to_le_bytes());
            c.extend_from_slice(&local.to_le_bytes());
        }
        self.count += 1;
        h
    }

    /// The list and the records that end the archive, `start` bytes into it.
    fn end(mut self, start: u64) -> Vec<u8> {
        let size = self.central.len() as u64;
        let mut o = std::mem::take(&mut self.central);
        let big =
            self.zip64 || self.count >= u64::from(FULL16) || start >= u64::from(FULL32) || size >= u64::from(FULL32);
        if big {
            let record = start + o.len() as u64;
            o.extend_from_slice(&0x0606_4B50u32.to_le_bytes());
            o.extend_from_slice(&44u64.to_le_bytes());
            o.extend_from_slice(&MADE_BY.to_le_bytes());
            o.extend_from_slice(&NEEDED.to_le_bytes());
            o.extend_from_slice(&0u32.to_le_bytes()); // this disk
            o.extend_from_slice(&0u32.to_le_bytes()); // the directory's disk
            o.extend_from_slice(&self.count.to_le_bytes());
            o.extend_from_slice(&self.count.to_le_bytes());
            o.extend_from_slice(&size.to_le_bytes());
            o.extend_from_slice(&start.to_le_bytes());
            // the locator
            o.extend_from_slice(&0x0706_4B50u32.to_le_bytes());
            o.extend_from_slice(&0u32.to_le_bytes());
            o.extend_from_slice(&record.to_le_bytes());
            o.extend_from_slice(&1u32.to_le_bytes());
        }
        let count = if big { FULL16 } else { self.count as u16 };
        o.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
        o.extend_from_slice(&[0; 4]);
        o.extend_from_slice(&count.to_le_bytes());
        o.extend_from_slice(&count.to_le_bytes());
        o.extend_from_slice(&(if big { FULL32 } else { size as u32 }).to_le_bytes());
        o.extend_from_slice(&(if big { FULL32 } else { start as u32 }).to_le_bytes());
        o.extend_from_slice(&0u16.to_le_bytes());
        o
    }
}

impl ZipWriter {
    /// A writer stamping each entry with `unix_seconds` (UTC).
    pub fn new(unix_seconds: i64) -> ZipWriter {
        ZipWriter { out: Vec::new(), heads: Heads::new(unix_seconds) }
    }

    /// Writes the Zip64 fields on every entry and the end, needed or not.
    #[cfg(test)]
    pub fn always_zip64(mut self) -> ZipWriter {
        self.heads.zip64 = true;
        self
    }

    /// Adds folder `name` (ending in `/`).
    pub fn folder(&mut self, name: &str) {
        self.entry(&folder_name(name), &[], FOLDER);
    }

    /// Adds `data` as file `name`, stored.
    pub fn file(&mut self, name: &str, data: &[u8]) {
        self.entry(name, data, 0);
    }

    fn entry(&mut self, name: &str, data: &[u8], attributes: u32) {
        let local = self.out.len() as u64;
        let head = self.heads.entry(name, data.len() as u64, crc32(data), local, attributes);
        self.out.extend_from_slice(&head);
        self.out.extend_from_slice(data);
    }

    /// The finished archive.
    pub fn finish(mut self) -> Vec<u8> {
        let end = self.heads.end(self.out.len() as u64);
        self.out.extend_from_slice(&end);
        self.out
    }
}

impl<'w> ZipStream<'w> {
    /// A writer to `to` stamping each entry with `unix_seconds` (UTC).
    pub fn new(to: &'w mut dyn Write, unix_seconds: i64) -> ZipStream<'w> {
        ZipStream { to, at: 0, heads: Heads::new(unix_seconds) }
    }

    fn put(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.to.write_all(bytes)?;
        self.at += bytes.len() as u64;
        Ok(())
    }

    /// Adds folder `name` (ending in `/`).
    pub fn folder(&mut self, name: &str) -> std::io::Result<()> {
        let head = self.heads.entry(&folder_name(name), 0, 0, self.at, FOLDER);
        self.put(&head)
    }

    /// Adds `data` as file `name`, stored.
    pub fn file(&mut self, name: &str, data: &[u8]) -> std::io::Result<()> {
        let head = self.heads.entry(name, data.len() as u64, crc32(data), self.at, 0);
        self.put(&head)?;
        self.put(data)
    }

    /// Adds file `name` as `from` holds it, a block at a time, `go_on` asked before each: once it
    /// says no the archive is given up ([`std::io::ErrorKind::Interrupted`]).
    pub fn copied(
        &mut self,
        name: &str,
        from: &ZipReader<'_>,
        go_on: &mut dyn FnMut(u64) -> bool,
    ) -> std::io::Result<()> {
        let (Some(size), Some(crc)) = (from.size(name), from.check_of(name)) else {
            return Err(std::io::Error::from(std::io::ErrorKind::NotFound));
        };
        let head = self.heads.entry(name, size, crc, self.at, 0);
        self.put(&head)?;
        from.blocks(name, &mut |block| {
            if !go_on(block.len() as u64) {
                return Err(std::io::Error::from(std::io::ErrorKind::Interrupted));
            }
            self.put(block)
        })
    }

    /// Ends the archive.
    pub fn finish(self) -> std::io::Result<()> {
        self.to.write_all(&self.heads.end(self.at))
    }
}

/// DOS time and date of `unix_seconds` (UTC); 1980-01-01 for anything earlier.
fn dos_time(unix_seconds: i64) -> (u16, u16) {
    let c = super::json::civil(unix_seconds);
    if c.year < 1980 {
        return (0, 0x0021);
    }
    let time = (c.hour << 11) | (c.minute << 5) | (c.second / 2);
    let date = ((c.year.min(2107) - 1980) << 9) | (c.month << 5) | c.day;
    (time as u16, date as u16)
}

/// The CRC-32 zip and PNG use.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = Crc::default();
    crc.add(data);
    crc.sum()
}

/// A CRC-32 taken of bytes as they come. Eight bytes at a time: a project of hundreds of MB is
/// checked whole at each open and each whole save.
#[derive(Clone, Copy, Debug)]
pub struct Crc(u32);

impl Default for Crc {
    fn default() -> Crc {
        Crc(!0)
    }
}

/// What each value of a byte comes to in a CRC-32, followed by 0 to 7 zero bytes.
static CRC_TABLES: [[u32; 256]; 8] = crc_tables();

#[allow(clippy::indexing_slicing)] // const evaluation: every index is below its array's length
const fn crc_tables() -> [[u32; 256]; 8] {
    let mut t = [[0u32; 256]; 8];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        t[0][i] = c;
        i += 1;
    }
    let mut n = 1;
    while n < 8 {
        let mut i = 0;
        while i < 256 {
            let c = t[n - 1][i];
            t[n][i] = (c >> 8) ^ t[0][(c & 0xFF) as usize];
            i += 1;
        }
        n += 1;
    }
    t
}

impl Crc {
    /// Takes `data` in, after what it took before.
    pub fn add(&mut self, data: &[u8]) {
        let [t0, t1, t2, t3, t4, t5, t6, t7] = &CRC_TABLES;
        let of = |t: &[u32; 256], b: u8| t.get(usize::from(b)).copied().unwrap_or(0);
        let (words, rest) = data.as_chunks::<8>();
        let mut c = self.0;
        for &[b0, b1, b2, b3, b4, b5, b6, b7] in words {
            let [c0, c1, c2, c3] = c.to_le_bytes();
            c = of(t7, b0 ^ c0)
                ^ of(t6, b1 ^ c1)
                ^ of(t5, b2 ^ c2)
                ^ of(t4, b3 ^ c3)
                ^ of(t3, b4)
                ^ of(t2, b5)
                ^ of(t1, b6)
                ^ of(t0, b7);
        }
        self.0 = rest.iter().fold(c, |c, &b| of(t0, (c as u8) ^ b) ^ (c >> 8));
    }

    /// The check of all it took.
    pub fn sum(self) -> u32 {
        !self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive(zip64: bool) -> Vec<u8> {
        let mut w = ZipWriter::new(1_763_028_000);
        if zip64 {
            w = w.always_zip64();
        }
        let big: Vec<u8> = (0..100_000u32).map(|i| (i % 7) as u8).collect();
        w.folder("P");
        w.file("P/data", b"SQLite format 3\0 not really");
        w.folder("P/Textures/");
        w.file("P/Textures/T", &big);
        w.file("P/empty", &[]);
        w.finish()
    }

    #[test]
    fn stored_entries_round_trip_with_and_without_zip64() {
        for zip64 in [false, true] {
            let bytes = archive(zip64);
            let r = ZipReader::new(&bytes).unwrap();
            assert_eq!(r.names().collect::<Vec<_>>(), ["P/", "P/data", "P/Textures/", "P/Textures/T", "P/empty"]);
            assert_eq!(r.read("P/Textures/T").unwrap().len(), 100_000);
            assert_eq!(r.read("P/empty").as_deref(), Some(&[][..]));
            assert_eq!(r.read("P/").as_deref(), Some(&[][..]));
            assert_eq!(r.read("missing"), None);
            // the end record is the archive's last 22 bytes, as the project file wants
            assert_eq!(&bytes[bytes.len() - 22..bytes.len() - 18], &[0x50, 0x4B, 0x05, 0x06]);
            assert_eq!(&bytes[bytes.len() - 2..], &[0, 0]);
            // a Zip64 archive has its locator right before it
            let locator = &bytes[bytes.len() - 42..bytes.len() - 38];
            assert_eq!(locator == [0x50, 0x4B, 0x06, 0x07], zip64);
        }
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn deflated_entries_read_too() {
        // an archive with one deflated entry, put together by hand
        let data = b"hello hello hello hello hello".repeat(20);
        let deflated = miniz_oxide::deflate::compress_to_vec(&data, 6);
        let mut out = Vec::new();
        let header = |sig: u32, central: bool| {
            let mut h = sig.to_le_bytes().to_vec();
            if central {
                h.extend_from_slice(&20u16.to_le_bytes());
            }
            h.extend_from_slice(&20u16.to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes());
            h.extend_from_slice(&8u16.to_le_bytes());
            h.extend_from_slice(&[0; 4]);
            h.extend_from_slice(&crc32(&data).to_le_bytes());
            h.extend_from_slice(&(deflated.len() as u32).to_le_bytes());
            h.extend_from_slice(&(data.len() as u32).to_le_bytes());
            h.extend_from_slice(&1u16.to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes());
            if central {
                h.extend_from_slice(&[0; 10]);
                h.extend_from_slice(&0u32.to_le_bytes());
            }
            h.push(b'a');
            h
        };
        out.extend(header(0x0403_4B50, false));
        out.extend(&deflated);
        let start = out.len() as u32;
        let central = header(0x0201_4B50, true);
        out.extend(&central);
        out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
        out.extend_from_slice(&[0, 0, 0, 0, 1, 0, 1, 0]);
        out.extend_from_slice(&(central.len() as u32).to_le_bytes());
        out.extend_from_slice(&start.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        assert_eq!(ZipReader::new(&out).unwrap().read("a").unwrap(), data);
    }

    /// An archive read from its file a piece at a time reads as it does from memory, and never
    /// holds the file whole.
    #[test]
    fn an_archive_reads_from_its_file_as_from_memory() {
        let dir = std::env::temp_dir().join(format!("tc-zip-file-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for zip64 in [false, true] {
            let bytes = archive(zip64);
            let path = dir.join(format!("a{zip64}.zip"));
            std::fs::write(&path, &bytes).unwrap();
            let file = ZipFile::open(&path).unwrap();
            assert_eq!(file.len(), bytes.len() as u64);
            let (from_file, in_memory) = (ZipReader::in_file(&file).unwrap(), ZipReader::new(&bytes).unwrap());
            assert!(from_file.reads_a_file() && !in_memory.reads_a_file());
            assert_eq!(from_file.names().collect::<Vec<_>>(), in_memory.names().collect::<Vec<_>>());
            for name in in_memory.names() {
                assert_eq!(from_file.read(name), in_memory.read(name), "{name}");
            }
            assert_eq!(from_file.read("missing"), None);
            // no memory for the big entry: none (and counted), the small ones still read
            let refused = crate::memory::refused_here();
            crate::memory::refuse_over_here(Some(50_000));
            assert_eq!(from_file.read("P/Textures/T"), None);
            assert_eq!(in_memory.read("P/Textures/T"), None);
            assert!(from_file.read("P/data").is_some());
            crate::memory::refuse_over_here(None);
            assert_eq!(crate::memory::refused_here(), refused + 2);
        }
        // a damaged file reads as nothing
        let path = dir.join("cut.zip");
        let bytes = archive(true);
        std::fs::write(&path, &bytes[..bytes.len() - 30]).unwrap();
        assert!(ZipReader::in_file(&ZipFile::open(&path).unwrap()).is_none());
        std::fs::write(&path, b"").unwrap();
        assert!(ZipReader::in_file(&ZipFile::open(&path).unwrap()).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Written a piece at a time the archive is the same bytes; an entry copied from another is
    /// too, and one that is damaged there is never copied for whole.
    #[test]
    fn an_archive_written_as_it_goes_is_the_same_bytes() {
        let whole = archive(false);
        let from = ZipReader::new(&whole).unwrap();
        for copied in [false, true] {
            let mut out = Vec::new();
            let mut w = ZipStream::new(&mut out, 1_763_028_000);
            for name in from.names() {
                if name.ends_with('/') {
                    w.folder(name).unwrap();
                } else if copied {
                    w.copied(name, &from, &mut |_| true).unwrap();
                } else {
                    w.file(name, &from.read(name).unwrap()).unwrap();
                }
            }
            w.finish().unwrap();
            assert!(out == whole, "copied: {copied}");
        }
        // called off, or damaged: an error, never a part of it taken for whole
        let mut out = Vec::new();
        let mut w = ZipStream::new(&mut out, 0);
        let off = w.copied("P/Textures/T", &from, &mut |_| false).unwrap_err();
        assert_eq!(off.kind(), std::io::ErrorKind::Interrupted);
        let mut bad = whole.clone();
        let middle = bad.len() / 2;
        bad[middle] ^= 0xFF;
        let bad = ZipReader::new(&bad).unwrap();
        let mut out = Vec::new();
        let mut w = ZipStream::new(&mut out, 0);
        assert_eq!(w.copied("P/Textures/T", &bad, &mut |_| true).unwrap_err().kind(), std::io::ErrorKind::InvalidData);
    }

    /// Two archives are known apart by what they list; the check of bytes taken in pieces is that of
    /// the whole.
    #[test]
    fn archives_are_told_apart_and_checks_add_up() {
        let of = |data: &[u8]| {
            let mut w = ZipWriter::new(0);
            w.file("a", data);
            let bytes = w.finish();
            ZipReader::new(&bytes).unwrap().known_by()
        };
        assert_eq!(of(b"one"), of(b"one"));
        assert_ne!(of(b"one"), of(b"two"));
        // (kept in files: the same in every version)
        assert_eq!(sum_of(b""), sum_of(&[]));
        assert_ne!(sum_of(&[0]), sum_of(&[0, 0]));
        let data: Vec<u8> = (0..70_001u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
        let slow = !data.iter().fold(!0u32, |c, &b| CRC_TABLES[0][usize::from((c as u8) ^ b)] ^ (c >> 8));
        for cut in [0, 1, 7, 8, 9, 4_099, data.len()] {
            let mut crc = Crc::default();
            crc.add(&data[..cut]);
            crc.add(&data[cut..]);
            assert_eq!(crc.sum(), slow, "cut at {cut}");
        }
    }

    #[test]
    fn dos_times_count_from_1980() {
        // 2025-11-13 10:00:02 UTC
        assert_eq!(dos_time(1_763_028_002), ((10 << 11) | 1, ((2025 - 1980) << 9) | (11 << 5) | 13));
        assert_eq!(dos_time(0), (0, 0x0021));
    }

    #[test]
    fn damaged_archives_read_as_nothing_and_never_panic() {
        assert!(ZipReader::new(b"PK nothing here").is_none());
        let mut bytes = archive(false);
        let at = bytes.len() / 2;
        bytes[at] ^= 0xFF;
        // the flipped byte is in the big entry's data: its check fails
        assert_eq!(ZipReader::new(&bytes).unwrap().read("P/Textures/T"), None);
        for zip64 in [false, true] {
            crate::projfile::tests::survives("zip", &archive(zip64), |b| {
                if let Some(r) = ZipReader::new(b) {
                    let names: Vec<String> = r.names().map(str::to_owned).collect();
                    for n in names {
                        let _ = r.read(&n);
                    }
                }
            });
        }
    }
}
