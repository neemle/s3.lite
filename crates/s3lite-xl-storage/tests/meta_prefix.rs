//! The prefix of internal metadata keys is a deployment setting (`MetaPrefix`, `S3LITE_INTERNAL_META_PREFIX`): the drive
//! stores the configured prefix in xl.meta, reads both spellings, and the rest of the process only sees the logical one.
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::ports::storage::{StorageAPI, StoragePath, VersionLoc};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{new_file_info, FileInfo, new_endpoint, ObjectPartInfo, UpdateMetadataOpts};
use s3lite_types::reloc::reserved::{RESERVED_METADATA_PREFIX, RESERVED_METADATA_PREFIX_LOWER};
use s3lite_types::reloc::xl_consts::ReadOptions;
use s3lite_xl_storage::cmd::{new_xl_storage, new_xl_storage_disk_id_check, OsMetrics, XlStorageDiskIDCheck};
use s3lite_xl_storage::host::{DefaultXlStorageHost, TraceBus, XlStorageHost};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const BUCKET: &str = "bucket-a";

struct TmpDir(PathBuf);
impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn drive_dir(tag: &str) -> TmpDir {
    TmpDir(std::env::temp_dir().join(format!("s3lite-xl-metaprefix-{}-{}", tag, std::process::id())))
}

/// The default host in CI mode with a chosen prefix of internal metadata keys.
struct PrefixHost(DefaultXlStorageHost, MetaPrefix);

#[async_trait::async_trait]
impl XlStorageHost for PrefixHost {
    fn is_cicd(&self) -> bool {
        true
    }
    fn meta_prefix(&self) -> MetaPrefix {
        self.1
    }
    fn trace(&self) -> TraceBus {
        self.0.trace()
    }
    fn os_metrics(&self) -> &OsMetrics {
        self.0.os_metrics()
    }
}

fn open(dir: &Path, prefix: MetaPrefix) -> Arc<XlStorageDiskIDCheck> {
    let mut ep = new_endpoint(dir.to_str().unwrap()).unwrap();
    (ep.pool_idx, ep.set_idx, ep.disk_idx) = (0, 0, 0);
    let host: Arc<dyn XlStorageHost> = Arc::new(PrefixHost(DefaultXlStorageHost::new(), prefix));
    let xl = new_xl_storage(ep, false, host, SysDirs::standard()).unwrap();
    new_xl_storage_disk_id_check(xl, false)
}

fn version(object: &str, secs: i64) -> FileInfo {
    let mut fi = new_file_info(object, 2, 2);
    fi.volume = BUCKET.to_string();
    fi.name = object.to_string();
    fi.version_id = uuid::Uuid::new_v4().to_string();
    fi.data_dir = uuid::Uuid::new_v4().to_string();
    fi.size = 1000;
    fi.mod_time = Timestamp::from_secs_nanos(secs, 0);
    fi.erasure.index = 1;
    fi.parts = vec![ObjectPartInfo { number: 1, size: 1000, actual_size: 1000, e_tag: "etag".into(), ..Default::default() }];
    fi.metadata.insert("etag".to_string(), "0123456789abcdef".to_string());
    fi.metadata.insert(format!("{RESERVED_METADATA_PREFIX}compression"), "klauspost/compress/s2".to_string());
    fi.metadata.insert(format!("{RESERVED_METADATA_PREFIX_LOWER}actual-size"), "1000".to_string());
    fi
}

/// The drive through the storage port (the inherent methods of the wrapper have another shape).
fn api(d: &XlStorageDiskIDCheck) -> &dyn StorageAPI {
    d
}

async fn make_bucket(d: &XlStorageDiskIDCheck) {
    api(d).make_vol(&Ctx::background(), BUCKET.to_string()).await.unwrap();
}

async fn write(d: &XlStorageDiskIDCheck, fi: FileInfo) {
    let path = StoragePath::new(BUCKET, fi.name.clone());
    api(d).write_metadata(&Ctx::background(), String::new(), path, fi).await.unwrap();
}

async fn read(d: &XlStorageDiskIDCheck, object: &str, version_id: &str) -> FileInfo {
    let loc = VersionLoc { origvolume: String::new(), path: StoragePath::new(BUCKET, object), version_id: version_id.to_string() };
    api(d).read_version(&Ctx::background(), loc, ReadOptions::default()).await.unwrap()
}

