use super::parse_bitrot_config;

#[test]
fn bitrot_cycle_must_fit_in_signed_nanoseconds() {
    assert_eq!(parse_bitrot_config("3558m").unwrap(), 9_222_336_000_000_000_000);
    assert_eq!(
        parse_bitrot_config("3559m").unwrap_err().to_string(),
        "bitrot cycle exceeds the maximum representable duration",
    );
}
