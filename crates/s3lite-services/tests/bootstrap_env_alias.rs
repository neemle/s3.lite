//! First-start bootstrap variables (DOS-81) are `S3LITE_` names and also accept the legacy spellings `MINIO_` and `SILO_`:
//! the `S3LITE_` name wins, then `MINIO_`, then `SILO_`; a blank value falls through. One test body because the process
//! environment is shared.
use s3lite_services::first_start::server::spec_from_process_env;

const KEYS: [&str; 3] = ["S3LITE_DEFAULT_BUCKETS", "MINIO_DEFAULT_BUCKETS", "SILO_DEFAULT_BUCKETS"];

fn bucket_names() -> Option<Vec<String>> {
    spec_from_process_env("root-access").unwrap().map(|spec| spec.buckets.into_iter().map(|bucket| bucket.name).collect())
}

fn names(n: &str) -> Option<Vec<String>> {
    Some(vec![n.to_string()])
}

#[test]
fn bootstrap_variables_accept_all_three_spellings_in_order() {
    KEYS.iter().for_each(|k| s3lite_kernel::pkg::envname::drop_override(k));
    assert_eq!(bucket_names(), None, "nothing set means no bootstrap");
    s3lite_kernel::pkg::envname::override_var("SILO_DEFAULT_BUCKETS", Some("oldest"));
    assert_eq!(bucket_names(), names("oldest"));
    s3lite_kernel::pkg::envname::override_var("MINIO_DEFAULT_BUCKETS", Some("legacy"));
    assert_eq!(bucket_names(), names("legacy"), "MINIO_ beats SILO_");
    s3lite_kernel::pkg::envname::override_var("S3LITE_DEFAULT_BUCKETS", Some("native"));
    assert_eq!(bucket_names(), names("native"), "S3LITE_ beats both aliases");
    s3lite_kernel::pkg::envname::override_var("S3LITE_DEFAULT_BUCKETS", Some("  "));
    assert_eq!(bucket_names(), names("legacy"), "a blank primary value falls through to the alias");
    KEYS.iter().for_each(|k| s3lite_kernel::pkg::envname::drop_override(k));
}
