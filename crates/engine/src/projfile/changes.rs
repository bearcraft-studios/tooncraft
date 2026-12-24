//! What changed in a big project's file since the file was last written whole, kept in a small file
//! beside it (`<file>.changes`). A project file is one archive, so a save of a project of hundreds
//! of MB wrote all of it again for one stroke, or for another frame looked at; now such a save
//! writes the parts that differ and nothing else.
//!
//! The file of changes from the save before is kept too (`<file>.changes.before`): each holds all that
//! changed since the file was written whole, so one that can't be read costs one save, not all of them.
//!
//! The file of changes is an archive too: the parts written since (whole: never a part of one) under
//! the names they have in the project file, and [`FACTS`], which says what project file they go with
//! and which of its parts are gone. A project is its file with those changes laid over it. The
//! project file itself is never touched meanwhile, and the file of changes is written beside and
//! moved into place, so whatever ends the app leaves one save or the next, whole.
//!
//! Which parts differ is never guessed from what the editor did: a part is left out only when its
//! bytes are those of the project file ([`Origin`] knows them: the very bytes read from it, or
//! written to it).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use serde_json::{Value, json};

use super::ids::Kind;
use super::zip::{ZipFile, ZipReader, ZipStream, ZipWriter};
use super::{Error, Opened, Source, ZipSource, read, within_memory, zip_source};

/// The entry that says what the changes are to.
const FACTS: &str = "changes.json";
/// The version of the file of changes; one of a later version isn't read (nor written over).
const VERSION: u64 = 1;

/// Where the changes to the project file at `path` are kept, beside it.
pub fn beside(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".changes");
    PathBuf::from(name)
}

/// Where the changes of the save before are kept, beside those of the last.
pub fn before(path: &Path) -> PathBuf {
    let mut name = beside(path).into_os_string();
    name.push(".before");
    PathBuf::from(name)
}

/// One part of a project's file as a save has it: a folder, or a file's bytes.
#[derive(Debug)]
struct Part {
    /// In the project's folder.
    path: String,
    bytes: Option<Bytes>,
}

#[derive(Debug)]
struct Bytes {
    all: Arc<Vec<u8>>,
    /// Put together for this save (a database, a record), not bytes the project or the saves
    /// before hold on to.
    made: bool,
}

/// All a project's file holds, put together by a save (see [`super::prepare`]) and not written yet.
#[derive(Debug)]
pub struct Prepared {
    /// The project's folder in the archive.
    folder: String,
    parts: Vec<Part>,
    unix_seconds: i64,
    /// How many clips are left without a thumbnail, for a later save to draw.
    pub(super) owed: usize,
}

impl Prepared {
    pub(super) fn new(folder: String, unix_seconds: i64) -> Prepared {
        Prepared { folder, parts: Vec::new(), unix_seconds, owed: 0 }
    }

    pub(super) fn folder(&mut self, path: String) {
        self.parts.push(Part { path, bytes: None });
    }

    pub(super) fn file(&mut self, path: String, all: Arc<Vec<u8>>, made: bool) {
        self.parts.push(Part { path, bytes: Some(Bytes { all, made }) });
    }

    /// The bytes of all its files.
    pub fn bytes(&self) -> u64 {
        self.parts.iter().filter_map(|p| p.bytes.as_ref()).map(|b| b.all.len() as u64).sum()
    }

    /// How many clips it leaves without a thumbnail (drawing was called off: see [`super::prepare`]).
    pub fn owed(&self) -> usize {
        self.owed
    }

    /// The project file, whole, in memory.
    pub fn to_vec(&self) -> Vec<u8> {
        let folder = &self.folder;
        let mut zip = ZipWriter::new(self.unix_seconds);
        zip.folder(folder);
        for p in &self.parts {
            match &p.bytes {
                None => zip.folder(&format!("{folder}/{}", p.path)),
                Some(b) => zip.file(&format!("{folder}/{}", p.path), &b.all),
            }
        }
        zip.finish()
    }

