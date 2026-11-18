//! Byte-size constants and the small text helpers around them, replacing the Go `go-humanize` package.

use anyhow::{anyhow, Result};
use bytesize::ByteSize;
use std::time::Duration;

pub const KIB: i64 = 1 << 10;
pub const MIB: i64 = 1 << 20;
pub const GIB: i64 = 1 << 30;
pub const TIB: i64 = 1 << 40;

/// Renders `n` with its English ordinal suffix: 1st, 2nd, 3rd, 4th, 11th, 12th, 13th, 21st, ...
pub fn ordinal<T: TryInto<i64>>(n: T) -> String {
    let n = n.try_into().unwrap_or(0);
    let suffix = match (n % 10, n % 100) {
        (1, rem) if rem != 11 => "st",
        (2, rem) if rem != 12 => "nd",
        (3, rem) if rem != 13 => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

/// Binary (IEC) rendering of a byte count: `79.0 MiB`.
pub fn ibytes<T: TryInto<u64>>(n: T) -> String {
    ByteSize::b(n.try_into().unwrap_or(0)).display().iec().to_string()
}

/// Parses a size such as `42 MB`, `42MiB`, `1.5 gib` or `1,024`; decimal (`kb`, `mb`) and binary (`kib`, `mib`)
/// units are told apart, a bare number is bytes. Commas are digit separators; surrounding blanks are ignored.
pub fn parse_bytes(text: &str) -> Result<u64> {
    let n = text.trim().replace(',', "").parse::<ByteSize>().map(|size| size.as_u64()).map_err(|error| anyhow!("invalid size {text:?}: {error}"))?;
    // bytesize saturates at u64::MAX where Go's humanize.ParseBytes reports an overflow; only the literal maximum is exact
    if n == u64::MAX && text.trim().replace(',', "") != u64::MAX.to_string() {
        return Err(anyhow!("invalid size {text:?}: out of range"));
    }
    Ok(n)
}

/// Rounds `d` to whole seconds and renders it with `label` appended: `2m 5s before the latest release`.
pub fn duration_text(duration: Duration, label: &str) -> String {
    let whole = Duration::from_secs(duration.as_secs());
    format!("{} {}", humantime::format_duration(whole), label).trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinal_suffixes() {
        let got: Vec<String> = [1, 2, 3, 4, 11, 12, 13, 21, 22, 23, 101, 111, 112].iter().map(|n| ordinal(*n)).collect();
        assert_eq!(got, ["1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "22nd", "23rd", "101st", "111th", "112th"]);
    }

    #[test]
    fn ordinal_takes_any_integer_width() {
        assert_eq!(ordinal(3usize), "3rd");
        assert_eq!(ordinal(2u64), "2nd");
        assert_eq!(ordinal(1isize), "1st");
    }

    #[test]
    fn binary_constants() {
        assert_eq!(KIB * 1024, MIB);
        assert_eq!(MIB * 1024, GIB);
        assert_eq!(GIB * 1024, TIB);
    }

    #[test]
    fn parse_bytes_tells_decimal_from_binary() {
        assert_eq!(parse_bytes("42 MB").unwrap(), 42_000_000);
        assert_eq!(parse_bytes("42 mib").unwrap(), 44_040_192);
        assert_eq!(parse_bytes("1024").unwrap(), 1024);
        assert_eq!(parse_bytes("1.5GiB").unwrap(), 1_610_612_736);
        assert_eq!(parse_bytes("8Gi").unwrap(), 8 << 30);
        assert_eq!(parse_bytes("8G").unwrap(), 8_000_000_000);
        assert!(parse_bytes("many").is_err());
        assert!(parse_bytes("").is_err());
    }

    #[test]
    fn ibytes_is_binary() {
        assert_eq!(ibytes(79u64 << 20), "79.0 MiB");
        assert_eq!(ibytes(-5i64), "0 B");
    }

    #[test]
    fn duration_text_drops_fractions_and_trims() {
        assert_eq!(duration_text(Duration::from_millis(125_900), "elapsed"), "2m 5s elapsed");
        assert_eq!(duration_text(Duration::from_secs(3), ""), "3s");
    }
}
