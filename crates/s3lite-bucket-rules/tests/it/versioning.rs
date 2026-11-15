//! Bucket versioning configuration, including the excluded-prefix extension.
use super::common::*;
use s3lite_bucket_rules::domain::bucket_rules::versioning::*;

fn parse(body: &str) -> anyhow::Result<Versioning> {
    let doc = s3_doc("VersioningConfiguration", body);
    ParseConfig(&mut doc.as_bytes())
}

#[test]
fn enabled_and_suspended_documents_parse() {
    let on = parse("<Status>Enabled</Status>").unwrap();
    assert!(on.Enabled() && !on.Suspended() && on.Versioned("any/key"));
    let off = parse("<Status>Suspended</Status>").unwrap();
    assert!(off.Suspended() && !off.Enabled() && off.Versioned("any/key"), "suspended still counts as versioned");
    assert!(off.PrefixSuspended("") && !off.PrefixEnabled("x"));
}

#[test]
fn an_unknown_or_missing_status_is_refused() {
    for body in ["<Status>Disabled</Status>", "<Status>enabled</Status>", ""] {
        let err = parse(body).expect_err(body);
        assert!(err.to_string().contains("unsupported Versioning status"), "{body}: {err}");
    }
}

#[test]
fn excluded_prefixes_switch_versioning_off_below_them() {
    let body = "<Status>Enabled</Status><ExcludedPrefixes><Prefix>tmp/</Prefix></ExcludedPrefixes>\
        <ExcludedPrefixes><Prefix>cache/</Prefix></ExcludedPrefixes>";
    let v = parse(body).unwrap();
    assert!(v.PrefixesExcluded());
    assert!(v.PrefixEnabled("data/a") && v.PrefixEnabled(""));
    assert!(!v.PrefixEnabled("tmp/a") && !v.PrefixEnabled("cache/x/y"));
    assert!(v.PrefixSuspended("tmp/a") && !v.PrefixSuspended("data/a"));
    assert!(v.Versioned("tmp/a"), "an excluded prefix is suspended, not unversioned");
}

#[test]
fn exclude_folders_suspends_only_directory_markers() {
    let v = parse("<Status>Enabled</Status><ExcludeFolders>true</ExcludeFolders>").unwrap();
    assert!(v.PrefixesExcluded());
    assert!(!v.PrefixEnabled("dir/") && v.PrefixSuspended("dir/"));
    assert!(v.PrefixEnabled("dir/file"));
}

#[test]
fn excluded_prefixes_need_enabled_versioning_and_are_capped_at_ten() {
    let suspended = "<Status>Suspended</Status><ExcludedPrefixes><Prefix>a/</Prefix></ExcludedPrefixes>";
    assert!(parse(suspended).unwrap_err().to_string().contains("only when versioning is enabled"));
    let eleven: String =
        (0..11).map(|i| format!("<ExcludedPrefixes><Prefix>p{i}/</Prefix></ExcludedPrefixes>")).collect();
    let err = parse(&format!("<Status>Enabled</Status>{eleven}")).unwrap_err();
    assert!(err.to_string().contains("too many excluded prefixes"), "{err}");
    let ten: String = (0..10).map(|i| format!("<ExcludedPrefixes><Prefix>p{i}/</Prefix></ExcludedPrefixes>")).collect();
    parse(&format!("<Status>Enabled</Status>{ten}")).unwrap();
}

#[test]
fn serialization_round_trips_with_the_s3_element_names() {
    let v = parse("<Status>Enabled</Status><ExcludedPrefixes><Prefix>tmp/</Prefix></ExcludedPrefixes>").unwrap();
    let xml = quick_xml::se::to_string(&v).unwrap();
    assert!(xml.starts_with("<VersioningConfiguration"), "{xml}");
    assert!(xml.contains("<Status>Enabled</Status>") && xml.contains("<Prefix>tmp/</Prefix>"), "{xml}");
    assert_eq!(ParseConfig(&mut xml.as_bytes()).unwrap(), v);
}

#[test]
fn a_reader_that_fails_surfaces_the_io_error() {
    struct Broken;
    impl std::io::Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "pipe closed"))
        }
    }
    let err = ParseConfig(&mut Broken).unwrap_err();
    assert!(err.to_string().contains("pipe closed"), "{err}");
}
