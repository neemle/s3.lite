use crate::object::local_objects;
use s3lite_iam_store::internal::auth;
use s3lite_types::reloc::iam::UpdateServiceAccountOpts;
use s3lite_iam_store::{unmarshal_iam_any, updated_service_account_credentials};
use s3lite_ctx::Ctx;

#[test]
fn a_record_of_a_type_the_stores_do_not_load_is_refused() {
    let mut unsupported = 0u64;
    let error = unmarshal_iam_any(b"1", &mut unsupported).unwrap_err();
    assert_eq!(error.to_string(), "unsupported IAM record type");
    let mut text = String::new();
    unmarshal_iam_any(br#""audit""#, &mut text).unwrap();
    assert_eq!((unsupported, text.as_str()), (0, "audit"));
}

#[test]
fn updating_a_service_account_whose_token_cannot_be_read_reports_the_reason() {
    let (store, _objects) = local_objects();
    let credentials = auth::create_credentials("svc-account", crate::keys::service_secret()).unwrap();
    let options = UpdateServiceAccountOpts::default();
    let ctx = Ctx::background();

    let error = updated_service_account_credentials(&store.auth, &ctx, "svc-account", credentials, &options).unwrap_err();
    assert!(error.to_string().starts_with("unable to get svc acc claims"), "{error:#}");
}
