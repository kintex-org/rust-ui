//! The in-memory index of a notes folder: its tree, the notes' text for search,
//! and their links for backlinks.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use super::fs::{EntryKind, FileSystem, FsError, Stamp};
use super::links::wikilinks;
use super::path::{NotePath, is_markdown_name};
use super::text::fold;

/// Text of a single note that is searched; the rest of a longer file is not.
const INDEXED_BYTES: usize = 1024 * 1024;
/// Notes beyond this are not indexed, so a wrong folder cannot fill memory.
const MAX_NOTES: usize = 20_000;
/// Deeper folders are not walked.
const MAX_DEPTH: usize = 16;

/// One indexed note.
#[derive(Debug)]
pub(crate) struct Note {
    pub path: NotePath,
    pub stamp: Stamp,
    pub text: String,
    pub folded: String,
    /// Targets of the note's wikilinks.
    pub links: Vec<String>,
}

impl Note {
    fn new(path: NotePath, stamp: Stamp, bytes: &[u8]) -> Self {
        let bytes = &bytes[..bytes.len().min(INDEXED_BYTES)];
        let text = String::from_utf8_lossy(bytes).replace("\r\n", "\n");
        let folded = fold(&text);
        let links = wikilinks(&text)
            .into_iter()
            .map(|link| link.target)
            .collect();
        Self {
            path,
            stamp,
            text,
            folded,
            links,
        }
    }
}

/// A note that links to another one, with the line holding the link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Backlink {
    pub path: NotePath,
    pub line: String,
}

/// The notes and folders of one scan.
#[derive(Debug, Default)]
pub(crate) struct Index {
    pub notes: BTreeMap<NotePath, Arc<Note>>,
    pub folders: BTreeSet<NotePath>,
    /// Notes by folded name without extension.
    stems: HashMap<String, Vec<NotePath>>,
    /// Some notes or folders were left out.
    pub truncated: bool,
}

impl Index {
    /// Walks the folder. Notes whose stamp did not change are taken from
    /// `previous` without reading them again.
    pub(crate) fn scan(fs: &dyn FileSystem, previous: &Index) -> Result<Self, FsError> {
        let mut index = Self::default();
        let mut pending = vec![(NotePath::root(), 0)];
        while let Some((folder, depth)) = pending.pop() {
            let entries = match fs.list(&folder) {
                Ok(entries) => entries,
                Err(error) if folder.is_root() => return Err(error),
                // One unreadable folder does not hide the others.
                Err(_) => continue,
            };
            for entry in entries {
                if entry.name.starts_with('.') {
                    continue;
                }
                let path = folder.join(&entry.name);
                match entry.kind {
                    EntryKind::Folder if depth < MAX_DEPTH => {
                        index.folders.insert(path.clone());
                        pending.push((path, depth + 1));
                    }
                    EntryKind::Folder => index.truncated = true,
                    EntryKind::File if is_markdown_name(&entry.name) => {
                        if index.notes.len() >= MAX_NOTES {
                            index.truncated = true;
                            continue;
                        }
                        let unchanged = previous.notes.get(&path).filter(|note| {
                            note.stamp.modified.is_some() && note.stamp == entry.stamp
                        });
                        let note = match unchanged {
                            Some(note) => Arc::clone(note),
                            None => {
                                // An unreadable note is still listed.
                                let bytes = fs.read(&path).unwrap_or_default();
                                Arc::new(Note::new(path.clone(), entry.stamp, &bytes))
                            }
                        };
                        index.notes.insert(path, note);
                    }
                    EntryKind::File => {}
                }
            }
        }
        index.collect_stems();
        Ok(index)
    }

    fn collect_stems(&mut self) {
        self.stems.clear();
        for path in self.notes.keys() {
            self.stems
                .entry(fold(path.stem()))
                .or_default()
                .push(path.clone());
        }
    }

    /// A copy in which one note has new content, after it was saved.
    pub(crate) fn with_note(&self, path: &NotePath, bytes: &[u8]) -> Self {
        let mut index = Self {
            notes: self.notes.clone(),
            folders: self.folders.clone(),
            stems: self.stems.clone(),
            truncated: self.truncated,
        };
        // Without a time the next scan reads the file again.
        let stamp = Stamp {
            modified: None,
            len: bytes.len() as u64,
        };
        let known = index.notes.insert(
            path.clone(),
            Arc::new(Note::new(path.clone(), stamp, bytes)),
        );
        if known.is_none() {
            index.collect_stems();
        }
        index
    }

    /// A copy with one more folder, after it was created.
    pub(crate) fn with_folder(&self, path: &NotePath) -> Self {
        let mut index = self.rebuilt(|found| Some(found.clone()));
        index.folders.insert(path.clone());
        index
    }

    /// A copy without the note or folder at `path` and everything inside.
    pub(crate) fn without(&self, path: &NotePath) -> Self {
        self.rebuilt(|found| (!found.is_within(path)).then(|| found.clone()))
    }

    /// A copy in which `from` and everything inside lives at `to`.
    pub(crate) fn moved(&self, from: &NotePath, to: &NotePath) -> Self {
        self.rebuilt(|found| {
            Some(if found.is_within(from) {
                found.moved(from, to)
            } else {
                found.clone()
            })
        })
    }