fn raw_xl_meta(dir: &Path, object: &str) -> Vec<u8> {
    std::fs::read(dir.join(BUCKET).join(object).join("xl.meta")).unwrap()
}

fn contains(buf: &[u8], needle: &str) -> bool {
    buf.windows(needle.len()).any(|w| w == needle.as_bytes())
}

fn assert_logical(fi: &FileInfo) {
    assert_eq!(fi.metadata.get(&format!("{RESERVED_METADATA_PREFIX}compression")).map(String::as_str), Some("klauspost/compress/s2"));
    assert_eq!(fi.metadata.get(&format!("{RESERVED_METADATA_PREFIX_LOWER}actual-size")).map(String::as_str), Some("1000"));
    assert!(fi.metadata.keys().all(|k| !k.to_ascii_lowercase().starts_with("x-minio-internal-")), "{:?}", fi.metadata.keys());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_drive_stores_the_configured_prefix_and_reads_it_back_as_the_logical_one() {
    for p in [MetaPrefix::S3lite, MetaPrefix::Upstream] {
        let dir = drive_dir(&format!("roundtrip-{p:?}"));
        let d = open(&dir.0, p);
        make_bucket(&d).await;
        let fi = version("photos/cat.jpg", 1_700_000_000);
        let vid = fi.version_id.clone();
        write(&d, fi).await;

        let raw = raw_xl_meta(&dir.0, "photos/cat.jpg");
        let other = if p == MetaPrefix::S3lite { MetaPrefix::Upstream } else { MetaPrefix::S3lite };
        assert!(contains(&raw, &format!("{}compression", p.canonical())), "{p:?}: stored under the configured prefix");
        assert!(!contains(&raw, other.canonical()) && !contains(&raw, other.lower()), "{p:?}: no trace of the other prefix");
        assert_logical(&read(&d, "photos/cat.jpg", &vid).await);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mixed_volume_serves_objects_of_both_prefixes() {
    let dir = drive_dir("mixed");
    let up = open(&dir.0, MetaPrefix::Upstream);
    make_bucket(&up).await;
    let old = version("old-object", 1_700_000_000);
    let old_id = old.version_id.clone();
    write(&up, old).await;
    assert!(contains(&raw_xl_meta(&dir.0, "old-object"), MetaPrefix::Upstream.canonical()));
    drop(up);

    // The same drive, now served with the default prefix: the old object reads correctly, a new one is written with the
    // configured prefix.
    let own = open(&dir.0, MetaPrefix::S3lite);
    let new = version("new-object", 1_700_000_100);
    let new_id = new.version_id.clone();
    write(&own, new).await;
    assert!(contains(&raw_xl_meta(&dir.0, "new-object"), MetaPrefix::S3lite.canonical()));
    assert!(!contains(&raw_xl_meta(&dir.0, "new-object"), MetaPrefix::Upstream.canonical()));
    assert_logical(&read(&own, "old-object", &old_id).await);
    assert_logical(&read(&own, "new-object", &new_id).await);

    // Rewriting the old object's metadata moves it to the configured prefix; nothing is lost.
    let mut fi = read(&own, "old-object", &old_id).await;
    fi.metadata.insert("x-amz-meta-note".to_string(), "n".to_string());
    let path = StoragePath::new(BUCKET, "old-object");
    api(&own).update_metadata(&Ctx::background(), path, fi, UpdateMetadataOpts::default()).await.unwrap();
    let raw = raw_xl_meta(&dir.0, "old-object");
    assert!(contains(&raw, MetaPrefix::S3lite.canonical()) && !contains(&raw, MetaPrefix::Upstream.canonical()));
    let back = read(&own, "old-object", &old_id).await;
    assert_logical(&back);
    assert_eq!(back.metadata.get("x-amz-meta-note").map(String::as_str), Some("n"));
    drop(own);

    // And served with the upstream prefix again, the object written under the default one still reads.
    let up = open(&dir.0, MetaPrefix::Upstream);
    assert_logical(&read(&up, "new-object", &new_id).await);
}
