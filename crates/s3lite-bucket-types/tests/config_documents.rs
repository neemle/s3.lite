//! The documents of the configuration store and of the bucket metadata, over one scripted store that every test of this file reuses.
use async_trait::async_trait;
use s3lite_bucket_types::{
    BUCKET_QUOTA_CONFIG_FILE, BUCKET_VERSIONING_CONFIG, BucketObjectLockQueries, ObjectDeleter, ObjectIO, ConfigProbe, adopt_bucket_created, apply_bucket_config,
    bucket_config_payload, check_config, check_object_locked_for_overwrite, delete_config, read_config, replicated_bucket_config, save_config,
};
use s3lite_bucket_types::new_bucket_metadata;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_ports::ports::object::{ObjectRef, ReadRequest};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{ObjectExistsAsDirectory, ObjectInfo, ObjectNotFound};
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use std::io::ErrorKind;
use std::pin::Pin;
use std::task::{Context, Poll};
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
}

impl Store {
    fn new(read: Read) -> Store {
        Store { dirs: SysDirs::standard(), read, write_fails: false, delete_fails: false, delete_finds_nothing: false }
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
    async fn put_object(&self, _: &CancellationToken, _: ObjectRef<'_>, _: &mut PutObjReader, _: ObjectOptions) -> anyhow::Result<ObjectInfo> {
        if self.write_fails { Err(anyhow::anyhow!("the write fails")) } else { Ok(ObjectInfo::default()) }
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
    async fn delete_object(&self, _: &Ctx, _: &str, _: &str, _: ObjectOptions) -> anyhow::Result<ObjectInfo> {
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
    use s3lite_bucket_types::{decrypt_bucket_metadata, encrypt_bucket_metadata};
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

mod legacy_files {
    use super::{Read, Store};
    use s3lite_bucket_types::new_bucket_metadata;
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
}

mod kms_that_fails {
    use super::{Read, Store};
    use s3lite_bucket_types::{bucket_targets_kms_context, encrypt_bucket_metadata, new_bucket_metadata};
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
