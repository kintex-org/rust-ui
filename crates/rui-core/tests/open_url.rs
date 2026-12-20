//! Validation of untrusted external URLs before any browser launcher runs.

use std::task::Waker;
use std::time::Instant;

use rui_core::access::AccessUpdate;
use rui_core::geom::{Rect, Size};
use rui_core::traits::{
    Cursor, MenuSpec, OpenDialogCallback, OpenDialogOptions, Platform, PlatformError,
    SaveDialogCallback, SaveDialogOptions, UrlError, WindowCommand, WindowId, WindowOptions,
    validate_open_url,
};

#[test]
fn open_url_accepts_http_and_https_urls() {
    for url in [
        "http://example.com",
        "https://example.com/path?q=1#frag",
        "HTTPS://EXAMPLE.COM/A",
        "https://user:pass@example.com:8443/a",
        "https://[::1]:8080/x",
        "https://例え.jp/",
        "http://example.com/--flag",
    ] {
        assert_eq!(validate_open_url(url), Ok(()), "expected valid: {url}");
    }
}

#[test]
fn open_url_rejects_hostile_shapes() {
    assert_eq!(
        validate_open_url(" https://example.com"),
        Err(UrlError::LeadingWhitespace)
    );
    assert_eq!(
        validate_open_url("\thttps://example.com"),
        Err(UrlError::LeadingWhitespace)
    );
    assert_eq!(
        validate_open_url("\nhttps://example.com"),
        Err(UrlError::LeadingWhitespace)
    );
    assert_eq!(
        validate_open_url("\u{00a0}https://example.com"),
        Err(UrlError::LeadingWhitespace)
    );
    for url in [
        "https://example.com/\0",
        "https://example.com/\r\nInjected: yes",
        "java\tscript:alert(1)",
    ] {
        assert_eq!(
            validate_open_url(url),
            Err(UrlError::ControlCharacter),
            "expected control character rejection: {url:?}"
        );
    }
    for url in [
        "https://example.com/a b",
        "https://example.com ",
        "https://example.com/a\u{2003}b",
    ] {
        assert_eq!(
            validate_open_url(url),
            Err(UrlError::Whitespace),
            "expected whitespace rejection: {url:?}"
        );
    }
    for (url, scheme) in [
        ("file:///etc/passwd", "file"),
        ("FILE:///etc/passwd", "file"),
        ("ftp://example.com/file", "ftp"),
        ("mailto:user@example.com", "mailto"),
        ("data:text/html,<script>alert(1)</script>", "data"),
        ("javascript:alert(1)", "javascript"),
        ("ssh://example.com", "ssh"),
        ("custom+scheme://example.com", "custom+scheme"),
    ] {
        assert_eq!(
            validate_open_url(url),
            Err(UrlError::UnsupportedScheme(scheme.to_string())),
            "expected scheme rejection: {url}"
        );
    }
    for url in [
        "",
        "--help",
        "-https://example.com",
        "http:",
        "http:/example.com",
        "http:example.com",
        "//example.com",
        "://example.com",
        "1http://example.com",
        "https://",
        "https:///path",
        "https://?q=1",
        "https://#frag",
        "https://:80",
        "https://user@:80",
        "https://example.com:abc",
        "https://example.com:",
        "https://[::1",
        "https://[::1]extra",
        "https://example.com\\@evil.test",
        "https://example.com/\"",
        "https://example.com/<script>",
        "https://example.com/>",
        "https://example.com/`id`",
    ] {
        assert!(
            matches!(validate_open_url(url), Err(UrlError::InvalidUrl(_))),
            "expected invalid URL: {url:?} -> {:?}",
            validate_open_url(url)
        );
    }
}

#[test]
fn open_url_validation_errors_are_readable() {
    assert_eq!(
        UrlError::LeadingWhitespace.to_string(),
        "URL must not start with whitespace"
    );
    assert_eq!(
        UrlError::UnsupportedScheme(String::from("file")).to_string(),
        "unsupported URL scheme `file`: only http and https are allowed"
    );
    assert!(
        PlatformError::Url(UrlError::ControlCharacter)
            .to_string()
            .contains("control characters")
    );
}

struct StubPlatform;

impl Platform for StubPlatform {
    fn create_window(&mut self, _options: WindowOptions) -> Result<WindowId, PlatformError> {
        unimplemented!("stub platform")
    }

    fn close_window(&mut self, _id: WindowId) -> Result<(), PlatformError> {
        unimplemented!("stub platform")
    }

    fn window_ids(&self) -> Vec<WindowId> {
        Vec::new()
    }

    fn window_size(&self, _id: WindowId) -> Option<Size> {
        None
    }

    fn scale_factor(&self, _id: WindowId) -> f32 {
        1.0
    }

    fn clipboard_write(&mut self, _text: &str) -> Result<(), PlatformError> {
        unimplemented!("stub platform")
    }

    fn clipboard_read(&mut self) -> Result<Option<String>, PlatformError> {
        Ok(None)
    }

    fn primary_selection_write(&mut self, _text: &str) -> Result<(), PlatformError> {
        Ok(())
    }

    fn primary_selection_read(&mut self) -> Result<Option<String>, PlatformError> {
        Ok(None)
    }

    fn set_cursor(&mut self, _id: WindowId, _cursor: Cursor) {}

    fn set_ime_area(&mut self, _id: WindowId, _area: Option<Rect>) {}

    fn set_ime_allowed(&mut self, _id: WindowId, _allowed: bool) {}

    fn set_ime_session(&mut self, _id: WindowId, _session: u64) {}

    fn update_access(&mut self, _id: WindowId, _update: AccessUpdate) {}

    fn request_redraw(&mut self, _id: WindowId) {}

    fn open_file_dialog(&mut self, _options: OpenDialogOptions, _callback: OpenDialogCallback) {}

    fn save_file_dialog(&mut self, _options: SaveDialogOptions, _callback: SaveDialogCallback) {}

    fn set_menu(&mut self, _menu: Option<MenuSpec>) -> Result<(), PlatformError> {
        Ok(())
    }

    fn schedule_wakeup(&mut self, _deadline: Instant) {}

    fn waker(&self) -> Waker {
        Waker::noop().clone()
    }

    fn window_command(&mut self, _id: WindowId, _command: WindowCommand) {}
}

#[test]
fn default_platform_rejects_other_schemes_with_a_typed_error() {
    let mut platform = StubPlatform;
    assert_eq!(
        platform.open_url("ftp://example.com/file"),
        Err(PlatformError::Url(UrlError::UnsupportedScheme(
            String::from("ftp")
        )))
    );
    assert_eq!(
        platform.open_url(" https://example.com"),
        Err(PlatformError::Url(UrlError::LeadingWhitespace))
    );
    assert!(matches!(
        platform.open_url("https://example.com"),
        Err(PlatformError::Unsupported(_))
    ));
}
