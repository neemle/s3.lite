//! The applier of the first-start bootstrap over a fake of the server ports.
use super::*;
use crate::first_start::spec::Secret;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// Fake is an in-memory store plus a call log.
#[derive(Default)]
struct Fake {
    buckets: Mutex<BTreeMap<String, (bool, bool)>>,
    keys: Mutex<BTreeMap<String, (String, String)>>, // access key -> (parent, secret)
    calls: Mutex<Vec<String>>,
    lock_fails: bool,
    make_fails: bool,
    lookup_fails: bool,
    create_fails: bool,
}

#[async_trait]
impl BootstrapPorts for Fake {
    async fn lock(&self) -> Result<()> {
        self.calls.lock().unwrap().push("lock".into());
        if self.lock_fails {
            return Err(anyhow!("quorum lost"));
        }
        Ok(())
    }

    async fn unlock(&self) {
        self.calls.lock().unwrap().push("unlock".into());
    }

    async fn make_bucket(&self, bucket: &BucketSpec) -> Result<BucketOutcome> {
        if self.make_fails {
            return Err(anyhow!("disk offline"));
        }
        let mut buckets = self.buckets.lock().unwrap();
        if buckets.contains_key(&bucket.name) {
            return Ok(BucketOutcome::AlreadyExists);
        }
        buckets.insert(bucket.name.clone(), (bucket.versioning, bucket.object_lock));
        Ok(BucketOutcome::Created)
    }

    async fn key_state(&self, k: &AccessKeySpec) -> Result<KeyState> {
        if self.lookup_fails {
            return Err(anyhow!("store unreachable"));
        }
        Ok(match self.keys.lock().unwrap().get(&k.access_key) {
            None => KeyState::Absent,
            Some((parent, secret)) => KeyState::Present {
                parent: parent.clone(),
                secret_matches: secret == k.secret_key.expose(),
            },
        })
    }

    async fn create_key(&self, k: &AccessKeySpec, parent: &str) -> Result<()> {
        if self.create_fails {
            return Err(anyhow!("store read-only"));
        }
        let mut keys = self.keys.lock().unwrap();
        if keys.contains_key(&k.access_key) {
            return Err(anyhow!("taken"));
        }
        keys.insert(
            k.access_key.clone(),
            (parent.to_string(), k.secret_key.expose().to_string()),
        );
        Ok(())
    }
}

fn run<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(f)
}

fn bucket(name: &str, versioning: bool, object_lock: bool) -> BucketSpec {
    BucketSpec {
        name: name.into(),
        versioning,
        object_lock,
    }
}

fn key(ak: &str, sk: &str) -> AccessKeySpec {
    AccessKeySpec {
        access_key: ak.into(),
        secret_key: Secret::new(sk),
    }
}

fn spec() -> BootstrapSpec {
    BootstrapSpec {
        buckets: vec![bucket("photos", false, false), bucket("vault", true, true)],
        access_key: Some(key("appkey", "appsecret")),
    }
}

#[test]
fn first_start_creates_everything_under_the_lock() {
    let f = Fake::default();
    let report = run(apply(&spec(), "root", &f)).unwrap();
    assert_eq!(
        report,
        vec![
            ReportItem::BucketCreated("photos".into()),
            ReportItem::BucketCreated("vault".into()),
            ReportItem::KeyCreated("appkey".into())
        ]
    );
    assert_eq!(*f.calls.lock().unwrap(), vec!["lock", "unlock"]);
    assert_eq!(f.buckets.lock().unwrap()["vault"], (true, true));
    assert_eq!(f.keys.lock().unwrap()["appkey"].0, "root");
}

#[test]
fn restart_is_a_no_op_and_changes_nothing() {
    let f = Fake::default();
    run(apply(&spec(), "root", &f)).unwrap();
    let (buckets, k) = (f.buckets.lock().unwrap().clone(), f.keys.lock().unwrap().clone());
    let report = run(apply(&spec(), "root", &f)).unwrap();
    assert_eq!(
        report,
        vec![
            ReportItem::BucketExists("photos".into()),
            ReportItem::BucketExists("vault".into()),
            ReportItem::KeyExists("appkey".into())
        ]
    );
    assert_eq!(
        (buckets, k),
        (f.buckets.lock().unwrap().clone(), f.keys.lock().unwrap().clone())
    );
}

