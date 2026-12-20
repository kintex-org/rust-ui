#[cfg(feature = "bash")]
pub(crate) mod bash;
#[cfg(any(feature = "c", feature = "cpp"))]
pub(crate) mod c;
#[cfg(feature = "css")]
pub(crate) mod css;
#[cfg(feature = "diff")]
pub(crate) mod diff;
#[cfg(feature = "go")]
pub(crate) mod go;
#[cfg(feature = "html")]
pub(crate) mod html;
#[cfg(any(feature = "typescript", feature = "javascript"))]
pub(crate) mod js;
#[cfg(feature = "json")]
pub(crate) mod json;
#[cfg(feature = "markdown")]
pub(crate) mod markdown;
#[cfg(feature = "python")]
pub(crate) mod python;
#[cfg(feature = "rust")]
pub(crate) mod rust;
#[cfg(feature = "sql")]
pub(crate) mod sql;
#[cfg(feature = "toml")]
pub(crate) mod toml;
#[cfg(feature = "yaml")]
pub(crate) mod yaml;

use crate::TokenKind;
use crate::lex::{Emitter, State};

#[derive(Clone)]
pub(crate) struct PlainState;

impl State for PlainState {
    fn lex(&mut self, content: &str, out: &mut Emitter<'_>) {
        out.push(0, content.len(), TokenKind::Plain);
    }
}
