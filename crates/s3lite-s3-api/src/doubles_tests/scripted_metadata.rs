use super::*;

/// The bucket metadata system of the double: the stored configuration of a bucket, answered from a script and recorded
/// when a handler changes it. Every bucket configuration operation of this crate reads or writes it.
#[derive(Default)]
pub(crate) struct ScriptMetadata {
    pub(crate) delete_errors: Mutex<std::collections::HashMap<String, Error>>,
    /// Lets overlapping requests reach the replication configuration read before either returns.
    pub(crate) replication_read_gate: Option<Arc<tokio::sync::Barrier>>,
    pub(crate) after_replication_delete: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    pub(crate) calls: Mutex<Vec<String>>,
    /// When set, every read and every change of a configuration fails with this message.
    pub(crate) fail: Option<String>,
    /// When set, only a change of a configuration fails with this message; the reads still answer.
    pub(crate) write_fail: Option<String>,
    /// `get_object_lock_config` answers that the bucket has no object lock configuration at all (a bucket that was not
    /// created with object lock), instead of the scripted configuration.
    pub(crate) no_object_lock: bool,
    /// The instant a change of a configuration reports.
    pub(crate) updated_at: Timestamp,
    pub(crate) policy: Option<policy::BucketPolicy>,
    pub(crate) tags: Option<tags::Tags>,
    pub(crate) sse: Option<encryption::BucketSSEConfig>,
    pub(crate) cors_xml: Option<Vec<u8>>,
    pub(crate) cors: Option<cors::Config>,
    pub(crate) lifecycle: Option<lifecycle::Lifecycle>,
    pub(crate) lifecycle_on_disk: Option<Vec<u8>>,
    pub(crate) notification: Option<event::Config>,
    pub(crate) object_lock: Option<objectlock::Config>,
    /// The default object lock retention of the bucket, which the versioning guard reads before suspending.
    pub(crate) object_lock_retention: Option<objectlock::Retention>,
    pub(crate) versioning: Option<versioning::Versioning>,
    pub(crate) quota: Option<admin_types::BucketQuota>,
    pub(crate) replication: Option<replication::Config>,
    pub(crate) replication_missing: bool,
    pub(crate) replication_error: Option<String>,
    pub(crate) targets: Option<admin_types::BucketTargets>,
    pub(crate) cached_bucket: Option<BucketMetadata>,
    /// The changes a handler made here: (bucket, configuration file, the bytes it stored).
    pub(crate) written: Mutex<Vec<(String, String, Vec<u8>)>>,
    /// The complete bucket records accepted by the metadata store.
    pub(crate) saved: Mutex<Vec<BucketMetadata>>,
}

impl ScriptMetadata {
    /// The scripted configuration of one kind, with the instant it was stored.
    fn read<T: Clone>(&self, what: &str, scripted: &Option<T>) -> Result<(T, Timestamp)> {
        self.calls.lock().push(what.to_string());
        if let Some(why) = self.fail.clone() {
            return Err(anyhow!(why));
        }
        scripted.clone().map(|value| (value, self.updated_at)).ok_or_else(|| anyhow!("not scripted: {what}"))
    }
    /// The refusal a change of a configuration reports: `fail` breaks reads and writes alike, `write_fail` only a write.
    fn refusal(&self) -> Option<Error> {
        self.fail.clone().or_else(|| self.write_fail.clone()).map(|why| anyhow!(why))
    }
}