    /// Writes the project file whole to `to`, a part at a time, `go_on` told how far it is (0..1): once
    /// it says no the write is given up ([`std::io::ErrorKind::Interrupted`]).
    pub fn write_whole(&self, to: &mut dyn Write, go_on: &dyn Fn(f32) -> bool) -> std::io::Result<()> {
        let folder = &self.folder;
        let all = self.bytes().max(1);
        let mut done = 0u64;
        let mut zip = ZipStream::new(to, self.unix_seconds);
        zip.folder(folder)?;
        for p in &self.parts {
            match &p.bytes {
                None => zip.folder(&format!("{folder}/{}", p.path))?,
                Some(b) => {
                    zip.file(&format!("{folder}/{}", p.path), &b.all)?;
                    done += b.all.len() as u64;
                    if !go_on(done as f32 / all as f32) {
                        return Err(std::io::Error::from(std::io::ErrorKind::Interrupted));
                    }
                }
            }
        }
        zip.finish()
    }

    /// What of it differs from the project file `origin` tells of; none when they aren't one
    /// project's.
    pub fn changed<'p>(&'p self, origin: &'p Origin) -> Option<Changed<'p>> {
        if self.folder != origin.folder {
            return None;
        }
        let parts: Vec<&Part> = self
            .parts
            .iter()
            .filter(|p| match &p.bytes {
                None => !origin.names.contains(&format!("{}/", p.path)),
                Some(b) => !origin.holds(&p.path, b),
            })
            .collect();
        let now: HashSet<&str> = self.parts.iter().map(|p| p.path.as_str()).collect();
        let gone = origin.names.iter().map(String::as_str).filter(|n| !now.contains(n.trim_end_matches('/'))).collect();
        Some(Changed { folder: &self.folder, parts, gone, unix_seconds: self.unix_seconds, origin })
    }
}

/// The parts of a project's file that a save has otherwise than the project file on the disk.
#[derive(Debug)]
pub struct Changed<'p> {
    folder: &'p str,
    parts: Vec<&'p Part>,
    gone: Vec<&'p str>,
    unix_seconds: i64,
    origin: &'p Origin,
}

impl Changed<'_> {
    /// The bytes of the parts that differ.
    pub fn bytes(&self) -> u64 {
        self.parts.iter().filter_map(|p| p.bytes.as_ref()).map(|b| b.all.len() as u64).sum()
    }

    /// The names of the parts that differ, those gone last.
    pub fn names(&self) -> Vec<&str> {
        self.parts.iter().map(|p| p.path.as_str()).chain(self.gone.iter().copied()).collect()
    }

    /// Writes the file of changes to `to`. `place`: only where the editor was differs, nothing of
    /// the project.
    pub fn write(&self, to: &mut dyn Write, place: bool) -> std::io::Result<()> {
        let facts = json!({
            "v": VERSION,
            "length": self.origin.length,
            "list": format!("{:016x}", self.origin.list),
            "gone": self.gone,
            "place": place,
        });
        let folder = self.folder;
        let mut zip = ZipStream::new(to, self.unix_seconds);
        zip.file(FACTS, &serde_json::to_vec(&facts)?)?;
        for p in &self.parts {
            match &p.bytes {
                None => zip.folder(&format!("{folder}/{}", p.path))?,
                Some(b) => zip.file(&format!("{folder}/{}", p.path), &b.all)?,
            }
        }
        zip.finish()
    }
}

/// What is known of a project file on the disk: which it is, its parts' names, and what each part's
/// bytes are, so far as the project in memory still has them.
#[derive(Debug)]
pub struct Origin {
    length: u64,
    list: u64,
    folder: String,
    /// Its files and folders (those ending in `/`), in the project's folder.
    names: BTreeSet<String>,
    held: HashMap<String, Held>,
}

/// The bytes of a part of a project file, as they are told from others.
#[derive(Debug)]
enum Held {
    /// Those shared here (watched, not held: while this is, no other bytes can be where they are).
    Shared(Weak<Vec<u8>>),
    /// Those that come to this.
    Sum(Sum),
}

/// 128 bits and the length of some bytes: two that come to the same are the same.
type Sum = (u64, u64, usize);

fn sum(bytes: &[u8]) -> Sum {
    let of = |seed: u8| {
        let mut h = std::hash::DefaultHasher::new();
        (seed, bytes).hash(&mut h);
        h.finish()
    };
    (of(1), of(2), bytes.len())
}

