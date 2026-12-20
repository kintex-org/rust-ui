//! Owned document model.

use std::ops::Range;

use crate::stream::BlockId;

/// Column alignment of a table cell.
///
/// # Example
///
/// ```rust
/// use rui_markdown::Alignment;
///
/// let alignments = [Alignment::Left, Alignment::None, Alignment::Right];
/// assert_eq!(alignments.len(), 3);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Alignment {
    /// No explicit alignment.
    None,
    /// Text aligned to the left.
    Left,
    /// Text centered in the cell.
    Center,
    /// Text aligned to the right.
    Right,
}

/// Inline content inside a block or another inline.
///
/// # Example
///
/// ```rust
/// use rui_markdown::Inline;
///
/// let text = Inline::Text("hello".to_string());
/// let strong = Inline::Strong(vec![text]);
/// assert!(matches!(strong, Inline::Strong(_)));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inline {
    /// Plain text. Raw HTML is also kept here as literal text.
    Text(String),
    /// Strong emphasis.
    Strong(Vec<Inline>),
    /// Emphasis.
    Emphasis(Vec<Inline>),
    /// Strikethrough.
    Strikethrough(Vec<Inline>),
    /// Inline code.
    Code(String),
    /// A link with its text, target and optional title.
    Link {
        /// Visible link text.
        text: Vec<Inline>,
        /// Destination URL or path; never fetched by this crate.
        target: String,
        /// Optional link title.
        title: Option<String>,
    },
    /// An image with alt text, target and optional title.
    Image {
        /// Plain alt text.
        alt: String,
        /// Image source; never fetched by this crate.
        target: String,
        /// Optional image title.
        title: Option<String>,
    },
    /// A line break that may be rendered as a space.
    SoftBreak,
    /// A line break that should be rendered as a line break.
    HardBreak,
}

/// A top-level block of the document.
///
/// # Example
///
/// ```rust
/// use rui_markdown::{Block, Inline};
///
/// let block = Block::Paragraph {
///     inlines: vec![Inline::Text("hi".to_string())],
/// };
/// assert!(matches!(block, Block::Paragraph { .. }));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// Heading with a level from 1 to 6.
    Heading {
        /// Heading level, `1` for `#` through `6` for `######`.
        level: u8,
        /// Heading content.
        inlines: Vec<Inline>,
    },
    /// A paragraph of inline content.
    Paragraph {
        /// Paragraph content.
        inlines: Vec<Inline>,
    },
    /// An ordered or unordered list.
    List(List),
    /// A block quote with nested blocks.
    Quote {
        /// Quoted content.
        blocks: Vec<Block>,
    },
    /// A fenced or indented code block.
    CodeBlock {
        /// Info string language, if present.
        language: Option<String>,
        /// Literal code text.
        text: String,
    },
    /// A table with header, body rows and column alignments.
    Table(Table),
    /// A thematic break.
    ThematicBreak,
}

/// A list with its items and tightness.
///
/// # Example
///
/// ```rust
/// use rui_markdown::{Block, List, ListItem};
///
/// let item = ListItem { task: None, blocks: vec![Block::ThematicBreak] };
/// let list = List { ordered: false, start: 1, tight: true, items: vec![item] };
/// assert!(!list.ordered);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct List {
    /// Whether the list is ordered.
    pub ordered: bool,
    /// First number of an ordered list, `1` for unordered lists.
    pub start: u64,
    /// Whether paragraphs in items are tight.
    pub tight: bool,
    /// List items in source order.
    pub items: Vec<ListItem>,
}

/// One item of a list.
///
/// # Example
///
/// ```rust
/// use rui_markdown::{Block, ListItem};
///
/// let item = ListItem { task: None, blocks: vec![Block::ThematicBreak] };
/// assert!(item.task.is_none());
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListItem {
    /// Task checkbox state when this is a task list item.
    pub task: Option<TaskItem>,
    /// Blocks inside the item.
    pub blocks: Vec<Block>,
}

/// State and source location of a task list checkbox.
///
/// # Example
///
/// ```rust
/// use rui_markdown::TaskItem;
///
/// let task = TaskItem { checked: true, marker: 2..5 };
/// assert!(task.checked);
/// assert_eq!(&task.marker, &(2..5));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskItem {
    /// Whether the checkbox is checked.
    pub checked: bool,
    /// Byte range of the `[x]` or `[ ]` marker in the source.
    pub marker: Range<usize>,
}

/// A table with header, body rows and alignments.
///
/// # Example
///
/// ```rust
/// use rui_markdown::{Alignment, Inline, Table};
///
/// let table = Table {
///     alignments: vec![Alignment::Left],
///     head: vec![vec![Inline::Text("a".to_string())]],
///     rows: vec![vec![vec![Inline::Text("1".to_string())]]],
/// };
/// assert_eq!(table.rows.len(), 1);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    /// Alignment for each column.
    pub alignments: Vec<Alignment>,
    /// Header cells, each holding its inline content.
    pub head: Vec<Vec<Inline>>,
    /// Body rows, each row holding its cells' inline content.
    pub rows: Vec<Vec<Vec<Inline>>>,
}

/// A top-level block with identity, revision and source range.
///
/// # Example
///
/// ```rust
/// use rui_markdown::MarkdownStream;
///
/// let mut stream = MarkdownStream::new();
/// stream.append("# Title\n");
/// let block = &stream.blocks()[0];
/// assert!(block.source_range.start <= block.source_range.end);
/// assert_eq!(block.revision, 1);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopBlock {
    /// Stable identity assigned when the block first appears.
    pub id: BlockId,
    /// Revision that changes only when the block content changes.
    pub revision: u64,
    /// Byte range of the block in [`crate::MarkdownStream::source`].
    pub source_range: Range<usize>,
    /// Parsed block content.
    pub block: Block,
}
