//! What a save puts on a shared volume has no member that was never set.
use s3lite_types::reloc::iam::REG_USER;
use super::super::fixture::MemoryObjects;
use super::{identity, save, shared_store};
use s3lite_iam_store::{get_user_identity_path};
use std::sync::Arc;

#[tokio::test]
async fn a_saved_user_has_no_member_that_was_never_set() {
    let objects = Arc::new(MemoryObjects::shared());
    let path = get_user_identity_path("alice", REG_USER);
    save(&shared_store(&objects), &identity("alice"), &path).await;

    let record: serde_json::Value = serde_json::from_slice(&objects.record(&path).unwrap()).unwrap();
    assert!(record.get("revokedBefore").is_none() && record.get("expiresAt").is_none());
    assert!(record["credentials"].get("sessionToken").is_none());
}
