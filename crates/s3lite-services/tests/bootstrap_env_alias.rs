//! First-start bootstrap variables (DOS-81) keep their `MINIO_` names and also accept the `S3LITE_` spelling and the older
//! `SILO_` one: the exact `MINIO_` name wins, then `S3LITE_`, then `SILO_`. One test body because the process environment is shared.
use s3lite_services::first_start::server::spec_from_process_env;

const KEYS: [&str; 3] = ["MINIO_DEFAULT_BUCKETS", "S3LITE_DEFAULT_BUCKETS", "SILO_DEFAULT_BUCKETS"];

fn bucket_names() -> Option<Vec<String>> {
    spec_from_process_env("root-access").map(|s| s.buckets.into_iter().map(|b| b.name).collect())
}

#[test]
fn bootstrap_variables_accept_all_three_spellings_in_order() {
    KEYS.iter().for_each(|k| std::env::remove_var(k));
    assert_eq!(bucket_names(), None, "nothing set means no bootstrap");
    std::env::set_var("SILO_DEFAULT_BUCKETS", "legacy");
    assert_eq!(bucket_names(), Some(vec!["legacy".to_string()]));
    std::env::set_var("S3LITE_DEFAULT_BUCKETS", "native");
    assert_eq!(bucket_names(), Some(vec!["native".to_string()]), "S3LITE_ beats SILO_");
    std::env::set_var("MINIO_DEFAULT_BUCKETS", "exact");
    assert_eq!(bucket_names(), Some(vec!["exact".to_string()]), "MINIO_ beats both aliases");
    std::env::set_var("MINIO_DEFAULT_BUCKETS", "  ");
    assert_eq!(bucket_names(), Some(vec!["native".to_string()]), "a blank exact value falls through to the alias");
    KEYS.iter().for_each(|k| std::env::remove_var(k));
}
