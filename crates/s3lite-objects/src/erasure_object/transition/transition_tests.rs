use super::*;
use crate::object_version_revision_tests::object_info;
use crate::restore_generation_tests::{erasure_set, erasure_set_with_version, missing_version, object_upload::hello_body};
use s3lite_ctx::Ctx;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_time::Timestamp;
use std::io::Cursor;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};
use tokio::io::{AsyncRead, AsyncReadExt};

mod outcomes;
mod upload_failures;

type Reader = Box<dyn AsyncRead + Unpin + Send>;

struct UploadedObject {
    name: String,
    bytes: Vec<u8>,
    metadata: HashMap<String, String>,
}

#[derive(Default)]
struct MemoryTier {
    refuse_upload: bool,
    // A tier whose stream breaks mid-body keeps the bytes it actually received.
    partial_upload: bool,
    objects: Mutex<Vec<UploadedObject>>,
}

#[async_trait::async_trait]
impl WarmBackend for MemoryTier {
    async fn put(&self, _: &str, _: Reader, _: i64) -> Result<RemoteVersionID> {
        panic!("the transition uses the metadata-aware tier put")
    }

    async fn put_with_meta(&self, object: &str, mut reader: Reader, length: i64, metadata: HashMap<String, String>) -> Result<RemoteVersionID> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        if !self.partial_upload {
            assert_eq!(bytes.len() as i64, length);
        }
        if self.refuse_upload {
            return Err(anyhow!("the remote tier cannot accept writes"));
        }
        self.objects.lock().unwrap().push(UploadedObject { name: object.into(), bytes, metadata });
        Ok(RemoteVersionID("remote-revision-1".into()))
    }

    async fn get_value(&self, name: &str, version: RemoteVersionID, options: WarmBackendGetOpts) -> Result<Reader> {
        assert_eq!(version.0, "remote-revision-1");
        let uploaded = self.objects.lock().unwrap();
        let entry = uploaded.iter().find(|entry| entry.name == name).expect("the transitioned object");
        let start = usize::try_from(options.start_offset).unwrap();
        let end = if options.length == 0 {
            entry.bytes.len()
        } else {
            start + usize::try_from(options.length).unwrap()
        };
        Ok(Box::new(Cursor::new(entry.bytes[start..end].to_vec())))
    }

    async fn remove_entries(&self, _: &str, _: RemoteVersionID) -> Result<()> {
        panic!("the transition does not remove a remote object")
    }

    async fn in_use(&self) -> Result<bool> {
        panic!("this test does not configure the tier")
    }
}

#[derive(Default)]
struct TransitionServices {
    tier: Arc<MemoryTier>,
    events: Mutex<Vec<EventArgs>>,
    // Set once the archive configuration is removed while an archived object is still on the drive.
    tier_removed: AtomicBool,
}

s3lite_service_core::impl_hub_any!(TransitionServices);

#[async_trait::async_trait]
impl TierLookup for TransitionServices {
    fn empty(&self) -> bool { false }
    fn tier_type(&self, name: &str) -> String {
        assert_eq!(name, "archive");
        "s3".into()
    }
    fn list_tiers(&self) -> Vec<admin_types::TierConfig> { panic!("unexpected tier listing") }
    fn is_tier_valid(&self, name: &str) -> bool {
        name == "archive" && !self.tier_removed.load(Ordering::SeqCst)
    }
    async fn get_driver(&self, _: &Ctx, name: &str) -> Result<Arc<dyn WarmBackend>> {
        if !self.is_tier_valid(name) {
            return Err(anyhow!("tier {name} does not exist"));
        }
        Ok(self.tier.clone())
    }
}

#[async_trait::async_trait]
impl TierConfigEditing for TransitionServices {
    async fn add_entry(&self, _: &Ctx, _: admin_types::TierConfig, _: bool) -> Result<()> {
        panic!("unexpected tier configuration change")
    }
    async fn edit(&self, _: &Ctx, _: &str, _: admin_types::TierCreds) -> Result<()> {
        panic!("unexpected tier configuration change")
    }
    async fn remove_entries(&self, _: &Ctx, _: &str, _: bool) -> Result<()> {
        panic!("unexpected tier configuration change")
    }
    async fn verify(&self, _: &Ctx, _: &str) -> Result<()> {
        panic!("unexpected tier verification")
    }
    async fn save(&self, _: &Ctx, _: &dyn ObjectLayer) -> Result<()> {
        panic!("unexpected tier configuration save")
    }
}

