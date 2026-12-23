//! One open note: its text, its save state and the content the file is expected
//! to hold.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};

use rui::events::TimerId;
use rui::primitives::text_area::TextFieldHandle;
use rui::reactive::{Owner, Signal, signal};

use crate::vault::document::{Decoded, ReadOnly, TextFormat, decode, encode};
use crate::vault::{FileSystem, NotePath, SaveError};

/// What the status bar says about a note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SaveState {
    /// The file holds the text.
    Saved,
    /// Edits wait for the next save.
    Unsaved,
    /// A worker is writing.
    Saving,
    /// Writing failed; the edits are only in memory.
    Failed(String),
    /// The file changed on disk and the text has edits; the user has to choose.
    Conflict,
    /// The file was deleted or moved by another program.
    Deleted,
}

/// Whether the content of a note has arrived.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Load {
    Loading,
    Ready,
    Failed(String),
}

/// What the file is known to hold. Shared with save jobs, which hold the lock
/// while they write, so a save on the UI thread never interleaves with them.
#[derive(Debug, Default)]
pub(crate) struct DiskState {
    pub bytes: Vec<u8>,
    /// The edit revision the file holds.
    pub written: u64,
}

pub(crate) type Disk = Arc<Mutex<DiskState>>;

pub(crate) fn lock(disk: &Disk) -> MutexGuard<'_, DiskState> {
    disk.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Writes `text` over the content the file is expected to hold. Does nothing
/// when a later or equal revision is already written.
pub(crate) fn write(
    disk: &Disk,
    fs: &dyn FileSystem,
    path: &NotePath,
    text: &str,
    format: TextFormat,
    revision: u64,
) -> Result<(), SaveError> {
    let mut disk = lock(disk);
    if revision <= disk.written {
        return Ok(());
    }
    let data = encode(text, format);
    if data != disk.bytes {
        match fs.replace(path, &disk.bytes, &data) {
            Ok(()) => {}
            // Someone else wrote exactly what we were about to write.
            Err(SaveError::Changed(Some(theirs))) if theirs == data => {}
            Err(error) => return Err(error),
        }
        disk.bytes = data;
    }
    disk.written = revision;
    Ok(())
}

/// An open note. Its signals live as long as its tab.
pub(crate) struct Document {
    pub id: u64,
    pub owner: Owner,
    pub path: Signal<NotePath>,
    pub load: Signal<Load>,
    pub text: Signal<String>,
    /// A copy of the text that follows it with a delay, for the preview and the
    /// word count.
    pub settled: Signal<String>,
    pub state: Signal<SaveState>,
    pub read_only: Signal<Option<ReadOnly>>,
    pub format: Cell<TextFormat>,
    /// Counts edits.
    pub revision: Cell<u64>,
    pub disk: Disk,
    pub autosave: Cell<Option<TimerId>>,
    pub settle: Cell<Option<TimerId>>,
    pub editor: RefCell<TextFieldHandle>,
}

impl PartialEq for Document {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Document {
    /// A tab for `path` whose content is still being read.
    pub(crate) fn new(id: u64, owner: Owner, path: NotePath) -> Rc<Self> {
        owner.clone().with(|| {
            Rc::new(Self {
                id,
                owner,
                path: signal(path),
                load: signal(Load::Loading),
                text: signal(String::new()),
                settled: signal(String::new()),
                state: signal(SaveState::Saved),
                read_only: signal(None),
                format: Cell::new(TextFormat::default()),
                revision: Cell::new(0),
                disk: Disk::default(),
                autosave: Cell::new(None),
                settle: Cell::new(None),
                editor: RefCell::new(TextFieldHandle::new()),
            })
        })
    }

    /// Takes over content from disk, dropping the edits that were not written.
    pub(crate) fn adopt(&self, bytes: Vec<u8>) {
        let Decoded {
            text,
            format,
            read_only,
        } = decode(&bytes);
        {
            let mut disk = lock(&self.disk);
            disk.bytes = bytes;
            disk.written = self.revision.get();
        }
        self.format.set(format);
        self.read_only.set(read_only);
        self.settled.set(text.clone());
        self.text.set(text);
        self.state.set(SaveState::Saved);
        self.load.set(Load::Ready);
    }

    /// Whether the text holds edits the file does not.
    pub(crate) fn dirty(&self) -> bool {
        self.revision.get() > lock(&self.disk).written
    }

    /// The file content the current text stands for.
    pub(crate) fn encoded(&self) -> Vec<u8> {
        self.text
            .with_untracked(|text| encode(text, self.format.get()))
    }

    /// Whether edits are possible.
    pub(crate) fn editable(&self) -> bool {
        self.load.get_untracked() == Load::Ready && self.read_only.get_untracked().is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::MemoryFs;

    fn disk(content: &str) -> Disk {
        Arc::new(Mutex::new(DiskState {
            bytes: content.as_bytes().to_vec(),
            written: 0,
        }))
    }

    #[test]
    fn a_late_job_never_overwrites_a_newer_revision() {
        let fs = MemoryFs::new("Notes").with_file("a.md", "one");
        let path = NotePath::parse("a.md").expect("valid");
        let disk = disk("one");
        let format = TextFormat::default();
        write(&disk, &fs, &path, "three", format, 2).expect("newer");
        write(&disk, &fs, &path, "two", format, 1).expect("ignored");
        assert_eq!(fs.content("a.md").as_deref(), Some(&b"three"[..]));
    }

    #[test]
    fn an_outside_change_is_reported_unless_it_matches() {
        let fs = MemoryFs::new("Notes").with_file("a.md", "theirs");
        let path = NotePath::parse("a.md").expect("valid");
        let disk = disk("read");
        let format = TextFormat::default();
        let conflict = write(&disk, &fs, &path, "mine", format, 1);
        assert_eq!(conflict, Err(SaveError::Changed(Some(b"theirs".to_vec()))));
        assert_eq!(fs.content("a.md").as_deref(), Some(&b"theirs"[..]));
        write(&disk, &fs, &path, "theirs", format, 1).expect("same content");
        assert_eq!(lock(&disk).written, 1);
    }
}
