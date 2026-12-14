//! The removal of a user while the key that the claims of its derived credentials are read with cannot be looked up.
use s3lite_types::reloc::iam::REG_USER;
use s3lite_types::reloc::iam::SRV_USERS_SYS_TYPE;
use s3lite_types::reloc::iam::SVC_USER;
use super::{IamWithoutReplicatorKey, SiteGroupMember};
use super::super::fixture::MemoryObjects;
use super::super::object_store_sys;
use s3lite_iam_store::internal::auth;
use s3lite_iam_store::{AppState, AuthCtx, IAM_PARENT_REVOCATION_CLAIM, IAMObjectStore, UserIdentity, get_user_identity_path, new_iam_object_store, new_user_identity, with_iam_replication_time};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::{sysdirs::SysDirs, vendor::Vendor};
use s3lite_time::Timestamp;
use std::sync::Arc;

fn shared_app(replicated: bool) -> &'static AppState {
    let app = Box::leak(Box::new(AppState::new()));
    app.cells.rt.set_sys_dirs(SysDirs::for_vendor(&Vendor::new("acme").unwrap())).unwrap();
    if replicated {
        app.repl.site_replication_sys.svc_set(Some(Arc::new(SiteGroupMember)));
        app.iam.iam_sys.svc_set(Some(Arc::new(IamWithoutReplicatorKey)));
    }
    app
}

fn shared_store(objects: &Arc<MemoryObjects>, replicated: bool) -> IAMObjectStore {
    new_iam_object_store(Some(objects.clone()), SRV_USERS_SYS_TYPE.to_owned(), AuthCtx::of(shared_app(replicated)))
}

#[tokio::test]
async fn only_an_administrators_removal_takes_an_account_while_the_signing_key_cannot_be_looked_up() {
    let objects = Arc::new(MemoryObjects::shared());
    let ctx = Ctx::background();
    let writer = shared_store(&objects, false);
    let mut user = UserIdentity { version: 1, updated_at: Timestamp::now(), ..Default::default() };
    user.credentials.access_key = "doomed".into();
    user.credentials.secret_key = "shared-volume-test-secret".into();
    writer.save_iam_config(&ctx, &user, &get_user_identity_path("doomed", REG_USER), Vec::new()).await.unwrap();
    // issued after the removal to come, as its own token proves
    let mut claims = serde_json::Map::from_iter([(IAM_PARENT_REVOCATION_CLAIM.into(), serde_json::json!("2126-01-01T00:00:00Z"))]);
    let (_, secret) = auth::generate_credentials();
    let mut credentials = auth::create_new_credentials_with_metadata("SVCLATER0001", &secret, &mut claims, &secret).unwrap();
    credentials.parent_user = "doomed".into();
    let account = get_user_identity_path("SVCLATER0001", SVC_USER);
    writer.save_iam_config(&ctx, &new_user_identity(credentials), &account, Vec::new()).await.unwrap();

    let replicated = with_iam_replication_time(&ctx, Timestamp::now());
    let removed = object_store_sys(shared_store(&objects, true)).delete_user(&replicated, "doomed", REG_USER).await;
    assert!(removed.is_err(), "the removal is not complete");
    assert!(objects.record(&account).is_some(), "a failed lookup proves nothing about the account");

    user.updated_at = Timestamp::now(); // the user is created again
    writer.save_iam_config(&ctx, &user, &get_user_identity_path("doomed", REG_USER), Vec::new()).await.unwrap();
    object_store_sys(shared_store(&objects, true)).delete_user(&ctx, "doomed", REG_USER).await.unwrap();
    assert_eq!(objects.record(&account), None, "the record names its parent");
}
