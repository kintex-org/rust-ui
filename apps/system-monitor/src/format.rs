//! Numbers as the interface writes them.

use std::time::Duration;

/// Bytes in binary units with a stable number of digits, as `1.24 GB`.
pub(crate) fn bytes(value: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if value < 1024 {
        return format!("{value} B");
    }
    let mut amount = value as f64 / 1024.0;
    let mut unit = 0;
    while amount >= 1023.95 && unit + 1 < UNITS.len() {
        amount /= 1024.0;
        unit += 1;
    }
    match unit {
        0 => format!("{amount:.0} KB"),
        1 => format!("{amount:.1} MB"),
        _ if amount < 10.0 => format!("{amount:.2} {}", UNITS[unit]),
        _ => format!("{amount:.1} {}", UNITS[unit]),
    }
}

/// Like [`bytes`], without the zeros of a round size: `32 GB`.
pub(crate) fn size(value: u64) -> String {
    bytes(value).replace(".00 ", " ").replace(".0 ", " ")
}

/// A processor share with one decimal, `–` while it is not known yet.
pub(crate) fn share(value: Option<f32>) -> String {
    value.map_or_else(|| String::from("–"), |value| format!("{value:.1}"))
}

/// Processor time: `1:07.25` below an hour, `2:03:04` from there on.
pub(crate) fn cpu_time(time: Duration) -> String {
    let seconds = time.as_secs();
    if seconds < 3600 {
        format!(
            "{}:{:02}.{:02}",
            seconds / 60,
            seconds % 60,
            time.subsec_millis() / 10
        )
    } else {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    }
}

/// A length of time in its two largest units, as `3 d 4 h`.
pub(crate) fn span(seconds: u64) -> String {
    let (days, hours) = (seconds / 86_400, seconds / 3600 % 24);
    let (minutes, rest) = (seconds / 60 % 60, seconds % 60);
    match (days, hours, minutes) {
        (0, 0, 0) => format!("{rest} s"),
        (0, 0, _) if rest == 0 => format!("{minutes} min"),
        (0, 0, _) => format!("{minutes} min {rest} s"),
        (0, _, 0) => format!("{hours} h"),
        (0, _, _) => format!("{hours} h {minutes} min"),
        (_, 0, _) => format!("{days} d"),
        _ => format!("{days} d {hours} h"),
    }
}

/// How long before the newest sample a point was taken.
pub(crate) fn ago(age: Duration) -> String {
    let seconds = age.as_secs_f64().round() as u64;
    if seconds == 0 {
        String::from("now")
    } else {
        format!("{} ago", span(seconds))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_change_unit_and_precision() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(1023), "1023 B");
        assert_eq!(bytes(48 * 1024), "48 KB");
        assert_eq!(bytes(1024 * 1024 - 1), "1.0 MB");
        assert_eq!(bytes(345 * 1024 * 1024 + 600 * 1024), "345.6 MB");
        assert_eq!(bytes(1_331_439_862), "1.24 GB");
        assert_eq!(bytes(32 * 1024 * 1024 * 1024), "32.0 GB");
        assert_eq!(size(32 * 1024 * 1024 * 1024), "32 GB");
        assert_eq!(size(8 * 1024 * 1024 * 1024), "8 GB");
        assert_eq!(size(1_331_439_862), "1.24 GB");
    }

    #[test]
    fn times_read_like_top_and_spans_keep_two_units() {
        assert_eq!(cpu_time(Duration::from_millis(67_250)), "1:07.25");
        assert_eq!(cpu_time(Duration::from_secs(7384)), "2:03:04");
        assert_eq!(span(42), "42 s");
        assert_eq!(span(185), "3 min 5 s");
        assert_eq!(span(300), "5 min");
        assert_eq!(span(7_500), "2 h 5 min");
        assert_eq!(span(273_600), "3 d 4 h");
        assert_eq!(ago(Duration::ZERO), "now");
        assert_eq!(ago(Duration::from_millis(12_400)), "12 s ago");
        assert_eq!(share(None), "–");
        assert_eq!(share(Some(150.04)), "150.0");
    }
}
