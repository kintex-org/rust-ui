//! Creating, renaming, moving, deleting and importing notes.

use std::fmt;
use std::path::{Path, PathBuf};

use super::fs::{EntryKind, FileSystem, FsError};
use super::path::{NameError, NotePath, check_name, is_markdown_name};

/// Folder deleted notes are moved to. It is hidden from the tree and search.
pub(crate) const TRASH: &str = ".trash";

/// Why a note operation did not happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OpError {
    Name(NameError),
    Fs(FsError),
}

impl fmt::Display for OpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name(error) => error.fmt(f),
            Self::Fs(error) => error.fmt(f),
        }
    }
}

impl From<NameError> for OpError {
    fn from(error: NameError) -> Self {
        Self::Name(error)
    }
}

impl From<FsError> for OpError {
    fn from(error: FsError) -> Self {
        Self::Fs(error)
    }
}

/// The file name for a note the user called `name`: the checked name, with
/// `.md` added unless it already is a Markdown name.
pub(crate) fn note_name(name: &str) -> Result<String, NameError> {
    let name = check_name(name)?;
    Ok(if is_markdown_name(name) {
        name.to_string()
    } else {
        format!("{name}.md")
    })
}

/// Splits a file name into its stem and its extension with the dot.
fn split_name(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    }
}

/// The first of "name.md", "name 2.md", "name 3.md" … that is free in `folder`.
pub(crate) fn free_path(
    fs: &dyn FileSystem,
    folder: &NotePath,
    name: &str,
    kind: EntryKind,
) -> NotePath {
    let (stem, extension) = match kind {
        EntryKind::File => split_name(name),
        EntryKind::Folder => (name, ""),
    };
    let mut candidate = folder.join(name);
    let mut number = 1;
    while fs.kind(&candidate).is_some() {
        number += 1;
        candidate = folder.join(&format!("{stem} {number}{extension}"));
    }
    candidate
}

/// Writes a new file, picking a free name. Used where the user did not choose
/// the exact name.
pub(crate) fn create_free(
    fs: &dyn FileSystem,
    folder: &NotePath,
    name: &str,
    data: &[u8],
) -> Result<NotePath, FsError> {
    // Another program may take the name between the check and the write.
    for _ in 0..16 {
        let path = free_path(fs, folder, name, EntryKind::File);
        match fs.create_new(&path, data) {
            Ok(()) => return Ok(path),
            Err(FsError::Exists) => {}
            Err(error) => return Err(error),
        }
    }
    Err(FsError::Exists)
}

/// Creates an empty note with the name the user typed.
pub(crate) fn create_note(
    fs: &dyn FileSystem,
    folder: &NotePath,
    name: &str,
    data: &[u8],
) -> Result<NotePath, OpError> {
    let path = folder.join(&note_name(name)?);
    fs.create_new(&path, data)?;
    Ok(path)
}

/// Creates a folder with the name the user typed.
pub(crate) fn create_folder(
    fs: &dyn FileSystem,
    folder: &NotePath,
    name: &str,
) -> Result<NotePath, OpError> {
    let path = folder.join(check_name(name)?);
    fs.create_folder(&path)?;
    Ok(path)
}

/// Renames a note or folder in place. A note keeps a Markdown extension.
pub(crate) fn rename(
    fs: &dyn FileSystem,
    path: &NotePath,
    name: &str,
) -> Result<NotePath, OpError> {
    let name = match fs.kind(path) {
        Some(EntryKind::Folder) => check_name(name)?.to_string(),
        _ => note_name(name)?,
    };
    let target = path.parent().join(&name);
    if target != *path {
        fs.rename(path, &target)?;
    }
    Ok(target)
}

/// Moves a note or folder into another folder under the same name.
pub(crate) fn move_to(
    fs: &dyn FileSystem,
    path: &NotePath,
    folder: &NotePath,
) -> Result<NotePath, OpError> {
    let target = folder.join(path.name());
    if target != *path {
        fs.rename(path, &target)?;
    }
    Ok(target)
}

/// Moves a note or folder into the trash folder under a free name and returns
/// where it went.
pub(crate) fn trash(fs: &dyn FileSystem, path: &NotePath) -> Result<NotePath, FsError> {
    let kind = fs.kind(path).ok_or(FsError::NotFound)?;
    let trash = NotePath::root().join(TRASH);
    match fs.create_folder(&trash) {
        Ok(()) | Err(FsError::Exists) => {}
        Err(error) => return Err(error),
    }
    let target = free_path(fs, &trash, path.name(), kind);
    fs.rename(path, &target)?;
    Ok(target)
}

/// What an import did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Imported {
    /// The new notes.
    pub notes: Vec<NotePath>,
    /// Dropped files that were not imported, with the reason.
    pub skipped: Vec<(String, String)>,
}

