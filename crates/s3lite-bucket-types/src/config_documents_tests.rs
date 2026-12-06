//! The documents of the configuration store and of the bucket metadata, over one scripted store that every test of this file reuses.
use async_trait::async_trait;
use crate::{
    BUCKET_QUOTA_CONFIG_FILE, BUCKET_VERSIONING_CONFIG, BucketObjectLockQueries, ObjectDeleter, ObjectIO, ConfigProbe, adopt_bucket_created, apply_bucket_config,
    bucket_config_payload, check_config, check_object_locked_for_overwrite, delete_config, read_config, replicated_bucket_config, save_config,
};
use crate::new_bucket_metadata;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_ports::ports::object::{ObjectRef, ReadRequest};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{ObjectExistsAsDirectory, ObjectInfo, ObjectNotFound};
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use std::io::ErrorKind;
use std::collections::HashMap;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, ReadBuf};
use tokio_util::sync::CancellationToken;

/// What the store answers to a read.
enum Read {
    Body(Vec<u8>),
    Missing,
    Fails,
    BrokenBody,
    ExistsAsDirectory,
}

struct BrokenBody;

impl AsyncRead for BrokenBody {
    fn poll_read(self: Pin<&mut Self>, _: &mut Context<'_>, _: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Err(std::io::Error::new(ErrorKind::BrokenPipe, "the body breaks")))
    }
}

