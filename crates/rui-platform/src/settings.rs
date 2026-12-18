//! Operating-system appearance, motion, and text-scale preferences.

#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "linux")]
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
#[cfg(target_os = "linux")]
use std::sync::{Arc, Mutex, MutexGuard};
#[cfg(target_os = "linux")]
use std::time::Duration;

#[cfg(target_os = "linux")]
use rui_core::traits::PlatformError;
use rui_core::traits::SystemSettings;
#[cfg(target_os = "linux")]
use winit::event_loop::EventLoopProxy;

#[cfg(target_os = "linux")]
use crate::UserEvent;

#[cfg(target_os = "linux")]
const STOP_TIMEOUT: Duration = Duration::from_secs(2);

/// Native settings reader. Linux receives snapshots from a portal worker.
pub(crate) struct SystemSettingsProvider {
    #[cfg(target_os = "linux")]
    shared: Arc<LinuxShared>,
    #[cfg(target_os = "linux")]
    worker: Option<std::thread::JoinHandle<()>>,
    #[cfg(target_os = "linux")]
    worker_done: Option<Receiver<()>>,
}

#[cfg(target_os = "linux")]
struct LinuxShared {
    last: Mutex<SystemSettings>,
    connection: Mutex<Option<zbus::blocking::Connection>>,
    stop: AtomicBool,
}

#[cfg(target_os = "linux")]
impl LinuxShared {
    fn new() -> Self {
        Self {
            last: Mutex::new(SystemSettings::default()),
            connection: Mutex::new(None),
            stop: AtomicBool::new(false),
        }
    }

    fn snapshot(&self) -> SystemSettings {
        *lock(&self.last)
    }

    fn store(&self, settings: SystemSettings) {
        *lock(&self.last) = settings;
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
}

#[cfg(target_os = "linux")]
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

impl SystemSettingsProvider {
    pub(crate) fn new() -> Self {
        Self {
            #[cfg(target_os = "linux")]
            shared: Arc::new(LinuxShared::new()),
            #[cfg(target_os = "linux")]
            worker: None,
            #[cfg(target_os = "linux")]
            worker_done: None,
        }
    }

    /// Reads currently exposed values; unavailable values keep their defaults.
    #[cfg(not(target_os = "linux"))]
    pub(crate) fn read(&mut self) -> SystemSettings {
        sanitize(platform::read(self))
    }

    /// Returns the latest complete snapshot received from the Linux worker.
    #[cfg(target_os = "linux")]
    pub(crate) fn read(&self) -> SystemSettings {
        self.shared.snapshot()
    }

    /// Starts the Linux portal worker without waiting for D-Bus on the UI thread.
    #[cfg(target_os = "linux")]
    pub(crate) fn start(&mut self, proxy: EventLoopProxy<UserEvent>) {
        if self.worker.is_some() {
            return;
        }
        self.shared.stop.store(false, Ordering::Release);
        let shared = Arc::clone(&self.shared);
        let (done_tx, done_rx) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name(String::from("rui-settings"))
            .spawn(move || {
                platform::run(proxy, shared);
                let _ = done_tx.send(());
            });
        if let Ok(worker) = worker {
            self.worker = Some(worker);
            self.worker_done = Some(done_rx);
        }
    }

    /// Stops the Linux worker with a bounded wait on the UI thread.
    #[cfg(target_os = "linux")]
    pub(crate) fn stop(&mut self) -> Result<(), PlatformError> {
        self.stop_with_timeout(STOP_TIMEOUT)
    }

