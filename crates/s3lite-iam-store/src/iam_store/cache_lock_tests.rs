use super::*;
use parking_lot::RwLock;
use s3lite_time::Timestamp;
use std::sync::{Arc, mpsc};
use std::time::Duration;
use tokio::sync::Notify;

async fn access_held_cache(operation: fn(&RwLock<IamCache>) -> Timestamp) -> Timestamp {
    let cache = Arc::new(RwLock::new(new_iam_cache()));
    let (release, released) = mpsc::channel();
    let acquired = Arc::new(Notify::new());
    let owner_cache = cache.clone();
    let owner_signal = acquired.clone();
    let holder = std::thread::spawn(move || {
        let mut locked = owner_cache.write();
        locked.updated_at = Timestamp::from_secs_nanos(1_700_000_001, 0);
        owner_signal.notify_one();
        released.recv_timeout(Duration::from_secs(3)).unwrap();
    });
    acquired.notified().await;

    let started = Arc::new(Notify::new());
    let operation_signal = started.clone();
    let waiting = tokio::spawn(async move {
        operation_signal.notify_one();
        operation(&cache)
    });
    started.notified().await;
    tokio::spawn(async move { release.send(()).unwrap() }).await.unwrap();
    holder.join().unwrap();
    waiting.await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn contended_cache_access_leaves_the_runtime_worker_available_to_release_the_lock() {
    let read = access_held_cache(|cache| read_cache(cache).updated_at).await;
    assert_eq!(read, Timestamp::from_secs_nanos(1_700_000_001, 0));
    let write = access_held_cache(|cache| {
        let mut locked = write_cache(cache);
        assert_eq!(locked.updated_at, Timestamp::from_secs_nanos(1_700_000_001, 0));
        locked.updated_at = Timestamp::from_secs_nanos(1_700_000_002, 0);
        locked.updated_at
    }).await;
    assert_eq!(write, Timestamp::from_secs_nanos(1_700_000_002, 0));
}

// A caller that is not on a multi-thread runtime cannot hand its scheduler slot to another
// thread, so it waits on the lock itself: the same contended access, from a plain thread.
fn access_held_cache_from_a_plain_thread(operation: fn(&RwLock<IamCache>) -> Timestamp) -> Timestamp {
    let cache = Arc::new(RwLock::new(new_iam_cache()));
    let (acquired, started) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let owner_cache = cache.clone();
    let holder = std::thread::spawn(move || {
        let mut locked = owner_cache.write();
        locked.updated_at = Timestamp::from_secs_nanos(1_700_000_003, 0);
        acquired.send(()).unwrap();
        released.recv_timeout(Duration::from_secs(3)).unwrap();
    });
    started.recv_timeout(Duration::from_secs(3)).unwrap();

    let waiting_cache = cache.clone();
    let waiting = std::thread::spawn(move || operation(&waiting_cache));
    // The caller has spent the patience of the try_ lock and is waiting on the lock itself.
    std::thread::sleep(CACHE_LOCK_PATIENCE + Duration::from_millis(50));
    release.send(()).unwrap();
    holder.join().unwrap();
    waiting.join().unwrap()
}

#[test]
fn a_contended_cache_access_outside_a_multithread_runtime_waits_on_the_lock_itself() {
    let read = access_held_cache_from_a_plain_thread(|cache| read_cache(cache).updated_at);
    assert_eq!(read, Timestamp::from_secs_nanos(1_700_000_003, 0), "the reader waited for the holder and then read its record");

    let written = access_held_cache_from_a_plain_thread(|cache| {
        let mut locked = write_cache(cache);
        assert_eq!(locked.updated_at, Timestamp::from_secs_nanos(1_700_000_003, 0), "the writer waited for the holder too");
        locked.updated_at = Timestamp::from_secs_nanos(1_700_000_004, 0);
        locked.updated_at
    });
    assert_eq!(written, Timestamp::from_secs_nanos(1_700_000_004, 0), "the writer got the lock once the holder let go");
}

#[test]
fn a_service_account_edit_refuses_an_impossible_secret_key_and_an_unknown_status() {
    let ctx = Ctx::background();
    let stored = auth::create_credentials("svc-account", "unit-test-svc-secret").unwrap();
    let mut credentials = stored.clone();

    let too_short = UpdateServiceAccountOpts { secret_key: "short".into(), ..Default::default() };
    let refused = apply_credential_edits(&ctx, &mut credentials, &too_short).unwrap_err();
    assert!(s3lite_errkit::has(&refused, &auth::CredentialError::InvalidSecretKeyLength), "{refused:#}");
    assert_eq!(credentials.secret_key, stored.secret_key, "the stored secret key is untouched");

    let unknown = UpdateServiceAccountOpts { status: "maybe".into(), ..Default::default() };
    let refused = apply_credential_edits(&ctx, &mut credentials, &unknown).unwrap_err();
    assert_eq!(refused.to_string(), "unknown account status value", "a status that is neither of the two spellings is refused");
    assert_eq!(credentials.status, stored.status, "and the stored status is untouched");
}

#[test]
fn updating_a_service_account_whose_token_cannot_be_read_reports_the_reason() {
    let app = Box::leak(Box::new(AppState::new()));
    let auth = AuthCtx::of(app);
    let credentials = auth::create_credentials("svc-account", "unit-test-svc-secret").unwrap();

    let error = updated_service_account_credentials(&auth, &Ctx::background(), "svc-account", credentials, &UpdateServiceAccountOpts::default()).unwrap_err();
    assert!(error.to_string().starts_with("unable to get svc acc claims"), "{error:#}");
}