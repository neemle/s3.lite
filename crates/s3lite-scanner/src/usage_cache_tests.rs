//! The admin usage of a data usage cache: the buckets the cache knows, the tiers they use, and what is left out.
use crate::{AllTierStats, DataUsageCache, DataUsageCacheIO, DataUsageCacheUsage, DataUsageEntry, ObjectIO};
use async_trait::async_trait;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_ports::ports::object::{ObjectRef, ReadRequest};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{BucketInfo, BucketNotFound, IncompleteBody, InsufficientReadQuorum, ObjectInfo, ObjectNotFound, StorageError};
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage_cache::TierStats;
use std::collections::{HashSet, VecDeque};
use std::io::{Cursor, Error, ErrorKind, Read};
use std::pin::Pin;
use std::sync::{Arc, Mutex, Once};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, ReadBuf};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

mod usage_cache_reports;

fn bucket(name: &str) -> BucketInfo {
    BucketInfo { name: name.to_string(), ..Default::default() }
}

fn cache() -> DataUsageCache {
    let mut cache = DataUsageCache::default();
    let tiered = DataUsageEntry {
        size: 10,
        objects: 2,
        all_tier_stats: Some(Box::new(AllTierStats { tiers: [("COLD".to_string(), TierStats { total_size: 7, num_versions: 1, num_objects: 1, ..Default::default() })].into() })),
        ..Default::default()
    };
    cache.replace("root/tiered", "root", tiered);
    cache.replace("root/plain", "root", DataUsageEntry { size: 5, objects: 1, ..Default::default() });
    cache
}

enum CacheReply {
    Bytes(Vec<u8>),
    Error(anyhow::Error),
    BrokenBody,
    Pending,
}

struct BrokenBody;

impl AsyncRead for BrokenBody {
    fn poll_read(self: Pin<&mut Self>, _: &mut Context<'_>, _: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Err(Error::new(ErrorKind::UnexpectedEof, "incomplete cache body")))
    }
}

struct CacheWrite {
    bucket: String,
    name: String,
    body: Vec<u8>,
}

struct MemoryUsageStore {
    sys: SysDirs,
    reads: Mutex<Vec<(String, String)>>,
    replies: Mutex<VecDeque<CacheReply>>,
    writes: Mutex<Vec<CacheWrite>>,
    write_errors: Mutex<VecDeque<Option<&'static str>>>,
    pending_writes: Mutex<HashSet<String>>,
}

impl MemoryUsageStore {
    fn with_replies(replies: impl IntoIterator<Item = CacheReply>) -> Arc<Self> {
        Arc::new(Self {
            sys: SysDirs::standard(), reads: Mutex::default(), replies: Mutex::new(replies.into_iter().collect()),
            writes: Mutex::default(), write_errors: Mutex::default(), pending_writes: Mutex::default(),
        })
    }

    fn assert_reads(&self, paths: &[(&str, &str)]) {
        let reads = self.reads.lock().unwrap();
        let actual: Vec<_> = reads.iter().map(|(bucket, name)| (bucket.as_str(), name.as_str())).collect();
        assert_eq!(actual, paths);
        assert!(self.replies.lock().unwrap().is_empty());
    }
}

#[async_trait]
impl ObjectIO for MemoryUsageStore {
    fn store_sys_dirs(&self) -> &SysDirs {
        &self.sys
    }

    async fn get_object_n_info(&self, _: &CancellationToken, object: ObjectRef<'_>, request: ReadRequest, options: ObjectOptions) -> anyhow::Result<GetObjectReader> {
        assert!(options.no_lock);
        assert!(request.rs.is_none() && request.headers.is_empty());
        self.reads.lock().unwrap().push((object.bucket.to_string(), object.object.to_string()));
        let reply = self.replies.lock().unwrap().pop_front().expect("unexpected cache read");
        let reader: Box<dyn AsyncRead + Send + Unpin> = match reply {
            CacheReply::Bytes(bytes) => Box::new(Cursor::new(bytes)),
            CacheReply::Error(error) => return Err(error),
            CacheReply::BrokenBody => Box::new(BrokenBody),
            CacheReply::Pending => return std::future::pending().await,
        };
        Ok(GetObjectReader { reader, obj_info: ObjectInfo::default(), clean_up_fns: Vec::new(), once: Once::new() })
    }

    async fn put_object(&self, _: &CancellationToken, object: ObjectRef<'_>, reader: &mut PutObjReader, options: ObjectOptions) -> anyhow::Result<ObjectInfo> {
        assert!(options.max_parity);
        let mut body = Vec::new();
        let mut source = reader.reader.as_ref().expect("the serialized cache reader").as_ref();
        source.read_to_end(&mut body)?;
        self.writes.lock().unwrap().push(CacheWrite { bucket: object.bucket.to_string(), name: object.object.to_string(), body });
        let pending = self.pending_writes.lock().unwrap().contains(object.object);
        if pending {
            return std::future::pending().await;
        }
        let failure = self.write_errors.lock().unwrap().pop_front().expect("unexpected cache write");
        match failure {
            Some(message) => Err(anyhow::anyhow!(message)),
            None => Ok(ObjectInfo::default()),
        }
    }
}

fn encoded_cache() -> Vec<u8> {
    let mut bytes = Vec::new();
    cache().serialize_to(&mut bytes).unwrap();
    bytes
}
