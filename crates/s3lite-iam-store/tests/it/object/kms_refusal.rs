use s3lite_iam_store::AppState;
use s3lite_types::reloc::iam::{get_policy_doc_path, new_policy_doc};
use crate::object::{audit_policy, objects_in_app};
use s3lite_ctx::Ctx;
use std::sync::Arc;
use s3lite_iam_store::internal::kms;

// A KMS whose default key its connection does not hold: the record is marshalled, the
// encryption of it fails, and the store must report that instead of writing anything.

#[tokio::test]
async fn an_object_backed_config_write_stops_when_the_kms_lacks_its_default_key() {
    let app = Box::leak(Box::new(AppState::new()));
    let mut key_ring = kms::new_builtin("iam-test-key", &[47; 32]).unwrap();
    key_ring.default_key = "a-key-this-kms-does-not-hold".into();
    *app.cells.cfg.kms.write() = Some(Arc::from(key_ring));
    let (store, objects) = objects_in_app(app);
    let ctx = Ctx::background();
    let path = get_policy_doc_path("audit");
    let document = new_policy_doc(audit_policy());

    let error = store.save_iam_config(&ctx, &document, &path, Vec::new()).await.unwrap_err();

    assert!(format!("{error:#}").contains("key with given key ID does not exist"), "{error:#}");
    assert!(objects.record(&path).is_none(), "the record never reached the drive");
}
