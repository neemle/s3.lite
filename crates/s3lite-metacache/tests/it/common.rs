//! Shared doubles and builders: the fake `MetacacheHost`, the fake remote peer, xl.meta entry builders, stream helpers.
#![allow(dead_code)]
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_metacache::cmd::metacache::Metacache;
use s3lite_s2 as s2;
use anyhow::anyhow;
use s3lite_metacache::cmd::{
    BytesBufferWriter, MemSink, MetaCacheEntries, MetaCacheEntriesSorted, MetaCacheEntry,
    MetacacheManager, MetacacheReader, metacache, new_metacache_reader, new_metacache_writer,
};
use s3lite_metacache::cmd::metacache_set::ListPathOptions;
use s3lite_ports::ports::storage::StorageAPI;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;e_metacache::cmd::{
    BytesBufferWriter, MemSink, MetaCacheEntries, MetaCacheEntriesSorted, MetaCacheEntry,
    MetacacheManager, MetacacheReader, metacache, new_metacache_reader, new_metacache_writer,
};
use s3lite_metacache::cmd::metacache_set::ListPathOptions;
use s3lite_ports::ports::storage::StorageAPI;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;e_metacache::cmd::{
    BytesBufferWriter, MemSink, MetaCacheEntries, MetaCacheEntriesSorted, MetaCacheEntry,
    MetacacheManager, MetacacheReader, metacache, new_metacache_reader, new_metacache_writer,
};
use s3lite_metacache::cmd::metacache_set::ListPathOptions;
use s3lite_ports::ports::storage::StorageAPI;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::{BucketListingMeta, DeleteAllSupport, MetacacheHost, MetacachePeer};
use s3lite_types::cmd::{ErasureInfo, FileInfo, ObjectPartInfo, XlMetaV2, XlMetaV2VersionHeader};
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
    fn trigger_expiry_and_repl(&self, _ctx: &Ctx, _o: &ListPathOptions, entry: &mut MetaCacheEntry) -> bool {
        if entry.name == "panic-entry" {
            panic!("expiry hook panicked");
        }
        self.trigger_calls.lock().unwrap().push(entry.name.clone());
        self.skip_names.lock().unwrap().contains(&entry.name)
    }
}

/// A host that prints the listing debug output (the shared host keeps it off).
pub struct DebugHost;

#[async_trait]
impl MetacacheHost for DebugHost {
    fn debug_log(&self) -> bool {
        true
    }
}

static ENV: OnceLock<Arc<FakeEnv>> = OnceLock::new();
static MGR: OnceLock<Arc<MetacacheManager>> = OnceLock::new();

