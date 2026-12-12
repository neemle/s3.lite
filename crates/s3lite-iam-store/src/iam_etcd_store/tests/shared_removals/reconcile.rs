//! What an interrupted removal left in a shared store is finished at the next load.
use super::{identity, kept, put, removed_identity, shared_etcd, stored};
use crate::{
    GroupInfo, IAMStoreSys, REG_USER, SVC_USER, UserIdentity, get_group_info_path, get_user_identity_path,
};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::{collections::HashMap, sync::Arc};

#[tokio::test]
async fn what_an_interrupted_removal_left_is_finished_at_the_next_load() {
    let (store, backend) = shared_etcd();
    let ctx = Ctx::background();
    let user = get_user_identity_path("doomed", REG_USER);
    let account = get_user_identity_path("SVCCHILD001", SVC_USER);
    let readers = get_group_info_path("readers");
    let long_ago = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let mut child = identity("SVCCHILD001");
    child.credentials.parent_user = "doomed".into();
    child.updated_at = long_ago.clone();
    let members = vec!["doomed".to_string()];
    // the removal of the user was recorded, and nothing after it happened: not even its record was deleted
    put(&backend, &kept(&user), &removed_identity());
    put(&backend, &user, &UserIdentity { updated_at: long_ago.clone(), ..identity("doomed") });
    put(&backend, &account, &child);
    put(&backend, &readers, &GroupInfo { version: 1, members, updated_at: long_ago, ..Default::default() });
    let sys = IAMStoreSys { auth: store.auth, iam_storage_api: Arc::new(store), write_mu: Default::default(), group: None, policy: None };

    sys.load_iam_cache(&ctx, true).await.unwrap();

    assert!(!stored(&backend, &user) && !stored(&backend, &account));
    let mut groups = HashMap::new();
    sys.load_group(&ctx, "readers", &mut groups).await.unwrap();
    assert!(groups["readers"].members.is_empty());
}
