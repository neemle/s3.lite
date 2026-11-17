//! Shared doubles and builders: the fake `MetacacheHost`, the fake remote peer, xl.meta entry builders, stream helpers.
#![allow(dead_code)]
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_metacache::cmd::metacache::metacache;
use s3lite_metacache::cmd::*;
use s3lite_metacache::{BucketListingMeta, DeleteAllSupport, MetacacheHost, MetacachePeer};
use s3lite_types::cmd::{xlMetaV2, ErasureInfo, FileInfo, ObjectPartInfo};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// Host double: every call is recorded, every answer is switchable.
#[derive(Default)]
pub struct FakeEnv {
    pub debug: AtomicBool,
    pub ready: AtomicBool,
    pub support: Mutex<Option<DeleteAllSupport>>,
    pub deleted: Mutex<Vec<(String, String)>>,
    pub meta_calls: AtomicUsize,
    pub skip_names: Mutex<HashSet<String>>,
    pub trigger_calls: Mutex<Vec<String>>,
}

#[async_trait]
impl MetacacheHost for FakeEnv {
    // The fixtures pin the upstream name of the volume layout.
    fn sys_dirs(&self) -> s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        s3lite_kernel::domain::kernel::sysdirs::SysDirs::new(".minio.sys").unwrap()
    }
    fn debug_log(&self) -> bool {
        self.debug.load(Ordering::SeqCst)
    }
    fn object_layer_ready(&self) -> bool {
        self.ready.load(Ordering::SeqCst)
    }
    fn delete_all_support(&self) -> DeleteAllSupport {
        self.support.lock().unwrap().unwrap_or(DeleteAllSupport::NoObjectLayer)
    }
    async fn delete_all(&self, _ctx: &Ctx, bucket: &str, prefix: &str) {
        self.deleted.lock().unwrap().push((bucket.to_string(), prefix.to_string()));
    }
    async fn bucket_listing_meta(&self, _ctx: &Ctx, _bucket: &str) -> BucketListingMeta {
        self.meta_calls.fetch_add(1, Ordering::SeqCst);
        BucketListingMeta::default()
    }
    fn trigger_expiry_and_repl(&self, _ctx: &Ctx, _o: &listPathOptions, entry: &mut metaCacheEntry) -> bool {
        if entry.name == "panic-entry" {
            panic!("expiry hook panicked");
        }
        self.trigger_calls.lock().unwrap().push(entry.name.clone());
        self.skip_names.lock().unwrap().contains(&entry.name)
    }
}

static ENV: OnceLock<Arc<FakeEnv>> = OnceLock::new();
static MGR: OnceLock<Arc<metacacheManager>> = OnceLock::new();

fn shared() -> &'static Arc<FakeEnv> {
    ENV.get_or_init(|| {
        let e = Arc::new(FakeEnv::default());
        e.ready.store(true, Ordering::SeqCst);
        *e.support.lock().unwrap() = Some(DeleteAllSupport::Supported);
        e
    })
}

/// The fake host shared by every test of this binary (ready, deleting whole prefixes is supported).
pub fn env() -> &'static FakeEnv {
    shared()
}

/// The same host as the `Arc` the constructors take.
pub fn host() -> Arc<dyn MetacacheHost> {
    shared().clone()
}

/// The manager of this binary, built over [`host`] (the old process-wide `localMetacacheMgr`).
pub fn manager() -> &'static Arc<metacacheManager> {
    MGR.get_or_init(|| metacacheManager::new(host()))
}

/// Remote peer double that answers from a shared in-memory cache table and counts calls.
#[derive(Default)]
pub struct FakePeer {
    pub updates: Mutex<Vec<metacache>>,
    pub gets: Mutex<Vec<String>>,
    pub answer: Mutex<Option<metacache>>,
    pub fail: AtomicBool,
}

