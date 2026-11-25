//! The first-start bootstrap through the ports of the running server: the object layer (the namespace lock, the bucket creation), the
//! notification system of a node without peers, and the identity store (the lookup of an access key, the service account). The
//! object layer and the identity store are doubles that record what the bootstrap asks of them.
use super::doubles::{StubIdentities, StubLocker, StubObjects};
use super::*;
use crate::cmd::new_notification_handle;
use crate::first_start::spec::ENV_BUCKETS;
use s3lite_types::reloc::iam::UserIdentity;
use std::collections::HashMap;

const ROOT: &str = "rootkey1";
const KEY: &str = "bootkey1";
const SECRET: &str = "a-long-secret-1";

fn app() -> &'static AppState {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    // a node without peers: the announcement of a new bucket has nobody to reach
    *app.notify.notification_sys.write() = Some(new_notification_handle(app.cells.rt.endpoints.read().clone(), app));
    app.iam.active_cred.write().access_key = ROOT.to_string();
    app
}

fn spec_of(pairs: &[(&'static str, &'static str)]) -> BootstrapSpec {
    let map: HashMap<&str, &str> = pairs.iter().copied().collect();
    spec_from_env(&move |name| map.get(name).map(|value| (*value).to_string()), ROOT).unwrap().expect("a spec")
}

fn full_spec() -> BootstrapSpec {
    spec_of(&[(ENV_BUCKETS, "photos:versioning,vault:lock"), ("S3LITE_DEFAULT_ACCESS_KEY", KEY), ("S3LITE_DEFAULT_SECRET_KEY", SECRET)])
}

fn identity(parent: &str, secret: &str) -> UserIdentity {
    let mut user = UserIdentity::default();
    user.credentials.access_key = KEY.to_string();
    user.credentials.secret_key = secret.to_string();
    user.credentials.parent_user = parent.to_string();
    user
}

fn objects() -> Arc<StubObjects> {
    Arc::new(StubObjects::new(StubLocker::default()))
}

async fn run(spec: &BootstrapSpec, objects: &Arc<StubObjects>, identities: &Arc<StubIdentities>) -> Result<()> {
    run_server_bootstrap(spec, objects.clone(), identities.clone(), BootstrapEnv::of(app())).await
}

#[tokio::test]
async fn the_buckets_and_the_key_of_the_environment_are_made_under_the_lock_of_the_meta_volume() {
    let (objects, identities) = (objects(), Arc::new(StubIdentities::default()));
    let spec = full_spec();
    run(&spec, &objects, &identities).await.unwrap();

    let calls = objects.calls.lock().unwrap().clone();
    assert_eq!(calls[0], format!("new_ns_lock {} bootstrap/env-bootstrap.lock", objects.sys_dirs().meta()));
    let made: Vec<String> = spec.buckets.iter().map(|bucket| format!("make_bucket {} lock={} versioning={}", bucket.name, bucket.object_lock, bucket.versioning)).collect();
    assert_eq!(calls[1..], made[..]);
    assert!(made[0].contains("photos") && made[0].ends_with("lock=false versioning=true"), "{made:?}");
    assert!(made[1].contains("vault") && made[1].contains("lock=true"), "{made:?}");
    assert_eq!(*objects.locker.calls.lock().unwrap(), vec!["get_lock", "unlock_exclusive"], "the lock is taken once and released after the work");

    assert_eq!(*identities.lookups.lock().unwrap(), vec![KEY], "the key is looked up before it is created");
    let created = identities.created.lock().unwrap();
    assert_eq!(created.len(), 1);
    let (parent, options) = &created[0];
    assert_eq!(parent, ROOT, "the key belongs to the root user");
    assert_eq!((options.access_key.as_str(), options.secret_key.as_str(), options.name.as_str()), (KEY, SECRET, "env-bootstrap"));
    assert_eq!(options.description, "created at first start from S3LITE_DEFAULT_ACCESS_KEY / S3LITE_DEFAULT_SECRET_KEY");
}