/// A store whose reads, writes and deletes answer as told.
struct Store {
    dirs: SysDirs,
    read: Read,
    write_fails: bool,
    delete_fails: bool,
    /// The delete answers that there is no such configuration.
    delete_finds_nothing: bool,
    puts: Arc<Mutex<Vec<RecordedPut>>>,
    events: Arc<Mutex<Vec<StoreEvent>>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum StoreEvent {
    Put(String),
    Delete(String),
}

#[derive(Clone, Debug)]
struct RecordedPut {
    bucket: String,
    object: String,
    max_parity: bool,
    body: Vec<u8>,
}

impl Store {
    fn new(read: Read) -> Store {
        Store {
            dirs: SysDirs::standard(), read, write_fails: false, delete_fails: false, delete_finds_nothing: false,
            puts: Arc::default(), events: Arc::default(),
        }
    }
}

#[async_trait]
impl ObjectIO for Store {
    fn store_sys_dirs(&self) -> &SysDirs {
        &self.dirs
    }
    async fn get_object_n_info(&self, _: &CancellationToken, object: ObjectRef<'_>, _: ReadRequest, _: ObjectOptions) -> anyhow::Result<GetObjectReader> {
        let reader: Box<dyn AsyncRead + Send + Unpin> = match &self.read {
            Read::Body(body) => Box::new(std::io::Cursor::new(body.clone())),
            Read::BrokenBody => Box::new(BrokenBody),
            Read::Missing => return Err(ObjectNotFound { bucket: object.bucket.to_string(), object: object.object.to_string(), ..Default::default() }.into()),
            Read::Fails => return Err(anyhow::anyhow!("the drives do not answer")),
            Read::ExistsAsDirectory => return Err(ObjectExistsAsDirectory { bucket: object.bucket.to_string(), object: object.object.to_string(), ..Default::default() }.into()),
        };
        Ok(GetObjectReader { reader, obj_info: ObjectInfo::default(), clean_up_fns: Vec::new(), once: std::sync::Once::new() })
    }
    async fn put_object(&self, _: &CancellationToken, object: ObjectRef<'_>, reader: &mut PutObjReader, options: ObjectOptions) -> anyhow::Result<ObjectInfo> {
        if self.write_fails {
            return Err(anyhow::anyhow!("the write fails"));
        }
        let mut body = Vec::new();
        let mut source = reader.reader.as_ref().expect("the hash reader").as_ref();
        std::io::Read::read_to_end(&mut source, &mut body)?;
        self.puts.lock().unwrap().push(RecordedPut {
            bucket: object.bucket.to_string(),
            object: object.object.to_string(),
            max_parity: options.max_parity,
            body,
        });
        self.events.lock().unwrap().push(StoreEvent::Put(object.object.to_string()));
        Ok(ObjectInfo::default())
    }
}

#[async_trait]
impl ConfigProbe for Store {
    fn probe_sys_dirs(&self) -> &SysDirs {
        &self.dirs
    }
    async fn probe_object_info(&self, _: &Ctx, bucket: &str, object: &str, _: ObjectOptions) -> anyhow::Result<ObjectInfo> {
        match &self.read {
            Read::Missing => Err(ObjectNotFound { bucket: bucket.to_string(), object: object.to_string(), ..Default::default() }.into()),
            Read::Fails => Err(anyhow::anyhow!("the drives do not answer")),
            _ => Ok(ObjectInfo::default()),
        }
    }
}

#[async_trait]
impl ObjectDeleter for Store {
    fn store_sys_dirs(&self) -> &SysDirs {
        &self.dirs
    }
    async fn delete_object(&self, _: &Ctx, _: &str, object: &str, _: ObjectOptions) -> anyhow::Result<ObjectInfo> {
        self.events.lock().unwrap().push(StoreEvent::Delete(object.to_string()));
        if self.delete_finds_nothing {
            return Err(s3lite_etcd::cmd::ConfigError::NotFound.into());
        }
        if self.delete_fails { Err(anyhow::anyhow!("the delete fails")) } else { Ok(ObjectInfo::default()) }
    }
}

#[tokio::test]
async fn a_document_is_read_saved_and_deleted_and_each_failure_is_told_apart() {
    let ctx = Ctx::background();
    assert_eq!(read_config(&ctx, &Store::new(Read::Body(b"document".to_vec())), "f").await.unwrap(), b"document");
    let missing = read_config(&ctx, &Store::new(Read::Missing), "f").await.unwrap_err();
    assert!(s3lite_errkit::has(&missing, &s3lite_etcd::cmd::ConfigError::NotFound), "an absent object is an absent configuration");
    let empty = read_config(&ctx, &Store::new(Read::Body(Vec::new())), "f").await.unwrap_err();
    assert!(s3lite_errkit::has(&empty, &s3lite_etcd::cmd::ConfigError::NotFound), "and so is an empty one");
    assert!(read_config(&ctx, &Store::new(Read::Fails), "f").await.unwrap_err().to_string().contains("do not answer"));
    assert!(read_config(&ctx, &Store::new(Read::BrokenBody), "f").await.unwrap_err().to_string().contains("breaks"));

    save_config(&ctx, &Store::new(Read::Missing), "f", b"document").await.unwrap();
    let refused = Store { write_fails: true, ..Store::new(Read::Missing) };
    assert!(save_config(&ctx, &refused, "f", b"document").await.unwrap_err().to_string().contains("write fails"));
    delete_config(&ctx, &Store::new(Read::Missing), "f").await.unwrap();
    let refused = Store { delete_fails: true, ..Store::new(Read::Missing) };
    assert!(delete_config(&ctx, &refused, "f").await.unwrap_err().to_string().contains("delete fails"));
}

#[test]
fn a_bad_quota_document_is_refused_and_an_update_only_document_that_is_empty_changes_nothing() {
    assert!(bucket_config_payload("b", BUCKET_QUOTA_CONFIG_FILE, b"not json".to_vec(), false).is_err());
    let mut metadata = new_bucket_metadata("b");
    metadata.created = Timestamp::from_secs_nanos(1000, 0);
    let at = Timestamp::from_secs_nanos(2000, 0);
    assert!(!apply_bucket_config(&mut metadata, BUCKET_VERSIONING_CONFIG, Vec::<u8>::new(), at).unwrap(), "an empty update of the versioning is no update");
    assert!(apply_bucket_config(&mut metadata, BUCKET_QUOTA_CONFIG_FILE, b"not json".to_vec(), at).is_err(), "the incoming document does not parse");
    // the stored document does not parse either: the comparison with it fails
    let (stored, _) = replicated_bucket_config(&mut metadata, BUCKET_QUOTA_CONFIG_FILE);
    *stored.expect("the quota is a replicated configuration") = b"not json".to_vec();
    let valid = br#"{"quota":1,"quotatype":"hard"}"#.to_vec();
    assert!(apply_bucket_config(&mut metadata, BUCKET_QUOTA_CONFIG_FILE, valid, at).is_err());
}

#[tokio::test]
async fn equal_time_quota_removal_survives_persistence_and_prevents_resurrection() {
    let bed = s3lite_host_ports::HostBed::new();
    let ctx = Ctx::background();
    let store = Store::new(Read::Missing);
    let created = Timestamp::from_secs_nanos(1000, 0);
    let stale = Timestamp::from_secs_nanos(1900, 0);
    let updated = Timestamp::from_secs_nanos(2000, 0);
    let later = Timestamp::from_secs_nanos(2000, 1);
    let quota = br#"{"quota":10,"quotatype":"hard"}"#;
    let equivalent = br#"{ "quotatype": "hard", "quota": 10 }"#;
    let replacement = br#"{"quota":20,"quotatype":"hard"}"#;
    let mut metadata = new_bucket_metadata("quota-bucket");
    metadata.created = created;

    assert!(!apply_bucket_config(&mut metadata, BUCKET_QUOTA_CONFIG_FILE, [], created).unwrap());
    assert!(apply_bucket_config(&mut metadata, BUCKET_QUOTA_CONFIG_FILE, quota, updated).unwrap());
    assert!(!apply_bucket_config(&mut metadata, BUCKET_QUOTA_CONFIG_FILE, equivalent, updated).unwrap());
    assert!(!apply_bucket_config(&mut metadata, BUCKET_QUOTA_CONFIG_FILE, replacement, stale).unwrap());
    assert_eq!(metadata.quota_config_json, quota);
    assert_eq!(metadata.quota_config_updated_at, updated);
    assert!(apply_bucket_config(&mut metadata, BUCKET_QUOTA_CONFIG_FILE, [], updated).unwrap());
    assert!(metadata.quota_config_json.is_empty());

    metadata.save(bed.ports(), &ctx, &store).await.unwrap();
    let persisted = store.puts.lock().unwrap();
    assert_eq!(persisted.len(), 1);
    let mut resumed = crate::BucketMetadata::default();
    assert!(resumed.unmarshal_msg(&persisted[0].body[4..]).unwrap().is_empty());
    assert_eq!(resumed.created, created);
    assert_eq!(resumed.quota_config_updated_at, updated);
    assert!(resumed.quota_config_json.is_empty());

    for at in [Timestamp::default(), Timestamp::from_secs_nanos(900, 0), stale, updated] {
        assert!(!apply_bucket_config(&mut resumed, BUCKET_QUOTA_CONFIG_FILE, replacement, at).unwrap());
        assert!(resumed.quota_config_json.is_empty());
    }
    assert_eq!(
        crate::local_bucket_config_updated_at(&resumed, BUCKET_QUOTA_CONFIG_FILE, updated),
        later
    );
    assert!(apply_bucket_config(&mut resumed, BUCKET_QUOTA_CONFIG_FILE, replacement, later).unwrap());
    assert_eq!(resumed.quota_config_json, replacement);
    assert_eq!(resumed.quota_config_updated_at, later);
}

#[test]
fn rebasing_bucket_creation_preserves_a_real_source_timestamp() {
    let before = Timestamp::from_secs_nanos(1000, 0);
    let created = Timestamp::from_secs_nanos(2000, 0);
    let event = Timestamp::from_secs_nanos(3000, 0);
    let mut metadata = new_bucket_metadata("bucket");
    metadata.created = created;
    metadata.policy_config_updated_at = before;
    metadata.quota_config_updated_at = event;
    crate::rebase_bucket_config_defaults(&mut metadata, before);
    assert_eq!(metadata.policy_config_updated_at, created);
    assert_eq!(metadata.tagging_config_updated_at, created);
    assert_eq!(metadata.quota_config_updated_at, event);
    assert_eq!(
        crate::local_bucket_config_updated_at(&metadata, crate::BUCKET_POLICY_CONFIG, before),
        Timestamp::from_secs_nanos(2000, 1)
    );
}

#[test]
fn configuration_revisions_are_strictly_newer_than_creation_and_the_selected_document() {
    use crate::{BUCKET_POLICY_CONFIG, BucketConfigChange, local_bucket_config_updated_at, rebase_bucket_config_defaults};

    let created = Timestamp::from_secs_nanos(10, 0);
    let saved = Timestamp::from_secs_nanos(20, 0);
    let later = Timestamp::from_secs_nanos(30, 0);
    let mut metadata = new_bucket_metadata("reports");
    metadata.created = created;
    metadata.policy_config_updated_at = saved;
    rebase_bucket_config_defaults(&mut metadata, created);
    assert!(metadata.quota_config_updated_at.is_zero());
    assert_eq!(metadata.policy_config_updated_at, saved);
    assert_eq!(local_bucket_config_updated_at(&metadata, BUCKET_POLICY_CONFIG, saved), Timestamp::from_secs_nanos(20, 1));
    assert_eq!(local_bucket_config_updated_at(&metadata, BUCKET_POLICY_CONFIG, later), later);
    assert_eq!(local_bucket_config_updated_at(&metadata, BUCKET_QUOTA_CONFIG_FILE, created), Timestamp::from_secs_nanos(10, 1));

    let document = br#"{"size":7,"quotatype":"hard"}"#;
    let change = BucketConfigChange::new("reports", BUCKET_QUOTA_CONFIG_FILE, document.to_vec());
    assert!(change.parse);
    assert!(change.source_time.is_none());
    let change = change.unparsed().at_source_time(later);
    assert_eq!((change.bucket, change.file, change.source_time), ("reports", BUCKET_QUOTA_CONFIG_FILE, Some(later)));
    assert!(!change.parse && !change.lifecycle_delete);
    assert!(apply_bucket_config(&mut metadata, change.file, &change.data, change.source_time.unwrap()).unwrap());
    assert_eq!(metadata.quota_config_json, document);
    assert_eq!(metadata.quota_config_updated_at, later);
    assert_eq!(metadata.policy_config_updated_at, saved);
}

#[test]
fn replicated_config_paths_access_their_own_document_and_revision() {
    use crate::{BUCKET_LIFECYCLE_CONFIG, BUCKET_POLICY_CONFIG, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG, OBJECT_LOCK_CONFIG, is_replicated_bucket_config};

    let mut metadata = new_bucket_metadata("reports");
    let version = Timestamp::from_secs_nanos(20, 0);
    let files = [OBJECT_LOCK_CONFIG, BUCKET_VERSIONING_CONFIG, BUCKET_POLICY_CONFIG, BUCKET_TAGGING_CONFIG, BUCKET_SSE_CONFIG, BUCKET_QUOTA_CONFIG_FILE];
    for (index, file) in files.into_iter().enumerate() {
        assert!(is_replicated_bucket_config(file));
        let (document, updated_at) = replicated_bucket_config(&mut metadata, file);
        document.unwrap().push(index as u8);
        *updated_at.unwrap() = version + std::time::Duration::from_secs(index as u64);
    }
    assert_eq!(metadata.object_lock_config_xml, [0]);
    assert_eq!(metadata.versioning_config_xml, [1]);
    assert_eq!(metadata.policy_config_json, [2]);
    assert_eq!(metadata.tagging_config_xml, [3]);
    assert_eq!(metadata.encryption_config_xml, [4]);
    assert_eq!(metadata.quota_config_json, [5]);
    assert_eq!(metadata.object_lock_config_updated_at.unix(), 20);
    assert_eq!(metadata.versioning_config_updated_at.unix(), 21);
    assert_eq!(metadata.policy_config_updated_at.unix(), 22);
    assert_eq!(metadata.tagging_config_updated_at.unix(), 23);
    assert_eq!(metadata.encryption_config_updated_at.unix(), 24);
    assert_eq!(metadata.quota_config_updated_at.unix(), 25);
    assert!(!is_replicated_bucket_config(BUCKET_LIFECYCLE_CONFIG));
    assert_eq!(replicated_bucket_config(&mut metadata, BUCKET_LIFECYCLE_CONFIG), (None, None));
}

#[test]
fn bucket_metadata_uses_the_latest_document_update_and_accepts_a_known_creation_override() {
    let mut metadata = new_bucket_metadata("reports");
    assert!(metadata.last_update().is_zero());
    metadata.created = Timestamp::from_secs_nanos(40, 0);
    metadata.policy_config_updated_at = Timestamp::from_secs_nanos(10, 0);
    metadata.cors_config_updated_at = Timestamp::from_secs_nanos(30, 0);
    metadata.bucket_targets_config_updated_at = Timestamp::from_secs_nanos(20, 0);
    assert_eq!(metadata.last_update(), metadata.cors_config_updated_at);
    metadata.bucket_targets_config_meta_updated_at = Timestamp::from_secs_nanos(35, 0);
    assert_eq!(metadata.last_update(), metadata.bucket_targets_config_meta_updated_at);

    metadata.set_created_at(Timestamp::default());
    assert_eq!(metadata.created.unix(), 40);
    metadata.set_created_at(Timestamp::from_secs_nanos(50, 0));
    assert_eq!(metadata.created.unix(), 50);
    assert_eq!(metadata.last_update().unix(), 35);
}

#[test]
fn the_quota_limit_prefers_a_hard_size_then_the_legacy_quota() {
    use s3lite_admin_types::{BucketQuota, HARD_QUOTA};

    assert_eq!(crate::get_bucket_quota_size(None), 0);
    let mut quota = BucketQuota { size: 50, quota: 70, ..Default::default() };
    assert_eq!(crate::get_bucket_quota_size(Some(&quota)), 0);
    quota.type_ = HARD_QUOTA.clone();
    assert_eq!(crate::get_bucket_quota_size(Some(&quota)), 50);
    quota.size = 0;
    assert_eq!(crate::get_bucket_quota_size(Some(&quota)), 70);
}

#[test]
fn a_metadata_lock_context_addresses_only_its_bucket() {
    use crate::{BucketMetadataLockedBucket, bucket_metadata_lock_held};

    let context = Ctx::background();
    assert!(!bucket_metadata_lock_held(&context, "reports"));
    let context = context.with_value(BucketMetadataLockedBucket("reports".to_string()));
    assert!(bucket_metadata_lock_held(&context.child(), "reports"));
    assert!(!bucket_metadata_lock_held(&context, "archive"));
}

#[test]
fn versioning_payloads_keep_enabled_versions_and_replace_exclusions_for_locked_buckets() {
    use crate::{ENABLED_BUCKET_OBJECT_LOCK_CONFIG, ENABLED_BUCKET_VERSIONING_CONFIG, OBJECT_LOCK_CONFIG};

    let suspended = b"<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>";
    let excluded = b"<VersioningConfiguration><Status>Enabled</Status><ExcludedPrefixes><Prefix>tmp/</Prefix></ExcludedPrefixes></VersioningConfiguration>";
    for document in [suspended.as_slice(), excluded.as_slice()] {
        let unchanged = bucket_config_payload("reports", BUCKET_VERSIONING_CONFIG, document.to_vec(), false).unwrap();
        assert_eq!(unchanged, (document.to_vec(), document.to_vec()));
        let forced = bucket_config_payload("reports", BUCKET_VERSIONING_CONFIG, document.to_vec(), true).unwrap();
        assert_eq!(forced, (ENABLED_BUCKET_VERSIONING_CONFIG.clone(), ENABLED_BUCKET_VERSIONING_CONFIG.clone()));
    }
    let enabled = b"<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>".to_vec();
    assert_eq!(bucket_config_payload("reports", BUCKET_VERSIONING_CONFIG, enabled.clone(), true).unwrap(), (enabled.clone(), enabled));
    assert!(bucket_config_payload("reports", BUCKET_VERSIONING_CONFIG, b"broken".to_vec(), false).is_err());
    let lock = ENABLED_BUCKET_OBJECT_LOCK_CONFIG.clone();
    assert_eq!(bucket_config_payload("reports", OBJECT_LOCK_CONFIG, lock.clone(), false).unwrap(), (lock.clone(), lock));
    assert!(bucket_config_payload("reports", OBJECT_LOCK_CONFIG, b"broken".to_vec(), false).is_err());
}

#[tokio::test]
async fn parsed_bucket_documents_preserve_sse_and_cors_and_enable_versions_for_object_lock() {
    use crate::{BUCKET_SSE_CONFIG, ENABLED_BUCKET_OBJECT_LOCK_CONFIG, ENABLED_BUCKET_VERSIONING_CONFIG};

    let bed = s3lite_host_ports::HostBed::new();
    let mut metadata = new_bucket_metadata("reports");
    assert!(!metadata.versioning());
    assert!(!metadata.object_locking());
    metadata.lock_enabled = true;
    assert!(metadata.versioning() && metadata.object_locking());
    metadata.lock_enabled = false;
    metadata.encryption_config_xml = b"<BucketSSEConfig><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></BucketSSEConfig>".to_vec();
    metadata.cors_config_xml = b"<CORSConfiguration><CORSRule><AllowedOrigin>https://example.invalid</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>".to_vec();
    metadata.quota_config_json = br#"{"size":100,"quotatype":"hard"}"#.to_vec();
    metadata.notification_config_xml = b"<NotificationConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"/>".to_vec();
    metadata.versioning_config_xml = b"<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>".to_vec();
    metadata.object_lock_config_xml = ENABLED_BUCKET_OBJECT_LOCK_CONFIG.clone();
    metadata.parse_all_configs(bed.ports()).await.unwrap();

    assert!(metadata.versioning() && metadata.object_locking());
    assert_eq!(metadata.versioning_config_xml, *ENABLED_BUCKET_VERSIONING_CONFIG);
    assert!(metadata.encryption_config_xml.starts_with(b"<ServerSideEncryptionConfiguration"));
    assert_eq!(metadata.sse_config.as_ref().unwrap().rules.len(), 1);
    assert_eq!(metadata.cors_config.as_ref().unwrap().cors_rules.len(), 1);
    assert!(metadata.cors_config_err.is_none());
    assert_eq!(metadata.quota_config.as_ref().unwrap().size, 100);
    let sse = metadata.encryption_config_xml;
    assert_eq!(bucket_config_payload("reports", BUCKET_SSE_CONFIG, sse.clone(), false).unwrap(), (sse.clone(), sse));
    assert!(bucket_config_payload("reports", BUCKET_SSE_CONFIG, b"broken".to_vec(), false).is_err());

    let mut enabled = new_bucket_metadata("reports");
    enabled.versioning_config_xml = ENABLED_BUCKET_VERSIONING_CONFIG.clone();
    enabled.parse_all_configs(bed.ports()).await.unwrap();
    assert!(enabled.versioning());
    assert!(!enabled.object_locking());
}

#[test]
fn a_policy_comparison_key_keeps_the_id_and_ignores_field_and_action_order() {
    use crate::{BUCKET_POLICY_CONFIG, canonical_bucket_policy, parse_bucket_policy_strict_bytes};

    let first = br#"{"ID":"reports","Version":"2012-10-17","Statement":[{"Sid":"Read","Effect":"Allow","Principal":{"AWS":"*"},"Action":["s3:GetObject","s3:PutObject"],"Resource":["arn:aws:s3:::reports/*"]}]}"#;
    let reordered = br#"{"Statement":[{"Resource":["arn:aws:s3:::reports/*"],"Action":["s3:PutObject","s3:GetObject"],"Principal":{"AWS":"*"},"Effect":"Allow","Sid":"Read"}],"Version":"2012-10-17","ID":"reports"}"#;
    let (_, key) = bucket_config_payload("reports", BUCKET_POLICY_CONFIG, first.to_vec(), false).unwrap();
    let (stored, same_key) = bucket_config_payload("reports", BUCKET_POLICY_CONFIG, reordered.to_vec(), false).unwrap();
    assert_eq!(stored, reordered);
    assert_eq!(same_key, key);
    let parsed = parse_bucket_policy_strict_bytes(first, "reports").unwrap();
    assert_eq!(canonical_bucket_policy(&parsed).unwrap(), Some(key.clone()));
    let key: serde_json::Value = serde_json::from_slice(&key).unwrap();
    assert_eq!(key["ID"], "reports");
    assert_eq!(key["Statement"][0]["Sid"], "Read");
    assert_eq!(canonical_bucket_policy(&Default::default()).unwrap(), None);
}

struct FailingLock;

#[async_trait]
impl BucketObjectLockQueries for FailingLock {
    async fn get_value(&self, _: &str) -> anyhow::Result<s3lite_bucket_rules::internal::bucket::object::lock::Retention> {
        Err(anyhow::anyhow!("the lock configuration cannot be read"))
    }
}

#[tokio::test]
async fn an_overwrite_is_not_judged_when_the_lock_configuration_cannot_be_read() {
    let dirs = SysDirs::standard();
    let stored: s3lite_ports::cmd::GetObjectInfoFn = std::sync::Arc::new(|_, _, _, _| Box::pin(async { Ok(ObjectInfo::default()) }));
    let error = check_object_locked_for_overwrite(&FailingLock, &Ctx::background(), (&dirs, "b", "o"), &stored).await.unwrap_err();
    assert!(error.to_string().contains("cannot be read"));
}

mod metadata_encryption {
    use crate::{decrypt_bucket_metadata, encrypt_bucket_metadata};
    use s3lite_crypto::internal::kms;
    use s3lite_host_ports::HostBed;
    use std::collections::HashMap;
    use std::sync::Arc;

