//! Client side of the dev transport wire protocol.
//!
//! The protocol is the contract with `rui::hot_reload::dev` in the app
//! process (documented in `docs/content/5.reference/architecture.md`): frames are a `u32`
//! big-endian payload length plus payload (at most 16 MiB). The first client
//! frame is the session token; the app answers with one status byte (`0`
//! accepted, `1` denied). Each later client frame is an update (command byte
//! `1`, then three length-prefixed UTF-8 strings: file name, baseline source,
//! current source), and the app answers with a status frame: `0` unchanged,
//! `1` patched plus a `u32` count, `2` rebuild required plus a
//! length-prefixed reason, `3` syntax error plus a length-prefixed message.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

/// Environment variable that carries the loopback address to the app process.
pub(crate) const ENV_ADDR: &str = "RUI_HOT_RELOAD_ADDR";
/// Environment variable that carries the session token to the app process.
pub(crate) const ENV_TOKEN: &str = "RUI_HOT_RELOAD_TOKEN";

/// Largest accepted frame payload in bytes, mirroring the app side.
const MAX_FRAME_LEN: usize = 16 * 1024 * 1024;

/// The app's answer to one update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    /// Baseline and current source are formally equal.
    Unchanged,
    /// Patches were computed; the number of patches follows.
    Patched(u32),
    /// The running build must be replaced; the reason follows.
    Rebuild(String),
    /// The edited file has a syntax error; the message follows.
    Syntax(String),
}

/// One authenticated connection to the app's dev listener.
#[derive(Debug)]
pub(crate) struct Connection {
    stream: TcpStream,
}

impl Connection {
    /// Sends one source update and returns the app's status answer.
    pub(crate) fn send_update(
        &mut self,
        file: &str,
        baseline: &str,
        current: &str,
    ) -> std::io::Result<Status> {
        let mut payload = vec![1_u8];
        for part in [file, baseline, current] {
            payload.extend_from_slice(&(part.len() as u32).to_be_bytes());
            payload.extend_from_slice(part.as_bytes());
        }
        write_frame(&mut self.stream, &payload)?;
        let answer = read_frame(&mut self.stream)?;
        parse_status(&answer)
    }
}

/// Connects to the dev listener at `addr`, retrying until `timeout` elapses
/// (the app binds only once its event loop is ready), then authenticates with
/// `token`.
pub(crate) fn connect(addr: &str, token: &str, timeout: Duration) -> std::io::Result<Connection> {
    let start = Instant::now();
    let mut stream = loop {
        match TcpStream::connect(addr) {
            Ok(stream) => break stream,
            Err(error) => {
                if start.elapsed() >= timeout {
                    return Err(error);
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    };
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    stream.set_nodelay(true).ok();
    write_frame(&mut stream, token.as_bytes())?;
    let answer = read_frame(&mut stream)?;
    match answer.as_slice() {
        [0] => Ok(Connection { stream }),
        [1] => Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "the app denied the dev session token",
        )),
        _ => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "the app sent an invalid auth answer",
        )),
    }
}

/// Writes one length-prefixed frame.
fn write_frame(stream: &mut TcpStream, payload: &[u8]) -> std::io::Result<()> {
    stream.write_all(&(payload.len() as u32).to_be_bytes())?;
    stream.write_all(payload)
}

/// Reads one length-prefixed frame; EOF and oversized frames are errors.
fn read_frame(stream: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut header = [0_u8; 4];
    stream.read_exact(&mut header)?;
    let len = u32::from_be_bytes(header) as usize;
    if len > MAX_FRAME_LEN {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "dev frame above the size limit",
        ));
    }
    let mut payload = vec![0_u8; len];
    stream.read_exact(&mut payload)?;
    Ok(payload)
}

/// Parses one status answer frame.
fn parse_status(frame: &[u8]) -> std::io::Result<Status> {
    let invalid = || {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "the app sent an invalid status frame",
        )
    };
    match frame.split_first() {
        Some((&0, [])) => Ok(Status::Unchanged),
        Some((&1, rest)) => {
            let bytes: [u8; 4] = rest.try_into().map_err(|_| invalid())?;
            Ok(Status::Patched(u32::from_be_bytes(bytes)))
        }
        Some((&2, rest)) => Ok(Status::Rebuild(take_string(rest).ok_or_else(invalid)?)),
        Some((&3, rest)) => Ok(Status::Syntax(take_string(rest).ok_or_else(invalid)?)),
        _ => Err(invalid()),
    }
}

/// Takes a `u32` length-prefixed UTF-8 string that fills the whole slice.
fn take_string(rest: &[u8]) -> Option<String> {
    let (len_bytes, bytes) = rest.split_at_checked(4)?;
    let len = u32::from_be_bytes(len_bytes.try_into().ok()?) as usize;
    if bytes.len() != len {
        return None;
    }
    std::str::from_utf8(bytes).ok().map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_frames_parse() {
        assert_eq!(parse_status(&[0]).expect("unchanged"), Status::Unchanged);
        assert_eq!(
            parse_status(&[1, 0, 0, 0, 5]).expect("patched"),
            Status::Patched(5)
        );
        let mut rebuild = vec![2, 0, 0, 0, 6];
        rebuild.extend_from_slice(b"reason");
        assert_eq!(
            parse_status(&rebuild).expect("rebuild"),
            Status::Rebuild(String::from("reason"))
        );
        let mut syntax = vec![3, 0, 0, 0, 4];
        syntax.extend_from_slice(b"oops");
        assert_eq!(
            parse_status(&syntax).expect("syntax"),
            Status::Syntax(String::from("oops"))
        );
        assert!(parse_status(&[1, 0, 0]).is_err());
        assert!(parse_status(&[9]).is_err());
        assert!(parse_status(&[2, 0, 0, 0, 9, b'a']).is_err());
    }

    #[test]
    fn connect_retries_until_the_listener_is_up() {
        // Reserve a port, release it, and start the listener late: connect
        // must retry instead of failing on the first refusal.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind ephemeral");
        let addr = listener.local_addr().expect("local addr");
        drop(listener);
        let addr = format!("127.0.0.1:{}", addr.port());

        let server_addr = addr.clone();
        let server = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            let listener = std::net::TcpListener::bind(&server_addr).expect("bind late");
            let (mut stream, _) = listener.accept().expect("accept");
            let mut header = [0_u8; 4];
            stream.read_exact(&mut header).expect("auth header");
            let len = u32::from_be_bytes(header) as usize;
            let mut token = vec![0_u8; len];
            stream.read_exact(&mut token).expect("auth token");
            assert_eq!(token, b"0123456789abcdef0123456789abcdef");
            stream
                .write_all(&1_u32.to_be_bytes())
                .expect("answer header");
            stream.write_all(&[0]).expect("answer payload");
        });

        let connection = connect(
            &addr,
            "0123456789abcdef0123456789abcdef",
            Duration::from_secs(5),
        )
        .expect("connect with retry");
        drop(connection);
        server.join().expect("server thread");
    }

    #[test]
    fn connect_fails_after_the_timeout() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind ephemeral");
        let addr = listener.local_addr().expect("local addr");
        drop(listener);
        let addr = format!("127.0.0.1:{}", addr.port());
        let error = connect(&addr, "token", Duration::from_millis(200)).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::ConnectionRefused);
    }
}
