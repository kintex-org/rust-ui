//! Reading a note into editor text and writing it back without changing
//! anything the user did not touch.

/// Largest note that can be edited. The text field shapes the whole text on
/// every keystroke: in release builds a key took about 28 ms at 50 KB, 46 ms at
/// 100 KB and 390 ms at 1 MB (median of three runs on a busy machine, see
/// `examples/typing_latency.rs`). Larger notes open read-only.
pub(crate) const EDIT_LIMIT_BYTES: usize = 64 * 1024;

const BOM: &str = "\u{feff}";

/// Why a note cannot be edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReadOnly {
    /// Larger than [`EDIT_LIMIT_BYTES`].
    TooLarge,
    /// Not UTF-8; editing would rewrite bytes the app cannot represent.
    NotText,
}

/// How a file differs from the editor text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TextFormat {
    /// Every line ends with `\r\n`.
    pub crlf: bool,
    /// The file starts with a byte order mark.
    pub bom: bool,
}

/// A file turned into editor text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Decoded {
    pub text: String,
    pub format: TextFormat,
    pub read_only: Option<ReadOnly>,
}

/// Turns file content into editor text. Line endings are only normalized when
/// every line uses `\r\n`; mixed files stay byte for byte as they are.
pub(crate) fn decode(bytes: &[u8]) -> Decoded {
    let Ok(source) = std::str::from_utf8(bytes) else {
        return Decoded {
            text: String::from_utf8_lossy(bytes).into_owned(),
            format: TextFormat::default(),
            read_only: Some(ReadOnly::NotText),
        };
    };
    let (bom, source) = match source.strip_prefix(BOM) {
        Some(rest) => (true, rest),
        None => (false, source),
    };
    let line_breaks = source.bytes().filter(|byte| *byte == b'\n').count();
    let crlf = line_breaks > 0 && source.matches("\r\n").count() == line_breaks;
    let text = if crlf {
        source.replace("\r\n", "\n")
    } else {
        source.to_string()
    };
    Decoded {
        text,
        format: TextFormat { crlf, bom },
        read_only: (bytes.len() > EDIT_LIMIT_BYTES).then_some(ReadOnly::TooLarge),
    }
}

/// Turns editor text back into file content in the file's format. A missing
/// final newline stays missing.
pub(crate) fn encode(text: &str, format: TextFormat) -> Vec<u8> {
    let mut out = String::with_capacity(text.len() + 3);
    if format.bom {
        out.push_str(BOM);
    }
    if format.crlf {
        // Pasted text may already carry `\r\n`.
        out.push_str(&text.replace("\r\n", "\n").replace('\n', "\r\n"));
    } else {
        out.push_str(text);
    }
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crlf_and_a_missing_final_newline_survive_a_round_trip() {
        let bytes = b"# Titel\r\n\r\nZeile ohne Ende";
        let decoded = decode(bytes);
        assert_eq!(decoded.text, "# Titel\n\nZeile ohne Ende");
        assert!(decoded.format.crlf);
        assert_eq!(encode(&decoded.text, decoded.format), bytes);
        assert_eq!(
            encode("a\nb\r\nc", decoded.format),
            b"a\r\nb\r\nc",
            "typed and pasted breaks both become CRLF"
        );
    }

    #[test]
    fn mixed_line_endings_and_a_bom_are_kept_as_they_are() {
        for bytes in [
            &b"a\r\nb\nc\r\n"[..],
            b"\xef\xbb\xbfwith bom\n",
            "Umlaute: äöü ß\r".as_bytes(),
            b"",
        ] {
            let decoded = decode(bytes);
            assert_eq!(decoded.read_only, None);
            assert_eq!(encode(&decoded.text, decoded.format), bytes);
        }
    }

    #[test]
    fn foreign_encodings_and_large_files_open_read_only() {
        let latin1 = decode(b"Gr\xfc\xdfe");
        assert_eq!(latin1.read_only, Some(ReadOnly::NotText));
        assert!(latin1.text.starts_with("Gr"));
        let large = vec![b'a'; EDIT_LIMIT_BYTES + 1];
        assert_eq!(decode(&large).read_only, Some(ReadOnly::TooLarge));
        assert_eq!(decode(&large[1..]).read_only, None);
    }
}
