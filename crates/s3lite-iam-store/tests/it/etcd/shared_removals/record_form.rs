//! What a save puts into a shared etcd has no member that was never set.
use s3lite_types::reloc::iam::REG_USER;
use super::{identity, shared_etcd};
use s3lite_iam_store::{get_user_identity_path};
use s3lite_ctx::Ctx;

#[tokio::test]
async fn a_saved_user_has_no_member_that_was_never_set_in_etcd() {
    let (store, backend) = shared_etcd();
    let path = get_user_identity_path("alice", REG_USER);
    store.save_iam_config(&Ctx::background(), &identity("alice"), &path, Vec::new()).await.unwrap();

    let data = backend.records.lock().unwrap().get(format!("tenant/{path}").as_bytes()).cloned().unwrap();
    let record: serde_json::Value = serde_json::from_slice(&data).unwrap();
    assert!(record.get("revokedBefore").is_none() && record.get("expiresAt").is_none());
    assert!(record["credentials"].get("sessionToken").is_none());
}
