use crate::tests::Reply;
use anyhow::{Error, Result, anyhow};
use async_trait::async_trait;
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_ports::cmd::engine_vocab::RestoreRequestStatus;
use s3lite_ports::cmd::object_api_interface::{DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions};
use s3lite_ports::ports::object::{
    BucketPrefix, CopyPartSpec, CopySpec, ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs,
    ListVersionsArgs, ObjectLayer, ObjectRef, PartRef, PartsPage, ReadRequest, UploadRef,
};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_services::admin_types;
use s3lite_services::cmd::AppState;
use s3lite_types::cmd::{
    BucketInfo, CompletePart, FileInfo, ListMultipartsInfo, ListObjectVersionsInfo,
    ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo, NewMultipartUploadResult,
    ObjectInfo, PartInfo, StorageInfo,
};
use s3lite_types::cmd::bucket_options::BucketOptions;
use s3lite_types::cmd::data_usage_utils::DataUsageInfo;
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use crate::tests::faulty::faulty_objects::FaultyObjects;

impl FaultyObjects {
/// Puts a faulty layer over the object layer of the server; the operations see it from the next call on.
    pub(crate) fn install(state: &'static AppState) -> Arc<FaultyObjects> {
        let inner = state.infra.object_layer().expect("object layer");
        let faulty = Arc::new(FaultyObjects { inner, failing: Mutex::new(HashMap::new()), custom: Mutex::new(HashMap::new()), versions: AtomicUsize::new(0), calls: AtomicUsize::new(0), nth: AtomicUsize::new(usize::MAX) });
        *state.infra.objects.write() = Some(faulty.clone());
        faulty
    }

/// Every call of the method fails from now on.
    pub(crate) fn fail(&self, method: &'static str) {
        self.fail_after(method, 0);
    }

/// The method passes the given number of calls, then fails.
    pub(crate) fn fail_after(&self, method: &'static str, passes: usize) {
        self.failing.lock().insert(method, passes);
    }

/// Every call of the method fails with the error `make` builds.
    pub(crate) fn fail_with(&self, method: &'static str, make: impl Fn() -> Error + Send + Sync + 'static) {
        self.custom.lock().insert(method, Arc::new(make));
    }

/// From now on the objects that a put, a copy or a completed upload answers with are said to have this many versions.
    pub(crate) fn report_versions(&self, versions: usize) {
        self.versions.store(versions, Ordering::SeqCst);
    }

pub(super) fn counted(&self, mut written: ObjectInfo) -> ObjectInfo {
        let versions = self.versions.load(Ordering::SeqCst);
        if versions > 0 {
            written.num_versions = versions as i32;
        }
        written
    }

/// The method works again.
    pub(crate) fn heal(&self, method: &'static str) {
        self.failing.lock().remove(method);
        self.custom.lock().remove(method);
    }

/// The call of the given number (counted from now on, all methods together) fails, the others pass.
    pub(crate) fn fail_nth(&self, nth: usize) {
        self.calls.store(0, Ordering::SeqCst);
        self.nth.store(nth, Ordering::SeqCst);
    }

/// Runs the request once for each storage call it makes, with that storage call failing, and gives the reply of each run.
    /// `set_up` runs before each of them (its storage calls do not fail).
    pub(crate) async fn sweep<S, SetUp, F, Fut>(&self, mut set_up: S, mut call: F) -> Vec<Reply>
    where
        S: FnMut() -> SetUp,
        SetUp: std::future::Future<Output = ()>,
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Reply>,
    {
        let mut replies = Vec::new();
        for nth in 0.. {
            self.fail_nth(usize::MAX);
            set_up().await;
            self.fail_nth(nth);
            let reply = call().await;
            if self.calls.load(Ordering::SeqCst) <= nth {
                break;
            }
            replies.push(reply);
        }
        self.fail_nth(usize::MAX);
        replies
    }

/// The error the call of `method` fails with, if it is to fail. The calls that count for `fail_nth` are the ones a request
    /// makes (its context carries the request), so the workers of the background do not move the number.
    pub(super) fn injected(&self, ctx: &Ctx, method: &'static str) -> Option<Error> {
        if !s3lite_services::internal::logger::request_info(ctx).request_id.is_empty() {
            let call = self.calls.fetch_add(1, Ordering::SeqCst);
            if call == self.nth.load(Ordering::SeqCst) {
                return Some(anyhow!("injected failure of call {call}: {method}"));
            }
        }
        if let Some(make) = self.custom.lock().get(method) {
            return Some(make());
        }
        let mut failing = self.failing.lock();
        let passes = failing.get_mut(method)?;
        if *passes > 0 {
            *passes -= 1;
            return None;
        }
        Some(anyhow!("injected failure of {method}"))
    }
}
