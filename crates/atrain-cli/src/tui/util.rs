//! Small helpers for the TUI.

/// Current time as `HH:MM` local (footer clock; no chrono dependency).
pub fn now_hhmm() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // UTC is fine for a local clock hint; avoids a tz database.
    let h = (secs / 3600) % 24;
    let m = (secs / 60) % 60;
    format!("{h:02}:{m:02}")
}

/// Truncate `s` to `width` columns, appending an ellipsis when cut.
/// First seven characters of a content hash (short display form).
pub fn hash7(hash: &str) -> String {
    hash.chars().take(7).collect()
}

pub fn truncate(s: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if s.chars().count() <= width {
        return s.to_string();
    }
    if width <= 1 {
        return "…".chars().take(width).collect();
    }
    let cut: String = s.chars().take(width - 1).collect();
    format!("{cut}…")
}

/// Column (cell) offset of the byte offset `byte` within `text`.
///
/// Ratatui advances one cell per char while `str::find` returns byte
/// offsets — and `·` is two bytes but one cell — so a hit-test that adds
/// a byte offset to a screen coordinate lands right of the label it is
/// looking for (for `Esc close` that is seven cells past the word).
pub fn column_at(text: &str, byte: usize) -> usize {
    text.get(..byte)
        .map(|prefix| prefix.chars().count())
        .unwrap_or(0)
}

/// Format epoch milliseconds as `YYYY-MM-DD HH:MM` (UTC, civil-date math
/// without a date crate).
pub fn fmt_ts(ms: i64) -> String {
    if ms <= 0 {
        return "-".into();
    }
    let days = ms / 86_400_000;
    let rem = ms % 86_400_000;
    let (h, mi) = (rem / 3_600_000, (rem % 3_600_000) / 60_000);
    // Howard Hinnant's civil_from_days algorithm.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}")
}

/// Human-readable byte count (KiB/MiB/GiB, one decimal).
pub fn human_bytes(n: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    if n < 1024 {
        return format!("{n} B");
    }
    let mut v = n as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    format!("{v:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_respects_width() {
        assert_eq!(truncate("hello", 10), "hello");
        assert_eq!(truncate("hello", 5), "hello");
        assert_eq!(truncate("hello", 4), "hel…");
        assert_eq!(truncate("héllo", 4).chars().count(), 4);
        assert_eq!(truncate("abc", 0), "");
        assert_eq!(truncate("abc", 1), "…");
    }

    #[test]
    fn column_at_counts_cells_not_bytes() {
        // `·` is two bytes but one cell: the byte offset of `close` is 10,
        // its column is 8.
        let head = "a · b · close";
        let byte = head.find("close").unwrap();
        assert_eq!(byte, 10);
        assert_eq!(column_at(head, byte), 8);
        assert_eq!(column_at("plain", 3), 3);
        // Not a char boundary: no panic, no bogus column.
        assert_eq!(column_at("héllo", 2), 0);
    }

    #[test]
    fn civil_dates() {
        // 2026-11-01 00:00:00 UTC = 1793318400 s
        assert_eq!(fmt_ts(1_793_491_200_000), "2026-11-01 00:00");
        assert_eq!(
            fmt_ts(1_793_491_200_000 + 3_600_000 + 60_000),
            "2026-11-01 01:01"
        );
        assert_eq!(fmt_ts(0), "-");
        assert_eq!(fmt_ts(-5), "-");
        // leap year: 2024-02-29
        assert_eq!(
            fmt_ts(1_709_164_800_000 + 8 * 3_600_000),
            "2024-02-29 08:00"
        );
    }

    #[test]
    fn human_bytes_units() {
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(999), "999 B");
        assert_eq!(human_bytes(1024), "1.0 KiB");
        assert_eq!(human_bytes(1536), "1.5 KiB");
        assert_eq!(human_bytes(1024 * 1024), "1.0 MiB");
        assert_eq!(human_bytes(3 * 1024 * 1024 * 1024), "3.0 GiB");
    }

    #[test]
    fn clock_format() {
        let t = now_hhmm();
        assert_eq!(t.len(), 5);
        assert!(t.contains(':'));
    }
}
