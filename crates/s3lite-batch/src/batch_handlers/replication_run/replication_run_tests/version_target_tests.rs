use super::*;

// The same for a count the server refuses: zero workers is a pool no object of the job ever reaches.
pub(super) const NO_WORKERS_CHILD: &str = "S3LITE_BATCH_REPLICATION_NO_WORKERS_UNIT_CHILD";

pub(super) const NO_WORKERS_TEST: &str = "batch_handlers::replication_run::replication_run::replication_run_tests::a_run_of_a_server_configured_without_replication_workers_never_starts_an_attempt";

// The pool layer of a bucket whose version has copies in more than one pool. A replication copy asks the pool layer
// exactly one question, the version as all its copies describe it; every other question of the pool port is something
// a copy never asks, so the double answers it by failing the test that asked it.
pub(super) struct Pools {
    pub(super) logical: std::result::Result<ObjectInfo, &'static str>,
    pub(super) asked: std::sync::Mutex<Vec<String>>,
}

s3lite_service_core::impl_hub_any!(Pools);

#[async_trait::async_trait]
impl crate::PoolsMaintenance for Pools {
    async fn delete_all(&self, _: &Ctx, _: &str, _: &str) { unreachable!("a replication job removes no prefix of a pool") }
    async fn delete_bucket_on_peers(&self, _: &str) { unreachable!("a replication job deletes no bucket on a peer") }
    async fn sweep_purged_markers(&self, _: &Ctx) { unreachable!("a replication job sweeps no purge record of a pool") }
    async fn load_prefix_usage(&self, _: &tokio_util::sync::CancellationToken, _: &str) -> Result<std::collections::HashMap<String, u64>> {
        unreachable!("a replication job reads no prefix usage")
    }
}

#[async_trait::async_trait]
impl crate::PoolInventory for Pools {
    fn single_pool(&self) -> bool { unreachable!("a replication job asks nothing of the shape of the pools") }
    fn pool_count(&self) -> usize { unreachable!("a replication job asks nothing of the shape of the pools") }
    async fn storage_info(&self, _: &Ctx, _: bool) -> crate::StorageInfo { unreachable!("a replication job reads the disks of no pool") }
    fn clear_upload_id(&self, _: &str) -> Result<()> { unreachable!("a replication job clears no upload of a pool") }
    fn locate_drive(&self, _: &str) -> Option<(i32, i32, i32)> { unreachable!("a replication job locates no drive") }
}

#[async_trait::async_trait]
impl crate::PoolRebalanceControl for Pools {
    async fn init_rebalance_meta(&self, _: &Ctx, _: &[String]) -> Result<String> { unreachable!("a replication job starts no rebalance") }
    async fn is_rebalance_started(&self, _: &Ctx) -> bool { unreachable!("a replication job asks no rebalance") }
    fn stop_rebalance(&self) -> Result<()> { unreachable!("a replication job stops no rebalance") }
    async fn save_rebalance_stats(&self, _: &Ctx, _: usize, _: crate::RebalSaveOpts) -> Result<()> { unreachable!("a replication job saves no rebalance stats") }
    async fn load_rebalance_meta(&self, _: &Ctx) -> Result<()> { unreachable!("a replication job loads no rebalance meta") }
}

impl crate::PoolRebalanceRunner for Pools {
    fn start_rebalance(&self) { unreachable!("a replication job starts no rebalance") }
}

#[async_trait::async_trait]
impl crate::PoolDecommissionControl for Pools {
    async fn decommission(&self, _: &Ctx, _: &[i32]) -> Result<()> { unreachable!("a replication job decommissions no pool") }
    async fn decommission_cancel(&self, _: &Ctx, _: i32) -> Result<()> { unreachable!("a replication job cancels no decommission") }
    fn is_decommission_running(&self) -> bool { unreachable!("a replication job asks no decommission") }
    async fn status(&self, _: &Ctx, _: i32) -> Result<crate::PoolStatus> { unreachable!("a replication job asks the status of no pool") }
    async fn reload_pool_meta(&self, _: &Ctx) -> Result<()> { unreachable!("a replication job reloads no pool meta") }
}

#[async_trait::async_trait]
impl crate::TierRemoteOwnership for Pools {
    async fn delete_tier_tuple(&self, _: &Ctx, _: &str, _: &str, _: crate::TierRemoteTuple) -> Result<()> { unreachable!("a replication job removes no tier object") }
}

#[async_trait::async_trait]
impl crate::BatchRotatePools for Pools {
    async fn batch_authoritative_version(&self, _: &Ctx, _: &str, _: &str, _: ObjectInfo) -> Result<ObjectInfo> {
        unreachable!("a replication copy merges the version it opened, not a version it only statted")
    }