    /// A copy with every path passed through `map`, which may drop it.
    fn rebuilt(&self, map: impl Fn(&NotePath) -> Option<NotePath>) -> Self {
        let notes = self
            .notes
            .iter()
            .filter_map(|(path, note)| {
                let target = map(path)?;
                let note = if target == *path {
                    Arc::clone(note)
                } else {
                    Arc::new(Note {
                        path: target.clone(),
                        stamp: note.stamp,
                        text: note.text.clone(),
                        folded: note.folded.clone(),
                        links: note.links.clone(),
                    })
                };
                Some((target, note))
            })
            .collect();
        let mut index = Self {
            notes,
            folders: self.folders.iter().filter_map(&map).collect(),
            stems: HashMap::new(),
            truncated: self.truncated,
        };
        index.collect_stems();
        index
    }

    /// The note a link target in `from` names: by name, or by the end of its
    /// path when the target has folders. A note in the same folder wins, then
    /// the one closest to the notes folder.
    pub(crate) fn resolve(&self, target: &str, from: &NotePath) -> Option<NotePath> {
        let target = target.split('#').next().unwrap_or_default().trim();
        if target.is_empty() {
            return Some(from.clone());
        }
        let target = fold(target.trim_start_matches('/'));
        let target = target.strip_suffix(".md").unwrap_or(&target);
        let (folders, name) = match target.rsplit_once('/') {
            Some((folders, name)) => (Some(folders), name),
            None => (None, target),
        };
        let candidates = self.stems.get(name)?;
        let folder = from.parent();
        candidates
            .iter()
            .filter(|path| {
                folders.is_none_or(|folders| {
                    let parent = fold(path.parent().as_str());
                    parent == folders || parent.ends_with(&format!("/{folders}"))
                })
            })
            .min_by_key(|path| {
                (
                    path.parent() != folder,
                    path.parts().count(),
                    (*path).clone(),
                )
            })
            .cloned()
    }

    /// The notes that link to `path`.
    pub(crate) fn backlinks(&self, path: &NotePath) -> Vec<Backlink> {
        let stem = fold(path.stem());
        let mut found = Vec::new();
        for note in self.notes.values() {
            if note.path == *path {
                continue;
            }
            let links_here = note.links.iter().any(|target| {
                // Cheap check first: resolving walks the candidates.
                fold(target).contains(&stem)
                    && self.resolve(target, &note.path).as_ref() == Some(path)
            });
            if !links_here {
                continue;
            }
            let line = wikilinks(&note.text)
                .into_iter()
                .find(|link| self.resolve(&link.target, &note.path).as_ref() == Some(path))
                .map(|link| line_around(&note.text, link.range.start))
                .unwrap_or_default();
            found.push(Backlink {
                path: note.path.clone(),
                line,
            });
        }
        found
    }
}

/// The trimmed line of `text` holding byte `at`.
fn line_around(text: &str, at: usize) -> String {
    let start = text[..at].rfind('\n').map_or(0, |index| index + 1);
    let end = text[at..].find('\n').map_or(text.len(), |index| at + index);
    text[start..end].trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::MemoryFs;

    fn path(text: &str) -> NotePath {
        NotePath::parse(text).expect("valid path")
    }

    fn sample() -> MemoryFs {
        MemoryFs::new("Notes")
            .with_file("Home.md", "Start at [[plan]] and [[Über uns]].")
            .with_file("work/Plan.md", "# Plan\n\n`[[Home]]`")
            .with_file("work/Home.md", "")
            .with_file("Plan.md", "see [[work/Plan]]")
            .with_file("U\u{308}ber uns.md", "")
            .with_file(".trash/old.md", "[[Home]]")
            .with_file("image.png", "")
    }

    #[test]
    fn scans_notes_and_folders_without_hidden_ones() {
        let index = Index::scan(&sample(), &Index::default()).unwrap();
        assert_eq!(index.notes.len(), 5);
        assert_eq!(index.folders.iter().collect::<Vec<_>>(), [&path("work")]);
    }

    #[test]
    fn resolves_names_folders_and_decomposed_umlauts() {
        let index = Index::scan(&sample(), &Index::default()).unwrap();
        let home = path("Home.md");
        assert_eq!(index.resolve("plan", &home), Some(path("Plan.md")));
        assert_eq!(
            index.resolve("work/plan", &home),
            Some(path("work/Plan.md"))
        );
        assert_eq!(
            index.resolve("Home#top", &path("work/Plan.md")),
            Some(path("work/Home.md")),
            "the note in the same folder wins"
        );
        assert_eq!(
            index.resolve("Über uns", &home),
            Some(path("U\u{308}ber uns.md"))
        );
        assert_eq!(index.resolve("Missing", &home), None);
    }

    #[test]
    fn backlinks_skip_code_and_the_trash() {
        let index = Index::scan(&sample(), &Index::default()).unwrap();
        assert_eq!(index.backlinks(&path("Home.md")), Vec::new());
        assert_eq!(
            index.backlinks(&path("work/Plan.md")),
            [Backlink {
                path: path("Plan.md"),
                line: String::from("see [[work/Plan]]"),
            }]
        );
    }

    #[test]
    fn a_rescan_reads_only_changed_notes() {
        let fs = sample();
        let first = Index::scan(&fs, &Index::default()).unwrap();
        fs.write("Plan.md", "new text");
        let second = Index::scan(&fs, &first).unwrap();
        let home = path("Home.md");
        assert!(Arc::ptr_eq(&first.notes[&home], &second.notes[&home]));
        assert_eq!(second.notes[&path("Plan.md")].text, "new text");
    }
}
