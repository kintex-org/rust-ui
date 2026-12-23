//! Isolated operating-system calls that require `unsafe`.
//!
//! The rest of the crate uses the safe wrappers in this module. Each unsafe
//! block documents the handle, thread, and lifetime guarantees it relies on.

#![allow(unsafe_code)]

#[cfg(target_os = "macos")]
pub(crate) fn app_kit_window(
    window: &winit::window::Window,
) -> Option<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
    use objc2::rc::Retained;
    use objc2_app_kit::NSView;
    use raw_window_handle::HasWindowHandle as _;

    let handle = window.window_handle().ok()?;
    match handle.as_raw() {
        raw_window_handle::RawWindowHandle::AppKit(handle) => {
            // SAFETY: the handle comes from a live winit window. Retaining the
            // view and its window keeps both alive for the dialog parent.
            let view: Retained<NSView> =
                unsafe { Retained::retain(handle.ns_view.as_ptr().cast()) }?;
            view.window()
        }
        _ => None,
    }
}

#[cfg(target_os = "macos")]
objc2::define_class!(
    // SAFETY: NSObject has no subclassing requirements and the class does not
    // implement Drop.
    #[unsafe(super(objc2::runtime::NSObject))]
    #[thread_kind = objc2::MainThreadOnly]
    #[ivars = Box<dyn Fn()>]
    struct FrameClockTarget;

    impl FrameClockTarget {
        #[unsafe(method(tick:))]
        fn tick(&self, _link: &objc2::runtime::AnyObject) {
            use objc2::DefinedClass as _;
            (self.ivars())();
        }
    }
);

/// Calls back once per refresh of the display that shows a window.
#[cfg(target_os = "macos")]
pub(crate) struct FrameClock {
    link: objc2::rc::Retained<objc2::runtime::AnyObject>,
}

#[cfg(target_os = "macos")]
impl FrameClock {
    /// Creates a paused clock. Returns `None` before macOS 14, which has no
    /// display link for views.
    pub(crate) fn new(window: &winit::window::Window, tick: Box<dyn Fn()>) -> Option<Self> {
        use objc2::rc::Retained;
        use objc2::runtime::{AnyObject, NSObjectProtocol as _};
        use objc2::{MainThreadMarker, MainThreadOnly as _, msg_send, sel};
        use objc2_foundation::{NSRunLoop, NSRunLoopCommonModes};

        let main_thread = MainThreadMarker::new()?;
        let view = app_kit_window(window)?.contentView()?;
        if !view.respondsToSelector(sel!(displayLinkWithTarget:selector:)) {
            return None;
        }
        let target = FrameClockTarget::alloc(main_thread).set_ivars(tick);
        // SAFETY: `init` of NSObject takes no arguments. The view answers the
        // selector (checked above), the target implements `tick:` with one
        // object argument, and the link retains its target. The run loop is
        // the one of the main thread, which also runs winit.
        let link = unsafe {
            let target: Retained<FrameClockTarget> = msg_send![super(target), init];
            let link: Option<Retained<AnyObject>> = msg_send![
                &*view,
                displayLinkWithTarget: &*target,
                selector: sel!(tick:)
            ];
            let link = link?;
            let _: () = msg_send![&*link, setPaused: true];
            let _: () = msg_send![
                &*link,
                addToRunLoop: &*NSRunLoop::currentRunLoop(),
                forMode: NSRunLoopCommonModes
            ];
            link
        };
        Some(Self { link })
    }

    pub(crate) fn set_running(&self, running: bool) {
        // SAFETY: `setPaused:` of CADisplayLink takes one BOOL.
        let _: () = unsafe { objc2::msg_send![&*self.link, setPaused: !running] };
    }
}

#[cfg(target_os = "macos")]
impl Drop for FrameClock {
    fn drop(&mut self) {
        // SAFETY: `invalidate` takes no arguments; it removes the link from the
        // run loop and releases the target.
        let _: () = unsafe { objc2::msg_send![&*self.link, invalidate] };
    }
}

/// Returns whether macOS reports that no part of the window can be seen.
#[cfg(target_os = "macos")]
pub(crate) fn window_hidden(window: &winit::window::Window) -> bool {
    use objc2_app_kit::NSWindowOcclusionState;

    app_kit_window(window).is_some_and(|window| {
        !window
            .occlusionState()
            .contains(NSWindowOcclusionState::Visible)
    })
}