impl Origin {
    /// The project file at `path`, just written from `whole`; none when it can't be read back or
    /// isn't that.
    pub fn written(path: &Path, whole: &Prepared) -> Option<Origin> {
        let file = ZipFile::open(path).ok()?;
        let mut out = Origin::listed(&zip_source(ZipReader::in_file(&file)).ok()?)?;
        if out.folder != whole.folder || out.names.len() != whole.parts.len() {
            return None;
        }
        out.held = whole
            .parts
            .iter()
            .filter_map(|p| {
                let b = p.bytes.as_ref()?;
                let held = if b.made { Held::Sum(sum(&b.all)) } else { Held::Shared(Arc::downgrade(&b.all)) };
                Some((p.path.clone(), held))
            })
            .collect();
        Some(out)
    }

    /// The project file `src` reads, nothing known of its parts' bytes yet.
    fn listed(src: &ZipSource<'_>) -> Option<Origin> {
        let (length, list) = src.zip.known_by();
        Some(Origin {
            length,
            list,
            folder: src.folder.strip_suffix('/')?.to_owned(),
            names: src
                .zip
                .names()
                .filter_map(|n| n.strip_prefix(&src.folder))
                .filter(|n| !n.is_empty())
                .map(str::to_owned)
                .collect(),
            held: HashMap::new(),
        })
    }

    /// Whether the project file at `path` is still the one this tells of.
    pub fn is_at(&self, path: &Path) -> bool {
        ZipFile::open(path)
            .ok()
            .and_then(|f| ZipReader::in_file(&f).map(|z| z.known_by()))
            .is_some_and(|k| k == (self.length, self.list))
    }

    /// Whether the project file holds `bytes` as its part `path`.
    fn holds(&self, path: &str, bytes: &Bytes) -> bool {
        self.names.contains(path)
            && match self.held.get(path) {
                Some(Held::Shared(was)) => std::ptr::eq(was.as_ptr(), Arc::as_ptr(&bytes.all)),
                Some(Held::Sum(was)) => *was == sum(&bytes.all),
                None => false,
            }
    }
}

/// A project file with the changes kept beside it laid over it.
struct Laid<'a> {
    file: ZipSource<'a>,
    over: Option<Over<'a>>,
    /// What the databases read from the project file itself came to, by their paths.
    read: RefCell<HashMap<String, Sum>>,
}

/// Changes that go with the project file they are laid over.
struct Over<'a> {
    parts: ZipSource<'a>,
    gone: HashSet<String>,
    place: bool,
    /// They are those of the save before the last.
    before: bool,
}

/// The project file at `path` and the files of changes beside it, opened (the changes first: a save
/// that writes the file whole takes them away only once it is in place, so that what is found here
/// is never the old file without them).
struct Files {
    file: ZipFile,
    over: Option<ZipFile>,
    /// The changes of the save before.
    before: Option<ZipFile>,
}

impl Files {
    fn open(path: &Path) -> Result<Files, Error> {
        // (the last first: they become those before as a save puts the next in their place)
        let over = ZipFile::open(&beside(path)).ok();
        let before = ZipFile::open(&before(path)).ok();
        let file = ZipFile::open(path).map_err(|e| Error::Io(format!("{}: {e}", path.display())))?;
        Ok(Files { file, over, before })
    }

    /// The project they hold: the file with the last changes laid over it; with those of the save
    /// before where the last can't be read, or aren't there (an app ended as a save put them in place).
    /// `every`: each part of the changes is checked first (else only what the projects screen reads),
    /// and none of them is laid over the file unless all can be read.
    fn laid(&self, every: bool) -> Result<Laid<'_>, Error> {
        let file = zip_source(ZipReader::in_file(&self.file))?;
        let last = self.over.as_ref().map(|f| Looked::at(f, &file, every));
        let over = match last {
            Some(Looked::Goes(over)) => Some(over),
            // (to another file: so are those before them)
            Some(Looked::Another) => None,
            Some(Looked::Damaged) | None => match self.before.as_ref().map(|f| Looked::at(f, &file, every)) {
                Some(Looked::Goes(over)) => Some(Over { before: true, ..over }),
                _ => None,
            },
        };
        Ok(Laid { file, over, read: RefCell::default() })
    }
}

/// What a file of changes is to a project file.
enum Looked<'a> {
    /// The changes go with it, and can be read.
    Goes(Over<'a>),
    /// They go with another file (or a later version wrote them).
    Another,
    /// They can't be read.
    Damaged,
}

