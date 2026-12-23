//! Shared \`view!\` syntax parsing and template comparison for rust-ui.
//!
//! \`rui-macros\` uses the token parser to expand \`view!\`. Tooling uses the same
//! parser to scan source files and compute hot-reload patches without \`syn\` in
//! the running app.
//!
//! # Features
//!
//! - \`source-scan\` (enabled by default) adds \`scan_file\` and \`diff_source\` and
//!   enables the \`span-locations\` feature of \`proc-macro2\`. \`rui-macros\` depends
//!   on this crate with \`default-features = false\`, so normal proc-macro builds
//!   keep spans without line and column tracking.
//!
//! # Example
//!
//! Source positions use one-based lines and one-based character columns, so
//! they line up with \`line!()\` and \`column!()\`:
//!
//! \`\`\`
//! use rui_template::SourcePosition;
//! let position = SourcePosition::new(4, 11);
//! assert_eq!(position.to_string(), "4:11");
//! \`\`\`

mod parser;

pub use parser::{
    Attribute, ElementNode, ForNode, Node, RUI3001_VIEW_SYNTAX, ShowNode, TagPath, expr_is_lit_str,
    parse_view,
};

pub use types::{
    ChildAddress, ChildList, ClassLiteral, ClassMacroKind, ClassMacroModel, DiffOutcome, MacroKind,
    ParentAnchor, Patch, RebuildReason, SourceLocation, SourcePosition, StaticAttr,
    StaticAttrValue, StaticChildSpec, StaticElementSpec, SyntaxError, TAG_ROLES, tag_role,
};

mod types;

#[cfg(feature = "source-scan")]
mod class_macro;
#[cfg(feature = "source-scan")]
mod diff;
#[cfg(feature = "source-scan")]
mod model;
#[cfg(feature = "source-scan")]
mod scan;
#[cfg(feature = "source-scan")]
mod syntax;

#[cfg(feature = "source-scan")]
pub use diff::diff_source;
#[cfg(feature = "source-scan")]
pub use model::{
    AttributeModel, DynamicExpr, ElementKind, ElementModel, FileScan, ForHeader, MacroSite,
    NestedMacro, ShowHeader, TemplateNode, ViewTemplate,
};
#[cfg(feature = "source-scan")]
pub use scan::scan_file;
