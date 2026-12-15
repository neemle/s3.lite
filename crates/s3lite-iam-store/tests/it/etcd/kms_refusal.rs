use s3lite_iam_store::AppState;
use s3lite_types::reloc::iam::{get_policy_doc_path, new_policy_doc};
use crate::etcd::etcd_in_app;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use super::policy_workflows::reports_policy;
use s3lite_iam_store::internal::kms;

// The same refusal on the etcd backend: the encryption of the config record fails, so no
// key is ever put.

#[tokio::test]
async fn an_etcd_config_write_stops_when_the_kms_lacks_its_default_key() {
    let app = Box::leak(Box::new(AppState::new()));
    let mut key_ring = kms::new_builtin("iam-test-key", &[31; 32]).unwrap();
    key_ring.default_key = "a-key-this-kms-does-not-hold".into();
    *app.cells.cfg.kms.write() = Some(Arc::from(key_ring));
    let (store, backend) = etcd_in_app(app);
    let ctx = Ctx::background();
    let path = get_policy_doc_path("reports");
    let document = new_policy_doc(reports_policy());

    let error = store.save_iam_config(&ctx, &document, &path, Vec::new()).await.unwrap_err();

    assert!(format!("{error:#}").contains("key with given key ID does not exist"), "{error:#}");
    assert_eq!(backend.writes.load(Ordering::Relaxed), 0, "nothing was put into etcd");
}