    async fn batch_authoritative_read(&self, _: &Ctx, bucket: &str, object: &str, _: ObjectInfo) -> Result<ObjectInfo> {
        self.asked.lock().unwrap().push(format!("{bucket}/{object}"));
        self.logical.clone().map_err(anyhow::Error::msg)
    }

    async fn batch_rotate_read(&self, _: &Ctx, _: &str, _: &str, _: crate::ObjectOptions) -> Result<Option<(ObjectInfo, i64)>> {
        unreachable!("a replication job rewrites no copy of a pool")
    }

    async fn open_pool_source(&self, _: usize, _: &str, _: &str, _: crate::ObjectOptions) -> Result<crate::GetObjectReader> {
        unreachable!("a replication copy reads the copy the object layer opened, not one named by a pool")
    }

    fn pool_is_moving(&self, _: usize) -> bool { unreachable!("a replication job asks no pool whether it is moving") }

    async fn copy_in_pool(&self, _: usize, _: &str, _: &str, _: ObjectInfo, _: crate::ObjectOptions, _: crate::ObjectOptions) -> Result<()> {
        unreachable!("a replication job copies nothing inside a pool")
    }
}

#[tokio::test]
pub(super) async fn a_pool_layer_that_cannot_merge_the_version_stops_the_copy_before_a_byte_is_sent() {
    let pools = Arc::new(Pools { logical: Err("the meta volume of the pool is down"), asked: std::sync::Mutex::new(Vec::new()) });
    let h = push_run(Vec::new(), &[("a.txt", "hello")]);
    h.app.infra.pools.svc_set(Some(pools.clone()));
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &version("a.txt", "v1", 5), 1, &stop).await;

    assert_eq!(*pools.asked.lock().unwrap(), vec!["photos/a.txt".to_string()], "the copy merges the version it opened with every copy the key has");
    let asked = h.far.requests();
    assert!(asked.iter().all(|asked| asked.method != "PUT"), "a version the pool layer cannot merge never reaches the target: {asked:?}");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 1), "the version the job could not describe is a failure, not a copy");
}

#[tokio::test]
pub(super) async fn a_version_whose_retention_date_the_server_cannot_read_is_not_copied() {
    let h = push_run_over(Vec::new(), &[("a.txt", "hello")], Arc::new(TestBatchPolicies { mapped: Some(allow_push_reads_with_retention()), ..Default::default() }), 1);
    h.store.opened.lock().unwrap().get_mut("a.txt").expect("the store holds the copy the job opens").user_defined
        .insert("x-amz-object-lock-retain-until-date".to_string(), "not-a-date".to_string());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &version("a.txt", "v1", 5), 1, &stop).await;

    let asked = h.far.requests();
    assert!(asked.iter().all(|asked| asked.method != "PUT"), "a version whose retention date cannot be read is never written at the target: {asked:?}");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 1), "a retention date the server cannot parse is a failure of the job, not a copy without retention: {info:?}");
}

// The header of one request as the far end received it ("" when it was not sent).
pub(super) fn header_of(asked: &Asked, name: &str) -> String {
    asked.headers.iter().find(|(sent, _)| sent.eq_ignore_ascii_case(name)).map(|(_, value)| value.clone()).unwrap_or_default()
}

// The requests of one method the far end was given, in order.
pub(super) fn asked_of(far: &Remote, method: &str) -> Vec<Asked> {
    far.requests().into_iter().filter(|asked| asked.method == method).collect()
}

// The same job pushing to an S3 service instead of to another s3.lite cluster.
pub(super) fn s3_target_definition() -> BatchJobReplicateV1 {
    let mut definition = push_definition();
    definition.target.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3;
    definition
}

// The removal of one version of a key, as the source bucket holds it.
pub(super) fn marker(name: &str, version_id: &str) -> ObjectInfo {
    ObjectInfo { name: name.to_string(), version_id: version_id.to_string(), delete_marker: true, mod_time: Timestamp::from_secs_nanos(1_700_000_000, 0), ..Default::default() }
}

// A key whose versions the source has purged: the target has to lose the whole key.
pub(super) fn purged(name: &str) -> ObjectInfo {
    ObjectInfo { name: name.to_string(), version_purge_status: VersionPurgeStatusType("COMPLETE".to_string()), mod_time: Timestamp::from_secs_nanos(1_700_000_000, 0), ..Default::default() }
}

// The version as the store describes a copy made of several parts: its ETag names the part count.
pub(super) fn stored_multipart(name: &str, version_id: &str, parts: &[(usize, i64)]) -> ObjectInfo {
    ObjectInfo { name: name.to_string(), version_id: version_id.to_string(), size: parts.iter().map(|(_, size)| *size).sum(), e_tag: "0123456789abcdef0123456789abcdef-2".to_string(), content_type: "application/octet-stream".to_string(), mod_time: Timestamp::from_secs_nanos(1_700_000_000, 0), parts: parts.iter().map(|(number, size)| ObjectPartInfo { number: *number, size: *size, actual_size: *size, ..Default::default() }).collect(), ..Default::default() }
}

