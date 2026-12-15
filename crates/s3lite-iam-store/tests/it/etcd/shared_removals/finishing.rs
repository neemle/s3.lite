//! A removal that is saved again while a copy of its record is still there.
use super::{identity, kept, put, removed_identity, shared_etcd, stored};
use s3lite_iam_store::{IAMEtcdStore, IamRevisionTarget, UserIdentity, save_iam_revision};
use s3lite_types::reloc::iam::{REG_USER, STS_USER, get_user_identity_path};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;

async fn remove_again(store: &IAMEtcdStore, path: &str) {
    let mut removal = removed_identity();
    let target = IamRevisionTarget { path, opts: Vec::new() };
    save_iam_revision(&store.auth, &Ctx::background(), store, target, &mut removal).await.unwrap();
}

#[tokio::test]
async fn a_removal_saved_again_deletes_the_older_copy_that_returned() {
    let (store, backend) = shared_etcd();
    let path = get_user_identity_path("doomed", REG_USER);
    put(&backend, &kept(&path), &removed_identity());
    let older = UserIdentity { updated_at: Timestamp::from_secs_nanos(1_700_000_000, 0), ..identity("doomed") };
    put(&backend, &path, &older);

    remove_again(&store, &path).await;
    assert!(!stored(&backend, &path) && stored(&backend, &kept(&path)));
}

#[tokio::test]
async fn a_tombstone_left_at_its_own_place_is_moved_aside_by_the_next_removal() {
    let (store, backend) = shared_etcd();
    let path = get_user_identity_path("doomed", REG_USER);
    put(&backend, &path, &removed_identity());

    remove_again(&store, &path).await;
    assert!(!stored(&backend, &path) && stored(&backend, &kept(&path)));
    remove_again(&store, &path).await;
    assert!(!stored(&backend, &path));
}

#[tokio::test]
async fn the_removal_of_a_token_wins_over_any_copy_as_a_token_is_never_reused() {
    let (store, backend) = shared_etcd();
    let path = get_user_identity_path("doomed-token", STS_USER);
    put(&backend, &kept(&path), &removed_identity());
    put(&backend, &path, &UserIdentity { updated_at: Timestamp::now(), ..identity("doomed-token") });

    let mut loaded = UserIdentity::default();
    store.load_iam_config(&Ctx::background(), &mut loaded, &path).await.unwrap();
    assert!(loaded.deleted, "the token stays removed");
}
