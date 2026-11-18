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
    // FIXME: Audit that the environment access only happens in single-threaded code.
    KEYS.iter().for_each(|k| unsafe { std::env::remove_var(k) });
    assert_eq!(bucket_names(), None, "nothing set means no bootstrap");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("SILO_DEFAULT_BUCKETS", "oldest") };
    assert_eq!(bucket_names(), names("oldest"));
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("MINIO_DEFAULT_BUCKETS", "legacy") };
    assert_eq!(bucket_names(), names("legacy"), "MINIO_ beats SILO_");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_DEFAULT_BUCKETS", "native") };
    assert_eq!(bucket_names(), names("native"), "S3LITE_ beats both aliases");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_DEFAULT_BUCKETS", "  ") };
    assert_eq!(bucket_names(), names("legacy"), "a blank primary value falls through to the alias");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    KEYS.iter().for_each(|k| unsafe { std::env::remove_var(k) });
}
