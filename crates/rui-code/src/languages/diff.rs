use crate::TokenKind;
use crate::lex::{Emitter, LineLexer, State, boxed};

pub(crate) fn lexer() -> Box<dyn LineLexer> {
    boxed(DiffState)
}

#[derive(Clone)]
struct DiffState;

impl State for DiffState {
    fn lex(&mut self, content: &str, out: &mut Emitter<'_>) {
        let len = content.len();
        if len == 0 {
            return;
        }
        let kind = if content.starts_with("diff ")
            || content.starts_with("index ")
            || content.starts_with("--- ")
            || content.starts_with("+++ ")
            || content.starts_with("@@")
            || content.starts_with("new file ")
            || content.starts_with("deleted file ")
            || content.starts_with("similarity ")
            || content.starts_with("rename ")
            || content.starts_with("Binary files ")
            || content.starts_with("\\ No newline")
        {
            TokenKind::Meta
        } else if content.starts_with('+') {
            TokenKind::Inserted
        } else if content.starts_with('-') {
            TokenKind::Deleted
        } else {
            TokenKind::Plain
        };
        out.push(0, len, kind);
    }
}
