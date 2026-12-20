//! Small shared helpers: time normalization and hashing.

use time::OffsetDateTime;

/// The user's home directory: `HOME` first, then `USERPROFILE` (Windows).
fn home_dir() -> Option<std::ffi::OsString> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))
}

/// Expand a leading `~/` (or bare `~`) to the user's home directory.
/// `~other/...` and plain paths are returned unchanged.
pub fn expand_tilde(s: &str) -> std::path::PathBuf {
    if s == "~" {
        if let Some(home) = home_dir() {
            return std::path::PathBuf::from(home);
        }
        return std::path::PathBuf::from(s);
    }
    if let (Some(rest), Some(home)) = (s.strip_prefix("~/"), home_dir()) {
        return std::path::PathBuf::from(home).join(rest);
    }
    std::path::PathBuf::from(s)
}

/// Current time as UTC epoch milliseconds.
pub fn now_epoch_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system clock before unix epoch")
        .as_millis() as i64
}

/// Format UTC epoch milliseconds as an RFC 3339 string with exactly
/// millisecond precision, e.g. `2026-11-01T10:00:00.000Z`.
pub fn epoch_ms_to_rfc3339(ms: i64) -> time::Result<String> {
    let t = OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)?;
    Ok(format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        t.year(),
        u8::from(t.month()),
        t.day(),
        t.hour(),
        t.minute(),
        t.second(),
        t.nanosecond() / 1_000_000
    ))
}

/// Lenient RFC 3339: like [`rfc3339_to_epoch_ms`] but the `.mmm` fraction is
/// optional (Antigravity writes `2026-09-21T21:36:01Z`).
pub fn rfc3339_lenient_to_epoch_ms(s: &str) -> time::Result<i64> {
    if let Ok(v) = rfc3339_to_epoch_ms(s) {
        return Ok(v);
    }
    if let Some(rest) = s
        .strip_suffix('Z')
        .filter(|rest| rest.len() == 19 && !rest.contains('.'))
    {
        return rfc3339_to_epoch_ms(&format!("{rest}.000Z"));
    }
    Err(time::Error::ConversionRange(time::error::ConversionRange))
}

/// Parse an RFC 3339 timestamp with millisecond precision and trailing `Z`
/// into UTC epoch milliseconds.
pub fn rfc3339_to_epoch_ms(s: &str) -> time::Result<i64> {
    // Expected shape: YYYY-MM-DDTHH:MM:SS.mmmZ (fixed width, UTC only).
    fn invalid() -> time::Error {
        time::Error::ConversionRange(time::error::ConversionRange)
    }
    let bytes = s.as_bytes();
    if bytes.len() != 24 || bytes[23] != b'Z' || bytes[10] != b'T' {
        return Err(invalid());
    }
    let num = |range: std::ops::Range<usize>| -> time::Result<i64> {
        std::str::from_utf8(&bytes[range])
            .ok()
            .and_then(|v| v.parse().ok())
            .ok_or_else(invalid)
    };
    let year = num(0..4)?;
    let month = num(5..7)?;
    let day = num(8..10)?;
    let hour = num(11..13)?;
    let minute = num(14..16)?;
    let second = num(17..19)?;
    let milli = num(20..23)?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return Err(invalid());
    }
    // Days from civil (Howard Hinnant's algorithm), UTC.
    let y = year - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + hour * 3_600 + minute * 60 + second;
    Ok(secs * 1000 + milli)
}

/// blake3 hex digest of bytes.
pub fn blake3_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_roundtrip() {
        for ms in [0i64, 1793109792701, 1_700_000_000_000] {
            let s = epoch_ms_to_rfc3339(ms).unwrap();
            assert_eq!(rfc3339_to_epoch_ms(&s).unwrap(), ms, "for {s}");
        }
        assert_eq!(epoch_ms_to_rfc3339(0).unwrap(), "1970-01-01T00:00:00.000Z");
    }

    #[test]
    fn expand_tilde_handles_home_and_plain_paths() {
        match home_dir() {
            Some(home) => {
                let home = std::path::PathBuf::from(home);
                assert_eq!(
                    expand_tilde("~/.pi/agent/sessions"),
                    home.join(".pi").join("agent").join("sessions")
                );
                assert_eq!(expand_tilde("~"), home);
            }
            None => {
                assert_eq!(
                    expand_tilde("~/.pi/agent/sessions"),
                    std::path::PathBuf::from("~/.pi/agent/sessions")
                );
                assert_eq!(expand_tilde("~"), std::path::PathBuf::from("~"));
            }
        }
        assert_eq!(
            expand_tilde("/abs/path"),
            std::path::PathBuf::from("/abs/path")
        );
        assert_eq!(
            expand_tilde("relative/path"),
            std::path::PathBuf::from("relative/path")
        );
        // Tilde followed by a username is left alone (no home lookup).
        assert_eq!(
            expand_tilde("~other/x"),
            std::path::PathBuf::from("~other/x")
        );
    }

    #[test]
    fn rejects_bad_timestamps() {
        assert!(rfc3339_to_epoch_ms("not a timestamp").is_err());
        assert!(rfc3339_to_epoch_ms("2026-11-01T10:00:00.000").is_err());
        assert!(rfc3339_to_epoch_ms("2026-11-01 10:00:00.000Z").is_err());
    }

    #[test]
    fn blake3_is_stable() {
        assert_eq!(
            blake3_hex(b"atrain"),
            blake3_hex(b"atrain"),
            "hash must be deterministic"
        );
    }
}
