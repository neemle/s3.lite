use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::internal::bucket::lifecycle;

// lifecycleAllPools holds the versions of an object in all pools and their
// lifecycle events, see lifecycleEventsAllPools.
#[derive(Default)]
pub struct LifecycleAllPools {
    pub versions: Vec<ObjectInfo>,
    pub events: Vec<lifecycle::Event>,
    pub err: Option<s3lite_errkit::Shared>,
}

impl LifecycleAllPools {
// Reads the versions of the object in all pools, and what ILM decides on them.
    pub async fn load(pools: &ErasureServerPools, ctx: &Ctx, bucket: &str, object: &str) -> LifecycleAllPools {
        let (versions, events, error) = pools.lifecycle_events_all_pools(ctx, bucket, object).await;
        LifecycleAllPools { versions, events, err: error.map(s3lite_errkit::Shared::new) }
    }

// version returns the index of the version versionID.
    pub fn version(&self, version_id: &str) -> Option<usize> {
        self.versions.iter().position(|object_info| object_info.version_id == version_id || object_info.version_id.is_empty() && version_id == NULL_VERSION_ID)
    }

// protection returns the Object Lock state of the version versionID that
    // the evaluator decided on, to be checked against the state the set reads.
    pub fn protection(&self, version_id: &str) -> ObjectLockState {
        if version_id.is_empty() {
            return ObjectLockState::default();
        }
        self.version(version_id).map_or_else(ObjectLockState::default, |position| lifecycle_lock_state(&self.versions[position].user_defined))
    }

// The action ILM decided on the latest version.
    fn latest_action(&self) -> Option<lifecycle::Action> {
        self.events.first().map(|event| event.action)
    }

// expiryApplies returns nil when the ILM expiry that opts describe applies
    // to the versions. A missing version and a rejected expiry remain distinct:
    //   - an expiry of all versions (DeletePrefix) needs the latest version to
    //     expire with all versions;
    //   - a delete marker (no VersionID) hides the latest version, which has to
    //     expire;
    //   - a version (VersionID) has to expire by itself: a noncurrent version,
    //     or a delete marker without noncurrent versions.
    pub fn expiry_applies(&self, bucket: &str, object: &str, options: &ObjectOptions) -> Result<()> {
        if let Some(history_err) = &self.err {
            if is_err_read_quorum(history_err) {
                return Err(Error::new(InsufficientWriteQuorum { ..Default::default() }));
            }
            return Err(history_err.error());
        }
        let name = decode_dir_object(object);
        if options.delete_prefix {
            if self.latest_action().is_some_and(|action| action.delete_all()) {
                return Ok(());
            }
        } else if options.version_id.is_empty() {
            if self.latest_action().is_some_and(|action| action == lifecycle::DELETE_ACTION || action == lifecycle::DELETE_ALL_VERSIONS_ACTION) {
                return Ok(());
            }
        } else {
            return self.version_expiry_applies(bucket, &name, &options.version_id);
        }
        if !self.versions.is_empty() {
            return Err(anyhow::Error::new(LifecycleError::LifecycleNotApplicable));
        }
        Err(Error::new(ObjectNotFound { bucket: bucket.to_string(), object: name, ..Default::default() }))
    }

fn version_expiry_applies(&self, bucket: &str, name: &str, version_id: &str) -> Result<()> {
        let Some(position) = self.version(version_id) else {
            return Err(Error::new(VersionNotFound { bucket: bucket.to_string(), object: name.to_string(), version_id: version_id.to_string(), ..Default::default() }));
        };
        if self.events[position].action == lifecycle::DELETE_VERSION_ACTION {
            return Ok(());
        }
        Err(anyhow::Error::new(LifecycleError::LifecycleNotApplicable))
    }
}
