//! Bucket versioning configuration, including the excluded-prefix extension.
use crate::common::s3_doc;
use anyhow::anyhow;
use s3lite_bucket_rules::domain::bucket_rules::versioning::{Versioning, error, parse_config};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;

fn parse(body: &str) -> anyhow::Result<Versioning> {
    let doc = s3_doc("VersioningConfiguration", body);
    parse_config(&mut doc.as_bytes())
}

#[test]
fn enabled_and_suspended_documents_parse() {
    let on = parse("<Status>Enabled</Status>").unwrap();
    assert!(on.enabled() && !on.suspended() && on.versioned("any/key"));
    let off = parse("<Status>Suspended</Status>").unwrap();
    assert!(off.suspended() && !off.enabled() && off.versioned("any/key"), "suspended still counts as versioned");
    assert!(off.prefix_suspended("") && !off.prefix_enabled("x"));
}

#[test]
fn an_unknown_or_missing_status_is_refused() {
    for body in ["<Status>Disabled</Status>", "<Status>enabled</Status>", ""] {
        let error = parse(body).expect_err(body);
        assert!(error.to_string().contains("unsupported Versioning status"), "{body}: {error}");
    }
}

#[test]
fn excluded_prefixes_switch_versioning_off_below_them() {
    let body = "<Status>Enabled</Status><ExcludedPrefixes><Prefix>tmp/</Prefix></ExcludedPrefixes>\
        <ExcludedPrefixes><Prefix>cache/</Prefix></ExcludedPrefixes>";
    let parsed = parse(body).unwrap();
    assert!(parsed.prefixes_excluded());
    assert!(parsed.prefix_enabled("data/a") && parsed.prefix_enabled(""));
    assert!(!parsed.prefix_enabled("tmp/a") && !parsed.prefix_enabled("cache/x/y"));
    assert!(parsed.prefix_suspended("tmp/a") && !parsed.prefix_suspended("data/a"));
    assert!(parsed.versioned("tmp/a"), "an excluded prefix is suspended, not unversioned");
}

#[test]
fn exclude_folders_suspends_only_directory_markers() {
    let parsed = parse("<Status>Enabled</Status><ExcludeFolders>true</ExcludeFolders>").unwrap();
    assert!(parsed.prefixes_excluded());
    assert!(!parsed.prefix_enabled("dir/") && parsed.prefix_suspended("dir/"));
    assert!(parsed.prefix_enabled("dir/file"));
}

#[test]
fn excluded_prefixes_need_enabled_versioning_and_are_capped_at_ten() {
    let suspended = "<Status>Suspended</Status><ExcludedPrefixes><Prefix>a/</Prefix></ExcludedPrefixes>";
    assert!(parse(suspended).unwrap_err().to_string().contains("only when versioning is enabled"));
    let eleven: String =
        (0..11).map(|i| format!("<ExcludedPrefixes><Prefix>p{i}/</Prefix></ExcludedPrefixes>")).collect();
    let error = parse(&format!("<Status>Enabled</Status>{eleven}")).unwrap_err();
    assert!(error.to_string().contains("too many excluded prefixes"), "{error}");
    let ten: String = (0..10).map(|i| format!("<ExcludedPrefixes><Prefix>p{i}/</Prefix></ExcludedPrefixes>")).collect();
    parse(&format!("<Status>Enabled</Status>{ten}")).unwrap();
}

#[test]
fn serialization_round_trips_with_the_s3_element_names() {
    let parsed = parse("<Status>Enabled</Status><ExcludedPrefixes><Prefix>tmp/</Prefix></ExcludedPrefixes>").unwrap();
    let xml = quick_xml::se::to_string(&parsed).unwrap();
    assert!(xml.starts_with("<VersioningConfiguration"), "{xml}");
    assert!(xml.contains("<Status>Enabled</Status>") && xml.contains("<Prefix>tmp/</Prefix>"), "{xml}");
    assert_eq!(parse_config(&mut xml.as_bytes()).unwrap(), parsed);
}

#[test]
fn a_reader_that_fails_surfaces_the_io_error() {
    struct Broken;
    impl std::io::Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "pipe closed"))
        }
    }
    let err = parse_config(&mut Broken).unwrap_err();
    assert!(err.to_string().contains("pipe closed"), "{err}");
}