// The reads of the bucket itself that a job needs before it touches a single object.
pub(super) fn allow_push_start() -> policy::Policy {
    let document = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:ListBucket","s3:ListBucketVersions"],"Resource":["arn:aws:s3:::photos"]},{"Effect":"Allow","Action":["s3:GetObject","s3:GetObjectVersion"],"Resource":["arn:aws:s3:::photos/*"]}]}"#;
    policy::Policy::unmarshal_json(document.as_bytes()).expect("a valid policy document")
}

// The run the pool would get when it starts this job now.
pub(super) async fn begun(h: &Harness) -> anyhow::Result<Option<ReplicationRun>> {
    ReplicationRun::begin(&h.run.replication, &Ctx::background(), h.store.clone(), h.run.job.clone(), h.app).await
}

#[tokio::test]
pub(super) async fn a_delete_marker_of_the_source_is_removed_at_the_target_under_its_version() {
    let h = push_run(Vec::new(), &[]);
    h.far.answer("DELETE", "", Reply::ok());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &marker("a.txt", "v9"), 1, &stop).await;

    let removed = asked_of(&h.far, "DELETE");
    assert_eq!(removed.len(), 1, "the removal of the version is repeated at the target: {removed:?}");
    assert_eq!(removed[0].uri, "https://target.example.com/archive/a.txt?versionId=v9", "the removal names the version it removes: {}", removed[0].uri);
    assert_eq!(header_of(&removed[0], "X-S3lite-Source-DeleteMarker"), "true", "the target keeps the removal as a marker of that version");
    assert_eq!(header_of(&removed[0], "X-Amz-Replication-Status"), "REPLICA", "the marker arrives as a replica, not as a user delete");
    assert_eq!(header_of(&removed[0], "X-S3lite-Source-Replication-Request"), "true", "the target is told this is replication");
    assert!(!header_of(&removed[0], "X-S3lite-Source-Mtime").is_empty(), "the target learns when the source removed the version");

    let info = h.run.progress.snapshot();
    assert_eq!((info.delete_markers, info.delete_markers_failed), (1, 0), "the removed marker is counted once");
    assert_eq!((info.objects, info.objects_failed), (0, 0), "a marker is not counted as a copied object");
}

#[tokio::test]
pub(super) async fn a_purged_key_of_the_source_is_removed_at_the_target_without_a_version() {
    let h = push_run(Vec::new(), &[]);
    h.far.answer("DELETE", "", Reply::ok());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &purged("old.txt"), 1, &stop).await;

    let removed = asked_of(&h.far, "DELETE");
    assert_eq!(removed.len(), 1, "a purged key is removed at the target too: {removed:?}");
    assert!(!removed[0].uri.contains("versionId="), "the source has no version left to name, so the whole key goes: {}", removed[0].uri);
    assert_eq!(header_of(&removed[0], "X-S3lite-Source-DeleteMarker"), "", "a purged key is really deleted at the target, no marker is left");
    assert_eq!(header_of(&removed[0], "X-Amz-Replication-Status"), "REPLICA", "the removal is still a replica write");

    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (1, 0), "a purged key counts as a done item, not as a marker");
    assert_eq!((info.delete_markers, info.delete_markers_failed), (0, 0), "the source held no marker for it");
}

#[tokio::test]
pub(super) async fn a_retry_of_a_delete_marker_leaves_it_alone_when_the_target_refuses_the_stat() {
    let h = push_run_over(Vec::new(), &[], Arc::new(TestBatchPolicies { mapped: Some(allow_push_reads()), ..Default::default() }), 2);
    h.far.only("HEAD", "", Reply::error(http::StatusCode::METHOD_NOT_ALLOWED, "MethodNotAllowed", "the target has no HEAD for a version"));
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &marker("a.txt", "v9"), 2, &stop).await;

    let asked = h.far.requests();
    assert_eq!(asked.iter().map(|asked| asked.method.as_str()).collect::<Vec<_>>(), vec!["GET", "HEAD"], "a retry asks the target one question and then stops: {asked:?}");
    assert_eq!(asked[1].uri, "https://target.example.com/archive/a.txt?versionId=v9", "the question names the version of the marker: {}", asked[1].uri);
    assert!(asked_of(&h.far, "DELETE").is_empty(), "a target that cannot answer the question is not written to");

    let info = h.run.progress.snapshot();
    assert_eq!((info.delete_markers, info.delete_markers_failed), (1, 0), "the marker is left as done: the target may already hold it");
}
