use std::time::Duration;

use s3lite_kernel::domain::kernel::units::{GIB, KIB, MIB, TIB, duration_text, ibytes, ordinal, parse_bytes};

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