    fn bed_with_kms() -> HostBed {
        let bed = HostBed::new();
        bed.kms.svc_set(Some(Arc::new(*kms::new_builtin("my-key", &[7u8; 32]).expect("a builtin key"))));
        bed
    }

    #[tokio::test]
    async fn a_document_is_sealed_with_the_kms_and_read_back_only_whole() {
        let bed = bed_with_kms();
        let context = || kms::Context(HashMap::from([("bucket".to_string(), "b".to_string())]));
        let (sealed, metadata) = encrypt_bucket_metadata(bed.ports(), bed.ports(), "b", b"the document", context()).await.unwrap();
        assert_ne!(sealed, b"the document");
        let metadata: HashMap<String, String> = serde_json::from_slice(&metadata).unwrap();
        assert_eq!(decrypt_bucket_metadata(bed.ports(), &sealed, "b", &metadata, context()).await.unwrap(), b"the document");
        let mut damaged = sealed.clone();
        let last = damaged.len() - 1;
        damaged[last] ^= 1;
        assert!(decrypt_bucket_metadata(bed.ports(), &damaged, "b", &metadata, context()).await.is_err(), "a damaged package is refused");
        assert!(decrypt_bucket_metadata(bed.ports(), &sealed, "b", &HashMap::new(), context()).await.is_err(), "so is a document without its key");
        assert!(decrypt_bucket_metadata(bed.ports(), &sealed, "other", &metadata, context()).await.is_err(), "and the key of another bucket is no key");
    }