    #[cfg(target_os = "linux")]
    fn stop_with_timeout(&mut self, timeout: Duration) -> Result<(), PlatformError> {
        self.shared.stop.store(true, Ordering::Release);
        let connection = lock(&self.shared.connection).take();
        if let Some(connection) = connection {
            // Closing a blocking zbus connection can itself wait for D-Bus.
            // Keep that wait off the UI thread as well.
            let _ = std::thread::Builder::new()
                .name(String::from("rui-settings-stop"))
                .spawn(move || {
                    let _ = connection.close();
                });
        }

        let Some(worker) = self.worker.take() else {
            self.worker_done = None;
            return Ok(());
        };
        let Some(done) = self.worker_done.take() else {
            return Err(PlatformError::Other(String::from(
                "settings worker completion signal is missing",
            )));
        };
        match done.recv_timeout(timeout) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => {
                let _ = worker.join();
                Ok(())
            }
            Err(RecvTimeoutError::Timeout) => Err(PlatformError::Other(format!(
                "settings worker did not stop within {timeout:?}"
            ))),
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
impl SystemSettingsProvider {
    pub(crate) fn store_snapshot(&self, settings: SystemSettings) {
        self.shared.store(settings);
    }
}

#[cfg(target_os = "linux")]
impl Drop for SystemSettingsProvider {
    fn drop(&mut self) {
        if let Err(error) = self.stop() {
            eprintln!("rust-ui: failed to stop settings worker: {error}");
        }
    }
}

fn sanitize(settings: SystemSettings) -> SystemSettings {
    SystemSettings {
        font_scale: if settings.font_scale.is_finite() && settings.font_scale > 0.0 {
            settings.font_scale
        } else {
            1.0
        },
        ..settings
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSString, NSUserDefaults};
    use rui_core::traits::SystemSettings;

    use super::SystemSettingsProvider;

    pub(super) fn read(_provider: &mut SystemSettingsProvider) -> SystemSettings {
        let defaults = NSUserDefaults::standardUserDefaults();
        let dark_mode = defaults
            .stringForKey(&NSString::from_str("AppleInterfaceStyle"))
            .is_some_and(|style| style.to_string() == "Dark");
        let reduced_motion =
            NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        let font_scale = defaults.doubleForKey(&NSString::from_str("AppleTextSizeMultiplier"));
        SystemSettings {
            dark_mode,
            reduced_motion,
            font_scale: if font_scale > 0.0 {
                font_scale as f32
            } else {
                1.0
            },
        }
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use rui_core::traits::SystemSettings;
    use windows::UI::ViewManagement::{UIColorType, UISettings};

    use super::SystemSettingsProvider;

    pub(super) fn read(_provider: &mut SystemSettingsProvider) -> SystemSettings {
        let Ok(settings) = UISettings::new() else {
            return SystemSettings::default();
        };
        let dark_mode = settings
            .GetColorValue(UIColorType::Background)
            .is_ok_and(|color| {
                let luminance = 0.2126 * f32::from(color.R)
                    + 0.7152 * f32::from(color.G)
                    + 0.0722 * f32::from(color.B);
                luminance < 128.0
            });
        let reduced_motion = settings.AnimationsEnabled().is_ok_and(|enabled| !enabled);
        let font_scale = settings
            .TextScaleFactor()
            .ok()
            .filter(|scale| scale.is_finite() && *scale > 0.0)
            .map_or(1.0, |scale| scale as f32);
        SystemSettings {
            dark_mode,
            reduced_motion,
            font_scale,
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use std::sync::Arc;

    use rui_core::traits::SystemSettings;
    use winit::event_loop::EventLoopProxy;
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::{OwnedValue, Value};

    use super::{LinuxShared, lock, sanitize};
    use crate::UserEvent;

    const DESTINATION: &str = "org.freedesktop.portal.Desktop";
    const PATH: &str = "/org/freedesktop/portal/desktop";
    const INTERFACE: &str = "org.freedesktop.portal.Settings";
    const KEYS: [(&str, &str); 3] = [
        ("org.freedesktop.appearance", "color-scheme"),
        ("org.gnome.desktop.interface", "text-scaling-factor"),
        ("org.gnome.desktop.interface", "enable-animations"),
    ];

    pub(super) fn run(events: EventLoopProxy<UserEvent>, shared: Arc<LinuxShared>) {
        let Ok(connection) = Connection::session() else {
            return;
        };
        if shared.stopped() {
            return;
        }
        *lock(&shared.connection) = Some(connection.clone());
        if shared.stopped() {
            lock(&shared.connection).take();
            let _ = connection.close();
            return;
        }
        run_connected(&events, &shared, &connection);
        lock(&shared.connection).take();
    }

    fn run_connected(
        events: &EventLoopProxy<UserEvent>,
        shared: &LinuxShared,
        connection: &Connection,
    ) {
        let Ok(portal) = Proxy::new(connection, DESTINATION, PATH, INTERFACE) else {
            return;
        };
        let signals = portal.receive_signal("SettingChanged").ok();
        let initial = read_all(&portal, shared.snapshot());
        if shared.stopped() {
            return;
        }
        shared.store(initial);
        if events.send_event(UserEvent::Settings(initial)).is_err() {
            return;
        }
        let Some(signals) = signals else {
            return;
        };
        for message in signals {
            if shared.stopped() {
                break;
            }
            let Ok((namespace, key, value)) =
                message.body().deserialize::<(String, String, OwnedValue)>()
            else {
                continue;
            };
            let current = shared.snapshot();
            let next = apply_change(current, &namespace, &key, value);
            if next == current {
                continue;
            }
            shared.store(next);
            if events.send_event(UserEvent::Settings(next)).is_err() {
                break;
            }
        }
    }

    fn read_all(proxy: &Proxy<'_>, current: SystemSettings) -> SystemSettings {
        read_with(current, |namespace, key| read_value(proxy, namespace, key))
    }

    fn read_with(
        mut current: SystemSettings,
        mut read: impl FnMut(&str, &str) -> Option<OwnedValue>,
    ) -> SystemSettings {
        for (namespace, key) in KEYS {
            if let Some(value) = read(namespace, key) {
                current = apply_change(current, namespace, key, value);
            }
        }
        current
    }

    fn apply_change(
        mut settings: SystemSettings,
        namespace: &str,
        key: &str,
        value: OwnedValue,
    ) -> SystemSettings {
        match (namespace, key) {
            ("org.freedesktop.appearance", "color-scheme") => match value_u32(value) {
                Some(0 | 2) => settings.dark_mode = false,
                Some(1) => settings.dark_mode = true,
                _ => {}
            },
            ("org.gnome.desktop.interface", "text-scaling-factor") => {
                if let Some(scale) = value_f64(value)
                    .map(|scale| scale as f32)
                    .filter(|scale| scale.is_finite() && *scale > 0.0)
                {
                    settings.font_scale = scale;
                }
            }
            ("org.gnome.desktop.interface", "enable-animations") => {
                if let Some(enabled) = value_bool(value) {
                    settings.reduced_motion = !enabled;
                }
            }
            _ => {}
        }
        sanitize(settings)
    }

    fn read_value(proxy: &Proxy<'_>, namespace: &str, key: &str) -> Option<OwnedValue> {
        proxy
            .call::<_, _, (OwnedValue,)>("Read", &(namespace, key))
            .ok()
            .map(|value| value.0)
    }

    fn value_u32(value: OwnedValue) -> Option<u32> {
        nested_u32(Value::from(value))
    }

    fn nested_u32(value: Value<'_>) -> Option<u32> {
        match value {
            Value::U32(value) => Some(value),
            Value::Value(value) => nested_u32(*value),
            _ => None,
        }
    }

    fn value_f64(value: OwnedValue) -> Option<f64> {
        nested_f64(Value::from(value))
    }

    fn nested_f64(value: Value<'_>) -> Option<f64> {
        match value {
            Value::F64(value) => Some(value),
            Value::Value(value) => nested_f64(*value),
            _ => None,
        }
    }

    fn value_bool(value: OwnedValue) -> Option<bool> {
        nested_bool(Value::from(value))
    }

    fn nested_bool(value: Value<'_>) -> Option<bool> {
        match value {
            Value::Bool(value) => Some(value),
            Value::Value(value) => nested_bool(*value),
            _ => None,
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn nested_portal_variants_are_unwrapped() {
            let value = Value::Value(Box::new(Value::U32(1)));
            assert_eq!(nested_u32(value), Some(1));
            let value = Value::Value(Box::new(Value::F64(1.25)));
            assert_eq!(nested_f64(value), Some(1.25));
            let value = Value::Value(Box::new(Value::Bool(false)));
            assert_eq!(nested_bool(value), Some(false));
        }

        #[test]
        fn failed_reads_keep_last_known_values() {
            let current = SystemSettings {
                dark_mode: true,
                reduced_motion: true,
                font_scale: 1.5,
            };
            assert_eq!(read_with(current, |_, _| None), current);
        }

        #[test]
        fn invalid_changes_keep_the_previous_field() {
            let current = SystemSettings {
                dark_mode: true,
                reduced_motion: true,
                font_scale: 1.5,
            };
            let wrong_type = OwnedValue::try_from(Value::Str("dark".into())).expect("string value");
            assert_eq!(
                apply_change(
                    current,
                    "org.freedesktop.appearance",
                    "color-scheme",
                    wrong_type,
                ),
                current
            );
            assert_eq!(
                apply_change(
                    current,
                    "org.freedesktop.appearance",
                    "color-scheme",
                    OwnedValue::from(7_u32),
                ),
                current
            );
            for invalid in [f64::NAN, 1e300, 1e-300, -1.0, 0.0] {
                assert_eq!(
                    apply_change(
                        current,
                        "org.gnome.desktop.interface",
                        "text-scaling-factor",
                        OwnedValue::from(invalid),
                    ),
                    current,
                    "scale {invalid} replaced the last known value"
                );
            }
        }

        #[test]
        fn valid_signal_changes_only_the_addressed_field() {
            let current = SystemSettings {
                dark_mode: false,
                reduced_motion: false,
                font_scale: 1.0,
            };
            let changed = apply_change(
                current,
                "org.freedesktop.appearance",
                "color-scheme",
                OwnedValue::from(1_u32),
            );
            assert_eq!(
                changed,
                SystemSettings {
                    dark_mode: true,
                    ..current
                }
            );
            assert_eq!(
                apply_change(
                    changed,
                    "org.freedesktop.appearance",
                    "color-scheme",
                    OwnedValue::from(2_u32),
                ),
                current
            );
            assert_eq!(
                apply_change(
                    changed,
                    "org.example.unknown",
                    "color-scheme",
                    OwnedValue::from(1_u32),
                ),
                changed
            );
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod platform {
    use rui_core::traits::SystemSettings;

    use super::SystemSettingsProvider;

    pub(super) fn read(_provider: &mut SystemSettingsProvider) -> SystemSettings {
        SystemSettings::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn stop_times_out_instead_of_joining_a_stuck_worker() {
        let (release_tx, release_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let _ = release_rx.recv();
            let _ = done_tx.send(());
        });
        let mut provider = SystemSettingsProvider {
            shared: Arc::new(LinuxShared::new()),
            worker: Some(worker),
            worker_done: Some(done_rx),
        };

        let error = provider
            .stop_with_timeout(Duration::from_millis(1))
            .expect_err("a stuck worker must time out");
        assert!(matches!(
            error,
            PlatformError::Other(message) if message.contains("did not stop")
        ));
        release_tx.send(()).expect("release detached test worker");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn stop_joins_a_worker_after_its_completion_signal() {
        let (done_tx, done_rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let _ = done_tx.send(());
        });
        let mut provider = SystemSettingsProvider {
            shared: Arc::new(LinuxShared::new()),
            worker: Some(worker),
            worker_done: Some(done_rx),
        };

        provider
            .stop_with_timeout(Duration::from_secs(1))
            .expect("completed worker stops cleanly");
        assert!(provider.worker.is_none());
        assert!(provider.worker_done.is_none());
    }

    #[test]
    fn invalid_font_scale_falls_back_to_one() {
        assert_eq!(
            sanitize(SystemSettings {
                font_scale: f32::NAN,
                ..SystemSettings::default()
            })
            .font_scale,
            1.0
        );
        assert_eq!(
            sanitize(SystemSettings {
                font_scale: -2.0,
                ..SystemSettings::default()
            })
            .font_scale,
            1.0
        );
        assert_eq!(
            sanitize(SystemSettings {
                font_scale: 1.5,
                ..SystemSettings::default()
            })
            .font_scale,
            1.5
        );
    }
}
