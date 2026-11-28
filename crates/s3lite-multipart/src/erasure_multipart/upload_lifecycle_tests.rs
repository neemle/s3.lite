use super::memory_drive_tests::{DriveFault, MemoryDrive};
use crate::internal::bucket::object::lock::Retention;
use crate::internal::hash;
use crate::prelude::Result;
use super::super::*;
use s3lite_time::Timestamp;
use std::future::Future;
use std::io::Cursor;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

pub(crate) const BUCKET: &str = "photos";
pub(crate) const OBJECT: &str = "archive/scan.jpg";

struct BucketRetention(bool);
s3lite_service_core::impl_hub_any!(BucketRetention);

impl BucketObjectLockQueries for BucketRetention {
    fn get_value<'store, 'bucket, 'future>(
        &'store self,
        bucket: &'bucket str,
    ) -> Pin<Box<dyn Future<Output = Result<Retention>> + Send + 'future>>
    where
        'store: 'future,
        'bucket: 'future,
        Self: 'future,
    {
        assert_eq!(bucket, BUCKET);
        Box::pin(async { Ok(Retention { lock_enabled: self.0, ..Default::default() }) })
    }
}

pub(crate) fn erasure_set() -> (ErasureObjects, Vec<Arc<MemoryDrive>>) {
    let drives: Vec<_> = (0..4).map(|index| Arc::new(MemoryDrive::new(index))).collect();
    let disks: Vec<_> = drives.iter().cloned().map(|drive| Some(drive as Arc<dyn StorageAPI>)).collect();
    let deps = ObjectLayerDeps::standalone();
    deps.buckets.bucket_object_lock_sys.svc_set(Some(Arc::new(BucketRetention(false))));
    let set = ErasureObjects {
        set_drive_count: 4,
        default_parity_count: 2,
        set_index: 0,
        pool_index: 0,
        get_disks: Arc::new(move || disks.clone()),
        get_lockers: Arc::new(|| (Vec::new(), String::new())),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps,
    };
    (set, drives)
}

pub(super) fn enable_object_lock(set: &ErasureObjects) {
    set.deps.buckets.bucket_object_lock_sys.svc_set(Some(Arc::new(BucketRetention(true))));
}

pub(super) fn upload_body(body: &'static [u8]) -> PutObjReader {
    upload_body_of_size(body, body.len() as i64)
}

pub(super) fn upload_body_of_size(body: &'static [u8], size: i64) -> PutObjReader {
    sized_upload_body(body, size)
}

pub(super) fn sized_upload_body(body: impl AsRef<[u8]> + Send + 'static, size: i64) -> PutObjReader {
    let reader = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(Cursor::new(body)))),
        hash::Options { size, actual_size: size, ..Default::default() },
    )
    .unwrap();
    new_put_obj_reader(Arc::new(reader))
}

pub(super) async fn upload_with_part(set: &ErasureObjects, body: &'static [u8]) -> (String, CompletePart) {
    let upload = set.new_multipart_upload(BUCKET, OBJECT, ObjectOptions::default()).await.unwrap();
    let part = PartRef { upload: UploadRef::new(BUCKET, OBJECT, &upload.upload_id), part_id: 1 };
    let stored = set.put_object_part(part, &mut upload_body(body), ObjectOptions::default()).await.unwrap();
    (upload.upload_id, CompletePart { part_number: 1, e_tag: stored.e_tag, ..Default::default() })
}

#[path = "multipart_completion_tests.rs"]
mod multipart_completion;
#[path = "multipart_upload_errors_tests.rs"]
mod multipart_upload_errors;
#[path = "multipart_listing_tests.rs"]
mod multipart_listing;
#[path = "multipart_part_checksums_tests.rs"]
mod multipart_part_checksums;
