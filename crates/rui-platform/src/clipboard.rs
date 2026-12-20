//! Clipboard and primary selection access.
//!
//! Text, images, and file lists go through `arboard` on macOS, Windows, and X11.
//! Linux primary selection uses arboard's X11 selection extension. Wayland uses
//! the application's display connection with independent protocol state and
//! transfers images as `image/png` and files as `text/uri-list`.
//!
//! Images beyond [`MAX_CLIPBOARD_IMAGE_BYTES`](rui_core::traits::MAX_CLIPBOARD_IMAGE_BYTES)
//! and lists beyond `MAX_FILES` paths are cut off. arboard decodes an image
//! before the size is known here; its decoder has an allocation limit of its own.

use std::borrow::Cow;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
#[cfg(target_os = "linux")]
use std::time::Duration;

use rui_core::scene::Image;
use rui_core::traits::{Clipboard, PlatformError, is_clipboard_image};

/// Largest number of files read from the clipboard.
const MAX_FILES: usize = 4096;

#[cfg(target_os = "linux")]
const WORKER_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

#[cfg(target_os = "linux")]
use crate::wayland_clipboard::WaylandClipboard;

/// Display backend selected by winit, used to choose the clipboard transport.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ClipboardDisplayBackend {
    /// Infer the transport from the environment until winit supplies a handle.
    #[default]
    Automatic,
    /// Use arboard's X11 clipboard and primary selection.
    X11,
    /// Use the application's Wayland connection.
    Wayland,
}

/// Lazily initialized system clipboard.
#[derive(Default)]
pub(crate) struct SystemClipboard {
    inner: Option<arboard::Clipboard>,
    #[cfg(target_os = "linux")]
    wayland: Option<WaylandClipboard>,
    #[cfg(target_os = "linux")]
    display: Option<winit::event_loop::OwnedDisplayHandle>,
    #[cfg(target_os = "linux")]
    backend: ClipboardDisplayBackend,
    #[cfg(target_os = "linux")]
    wayland_failure: Option<PlatformError>,
    #[cfg(target_os = "linux")]
    closed: bool,
}

impl SystemClipboard {
    #[cfg(target_os = "linux")]
    fn ensure_open(&self) -> Result<(), PlatformError> {
        if self.closed {
            Err(PlatformError::Clipboard(String::from(
                "clipboard is closed after the event loop exited",
            )))
        } else {
            Ok(())
        }
    }

    fn clipboard(&mut self) -> Result<&mut arboard::Clipboard, PlatformError> {
        #[cfg(target_os = "linux")]
        self.ensure_open()?;
        if self.inner.is_none() {
            let clipboard = arboard::Clipboard::new()
                .map_err(|error| PlatformError::Clipboard(error.to_string()))?;
            self.inner = Some(clipboard);
        }
        self.inner
            .as_mut()
            .ok_or_else(|| PlatformError::Clipboard(String::from("clipboard unavailable")))
    }

    #[cfg(target_os = "linux")]
    fn wayland_clipboard(&mut self) -> Result<&mut WaylandClipboard, PlatformError> {
        self.ensure_open()?;
        if let Some(error) = &self.wayland_failure {
            return Err(error.clone());
        }
        if self.wayland.is_none() {
            let result = self
                .display
                .clone()
                .ok_or_else(|| {
                    PlatformError::Unsupported(String::from("Wayland display unavailable"))
                })
                .and_then(|display| {
                    let connection =
                        crate::native::wayland_connection(&display).ok_or_else(|| {
                            PlatformError::Unsupported(String::from(
                                "failed to wrap the application Wayland display",
                            ))
                        })?;
                    WaylandClipboard::new(connection, display)
                });
            match result {
                Ok(clipboard) => self.wayland = Some(clipboard),
                Err(error) => {
                    self.wayland_failure = Some(error.clone());
                    return Err(error);
                }
            }
        }
        self.wayland
            .as_mut()
            .ok_or_else(|| PlatformError::Clipboard(String::from("Wayland clipboard unavailable")))
    }

    #[cfg(target_os = "linux")]
    fn use_wayland(&self) -> bool {
        match self.backend {
            ClipboardDisplayBackend::Automatic => {
                std::env::var_os("WAYLAND_DISPLAY").is_some_and(|display| !display.is_empty())
            }
            ClipboardDisplayBackend::X11 => false,
            ClipboardDisplayBackend::Wayland => true,
        }
    }

    /// Writes text to the system clipboard.
    pub(crate) fn write(&mut self, text: &str) -> Result<(), PlatformError> {
        #[cfg(target_os = "linux")]
        if self.use_wayland() {
            return self.wayland_clipboard()?.write(text, false);
        }
        self.clipboard()?
            .set_text(text.to_owned())
            .map_err(|error| PlatformError::Clipboard(error.to_string()))
    }

