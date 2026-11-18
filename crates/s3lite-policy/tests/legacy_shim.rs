//! The process-wide legacy bucket-resource switch of statement evaluation. It lives in its own test binary
//! (one process) because the switch is global: the other tests rely on its default.
use s3lite_policy::domain::policy::*;

fn statement() -> Statement {
    let doc = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:PutBucketVersioning"],"Resource":["arn:aws:s3:::b/*"]}]}"#;
    Policy::unmarshal_json(doc).expect("policy").statements.remove(0)
}

fn bucket_level() -> Args {
    Args { action: PUT_BUCKET_VERSIONING_ACTION, bucket_name: "b".into(), ..Default::default() }
}

#[test]
fn legacy_switch_restores_the_bucket_slash_form() {
    // the environment variable is read once, at the first evaluation
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_API_LEGACY_BUCKET_RESOURCE_MATCH", "on") };
    let state = statement();
    assert!(state.is_allowed(&bucket_level()), "with the variable set to on the historical match is active");
    set_legacy_bucket_resource_match(false);
    assert!(!state.is_allowed(&bucket_level()), "an object-only grant no longer covers the bucket write");
    set_legacy_bucket_resource_match(true);
    assert!(state.is_allowed(&bucket_level()));
    // object requests are not affected either way
    let object = Args { action: PUT_BUCKET_VERSIONING_ACTION, bucket_name: "b".into(), object_name: "o".into(), ..Default::default() };
    assert!(state.is_allowed(&object));
    set_legacy_bucket_resource_match(false);
    assert!(state.is_allowed(&object));
}