/// Reads the macOS preference for double-clicking the window title bar.
#[cfg(target_os = "macos")]
pub(crate) fn title_bar_double_click_setting() -> Option<String> {
    use objc2_foundation::{NSString, NSUserDefaults};

    NSUserDefaults::standardUserDefaults()
        .stringForKey(&NSString::from_str("AppleActionOnDoubleClick"))
        .map(|value| value.to_string())
}

/// Returns the current pointer position in the window's logical coordinates.
///
/// During an OS file drag the window receives no cursor-move events, so the
/// tracked position can be stale. macOS and Windows answer the position from
/// the OS; other systems return `None` so the caller keeps its fallback.
#[cfg(target_os = "macos")]
pub(crate) fn pointer_position(
    window: &winit::window::Window,
    _scale: f32,
) -> Option<rui_core::geom::Point> {
    let ns_window = app_kit_window(window)?;
    let location = ns_window.mouseLocationOutsideOfEventStream();
    let height = ns_window.contentView()?.frame().size.height;
    Some(crate::input::top_left_point(location.x, location.y, height))
}

/// Returns the current pointer position in the window's logical coordinates.
///
/// During an OS file drag the window receives no cursor-move events, so the
/// tracked position can be stale. macOS and Windows answer the position from
/// the OS; other systems return `None` so the caller keeps its fallback.
#[cfg(target_os = "windows")]
pub(crate) fn pointer_position(
    window: &winit::window::Window,
    scale: f32,
) -> Option<rui_core::geom::Point> {
    use raw_window_handle::HasWindowHandle as _;
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

    let handle = window.window_handle().ok()?;
    let raw_window_handle::RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return None;
    };
    let hwnd = HWND(handle.hwnd.get() as *mut core::ffi::c_void);
    let mut point = POINT::default();
    // SAFETY: `point` is a valid out parameter; the call only reads the
    // cursor position of the interactive session.
    if unsafe { GetCursorPos(&mut point) }.is_err() {
        return None;
    }
    // SAFETY: `hwnd` belongs to the live window retained by the caller and
    // `point` is a valid in/out parameter for the conversion.
    if !unsafe { ScreenToClient(hwnd, &mut point) }.as_bool() {
        return None;
    }
    Some(crate::input::logical_point(
        winit::dpi::PhysicalPosition::new(f64::from(point.x), f64::from(point.y)),
        scale,
    ))
}

/// Returns the current pointer position in the window's logical coordinates.
///
/// During an OS file drag the window receives no cursor-move events, so the
/// tracked position can be stale. macOS and Windows answer the position from
/// the OS; other systems return `None` so the caller keeps its fallback.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(crate) fn pointer_position(
    _window: &winit::window::Window,
    _scale: f32,
) -> Option<rui_core::geom::Point> {
    None
}

/// Applies the macOS title bar traffic-light position.
#[cfg(target_os = "macos")]
pub(crate) fn apply_titlebar(
    window: &winit::window::Window,
    titlebar: rui_core::traits::TitleBarOptions,
) {
    use objc2_app_kit::{NSWindowButton, NSWindowStyleMask};
    use objc2_foundation::NSPoint;

    let Some(position) = titlebar.traffic_light_position else {
        return;
    };
    let Some(ns_window) = app_kit_window(window) else {
        return;
    };
    if ns_window
        .styleMask()
        .contains(NSWindowStyleMask::FullScreen)
    {
        return;
    }
    let (Some(close), Some(minimize), Some(zoom)) = (
        ns_window.standardWindowButton(NSWindowButton::CloseButton),
        ns_window.standardWindowButton(NSWindowButton::MiniaturizeButton),
        ns_window.standardWindowButton(NSWindowButton::ZoomButton),
    ) else {
        return;
    };
    // SAFETY: the close button belongs to a live NSWindow retained above, and
    // its superview is the live title bar view for this call.
    let Some(titlebar_view) = (unsafe { close.superview() }) else {
        return;
    };
    // SAFETY: the title bar view belongs to the live window hierarchy above.
    let Some(container) = (unsafe { titlebar_view.superview() }) else {
        return;
    };
    let close_frame = close.frame();
    let minimize_frame = minimize.frame();
    let mut gap = minimize_frame.origin.x - (close_frame.origin.x + close_frame.size.width);
    if !gap.is_finite() || gap < 0.0 {
        gap = 6.0;
    }
    let geometry = crate::window::traffic_light_geometry(
        ns_window.frame().size.height as f32,
        titlebar_view.frame().size.height as f32,
        close_frame.size.width as f32,
        close_frame.size.height as f32,
        gap as f32,
        position,
    );
    let container_height = f64::from(geometry.container_height);
    let container_y = f64::from(geometry.container_origin_y);
    let mut container_frame = container.frame();
    if (container_frame.size.height - container_height).abs() > 0.001
        || (container_frame.origin.y - container_y).abs() > 0.001
    {
        container_frame.size.height = container_height;
        container_frame.origin.y = container_y;
        container.setFrame(container_frame);
    }
    let buttons = [&close, &minimize, &zoom];
    for (button, (x, y)) in buttons.into_iter().zip(geometry.button_origins) {
        let frame = button.frame();
        let x = f64::from(x);
        let y = f64::from(y);
        if (frame.origin.x - x).abs() > 0.001 || (frame.origin.y - y).abs() > 0.001 {
            button.setFrameOrigin(NSPoint { x, y });
        }
    }
}

