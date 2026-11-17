//! The process-wide legacy bucket-resource switch of statement evaluation. It lives in its own test binary
//! (one process) because the switch is global: the other tests rely on its default.
use s3lite_policy::domain::policy::*;

fn statement() -> Statement {
    let doc = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:PutBucketVersioning"],"Resource":["arn:aws:s3:::b/*"]}]}"#;
    Policy::UnmarshalJSON(doc).expect("policy").Statements.remove(0)
}

fn bucket_level() -> Args {
    Args { Action: PutBucketVersioningAction, BucketName: "b".into(), ..Default::default() }
}

#[test]
fn legacy_switch_restores_the_bucket_slash_form() {
    // the environment variable is read once, at the first evaluation
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_API_LEGACY_BUCKET_RESOURCE_MATCH", "on") };
    let st = statement();
    assert!(st.IsAllowed(&bucket_level()), "with the variable set to on the historical match is active");
    SetLegacyBucketResourceMatch(false);
    assert!(!st.IsAllowed(&bucket_level()), "an object-only grant no longer covers the bucket write");
    SetLegacyBucketResourceMatch(true);
    assert!(st.IsAllowed(&bucket_level()));
    // object requests are not affected either way
    let object = Args { Action: PutBucketVersioningAction, BucketName: "b".into(), ObjectName: "o".into(), ..Default::default() };
    assert!(st.IsAllowed(&object));
    SetLegacyBucketResourceMatch(false);
    assert!(st.IsAllowed(&object));
}