    /// Reads text from the system clipboard, returning `None` when it holds no text.
    pub(crate) fn read(&mut self) -> Result<Option<String>, PlatformError> {
        #[cfg(target_os = "linux")]
        if self.use_wayland() {
            return self.wayland_clipboard()?.read(false);
        }
        match self.clipboard()?.get_text() {
            Ok(text) => Ok(Some(text)),
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(error) => Err(PlatformError::Clipboard(error.to_string())),
        }
    }

    /// Reads an image, returning `None` when the clipboard holds no usable one.
    pub(crate) fn read_image(&mut self) -> Result<Option<Image>, PlatformError> {
        #[cfg(target_os = "linux")]
        if self.use_wayland() {
            return self.wayland_clipboard()?.read_image();
        }
        match self.clipboard()?.get_image() {
            Ok(image) => Ok(core_image(image)),
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(error) => Err(PlatformError::Clipboard(error.to_string())),
        }
    }

    /// Replaces the clipboard content with an image.
    pub(crate) fn write_image(&mut self, image: &Image) -> Result<(), PlatformError> {
        if !is_clipboard_image(image) {
            return Err(PlatformError::Clipboard(String::from(
                "the image is malformed or too large for the clipboard",
            )));
        }
        #[cfg(target_os = "linux")]
        if self.use_wayland() {
            return self.wayland_clipboard()?.write_image(image);
        }
        self.clipboard()?
            .set_image(arboard::ImageData {
                width: image.width as usize,
                height: image.height as usize,
                bytes: Cow::Borrowed(&image.data),
            })
            .map_err(|error| PlatformError::Clipboard(error.to_string()))
    }

    /// Reads the paths of copied files; empty when the clipboard holds none.
    pub(crate) fn read_files(&mut self) -> Result<Vec<PathBuf>, PlatformError> {
        #[cfg(target_os = "linux")]
        if self.use_wayland() {
            return self.wayland_clipboard()?.read_files().map(usable_files);
        }
        match self.clipboard()?.get().file_list() {
            Ok(files) => Ok(usable_files(files)),
            Err(arboard::Error::ContentNotAvailable) => Ok(Vec::new()),
            Err(error) => Err(PlatformError::Clipboard(error.to_string())),
        }
    }

    /// Writes text to the X11 primary selection.
    #[cfg(target_os = "linux")]
    pub(crate) fn write_primary(&mut self, text: &str) -> Result<(), PlatformError> {
        if self.use_wayland() {
            return self.wayland_clipboard()?.write(text, true);
        }
        use arboard::{LinuxClipboardKind, SetExtLinux};
        self.clipboard()?
            .set()
            .clipboard(LinuxClipboardKind::Primary)
            .text(text.to_owned())
            .map_err(|error| PlatformError::Clipboard(error.to_string()))
    }

    /// Primary selection is not exposed by macOS or Windows.
    #[cfg(not(target_os = "linux"))]
    pub(crate) fn write_primary(&mut self, _text: &str) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported(String::from(
            "primary selection is only available on Linux",
        )))
    }

    /// Reads text from the X11 primary selection.
    #[cfg(target_os = "linux")]
    pub(crate) fn read_primary(&mut self) -> Result<Option<String>, PlatformError> {
        if self.use_wayland() {
            return self.wayland_clipboard()?.read(true);
        }
        use arboard::{GetExtLinux, LinuxClipboardKind};
        match self
            .clipboard()?
            .get()
            .clipboard(LinuxClipboardKind::Primary)
            .text()
        {
            Ok(text) => Ok(Some(text)),
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(error) => Err(PlatformError::Clipboard(error.to_string())),
        }
    }

    /// Primary selection is not exposed by macOS or Windows.
    #[cfg(not(target_os = "linux"))]
    pub(crate) fn read_primary(&mut self) -> Result<Option<String>, PlatformError> {
        Err(PlatformError::Unsupported(String::from(
            "primary selection is only available on Linux",
        )))
    }
}

/// Converts an arboard image, dropping malformed and oversized ones.
fn core_image(image: arboard::ImageData<'_>) -> Option<Image> {
    let width = u32::try_from(image.width).ok()?;
    let height = u32::try_from(image.height).ok()?;
    Some(Image::new(width, height, image.bytes.into_owned())).filter(is_clipboard_image)
}

/// Keeps absolute paths up to the file limit.
fn usable_files(mut files: Vec<PathBuf>) -> Vec<PathBuf> {
    files.retain(|path| path.is_absolute());
    files.truncate(MAX_FILES);
    files
}

#[cfg(target_os = "linux")]
impl Drop for SystemClipboard {
    fn drop(&mut self) {
        self.closed = true;
        if let Some(mut wayland) = self.wayland.take() {
            let _ = wayland.shutdown(WORKER_SHUTDOWN_TIMEOUT);
        }
        self.display = None;
    }
}

