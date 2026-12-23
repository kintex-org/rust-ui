//! Asynchronous native open and save panels.
//!
//! macOS uses `NSOpenPanel`/`NSSavePanel`, Windows uses the common item dialog
//! COM interfaces, and Linux uses the XDG desktop portal. Filter names are not
//! representable by the deprecated macOS file-type API used here.
//!
//! Parent-window lifetimes differ per platform: macOS retains the `NSWindow`,
//! Windows deliberately keeps the winit window `Arc` in its `DialogParent`
//! because the owner HWND must stay alive for the whole blocking modal
//! `IFileDialog::Show` call on the worker thread, and Linux passes only the
//! X11 handle string to the portal. The UI thread fails the parked callback
//! when the parent window closes, so Linux keeps no window `Arc`. On Windows,
//! closing the last window can therefore leave the native window alive until
//! the dialog worker returns.

use std::path::PathBuf;

use rui_core::traits::{FileFilter, OpenDialogOptions, PlatformError, SaveDialogOptions};

pub(crate) use platform::DialogParent;

pub(crate) fn parent_for_window(
    window: &std::sync::Arc<winit::window::Window>,
) -> Option<DialogParent> {
    platform::parent_for_window(window)
}

pub(crate) fn open_async(
    options: OpenDialogOptions,
    parent: Option<DialogParent>,
    callback: impl FnOnce(Result<Option<Vec<PathBuf>>, PlatformError>) + Send + 'static,
) {
    platform::open_async(options, parent, callback);
}

pub(crate) fn save_async(
    options: SaveDialogOptions,
    parent: Option<DialogParent>,
    callback: impl FnOnce(Result<Option<PathBuf>, PlatformError>) + Send + 'static,
) {
    platform::save_async(options, parent, callback);
}

fn normalized_extensions(filter: &FileFilter) -> Vec<String> {
    filter
        .extensions
        .iter()
        .filter_map(|extension| {
            let extension = extension.trim().trim_start_matches('.');
            let valid = !extension.is_empty()
                && !extension.chars().any(|character| {
                    character.is_whitespace()
                        || matches!(character, '/' | '\\' | ';' | '*' | '?' | '[' | ']' | '\0')
                });
            valid.then(|| extension.to_owned())
        })
        .collect()
}

#[cfg(any(target_os = "macos", test))]
fn allowed_extensions(filters: &[FileFilter]) -> Vec<String> {
    filters.iter().flat_map(normalized_extensions).collect()
}

#[cfg(any(target_os = "windows", test))]
pub(crate) fn windows_filter_specs(filters: &[FileFilter]) -> Vec<(String, String)> {
    filters
        .iter()
        .filter_map(|filter| {
            let extensions = normalized_extensions(filter);
            (!extensions.is_empty()).then(|| {
                let spec = extensions
                    .iter()
                    .map(|extension| format!("*.{extension}"))
                    .collect::<Vec<_>>()
                    .join(";");
                (filter.name.clone(), spec)
            })
        })
        .collect()
}

/// Returns the file filters an open dialog should apply.
///
/// A folder picker selects directories, so file filters are dropped there
/// instead of being set on the dialog.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn open_dialog_filters(options: &OpenDialogOptions) -> &[FileFilter] {
    if options.select_directories {
        &[]
    } else {
        &options.filters
    }
}

#[cfg(any(target_os = "linux", test))]
fn portal_filters(filters: &[FileFilter]) -> Vec<(String, Vec<(u32, String)>)> {
    filters
        .iter()
        .filter_map(|filter| {
            let rules = normalized_extensions(filter)
                .into_iter()
                .map(|extension| (0, format!("*.{extension}")))
                .collect::<Vec<_>>();
            (!rules.is_empty()).then(|| (filter.name.clone(), rules))
        })
        .collect()
}