#[tokio::test]
async fn a_bucket_that_exists_is_left_alone_and_any_other_failure_stops_the_start_after_the_lock_is_released() {
    let spec = spec_of(&[(ENV_BUCKETS, "photos")]);
    let identities = Arc::new(StubIdentities::default());

    let existing = objects();
    *existing.make_bucket_error.lock().unwrap() = Some(anyhow::Error::new(BucketExists { bucket: "photos".to_string(), ..Default::default() }));
    run(&spec, &existing, &identities).await.unwrap();
    assert_eq!(existing.calls.lock().unwrap().len(), 2, "one lock, one attempt: nothing else is tried for a bucket that exists");
    assert_eq!(*existing.locker.calls.lock().unwrap(), vec!["get_lock", "unlock_exclusive"]);

    let failing = objects();
    *failing.make_bucket_error.lock().unwrap() = Some(anyhow::anyhow!("disk offline"));
    let error = run(&spec, &failing, &identities).await.unwrap_err().to_string();
    assert!(error.contains("photos") && error.contains("disk offline"), "{error}");
    assert_eq!(*failing.locker.calls.lock().unwrap(), vec!["get_lock", "unlock_exclusive"], "the lock is released on the failure too");
}

#[tokio::test]
async fn a_lock_that_cannot_be_taken_stops_the_start_before_anything_is_made() {
    let objects = Arc::new(StubObjects::new(StubLocker { refuse: true, ..Default::default() }));
    let identities = Arc::new(StubIdentities::default());
    let error = run(&full_spec(), &objects, &identities).await.unwrap_err().to_string();
    assert!(error.contains("cannot take the cluster lock") && error.contains("lock quorum lost"), "{error}");
    assert_eq!(objects.calls.lock().unwrap().len(), 1, "only the lock was asked for");
    assert_eq!(*objects.locker.calls.lock().unwrap(), vec!["get_lock"], "nothing was held, so nothing is released");
    assert!(identities.lookups.lock().unwrap().is_empty() && identities.created.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_access_key_that_exists_is_reported_as_it_is_and_never_touched() {
    let spec = spec_of(&[("S3LITE_DEFAULT_ACCESS_KEY", KEY), ("S3LITE_DEFAULT_SECRET_KEY", SECRET)]);
    // a service account of the root user with the same secret, then with another one
    for secret in [SECRET, "another-secret-2"] {
        let identities = Arc::new(StubIdentities::default());
        identities.keys.lock().unwrap().insert(KEY.to_string(), identity(ROOT, secret));
        run(&spec, &objects(), &identities).await.unwrap();
        assert!(identities.created.lock().unwrap().is_empty(), "an existing key is not created again (secret {secret})");
    }
    // a key of somebody else's is refused, never taken over
    let identities = Arc::new(StubIdentities::default());
    identities.keys.lock().unwrap().insert(KEY.to_string(), identity("", SECRET));
    let error = run(&spec, &objects(), &identities).await.unwrap_err().to_string();
    assert!(error.contains("refusing to modify it") && !error.contains(SECRET), "{error}");
    assert!(identities.created.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_lookup_that_fails_leaves_the_key_absent_and_a_creation_that_fails_stops_the_start() {
    let spec = spec_of(&[("S3LITE_DEFAULT_ACCESS_KEY", KEY), ("S3LITE_DEFAULT_SECRET_KEY", SECRET)]);
    // the identity store is not ready and the key is not cached: it is made
    let unreadable = Arc::new(StubIdentities { lookup_error: true, ..Default::default() });
    run(&spec, &objects(), &unreadable).await.unwrap();
    assert_eq!(unreadable.created.lock().unwrap().len(), 1);
    // an identity of the key that is not valid any more (expired, disabled) is still the key: it is not created again
    let identities = Arc::new(StubIdentities::default());
    let mut expired = identity(ROOT, SECRET);
    expired.credentials.status = "off".to_string();
    identities.keys.lock().unwrap().insert(KEY.to_string(), expired);
    run(&spec, &objects(), &identities).await.unwrap();
    assert!(identities.created.lock().unwrap().is_empty());
    // the store refuses the creation
    let readonly = Arc::new(StubIdentities { create_error: true, ..Default::default() });
    let error = run(&spec, &objects(), &readonly).await.unwrap_err().to_string();
    assert!(error.contains("cannot create access key") && error.contains("read only"), "{error}");
}

#[tokio::test]
async fn a_federated_deployment_refuses_the_bootstrap_before_the_lock_is_asked_for() {
    let (objects, identities) = (objects(), Arc::new(StubIdentities::default()));
    let mut env = BootstrapEnv::of(app());
    env.federated = true;
    let error = run_server_bootstrap(&full_spec(), objects.clone(), identities, env).await.unwrap_err().to_string();
    assert!(error.contains("bucket federation"), "{error}");
    assert!(objects.calls.lock().unwrap().is_empty());
}
