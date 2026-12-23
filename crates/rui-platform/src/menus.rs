//! Application menus and tray icons.
//!
//! Translates the platform-neutral [`MenuSpec`] and [`TraySpec`] contracts from
//! `rui-core` into native objects: menus through `muda`, tray icons through
//! `tray-icon`. The parent platform module owns a `NativeMenus` value and calls
//! `install_event_handlers` once to forward native menu and tray events into
//! the application.
//!
//! # Platform support
//!
//! - **macOS:** the menu bar always starts with the platform application menu
//!   (About, Services, Hide, Hide Others, Show All, Quit); the app's own
//!   entries follow it. The whole bar is installed through
//!   `Menu::init_for_nsapp` and removed through `Menu::remove_for_nsapp`.
//!   Quit is a regular item whose reserved id the platform routes to
//!   `CloseRequested` on every window, so quitting runs through the app's
//!   close handler instead of calling `terminate:`. The tray icon carries a
//!   context menu.
//! - **Windows:** the application menu is attached to the HWND of every window
//!   registered with `NativeMenus::attach_window`. The tray icon carries a
//!   context menu. The parent event loop translates keyboard accelerators
//!   against the current menu's `HACCEL` through winit's Windows message hook.
//! - **Linux/BSD:** winit exposes no native menu bar handle, so
//!   `NativeMenus::set_menu` returns [`PlatformError::Unsupported`] for `Some`
//!   and succeeds for `None`. Tray icons use the ksni StatusNotifier backend,
//!   including the context menu.
//!
//! All methods must run on the main thread: muda panics when a menu is created
//! off the main thread on macOS.

use std::collections::HashSet;
use std::sync::Arc;

#[cfg(target_os = "windows")]
use std::cell::Cell;
#[cfg(target_os = "windows")]
use std::rc::Rc;

use rui_core::traits::{MenuEntry, MenuSpec, PlatformError, TraySpec};

#[cfg(target_os = "windows")]
use crate::native::{attach_hwnd, detach_hwnd};

/// Native application menu and tray icon state.
///
/// Created once by the parent platform module. The menu is rebuilt from scratch
/// on every [`set_menu`](Self::set_menu) call; item ids from the spec are
/// passed through unchanged so [`muda::MenuEvent`]s carry the application's own
/// ids.
pub(crate) struct NativeMenus {
    menu: Option<muda::Menu>,
    tray: Option<tray_icon::TrayIcon>,
    /// Menu spec given before the event loop ran; attached in `resumed` so
    /// winit's `applicationDidFinishLaunching` cannot overwrite it with a
    /// default menu.
    pending_menu: Option<MenuSpec>,
    /// Tray spec given before the event loop ran; created in `resumed`.
    pending_tray: Option<TraySpec>,
    /// HWNDs of the windows the current menu is attached to.
    #[cfg(target_os = "windows")]
    menu_hwnds: Vec<isize>,
    /// Accelerator table shared with the event loop's message hook.
    #[cfg(target_os = "windows")]
    accelerator: Rc<Cell<isize>>,
}

impl NativeMenus {
    /// Creates an empty menu/tray state without touching the operating system.
    pub(crate) fn new() -> Self {
        Self {
            menu: None,
            tray: None,
            pending_menu: None,
            pending_tray: None,
            #[cfg(target_os = "windows")]
            menu_hwnds: Vec::new(),
            #[cfg(target_os = "windows")]
            accelerator: Rc::new(Cell::new(0)),
        }
    }

    /// Shares the current accelerator table with the Windows message hook.
    #[cfg(target_os = "windows")]
    pub(crate) fn accelerator_handle(&self) -> Rc<Cell<isize>> {
        Rc::clone(&self.accelerator)
    }

    /// Replaces the application menu; `None` removes it.
    ///
    /// The new menu is fully built before the previous one is detached, so a
    /// translation failure keeps the previous menu intact. On Linux/BSD `Some`
    /// returns [`PlatformError::Unsupported`] because winit has no native menu
    /// bar handle there; `None` always succeeds.
    ///
    /// When the event loop is not running yet (`running` is false), the spec
    /// is validated and stored, and the native menu is attached in
    /// [`attach_pending`](Self::attach_pending) once the loop resumes. This
    /// keeps spec errors returnable before the loop starts while making sure
    /// winit's `applicationDidFinishLaunching` cannot overwrite the menu with
    /// its default menu on macOS.
    ///
    /// On macOS the platform application menu (About, Services, Hide, Hide
    /// Others, Show All, Quit) is always installed; `None` installs it alone
    /// and `Some` appends the app's entries after it.
    pub(crate) fn set_menu(
        &mut self,
        menu: Option<MenuSpec>,
        running: bool,
    ) -> Result<(), PlatformError> {
        let Some(spec) = menu else {
            self.pending_menu = None;
            if running {
                self.replace_menu(None)?;
            } else {
                self.clear_menu();
            }
            return Ok(());
        };
        validate_menu_spec(&spec)?;
        if !running {
            self.pending_menu = Some(spec);
            return Ok(());
        }
        self.replace_menu(Some(spec))
    }

