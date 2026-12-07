//! Timestamps other programs write (the Codex runtime's model catalog) and Sylvia's clock (#629).
//!
//! A timestamp is read as RFC 3339 (`2026-11-23T09:30:00.5Z`, `...+01:00`), the form the Codex
//! runtime writes, with the `time` crate. One without an offset cannot be compared with now, so
//! it is not a timestamp here. Sylvia stores a timestamp it read in the form saved settings
//! already hold: `2026-11-23T09:30:00.500000+00:00` (microseconds only when not zero).

use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

/// A point in time with the offset it was written with, to the microsecond.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timestamp(OffsetDateTime);

/// `text` read as an RFC 3339 timestamp. A fraction finer than a microsecond is cut to
/// microseconds. `None` when it is not one.
pub fn parse(text: &str) -> Option<Timestamp> {
    let parsed = OffsetDateTime::parse(text, &Rfc3339).ok()?;
    let micros = parsed.nanosecond() / 1_000 * 1_000;
    Some(Timestamp(parsed.replace_nanosecond(micros).ok()?))
}

impl Timestamp {
    /// Microseconds since 1970-01-01 UTC.
    pub fn utc_micros(&self) -> i128 {
        self.0.unix_timestamp_nanos() / 1_000
    }

    /// The stored form: date and time with `T`, `.ffffff` when the microseconds are not zero,
    /// and the offset as `+HH:MM` (`:SS` only when it has seconds).
    pub fn stored_text(&self) -> String {
        let at = self.0;
        let mut out = format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            at.year(),
            u8::from(at.month()),
            at.day(),
            at.hour(),
            at.minute(),
            at.second()
        );
        if at.microsecond() != 0 {
            out.push_str(&format!(".{:06}", at.microsecond()));
        }
        let offset = at.offset().whole_seconds();
        let sign = if offset < 0 { '-' } else { '+' };
        let offset = offset.unsigned_abs();
        out.push_str(&format!("{sign}{:02}:{:02}", offset / 3600, offset % 3600 / 60));
        if !offset.is_multiple_of(60) {
            out.push_str(&format!(":{:02}", offset % 60));
        }
        out
    }
}

/// Microseconds since 1970-01-01 UTC now.
pub fn now_utc_micros() -> i128 {
    OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000
}

/// Now, in the stored form (`2026-12-07T18:04:05.123456+00:00`).
pub fn now_utc_text() -> String {
    let now = OffsetDateTime::now_utc();
    let micros = now.nanosecond() / 1_000 * 1_000;
    Timestamp(now.replace_nanosecond(micros).unwrap_or(now)).stored_text()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_catalog_timestamps_read_and_store_as_before() {
        for (text, stored, micros) in [
            ("2026-11-23T09:30:00Z", "2026-11-23T09:30:00+00:00", 1_795_426_200_000_000),
            ("2026-11-23T09:30:00.1Z", "2026-11-23T09:30:00.100000+00:00", 1_795_426_200_100_000),
            ("2026-11-23T09:30:00.1234567Z", "2026-11-23T09:30:00.123456+00:00", 1_795_426_200_123_456),
            ("2026-11-23T10:30:00+01:00", "2026-11-23T10:30:00+01:00", 1_795_426_200_000_000),
            (
                "2026-11-23T09:30:00.123456789+00:00",
                "2026-11-23T09:30:00.123456+00:00",
                1_795_426_200_123_456,
            ),
        ] {
            let parsed = parse(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(parsed.stored_text(), stored, "{text}");
            assert_eq!(parsed.utc_micros(), micros, "{text}");
        }
    }

    #[test]
    fn text_without_an_offset_or_in_another_form_is_not_a_timestamp() {
        for text in ["2026-11-23T09:30:00", "2026-11-23", "", "yesterday", "2026-11-23T25:00:00Z"] {
            assert!(parse(text).is_none(), "{text}");
        }
    }
}
