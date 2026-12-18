//! Per-session token generation for `cargo rui dev`.

use std::fmt::Write as _;

/// Generates a random per-session token from operating-system randomness.
///
/// The token is 32 random bytes encoded as 64 lowercase hex characters, the
/// same shape the inspect server uses. It travels to the app process through
/// the `RUI_HOT_RELOAD_TOKEN` environment variable and is never logged.
pub(crate) fn generate_token() -> String {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).expect("operating system randomness is available");
    let mut token = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(token, "{byte:02x}");
    }
    token
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_hex_and_unique() {
        let first = generate_token();
        let second = generate_token();
        assert_eq!(first.len(), 64);
        assert!(first.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(first, second);
    }
}
