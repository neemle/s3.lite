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
mod tests;
