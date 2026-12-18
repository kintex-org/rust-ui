//! Session token generation and constant-time comparison.

use std::fmt::Write as _;

/// Generates a random per-session bearer token from operating-system randomness.
///
/// The token is 32 random bytes encoded as 64 lowercase hex characters. It is
/// safe to use as an `Authorization: Bearer` credential and contains no padding
/// or whitespace.
///
/// # Example
///
/// ```rust
/// use rui_inspect::generate_token;
///
/// let first = generate_token();
/// let second = generate_token();
/// assert_eq!(first.len(), 64);
/// assert!(first.bytes().all(|b| b.is_ascii_hexdigit()));
/// assert_ne!(first, second);
/// ```
pub fn generate_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("operating system randomness is available");
    let mut token = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(token, "{byte:02x}");
    }
    token
}

/// Minimum accepted session token length in bytes.
#[cfg(all(debug_assertions, feature = "server"))]
pub(crate) const MIN_TOKEN_LEN: usize = 16;

/// Compares two byte slices without short-circuiting on the first mismatch.
///
/// Lengths are included in the comparison without truncation, so equal-length
/// secrets are compared in time independent of their content. Only the length
/// of the inputs is observable.
///
/// # Example
///
/// ```rust
/// use rui_inspect::constant_time_eq;
///
/// assert!(constant_time_eq(b"token", b"token"));
/// assert!(!constant_time_eq(b"token", b"tokeN"));
/// assert!(!constant_time_eq(b"token", b"token-longer"));
/// assert!(!constant_time_eq(&[0u8; 1], &[0u8; 257]));
/// ```
pub fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    let max_len = left.len().max(right.len());
    let mut diff = u8::from(left.len() != right.len());
    for index in 0..max_len {
        let a = left.get(index).copied().unwrap_or(0);
        let b = right.get(index).copied().unwrap_or(0);
        diff |= a ^ b;
    }
    diff == 0
}