    #[tokio::test]
    async fn without_a_kms_a_document_stays_as_it_is_and_a_sealed_one_cannot_be_read() {
        let bed = HostBed::new();
        let (plain, metadata) = encrypt_bucket_metadata(bed.ports(), bed.ports(), "b", b"the document", kms::Context::default()).await.unwrap();
        assert_eq!((plain.as_slice(), metadata.is_empty()), (b"the document".as_slice(), true));
        assert!(decrypt_bucket_metadata(bed.ports(), b"sealed", "b", &HashMap::new(), kms::Context::default()).await.is_err());
    }
}

#[tokio::test]
async fn a_configuration_is_checked_for_what_the_store_says_of_it() {
    let ctx = Ctx::background();
    check_config(&ctx, &Store::new(Read::Body(b"x".to_vec())), "f").await.unwrap();
    let missing = check_config(&ctx, &Store::new(Read::Missing), "f").await.unwrap_err();
    assert!(s3lite_errkit::has(&missing, &s3lite_etcd::cmd::ConfigError::NotFound), "an absent object is an absent configuration");
    let failing = check_config(&ctx, &Store::new(Read::Fails), "f").await.unwrap_err();
    assert!(failing.to_string().contains("do not answer") && !s3lite_errkit::has(&failing, &s3lite_etcd::cmd::ConfigError::NotFound));
}

#[test]
fn the_creation_time_of_a_bucket_is_adopted_when_the_object_layer_knows_it() {
    let mut metadata = new_bucket_metadata("b");
    let known = s3lite_types::cmd::BucketInfo { created: Timestamp::from_secs_nanos(1000, 0), ..Default::default() };
    adopt_bucket_created(&mut metadata, Ok(known)).unwrap();
    assert_eq!(metadata.created, Timestamp::from_secs_nanos(1000, 0));
    let mut other = new_bucket_metadata("b");
    let unknown = adopt_bucket_created(&mut other, Ok(s3lite_types::cmd::BucketInfo::default())).unwrap_err();
    assert!(unknown.to_string().contains("creation time is unknown") && other.created.is_zero());
    assert!(adopt_bucket_created(&mut other, Err(anyhow::anyhow!("the layer fails"))).unwrap_err().to_string().contains("layer fails"));
}

#[test]
fn policy_and_quota_payload_keys_are_stable_and_empty_policy_is_a_deletion() {
    use crate::{BUCKET_POLICY_CONFIG, BUCKET_QUOTA_CONFIG_FILE};

    let policy = br#"{"Version":"2012-10-17","Statement":[
        {"Effect":"Allow","Principal":{"AWS":"*"},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}
    ]}"#;
    let (stored, key) = bucket_config_payload("b", BUCKET_POLICY_CONFIG, policy.to_vec(), false).unwrap();
    assert_eq!(stored, policy);
    assert!(!key.is_empty());
    assert_eq!(
        bucket_config_payload("b", BUCKET_POLICY_CONFIG, b"null".to_vec(), false).unwrap(),
        (Vec::new(), Vec::new())
    );
    assert_eq!(bucket_config_payload("b", BUCKET_POLICY_CONFIG, Vec::new(), false).unwrap(), (Vec::new(), Vec::new()));

    let quota = br#"{"quota":0,"quotatype":"hard"}"#.to_vec();
    let (stored, key) = bucket_config_payload("b", BUCKET_QUOTA_CONFIG_FILE, quota.clone(), false).unwrap();
    assert_eq!(stored, quota);
    assert!(!key.is_empty(), "a parsed zero quota remains a stored configuration");
    assert!(bucket_config_payload("b", BUCKET_QUOTA_CONFIG_FILE, b"not json".to_vec(), false).is_err());
}

