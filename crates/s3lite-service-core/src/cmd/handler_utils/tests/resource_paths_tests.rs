use crate::cmd::get_resource;

#[test]
fn resource_paths_use_the_bucket_only_for_a_configured_virtual_host() {
    let domains = ["s3.example.test".to_owned(), "files.example.net".to_owned()];
    assert_eq!(
        get_resource("/audit/monthly.json", "records.files.example.net:9000", &domains).unwrap(),
        "/records/audit/monthly.json"
    );
    assert_eq!(
        get_resource("/records/audit/monthly.json", "api.example.net", &domains).unwrap(),
        "/records/audit/monthly.json"
    );
    assert_eq!(
        get_resource("/records/audit/monthly.json", "api.example.net", &[]).unwrap(),
        "/records/audit/monthly.json"
    );
    assert_eq!(
        get_resource("/health/live", "s3lite.files.example.net", &domains).unwrap(),
        "/health/live"
    );
}

#[test]
fn invalid_host_ports_are_rejected_in_virtual_host_mode() {
    let domains = ["s3.example.test".to_owned()];
    let error = get_resource("/audit", "records.s3.example.test:65536", &domains).unwrap_err();
    assert!(error.to_string().to_ascii_lowercase().contains("port"));
}
