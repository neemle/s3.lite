use s3lite_kernel::domain::kernel::{amztime, wire_json, metaprefix::MetaPrefix, mimedb, net::Port, objnames, parse, pathx, randreader};
use std::io::{self, Read, Write};

#[test]
fn a_cloned_random_reader_continues_from_the_readers_current_position() {
    let mut source = randreader::new_seeded(0);
    let mut prefix = [0; 11];
    source.read_exact(&mut prefix).unwrap();
    assert_ne!(prefix, [0; 11]);

    let mut copy = source.clone();
    let mut next = [0; 16];
    source.read_exact(&mut next).unwrap();
    let mut repeated = [0; 16];
    copy.read_exact(&mut repeated).unwrap();
    assert_eq!(repeated, next);
    assert_ne!(next[..8], next[8..]);
}

#[test]
fn a_random_speed_test_source_fills_a_bounded_read() {
    let mut limited = Vec::new();
    randreader::new().take(37).read_to_end(&mut limited).unwrap();
    assert_eq!(limited.len(), 37);
}

#[tokio::test]
async fn async_random_reads_produce_the_same_bytes_as_sync_reads_for_the_same_seed() {
    let mut expected = [0; 19];
    Read::read_exact(&mut randreader::new_seeded(91), &mut expected).unwrap();
    let mut actual = [0; 19];
    tokio::io::AsyncReadExt::read_exact(&mut randreader::new_seeded(91), &mut actual).await.unwrap();
    assert_eq!(actual, expected);
}

#[test]
fn millisecond_dates_are_padded_and_finer_or_offset_dates_are_read() {
    let parsed = amztime::iso8601_parse("2026-12-01T09:10:11.004Z").unwrap();
    assert_eq!(amztime::iso8601_format(parsed), "2026-12-01T09:10:11.004Z");

    let finer = amztime::iso8601_parse("2026-12-01T09:10:11.004321Z").unwrap();
    let offset = amztime::iso8601_parse("2026-12-01T10:10:11.004321+01:00").unwrap();
    assert_eq!(finer, offset);
    assert!(finer > parsed);
    assert!(amztime::iso8601_parse("2026-02-29T00:00:00Z").is_err());
}

#[test]
fn object_listing_segments_are_extracted_after_the_mount_prefix() {
    assert_eq!(
        objnames::path2_bucket_object_with_base_path("/volume/", "/volume/photos/2026/"),
        ("photos".into(), "2026/".into())
    );
    assert_eq!(objnames::path2_bucket_object("/photos"), ("photos".into(), String::new()));
    assert_eq!(objnames::retain_slash("photos"), "photos/");
    assert_eq!(objnames::retain_slash("photos/"), "photos/");
    assert_eq!(objnames::retain_slash(""), "");
    assert_eq!(objnames::path_clean(""), "");
    assert_eq!(objnames::path_clean("photos/./2026//"), "photos/2026");
    assert_eq!(pathx::abs("/volume/../photos").unwrap(), "/photos");
}

#[test]
fn configured_values_report_unknown_metadata_prefixes_and_invalid_boolean_flags() {
    let err = MetaPrefix::parse("other").unwrap_err();
    assert_eq!(err.to_string(), "S3LITE_INTERNAL_META_PREFIX \"other\" is not \"x-s3lite-internal-\" nor the internal prefix of the VENDOR_COMPAT name this process runs with");
    assert!(MetaPrefix::upstream_of(&crate::vendor_tests::compat_fixture().0).is_upstream());
    assert!(!MetaPrefix::S3lite.is_upstream());
    assert_eq!(parse::parse_bool("on").unwrap_err().to_string(), "invalid boolean value \"on\"");
    assert_eq!(u16::from(Port(9000)), 9000);
}

#[test]
fn sizing_configuration_accepts_the_largest_byte_count_and_rejects_overflow() {
    use s3lite_kernel::domain::kernel::units::parse_bytes;

    assert_eq!(parse_bytes("18,446,744,073,709,551,615").unwrap(), u64::MAX);
    assert!(parse_bytes("18446744073709551616").unwrap_err().to_string().starts_with("invalid size"));
    assert!(parse_bytes("64 EiB").unwrap_err().to_string().ends_with("out of range"));
}

#[test]
fn content_type_lookup_folds_case_and_strips_one_leading_dot() {
    assert_eq!(mimedb::type_by_extension(".PNG"), "image/png");
    assert_eq!(mimedb::type_by_extension("json"), "application/json");
    for missing in ["", "..png", "unrecognized-extension"] {
        assert_eq!(mimedb::type_by_extension(missing), "application/octet-stream");
    }
}

#[tokio::test]
async fn the_shared_resolver_and_ip_helpers_keep_literals_and_colocate_equal_sort_keys() {
    use s3lite_kernel::domain::kernel::hostaddr::{GLOBAL_DNS_CACHE, ip_to4, is_domain_name, sort_i_ps};

    assert_eq!(GLOBAL_DNS_CACHE.lookup_host("FF02::2").await.unwrap(), ["ff02::2"]);
    assert_eq!(ip_to4(&"192.0.2.1".parse().unwrap()), Some([192, 0, 2, 1]));
    assert_eq!(ip_to4(&"::ffff:192.0.2.1".parse().unwrap()), Some([192, 0, 2, 1]));
    assert_eq!(ip_to4(&"ff02::2".parse().unwrap()), None);
    assert_eq!(
        sort_i_ps(["192.0.2.8", "198.51.100.8", "127.0.0.1"].map(String::from).to_vec()),
        ["192.0.2.8", "198.51.100.8", "127.0.0.1"]
    );
    assert!(is_domain_name("."));
    assert!(is_domain_name("s3.storage.example."));
    assert!(!is_domain_name("s3..example"));
    assert!(!is_domain_name(&"a".repeat(64)));
    assert!(!is_domain_name(&[64, 64, 64, 64, 2].map(|n| "a".repeat(n - 1)).join(".")));
}

