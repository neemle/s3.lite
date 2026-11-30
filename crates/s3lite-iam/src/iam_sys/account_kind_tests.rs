use super::*;
use crate::iam_sys::service_account::new_iam_sys_with;
use parking_lot::RwLock;
use s3lite_ports::cmd::iam_cache::new_iam_cache;
use s3lite_types::reloc::iam::new_user_identity;
use std::time::Duration;

#[tokio::test]
async fn a_regular_key_is_not_a_derived_account_when_read_from_cache() {
    let ctx = Ctx::background();
    let app = Box::leak(Box::new(AppState::new()));
    let iam = new_iam_sys_with(AuthCtx::of(app));
    let mut cache = new_iam_cache();
    let key = "report-reader";
    let credentials = auth::create_credentials(key, "unit-reader-secret").unwrap();
    cache.iam_users_map.insert(key.into(), new_user_identity(credentials));
    let storage = IAMObjectStore {
        iam_cache: Arc::new(RwLock::new(cache)),
        index: Arc::new(IamRevisionIndex::default()),
        users_sys_type: SRV_USERS_SYS_TYPE.to_owned(),
        obj_api: None,
        slow_load_after: Duration::ZERO,
        auth: iam.auth,
    };
    *iam.store.write() = Some(Arc::new(IAMStoreSys {
        iam_storage_api: Arc::new(storage),
        write_mu: Default::default(),
        group: None,
        policy: None,
        auth: iam.auth,
    }));

    let temporary = iam.get_temp_account(&ctx, key).await.err().unwrap();
    let service = iam.get_service_account_identity(&ctx, key).await.err().unwrap();
    assert!(
        s3lite_errkit::has(&temporary, &IamError::NoSuchTempAccount) && s3lite_errkit::has(&service, &IamError::NoSuchServiceAccount),
        "temporary account: {temporary:#}, service account: {service:#}",
    );
    assert!(iam.store().get_user(key).1);
}