    /// Installs the menu built for `spec`, detaching the previous one first.
    fn replace_menu(&mut self, spec: Option<MenuSpec>) -> Result<(), PlatformError> {
        let built = build_installed_menu(spec.as_ref())?;
        self.clear_menu();
        if let Some(menu) = &built {
            self.attach_menu(menu)?;
        }
        #[cfg(target_os = "windows")]
        let accelerator = built.as_ref().map_or(0, |menu| menu.haccel());
        self.menu = built;
        #[cfg(target_os = "windows")]
        self.accelerator.set(accelerator);
        Ok(())
    }

    /// Attaches the menu and tray stored before the event loop ran.
    ///
    /// Called from `resumed`, after winit's `applicationDidFinishLaunching`
    /// on macOS installed any default menu, so the application's own menu
    /// wins. Spec errors were already returned by [`set_menu`](Self::set_menu)
    /// and [`set_tray`](Self::set_tray); only native construction errors can
    /// surface here.
    pub(crate) fn attach_pending(&mut self) -> Result<(), PlatformError> {
        let pending = self.pending_menu.take();
        #[cfg(target_os = "macos")]
        // The application menu is installed even when the app set no menu.
        self.replace_menu(pending)?;
        #[cfg(not(target_os = "macos"))]
        if pending.is_some() {
            self.replace_menu(pending)?;
        }
        if let Some(spec) = self.pending_tray.take() {
            self.tray = Some(build_tray(&spec)?);
        }
        Ok(())
    }

    /// Replaces the tray icon; `None` removes it.
    ///
    /// The icon RGBA pixels and the context menu are validated before any
    /// native object is created. When the event loop is not running yet, the
    /// spec is stored and the icon is created in
    /// [`attach_pending`](Self::attach_pending).
    pub(crate) fn set_tray(
        &mut self,
        tray: Option<TraySpec>,
        running: bool,
    ) -> Result<(), PlatformError> {
        let Some(spec) = tray else {
            self.pending_tray = None;
            // Dropping the tray icon removes it from the notification area.
            self.tray = None;
            return Ok(());
        };
        validate_tray_spec(&spec)?;
        if !running {
            self.pending_tray = Some(spec);
            return Ok(());
        }
        self.tray = Some(build_tray(&spec)?);
        Ok(())
    }

    /// Attaches the current menu to a freshly created window.
    ///
    /// Windows only. The parent calls this for every window it creates and
    /// [`detach_window`](Self::detach_window) before the window is destroyed.
    #[cfg(target_os = "windows")]
    pub(crate) fn attach_window(
        &mut self,
        window: &winit::window::Window,
    ) -> Result<(), PlatformError> {
        let hwnd = hwnd_of(window)?;
        if !self.menu_hwnds.contains(&hwnd) {
            self.menu_hwnds.push(hwnd);
        }
        if let Some(menu) = &self.menu {
            attach_hwnd(menu, hwnd)?;
        }
        Ok(())
    }

    /// Detaches the current menu from a window before it is destroyed.
    ///
    /// Windows only. Detaching is best effort because the menu may never have
    /// been attached to this HWND.
    #[cfg(target_os = "windows")]
    pub(crate) fn detach_window(
        &mut self,
        window: &winit::window::Window,
    ) -> Result<(), PlatformError> {
        let hwnd = hwnd_of(window)?;
        if let Some(menu) = &self.menu {
            let _ = detach_hwnd(menu, hwnd);
        }
        self.menu_hwnds.retain(|&tracked| tracked != hwnd);
        Ok(())
    }

    /// Detaches and forgets the current application menu, if any.
    fn clear_menu(&mut self) {
        #[cfg(target_os = "windows")]
        self.accelerator.set(0);
        let Some(menu) = self.menu.take() else {
            return;
        };
        self.detach_menu(&menu);
    }

    /// Installs `menu` as the global application menu bar.
    #[cfg(target_os = "macos")]
    fn attach_menu(&self, menu: &muda::Menu) -> Result<(), PlatformError> {
        menu.init_for_nsapp();
        Ok(())
    }