#[test]
fn persisted_json_distinguishes_unfinished_documents_and_writer_errors() {
    struct DiskFull;
    impl Write for DiskFull {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::from(io::ErrorKind::StorageFull))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    assert_eq!(wire_json::from_slice::<Vec<String>>(br#"["ready"]"#).unwrap(), ["ready"]);
    assert_eq!(wire_json::from_slice::<Vec<String>>(b"[").unwrap_err().to_string(), "unexpected end of JSON input");
    let malformed = wire_json::from_slice::<Vec<String>>(b"[?]").unwrap_err();
    assert!(malformed.downcast_ref::<serde_json::Error>().unwrap().is_syntax());
    assert_eq!(wire_json::to_writer(DiskFull, &"value").unwrap_err().io_error_kind(), Some(io::ErrorKind::StorageFull));
}

#[test]
fn html_escape_writes_report_an_exhausted_destination_at_each_stage() {
    let mut output = [0; 10];
    assert_eq!(wire_json::to_writer(&mut output[..1], &"a<b").unwrap_err().io_error_kind(), Some(io::ErrorKind::WriteZero));
    assert_eq!(&output[..1], b"\"");
    assert_eq!(wire_json::to_writer(&mut output[..2], &"a<b").unwrap_err().io_error_kind(), Some(io::ErrorKind::WriteZero));
    assert_eq!(&output[..2], b"\"a");
    wire_json::to_writer(&mut output[..], &"a<b").unwrap();
    assert_eq!(&output, br#""a\u003cb""#);
}

#[test]
fn iso8601_dates_are_read_with_the_width_the_layout_prints() {
    // The reference tries the millisecond layout, then the nanosecond one, then time.RFC3339, and
    // each of them takes exactly the digits its layout names. chrono reads a short field where the
    // layout prints a wide one, so the first three inputs below used to reach a timestamp.
    for malformed in ["2014-4-29T18:30:38.000Z", "2014-04-29T18:30:3.000Z", "2014-04-29T18:3:38.000Z", "2014-4-29T18:30:38Z"] {
        assert!(amztime::iso8601_parse(malformed).is_err(), "{malformed:?} is not what the layout prints");
    }
    // the shapes the layouts print keep answering, and the RFC 3339 fallback keeps its own widths:
    // a fraction the layouts do not print is still read there, as the reference reads it.
    for (text, printed) in [("2014-04-29T18:30:38.000Z", "2014-04-29T18:30:38.000Z"), ("2014-04-29T18:30:38.123456Z", "2014-04-29T18:30:38.123Z"), ("2014-04-29T18:30:38Z", "2014-04-29T18:30:38.000Z"), ("2014-04-29T20:30:38+02:00", "2014-04-29T18:30:38.000Z"), ("2014-04-29T18:30:38.12Z", "2014-04-29T18:30:38.120Z")] {
        assert_eq!(amztime::iso8601_format(amztime::iso8601_parse(text).unwrap()), printed, "{text:?}");
    }
}

#[test]
fn rfc3339_dates_are_read_with_the_separators_the_layout_writes() {
    // chrono's RFC 3339 fallback matched the "T" separator and the "Z" zone case-insensitively and
    // took a space for the separator, so all five inputs below used to reach a timestamp.
    // time.Parse takes the exact bytes its layout names and answers an error for every one of them.
    for malformed in ["2014-04-29t18:30:38.000z", "2014-04-29T18:30:38.000z", "2014-04-29t18:30:38.000Z", "2014-04-29 18:30:38.000Z", "2014-04-29T18:30:38z"] {
        assert!(amztime::iso8601_parse(malformed).is_err(), "{malformed:?} does not write the separators of time.RFC3339");
        assert!(amztime::parse_replication_ts(malformed).is_err(), "{malformed:?} does not write the separators of time.RFC3339");
    }
    // the shapes the layout writes keep answering, and an offset zone is still read as the instant it names:
    for (text, printed) in [("2014-04-29T18:30:38.000Z", "2014-04-29T18:30:38.000Z"), ("2014-04-29T18:30:38Z", "2014-04-29T18:30:38.000Z"), ("2014-04-29T18:30:38.000+02:00", "2014-04-29T16:30:38.000Z"), ("2014-04-29T18:30:38.000-02:00", "2014-04-29T20:30:38.000Z")] {
        assert_eq!(amztime::iso8601_format(amztime::iso8601_parse(text).unwrap()), printed, "{text:?}");
        assert_eq!(amztime::iso8601_format(amztime::parse_replication_ts(text).unwrap()), printed, "replication {text:?}");
    }
    // the http.TimeFormat branch of ParseReplicationTS is taken before the fallback, and it is unchanged:
    assert_eq!(amztime::iso8601_format(amztime::parse_replication_ts("Sun, 03 Aug 2014 18:30:38 GMT").unwrap()), "2014-08-03T18:30:38.000Z");
}
