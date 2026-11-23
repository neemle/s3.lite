use s3lite_api::cmd::*;
use axum::body::Body;
use s3lite_api::cmd::rest_kit::{AdminCall, AdminErr, RestReq, ZipBuf};
use s3lite_api::internal::config::Config;
use s3lite_api::admin_types;
use s3lite_api::pkg::policy;
use s3lite_time::Timestamp;
use tower::ServiceExt;

#[test]
fn expiration_adds_the_remaining_seconds_to_the_condition_values() {
    let mut values = std::collections::HashMap::new();
    // no expiration, the zero time and the sentinel add nothing
    add_expiration_to_cond_values(&None, &mut values).unwrap();
    add_expiration_to_cond_values(&Some(Timestamp::zero()), &mut values).unwrap();
    assert!(values.is_empty());
    // a time in the past is refused
    let past = Timestamp::from_unix(Timestamp::now().unix() - 60, 0).unwrap();
    assert!(add_expiration_to_cond_values(&Some(past), &mut values).is_err());
    // a time in the future gives the seconds that are left
    let future = Timestamp::from_unix(Timestamp::now().unix() + 3600, 0).unwrap();
    add_expiration_to_cond_values(&Some(future), &mut values).unwrap();
    let secs: i64 = values["DurationSeconds"][0].parse().unwrap();
    assert!((3590..=3600).contains(&secs), "{secs}");
}

#[test]
fn iam_export_names_every_document() {
    assert_eq!(IAM_EXPORT_FILES.len(), 7);
    assert!(IAM_EXPORT_FILES.contains(&ALL_SVC_ACCTS_FILE));
    assert_eq!(format!("{IAM_ASSETS_DIR}/{ALL_POLICIES_FILE}"), "iam-assets/policies.json");
}

#[test]
fn zip_buffer_gives_an_archive_the_import_reads_back() {
    let mut zip = ZipBuf::new();
    for file in IAM_EXPORT_FILES.iter() {
        zip.add(&format!("{IAM_ASSETS_DIR}/{file}"), 0o600, Timestamp::now(), format!("{{\"file\":\"{file}\"}}").as_bytes()).unwrap();
    }
    let mut zin = ZipIn::new(zip.finish().unwrap()).unwrap();
    assert_eq!(zin.names().len(), 7);
    let mut text = String::new();
    std::io::Read::read_to_string(&mut zin.open("iam-assets/users.json").unwrap(), &mut text).unwrap();
    assert_eq!(text, "{\"file\":\"users.json\"}");
    // a file that is not in the archive is not found (the import skips it)
    assert!(zin.open("iam-assets/nothing.json").is_err());
}
