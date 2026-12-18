//! Machine-readable diagnostics produced by the class parser.

use std::fmt;
use std::ops::Range;

/// Style-parser error code for an unknown utility class.
pub const RUI1001_UNKNOWN_CLASS: &str = "RUI1001";
/// Style-parser error code for a missing theme token.
pub const RUI1002_UNKNOWN_TOKEN: &str = "RUI1002";
/// Style-parser error code for an unknown variant prefix.
pub const RUI1003_UNKNOWN_VARIANT: &str = "RUI1003";
/// Style-parser error code for an invalid utility value.
pub const RUI1004_INVALID_VALUE: &str = "RUI1004";
/// Style-parser error code for an empty class token.
pub const RUI1005_EMPTY_CLASS: &str = "RUI1005";

/// A parse or resolution diagnostic with a code, message, suggestion, and source span.
///
/// Codes use the `RUI1xxx` range reserved for `rui-style`; see `docs/content/5.reference/error-codes.md`.
///
/// # Example
///
/// ```rust
/// use rui_style::{Diagnostic, RUI1001_UNKNOWN_CLASS};
///
/// let d = Diagnostic::new(RUI1001_UNKNOWN_CLASS, "unknown class `flx`", 0..3)
///     .with_suggestion("flex");
/// assert_eq!(d.code, "RUI1001");
/// assert!(d.to_string().contains("flex"));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// Stable error code in the `RUIxxxx` namespace.
    pub code: &'static str,
    /// Human-readable explanation.
    pub message: String,
    /// Suggested replacement, if the parser can infer one.
    pub suggestion: Option<String>,
    /// Byte span in the parsed class string.
    pub span: Range<usize>,
}

impl Diagnostic {
    /// Creates a diagnostic without a suggestion.
    ///
    /// ```rust
    /// use rui_style::{Diagnostic, RUI1004_INVALID_VALUE};
    ///
    /// let d = Diagnostic::new(RUI1004_INVALID_VALUE, "invalid value", 4..7);
    /// assert_eq!(d.suggestion, None);
    /// ```
    pub fn new(code: &'static str, message: impl Into<String>, span: Range<usize>) -> Self {
        Self {
            code,
            message: message.into(),
            suggestion: None,
            span,
        }
    }

    /// Adds a suggested replacement.
    ///
    /// ```rust
    /// use rui_style::{Diagnostic, RUI1001_UNKNOWN_CLASS};
    ///
    /// let d = Diagnostic::new(RUI1001_UNKNOWN_CLASS, "unknown", 0..2).with_suggestion("flex");
    /// assert_eq!(d.suggestion.as_deref(), Some("flex"));
    /// ```
    pub fn with_suggestion(mut self, suggestion: impl Into<String>) -> Self {
        self.suggestion = Some(suggestion.into());
        self
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: {} (bytes {}..{})",
            self.code, self.message, self.span.start, self.span.end
        )?;
        if let Some(suggestion) = &self.suggestion {
            write!(f, "; did you mean `{suggestion}`?")?;
        }
        Ok(())
    }
}

impl std::error::Error for Diagnostic {}