impl<'a> Looked<'a> {
    /// The changes in `changes` looked at with `file` (`every`: see [`Files::laid`]).
    fn at(changes: &'a ZipFile, file: &ZipSource<'_>, every: bool) -> Looked<'a> {
        ZipReader::in_file(changes).and_then(|zip| Looked::of(zip, file, every)).unwrap_or(Looked::Damaged)
    }

    /// As [`Looked::at`]; none when they can't be read.
    fn of(zip: ZipReader<'a>, file: &ZipSource<'_>, every: bool) -> Option<Looked<'a>> {
        let facts: Value = serde_json::from_slice(&zip.read(FACTS)?).ok()?;
        let number = |key: &str| facts.get(key).and_then(Value::as_u64);
        let list = facts.get("list").and_then(Value::as_str).and_then(|s| u64::from_str_radix(s, 16).ok())?;
        if number("v")? > VERSION || (number("length")?, list) != file.zip.known_by() {
            return Some(Looked::Another);
        }
        let gone = facts.get("gone")?.as_array()?.iter().filter_map(Value::as_str).map(str::to_owned).collect();
        let place = facts.get("place").and_then(Value::as_bool).unwrap_or(false);
        let whole = zip
            .names()
            .filter(|n| !n.ends_with('/') && (every || n.strip_prefix(&file.folder) == Some("data")))
            .all(|n| zip.blocks(n, &mut |_| Ok(())).is_ok());
        whole.then(|| {
            let parts = ZipSource { zip, folder: file.folder.clone() };
            Looked::Goes(Over { parts, gone, place, before: false })
        })
    }
}

impl Over<'_> {
    fn has(&self, path: &str) -> bool {
        self.parts.zip.size(&format!("{}{path}", self.parts.folder)).is_some()
    }
}

impl Laid<'_> {
    /// Whether part `path` is the project file's own (not among the changes, nor gone).
    fn own(&self, path: &str) -> bool {
        self.over.as_ref().is_none_or(|o| !o.has(path) && !o.gone.contains(path))
    }

    /// What is known of the project file itself once `opened` was read from it.
    fn origin(&self, opened: &Opened) -> Option<Origin> {
        let mut out = Origin::listed(&self.file)?;
        let mut held: HashMap<String, Held> =
            self.read.borrow().iter().map(|(path, sum)| (path.clone(), Held::Sum(*sum))).collect();
        let p = &opened.project;
        let mut share = |path: String, bytes: &Arc<Vec<u8>>| {
            if self.own(&path) {
                held.insert(path, Held::Shared(Arc::downgrade(bytes)));
            }
        };
        if let Some(pk) = &p.file.kept().project {
            pk.textures.iter().for_each(|(t, bytes)| share(format!("Textures/{t}"), bytes));
            pk.thumbnails.iter().for_each(|(t, bytes)| share(format!("Thumbnails/{t}.png"), bytes));
            pk.files.iter().for_each(|(path, bytes)| share(path.clone(), bytes));
        }
        for s in p.sounds.iter().filter(|s| s.video.is_none()) {
            share(format!("Audio/{}.{}", p.file.uuid(Kind::Object, s.id), s.kind.extension()), &s.bytes);
        }
        for v in &p.videos {
            share(format!("Videos/{}.mov", p.file.uuid(Kind::Object, v.id)), &v.bytes);
        }
        out.held = held;
        Some(out)
    }

    /// The names of every part, folders too, and whether the changes hold it.
    fn parts(&self) -> BTreeMap<&str, bool> {
        let folder = self.file.folder.as_str();
        let own = self.file.zip.names().filter_map(|n| n.strip_prefix(folder)).filter(|n| self.own(n));
        let mut out: BTreeMap<&str, bool> = own.map(|n| (n, false)).collect();
        if let Some(o) = &self.over {
            out.extend(o.parts.zip.names().filter_map(|n| n.strip_prefix(folder)).map(|n| (n, true)));
        }
        out.retain(|n, _| !n.is_empty());
        out
    }
}

impl Source for Laid<'_> {
    fn file(&self, path: &str) -> Option<Vec<u8>> {
        if let Some(o) = self.over.as_ref().filter(|_| !self.own(path)) {
            return o.parts.file(path);
        }
        let bytes = self.file.file(path)?;
        if path == "data" || path.starts_with("Animations/") {
            self.read.borrow_mut().insert(path.to_owned(), sum(&bytes));
        }
        Some(bytes)
    }

    fn list(&self) -> Vec<String> {
        if self.over.is_none() {
            return self.file.list();
        }
        self.parts().into_keys().take(super::MOST_ENTRIES).map(str::to_owned).collect()
    }
}