#[cfg(any(target_os = "linux", test))]
fn decode_file_uri(uri: &str) -> Result<Vec<u8>, PlatformError> {
    let remainder = uri
        .strip_prefix("file://")
        .ok_or_else(|| PlatformError::Dialog(format!("portal returned a non-file URI: {uri}")))?;
    let slash = remainder.find('/').ok_or_else(|| {
        PlatformError::Dialog(format!("portal returned a file URI without a path: {uri}"))
    })?;
    let (authority, path) = remainder.split_at(slash);
    if !authority.is_empty() && !authority.eq_ignore_ascii_case("localhost") {
        return Err(PlatformError::Dialog(format!(
            "portal returned a non-local file URI: {uri}"
        )));
    }

    let bytes = path.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'%' {
            decoded.push(bytes[index]);
            index += 1;
            continue;
        }
        let Some(high) = bytes.get(index + 1).and_then(|byte| hex(*byte)) else {
            return Err(PlatformError::Dialog(format!(
                "portal returned an invalid percent escape: {uri}"
            )));
        };
        let Some(low) = bytes.get(index + 2).and_then(|byte| hex(*byte)) else {
            return Err(PlatformError::Dialog(format!(
                "portal returned an invalid percent escape: {uri}"
            )));
        };
        decoded.push((high << 4) | low);
        index += 3;
    }
    if decoded.contains(&0) {
        return Err(PlatformError::Dialog(format!(
            "portal returned a path containing NUL: {uri}"
        )));
    }
    Ok(decoded)
}

#[cfg(any(target_os = "linux", test))]
fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(any(target_os = "linux", test))]
fn portal_request_path(sender: &str, token: &str) -> Option<String> {
    let sender = sender.strip_prefix(':')?;
    let sender = sender.replace('.', "_");
    let valid_sender = !sender.is_empty()
        && sender
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
    let valid_token = !token.is_empty()
        && token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
    (valid_sender && valid_token)
        .then(|| format!("/org/freedesktop/portal/desktop/request/{sender}/{token}"))
}

#[cfg(target_os = "macos")]
mod platform {
    use std::cell::Cell;
    use std::path::{Path, PathBuf};

    use block2::RcBlock;
    use objc2::{MainThreadMarker, rc::Retained};
    use objc2_app_kit::{
        NSModalResponse, NSModalResponseCancel, NSModalResponseOK, NSOpenPanel, NSSavePanel,
        NSWindow,
    };
    use objc2_foundation::{NSArray, NSString, NSURL};
    use rui_core::traits::{FileFilter, OpenDialogOptions, PlatformError, SaveDialogOptions};

    use super::allowed_extensions;

    #[derive(Clone)]
    pub(crate) struct DialogParent {
        window: Retained<NSWindow>,
    }

    pub(super) fn parent_for_window(
        window: &std::sync::Arc<winit::window::Window>,
    ) -> Option<DialogParent> {
        Some(DialogParent {
            window: crate::native::app_kit_window(window)?,
        })
    }

    pub(super) fn open_async(
        options: OpenDialogOptions,
        parent: Option<DialogParent>,
        callback: impl FnOnce(Result<Option<Vec<PathBuf>>, PlatformError>) + Send + 'static,
    ) {
        let Some(main_thread) = MainThreadMarker::new() else {
            callback(Err(PlatformError::Unsupported(String::from(
                "macOS file dialogs require the main thread",
            ))));
            return;
        };
        let panel = NSOpenPanel::openPanel(main_thread);
        configure_panel(
            &panel,
            &options.title,
            options.directory.as_deref(),
            None,
            &options.filters,
        );
        panel.setCanChooseFiles(!options.select_directories);
        panel.setCanChooseDirectories(options.select_directories);
        panel.setAllowsMultipleSelection(options.multiple);

        let callback = Cell::new(Some(callback));
        let result_panel = panel.clone();
        let keep_parent = parent.clone();
        let handler = RcBlock::new(move |response: NSModalResponse| {
            let _keep_parent = &keep_parent;
            if let Some(callback) = callback.take() {
                callback(open_result(&result_panel, response));
            }
        });
        if let Some(parent) = parent {
            panel.beginSheetModalForWindow_completionHandler(&parent.window, &handler);
        } else {
            panel.beginWithCompletionHandler(&handler);
        }
    }

