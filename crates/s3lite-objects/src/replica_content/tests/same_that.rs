use crate::prelude::*;
use crate::*;
use crate::replica_content::Arc;
use crate::replica_content::HashMap;
use crate::verify_locked_replica;
use crate::internal::crypto;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::readers::GetObjectReader;
use std::sync::atomic::{AtomicUsize, Ordering};
use crate::replica_content::tests::counters::Counters;
use crate::replica_content::tests::constants::FAR_FUTURE;

/// A reader of an object over `reader`, whose clean-up adds to `closed`.
pub(super) fn counted(reader: Box<dyn tokio::io::AsyncRead + Send + Unpin>, closed: Arc<AtomicUsize>) -> GetObjectReader {
    let clean_up: Box<dyn FnOnce() + Send> = Box::new(move || {
        closed.fetch_add(1, Ordering::SeqCst);
    });
    GetObjectReader { reader, obj_info: ObjectInfo::default(), clean_up_fns: vec![clean_up], once: std::sync::Once::new() }
}

fn metadata(entries: &[(String, &str)]) -> HashMap<String, String> {
    entries.iter().map(|(key, value)| (key.clone(), value.to_string())).collect()
}

/// A stored version protected by a legal hold.
pub(super) fn held() -> ObjectInfo {
    ObjectInfo { bucket: "bucket".to_string(), name: "object".to_string(), version_id: "version-1".to_string(), user_defined: metadata(&[(legal_hold_key(), "ON")]), ..Default::default() }
}

/// A stored version under a COMPLIANCE retention until the given time.
pub(super) fn compliant(until: &str) -> ObjectInfo {
    let mut stored = held();
    stored.user_defined = metadata(&[(mode_key(), "COMPLIANCE"), (retain_until_key(), until)]);
    stored
}

fn with_user_defined(mut object: ObjectInfo, entries: &[(&str, &str)]) -> ObjectInfo {
    for (key, value) in entries {
        object.user_defined.insert(key.to_string(), value.to_string());
    }
    object
}

pub(super) fn is_locked(error: &Error) -> bool {
    error.downcast_ref::<ObjectLocked>().is_some()
}

pub(super) async fn verify(incoming: &ObjectInfo, stored: &ObjectInfo, incoming_bytes: &[u8], stored_bytes: &[u8]) -> (Result<()>, Counters, Counters) {
    let (incoming_counters, stored_counters) = (Counters::default(), Counters::default());
    let outcome = verify_locked_replica(&Ctx::background(), incoming, stored, incoming_counters.serving(incoming_bytes.to_vec()), stored_counters.serving(stored_bytes.to_vec())).await;
    (outcome, incoming_counters, stored_counters)
}

fn replica_set_without_drives() -> ErasureObjects {
    ErasureObjects {
        set_drive_count: 3,
        default_parity_count: 1,
        set_index: 0,
        pool_index: 0,
        get_disks: Arc::new(|| panic!("this fixture does not access drives")),
        get_lockers: Arc::new(|| (Vec::new(), String::new())),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps: ObjectLayerDeps::standalone(),
    }
}

fn staged_metadata(incoming: ObjectInfo) -> crate::replica_content::StagedContent {
    crate::replica_content::StagedContent {
        erasure_objects: replica_set_without_drives(),
        bucket: "photos".to_owned(),
        object: encode_dir_object("reports/"),
        stage_bucket: "staging".to_owned(),
        stage_object: "fixed-stage".to_owned(),
        metadata: Vec::new(),
        disks: Vec::new(),
        options: ObjectOptions::default(),
        incoming,
        file_info: FileInfo::default(),
    }
}

pub(super) fn ssec_object(actual_size: i64) -> ObjectInfo {
    ObjectInfo {
        bucket: "bucket".to_string(),
        name: "object".to_string(),
        size: actual_size + 32,
        actual_size: Some(actual_size),
        user_defined: metadata(&[
            (legal_hold_key(), "ON"),
            (crypto::META_IV.to_string(), "iv"),
            (crypto::META_ALGORITHM.to_string(), "algorithm"),
            (crypto::META_SEALED_KEY_SSEC.to_string(), "sealed key"),
        ]),
        ..Default::default()
    }
}

/// A customer-key multipart object whose parts hold the given numbers of plain bytes each (sealed in packages of the stream
/// cipher, 32 bytes more each).
pub(super) fn multipart(plain_sizes: &[i64], e_tag: &str) -> ObjectInfo {
    let mut object = with_user_defined(ssec_object(plain_sizes.iter().sum()), &[(crypto::META_MULTIPART, "")]);
    object.e_tag = e_tag.to_string();
    object.parts = plain_sizes.iter().enumerate().map(|(index, plain)| ObjectPartInfo { number: index + 1, size: plain + 32, actual_size: *plain, ..Default::default() }).collect();
    object
}

mod replica_version_tests;
mod object_replica_tests;