/// A project read from its file and the changes beside it, and what is known of the file.
#[derive(Debug)]
pub struct Read {
    pub opened: Opened,
    /// None for a file this can't tell the parts of.
    pub origin: Option<Origin>,
    /// Changes were laid over the file; and those are only to where the editor was.
    pub changes: bool,
    pub place: bool,
    /// The last changes beside the file can't be read, or the project can't be read with them: it was
    /// read with those of the save before ([`Read::changes`]), or from its file alone.
    pub unread: bool,
    /// The changes laid over the file are those of the save before.
    pub before: bool,
}

/// Whether a project that fails to read for `e` with changes laid over its file is read from the
/// file alone: not for want of memory, nor when a newer version made it (neither is the changes'
/// fault, and the file alone would pass for the project with work missing).
fn alone_after(e: &Error) -> bool {
    matches!(e, Error::NotAProject(_) | Error::Damaged(_) | Error::Io(_))
}

/// Reads the project at `path` as [`super::read_path`] does, with what the next save of it needs to
/// write only what changed. Changes that go with the file by what they say, and that the project
/// can't be read with (written wrong), are left out: the project is what the save before them left,
/// or its file, as it was last written whole, rather than none ([`Read::unread`]).
pub fn read_known(path: &Path) -> Result<Read, Error> {
    let files = Files::open(path)?;
    let from = |files: &Files| {
        within_memory(|| {
            let laid = files.laid(true)?;
            let opened = read::project(&laid)?;
            let origin = laid.origin(&opened);
            let (changes, place) = laid.over.as_ref().map_or((false, true), |o| (true, o.place));
            let before = laid.over.as_ref().is_some_and(|o| o.before);
            // (the last are there, and those before them were taken)
            Ok(Read { opened, origin, changes, place, unread: before && files.over.is_some(), before })
        })
    };
    without_unreadable(files, from).map(|(read, left)| Read { unread: read.unread || left, ..read })
}

/// `read` done with `files`; when it fails by the changes laid over the file, with those of the save
/// before, then with none. Whether any were left out so.
fn without_unreadable<T>(files: Files, read: impl Fn(&Files) -> Result<T, Error>) -> Result<(T, bool), Error> {
    let first = match read(&files) {
        Err(e) if (files.over.is_some() || files.before.is_some()) && alone_after(&e) => e,
        read => return read.map(|read| (read, false)),
    };
    let mut files = files;
    if files.over.take().is_some()
        && files.before.is_some()
        && let Ok(read) = read(&files)
    {
        return Ok((read, true));
    }
    files.before = None;
    read(&files).map(|read| (read, true)).map_err(|_| first)
}

/// Reads the project that the file at `file` is with the changes at `changes` laid over it, wherever
/// the two lie; refused when they don't go together.
pub fn read_with(file: &Path, changes: &Path) -> Result<Opened, Error> {
    let open = |path: &Path| ZipFile::open(path).map_err(|e| Error::Io(format!("{}: {e}", path.display())));
    let files = Files { file: open(file)?, over: Some(open(changes)?), before: None };
    within_memory(|| {
        let laid = files.laid(true)?;
        if laid.over.is_none() {
            return Err(Error::Damaged("the changes don't go with the file".into()));
        }
        read::project(&laid)
    })
}

/// What the projects screen shows of the project at `path` (see [`super::peek_path`]); of its file
/// alone where it can't be read with the changes beside it (see [`read_known`]).
pub(super) fn peek(path: &Path) -> Result<super::Summary, Error> {
    let summary = |files: &Files| within_memory(|| read::summary(&files.laid(false)?));
    without_unreadable(Files::open(path)?, summary).map(|(read, _)| read)
}

/// Whether changes beside the project file at `path` go with it and hold work, not only where the
/// editor was: its file alone is the project as it was before them. (Its list, theirs and the
/// project's record are read for it, no more.)
pub fn work_beside(path: &Path) -> bool {
    let Ok(files) = Files::open(path) else { return false };
    // (last changes that can't be read are for the person to be told of, as the project opens)
    let last = files.over.is_some();
    files.laid(false).is_ok_and(|laid| laid.over.is_some_and(|o| !o.place && !(o.before && last)))
}

