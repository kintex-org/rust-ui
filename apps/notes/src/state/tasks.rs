//! Ticking a task in the preview writes back to the note's source.

use std::ops::Range;

use rui::markdown::{Block, MarkdownStream};

/// The source ranges of the `[ ]` and `[x]` markers in document order, which
/// is the order the preview numbers its checkboxes in.
fn markers(source: &str) -> Vec<Range<usize>> {
    fn walk(block: &Block, found: &mut Vec<Range<usize>>) {
        match block {
            Block::List(list) => {
                for item in &list.items {
                    if let Some(task) = &item.task {
                        found.push(task.marker.clone());
                    }
                    item.blocks.iter().for_each(|block| walk(block, found));
                }
            }
            Block::Quote { blocks } => blocks.iter().for_each(|block| walk(block, found)),
            _ => {}
        }
    }
    let mut stream = MarkdownStream::new();
    stream.set_source(source);
    stream.finish();
    let mut found = Vec::new();
    for top in stream.blocks() {
        walk(&top.block, &mut found);
    }
    found
}

/// `source` with the task number `index` set to `checked`, or `None` when
/// there is no such task.
pub(crate) fn set_task(source: &str, index: usize, checked: bool) -> Option<String> {
    let marker = markers(source).into_iter().nth(index)?;
    let old = source.get(marker.clone())?;
    let inner = old.strip_prefix('[')?.strip_suffix(']')?;
    if inner.chars().count() != 1 {
        return None;
    }
    let mut updated = source.to_string();
    updated.replace_range(marker, if checked { "[x]" } else { "[ ]" });
    Some(updated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasks_are_numbered_in_document_order() {
        let source = "- [ ] a\n  - [x] nested\n- [ ] b\n\n> - [ ] quoted\n\n```\n- [ ] code\n```\n\n1. [X] last\n";
        assert_eq!(markers(source).len(), 5);
        assert_eq!(
            set_task(source, 1, false).as_deref(),
            Some(source.replace("[x] nested", "[ ] nested").as_str())
        );
        assert_eq!(
            set_task(source, 3, true).as_deref(),
            Some(source.replace("[ ] quoted", "[x] quoted").as_str())
        );
        assert_eq!(
            set_task(source, 4, false).as_deref(),
            Some(source.replace("[X]", "[ ]").as_str())
        );
        assert_eq!(set_task(source, 5, true), None);
    }

    #[test]
    fn line_endings_and_surrounding_text_stay_untouched() {
        let source = "# Ä\r\n\r\n- [ ] Überprüfen\r\nohne Ende";
        assert_eq!(
            set_task(source, 0, true).as_deref(),
            Some("# Ä\r\n\r\n- [x] Überprüfen\r\nohne Ende")
        );
    }
}