#[async_trait::async_trait]
impl TierConfigReloading for TransitionServices {
    async fn reload(&self, _: &Ctx, _: &dyn ObjectLayer) -> Result<()> {
        panic!("unexpected tier configuration reload")
    }
    fn refreshed_at(&self) -> Timestamp { panic!("unexpected refresh time lookup") }
    async fn initialize(self: Arc<Self>, _: &Ctx, _: Arc<dyn ObjectLayer>) -> Result<()> {
        panic!("unexpected tier manager startup")
    }
}

impl NotificationTargets for TransitionServices {
    fn target_list(&self) -> Arc<event::TargetList> { panic!("unexpected notification target listing") }
    fn targets(&self) -> Vec<Arc<dyn event::Target>> { panic!("unexpected notification target listing") }
    fn get_arn_list(&self) -> Vec<String> { panic!("unexpected notification target listing") }
    fn init_bucket_targets(&self) -> Result<()> { panic!("unexpected notification worker startup") }
}

impl NotificationRules for TransitionServices {
    fn set(&self, _: &str, _: &BucketMetadata) { panic!("unexpected notification configuration change") }
    fn add_rules_map(&self, _: &str, _: event::RulesMap) { panic!("unexpected notification configuration change") }
    fn remove_notification(&self, _: &str) { panic!("unexpected notification configuration change") }
    fn remove_all_bucket_targets(&self) { panic!("unexpected notification configuration change") }
    fn deliver_entry(&self, args: EventArgs) { self.events.lock().unwrap().push(args); }
}

fn install_services(set: &ErasureObjects, services: &Arc<TransitionServices>) {
    let deps = &set.deps;
    deps.tiers.tier_config_mgr.svc_set(Some(services.clone()));
    deps.notify.event_notifier.svc_set(Some(services.clone()));
    let lifecycle = new_lifecycle_sys_over(&deps.buckets.bucket_metadata_sys, deps.tele, deps.host);
    deps.ilm.set_lifecycle_sys(Arc::from(lifecycle));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_tier_upload_receives_the_whole_local_object_and_its_original_name() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let versioned = ObjectOptions { versioned: true, ..Default::default() };
    let written = set.put_object("reports", "report.csv", &mut hello_body(), versioned).await.unwrap();
    let mut options = ObjectOptions { versioned: true, version_id: written.version_id, m_time: written.mod_time, ..Default::default() };
    options.transition.e_tag = written.e_tag;
    options.transition.tier = "archive".into();
    let tier = Arc::new(MemoryTier::default());
    let transition = Transition { erasure_objects: &set, bucket: "reports", object: "report.csv", options: &options, tier_driver: tier.clone() };

    let (info, metadata, disks) = transition.load_current().await.unwrap().unwrap();
    let version = transition.upload(&info, metadata, disks, "archive-key").await.unwrap();
    assert_eq!(version, "remote-revision-1");
    let objects = tier.objects.lock().unwrap();
    let [stored] = objects.as_slice() else { panic!("one archived object") };
    assert_eq!(stored.name, "archive-key");
    assert_eq!(stored.bytes, b"hello");
    assert_eq!(stored.metadata["name"], "report.csv");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tier_rejecting_an_upload_leaves_the_local_revision_readable() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let versioned = ObjectOptions { versioned: true, ..Default::default() };
    let written = set.put_object("reports", "report.csv", &mut hello_body(), versioned).await.unwrap();
    let mut options = ObjectOptions { versioned: true, version_id: written.version_id, m_time: written.mod_time, ..Default::default() };
    options.transition.e_tag = written.e_tag;
    options.transition.tier = "archive".into();
    let tier = Arc::new(MemoryTier { refuse_upload: true, ..Default::default() });
    let transition = Transition { erasure_objects: &set, bucket: "reports", object: "report.csv", options: &options, tier_driver: tier.clone() };
    let (info, metadata, disks) = transition.load_current().await.unwrap().unwrap();

    let error = transition.upload(&info, metadata, disks, "archive-key").await.unwrap_err();
    assert_eq!(error.to_string(), "the remote tier cannot accept writes");
    assert!(tier.objects.lock().unwrap().is_empty());
    let mut local = set.get_object_n_info(ObjectRef::new("reports", "report.csv"), None, &::http::HeaderMap::new(), options.clone()).await.unwrap();
    let mut contents = Vec::new();
    local.reader.read_to_end(&mut contents).await.unwrap();
    assert_eq!(contents, b"hello");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_queued_transition_preserves_the_local_copy_if_the_tier_is_removed_or_refuses_the_upload() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let services = Arc::new(TransitionServices {
        tier: Arc::new(MemoryTier { refuse_upload: true, ..Default::default() }),
        ..Default::default()
    });
    install_services(&set, &services);
    let versioned = ObjectOptions { versioned: true, ..Default::default() };
    let written = set.put_object("reports", "report.csv", &mut hello_body(), versioned.clone()).await.unwrap();
    let mut options = ObjectOptions {
        version_id: written.version_id,
        m_time: written.mod_time,
        ..versioned
    };
    options.transition.e_tag = written.e_tag;
    options.transition.tier = "retired".into();

    let error = set.transition_object("reports", "report.csv", options.clone()).await.unwrap_err();
    assert_eq!(error.to_string(), "tier retired does not exist");

    options.transition.tier = "archive".into();
    let error = set.transition_object("reports", "report.csv", options.clone()).await.unwrap_err();
    assert_eq!(error.to_string(), "the remote tier cannot accept writes");
    assert!(services.tier.objects.lock().unwrap().is_empty());
    assert!(services.events.lock().unwrap().is_empty());

    let mut local = set
        .get_object_n_info(ObjectRef::new("reports", "report.csv"), None, &::http::HeaderMap::new(), options)
        .await
        .unwrap();
    let mut contents = Vec::new();
    local.reader.read_to_end(&mut contents).await.unwrap();
    assert_eq!(contents, b"hello");
}

