//! First-start bootstrap from environment variables (DOS-81): the applier.
//!
//! [`apply`] drives a validated [`BootstrapSpec`] through the narrow [`BootstrapPorts`] trait (cluster
//! lock, make bucket, access key lookup/creation). It is idempotent by construction: an existing bucket
//! or key is reported and left untouched, nothing is ever deleted or overwritten. The server adapter that
//! implements the ports over the object layer and IAM is `first_start::server`.
use super::spec::{AccessKeySpec, BootstrapSpec, BucketSpec, ENV_ACCESS_KEY};
use anyhow::{anyhow, Result};
use async_trait::async_trait;

/// Outcome of a make-bucket call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BucketOutcome {
    Created,
    AlreadyExists,
}

/// State of an access key in the IAM store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyState {
    Absent,
    /// Present: `parent` is the owning user ("" for a regular user), `secret_matches` compares the stored
    /// secret with the requested one.
    Present {
        parent: String,
        secret_matches: bool,
    },
}

/// ReportItem is one line of what the bootstrap did (or found). It never carries a secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReportItem {
    BucketCreated(String),
    BucketExists(String),
    KeyCreated(String),
    KeyExists(String),
    KeyExistsWithOtherSecret(String),
}

/// BootstrapPorts is what the applier needs from the running server.
#[async_trait]
pub trait BootstrapPorts: Send + Sync {
    /// lock takes the cluster-wide bootstrap lock (one holder in the whole deployment).
    async fn lock(&self) -> Result<()>;
    async fn unlock(&self);
    async fn make_bucket(&self, bucket: &BucketSpec) -> Result<BucketOutcome>;
    async fn key_state(&self, key: &AccessKeySpec) -> Result<KeyState>;
    /// create_key creates the key pair as a service account of `parent`; it must fail if the key exists.
    async fn create_key(&self, key: &AccessKeySpec, parent: &str) -> Result<()>;
}

/// apply creates what `spec` describes under the cluster lock. `root` is the root access key (the owner
/// of the extra key). The lock is released on every path.
pub(crate) async fn apply(spec: &BootstrapSpec, root: &str, ports: &dyn BootstrapPorts) -> Result<Vec<ReportItem>> {
    if spec.is_empty() {
        return Ok(Vec::new());
    }
    ports
        .lock()
        .await
        .map_err(|error| anyhow!("cannot take the cluster lock for the environment bootstrap: {error:#}"))?;
    let result = apply_locked(spec, root, ports).await;
    ports.unlock().await;
    result
}

async fn apply_locked(spec: &BootstrapSpec, root: &str, ports: &dyn BootstrapPorts) -> Result<Vec<ReportItem>> {
    let mut report = Vec::new();
    for bucket in &spec.buckets {
        report.push(apply_bucket(ports, bucket).await?);
    }
    if let Some(key) = &spec.access_key {
        report.push(apply_key(ports, key, root).await?);
    }
    Ok(report)
}

async fn apply_bucket(ports: &dyn BootstrapPorts, bucket: &BucketSpec) -> Result<ReportItem> {
    let outcome = ports
        .make_bucket(bucket)
        .await
        .map_err(|error| anyhow!("cannot create default bucket {:?}: {:#}", bucket.name, error))?;
    Ok(match outcome {
        BucketOutcome::Created => ReportItem::BucketCreated(bucket.name.clone()),
        BucketOutcome::AlreadyExists => ReportItem::BucketExists(bucket.name.clone()),
    })
}

async fn apply_key(ports: &dyn BootstrapPorts, key: &AccessKeySpec, root: &str) -> Result<ReportItem> {
    let name = key.access_key.clone();
    let state = ports
        .key_state(key)
        .await
        .map_err(|error| anyhow!("cannot look up access key {name:?}: {error:#}"))?;
    match state {
        KeyState::Absent => {
            ports
                .create_key(key, root)
                .await
                .map_err(|error| anyhow!("cannot create access key {name:?}: {error:#}"))?;
            Ok(ReportItem::KeyCreated(name))
        }
        KeyState::Present { parent, secret_matches } if parent == root => Ok(if secret_matches {
            ReportItem::KeyExists(name)
        } else {
            ReportItem::KeyExistsWithOtherSecret(name)
        }),
        KeyState::Present { .. } => Err(anyhow!(
            "{ENV_ACCESS_KEY}: access key {name:?} already exists and is not a service account of the root user; refusing to modify it"
        )),
    }
}

#[cfg(test)]
mod tests {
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
            Ok(match self.keys.lock().unwrap().get(&k.access_key) {
                None => KeyState::Absent,
                Some((parent, secret)) => KeyState::Present {
                    parent: parent.clone(),
                    secret_matches: secret == k.secret_key.expose(),
                },
            })
        }

        async fn create_key(&self, k: &AccessKeySpec, parent: &str) -> Result<()> {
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
}