fn shared() -> &'static Arc<FakeEnv> {
    ENV.get_or_init(|| {
        let entry = Arc::new(FakeEnv::default());
        entry.ready.store(true, Ordering::SeqCst);
        *entry.support.lock().unwrap() = Some(DeleteAllSupport::Supported);
        entry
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
pub fn manager() -> &'static Arc<MetacacheManager> {
    MGR.get_or_init(|| MetacacheManager::new(host()))
}

/// Remote peer double that answers from a shared in-memory cache table and counts calls.
#[derive(Default)]
pub struct FakePeer {
    pub updates: Mutex<Vec<Metacache>>,
    pub gets: Mutex<Vec<String>>,
    pub answer: Mutex<Option<Metacache>>,
    pub fail: AtomicBool,
}

#[async_trait]
impl MetacachePeer for FakePeer {
    async fn update_metacache_listing(&self, _ctx: &Ctx, metacache: Metacache) -> anyhow::Result<Metacache> {
        if self.fail.load(Ordering::SeqCst) {
            return Err(anyhow::anyhow!("peer down"));
        }
        self.updates.lock().unwrap().push(metacache.clone());
        Ok(self.answer.lock().unwrap().clone().unwrap_or(metacache))
    }
    async fn get_metacache_listing(&self, _ctx: &Ctx, list_path_options: ListPathOptions) -> anyhow::Result<Metacache> {
        if self.fail.load(Ordering::SeqCst) {
            return Err(anyhow::anyhow!("peer down"));
        }
        self.gets.lock().unwrap().push(list_path_options.id);
        Ok(self.answer.lock().unwrap().clone().unwrap_or_default())
    }
}

pub fn vid(n: u128) -> String {
    uuid::Uuid::from_u128(n).to_string()
}

/// One xl.meta version: (version number, mod time in seconds, delete marker).
pub type Ver = (u128, i64, bool);

pub fn file_info(name: &str, ver: Ver) -> FileInfo {
    let (n, mt, del) = ver;
    let mut fi = FileInfo {
        volume: "bucket".to_string(),
        name: name.to_string(),
        version_id: vid(n),
        mod_time: s3lite_time::Timestamp::from_secs_nanos(mt, 0),
        deleted: del,
        ..Default::default()
    };
    if !del {
        fi.data_dir = vid(1000 + n);
        fi.size = 10;
        fi.erasure = ErasureInfo {
            algorithm: "ReedSolomon".to_string(),
            data_blocks: 2,
            parity_blocks: 2,
            block_size: 1 << 20,
            index: 1,
            distribution: vec![1, 2, 3, 4],
            ..Default::default()
        };
        fi.parts = vec![ObjectPartInfo { number: 1, size: 10, actual_size: 10, e_tag: "etag".to_string(), ..Default::default() }];
    }
    fi
}

/// xl.meta bytes with the given versions.
pub fn xl_bytes(name: &str, versions: &[Ver]) -> Vec<u8> {
    let mut xl = XlMetaV2::default();
    for version in versions {
        xl.add_version(file_info(name, *version)).expect("AddVersion");
    }
    xl.append_to(Vec::new()).expect("AppendTo")
}

/// An object entry whose xl.meta carries version headers that `edit` changed (called with the position of the version).
pub fn obj_edited(name: &str, versions: &[Ver], edit: impl Fn(usize, &mut XlMetaV2VersionHeader)) -> MetaCacheEntry {
    let mut xl = XlMetaV2::default();
    for test_version in versions {
        xl.add_version(file_info(name, *test_version)).expect("AddVersion");
    }
    for (index, version) in xl.versions.iter_mut().enumerate() {
        edit(index, &mut version.header);
    }
    MetaCacheEntry { name: name.to_string(), metadata: xl.append_to(Vec::new()).expect("AppendTo"), ..Default::default() }
}

/// An object entry with one version whose file info `edit` changed before it was written.
pub fn obj_with_info(name: &str, version: Ver, edit: impl FnOnce(&mut FileInfo)) -> MetaCacheEntry {
    let mut info = file_info(name, version);
    edit(&mut info);
    let mut xl = XlMetaV2::default();
    xl.add_version(info).expect("AddVersion");
    MetaCacheEntry { name: name.to_string(), metadata: xl.append_to(Vec::new()).expect("AppendTo"), ..Default::default() }
}

/// An object entry with real xl.meta.
pub fn obj(name: &str, versions: &[Ver]) -> MetaCacheEntry {
    MetaCacheEntry { name: name.to_string(), metadata: xl_bytes(name, versions), ..Default::default() }
}

/// A live single-version object.
pub fn live(name: &str) -> MetaCacheEntry {
    obj(name, &[(1, 100, false)])
}

/// An object whose latest version is a delete marker.
pub fn deleted(name: &str) -> MetaCacheEntry {
    obj(name, &[(2, 200, true), (1, 100, false)])
}

/// A prefix directory entry (trailing slash, no metadata).
pub fn dir(name: &str) -> MetaCacheEntry {
    assert!(name.ends_with('/'));
    MetaCacheEntry { name: name.to_string(), ..Default::default() }
}

pub fn names(es: &[MetaCacheEntry]) -> Vec<String> {
    es.iter().map(|entry| entry.name.clone()).collect()
}

pub fn sorted(entries: Vec<MetaCacheEntry>) -> MetaCacheEntriesSorted {
    MetaCacheEntries(entries).sort()
}

/// Writes `entries` into a stream and returns the bytes.
pub async fn write_stream(entries: Vec<MetaCacheEntry>) -> Vec<u8> {
    let sink = BytesBufferWriter::default();
    let mut w = new_metacache_writer(Box::new(sink.clone()), 0);
    w.write(entries).await.expect("write");
    w.close().await.expect("close");
    
    sink.0.lock().unwrap().clone()
}

pub fn reader(bytes: Vec<u8>) -> MetacacheReader {
    new_metacache_reader(Box::new(std::io::Cursor::new(bytes)))
}

pub fn opts(bucket: &str) -> ListPathOptions {
    ListPathOptions { bucket: bucket.to_string(), recursive: true, host: Some(host()), ..Default::default() }
}

pub fn is_eof(error: &anyhow::Error) -> bool {
    format!("{error:#}").contains("EOF")
}

pub fn ctx() -> Ctx {
    Ctx::background()
}

pub fn arc<T>(token: T) -> Arc<T> {
    Arc::new(token)
}

/// The S2 compressed form of raw msgp bytes (its own thread and runtime: callable from sync and async tests alike).
pub fn s2_of(raw: &[u8]) -> Vec<u8> {
    // its own thread and runtime: callable from sync and from async tests alike
    let raw = raw.to_vec();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let sink = MemSink::default();
            let mut w = s2::new_writer(sink.clone(), vec![]);
            w.write_from(&raw).await.unwrap();
            w.close().await.unwrap();
            sink.0.lock().unwrap().clone()
        })
    })
    .join()
    .unwrap()
}

// raw msgp elements
pub const VERSION2: u8 = 0x02;
pub const TRUE: u8 = 0xc3;
pub const FALSE: u8 = 0xc2;

pub fn str_(text: &str) -> Vec<u8> {
    let mut items = vec![0xa0 | text.len() as u8];
    items.extend_from_slice(text.as_bytes());
    items
}

pub fn bin(bytes: &[u8]) -> Vec<u8> {
    let mut value = match u8::try_from(bytes.len()) {
        Ok(size) => vec![0xc4, size],
        Err(_) => [&[0xc5][..], &u16::try_from(bytes.len()).expect("a short blob").to_be_bytes()].concat(),
    };
    value.extend_from_slice(bytes);
    value
}

pub fn raw_stream(entries: &[(&str, &[u8])], terminated: bool) -> Vec<u8> {
    let mut raw = vec![VERSION2];
    for (n, message) in entries {
        raw.push(TRUE);
        raw.extend(str_(n));
        raw.extend(bin(message));
    }
    if terminated {
        raw.push(FALSE);
    }
    raw
}
