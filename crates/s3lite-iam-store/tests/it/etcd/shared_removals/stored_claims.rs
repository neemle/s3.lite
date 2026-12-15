//! A removal of a user that another node decided, met by derived credentials whose token cannot be read.
use s3lite_types::reloc::iam::REG_USER;
use s3lite_types::reloc::iam::SVC_USER;
use super::{identity, put, shared_etcd, stored};
use s3lite_iam_store::{IAMStoreSys, get_user_identity_path, with_iam_replication_time};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::Arc;

#[tokio::test]
async fn a_replicated_removal_keeps_only_the_credential_whose_claims_may_still_be_read() {
    let (store, backend) = shared_etcd();
    let ctx = Ctx::background();
    put(&backend, &get_user_identity_path("doomed", REG_USER), &identity("doomed"));
    let children = [("opaque", "header.payload.signature", false), ("claimed", "header.payload.signature", true), ("misshapen", "header..signature", false)];
    for (name, token, has_claims) in children {
        let mut child = identity(name);
        child.credentials.parent_user = "doomed".into();
        child.credentials.session_token = token.into();
        if has_claims {
            child.credentials.claims.insert("parent".into(), "doomed".into());
        }
        put(&backend, &get_user_identity_path(name, SVC_USER), &child);
    }
    let sys = IAMStoreSys { auth: store.auth, iam_storage_api: Arc::new(store), write_mu: Default::default(), group: None, policy: None };

    let error = sys.delete_user(&with_iam_replication_time(&ctx, Timestamp::now()), "doomed", REG_USER).await.unwrap_err();

    assert!(format!("{error:#}").contains("the claims of `opaque` cannot be read"), "{error:#}");
    assert!(stored(&backend, &get_user_identity_path("opaque", SVC_USER)), "when it was issued is not known yet");
    assert!(!stored(&backend, &get_user_identity_path("claimed", SVC_USER)), "the claims stored beside the token tell it");
    assert!(!stored(&backend, &get_user_identity_path("misshapen", SVC_USER)), "no key will ever read that token");
}