    /// Attaches `menu` to every registered window HWND.
    #[cfg(target_os = "windows")]
    fn attach_menu(&self, menu: &muda::Menu) -> Result<(), PlatformError> {
        for &hwnd in &self.menu_hwnds {
            if let Err(error) = attach_hwnd(menu, hwnd) {
                // Roll back the windows that already accepted the menu.
                for &attached in &self.menu_hwnds {
                    let _ = detach_hwnd(menu, attached);
                }
                return Err(error);
            }
        }
        Ok(())
    }

    /// Unreachable on Linux/BSD: [`validate_menu_spec`] rejects the spec first.
    #[cfg(any(
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    ))]
    fn attach_menu(&self, _menu: &muda::Menu) -> Result<(), PlatformError> {
        Ok(())
    }

    /// Removes the global application menu bar.
    #[cfg(target_os = "macos")]
    fn detach_menu(&self, menu: &muda::Menu) {
        menu.remove_for_nsapp();
    }

    /// Detaches the menu from every registered window HWND, best effort.
    #[cfg(target_os = "windows")]
    fn detach_menu(&self, menu: &muda::Menu) {
        for &hwnd in &self.menu_hwnds {
            let _ = detach_hwnd(menu, hwnd);
        }
    }

    /// Unreachable on Linux/BSD: no menu is ever stored there.
    #[cfg(any(
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    ))]
    fn detach_menu(&self, _menu: &muda::Menu) {}
}

impl Default for NativeMenus {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for NativeMenus {
    fn drop(&mut self) {
        // muda menus must be detached explicitly before they are dropped.
        self.clear_menu();
    }
}

/// Forwards native menu and tray events into the application.
///
/// The parent calls this once during startup. `menu_sink` receives every
/// [`muda::MenuEvent`] (its id is the item id from the [`MenuSpec`]) and
/// `tray_sink` receives every [`tray_icon::TrayIconEvent`]. Both sinks must be
/// thread-safe because native backends can emit events from their own threads;
/// wiring them back into the event loop, for example through its proxy, is the
/// parent's job.
///
/// tray-icon stores its handler in a `OnceLock`, so only the first call takes
/// effect for tray events; menu events go to the handler of the most recent
/// call.
pub(crate) fn install_event_handlers(
    menu_sink: impl Fn(muda::MenuEvent) + Send + Sync + 'static,
    tray_sink: impl Fn(tray_icon::TrayIconEvent) + Send + Sync + 'static,
) {
    muda::MenuEvent::set_event_handler(Some(Arc::new(menu_sink)));
    tray_icon::TrayIconEvent::set_event_handler(Some(tray_sink));
}

/// Item id of the macOS application menu's Quit item. The platform routes it
/// to the regular close path instead of the app's menu handler, so it must
/// not collide with an app-defined id.
#[cfg(target_os = "macos")]
pub(crate) const MACOS_QUIT_ID: &str = "rui:application-menu-quit";

/// Builds the menu to install for the given app spec.
///
/// On macOS the result always contains the platform application menu with
/// the app's own entries after it; `None` installs the application menu
/// alone. On Windows `None` installs nothing.
#[cfg(target_os = "macos")]
fn build_installed_menu(spec: Option<&MenuSpec>) -> Result<Option<muda::Menu>, PlatformError> {
    Ok(Some(build_macos_menu(spec)?))
}

/// Builds the menu to install for the given app spec; `None` installs nothing.
#[cfg(target_os = "windows")]
fn build_installed_menu(spec: Option<&MenuSpec>) -> Result<Option<muda::Menu>, PlatformError> {
    spec.map(build_menu).transpose()
}

/// Builds the menu to install for the given app spec; `None` installs nothing.
#[cfg(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
))]
fn build_installed_menu(spec: Option<&MenuSpec>) -> Result<Option<muda::Menu>, PlatformError> {
    spec.map(build_menu).transpose()
}

/// Returns the process name used in the macOS application menu labels.
#[cfg(target_os = "macos")]
fn application_name() -> String {
    objc2_foundation::NSProcessInfo::processInfo()
        .processName()
        .to_string()
}

/// Appends one item to the macOS application menu, mapping muda failures into
/// the platform error.
#[cfg(target_os = "macos")]
fn append_app_menu_item(
    menu: &muda::Submenu,
    item: &dyn muda::IsMenuItem,
) -> Result<(), PlatformError> {
    menu.append_item(item)
        .map_err(|error| PlatformError::Menu(format!("application menu: {error}")))
}

