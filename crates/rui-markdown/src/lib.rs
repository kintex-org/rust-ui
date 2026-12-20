//! Markdown document model and incremental parser for streamed answers.
//!
//! The crate parses CommonMark with tables, task lists, strikethrough and bare
//! `http(s)` autolinks into owned data. Raw HTML becomes literal text and links
//! are data only: nothing is opened or fetched. [`MarkdownStream`] keeps
//! finished blocks and reparses only the trailing open block, so streaming work
//! does not grow with the document length.
//!
//! # Example
//!
//! ```rust
//! use rui_markdown::{Block, Inline, MarkdownStream};
//!
//! let mut stream = MarkdownStream::new();
//! stream.append("# Hello\n\nSome **bold** text");
//! assert_eq!(stream.blocks().len(), 2);
//! assert!(matches!(stream.blocks()[0].block, Block::Heading { level: 1, .. }));
//! stream.finish();
//! assert!(matches!(stream.blocks()[1].block, Block::Paragraph { .. }));
//! let _ = Inline::Text("owned".to_string());
//! ```

mod model;
mod parser;
mod stream;

pub use model::{Alignment, Block, Inline, List, ListItem, Table, TaskItem, TopBlock};
pub use stream::{BlockId, MarkdownStream, StreamDelta};
