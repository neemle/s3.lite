use s3lite_etcd::cmd::ConfigError;
use s3lite_types::reloc::iam::{REG_USER, SVC_USER, UserIdentity, get_user_identity_path, new_user_identity};
use crate::etcd::local_etcd;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::iam::IAMStorageAPI;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use s3lite_iam_store::internal::auth;

// The etcd store hands records to the key-value client as bytes: a type it does
// not persist, a delete the client refuses, and a stored value that is not a
// record at all must each be reported instead of silently passing.

fn tenant(path: &str) -> Vec<u8> {
    format!("tenant/{path}").into_bytes()
}

#[tokio::test]
async fn a_record_of_a_type_the_store_does_not_persist_never_reaches_etcd() {
    let (store, backend) = local_etcd();
    let ctx = Ctx::background();

    let error = store.save_iam_config(&ctx, &42u32, &get_user_identity_path("reader", REG_USER), Vec::new()).await.unwrap_err();

    assert!(error.to_string().contains("unsupported IAM record type"), "{error:#}");
    assert_eq!(backend.writes.load(Ordering::Relaxed), 0, "the store wrote a record it cannot encode");
}

#[tokio::test]
async fn an_etcd_that_refuses_the_delete_leaves_the_record_and_its_revision_behind() {
    let (store, backend) = local_etcd();
    let api: &dyn IAMStorageAPI = &store;
    let ctx = Ctx::background();
    let key = get_user_identity_path("reader", REG_USER);
    api.save_iam_config(&ctx, &new_user_identity(auth::create_credentials("reader", "unit-test-reader-secret").unwrap()), &key, Vec::new()).await.unwrap();

    *backend.delete_failure.lock().unwrap() = Some((tenant(&key), std::io::ErrorKind::ConnectionReset));
    let error = store.delete_iam_config(&ctx, &key).await.unwrap_err();

    assert!(error.to_string().contains("connection reset"), "the refused delete is reported: {error:#}");
    let mut loaded = UserIdentity::default();
    api.load_iam_config(&ctx, &mut loaded, &key).await.unwrap();
    assert_eq!(loaded.credentials.access_key, "reader", "the record the delete would have removed is still there");
}

#[tokio::test]
async fn a_stored_value_that_is_not_a_record_is_not_decoded_as_one() {
    let (store, _) = local_etcd();
    let ctx = Ctx::background();
    let garbage = [0xff_u8, 0xfe, 0x00, 0x01, 0xc3];

    let mut identity = UserIdentity::default();
    let error = store.decode_iam_config(&ctx, &mut identity, &garbage, &get_user_identity_path("reader", REG_USER)).await.unwrap_err();

    assert!(identity.credentials.access_key.is_empty(), "the damaged record was decoded into the caller");
    assert!(!s3lite_errkit::has(&error, &ConfigError::NotFound), "a damaged record is not a missing one: {error:#}");
}

#[tokio::test]
async fn a_service_account_is_not_loaded_while_its_parent_revision_cannot_be_read() {
    let (store, backend) = local_etcd();
    let api: &dyn IAMStorageAPI = &store;
    let ctx = Ctx::background();
    let mut credentials = auth::create_credentials("svc-reader", crate::keys::service_secret()).unwrap();
    credentials.parent_user = "boss".to_string();
    api.save_iam_config(&ctx, &new_user_identity(credentials), &get_user_identity_path("svc-reader", SVC_USER), Vec::new()).await.unwrap();

    *backend.read_failure.lock().unwrap() = Some((tenant(&get_user_identity_path("boss", REG_USER)), std::io::ErrorKind::ConnectionReset));
    let mut loaded = HashMap::new();
    let error = api.load_user(&ctx, "svc-reader", SVC_USER, &mut loaded).await.unwrap_err();

    assert!(error.to_string().contains("connection reset"), "a failed parent read is not proof that the account is gone: {error:#}");
    assert!(loaded.is_empty());
}