/// Whether the file of changes at `path` can be read, every part of it.
pub fn whole(path: &Path) -> bool {
    let Ok(file) = ZipFile::open(path) else { return false };
    ZipReader::in_file(&file)
        .is_some_and(|zip| zip.names().filter(|n| !n.ends_with('/')).all(|n| zip.blocks(n, &mut |_| Ok(())).is_ok()))
}

/// How the file of changes beside the project file at `path` stands to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// There is none.
    None,
    /// It goes with the file: the project is both.
    Goes,
    /// It goes with another file, and all it holds is in this one: it was left as the file was
    /// written whole.
    Taken,
    /// It goes with another file, and holds what this one doesn't.
    Strange,
    /// It can't be read.
    Damaged,
}

/// See [`Standing`].
pub fn standing(path: &Path) -> Standing {
    standing_of(path, &beside(path))
}

/// Whether the project at `path` is its file with changes beside it: the last, or those of the save
/// before where the last can't be read or aren't there.
pub fn in_two(path: &Path) -> bool {
    Files::open(path).is_ok_and(|files| files.laid(true).is_ok_and(|laid| laid.over.is_some()))
}

/// As [`standing`], of the file of changes at `changes` to the project file at `path` (the copy kept of
/// a project's file from the save before: the changes beside the file may be to that one).
pub fn standing_of(path: &Path, changes: &Path) -> Standing {
    let Ok(over) = ZipFile::open(changes) else { return Standing::None };
    let Ok(file) = ZipFile::open(path) else { return Standing::Strange };
    let Some(zip) = ZipReader::in_file(&over) else { return Standing::Damaged };
    let Ok(file) = zip_source(ZipReader::in_file(&file)) else { return Standing::Strange };
    let taken = {
        let facts: Option<Value> = zip.read(FACTS).and_then(|b| serde_json::from_slice(&b).ok());
        let gone = facts.as_ref().and_then(|f| f.get("gone")).and_then(Value::as_array);
        gone.is_some_and(|gone| {
            gone.iter().filter_map(Value::as_str).all(|n| file.zip.size(&format!("{}{n}", file.folder)).is_none())
        }) && zip
            .names()
            .filter(|n| *n != FACTS)
            .all(|n| (file.zip.size(n), file.zip.check_of(n)) == (zip.size(n), zip.check_of(n)))
    };
    match Looked::of(zip, &file, true) {
        Some(Looked::Goes(_)) => Standing::Goes,
        _ if taken => Standing::Taken,
        Some(Looked::Another) => Standing::Strange,
        Some(Looked::Damaged) | None => Standing::Damaged,
    }
}

/// Writes the project at `path`, its file with the changes beside it, to `to` as one project file,
/// a block at a time, `go_on` asked before each how far it is (0..1): once it says no the write is
/// given up ([`std::io::ErrorKind::Interrupted`]). False, and nothing written, when there are no
/// changes to its file; or, `last_only`, when the last can't be read: those of the save before are
/// never put in their place unasked.
pub fn write_together(
    path: &Path,
    last_only: bool,
    to: &mut dyn Write,
    unix_seconds: i64,
    go_on: &mut dyn FnMut(f32) -> bool,
) -> std::io::Result<bool> {
    let other = |e: Error| std::io::Error::other(e.to_string());
    let files = Files::open(path).map_err(other)?;
    let laid = files.laid(true).map_err(other)?;
    let Some(over) = laid.over.as_ref().filter(|o| !(last_only && o.before && files.over.is_some())) else {
        return Ok(false);
    };
    let folder = &laid.file.folder;
    let parts = laid.parts();
    let from = |changed: bool| if changed { &over.parts.zip } else { &laid.file.zip };
    let all: u64 = parts.iter().filter_map(|(n, c)| from(*c).size(&format!("{folder}{n}"))).sum();
    let mut done = 0u64;
    let mut zip = ZipStream::new(to, unix_seconds);
    // (as a save lays them out: the folder, the project's own record, then the rest by name)
    zip.folder(folder)?;
    let first = parts.get_key_value("data");
    for (name, changed) in first.into_iter().chain(parts.iter().filter(|(n, _)| **n != "data")) {
        let whole = format!("{folder}{name}");
        if name.ends_with('/') {
            zip.folder(&whole)?;
            continue;
        }
        zip.copied(&whole, from(*changed), &mut |n| {
            done += n;
            go_on(done as f32 / all.max(1) as f32)
        })?;
    }
    zip.finish()?;
    Ok(true)
}

#[cfg(test)]
mod tests;
