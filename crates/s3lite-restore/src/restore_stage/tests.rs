//! The pure decisions of a native restore: when a staged copy may be published, what the published and the taken-back entries
//! of a drive look like.
use crate::cmd::*;
use s3lite_types::cmd::FileInfo;
use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use s3lite_types::cmd::RESTORE_ATTEMPT_KEY;
use crate::cmd::RESTORE_INLINE_KEY;
use crate::cmd::RestorePublication;
use crate::cmd::RestoreStage;
use s3lite_stored_model::Revision;
use crate::cmd::file_info_revision;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use crate::internal::http as xhttp;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{ChecksumInfo, ErasureInfo, ObjectPartInfo};
use std::sync::Mutex;
use std::time::Duration;

mod restore_entry_content;
mod publication_attempts;
mod publication_lock_refusals;

#[path = "flow_tests.rs"]
mod flow_tests;

const VERSION: &str = "6c1a2f64-8f6e-4bd2-9b1e-0c7a8d9e1f23";

fn staged_version() -> FileInfo {
    FileInfo {
        version_id: VERSION.to_string(),
        size: 30,
        transition_status: lifecycle::TRANSITION_COMPLETE.to_string(),
        transition_tier: "COLD".to_string(),
        transitioned_obj_name: "remote-name".to_string(),
        transition_version_id: "remote-version".to_string(),
        parts: vec![ObjectPartInfo { number: 1, size: 10, ..Default::default() }, ObjectPartInfo { number: 2, size: 20, ..Default::default() }],
        metadata: HashMap::from([("etag".to_string(), "abc".to_string())]),
        erasure: ErasureInfo { algorithm: "ReedSolomon".to_string(), data_blocks: 2, parity_blocks: 2, block_size: 1 << 20, distribution: vec![1, 2, 3, 4], ..Default::default() },
        ..Default::default()
    }
}

fn staged(request: bool) -> RestoreStage {
    RestoreStage {
        data_dir: "new-data-dir".to_string(),
        expiry: Timestamp::from_secs_nanos(2_000_000_000, 0),
        request,
        days: 3,
        date: "Mon, 02 Jan 2006 15:04:05 GMT".to_string(),
        ..Default::default()
    }
}

fn drive_entry() -> FileInfo {
    let mut entry = staged_version();
    entry.data_dir = "old-data-dir".to_string();
    entry.metadata.insert(xhttp::AMZ_RESTORE.to_string(), "ongoing-request=\"true\"".to_string());
    entry.metadata.insert(RESTORE_ATTEMPT_KEY.to_string(), "attempt".to_string());
    entry.metadata.insert(RESTORE_INLINE_KEY.to_string(), "true".to_string());
    entry.metadata.insert("x-amz-meta-kept".to_string(), "yes".to_string());
    entry
}

fn revision_of(marker: &str) -> Revision {
    let mut entry = drive_entry();
    entry.volume = "b".to_string();
    entry.name = "o".to_string();
    entry.data_dir = "6c1a2f64-8f6e-4bd2-9b1e-0c7a8d9e1f24".to_string();
    entry.mod_time = s3lite_time::Timestamp(chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap());
    entry.metadata.insert("x-amz-meta-marker".to_string(), marker.to_string());
    file_info_revision(&entry).expect("revision")
}

fn publication() -> RestorePublication {
    RestorePublication {
        before: vec![Some(revision_of("before-0")), None],
        any_before: HashSet::from([revision_of("before-0"), revision_of("before-1")]),
        published: HashSet::from([revision_of("published")]),
        conv_keys: HashSet::from([revision_of("converged")]),
        ..Default::default()
    }
}

fn offline_restore_set() -> ErasureObjects {
    ErasureObjects {
        set_drive_count: 4,
        default_parity_count: 2,
        set_index: 0,
        pool_index: 0,
        get_disks: Arc::new(|| vec![None; 4]),
        get_lockers: Arc::new(|| panic!("the test does not acquire locks")),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps: ObjectLayerDeps::standalone(),
    }
}

fn offline_publication() -> RestorePublication {
    RestorePublication {
        bucket: "b".to_string(),
        object: "o".to_string(),
        version_id: VERSION.to_string(),
        quorum: 3,
        dist: vec![4, 2, 1, 3],
        ..Default::default()
    }
}

#[derive(Clone)]
struct RestoreLockSpy {
    fails: bool,
    acquired: Arc<AtomicUsize>,
    released: Arc<AtomicUsize>,
}

impl RestoreLockSpy {
    fn hook(&self) -> RestoreLockFn {
        let locker = Arc::new(self.clone());
        let timeout = s3lite_kernel::domain::kernel::dynamic_timeouts::new_dynamic_timeout(
            Duration::from_secs(2),
            Duration::from_secs(1),
        );
        restore_lock_fn(move || locker.clone(), timeout)
    }
}

#[derive(Debug)]
struct RestoreLockRefused;

impl std::fmt::Display for RestoreLockRefused {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("restore lock refused")
    }
}

impl std::error::Error for RestoreLockRefused {}

impl s3lite_ports::ports::locking::RWLocker for RestoreLockSpy {
    fn get_lock<'a, 'b, 'c, 'async_trait>(
        &'a self,
        ctx: &'b s3lite_ctx::Ctx,
        _timeout: &'c s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = anyhow::Result<s3lite_types::reloc::locking::LockContext>> + Send + 'async_trait>,
    >
    where
        'a: 'async_trait,
        'b: 'async_trait,
        'c: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            self.acquired.fetch_add(1, Ordering::SeqCst);
            if self.fails {
                return Err(anyhow::Error::new(RestoreLockRefused));
            }
            Ok(s3lite_types::reloc::locking::LockContext { ctx: ctx.clone(), cancel: None })
        })
    }

    fn unlock_exclusive(&self, _lock: s3lite_types::reloc::locking::LockContext) {
        self.released.fetch_add(1, Ordering::SeqCst);
    }

    fn get_r_lock<'a, 'b, 'c, 'async_trait>(
        &'a self,
        ctx: &'b s3lite_ctx::Ctx,
        _timeout: &'c s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = anyhow::Result<s3lite_types::reloc::locking::LockContext>> + Send + 'async_trait>,
    >
    where
        'a: 'async_trait,
        'b: 'async_trait,
        'c: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move { Ok(s3lite_types::reloc::locking::LockContext { ctx: ctx.clone(), cancel: None }) })
    }

    fn r_unlock(&self, _lock: s3lite_types::reloc::locking::LockContext) {}
}
