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
use std::collections::HashMap;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, ReadBuf};
use tokio_util::sync::CancellationToken;

mod document_store_and_quota;
mod policy_keys_and_configuration_metadata;
mod legacy_files_and_kms_targets;
mod bucket_defaults_and_corruption;
mod stored_object;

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

struct FailingLock;

#[async_trait]
impl BucketObjectLockQueries for FailingLock {
    async fn get_value(&self, _: &str) -> anyhow::Result<s3lite_bucket_rules::internal::bucket::object::lock::Retention> {
        Err(anyhow::anyhow!("the lock configuration cannot be read"))
    }
}