impl HubAny for ScriptMetadata {
    fn hub_as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn hub_into_any_arc(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync> {
        self
    }
}

#[async_trait]
impl BucketConfigDocuments for ScriptMetadata {
    async fn get_bucket_policy(&self, bucket: &str) -> Result<(Arc<policy::BucketPolicy>, Timestamp)> {
        self.read("get_bucket_policy", &self.policy).map(|(value, at)| (Arc::new(value), at))
    }
    async fn get_tagging_config(&self, bucket: &str) -> Result<(Arc<tags::Tags>, Timestamp)> {
        self.read("get_tagging_config", &self.tags).map(|(value, at)| (Arc::new(value), at))
    }
    async fn get_sse_config(&self, bucket: &str) -> Result<(Arc<encryption::BucketSSEConfig>, Timestamp)> {
        self.read("get_sse_config", &self.sse).map(|(value, at)| (Arc::new(value), at))
    }
    async fn get_cors_config_xml(&self, bucket: &str) -> Result<(Vec<u8>, Timestamp)> {
        self.calls.lock().push("get_cors_config_xml".to_string());
        if let Some(why) = &self.fail {
            return Err(anyhow!(why.clone()));
        }
        self.cors_xml.clone().map(|xml| (xml, self.updated_at)).ok_or_else(|| ConfigError::NotFound.into())
    }
    fn get_resident_cors_config(&self, bucket: &str) -> Result<(Arc<cors::Config>, Timestamp)> {
        self.calls.lock().push("get_resident_cors_config".into());
        if let Some(why) = self.fail.as_ref() {
            return Err(anyhow!(why.clone()));
        }
        match self.cors.as_ref() {
            Some(config) => Ok((Arc::new(config.clone()), self.updated_at)),
            None if self.cached_bucket.is_some() => Err(ConfigError::NotFound.into()),
            None => Err(anyhow!("bucket metadata is not resident for {bucket}")),
        }
    }
}

#[async_trait]
impl BucketConfigRules for ScriptMetadata {
    async fn get_lifecycle_config(&self, bucket: &str) -> Result<(Arc<lifecycle::Lifecycle>, Timestamp)> {
        self.read("get_lifecycle_config", &self.lifecycle).map(|(value, at)| (Arc::new(value), at))
    }
    async fn get_notification_config(&self, bucket: &str) -> Result<Option<Arc<event::Config>>> {
        self.calls.lock().push("get_notification_config".to_string());
        if let Some(why) = self.fail.clone() {
            return Err(anyhow!(why));
        }
        Ok(self.notification.clone().map(Arc::new))
    }
    async fn get_object_lock_config(&self, bucket: &str) -> Result<(Arc<objectlock::Config>, Timestamp)> {
        self.calls.lock().push("get_object_lock_config".to_string());
        if self.no_object_lock {
            return Err(Error::from(BucketObjectLockConfigNotFound { bucket: bucket.to_string(), ..Default::default() }));
        }
        if let Some(why) = self.fail.clone() {
            return Err(anyhow!(why));
        }
        self.object_lock.clone().map(|value| (Arc::new(value), self.updated_at)).ok_or_else(|| anyhow!("not scripted: get_object_lock_config"))
    }
    async fn get_versioning_config(&self, bucket: &str) -> Result<(Option<Arc<versioning::Versioning>>, Timestamp)> {
        self.calls.lock().push("get_versioning_config".to_string());
        if let Some(why) = self.fail.clone() {
            return Err(anyhow!(why));
        }
        Ok((self.versioning.clone().map(Arc::new), self.updated_at))
    }
    async fn get_quota_config(&self, ctx: &Ctx, bucket: &str) -> Result<(Option<Arc<admin_types::BucketQuota>>, Timestamp)> {
        self.calls.lock().push("get_quota_config".to_string());
        if let Some(why) = self.fail.clone() {
            return Err(anyhow!(why));
        }
        Ok((self.quota.clone().map(Arc::new), self.updated_at))
    }
}

#[async_trait]
impl BucketReplicationSources for ScriptMetadata {
    async fn get_replication_config(&self, ctx: &Ctx, bucket: &str) -> Result<(Arc<replication::Config>, Timestamp)> {
        if let Some(gate) = &self.replication_read_gate {
            gate.wait().await;
        }
        if let Some(why) = &self.replication_error {
            self.calls.lock().push("get_replication_config".into());
            return Err(anyhow!(why.clone()));
        }
        if self.replication_missing && self.fail.is_none() {
            self.calls.lock().push("get_replication_config".into());
            return Err(BucketReplicationConfigNotFound { bucket: bucket.into(), ..Default::default() }.into());
        }
        self.read("get_replication_config", &self.replication).map(|(value, at)| (Arc::new(value), at))
    }
    async fn get_bucket_targets_config(&self, bucket: &str) -> Result<Arc<admin_types::BucketTargets>> {
        self.read("get_bucket_targets_config", &self.targets).map(|(value, _)| Arc::new(value))
    }
    async fn get_config_from_disk(&self, ctx: &Ctx, bucket: &str) -> Result<BucketMetadata> {
        self.calls.lock().push("get_config_from_disk".to_string());
        let xml = self.lifecycle_on_disk.clone().ok_or_else(|| anyhow!("not scripted: the bucket metadata on the drives"))?;
        Ok(BucketMetadata { name: bucket.to_string(), lifecycle_config_xml: xml, ..Default::default() })
    }
    async fn created_at(&self, bucket: &str) -> Result<Timestamp> {
        self.calls.lock().push("created_at".to_string());
        Ok(self.updated_at)
    }
}

#[async_trait]
impl BucketConfigUpdates for ScriptMetadata {
    async fn update(&self, ctx: &Ctx, bucket: &str, config_file: &str, config_data: Vec<u8>) -> Result<Timestamp> {
        self.calls.lock().push(format!("update {bucket} {config_file}"));
        if let Some(why) = self.refusal() {
            return Err(anyhow!(why));
        }
        self.written.lock().push((bucket.to_string(), config_file.to_string(), config_data));
        Ok(self.updated_at)
    }
    async fn delete(&self, ctx: &Ctx, bucket: &str, config_file: &str) -> Result<Timestamp> {
        self.calls.lock().push(format!("delete {bucket} {config_file}"));
        if let Some(error) = self.delete_errors.lock().remove(config_file) {
            return Err(error);
        }
        if let Some(why) = self.refusal() {
            return Err(anyhow!(why));
        }
        self.written.lock().push((bucket.to_string(), config_file.to_string(), Vec::new()));
        if config_file == s3lite_services::cmd::BUCKET_REPLICATION_CONFIG
            && let Some(change) = self.after_replication_delete.lock().take()
        {
            change();
        }
        Ok(self.updated_at)
    }
    async fn update_and_parse_metadata(&self, ctx: &Ctx, change: BucketConfigChange<'_>) -> (BucketMetadataUpdate, Option<Error>) {
        self.calls.lock().push(format!("update_and_parse_metadata {} {}", change.bucket, change.file));
        if let Some(why) = self.refusal() {
            return (BucketMetadataUpdate::default(), Some(anyhow!(why)));
        }
        self.written.lock().push((change.bucket.to_string(), change.file.to_string(), change.data.clone()));
        (BucketMetadataUpdate { meta: BucketMetadata::default(), updated_at: self.updated_at, changed: true }, None)
    }
    async fn update_expiry_lc_config(&self, ctx: &Ctx, bucket: &str, exp_lc_config: Option<&str>, updated_at: Timestamp) -> Result<()> {
        self.calls.lock().push(format!("update_expiry_lc_config {bucket} {}", exp_lc_config.unwrap_or_default()));
        self.refusal().map_or(Ok(()), |why| Err(anyhow!(why)))
    }
}

#[async_trait]
impl BucketMetadataStore for ScriptMetadata {
    async fn save_metadata(&self, ctx: &Ctx, obj_api: &Arc<dyn ObjectLayer>, metadata: &mut BucketMetadata) -> Result<()> {
        self.calls.lock().push("save_metadata".to_string());
        if let Some(error) = self.refusal() {
            return Err(error);
        }
        self.saved.lock().push(metadata.clone());
        Ok(())
    }
    fn set(&self, bucket: &str, metadata: BucketMetadata) {
        self.calls.lock().push("set".to_string());
    }
    fn get_value(&self, bucket: &str) -> (BucketMetadata, Result<()>) {
        self.calls.lock().push("get_value".to_string());
        match self.cached_bucket.as_ref().filter(|metadata| metadata.name == bucket) {
            Some(metadata) => (metadata.clone(), Ok(())),
            None => (BucketMetadata::default(), Err(anyhow!("not scripted: the bucket metadata of the cache"))),
        }
    }
}

#[async_trait]
impl BucketMetadataRegistry for ScriptMetadata {
    async fn initialize(self: Arc<Self>, ctx: &Ctx, buckets: Vec<String>, obj_api: Option<Arc<dyn ObjectLayer>>) -> Result<()> {
        Err(anyhow!("not scripted: initialize"))
    }
    fn initialized(&self) -> bool {
        false
    }
    fn remove_entries(&self, buckets: &[String]) {}
    fn count(&self) -> usize {
        0
    }
}

impl BucketMetadataRefresh for ScriptMetadata {
    fn reset(&self) {}
}

/// The same double answers the versioning system: the data path asks whether a bucket (or one of its prefixes) is
/// versioned, and the versioning operation reads the whole stored configuration.
#[async_trait]
impl BucketVersioningQueries for ScriptMetadata {
    async fn enabled(&self, bucket: &str) -> bool {
        self.calls.lock().push("enabled".to_string());
        self.versioning.clone().is_some_and(|value| value.enabled())
    }
    async fn prefix_enabled(&self, bucket: &str, prefix: &str) -> bool {
        self.calls.lock().push(format!("prefix_enabled {prefix}"));
        self.versioning.clone().is_some_and(|value| value.prefix_enabled(prefix))
    }
    async fn suspended(&self, bucket: &str) -> bool {
        self.calls.lock().push("suspended".to_string());
        self.versioning.clone().is_some_and(|value| value.suspended())
    }
    async fn prefix_suspended(&self, bucket: &str, prefix: &str) -> bool {
        self.calls.lock().push(format!("prefix_suspended {prefix}"));
        self.versioning.clone().is_some_and(|value| value.prefix_suspended(prefix))
    }
    async fn get_value(&self, bucket: &str) -> Result<versioning::Versioning> {
        self.read("get_versioning_value", &self.versioning).map(|(value, _)| value)
    }
}

/// The same double answers the object lock system: the default retention of the bucket, which the write paths and the
/// versioning guard read.
#[async_trait]
impl BucketObjectLockQueries for ScriptMetadata {
    async fn get_value(&self, bucket_name: &str) -> Result<objectlock::Retention> {
        self.read("get_object_lock_retention", &self.object_lock_retention).map(|(value, _)| value)
    }
}