#[test]
fn bucket_metadata_messagepack_keeps_a_prefix_returns_trailing_bytes_and_decodes_fields() {
    let source = crate::BucketMetadata {
        name: "b".into(),
        lock_enabled: true,
        policy_config_json: br#"{"Version":"2012-10-17"}"#.to_vec(),
        quota_config_json: br#"{"quota":10}"#.to_vec(),
        ..Default::default()
    };
    let encoded = source.marshal_msg(b"pre".to_vec()).unwrap();
    assert_eq!(&encoded[..3], b"pre");
    let mut with_tail = encoded[3..].to_vec();
    with_tail.extend_from_slice(b"tail");
    let mut decoded = crate::BucketMetadata::default();
    let remainder = decoded.unmarshal_msg(&with_tail).unwrap();
    assert_eq!(remainder, b"tail");
    assert_eq!(decoded.name, "b");
    assert!(decoded.lock_enabled);
    assert_eq!(decoded.policy_config_json, source.policy_config_json);
    assert_eq!(decoded.quota_config_json, source.quota_config_json);
}

#[test]
fn a_valid_tagging_document_is_stored_and_an_empty_one_deletes_it() {
    let xml = b"<Tagging><TagSet><Tag><Key>k</Key><Value>v</Value></Tag></TagSet></Tagging>".to_vec();
    let payload = bucket_config_payload("b", crate::BUCKET_TAGGING_CONFIG, xml.clone(), false).unwrap();
    assert_eq!(payload, (xml.clone(), xml));
    assert_eq!(
        bucket_config_payload("b", crate::BUCKET_TAGGING_CONFIG, Vec::new(), false).unwrap(),
        (Vec::new(), Vec::new())
    );
    assert!(bucket_config_payload("b", crate::BUCKET_TAGGING_CONFIG, b"<Tagging>".to_vec(), false).is_err());
}

#[tokio::test]
async fn saving_bucket_metadata_writes_the_header_path_and_messagepack_record() {
    use crate::{BUCKET_METADATA_FILE, BUCKET_METADATA_FORMAT, BUCKET_METADATA_VERSION};
    use s3lite_host_ports::HostBed;
    use s3lite_kernel::domain::kernel::pathx;
    use s3lite_types::reloc::misc::BUCKET_META_PREFIX;

    let bed = HostBed::new();
    let store = Store::new(Read::Missing);
    let mut metadata = new_bucket_metadata("saved-bucket");
    metadata.created = Timestamp::from_secs_nanos(1000, 0);
    assert!(metadata.save(bed.ports(), &Ctx::background(), &store).await.is_ok());

    let puts = store.puts.lock().unwrap();
    assert_eq!(puts.len(), 1);
    let put = &puts[0];
    assert_eq!(put.bucket, store.dirs.meta());
    assert_eq!(put.object, pathx::join(&[BUCKET_META_PREFIX, "saved-bucket", BUCKET_METADATA_FILE]));
    assert!(put.max_parity);
    assert_eq!(u16::from_le_bytes([put.body[0], put.body[1]]), BUCKET_METADATA_FORMAT);
    assert_eq!(u16::from_le_bytes([put.body[2], put.body[3]]), BUCKET_METADATA_VERSION);
    let mut decoded = crate::BucketMetadata::default();
    assert!(decoded.unmarshal_msg(&put.body[4..]).unwrap().is_empty());
    assert_eq!(decoded.name, "saved-bucket");
    assert_eq!(decoded.created, metadata.created);
}

#[tokio::test]
async fn invalid_cors_and_target_documents_fail_before_the_metadata_put() {
    use s3lite_host_ports::HostBed;

    let bed = HostBed::new();
    let store = Store::new(Read::Missing);
    let mut cors = new_bucket_metadata("b");
    cors.cors_config_xml = b"not xml".to_vec();
    assert!(cors.save(bed.ports(), &Ctx::background(), &store).await.is_err());
    assert!(store.puts.lock().unwrap().is_empty());

    let mut targets = new_bucket_metadata("b");
    targets.bucket_targets_config_json = b"not json".to_vec();
    assert!(targets.save(bed.ports(), &Ctx::background(), &store).await.is_err());
    assert!(store.puts.lock().unwrap().is_empty());
}

#[tokio::test]
async fn plaintext_target_configs_parse_and_skip_migration_without_a_key_service() {
    let bed = s3lite_host_ports::HostBed::new();
    let host = bed.ports();
    let ctx = Ctx::background();
    let store = Store::new(Read::Missing);
    let targets = br#"{"targets":[{"sourcebucket":"source","targetbucket":"destination","endpoint":"example.invalid","type":"replication"}]}"#;
    let attributes = br#"{"unrelated":"keep"}"#;

    let absent = crate::parse_bucket_target_config(host, "source", b"", b"invalid metadata").await.unwrap();
    assert!(absent.is_none());
    assert!(crate::parse_bucket_target_config(host, "source", targets, b"invalid metadata").await.is_err());
    let mut metadata = new_bucket_metadata("source");
    metadata.bucket_targets_config_json = targets.to_vec();
    metadata.bucket_targets_config_meta_json = attributes.to_vec();
    metadata.parse_all_configs(host).await.unwrap();
    let parsed = metadata.bucket_target_config.as_ref().unwrap();
    assert_eq!(parsed.targets.len(), 1);
    let target = &parsed.targets[0];
    assert_eq!((target.source_bucket.as_str(), target.target_bucket.as_str(), target.endpoint.as_str()), ("source", "destination", "example.invalid"));

    metadata.bucket_targets_config_meta_json.clear();
    assert!(!metadata.targets_need_encryption(host));
    metadata.migrate_target_config(host, &ctx, &store).await.unwrap();
    assert_eq!(metadata.bucket_targets_config_json, targets);
    assert!(metadata.bucket_targets_config_meta_json.is_empty());
    assert!(store.events.lock().unwrap().is_empty());
    let (plain, envelope) = crate::encrypt_bucket_metadata(host, host, "source", targets, crate::bucket_targets_kms_context("source")).await.unwrap();
    assert_eq!(plain, targets);
    assert!(envelope.is_empty());
}

