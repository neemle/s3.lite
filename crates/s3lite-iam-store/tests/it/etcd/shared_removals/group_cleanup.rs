//! A clean-up that meets a change of another node, and a removal that is finished again.
use super::{identity, kept, put, removed_identity, shared_etcd, stored};
use super::super::{MemoryKv, PausedRange, RangePause};
use s3lite_iam_store::{GroupInfo, IAMStoreSys, REG_USER, STS_USER, get_group_info_path, get_user_identity_path};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::{Arc, atomic::Ordering};

// The clean-up of a removed user reads the group, then `meanwhile` happens to it before the write. The removal succeeds.
async fn removed_while_the_clean_up_works(meanwhile: impl Fn(&MemoryKv, &str)) -> Arc<MemoryKv> {
    let (store, backend) = shared_etcd();
    let ctx = Ctx::background();
    let readers = get_group_info_path("readers");
    let long_ago = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let members = vec!["doomed".to_string(), "kept".to_string()];
    put(&backend, &get_user_identity_path("doomed", REG_USER), &identity("doomed"));
    put(&backend, &readers, &GroupInfo { version: 1, members, updated_at: long_ago, ..Default::default() });
    let sys = IAMStoreSys { auth: store.auth, iam_storage_api: Arc::new(store), write_mu: Default::default(), group: None, policy: None };
    let pause = Arc::new(RangePause::default());
    let key = format!("tenant/{}", kept(&readers)).into_bytes();
    *backend.range_pause.lock().unwrap() = Some(PausedRange { key, prefix: false, pause: pause.clone() });

    let (outcome, ()) = tokio::join!(sys.delete_user(&ctx, "doomed", REG_USER), async {
        pause.captured.notified().await;
        backend.records.lock().unwrap().remove(format!("tenant/{readers}").as_bytes());
        meanwhile(&backend, &readers);
        pause.resume.notify_one();
    });

    outcome.unwrap();
    backend
}

fn assert_no_group(backend: &MemoryKv) {
    assert!(!stored(backend, &get_group_info_path("readers")), "a removed group has no record");
}

#[tokio::test]
async fn a_group_removed_while_the_clean_up_works_on_it_stays_removed() {
    // the removal of the group, by an event older than that of the user, arrives now
    let backend = removed_while_the_clean_up_works(|backend, readers| {
        let updated_at = Timestamp::from_secs_nanos(1_700_000_001, 0);
        put(backend, &kept(readers), &GroupInfo { version: 1, deleted: true, updated_at, ..Default::default() });
    })
    .await;
    assert_no_group(&backend);
}

#[tokio::test]
async fn a_group_purged_while_the_clean_up_works_on_it_is_not_written_back() {
    let backend = removed_while_the_clean_up_works(|_, _| {}).await;
    assert_no_group(&backend);
}

#[tokio::test]
async fn a_user_that_another_node_took_out_meanwhile_is_no_failure_of_the_removal() {
    let backend = removed_while_the_clean_up_works(|backend, readers| {
        let updated_at = Timestamp::from_secs_nanos(4_900_000_000, 0);
        let members = vec!["kept".to_string()];
        put(backend, readers, &GroupInfo { version: 1, members, updated_at, ..Default::default() });
    })
    .await;
    assert!(stored(&backend, &get_group_info_path("readers")));
    assert!(!stored(&backend, &get_user_identity_path("doomed", REG_USER)));
}

#[tokio::test]
async fn a_removal_that_is_already_kept_is_not_written_again() {
    let (store, backend) = shared_etcd();
    let path = get_user_identity_path("revoked-token", STS_USER);
    put(&backend, &kept(&path), &removed_identity());
    put(&backend, &path, &identity("revoked-token"));

    store.finish_kept_removal(&Ctx::background(), &path).await.unwrap();

    assert!(!stored(&backend, &path));
    assert_eq!(backend.writes.load(Ordering::Relaxed), 0, "a rewrite would drop the lease of the removal");
}