#[tokio::test]
async fn a_completed_transition_is_idempotent_and_an_older_queued_revision_is_refused() {
    let mut info = object_info();
    info.transition_status = lifecycle::TRANSITION_COMPLETE.into();
    info.transition_tier = "archive".into();
    info.transitioned_obj_name = "archive-key".into();
    info.transition_version_id = "remote-revision-1".into();
    info.metadata.insert("etag".into(), "5d41402abc4b2a76b9719d911017c592".into());
    let set = erasure_set_with_version(&info);
    let mut options = ObjectOptions { versioned: true, version_id: info.version_id.clone(), m_time: info.mod_time, ..Default::default() };
    options.transition.e_tag = extract_e_tag(&info.metadata);
    options.transition.tier = "archive".into();
    let tier = Arc::new(MemoryTier::default());
    let transition = Transition { erasure_objects: &set, bucket: "reports", object: "report.csv", options: &options, tier_driver: tier.clone() };
    transition.run().await.unwrap();
    assert!(tier.objects.lock().unwrap().is_empty());

    let mut older = options.clone();
    older.m_time = options.m_time - std::time::Duration::from_secs(60);
    let transition = Transition { options: &older, ..transition };
    let error = transition.run().await.unwrap_err();
    assert!(is_err_object_not_found(&error), "{error:#}");
    assert!(tier.objects.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_completed_transition_reads_ranges_from_the_remote_version() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let services = Arc::new(TransitionServices::default());
    install_services(&set, &services);
    let versioned = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    let stored = set
        .put_object("reports", "report.csv", &mut hello_body(), versioned.clone())
        .await
        .unwrap();
    let mut transition = ObjectOptions {
        version_id: stored.version_id,
        m_time: stored.mod_time,
        ..versioned
    };
    transition.transition.e_tag = stored.e_tag;
    transition.transition.tier = "archive".into();
    set.transition_object("reports", "report.csv", transition.clone())
        .await
        .unwrap();
    set.transition_object("reports", "report.csv", transition.clone())
        .await
        .unwrap();

    {
        let events = services.events.lock().unwrap();
        let [notification] = events.as_slice() else {
            panic!("one transition event")
        };
        assert_eq!(notification.event_name, event::OBJECT_TRANSITION_COMPLETE);
        assert_eq!(notification.object.version_id, transition.version_id);
        assert_eq!(notification.object.transitioned_object.tier, "archive");
        let archive = services.tier.objects.lock().unwrap();
        let [stored] = archive.as_slice() else {
            panic!("one remote version")
        };
        assert_eq!(stored.name, notification.object.transitioned_object.name);
        assert_eq!(stored.metadata["name"], "report.csv");
        assert_eq!(stored.bytes, b"hello");
    }
    let range = parse_request_range_spec("bytes=1-3").unwrap();
    let mut reader = set
        .get_object_n_info(
            ObjectRef::new("reports", "report.csv"),
            Some(&range),
            &::http::HeaderMap::new(),
            transition,
        )
        .await
        .unwrap();
    assert_eq!(reader.obj_info.transitioned_object.version_id, "remote-revision-1");
    let mut retrieved = Vec::new();
    reader.reader.read_to_end(&mut retrieved).await.unwrap();
    assert_eq!(retrieved, b"ell");
    reader.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn transition_migrates_a_legacy_version_before_archiving_its_bytes() {
    use crate::erasure_object::local_drive_tests::DriveDirectory;
    use s3lite_types::domain::types::get_sha256_hash;

    let object = ObjectRef::new("reports", "report.csv");
    let content = b"quantity,price\n3,28\n";
    let size = content.len();
    let at = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let erasure = new_file_info(object.object, 2, 2).erasure;
    let ctx = Ctx::background();
    let coder = new_erasure(&ctx, 2, 2, erasure.block_size).unwrap();
    let shards = coder.encode_data(&ctx, content).unwrap();
    let distribution = erasure.distribution.iter().map(usize::to_string).collect::<Vec<_>>().join(",");
    let block_size = erasure.block_size;
    let etag = s3lite_types::domain::types::get_md5_hash(content);
    let mut drives = Vec::new();
    let mut disks = Vec::new();
    for index in erasure.distribution {
        let (directory, disk) = DriveDirectory::create_with_distribution(object.bucket, "CRCMOD");
        std::fs::create_dir_all(directory.0.join(SysDirs::standard().tmp())).unwrap();
        let path = directory.0.join(object.bucket).join(object.object);
        std::fs::create_dir(&path).unwrap();
        let shard = &shards[index - 1];
        std::fs::write(path.join("part.1"), shard).unwrap();
        let checksum = get_sha256_hash(shard);
        let legacy = format!(
            r#"{{
                "version":"1.0.1","format":"xl","stat":{{"size":{size},"modTime":"2023-11-14T22:13:20Z"}},
                "erasure":{{"algorithm":"klauspost/reedsolomon/vandermonde","data":2,"parity":2,
                           "blockSize":{block_size},"index":{index},"distribution":[{distribution}],
                           "checksum":[{{"name":"part.1","algorithm":"sha256","hash":"{checksum}"}}]}},
                "s3lite":{{"release":"RELEASE.2021-12-10T23-03-39Z"}},
                "meta":{{"content-type":"text/csv","etag":"{etag}"}},
                "parts":[{{"number":1,"size":{size},"actualSize":{size}}}]
            }}"#
        );
        std::fs::write(path.join(XL_STORAGE_FORMAT_FILE_V1), legacy).unwrap();
        drives.push(directory);
        disks.push(Some(disk));
    }
    let endpoints: Vec<_> = disks.iter().flatten().map(|disk| disk.endpoint()).collect();
    let mut set = erasure_set(disks);
    set.get_endpoints = Arc::new(move || endpoints.clone());
    let services = Arc::new(TransitionServices::default());
    install_services(&set, &services);
    let before = set.get_object_info(object.bucket, object.object, ObjectOptions::default()).await.unwrap();
    assert!(before.legacy);
    assert_eq!(before.mod_time, at);
    let mut options = ObjectOptions { m_time: at, ..Default::default() };
    options.transition.tier = "archive".into();
    options.transition.e_tag = etag;
    set.transition_object(object.bucket, object.object, options).await.unwrap();

    let after = set.get_object_info(object.bucket, object.object, ObjectOptions::default()).await.unwrap();
    assert!(!after.legacy);
    assert!(after.is_remote());
    assert_eq!(after.transitioned_object.version_id, "remote-revision-1");
    let remote = services.tier.objects.lock().unwrap();
    let [stored] = remote.as_slice() else { panic!("one remote object") };
    assert_eq!(stored.bytes, content);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_archived_object_whose_tier_configuration_is_gone_cannot_be_read() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let services = Arc::new(TransitionServices::default());
    install_services(&set, &services);
    let versioned = ObjectOptions { versioned: true, ..Default::default() };
    let stored = set.put_object("reports", "report.csv", &mut hello_body(), versioned.clone()).await.unwrap();
    let mut read = ObjectOptions { version_id: stored.version_id, m_time: stored.mod_time, ..versioned };
    read.transition.e_tag = stored.e_tag;
    read.transition.tier = "archive".into();
    set.transition_object("reports", "report.csv", read.clone()).await.unwrap();

    // The owner removes the archive configuration; the version on the drive stays archived.
    services.tier_removed.store(true, Ordering::SeqCst);

    let error = match set.get_object_n_info(ObjectRef::new("reports", "report.csv"), None, &::http::HeaderMap::new(), read).await {
        Ok(_) => panic!("the archived version must not be served"),
        Err(error) => error,
    };
    assert_eq!(error.to_string(), "transition storage class not configured: tier archive does not exist", "the read names the tier that no longer exists instead of serving bytes it cannot reach");
}