/// Builds the macOS menu bar: the platform application menu (About, Services,
/// Hide, Hide Others, Show All, Quit) followed by the app's own entries.
///
/// Quit is a regular item with a reserved id instead of muda's predefined
/// quit item: the predefined item calls `terminate:`, which skips the app's
/// close handler. The platform routes the reserved id to `CloseRequested` on
/// every window instead, so quitting runs through the close handler.
#[cfg(target_os = "macos")]
fn build_macos_menu(spec: Option<&MenuSpec>) -> Result<muda::Menu, PlatformError> {
    let name = application_name();
    let menu = muda::Menu::new();
    let app_menu = muda::Submenu::new(&name, true);
    append_app_menu_item(
        &app_menu,
        &muda::PredefinedMenuItem::about(Some(&format!("About {name}")), None),
    )?;
    append_app_menu_item(&app_menu, &muda::PredefinedMenuItem::separator())?;
    append_app_menu_item(
        &app_menu,
        &muda::PredefinedMenuItem::services(Some("Services")),
    )?;
    append_app_menu_item(
        &app_menu,
        &muda::PredefinedMenuItem::hide(Some(&format!("Hide {name}"))),
    )?;
    append_app_menu_item(
        &app_menu,
        &muda::PredefinedMenuItem::hide_others(Some("Hide Others")),
    )?;
    append_app_menu_item(
        &app_menu,
        &muda::PredefinedMenuItem::show_all(Some("Show All")),
    )?;
    append_app_menu_item(&app_menu, &muda::PredefinedMenuItem::separator())?;
    let quit_accelerator = parse_accelerator(Some("CmdOrCtrl+Q"))?;
    append_app_menu_item(
        &app_menu,
        &muda::MenuItem::with_id(
            MACOS_QUIT_ID,
            format!("Quit {name}"),
            true,
            quit_accelerator,
        ),
    )?;
    menu.append_item(&app_menu)
        .map_err(|error| PlatformError::Menu(format!("application menu: {error}")))?;
    if let Some(spec) = spec {
        materialize(&menu, &plan_menu(spec)?)?;
    }
    Ok(menu)
}

/// Validates a menu spec without creating native objects, so spec errors
/// still reach the caller before the event loop runs.
fn validate_menu_spec(spec: &MenuSpec) -> Result<(), PlatformError> {
    plan_menu(spec)?;
    validate_menu_support()
}

/// macOS and Windows have a native menu bar handle to attach to.
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn validate_menu_support() -> Result<(), PlatformError> {
    Ok(())
}

/// winit on Linux/BSD exposes no native menu bar handle to attach a menu to.
#[cfg(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
))]
fn validate_menu_support() -> Result<(), PlatformError> {
    Err(PlatformError::Unsupported(String::from(
        "application menus on Linux/BSD (winit has no native menu bar handle; \
         use a tray icon context menu instead)",
    )))
}

/// Builds the native tray icon from a spec, validating it first.
fn build_tray(spec: &TraySpec) -> Result<tray_icon::TrayIcon, PlatformError> {
    validate_tray_spec(spec)?;
    let icon =
        tray_icon::Icon::from_rgba(spec.icon_rgba.clone(), spec.icon_width, spec.icon_height)
            .map_err(|error| PlatformError::Menu(format!("tray icon image: {error}")))?;
    let mut builder = tray_icon::TrayIconBuilder::new()
        .with_tooltip(spec.tooltip.clone())
        .with_icon(icon);
    if !spec.menu.items.is_empty() {
        builder = builder.with_menu(Box::new(build_menu(&spec.menu)?));
    }
    builder
        .build()
        .map_err(|error| PlatformError::Menu(format!("tray icon: {error}")))
}

/// Validates the tray icon pixels and the context menu without creating any
/// native object.
fn validate_tray_spec(spec: &TraySpec) -> Result<(), PlatformError> {
    if spec.icon_width == 0 || spec.icon_height == 0 {
        return Err(PlatformError::Menu(format!(
            "tray icon dimensions must be positive, got {}x{}",
            spec.icon_width, spec.icon_height
        )));
    }
    let expected = u64::from(spec.icon_width) * u64::from(spec.icon_height) * 4;
    if spec.icon_rgba.len() as u64 != expected {
        return Err(PlatformError::Menu(format!(
            "tray icon has {} RGBA bytes but {}x{} pixels need {expected} bytes",
            spec.icon_rgba.len(),
            spec.icon_width,
            spec.icon_height
        )));
    }
    plan_menu(&spec.menu).map(|_| ())
}

/// One translated menu entry, before materialization into muda objects.
///
/// Translation is kept separate from muda construction so the spec mapping is
/// unit-testable without a display: muda panics when menus are created off the
/// main thread on macOS, which the test harness cannot guarantee.
#[derive(Clone, Debug, PartialEq, Eq)]
enum PlannedEntry {
    /// A clickable item; `checked` maps to a muda `CheckMenuItem`.
    Item {
        /// Stable item identifier reported back to the app.
        id: String,
        /// Visible label.
        label: String,
        /// Whether the item can be activated.
        enabled: bool,
        /// Whether the item materializes as a check menu item.
        checked: bool,
        /// Parsed keyboard shortcut.
        accelerator: Option<muda::accelerator::Accelerator>,
    },
    /// A horizontal separator.
    Separator,
    /// A nested submenu with a stable generated id.
    Submenu {
        /// Generated identifier derived from the entry's position.
        id: String,
        /// Submenu label.
        label: String,
        /// Nested entries.
        items: Vec<PlannedEntry>,
    },
}

