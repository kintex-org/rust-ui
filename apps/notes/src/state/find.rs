//! The palette: quick open, full-text search, commands and links.

use std::time::Duration;

use rui::primitives::toast::ToastData;

use super::commands::Action;
use super::{AppState, Palette, Reply};
use crate::vault::NotePath;
use crate::vault::links::wiki_target;
use crate::vault::ops;
use crate::vault::search::{Hit, search};

/// Hits listed by the search.
const HITS: usize = 50;
/// Pause in typing after which the search runs.
const SEARCH_AFTER: Duration = Duration::from_millis(120);

/// An entry picked in the palette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    Open(NotePath),
    /// A search hit; `line` is 0 when only the name matched.
    Match {
        path: NotePath,
        line: usize,
        word: String,
    },
    Run(Action),
    MoveInto {
        path: NotePath,
        folder: NotePath,
    },
}

/// The latest search.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Results {
    /// The query these hits answer.
    pub query: String,
    pub hits: Vec<Hit>,
    /// Matching notes, including those beyond the listed ones.
    pub total: usize,
}

impl AppState {
    /// Acts on a palette entry once the palette is gone, so that a dialog it
    /// opens keeps the focus.
    pub(crate) fn choose(&self, choice: Choice) {
        self.close_palette();
        let state = self.clone();
        self.later(Duration::ZERO, move || match choice {
            Choice::Open(path) => state.open_note(&path),
            Choice::Match { path, line, word } => state.open_match(&path, line, &word),
            Choice::Run(action) => state.perform(action),
            Choice::MoveInto { path, folder } => state.move_to(&path, &folder),
        });
    }

    pub(crate) fn show_palette(&self, palette: Palette) {
        if self.0.folder.get_untracked().is_none() {
            return;
        }
        if self.0.palette.get_untracked().as_ref() != Some(&palette) {
            self.0.query.set(String::new());
            self.0.results.set(Results::default());
            self.0.palette.set(Some(palette));
        }
    }

    pub(crate) fn close_palette(&self) {
        self.0.palette.set(None);
    }

    /// Takes over the palette's input and searches when it is the search.
    pub(crate) fn set_query(&self, query: String) {
        if self.0.query.with_untracked(|old| *old == query) {
            return;
        }
        self.0.query.set(query);
        if self.0.palette.get_untracked() != Some(Palette::Search) {
            return;
        }
        self.cancel(self.0.search_timer.take());
        let state = self.clone();
        self.0.search_timer.set(self.later(SEARCH_AFTER, move || {
            state.0.search_timer.set(None);
            state.run_search();
        }));
    }

    fn run_search(&self) {
        let generation = self.0.search_generation.get() + 1;
        self.0.search_generation.set(generation);
        let query = self.0.query.get_untracked();
        let index = self.0.index.get_untracked();
        self.background(move || {
            let (hits, total) = search(&index, &query, HITS);
            Reply::Searched {
                generation,
                results: Results { query, hits, total },
            }
        });
    }

    /// Follows a link of the preview, written in the note at `from`.
    pub(crate) fn follow_link(&self, from: &NotePath, url: &str) {
        let index = self.0.index.get_untracked();
        if let Some(target) = wiki_target(url) {
            match index.resolve(&target, from) {
                Some(path) => self.open_note(&path),
                None => self.create_linked(from, &target),
            }
            return;
        }
        if url.contains("://") || url.starts_with("mailto:") {
            let opened = self.tree().map(|tree| tree.open_url(url));
            if !matches!(opened, Some(Ok(()))) {
                self.toast(ToastData::warning("That link cannot be opened").description(url));
            }
            return;
        }
        // A relative link to another note.
        match relative(from, url).filter(|path| index.notes.contains_key(path)) {
            Some(path) => self.open_note(&path),
            None => {
                self.toast(ToastData::warning("There is no note at that link").description(url))
            }
        }
    }

    /// Creates the note a wikilink names, next to the note holding the link or
    /// where the link says.
    fn create_linked(&self, from: &NotePath, target: &str) {
        let Some(fs) = self.fs() else {
            return;
        };
        let target = target.split('#').next().unwrap_or_default().trim();
        let (folder, name) = match target.rsplit_once('/') {
            Some((folder, name)) => (NotePath::parse(folder.trim_start_matches('/')), name),
            None => (Some(from.parent()), target),
        };
        let Some(folder) = folder else {
            self.toast(ToastData::warning("That link does not name a note"));
            return;
        };
        match ops::create_note(fs.as_ref(), &folder, name, b"") {
            Ok(path) => {
                self.index_note(&path, b"");
                self.open_note(&path);
                self.toast(ToastData::success(format!("Created {}", path.stem())));
                self.rescan();
            }
            Err(error) => self.toast(
                ToastData::error(format!("Could not create {name}")).description(error.to_string()),
            ),
        }
    }
}

/// The path a relative link in `from` points at. `None` when it leaves the
/// folder.
pub(super) fn relative(from: &NotePath, url: &str) -> Option<NotePath> {
    let url = url
        .split('#')
        .next()
        .unwrap_or_default()
        .replace("%20", " ");
    let mut parts: Vec<&str> = if url.starts_with('/') {
        Vec::new()
    } else {
        from.as_str()
            .rsplit_once('/')
            .map_or_else(Vec::new, |(folder, _)| folder.split('/').collect())
    };
    for part in url.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    NotePath::parse(&parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_links_stay_inside_the_folder() {
        let from = NotePath::parse("a/b/note.md").expect("valid");
        let to = |url| relative(&from, url).map(|path| path.as_str().to_string());
        assert_eq!(to("other.md").as_deref(), Some("a/b/other.md"));
        assert_eq!(to("../c%20d.md#top").as_deref(), Some("a/c d.md"));
        assert_eq!(to("/root.md").as_deref(), Some("root.md"));
        assert_eq!(to("../../../out.md"), None);
        assert_eq!(to("pics/a.png").as_deref(), Some("a/b/pics/a.png"));
    }
}