/// Copies Markdown and text files into `folder`. Text files become notes; other
/// files are left alone.
pub(crate) fn import(fs: &dyn FileSystem, sources: &[PathBuf], folder: &NotePath) -> Imported {
    let mut imported = Imported::default();
    for source in sources {
        let display = file_name(source);
        match import_one(fs, source, folder) {
            Ok(path) => imported.notes.push(path),
            Err(reason) => imported.skipped.push((display, reason)),
        }
    }
    imported
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn import_one(fs: &dyn FileSystem, source: &Path, folder: &NotePath) -> Result<NotePath, String> {
    let name = file_name(source);
    let (stem, extension) = split_name(&name);
    let text_file = extension.eq_ignore_ascii_case(".txt");
    if !text_file && !is_markdown_name(&name) {
        return Err(String::from(
            "Only Markdown and text files can be imported.",
        ));
    }
    let name = if text_file {
        format!("{stem}.md")
    } else {
        name.clone()
    };
    // Names from elsewhere may use characters this app does not accept.
    let name = note_name(&sanitize(&name)).map_err(|error| error.to_string())?;
    let data = fs
        .read_external(source)
        .map_err(|error| error.to_string())?;
    create_free(fs, folder, &name, &data).map_err(|error| error.to_string())
}

/// Replaces what a note name may not contain.
fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim_start_matches('.').trim();
    if cleaned.is_empty() || check_name(cleaned) == Err(NameError::Reserved) {
        format!("Imported {cleaned}")
    } else {
        cleaned.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::{DiskFs, MemoryFs, testing::TempDir};

    fn path(text: &str) -> NotePath {
        NotePath::parse(text).expect("valid path")
    }

    #[test]
    fn deleting_keeps_both_notes_with_the_same_name() {
        let temp = TempDir::new("trash");
        let disk = DiskFs::open(temp.path()).unwrap();
        disk.create_folder(&path("a")).unwrap();
        disk.create_new(&path("x.md"), b"first").unwrap();
        disk.create_new(&path("a/x.md"), b"second").unwrap();
        assert_eq!(trash(&disk, &path("x.md")).unwrap(), path(".trash/x.md"));
        assert_eq!(
            trash(&disk, &path("a/x.md")).unwrap(),
            path(".trash/x 2.md")
        );
        assert_eq!(disk.read(&path(".trash/x.md")).unwrap(), b"first");
        assert_eq!(disk.read(&path(".trash/x 2.md")).unwrap(), b"second");
        assert_eq!(trash(&disk, &path("a")).unwrap(), path(".trash/a"));
        disk.create_folder(&path("a")).unwrap();
        assert_eq!(trash(&disk, &path("a")).unwrap(), path(".trash/a 2"));
    }

    #[test]
    fn names_that_collide_are_refused_or_numbered() {
        let fs = MemoryFs::new("Notes").with_file("Plan.md", "old");
        let root = NotePath::root();
        assert_eq!(
            create_note(&fs, &root, "Plan", b""),
            Err(OpError::Fs(FsError::Exists))
        );
        assert_eq!(
            create_note(&fs, &root, "../Plan", b""),
            Err(OpError::Name(NameError::Separator))
        );
        assert_eq!(
            create_free(&fs, &root, "Plan.md", b"new").unwrap(),
            path("Plan 2.md")
        );
        assert_eq!(fs.content("Plan.md"), Some(b"old".to_vec()));
    }

    #[test]
    fn umlaut_names_work_on_disk() {
        let temp = TempDir::new("umlaut");
        let disk = DiskFs::open(temp.path()).unwrap();
        let folder = create_folder(&disk, &NotePath::root(), "Über uns").unwrap();
        let note = create_note(&disk, &folder, "Gänsefüßchen", "„Hallo“".as_bytes()).unwrap();
        assert_eq!(note.as_str(), "Über uns/Gänsefüßchen.md");
        let renamed = rename(&disk, &note, "Ärger").unwrap();
        assert_eq!(disk.read(&renamed).unwrap(), "„Hallo“".as_bytes());
    }

    #[test]
    fn import_copies_markdown_and_text_files() {
        let fs = MemoryFs::new("Notes")
            .with_file("a.md", "mine")
            .with_external("/in/a.md", "theirs")
            .with_external("/in/b.txt", "text")
            .with_external("/in/c.png", "png")
            .with_external("/in/what?.md", "q");
        let sources = [
            "/in/a.md",
            "/in/b.txt",
            "/in/c.png",
            "/in/what?.md",
            "/in/gone.md",
        ]
        .map(PathBuf::from);
        let report = import(&fs, &sources, &NotePath::root());
        assert_eq!(
            report.notes,
            [path("a 2.md"), path("b.md"), path("what-.md")]
        );
        assert_eq!(report.skipped.len(), 2);
        assert_eq!(fs.content("a.md"), Some(b"mine".to_vec()));
    }
}