/// Translates and validates a whole menu spec without creating native objects.
fn plan_menu(spec: &MenuSpec) -> Result<Vec<PlannedEntry>, PlatformError> {
    let mut ids = HashSet::new();
    plan_entries(&spec.items, "", &mut ids)
}

/// Translates the entries of one menu level; `path` is the dot-separated index
/// prefix used to derive stable submenu ids.
fn plan_entries(
    entries: &[MenuEntry],
    path: &str,
    ids: &mut HashSet<String>,
) -> Result<Vec<PlannedEntry>, PlatformError> {
    entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let entry_path = format!("{path}{index}");
            match entry {
                MenuEntry::Item {
                    id,
                    label,
                    enabled,
                    checked,
                    shortcut,
                } => {
                    validate_item_id(id, ids)?;
                    Ok(PlannedEntry::Item {
                        id: id.clone(),
                        label: label.clone(),
                        enabled: *enabled,
                        checked: *checked,
                        accelerator: parse_accelerator(shortcut.as_deref())?,
                    })
                }
                MenuEntry::Separator => Ok(PlannedEntry::Separator),
                MenuEntry::Submenu { label, items } => Ok(PlannedEntry::Submenu {
                    id: format!("submenu:{entry_path}"),
                    label: label.clone(),
                    items: plan_entries(items, &format!("{entry_path}."), ids)?,
                }),
            }
        })
        .collect()
}

/// Checks that an item id is non-empty and unique within the whole menu tree.
fn validate_item_id(id: &str, ids: &mut HashSet<String>) -> Result<(), PlatformError> {
    if id.is_empty() {
        return Err(PlatformError::Menu(String::from(
            "menu item id must not be empty",
        )));
    }
    if !ids.insert(id.to_string()) {
        return Err(PlatformError::Menu(format!(
            "duplicate menu item id {id:?}"
        )));
    }
    Ok(())
}

/// Parses a `CmdOrCtrl+Q`-style shortcut into a muda accelerator.
fn parse_accelerator(
    shortcut: Option<&str>,
) -> Result<Option<muda::accelerator::Accelerator>, PlatformError> {
    shortcut
        .map(|text| {
            text.parse::<muda::accelerator::Accelerator>()
                .map_err(|error| {
                    PlatformError::Menu(format!("invalid menu shortcut {text:?}: {error}"))
                })
        })
        .transpose()
}

/// A menu or submenu that planned entries can be appended to.
trait MaterializeTarget {
    /// Appends one item, mapping muda failures into the platform error.
    fn append_item(&self, item: &dyn muda::IsMenuItem) -> Result<(), muda::Error>;
}

impl MaterializeTarget for muda::Menu {
    fn append_item(&self, item: &dyn muda::IsMenuItem) -> Result<(), muda::Error> {
        self.append(item)
    }
}

impl MaterializeTarget for muda::Submenu {
    fn append_item(&self, item: &dyn muda::IsMenuItem) -> Result<(), muda::Error> {
        self.append(item)
    }
}

/// Builds a native menu from a spec. Must run on the main thread.
fn build_menu(spec: &MenuSpec) -> Result<muda::Menu, PlatformError> {
    let plan = plan_menu(spec)?;
    let menu = muda::Menu::new();
    materialize(&menu, &plan)?;
    Ok(menu)
}

/// Appends every planned entry to a native menu or submenu, recursively.
fn materialize(
    target: &impl MaterializeTarget,
    plan: &[PlannedEntry],
) -> Result<(), PlatformError> {
    for entry in plan {
        let result = match entry {
            PlannedEntry::Item {
                id,
                label,
                enabled,
                checked,
                accelerator,
            } => {
                if *checked {
                    // The core contract has no separate "checkable" flag, so a
                    // checked item becomes a check menu item.
                    target.append_item(&muda::CheckMenuItem::with_id(
                        id.clone(),
                        label,
                        *enabled,
                        true,
                        *accelerator,
                    ))
                } else {
                    target.append_item(&muda::MenuItem::with_id(
                        id.clone(),
                        label,
                        *enabled,
                        *accelerator,
                    ))
                }
            }
            PlannedEntry::Separator => target.append_item(&muda::PredefinedMenuItem::separator()),
            PlannedEntry::Submenu { id, label, items } => {
                let submenu = muda::Submenu::with_id(id.clone(), label, true);
                materialize(&submenu, items)?;
                target.append_item(&submenu)
            }
        };
        result.map_err(|error| PlatformError::Menu(format!("menu entry {entry:?}: {error}")))?;
    }
    Ok(())
}