#[test]
fn legacy_configuration_application_preserves_timestamps_and_ignores_unrelated_keys() {
    use crate::{BUCKET_POLICY_CONFIG, LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG, LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG_FILE};

    let created = Timestamp::from_secs_nanos(1000, 0);
    let existing = Timestamp::from_secs_nanos(2000, 0);
    let mut metadata = new_bucket_metadata("b");
    metadata.created = created;
    metadata.policy_config_updated_at = existing;
    metadata.lock_enabled = true;
    metadata.apply_legacy_configs(&HashMap::from([
        (BUCKET_POLICY_CONFIG.to_string(), b"policy".to_vec()),
        (LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG_FILE.to_string(), LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG.as_bytes().to_vec()),
        ("unrelated".to_string(), b"ignored".to_vec()),
    ]));

    assert_eq!(metadata.policy_config_json, b"policy");
    assert!(!metadata.lock_enabled);
    assert!(!metadata.object_lock_config_xml.is_empty());
    assert!(!metadata.versioning_config_xml.is_empty());
    assert_eq!(metadata.policy_config_updated_at, existing);
    assert_eq!(metadata.quota_config_updated_at, created);
    assert!(metadata.bucket_targets_config_json.is_empty());
}

mod legacy_files {
    use super::{Read, Store, StoreEvent};
    use crate::{BUCKET_POLICY_CONFIG, BUCKET_QUOTA_CONFIG_FILE, new_bucket_metadata};
    use s3lite_ctx::Ctx;
    use s3lite_host_ports::HostBed;

    #[tokio::test]
    async fn the_legacy_files_are_read_one_by_one_and_what_is_not_there_is_skipped() {
        let ctx = Ctx::background();
        let mut metadata = new_bucket_metadata("b");
        let found = metadata.get_all_legacy_configs(&ctx, &Store::new(Read::Body(b"document".to_vec()))).await.unwrap();
        assert!(!found.is_empty() && found.values().all(|document| document == b"document"));
        for nothing in [Read::Missing, Read::ExistsAsDirectory] {
            assert!(metadata.get_all_legacy_configs(&ctx, &Store::new(nothing)).await.unwrap().is_empty());
        }
        let error = metadata.get_all_legacy_configs(&ctx, &Store::new(Read::Fails)).await.unwrap_err();
        assert!(error.to_string().contains("do not answer"), "{error:#}");
    }

    #[tokio::test]
    async fn the_legacy_files_are_deleted_after_the_new_document_is_saved() {
        let ctx = Ctx::background();
        let bed = HostBed::new();
        let configs = std::collections::HashMap::from([("policy.json".to_string(), b"{}".to_vec())]);
        let mut metadata = new_bucket_metadata("b");
        metadata.convert_legacy_configs(bed.ports(), &ctx, &Store::new(Read::Missing), &configs).await.unwrap();
        // a file that cannot be deleted is logged and the conversion goes on; one that is gone already is no matter
        let stuck = Store { delete_fails: true, ..Store::new(Read::Missing) };
        new_bucket_metadata("b").convert_legacy_configs(bed.ports(), &ctx, &stuck, &configs).await.unwrap();
        let gone = Store { delete_finds_nothing: true, ..Store::new(Read::Missing) };
        new_bucket_metadata("b").convert_legacy_configs(bed.ports(), &ctx, &gone, &configs).await.unwrap();
        let refused = Store { write_fails: true, ..Store::new(Read::Missing) };
        let error = new_bucket_metadata("b").convert_legacy_configs(bed.ports(), &ctx, &refused, &configs).await.unwrap_err();
        assert!(error.to_string().contains("write fails"), "{error:#}");
    }

