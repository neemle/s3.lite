use super::timefmt::{format_rfc3339, parse_rfc3339};

#[test]
fn policy_timestamps_keep_the_input_offset_and_order_fractional_instants() {
    let epoch = parse_rfc3339("1970-01-01T00:00:00Z").unwrap();
    assert_eq!(epoch.secs, 0);
    let before = parse_rfc3339("1969-12-31T18:29:59.9999999999-05:30").unwrap();
    assert_eq!(before.secs, -1);
    assert_eq!(before.nanos, 999_999_999);
    assert_eq!(before.offset, -19_800);
    assert!(before.before(&epoch));
    assert_eq!(format_rfc3339(&before), "1969-12-31T18:29:59-05:30");
    let after = parse_rfc3339("1970-01-01T1:00:00,01+01:00").unwrap();
    assert_eq!(after.nanos, 10_000_000);
    assert!(after.after(&epoch));
    assert_eq!(format_rfc3339(&after), "1970-01-01T01:00:00+01:00");
    assert!(
        parse_rfc3339("1970-01-01T01:00:00.010000000+01:00")
            .unwrap()
            .equal(&after)
    );
    for value in [
        "2000-02-29T00:00:00Z",
        "2024-02-29T00:00:00Z",
        "2026-04-30T23:59:59Z",
        "2026-03-31T00:00:00Z",
    ] {
        assert_eq!(format_rfc3339(&parse_rfc3339(value).unwrap()), value);
    }
}

#[test]
fn invalid_policy_timestamps_identify_the_rejected_date_or_clock_component() {
    for (input, diagnostic) in [
        ("202", "as \"2006\""),
        ("20xx-01-01T00:00:00Z", "as \"2006\""),
        ("2026/01-01T00:00:00Z", "as \"-\""),
        ("2026-01/01T00:00:00Z", "as \"-\""),
        ("2026-", "as \"01\""),
        ("2026-Jan-01T00:00:00Z", "as \"01\""),
        ("2026-1-01T00:00:00Z", "as \"01\""),
        ("2026-01-1", "as \"02\""),
        ("2026-00-01T00:00:00Z", "month out of range"),
        ("2026-13-01T00:00:00Z", "month out of range"),
        ("2026-01-00T00:00:00Z", "day out of range"),
        ("2026-04-31T00:00:00Z", "day out of range"),
        ("2023-02-29T00:00:00Z", "day out of range"),
        ("1900-02-29T00:00:00Z", "day out of range"),
        ("2026-01-01 00:00:00Z", "as \"T\""),
        ("2026-01-01TZ", "as \"15\""),
        ("2026-01-01T00.00:00Z", "as \":\""),
        ("2026-01-01T00:00.00Z", "as \":\""),
        ("2026-01-01T24:00:00Z", "hour out of range"),
        ("2026-01-01T00:60:00Z", "minute out of range"),
        ("2026-01-01T00:00:60Z", "second out of range"),
        ("2026-01-01T00:00:00.xZ", "as \"Z07:00\""),
        ("2026-01-01T00:00:00.", "as \"Z07:00\""),
        ("2026-01-01T00:00:00+25:00", "time zone offset hour out of range"),
        ("2026-01-01T00:00:00+00:61", "time zone offset minute out of range"),
        ("2026-01-01T00:00:00+00:XX", "as \"Z07:00\""),
        ("2026-01-01T00:00:00+XX:00", "as \"Z07:00\""),
        ("2026-01-01T00:00:00+é:00", "as \"Z07:00\""),
        ("2026-01-01T00:00:00+0000", "as \"Z07:00\""),
        ("2026-01-01T00:00:00X00:00", "as \"Z07:00\""),
    ] {
        let error = parse_rfc3339(input).unwrap_err();
        assert!(error.ends_with(diagnostic), "{input:?} gave {error:?}");
    }
    let trailing = parse_rfc3339("2026-01-01T00:00:00Z\"\\é\n").unwrap_err();
    assert!(trailing.ends_with(r#"extra text: "\"\\\xc3\xa9\x0a""#), "{trailing:?}");
}