#[async_trait]
impl MetacachePeer for FakePeer {
    async fn UpdateMetacacheListing(&self, _ctx: &Ctx, m: metacache) -> anyhow::Result<metacache> {
        if self.fail.load(Ordering::SeqCst) {
            return Err(anyhow::anyhow!("peer down"));
        }
        self.updates.lock().unwrap().push(m.clone());
        Ok(self.answer.lock().unwrap().clone().unwrap_or(m))
    }
    async fn GetMetacacheListing(&self, _ctx: &Ctx, o: listPathOptions) -> anyhow::Result<metacache> {
        if self.fail.load(Ordering::SeqCst) {
            return Err(anyhow::anyhow!("peer down"));
        }
        self.gets.lock().unwrap().push(o.ID.clone());
        Ok(self.answer.lock().unwrap().clone().unwrap_or_default())
    }
}

pub fn vid(n: u128) -> String {
    uuid::Uuid::from_u128(n).to_string()
}

/// One xl.meta version: (version number, mod time in seconds, delete marker).
pub type Ver = (u128, i64, bool);

fn file_info(name: &str, v: Ver) -> FileInfo {
    let (n, mt, del) = v;
    let mut fi = FileInfo {
        Volume: "bucket".to_string(),
        Name: name.to_string(),
        VersionID: vid(n),
        ModTime: s3lite_time::Timestamp::from_secs_nanos(mt, 0),
        Deleted: del,
        ..Default::default()
    };
    if !del {
        fi.DataDir = vid(1000 + n);
        fi.Size = 10;
        fi.Erasure = ErasureInfo {
            Algorithm: "ReedSolomon".to_string(),
            DataBlocks: 2,
            ParityBlocks: 2,
            BlockSize: 1 << 20,
            Index: 1,
            Distribution: vec![1, 2, 3, 4],
            ..Default::default()
        };
        fi.Parts = vec![ObjectPartInfo { Number: 1, Size: 10, ActualSize: 10, ETag: "etag".to_string(), ..Default::default() }];
    }
    fi
}

/// xl.meta bytes with the given versions.
pub fn xl_bytes(name: &str, versions: &[Ver]) -> Vec<u8> {
    let mut xl = xlMetaV2::default();
    for v in versions {
        xl.AddVersion(file_info(name, *v)).expect("AddVersion");
    }
    xl.AppendTo(Vec::new()).expect("AppendTo")
}

/// An object entry with real xl.meta.
pub fn obj(name: &str, versions: &[Ver]) -> metaCacheEntry {
    metaCacheEntry { name: name.to_string(), metadata: xl_bytes(name, versions), ..Default::default() }
}

/// A live single-version object.
pub fn live(name: &str) -> metaCacheEntry {
    obj(name, &[(1, 100, false)])
}

/// An object whose latest version is a delete marker.
pub fn deleted(name: &str) -> metaCacheEntry {
    obj(name, &[(2, 200, true), (1, 100, false)])
}

/// A prefix directory entry (trailing slash, no metadata).
pub fn dir(name: &str) -> metaCacheEntry {
    assert!(name.ends_with('/'));
    metaCacheEntry { name: name.to_string(), ..Default::default() }
}

pub fn names(es: &[metaCacheEntry]) -> Vec<String> {
    es.iter().map(|e| e.name.clone()).collect()
}

pub fn sorted(entries: Vec<metaCacheEntry>) -> metaCacheEntriesSorted {
    metaCacheEntries(entries).sort()
}

/// Writes `entries` into a stream and returns the bytes.
pub async fn write_stream(entries: Vec<metaCacheEntry>) -> Vec<u8> {
    let sink = bytesBufferWriter::default();
    let mut w = newMetacacheWriter(Box::new(sink.clone()), 0);
    w.write(entries).await.expect("write");
    w.Close().await.expect("close");
    let b = sink.0.lock().unwrap().clone();
    b
}

pub fn reader(bytes: Vec<u8>) -> metacacheReader {
    newMetacacheReader(Box::new(std::io::Cursor::new(bytes)))
}

pub fn opts(bucket: &str) -> listPathOptions {
    listPathOptions { Bucket: bucket.to_string(), Recursive: true, host: Some(host()), ..Default::default() }
}

pub fn is_eof(e: &anyhow::Error) -> bool {
    format!("{:#}", e).contains("EOF")
}

pub fn ctx() -> Ctx {
    Ctx::background()
}

pub fn arc<T>(t: T) -> Arc<T> {
    Arc::new(t)
}