#[test]
fn existing_bucket_keeps_its_flags() {
    let f = Fake::default();
    f.buckets.lock().unwrap().insert("vault".into(), (false, false));
    run(apply(&spec(), "root", &f)).unwrap();
    assert_eq!(f.buckets.lock().unwrap()["vault"], (false, false));
}

#[test]
fn existing_key_with_other_secret_is_kept_and_reported() {
    let f = Fake::default();
    f.keys
        .lock()
        .unwrap()
        .insert("appkey".into(), ("root".into(), "rotated-secret".into()));
    let report = run(apply(&spec(), "root", &f)).unwrap();
    assert_eq!(report[2], ReportItem::KeyExistsWithOtherSecret("appkey".into()));
    assert_eq!(f.keys.lock().unwrap()["appkey"].1, "rotated-secret");
}

#[test]
fn key_owned_by_someone_else_aborts_and_is_not_modified() {
    let f = Fake::default();
    f.keys
        .lock()
        .unwrap()
        .insert("appkey".into(), ("".into(), "alice-secret".into()));
    let error = run(apply(&spec(), "root", &f)).unwrap_err().to_string();
    assert!(error.contains("not a service account of the root user"), "{error}");
    assert!(!error.contains("appsecret"));
    assert_eq!(
        f.keys.lock().unwrap()["appkey"],
        ("".to_string(), "alice-secret".to_string())
    );
    assert_eq!(*f.calls.lock().unwrap(), vec!["lock", "unlock"]);
}

#[test]
fn lock_failure_is_reported_and_nothing_is_created() {
    let f = Fake {
        lock_fails: true,
        ..Default::default()
    };
    let error = run(apply(&spec(), "root", &f)).unwrap_err().to_string();
    assert!(error.contains("cluster lock") && error.contains("quorum lost"), "{error}");
    assert!(f.buckets.lock().unwrap().is_empty());
    assert_eq!(*f.calls.lock().unwrap(), vec!["lock"]);
}

#[test]
fn make_bucket_failure_names_the_bucket_and_releases_the_lock() {
    let f = Fake {
        make_fails: true,
        ..Default::default()
    };
    let error = run(apply(&spec(), "root", &f)).unwrap_err().to_string();
    assert!(error.contains("\"photos\"") && error.contains("disk offline"), "{error}");
    assert_eq!(*f.calls.lock().unwrap(), vec!["lock", "unlock"]);
}

#[test]
fn empty_spec_takes_no_lock() {
    let f = Fake::default();
    assert!(run(apply(&BootstrapSpec::default(), "root", &f)).unwrap().is_empty());
    assert!(f.calls.lock().unwrap().is_empty());
}

#[test]
fn a_spec_of_buckets_only_creates_no_key() {
    let f = Fake::default();
    let only_buckets = BootstrapSpec { buckets: vec![bucket("photos", false, false)], access_key: None };
    assert_eq!(run(apply(&only_buckets, "root", &f)).unwrap(), vec![ReportItem::BucketCreated("photos".into())]);
    assert!(f.keys.lock().unwrap().is_empty());
}

#[test]
fn a_key_lookup_or_creation_that_fails_names_the_key_and_releases_the_lock() {
    let lookup = Fake { lookup_fails: true, ..Default::default() };
    let error = run(apply(&spec(), "root", &lookup)).unwrap_err().to_string();
    assert!(error.contains("cannot look up access key \"appkey\"") && error.contains("store unreachable"), "{error}");
    assert_eq!(lookup.calls.lock().unwrap().last().map(String::as_str), Some("unlock"));

    let creation = Fake { create_fails: true, ..Default::default() };
    let error = run(apply(&spec(), "root", &creation)).unwrap_err().to_string();
    assert!(error.contains("cannot create access key \"appkey\"") && error.contains("store read-only"), "{error}");
    assert!(!error.contains("appsecret"), "a secret is never part of a message");
    assert_eq!(creation.calls.lock().unwrap().last().map(String::as_str), Some("unlock"));
}