/// Returns the HWND of a winit window.
#[cfg(target_os = "windows")]
fn hwnd_of(window: &winit::window::Window) -> Result<isize, PlatformError> {
    use raw_window_handle::HasWindowHandle as _;

    let handle = window
        .window_handle()
        .map_err(|error| PlatformError::Window(format!("window handle unavailable: {error}")))?;
    match handle.as_raw() {
        raw_window_handle::RawWindowHandle::Win32(win32) => Ok(win32.hwnd.get()),
        other => Err(PlatformError::Window(format!(
            "expected a Win32 window handle, got {other:?}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, label: &str, checked: bool, shortcut: Option<&str>) -> MenuEntry {
        MenuEntry::Item {
            id: String::from(id),
            label: String::from(label),
            enabled: true,
            checked,
            shortcut: shortcut.map(String::from),
        }
    }

    fn spec(entries: Vec<MenuEntry>) -> MenuSpec {
        MenuSpec { items: entries }
    }

    #[test]
    fn empty_menu_plans_to_no_entries() {
        assert_eq!(plan_menu(&MenuSpec::default()).unwrap(), vec![]);
    }

    #[test]
    fn plan_translates_item_fields() {
        let plan = plan_menu(&spec(vec![item(
            "quit",
            "Quit",
            false,
            Some("CmdOrCtrl+Q"),
        )]))
        .unwrap();
        match &plan[..] {
            [
                PlannedEntry::Item {
                    id,
                    label,
                    enabled,
                    checked,
                    accelerator,
                },
            ] => {
                assert_eq!(id, "quit");
                assert_eq!(label, "Quit");
                assert!(enabled);
                assert!(!checked);
                assert!(accelerator.is_some());
            }
            other => panic!("expected one item, got {other:?}"),
        }
    }

    #[test]
    fn plan_keeps_checked_flag_for_check_items() {
        // The core contract has no separate "checkable" flag: checked=true is
        // the signal that materialization turns into a CheckMenuItem.
        let plan = plan_menu(&spec(vec![item("toggle", "Toggle", true, None)])).unwrap();
        match &plan[..] {
            [
                PlannedEntry::Item {
                    checked,
                    accelerator,
                    ..
                },
            ] => {
                assert!(checked);
                assert!(accelerator.is_none());
            }
            other => panic!("expected one item, got {other:?}"),
        }
    }

    #[test]
    fn plan_translates_separators_and_nested_submenus() {
        let plan = plan_menu(&spec(vec![
            MenuEntry::Submenu {
                label: String::from("File"),
                items: vec![
                    item("open", "Open", false, None),
                    MenuEntry::Separator,
                    MenuEntry::Submenu {
                        label: String::from("Recent"),
                        items: vec![item("recent", "Recent", false, None)],
                    },
                ],
            },
            MenuEntry::Separator,
        ]))
        .unwrap();
        match &plan[..] {
            [
                PlannedEntry::Submenu { id, label, items },
                PlannedEntry::Separator,
            ] => {
                assert_eq!(id, "submenu:0");
                assert_eq!(label, "File");
                match &items[..] {
                    [
                        PlannedEntry::Item { id, .. },
                        PlannedEntry::Separator,
                        PlannedEntry::Submenu {
                            id: sub_id,
                            items: sub_items,
                            ..
                        },
                    ] => {
                        assert_eq!(id, "open");
                        assert_eq!(sub_id, "submenu:0.2");
                        assert_eq!(sub_items.len(), 1);
                    }
                    other => panic!("unexpected submenu entries: {other:?}"),
                }
            }
            other => panic!("expected submenu and separator, got {other:?}"),
        }
    }

    #[test]
    fn plan_is_deterministic_for_stable_ids() {
        let menu = spec(vec![MenuEntry::Submenu {
            label: String::from("File"),
            items: vec![item("quit", "Quit", false, None)],
        }]);
        assert_eq!(plan_menu(&menu).unwrap(), plan_menu(&menu).unwrap());
    }

    #[test]
    fn plan_rejects_empty_item_id() {
        let error = plan_menu(&spec(vec![item("", "Quit", false, None)])).unwrap_err();
        assert!(matches!(error, PlatformError::Menu(_)));
        assert!(error.to_string().contains("must not be empty"));
    }

    #[test]
    fn plan_rejects_duplicate_item_ids_across_nesting() {
        let menu = spec(vec![
            item("quit", "Quit", false, None),
            MenuEntry::Submenu {
                label: String::from("File"),
                items: vec![item("quit", "Quit again", false, None)],
            },
        ]);
        let error = plan_menu(&menu).unwrap_err();
        assert!(error.to_string().contains("duplicate menu item id"));
        assert!(error.to_string().contains("quit"));
    }

    #[test]
    fn plan_rejects_invalid_shortcuts() {
        // "Ctrl++" only parses as a logical key accelerator, not as the
        // physical accelerator muda menu items are built with.
        for shortcut in ["", "Ctrl+Shift+C+A", "NotAKey", "Ctrl+", "Ctrl++"] {
            let menu = spec(vec![item("quit", "Quit", false, Some(shortcut))]);
            let error = plan_menu(&menu).unwrap_err();
            assert!(
                error.to_string().contains("invalid menu shortcut"),
                "shortcut {shortcut:?} unexpectedly accepted: {error}"
            );
        }
    }

    #[test]
    fn shortcut_menu_form_matches_muda_accelerator() {
        use rui_core::shortcut::{Shortcut, TextPlatform};

        for text in [
            "CmdOrCtrl+Q",
            "Alt+T",
            "Shift+F5",
            "Escape",
            "CmdOrCtrl+Shift+K",
            "Ctrl+Shift+/",
            "CmdOrCtrl+=",
            "CmdOrCtrl+Minus",
        ] {
            let shortcut = Shortcut::parse(text).unwrap();
            let via_shortcut = plan_menu(&spec(vec![item(
                "action",
                "Action",
                false,
                Some(&shortcut.menu_shortcut()),
            )]))
            .unwrap();
            let via_menu =
                plan_menu(&spec(vec![item("action", "Action", false, Some(text))])).unwrap();
            match (via_shortcut.as_slice(), via_menu.as_slice()) {
                (
                    [
                        PlannedEntry::Item {
                            accelerator: left, ..
                        },
                    ],
                    [
                        PlannedEntry::Item {
                            accelerator: right, ..
                        },
                    ],
                ) => assert_eq!(left, right, "shortcut {text:?} disagrees with menu"),
                _ => panic!("expected one item for {text:?}"),
            }
        }

        let mac = Shortcut::parse_for("CmdOrCtrl+Shift+K", TextPlatform::MacOs).unwrap();
        let via_shortcut = plan_menu(&spec(vec![item(
            "action",
            "Action",
            false,
            Some(&mac.menu_shortcut()),
        )]))
        .unwrap();
        let via_menu = plan_menu(&spec(vec![item(
            "action",
            "Action",
            false,
            Some("Command+Shift+K"),
        )]))
        .unwrap();
        match (via_shortcut.as_slice(), via_menu.as_slice()) {
            (
                [
                    PlannedEntry::Item {
                        accelerator: left, ..
                    },
                ],
                [
                    PlannedEntry::Item {
                        accelerator: right, ..
                    },
                ],
            ) => assert_eq!(left, right, "macOS Cmd form disagrees with menu"),
            _ => panic!("expected one item"),
        }
    }

    #[test]
    fn plan_accepts_common_shortcuts() {
        for shortcut in [
            "CmdOrCtrl+Q",
            "Shift+Alt+KeyX",
            "F12",
            "CmdOrCtrl+Shift+P",
            "CmdOrCtrl+=",
            "CmdOrCtrl+Minus",
            "NumpadPlus",
        ] {
            let menu = spec(vec![item("quit", "Quit", false, Some(shortcut))]);
            assert!(
                plan_menu(&menu).is_ok(),
                "shortcut {shortcut:?} rejected: {:?}",
                plan_menu(&menu).unwrap_err()
            );
        }
        // The menu parser has no name for the main-keyboard plus key; only
        // the numeric keypad plus is named (NumpadPlus/NumpadAdd).
        for shortcut in ["CmdOrCtrl+Plus", "Ctrl++", "CmdOrCtrl+-Plus"] {
            let menu = spec(vec![item("quit", "Quit", false, Some(shortcut))]);
            assert!(
                plan_menu(&menu).is_err(),
                "shortcut {shortcut:?} unexpectedly accepted"
            );
        }
    }

    fn tray(width: u32, height: u32, rgba_len: usize) -> TraySpec {
        TraySpec::new("status", width, height, vec![0; rgba_len])
    }

    #[test]
    fn tray_validation_accepts_matching_rgba() {
        assert!(validate_tray_spec(&tray(1, 1, 4)).is_ok());
        assert!(validate_tray_spec(&tray(2, 3, 24)).is_ok());
    }

    #[test]
    fn tray_validation_rejects_zero_dimensions() {
        for spec in [tray(0, 1, 0), tray(1, 0, 0), tray(0, 0, 0)] {
            let error = validate_tray_spec(&spec).unwrap_err();
            assert!(
                error.to_string().contains("dimensions must be positive"),
                "unexpected error: {error}"
            );
        }
    }

    #[test]
    fn tray_validation_rejects_rgba_length_mismatch() {
        // Too short, too long, and not a multiple of four bytes per pixel.
        for rgba_len in [0, 3, 5, 8] {
            let error = validate_tray_spec(&tray(1, 1, rgba_len)).unwrap_err();
            assert!(
                error.to_string().contains("RGBA bytes"),
                "length {rgba_len} unexpectedly accepted: {error}"
            );
        }
    }

    #[test]
    fn tray_validation_checks_the_context_menu() {
        let mut tray_spec = tray(1, 1, 4);
        tray_spec.menu = spec(vec![
            item("quit", "Quit", false, None),
            item("quit", "Quit again", false, None),
        ]);
        let error = validate_tray_spec(&tray_spec).unwrap_err();
        assert!(error.to_string().contains("duplicate menu item id"));
    }

    // muda's GTK-less backend keeps item state without a display or a main
    // thread, so only there can materialization be tested directly. On macOS
    // muda panics when menus are created off the main thread.
    #[cfg(any(
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    ))]
    #[test]
    fn materializes_plan_into_muda_menu() {
        let menu = build_menu(&spec(vec![
            item("quit", "Quit", false, Some("CmdOrCtrl+Q")),
            item("toggle", "Toggle", true, None),
            MenuEntry::Separator,
            MenuEntry::Submenu {
                label: String::from("File"),
                items: vec![item("open", "Open", false, None)],
            },
        ]))
        .unwrap();
        let items = menu.items();
        assert_eq!(items.len(), 4);
        match &items[0] {
            muda::MenuItemKind::MenuItem(item) => {
                assert_eq!(item.id(), "quit");
                assert_eq!(item.text(), "Quit");
                assert!(item.is_enabled());
            }
            _ => panic!("expected a menu item"),
        }
        match &items[1] {
            muda::MenuItemKind::Check(item) => {
                assert_eq!(item.id(), "toggle");
                assert!(item.is_checked());
            }
            _ => panic!("expected a check menu item"),
        }
        assert!(matches!(items[2], muda::MenuItemKind::Predefined(_)));
        match &items[3] {
            muda::MenuItemKind::Submenu(submenu) => {
                assert_eq!(submenu.id().as_ref(), "submenu:3");
                assert_eq!(submenu.text(), "File");
                assert_eq!(submenu.items().len(), 1);
            }
            _ => panic!("expected a submenu"),
        }
    }

    #[cfg(any(
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    ))]
    #[test]
    fn app_menu_is_unsupported_on_linux() {
        let mut menus = NativeMenus::new();
        assert!(menus.set_menu(None, false).is_ok());
        let error = menus
            .set_menu(Some(spec(vec![item("quit", "Quit", false, None)])), false)
            .unwrap_err();
        assert!(matches!(error, PlatformError::Unsupported(_)));
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[test]
    fn set_menu_validates_early_and_defers_until_the_loop_runs() {
        let mut menus = NativeMenus::new();
        // An invalid spec fails before anything is deferred.
        let error = menus
            .set_menu(Some(spec(vec![item("", "Quit", false, None)])), false)
            .unwrap_err();
        assert!(error.to_string().contains("must not be empty"));
        assert!(menus.pending_menu.is_none());

        // A valid spec is stored without creating native objects. Deferral is
        // what keeps this testable: muda panics when menus are created off
        // the main thread on macOS.
        menus
            .set_menu(Some(spec(vec![item("quit", "Quit", false, None)])), false)
            .unwrap();
        assert!(menus.pending_menu.is_some());
        assert!(menus.menu.is_none());

        // Removing the menu again clears the deferred spec.
        menus.set_menu(None, false).unwrap();
        assert!(menus.pending_menu.is_none());
    }

    #[test]
    fn set_tray_validates_early_and_defers_until_the_loop_runs() {
        let mut menus = NativeMenus::new();
        let error = menus.set_tray(Some(tray(0, 1, 0)), false).unwrap_err();
        assert!(error.to_string().contains("dimensions must be positive"));
        assert!(menus.pending_tray.is_none());

        menus.set_tray(Some(tray(1, 1, 4)), false).unwrap();
        assert!(menus.pending_tray.is_some());
        assert!(menus.tray.is_none());

        menus.set_tray(None, false).unwrap();
        assert!(menus.pending_tray.is_none());
    }
}
