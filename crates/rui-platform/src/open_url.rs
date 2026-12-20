//! Opening validated external URLs with the native browser launcher.

use rui_core::traits::{PlatformError, UrlError, validate_open_url};

/// Validates `url` and hands it to the platform browser launcher.
pub(crate) fn open(url: &str) -> Result<(), PlatformError> {
    validate_open_url(url).map_err(PlatformError::Url)?;
    // The scheme check already prevents leading '-', but reject option-like
    // values before starting any helper process.
    if url.starts_with('-') {
        return Err(PlatformError::Url(UrlError::InvalidUrl(String::from(
            "URL must not start with '-'",
        ))));
    }
    platform::open(url)
}

#[cfg(target_os = "macos")]
mod platform {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSString, NSURL};
    use rui_core::traits::{PlatformError, UrlError};

    pub(super) fn open(url: &str) -> Result<(), PlatformError> {
        let string = NSString::from_str(url);
        let url = NSURL::URLWithString(&string).ok_or_else(|| {
            PlatformError::Url(UrlError::Launch(String::from(
                "the system could not parse the URL",
            )))
        })?;
        if NSWorkspace::sharedWorkspace().openURL(&url) {
            Ok(())
        } else {
            Err(PlatformError::Url(UrlError::Launch(String::from(
                "the default browser refused to open the URL",
            ))))
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use std::process::{Command, Stdio};

    use rui_core::traits::{PlatformError, UrlError};

    pub(super) fn open(url: &str) -> Result<(), PlatformError> {
        let mut child = Command::new("xdg-open")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| {
                PlatformError::Url(UrlError::Launch(format!(
                    "could not start xdg-open: {error}"
                )))
            })?;
        // Reap the helper off the UI thread; xdg-open exits after handing the
        // URL to the desktop browser.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use rui_core::traits::PlatformError;

    pub(super) fn open(url: &str) -> Result<(), PlatformError> {
        crate::native::shell_open_url(url)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod platform {
    use rui_core::traits::{PlatformError, UrlError};

    pub(super) fn open(_url: &str) -> Result<(), PlatformError> {
        Err(PlatformError::Url(UrlError::Launch(String::from(
            "opening URLs is not supported on this platform",
        ))))
    }
}