    #[tokio::test]
    async fn rejected_metadata_put_keeps_legacy_files_and_a_successful_put_precedes_cleanup() {
        let ctx = Ctx::background();
        let bed = HostBed::new();
        let configs = std::collections::HashMap::from([
            (BUCKET_POLICY_CONFIG.to_string(), br#"{}"#.to_vec()),
            (BUCKET_QUOTA_CONFIG_FILE.to_string(), br#"{"quota":1,"quotatype":"hard"}"#.to_vec()),
        ]);

        let refused = Store { write_fails: true, ..Store::new(Read::Missing) };
        assert!(new_bucket_metadata("b").convert_legacy_configs(bed.ports(), &ctx, &refused, &configs).await.is_err());
        assert!(refused.events.lock().unwrap().is_empty(), "a rejected new metadata record must not remove source files");

        let stored = Store::new(Read::Missing);
        new_bucket_metadata("b").convert_legacy_configs(bed.ports(), &ctx, &stored, &configs).await.unwrap();
        let events = stored.events.lock().unwrap();
        assert_eq!(events.len(), 3);
        assert!(matches!(events.first(), Some(StoreEvent::Put(_))));
        assert!(events[1..].iter().all(|event| matches!(event, StoreEvent::Delete(_))));
        let deleted: std::collections::HashSet<_> = events[1..]
            .iter()
            .filter_map(|event| match event { StoreEvent::Delete(path) => Some(path.as_str()), _ => None })
            .collect();
        assert_eq!(deleted.len(), 2, "both source documents are cleaned up after the put");
    }
}

mod kms_that_fails {
    use super::{Read, Store};
    use crate::{bucket_targets_kms_context, encrypt_bucket_metadata, new_bucket_metadata};
    use s3lite_ctx::Ctx;
    use s3lite_host_ports::HostBed;
    use s3lite_testkit::kms_faults::{KmsFaults, faulty_kms};

    #[tokio::test]
    async fn a_kms_that_cannot_make_a_key_seals_nothing_and_leaves_the_targets_as_they_are() {
        let bed = HostBed::new();
        let (kms, faults) = faulty_kms("my-key").unwrap();
        bed.kms.svc_set(Some(kms));
        KmsFaults::set(&faults.generate_key, true);
        let sealed = encrypt_bucket_metadata(bed.ports(), bed.ports(), "b", b"document", bucket_targets_kms_context("b")).await;
        assert!(format!("{:#}", sealed.unwrap_err()).contains("kms fault"));
        let mut metadata = new_bucket_metadata("b");
        metadata.bucket_targets_config_json = b"[]".to_vec();
        assert!(metadata.targets_need_encryption(bed.ports()));
        let error = metadata.migrate_target_config(bed.ports(), &Ctx::background(), &Store::new(Read::Missing)).await.unwrap_err();
        assert!(format!("{error:#}").contains("kms fault"), "{error:#}");
        assert_eq!(metadata.bucket_targets_config_json, b"[]", "the targets stay as they were");
    }
}

#[tokio::test]
async fn legacy_documents_are_routed_and_parsed_into_their_current_metadata_fields() {
    use crate::{BUCKET_LIFECYCLE_CONFIG, BUCKET_NOTIFICATION_CONFIG, BUCKET_REPLICATION_CONFIG, BUCKET_TARGETS_FILE};
    use s3lite_host_ports::HostBed;

    let notification = br#"<NotificationConfiguration><QueueConfiguration><Id>report-events</Id>
        <Queue>arn:s3lite:sqs::1:webhook</Queue><Event>s3:ObjectCreated:Put</Event></QueueConfiguration></NotificationConfiguration>"#;
    let lifecycle = br#"<LifecycleConfiguration><Rule><ID>expire-reports</ID><Status>Enabled</Status>
        <Filter><Prefix>reports/</Prefix></Filter><Expiration><Days>7</Days></Expiration></Rule></LifecycleConfiguration>"#;
    let replication = br#"<ReplicationConfiguration><Rule><ID>reports-replica</ID><Status>Enabled</Status><Priority>1</Priority>
        <DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication><Filter><Prefix>reports/</Prefix></Filter>
        <Destination><Bucket>arn:s3lite:replication::6f1c1e5d-9a0e-4cf1-a2f7-3a63b7d6f001:dest</Bucket></Destination></Rule></ReplicationConfiguration>"#;
    let targets = br#"{"Targets":[{"sourcebucket":"reports","targetbucket":"dest","endpoint":"example.invalid","type":"replication"}]}"#;
    let legacy = HashMap::from([
        (BUCKET_NOTIFICATION_CONFIG.into(), notification.to_vec()),
        (BUCKET_LIFECYCLE_CONFIG.into(), lifecycle.to_vec()),
        (BUCKET_REPLICATION_CONFIG.into(), replication.to_vec()),
        (BUCKET_TARGETS_FILE.into(), targets.to_vec()),
    ]);
    let created = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let revised = Timestamp::from_secs_nanos(1_700_000_001, 0);
    let mut metadata = crate::BucketMetadata {
        name: "reports".into(),
        created,
        lifecycle_config_updated_at: revised,
        ..Default::default()
    };

    metadata.apply_legacy_configs(&legacy);
    assert_eq!(metadata.notification_config_xml, notification);
    assert_eq!(metadata.lifecycle_config_xml, lifecycle);
    assert_eq!(metadata.replication_config_xml, replication);
    assert_eq!(metadata.bucket_targets_config_json, targets);
    assert_eq!(metadata.notification_config_updated_at, created);
    assert_eq!(metadata.replication_config_updated_at, created);
    assert_eq!(metadata.lifecycle_config_updated_at, revised);

    metadata.parse_all_configs(HostBed::new().ports()).await.unwrap();
    let notification = &metadata.notification_config.unwrap().queue_list[0];
    assert_eq!(notification.common.id, "report-events");
    assert_eq!(notification.arn.string(), "arn:s3lite:sqs::1:webhook");
    assert_eq!(notification.common.events[0].string(), "s3:ObjectCreated:Put");
    let lifecycle = metadata.lifecycle_config.unwrap();
    assert_eq!(lifecycle.rules[0].id, "expire-reports");
    assert!(lifecycle.has_expiry());
    let replication = &metadata.replication_config.unwrap().rules[0];
    assert_eq!(replication.id, "reports-replica");
    assert_eq!(replication.delete_replication.status, "Disabled");
    assert_eq!(replication.source_selection_criteria.replica_modifications.status, "Enabled");
    let target = &metadata.bucket_target_config.unwrap().targets[0];
    assert_eq!((target.source_bucket.as_str(), target.target_bucket.as_str()), ("reports", "dest"));
}

#[tokio::test]
async fn an_invalid_quota_halts_document_parsing_before_replication_and_targets() {
    use s3lite_host_ports::HostBed;

    let mut metadata = crate::BucketMetadata {
        name: "reports".into(),
        versioning_config_xml: crate::ENABLED_BUCKET_VERSIONING_CONFIG.clone(),
        quota_config_json: br#"{"quota":50,"quotatype":"soft"}"#.to_vec(),
        replication_config_xml: b"<ReplicationConfiguration/>".to_vec(),
        bucket_targets_config_json: br#"{"targets":[]}"#.to_vec(),
        ..Default::default()
    };
    let bed = HostBed::new();
    let error = metadata.parse_all_configs(bed.ports()).await.unwrap_err();
    assert!(error.to_string().contains("Invalid quota config"));
    assert!(metadata.versioning());
    assert!(metadata.quota_config.is_none());
    assert!(metadata.replication_config.is_none());
    assert!(metadata.bucket_target_config.is_none());

    metadata.quota_config_json = br#"{"size":50,"quotatype":"hard"}"#.to_vec();
    metadata.parse_all_configs(bed.ports()).await.unwrap();
    assert_eq!(metadata.quota_config.unwrap().size, 50);
    assert!(metadata.replication_config.unwrap().rules.is_empty());
    assert!(metadata.bucket_target_config.unwrap().targets.is_empty());
}

#[test]
fn configuration_timestamps_preserve_nanoseconds_and_normalize_offsets() {
    let utc = crate::parse_rfc3339_nano("2025-01-02T00:00:00.123456789Z").unwrap();
    let local = crate::parse_rfc3339_nano("2025-01-02T03:30:00.123456789+03:30").unwrap();
    assert_eq!(local, utc);
    assert_eq!(utc.unix_nanos(), 1_735_776_000_123_456_789);
    assert!(crate::parse_rfc3339_nano("2025-02-30T00:00:00Z").is_err());
}

#[tokio::test]
async fn stored_target_configs_migrate_to_encryption_and_refuse_if_the_key_is_unavailable() {
    use crate::{BucketMetadata, parse_bucket_target_config};
    use s3lite_crypto::internal::kms;
    use s3lite_host_ports::HostBed;

    let bed = HostBed::new();
    bed.kms
        .svc_set(Some(Arc::from(kms::new_builtin("targets-key", &[37; 32]).unwrap())));
    let bytes = br#"{"Targets":[{"sourcebucket":"reports","targetbucket":"backup","endpoint":"example.invalid","type":"replication"}]}"#;
    let mut metadata = BucketMetadata {
        name: "reports".into(),
        bucket_targets_config_json: bytes.to_vec(),
        ..Default::default()
    };
    let store = Store::new(Read::Missing);
    metadata
        .migrate_target_config(bed.ports(), &Ctx::background(), &store)
        .await
        .unwrap();
    assert_ne!(metadata.bucket_targets_config_json, bytes);
    assert_eq!(store.puts.lock().unwrap().len(), 1);
    assert!(!metadata.targets_need_encryption(bed.ports()));
    assert_eq!(
        metadata.bucket_target_config.as_ref().unwrap().targets[0].target_bucket,
        "backup"
    );
    let sealed = &metadata.bucket_targets_config_json;
    let key = &metadata.bucket_targets_config_meta_json;
    let without_key = HostBed::new();
    assert!(
        parse_bucket_target_config(without_key.ports(), "reports", sealed, key)
            .await
            .is_err()
    );
    assert!(
        parse_bucket_target_config(bed.ports(), "another-bucket", sealed, key)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn metadata_migrates_the_legacy_lock_flag_and_rewrites_legacy_sse_xml() {
    use s3lite_host_ports::HostBed;

    let mut metadata = crate::BucketMetadata {
        name: "legacy-reports".into(),
        lock_enabled: true,
        encryption_config_xml: br#"<BucketSSEConfig><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></BucketSSEConfig>"#.to_vec(),
        ..Default::default()
    };
    let store = Store::new(Read::Missing);
    let legacy = metadata
        .get_all_legacy_configs(&Ctx::background(), &store)
        .await
        .unwrap();
    assert!(!metadata.lock_enabled);
    assert!(legacy.contains_key(crate::OBJECT_LOCK_CONFIG));
    metadata.apply_legacy_configs(&legacy);
    metadata.parse_all_configs(HostBed::new().ports()).await.unwrap();
    assert!(metadata.object_locking());
    assert!(metadata.versioning_config.as_ref().unwrap().enabled());
    assert!(
        metadata
            .encryption_config_xml
            .starts_with(b"<ServerSideEncryptionConfiguration")
    );
}

#[test]
fn bucket_defaults_and_old_replication_inputs_preserve_the_known_state() {
    use crate::{BUCKET_POLICY_CONFIG, BUCKET_QUOTA_CONFIG_FILE, BucketConfigFile};

    let mut metadata = crate::new_bucket_metadata("photos");
    metadata.created = Timestamp::default();
    metadata.set_created_at(Timestamp::default());
    assert!(!metadata.created.is_zero());
    let created = metadata.created;
    let old_stamp = created - std::time::Duration::from_secs(1);
    let policy = BucketConfigFile {
        bucket: "photos",
        file: BUCKET_POLICY_CONFIG,
        lock_enabled: false,
    };
    let quota = BucketConfigFile {
        file: BUCKET_QUOTA_CONFIG_FILE,
        ..policy
    };
    let blank = br#"{"Version":"2012-10-17","Statement":[]}"#;
    let (document, key) = crate::bucket_config_payload("photos", BUCKET_POLICY_CONFIG, blank.to_vec(), false).unwrap();
    assert!(document.is_empty() && key.is_empty());
    let fifo = crate::bucket_config_payload(
        "photos",
        BUCKET_QUOTA_CONFIG_FILE,
        br#"{"quotatype":"fifo","quota":42}"#.to_vec(),
        false,
    )
    .unwrap_err();
    assert!(fifo.to_string().contains("fifo"));
    let baseline = crate::new_bucket_config_state(policy, Vec::new(), Timestamp::default(), created).unwrap();
    assert_eq!(baseline.at, created);
    assert!(!baseline.candidate());
    let invalid = crate::new_bucket_config_state(quota, Vec::new(), old_stamp, created).unwrap();
    assert!(!invalid.candidate());
    assert!(baseline.ordering(&invalid).is_gt());
    assert!(!apply_bucket_config(&mut metadata, crate::BUCKET_VERSIONING_CONFIG, Vec::new(), created).unwrap());
    let legacy = crate::new_bucket_config_state(quota, Vec::new(), old_stamp, Timestamp::zero()).unwrap();
    assert!(!legacy.valid);
    assert!(!legacy.candidate());
    let absent = crate::new_bucket_config_state(
        BucketConfigFile {
            file: crate::BUCKET_VERSIONING_CONFIG,
            ..quota
        },
        Vec::new(),
        created + std::time::Duration::from_secs(1),
        created,
    )
    .unwrap();
    assert!(absent.valid);
    assert!(!absent.real);
    assert!(!absent.candidate());
    assert!(absent.ordering(&baseline).is_eq());

    let versioning = br#"<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>"#;
    assert!(
        apply_bucket_config(
            &mut metadata,
            crate::BUCKET_VERSIONING_CONFIG,
            versioning,
            created + std::time::Duration::from_secs(1)
        )
        .unwrap()
    );
    assert_eq!(metadata.versioning_config_xml, versioning);

    let lifecycle = br#"<LifecycleConfiguration><Rule><ID>retire</ID><Status>Enabled</Status><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>"#.to_vec();
    assert_eq!(
        bucket_config_payload("photos", crate::BUCKET_LIFECYCLE_CONFIG, lifecycle.clone(), false).unwrap(),
        (lifecycle.clone(), lifecycle)
    );
    assert!(bucket_config_payload("photos", BUCKET_POLICY_CONFIG, b"{invalid".to_vec(), false).is_err());
    let newer = created + std::time::Duration::from_secs(2);
    let tagging = br#"<Tagging><TagSet><Tag><Key>color</Key><Value>blue</Value></Tag></TagSet></Tagging>"#.to_vec();
    metadata.created = old_stamp;
    metadata.tagging_config_updated_at = newer;
    assert!(!apply_bucket_config(&mut metadata, crate::BUCKET_TAGGING_CONFIG, tagging, created).unwrap());
}

#[tokio::test]
async fn corrupted_documents_stop_before_persistence_and_keep_trailing_configs_unparsed() {
    use s3lite_host_ports::HostBed;

    let bed = HostBed::new();
    let ctx = Ctx::background();
    let store = Store::new(Read::Missing);
    let malformed = b"<broken".to_vec();
    for (file, mut metadata) in [
        (
            "policy",
            crate::BucketMetadata {
                policy_config_json: b"{broken".to_vec(),
                ..Default::default()
            },
        ),
        (
            "notification",
            crate::BucketMetadata {
                notification_config_xml: malformed.clone(),
                ..Default::default()
            },
        ),
        (
            "lifecycle",
            crate::BucketMetadata {
                lifecycle_config_xml: malformed.clone(),
                ..Default::default()
            },
        ),
        (
            "encryption",
            crate::BucketMetadata {
                encryption_config_xml: malformed.clone(),
                ..Default::default()
            },
        ),
        (
            "tags",
            crate::BucketMetadata {
                tagging_config_xml: malformed.clone(),
                ..Default::default()
            },
        ),
        (
            "object lock",
            crate::BucketMetadata {
                object_lock_config_xml: malformed.clone(),
                ..Default::default()
            },
        ),
        (
            "versioning",
            crate::BucketMetadata {
                versioning_config_xml: malformed.clone(),
                ..Default::default()
            },
        ),
        (
            "replication",
            crate::BucketMetadata {
                replication_config_xml: malformed,
                ..Default::default()
            },
        ),
    ] {
        metadata.name = "corrupted-bucket".into();
        assert!(metadata.save(bed.ports(), &ctx, &store).await.is_err(), "{file}");
        assert!(metadata.bucket_target_config.is_none(), "{file}");
    }
    assert!(store.puts.lock().unwrap().is_empty());
}

#[tokio::test]
async fn legacy_policy_lock_tag_and_encryption_files_map_to_their_own_fields() {
    use s3lite_host_ports::HostBed;

    let policy = br#"{"Version":"2012-10-17","Statement":[]}"#.to_vec();
    let tags = br#"<Tagging><TagSet><Tag><Key>tier</Key><Value>archived</Value></Tag></TagSet></Tagging>"#.to_vec();
    let sse = br#"<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>"#.to_vec();
    let path = crate::LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG_FILE;
    let mut configs = HashMap::from([
        (crate::BUCKET_POLICY_CONFIG.into(), policy.clone()),
        (crate::BUCKET_TAGGING_CONFIG.into(), tags.clone()),
        (crate::BUCKET_SSE_CONFIG.into(), sse.clone()),
        (path.into(), b"invalid".to_vec()),
    ]);
    let mut metadata = crate::new_bucket_metadata("archive");
    metadata.apply_legacy_configs(&configs);
    assert_eq!(metadata.policy_config_json, policy);
    assert_eq!(metadata.tagging_config_xml, tags);
    assert!(metadata.object_lock_config_xml.is_empty());
    configs.insert(
        path.into(),
        crate::LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG.as_bytes().to_vec(),
    );
    metadata.apply_legacy_configs(&configs);
    assert!(!metadata.object_lock_config_xml.is_empty());
    assert!(!metadata.versioning_config_xml.is_empty());
    metadata.parse_all_configs(HostBed::new().ports()).await.unwrap();
    assert_eq!(
        metadata.encryption_config_xml, sse,
        "already-current XML is preserved verbatim"
    );
}

#[tokio::test]
async fn a_configured_key_service_does_not_reencrypt_target_metadata_that_already_has_a_key() {
    use s3lite_crypto::internal::kms;
    use s3lite_host_ports::HostBed;
    let bed = HostBed::new();
    bed.kms
        .svc_set(Some(Arc::from(kms::new_builtin("targets", &[61; 32]).unwrap())));
    let mut metadata = crate::new_bucket_metadata("archive");
    assert!(!metadata.targets_need_encryption(bed.ports()));
    metadata.bucket_targets_config_json = b"previously sealed targets".to_vec();
    metadata.bucket_targets_config_meta_json = b"previously sealed key".to_vec();
    let store = Store::new(Read::Missing);
    metadata
        .migrate_target_config(bed.ports(), &Ctx::background(), &store)
        .await
        .unwrap();
    assert_eq!(metadata.bucket_targets_config_meta_json, b"previously sealed key");
    assert!(store.puts.lock().unwrap().is_empty());
}