/// Wraps the display owned by winit in a guest Wayland connection.
#[cfg(target_os = "linux")]
pub(crate) fn wayland_connection(
    display: &winit::event_loop::OwnedDisplayHandle,
) -> Option<smithay_client_toolkit::reexports::client::Connection> {
    use raw_window_handle::HasDisplayHandle as _;
    use smithay_client_toolkit::reexports::client::Connection;
    use smithay_client_toolkit::reexports::client::backend::Backend;

    let handle = display.display_handle().ok()?;
    let raw_window_handle::RawDisplayHandle::Wayland(handle) = handle.as_raw() else {
        return None;
    };
    // SAFETY: winit enables the client_system backend and owns this display.
    // The caller keeps an OwnedDisplayHandle clone in the worker until its
    // Wayland state is dropped and joins the worker before dropping the last
    // handle. The guest backend never disconnects the foreign display.
    let backend = unsafe { Backend::from_foreign_display(handle.display.as_ptr().cast()) };
    Some(Connection::from_backend(backend))
}

/// Opens a validated URL with the Windows shell.
#[cfg(target_os = "windows")]
pub(crate) fn shell_open_url(url: &str) -> Result<(), rui_core::traits::PlatformError> {
    use rui_core::traits::{PlatformError, UrlError};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::PCWSTR;

    let operation = wide("open");
    let target = wide(url);
    // SAFETY: both wide buffers are null-terminated and stay alive for the
    // call. ShellExecuteW does not start a shell; the URL is passed as the
    // single lpFile argument.
    let result = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(operation.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        return Err(PlatformError::Url(UrlError::Launch(format!(
            "ShellExecuteW failed with code {}",
            result.0 as isize
        ))));
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn wide(value: &str) -> Vec<u16> {
    value
        .encode_utf16()
        .filter(|unit| *unit != 0)
        .chain(std::iter::once(0))
        .collect()
}

/// Translates one winit message against the current application menu.
#[cfg(target_os = "windows")]
pub(crate) fn translate_accelerator(message: *const core::ffi::c_void, accelerator: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{HACCEL, MSG, TranslateAcceleratorW};

    if message.is_null() || accelerator == 0 {
        return false;
    }
    // SAFETY: winit supplies a valid `MSG` for the duration of this hook. The
    // shared slot is cleared before its menu is dropped and set only after the
    // replacement menu is attached, so the HACCEL is alive here.
    unsafe {
        let message = &*message.cast::<MSG>();
        TranslateAcceleratorW(
            message.hwnd,
            HACCEL(accelerator as *mut core::ffi::c_void),
            message,
        ) != 0
    }
}

/// Attaches a menu to a window HWND.
#[cfg(target_os = "windows")]
pub(crate) fn attach_hwnd(
    menu: &muda::Menu,
    hwnd: isize,
) -> Result<(), rui_core::traits::PlatformError> {
    use rui_core::traits::PlatformError;

    // SAFETY: `hwnd` comes from `window_handle()` of a live winit window, and
    // the caller detaches the menu before the window is destroyed.
    unsafe { menu.init_for_hwnd(hwnd) }
        .map_err(|error| PlatformError::Menu(format!("attach menu to window: {error}")))
}

/// Detaches a menu from a window HWND.
#[cfg(target_os = "windows")]
pub(crate) fn detach_hwnd(
    menu: &muda::Menu,
    hwnd: isize,
) -> Result<(), rui_core::traits::PlatformError> {
    use rui_core::traits::PlatformError;

    // SAFETY: the HWND belongs to a live winit window and this is the matching
    // detach for a previous `attach_hwnd` call.
    unsafe { menu.remove_for_hwnd(hwnd) }
        .map_err(|error| PlatformError::Menu(format!("detach menu from window: {error}")))
}

#[cfg(target_os = "windows")]
mod com {
    use std::marker::PhantomData;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::sync::Arc;

    use raw_window_handle::HasWindowHandle as _;
    use rui_core::traits::{FileFilter, OpenDialogOptions, PlatformError, SaveDialogOptions};
    use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
        CoInitializeEx, CoTaskMemFree, CoUninitialize, IBindCtx,
    };
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT,
        FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileDialog,
        IFileOpenDialog, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName,
        SIGDN_FILESYSPATH,
    };
    use windows::core::{GUID, HRESULT, IUnknown, Interface, PCWSTR};

    use crate::dialogs::{open_dialog_filters, windows_filter_specs};

    pub(crate) struct DialogParent {
        hwnd: isize,
        _window: Arc<winit::window::Window>,
    }

    pub(crate) fn dialog_parent(window: &Arc<winit::window::Window>) -> Option<DialogParent> {
        let handle = window.window_handle().ok()?;
        match handle.as_raw() {
            raw_window_handle::RawWindowHandle::Win32(handle) => Some(DialogParent {
                hwnd: handle.hwnd.get(),
                _window: Arc::clone(window),
            }),
            _ => None,
        }
    }

    struct ComApartment(PhantomData<Rc<()>>);

    impl ComApartment {
        fn new() -> Result<Self, PlatformError> {
            // SAFETY: this worker thread has no other COM initialization. The
            // guard is !Send and uninitializes COM on this same thread.
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
                .ok()
                .map_err(|error| com_error("initialize COM", error))?;
            Ok(Self(PhantomData))
        }
    }

    impl Drop for ComApartment {
        fn drop(&mut self) {
            // SAFETY: `new` succeeded and this !Send guard stays on that thread.
            unsafe { CoUninitialize() };
        }
    }

    fn create_dialog<T: Interface>(class: &GUID) -> Result<T, PlatformError> {
        // SAFETY: COM is initialized by the caller's `ComApartment`; the class
        // identifiers are the system open/save dialog classes and T is the
        // matching interface requested from `CoCreateInstance`.
        unsafe { CoCreateInstance(class, None::<&IUnknown>, CLSCTX_INPROC_SERVER) }
            .map_err(|error| com_error("create file dialog", error))
    }

    fn configure_dialog(
        dialog: &IFileDialog,
        title: &str,
        directory: Option<&Path>,
        default_name: Option<&str>,
        filters: &[FileFilter],
        flags: windows::Win32::UI::Shell::FILEOPENDIALOGOPTIONS,
    ) -> Result<(), PlatformError> {
        // SAFETY: COM is initialized on this STA thread. Every interface and
        // null-terminated buffer stays live and immutable for its call.
        unsafe {
            let options = dialog
                .GetOptions()
                .map_err(|error| com_error("get dialog options", error))?;
            dialog
                .SetOptions(options | flags)
                .map_err(|error| com_error("set dialog options", error))?;
            let title = wide(title);
            dialog
                .SetTitle(PCWSTR(title.as_ptr()))
                .map_err(|error| com_error("set dialog title", error))?;
            if let Some(default_name) = default_name {
                let name = wide(default_name);
                dialog
                    .SetFileName(PCWSTR(name.as_ptr()))
                    .map_err(|error| com_error("set dialog file name", error))?;
            }
            if let Some(directory) = directory {
                use std::os::windows::ffi::OsStrExt;

                let path = directory
                    .as_os_str()
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect::<Vec<_>>();
                // A start folder that cannot be resolved (for example a
                // disconnected drive) is ignored instead of failing the
                // whole dialog.
                let folder: Result<IShellItem, windows::core::Error> =
                    SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None::<&IBindCtx>);
                if let Ok(folder) = folder {
                    dialog
                        .SetDefaultFolder(&folder)
                        .map_err(|error| com_error("set initial dialog folder", error))?;
                }
            }
            let filters = windows_filter_specs(filters)
                .iter()
                .map(|(name, spec)| (wide(name), wide(spec)))
                .collect::<Vec<_>>();
            if !filters.is_empty() {
                let specs = filters
                    .iter()
                    .map(|(name, spec)| COMDLG_FILTERSPEC {
                        pszName: PCWSTR(name.as_ptr()),
                        pszSpec: PCWSTR(spec.as_ptr()),
                    })
                    .collect::<Vec<_>>();
                dialog
                    .SetFileTypes(&specs)
                    .map_err(|error| com_error("set dialog filters", error))?;
            }
        }
        Ok(())
    }

    fn show_dialog(
        dialog: &IFileDialog,
        parent: Option<&DialogParent>,
    ) -> Result<bool, PlatformError> {
        // SAFETY: `dialog` is a live interface on the initializing STA thread.
        // The parent's Arc keeps its HWND alive for the whole modal Show call.
        let owner = parent.map(|parent| HWND(parent.hwnd as *mut core::ffi::c_void));
        match unsafe { dialog.Show(owner) } {
            Ok(()) => Ok(true),
            Err(error) if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => Ok(false),
            Err(error) => Err(com_error("show file dialog", error)),
        }
    }

    fn shell_item_path(item: &IShellItem) -> Result<PathBuf, PlatformError> {
        // SAFETY: `item` is a live shell item. `GetDisplayName` allocates a
        // null-terminated string with `CoTaskMemAlloc`, freed exactly once below.
        unsafe {
            let value = item
                .GetDisplayName(SIGDN_FILESYSPATH)
                .map_err(|error| com_error("read dialog result", error))?;
            let result = value
                .to_string()
                .map(PathBuf::from)
                .map_err(|error| PlatformError::Dialog(format!("invalid dialog path: {error}")));
            CoTaskMemFree(Some(value.0.cast()));
            result
        }
    }

    fn open_result(
        dialog: &IFileOpenDialog,
        multiple: bool,
    ) -> Result<Vec<PathBuf>, PlatformError> {
        // SAFETY: the dialog completed successfully and remains alive while its
        // result items are read on the same STA thread.
        unsafe {
            if multiple {
                let items = dialog
                    .GetResults()
                    .map_err(|error| com_error("get dialog results", error))?;
                let count = items
                    .GetCount()
                    .map_err(|error| com_error("count dialog results", error))?;
                (0..count)
                    .map(|index| {
                        let item = items
                            .GetItemAt(index)
                            .map_err(|error| com_error("get dialog result item", error))?;
                        shell_item_path(&item)
                    })
                    .collect()
            } else {
                let item = dialog
                    .GetResult()
                    .map_err(|error| com_error("get dialog result", error))?;
                Ok(vec![shell_item_path(&item)?])
            }
        }
    }

    fn save_result(dialog: &IFileSaveDialog) -> Result<PathBuf, PlatformError> {
        // SAFETY: the dialog completed successfully and remains alive while its
        // result item is read on the same STA thread.
        let item = unsafe { dialog.GetResult() }
            .map_err(|error| com_error("get save dialog result", error))?;
        shell_item_path(&item)
    }

    pub(crate) fn show_open(
        options: &OpenDialogOptions,
        parent: Option<&DialogParent>,
    ) -> Result<Option<Vec<PathBuf>>, PlatformError> {
        let _com = ComApartment::new()?;
        let dialog: IFileOpenDialog = create_dialog(&FileOpenDialog)?;
        let mut flags = FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST | FOS_FORCEFILESYSTEM;
        if options.multiple {
            flags |= FOS_ALLOWMULTISELECT;
        }
        if options.select_directories {
            flags |= FOS_PICKFOLDERS;
        }
        configure_dialog(
            &dialog,
            &options.title,
            options.directory.as_deref(),
            None,
            open_dialog_filters(options),
            flags,
        )?;
        if !show_dialog(&dialog, parent)? {
            return Ok(None);
        }
        open_result(&dialog, options.multiple).map(Some)
    }

    pub(crate) fn show_save(
        options: &SaveDialogOptions,
        parent: Option<&DialogParent>,
    ) -> Result<Option<PathBuf>, PlatformError> {
        let _com = ComApartment::new()?;
        let dialog: IFileSaveDialog = create_dialog(&FileSaveDialog)?;
        configure_dialog(
            &dialog,
            &options.title,
            options.directory.as_deref(),
            options.default_name.as_deref(),
            &options.filters,
            FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST | FOS_FORCEFILESYSTEM,
        )?;
        if !show_dialog(&dialog, parent)? {
            return Ok(None);
        }
        save_result(&dialog).map(Some)
    }

    fn wide(value: &str) -> Vec<u16> {
        value
            .encode_utf16()
            .filter(|unit| *unit != 0)
            .chain(std::iter::once(0))
            .collect()
    }

    fn com_error(context: &str, error: windows::core::Error) -> PlatformError {
        PlatformError::Dialog(format!("{context}: {error}"))
    }
}

#[cfg(target_os = "windows")]
pub(crate) use com::{DialogParent as WindowsDialogParent, dialog_parent, show_open, show_save};