    pub(super) fn save_async(
        options: SaveDialogOptions,
        parent: Option<DialogParent>,
        callback: impl FnOnce(Result<Option<PathBuf>, PlatformError>) + Send + 'static,
    ) {
        let Some(main_thread) = MainThreadMarker::new() else {
            callback(Err(PlatformError::Unsupported(String::from(
                "macOS file dialogs require the main thread",
            ))));
            return;
        };
        let panel = NSSavePanel::savePanel(main_thread);
        configure_panel(
            &panel,
            &options.title,
            options.directory.as_deref(),
            options.default_name.as_deref(),
            &options.filters,
        );

        let callback = Cell::new(Some(callback));
        let result_panel = panel.clone();
        let keep_parent = parent.clone();
        let handler = RcBlock::new(move |response: NSModalResponse| {
            let _keep_parent = &keep_parent;
            if let Some(callback) = callback.take() {
                callback(save_result(&result_panel, response));
            }
        });
        if let Some(parent) = parent {
            panel.beginSheetModalForWindow_completionHandler(&parent.window, &handler);
        } else {
            panel.beginWithCompletionHandler(&handler);
        }
    }

    fn configure_panel(
        panel: &NSSavePanel,
        title: &str,
        directory: Option<&Path>,
        default_name: Option<&str>,
        filters: &[FileFilter],
    ) {
        panel.setTitle(Some(&NSString::from_str(title)));
        if let Some(directory) = directory {
            let path = NSString::from_str(&directory.to_string_lossy());
            panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(&path)));
        }
        if let Some(default_name) = default_name {
            panel.setNameFieldStringValue(&NSString::from_str(default_name));
        }
        let extensions = allowed_extensions(filters)
            .iter()
            .map(|extension| NSString::from_str(extension))
            .collect::<Vec<_>>();
        if !extensions.is_empty() {
            let types = NSArray::from_retained_slice(&extensions);
            set_allowed_file_types(panel, &types);
        }
    }

    #[allow(deprecated)]
    fn set_allowed_file_types(panel: &NSSavePanel, types: &NSArray<NSString>) {
        panel.setAllowedFileTypes(Some(types));
    }

    fn open_result(
        panel: &NSOpenPanel,
        response: NSModalResponse,
    ) -> Result<Option<Vec<PathBuf>>, PlatformError> {
        if response == NSModalResponseCancel {
            return Ok(None);
        }
        if response != NSModalResponseOK {
            return Err(PlatformError::Dialog(format!(
                "open panel ended with response {response}"
            )));
        }
        panel
            .URLs()
            .iter()
            .map(|url| {
                url.path()
                    .map(|path| PathBuf::from(path.to_string()))
                    .ok_or_else(|| {
                        PlatformError::Dialog(String::from(
                            "open panel returned a URL without a path",
                        ))
                    })
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some)
    }

    fn save_result(
        panel: &NSSavePanel,
        response: NSModalResponse,
    ) -> Result<Option<PathBuf>, PlatformError> {
        if response == NSModalResponseCancel {
            return Ok(None);
        }
        if response != NSModalResponseOK {
            return Err(PlatformError::Dialog(format!(
                "save panel ended with response {response}"
            )));
        }
        panel
            .URL()
            .and_then(|url| url.path())
            .map(|path| Some(PathBuf::from(path.to_string())))
            .ok_or_else(|| {
                PlatformError::Dialog(String::from("save panel returned a URL without a path"))
            })
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::thread;

    use rui_core::traits::{OpenDialogOptions, PlatformError, SaveDialogOptions};

    /// Windows keeps the winit window `Arc` inside this parent (see
    /// `crate::native`): the owner HWND must stay alive for the whole modal
    /// `IFileDialog::Show` call on the worker thread, unlike the Linux parent
    /// below, which passes only a handle string to the portal.
    pub(crate) type DialogParent = crate::native::WindowsDialogParent;

    pub(super) fn parent_for_window(window: &Arc<winit::window::Window>) -> Option<DialogParent> {
        crate::native::dialog_parent(window)
    }

    pub(super) fn open_async(
        options: OpenDialogOptions,
        parent: Option<DialogParent>,
        callback: impl FnOnce(Result<Option<Vec<PathBuf>>, PlatformError>) + Send + 'static,
    ) {
        drop(thread::spawn(move || {
            callback(crate::native::show_open(&options, parent.as_ref()))
        }));
    }

    pub(super) fn save_async(
        options: SaveDialogOptions,
        parent: Option<DialogParent>,
        callback: impl FnOnce(Result<Option<PathBuf>, PlatformError>) + Send + 'static,
    ) {
        drop(thread::spawn(move || {
            callback(crate::native::show_save(&options, parent.as_ref()))
        }));
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use std::collections::HashMap;
    use std::ffi::OsString;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;

    use raw_window_handle::HasWindowHandle as _;
    use rui_core::traits::{OpenDialogOptions, PlatformError, SaveDialogOptions};
    use zbus::MatchRule;
    use zbus::blocking::{Connection, MessageIterator, Proxy};
    use zbus::message::Type;
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

    use super::{decode_file_uri, portal_filters, portal_request_path};

    const DESTINATION: &str = "org.freedesktop.portal.Desktop";
    const PATH: &str = "/org/freedesktop/portal/desktop";
    const FILE_CHOOSER: &str = "org.freedesktop.portal.FileChooser";
    const REQUEST: &str = "org.freedesktop.portal.Request";
    static NEXT_TOKEN: AtomicU64 = AtomicU64::new(0);

    /// X11 parent handle for the desktop portal.
    ///
    /// Only the handle string crosses into the portal call, so the winit
    /// window is deliberately not kept alive here (unlike Windows, whose
    /// owner HWND must survive the modal `Show` call): when the parent window
    /// closes, the UI thread fails the parked callback and a late portal
    /// response is ignored.
    pub(crate) struct DialogParent {
        handle: String,
    }

    pub(super) fn parent_for_window(window: &Arc<winit::window::Window>) -> Option<DialogParent> {
        let handle = window.window_handle().ok()?;
        let parent = match handle.as_raw() {
            raw_window_handle::RawWindowHandle::Xlib(handle) => DialogParent {
                handle: format!("x11:{:x}", handle.window),
            },
            raw_window_handle::RawWindowHandle::Xcb(handle) => DialogParent {
                handle: format!("x11:{:x}", handle.window.get()),
            },
            // A Wayland parent requires an xdg_foreign handle, which winit
            // does not expose together with its connection.
            _ => return None,
        };
        Some(parent)
    }

    pub(super) fn open_async(
        options: OpenDialogOptions,
        parent: Option<DialogParent>,
        callback: impl FnOnce(Result<Option<Vec<PathBuf>>, PlatformError>) + Send + 'static,
    ) {
        drop(thread::spawn(move || {
            callback(show_open(&options, parent.as_ref()))
        }));
    }

    pub(super) fn save_async(
        options: SaveDialogOptions,
        parent: Option<DialogParent>,
        callback: impl FnOnce(Result<Option<PathBuf>, PlatformError>) + Send + 'static,
    ) {
        drop(thread::spawn(move || {
            callback(show_save(&options, parent.as_ref()))
        }));
    }

    fn show_open(
        options: &OpenDialogOptions,
        parent: Option<&DialogParent>,
    ) -> Result<Option<Vec<PathBuf>>, PlatformError> {
        let mut settings = PortalOptions::new("open", parent)?;
        settings.insert("multiple", Value::from(options.multiple));
        settings.insert("directory", Value::from(options.select_directories));
        settings.directory(options.directory.as_deref());
        settings.filters(&options.filters);
        let (status, results) = settings.call("OpenFile", &options.title)?;
        match status {
            0 => portal_paths(results).map(Some),
            1 => Ok(None),
            2 => Err(portal_response_error(results)),
            other => Err(PlatformError::Dialog(format!(
                "portal returned unknown response status {other}"
            ))),
        }
    }

    fn show_save(
        options: &SaveDialogOptions,
        parent: Option<&DialogParent>,
    ) -> Result<Option<PathBuf>, PlatformError> {
        let mut settings = PortalOptions::new("save", parent)?;
        settings.directory(options.directory.as_deref());
        settings.filters(&options.filters);
        if let Some(name) = &options.default_name {
            settings.insert("current_name", Value::from(name.clone()));
        }
        let (status, results) = settings.call("SaveFile", &options.title)?;
        match status {
            0 => {
                let mut paths = portal_paths(results)?;
                if paths.len() != 1 {
                    return Err(PlatformError::Dialog(format!(
                        "save portal returned {} paths instead of one",
                        paths.len()
                    )));
                }
                Ok(Some(paths.remove(0)))
            }
            1 => Ok(None),
            2 => Err(portal_response_error(results)),
            other => Err(PlatformError::Dialog(format!(
                "portal returned unknown response status {other}"
            ))),
        }
    }

    struct PortalOptions {
        connection: Connection,
        signals: MessageIterator,
        expected_path: String,
        parent_window: String,
        values: HashMap<&'static str, Value<'static>>,
    }

    impl PortalOptions {
        fn new(token_kind: &str, parent: Option<&DialogParent>) -> Result<Self, PlatformError> {
            let connection = Connection::session()
                .map_err(|error| portal_error("connect to session bus", error))?;
            let sender = connection.unique_name().ok_or_else(|| {
                PlatformError::Dialog(String::from("session bus has no unique sender name"))
            })?;
            let sequence = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
            let token = format!("rui_{token_kind}_{}_{sequence}", std::process::id());
            let expected_path = portal_request_path(sender.as_str(), &token).ok_or_else(|| {
                PlatformError::Dialog(String::from("could not construct portal request path"))
            })?;
            let rule = (|| -> zbus::Result<_> {
                Ok(MatchRule::builder()
                    .msg_type(Type::Signal)
                    .sender(DESTINATION)?
                    .path(expected_path.as_str())?
                    .interface(REQUEST)?
                    .member("Response")?
                    .build())
            })()
            .map_err(|error| portal_error("create portal response match", error))?;
            let signals = MessageIterator::for_match_rule(rule, &connection, Some(16))
                .map_err(|error| portal_error("subscribe to portal response", error))?;
            let mut values = HashMap::new();
            values.insert("handle_token", Value::from(token));
            Ok(Self {
                connection,
                signals,
                expected_path,
                parent_window: parent.map_or_else(String::new, |parent| parent.handle.clone()),
                values,
            })
        }

        fn insert(&mut self, key: &'static str, value: Value<'static>) {
            self.values.insert(key, value);
        }

        fn directory(&mut self, directory: Option<&Path>) {
            if let Some(directory) = directory {
                let mut bytes = directory.as_os_str().as_bytes().to_vec();
                bytes.push(0);
                self.insert("current_folder", Value::from(bytes));
            }
        }

        fn filters(&mut self, filters: &[rui_core::traits::FileFilter]) {
            let filters = portal_filters(filters);
            if !filters.is_empty() {
                self.insert("filters", Value::from(filters));
            }
        }

        fn call(
            mut self,
            method: &str,
            title: &str,
        ) -> Result<(u32, HashMap<String, OwnedValue>), PlatformError> {
            let proxy = Proxy::new(&self.connection, DESTINATION, PATH, FILE_CHOOSER)
                .map_err(|error| portal_error("create file chooser proxy", error))?;
            let request: OwnedObjectPath = proxy
                .call(method, &(self.parent_window.as_str(), title, self.values))
                .map_err(|error| portal_error("call file chooser portal", error))?;
            if request.as_str() != self.expected_path {
                return Err(PlatformError::Dialog(format!(
                    "portal returned request path {}, expected {}",
                    request.as_str(),
                    self.expected_path
                )));
            }
            for message in &mut self.signals {
                let message =
                    message.map_err(|error| portal_error("read portal response", error))?;
                if message.header().path().map(|path| path.as_str())
                    != Some(self.expected_path.as_str())
                {
                    continue;
                }
                return message
                    .body()
                    .deserialize::<(u32, HashMap<String, OwnedValue>)>()
                    .map_err(|error| portal_error("decode portal response", error));
            }
            Err(PlatformError::Dialog(String::from(
                "session bus closed before the portal responded",
            )))
        }
    }

    fn portal_paths(
        mut results: HashMap<String, OwnedValue>,
    ) -> Result<Vec<PathBuf>, PlatformError> {
        let uris = results.remove("uris").ok_or_else(|| {
            PlatformError::Dialog(String::from("portal response did not contain URIs"))
        })?;
        let uris = Vec::<String>::try_from(uris)
            .map_err(|error| PlatformError::Dialog(format!("invalid portal URIs: {error}")))?;
        uris.iter().map(|uri| file_uri_path(uri)).collect()
    }

    fn file_uri_path(uri: &str) -> Result<PathBuf, PlatformError> {
        decode_file_uri(uri).map(|path| PathBuf::from(OsString::from_vec(path)))
    }

    fn portal_response_error(results: HashMap<String, OwnedValue>) -> PlatformError {
        let message = results
            .get("message")
            .and_then(|value| String::try_from(value.clone()).ok())
            .unwrap_or_else(|| String::from("the desktop portal rejected the request"));
        PlatformError::Dialog(message)
    }

    fn portal_error(context: &str, error: impl std::fmt::Display) -> PlatformError {
        PlatformError::Dialog(format!("{context}: {error}"))
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod platform {
    use std::path::PathBuf;

    use rui_core::traits::{OpenDialogOptions, PlatformError, SaveDialogOptions};

    pub(crate) struct DialogParent;

    pub(super) fn parent_for_window(
        _window: &std::sync::Arc<winit::window::Window>,
    ) -> Option<DialogParent> {
        None
    }

    pub(super) fn open_async(
        _options: OpenDialogOptions,
        _parent: Option<DialogParent>,
        callback: impl FnOnce(Result<Option<Vec<PathBuf>>, PlatformError>) + Send + 'static,
    ) {
        callback(Err(unsupported()));
    }

    pub(super) fn save_async(
        _options: SaveDialogOptions,
        _parent: Option<DialogParent>,
        callback: impl FnOnce(Result<Option<PathBuf>, PlatformError>) + Send + 'static,
    ) {
        callback(Err(unsupported()));
    }

    fn unsupported() -> PlatformError {
        PlatformError::Unsupported(String::from("native file dialogs on this target"))
    }
}

#[cfg(test)]
mod tests {
    use rui_core::traits::FileFilter;

    use super::*;

    fn filter(extensions: &[&str]) -> FileFilter {
        FileFilter {
            name: String::from("Images"),
            extensions: extensions.iter().map(|value| (*value).to_owned()).collect(),
        }
    }

    #[test]
    fn filter_translations_sanitize_extensions() {
        let filters = vec![filter(&[
            "png",
            ".jpg",
            "",
            "bad/name",
            "*.gif",
            "two words",
        ])];
        assert_eq!(allowed_extensions(&filters), vec!["png", "jpg"]);
        assert_eq!(
            windows_filter_specs(&filters),
            vec![(String::from("Images"), String::from("*.png;*.jpg"))]
        );
        assert_eq!(
            portal_filters(&filters),
            vec![(
                String::from("Images"),
                vec![(0, String::from("*.png")), (0, String::from("*.jpg"))]
            )]
        );
        assert!(windows_filter_specs(&[filter(&[])]).is_empty());
        assert!(portal_filters(&[filter(&[""])]).is_empty());
    }

    #[test]
    fn folder_picker_drops_file_filters() {
        let mut options = OpenDialogOptions {
            filters: vec![filter(&["png"])],
            ..OpenDialogOptions::default()
        };
        assert_eq!(open_dialog_filters(&options), options.filters.as_slice());

        options.select_directories = true;
        assert!(
            open_dialog_filters(&options).is_empty(),
            "a folder picker must not set file filters"
        );
    }

    #[test]
    fn file_uris_are_percent_decoded() {
        assert_eq!(
            decode_file_uri("file:///tmp/a%20b+%E2%82%AC.png").unwrap(),
            "/tmp/a b+€.png".as_bytes()
        );
        assert_eq!(
            decode_file_uri("file://localhost/tmp/a").unwrap(),
            b"/tmp/a"
        );
        assert_eq!(decode_file_uri("file:///tmp/%FF").unwrap(), b"/tmp/\xFF");
    }

    #[test]
    fn unsafe_file_uris_are_rejected() {
        for uri in [
            "https://example.com/a",
            "file://server/share/a",
            "file:///tmp/%",
            "file:///tmp/%0",
            "file:///tmp/%GG",
            "file:///tmp/%00",
            "file://localhost",
        ] {
            assert!(decode_file_uri(uri).is_err(), "accepted {uri}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_dialog_parent_does_not_retain_the_window() {
        assert_eq!(
            std::mem::size_of::<DialogParent>(),
            std::mem::size_of::<String>()
        );
    }

    #[test]
    fn portal_request_paths_use_the_unique_sender_and_token() {
        assert_eq!(
            portal_request_path(":1.42", "rui_open_7").as_deref(),
            Some("/org/freedesktop/portal/desktop/request/1_42/rui_open_7")
        );
        assert!(portal_request_path("1.42", "rui_open_7").is_none());
        assert!(portal_request_path(":1.42", "bad-token").is_none());
    }
}