/// Cloneable clipboard handle shared with the UI event pipeline.
#[derive(Clone, Default)]
pub(crate) struct SharedClipboard {
    inner: Rc<RefCell<SystemClipboard>>,
}

impl SharedClipboard {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn set_display_backend(
        &self,
        backend: ClipboardDisplayBackend,
        display: Option<winit::event_loop::OwnedDisplayHandle>,
    ) {
        let mut inner = self.inner.borrow_mut();
        if inner.closed {
            return;
        }
        inner.backend = backend;
        inner.display = display;
        inner.wayland = None;
        inner.wayland_failure = None;
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn shutdown(&self) -> Result<(), PlatformError> {
        let mut inner = self.inner.borrow_mut();
        if inner.closed {
            return Ok(());
        }
        inner.closed = true;
        let result = match inner.wayland.take() {
            Some(mut wayland) => wayland.shutdown(WORKER_SHUTDOWN_TIMEOUT),
            None => Ok(()),
        };
        inner.display = None;
        inner.wayland_failure = None;
        result
    }

    pub(crate) fn write_system(&self, text: &str) -> Result<(), PlatformError> {
        self.inner.borrow_mut().write(text)
    }

    pub(crate) fn read_system(&self) -> Result<Option<String>, PlatformError> {
        self.inner.borrow_mut().read()
    }

    pub(crate) fn write_primary_system(&self, text: &str) -> Result<(), PlatformError> {
        self.inner.borrow_mut().write_primary(text)
    }

    pub(crate) fn read_primary_system(&self) -> Result<Option<String>, PlatformError> {
        self.inner.borrow_mut().read_primary()
    }
}

impl Clipboard for SharedClipboard {
    fn read(&self) -> Option<String> {
        self.read_system().ok().flatten()
    }

    fn write(&self, text: &str) {
        let _ = self.write_system(text);
    }

    fn read_primary(&self) -> Option<String> {
        self.read_primary_system().ok().flatten()
    }

    fn write_primary(&self, text: &str) {
        let _ = self.write_primary_system(text);
    }

    fn read_image(&self) -> Option<Image> {
        self.inner.borrow_mut().read_image().ok().flatten()
    }

    fn write_image(&self, image: &Image) {
        let _ = self.inner.borrow_mut().write_image(image);
    }

    fn read_files(&self) -> Vec<PathBuf> {
        self.inner.borrow_mut().read_files().unwrap_or_default()
    }
}

#[cfg(test)]
mod format_tests {
    use super::*;

    #[test]
    fn malformed_images_are_dropped() {
        let image = |width, height, len| arboard::ImageData {
            width,
            height,
            bytes: Cow::Owned(vec![7; len]),
        };
        assert_eq!(
            core_image(image(1, 2, 8)),
            Some(Image::new(1, 2, vec![7; 8]))
        );
        assert_eq!(core_image(image(2, 2, 8)), None);
        assert_eq!(core_image(image(0, 0, 0)), None);
        assert_eq!(core_image(image(usize::MAX, 1, 4)), None);
    }

    #[test]
    fn file_lists_are_absolute_and_bounded() {
        let root = std::env::temp_dir();
        assert!(usable_files(vec![PathBuf::from("host/share")]).is_empty());
        assert_eq!(
            usable_files(vec![root.clone(); MAX_FILES + 1]).len(),
            MAX_FILES
        );
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn explicit_display_backend_selects_the_transport_and_resets_failure() {
        let clipboard = SharedClipboard::new();
        {
            let mut inner = clipboard.inner.borrow_mut();
            inner.wayland_failure = Some(PlatformError::Clipboard(String::from("failed")));
        }

        clipboard.set_display_backend(ClipboardDisplayBackend::X11, None);
        let inner = clipboard.inner.borrow();
        assert!(!inner.use_wayland());
        assert!(inner.wayland_failure.is_none());
        drop(inner);

        clipboard.set_display_backend(ClipboardDisplayBackend::Wayland, None);
        assert!(clipboard.inner.borrow().use_wayland());
    }

    #[test]
    fn shutdown_rejects_access_and_prevents_new_backends() {
        let clipboard = SharedClipboard::new();
        clipboard.set_display_backend(ClipboardDisplayBackend::Wayland, None);
        clipboard.shutdown().expect("shutdown without a worker");

        assert!(clipboard.inner.borrow().closed);
        assert!(matches!(
            clipboard.write_system("text"),
            Err(PlatformError::Clipboard(message)) if message.contains("closed")
        ));
        assert!(clipboard.inner.borrow().wayland.is_none());

        clipboard.set_display_backend(ClipboardDisplayBackend::X11, None);
        assert_eq!(
            clipboard.inner.borrow().backend,
            ClipboardDisplayBackend::Wayland
        );
        assert!(clipboard.inner.borrow().wayland.is_none());
    }
}
