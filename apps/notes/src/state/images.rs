//! The local pictures a note refers to, for the preview. Nothing is loaded
//! from the network.

use std::collections::HashMap;

use rui::markdown::{Block, Inline, MarkdownStream};

use super::AppState;
use super::find::relative;
use crate::vault::NotePath;

fn inline_targets<'a>(inlines: &'a [Inline], found: &mut Vec<&'a str>) {
    for inline in inlines {
        match inline {
            Inline::Image { target, .. } => found.push(target),
            Inline::Strong(inner) | Inline::Emphasis(inner) | Inline::Strikethrough(inner) => {
                inline_targets(inner, found);
            }
            Inline::Link { text, .. } => inline_targets(text, found),
            _ => {}
        }
    }
}

fn block_targets<'a>(block: &'a Block, found: &mut Vec<&'a str>) {
    match block {
        Block::Paragraph { inlines } => inline_targets(inlines, found),
        Block::List(list) => {
            for item in &list.items {
                item.blocks
                    .iter()
                    .for_each(|block| block_targets(block, found));
            }
        }
        Block::Quote { blocks } => blocks.iter().for_each(|block| block_targets(block, found)),
        _ => {}
    }
}

impl AppState {
    /// Where the pictures of the note at `from` are on disk, by the target
    /// written in its source. Only files inside the notes folder count.
    pub(crate) fn images(&self, from: &NotePath, source: &str) -> HashMap<String, String> {
        let mut images = HashMap::new();
        // Most notes have none; parsing is only worth it then.
        if !source.contains("![") {
            return images;
        }
        let Some(fs) = self.fs() else {
            return images;
        };
        let mut stream = MarkdownStream::new();
        stream.set_source(source);
        stream.finish();
        let mut targets = Vec::new();
        for top in stream.blocks() {
            block_targets(&top.block, &mut targets);
        }
        for target in targets {
            if target.contains("://") {
                continue;
            }
            let file = relative(from, target)
                .filter(|path| fs.kind(path).is_some())
                .and_then(|path| fs.host_path(&path));
            if let Some(file) = file.as_deref().and_then(|file| file.to_str()) {
                images.insert(target.to_string(), file.to_string());
            }
        }
        images
    }
}
