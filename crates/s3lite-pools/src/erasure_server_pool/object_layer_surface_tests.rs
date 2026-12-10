//! The object-layer surface of a node whose drives are all in memory: the calls the rest of the server makes
//! through `dyn ObjectLayer` and the answer the pools node gives for each of them — the buckets and the three
//! listings of a bucket, one name written, read, copied, tagged and deleted, the parts of a multipart upload,
//! and the administration of the node: its health, its storage, its drives, its healing and its shutdown.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool::tier_fixture_tests::*;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_errkit::find as find_err;
use s3lite_ports::ports::object::{ObjectLayer, ReadRequest};
use s3lite_types::{
    cmd::{CompletePart, InvalidUploadID},
    reloc::api_shapes::MAX_PARTS_LIST,
};
use std::sync::{Arc, Mutex};
use tokio::io::AsyncReadExt;

mod surface_bucket_answers;
mod surface_node_health;

/// A bucket a test makes through the surface and removes again.
const MADE_BUCKET: &str = "surface";
/// The name the surface writes, lists, copies, tags and deletes.
const SURFACE_OBJECT: &str = "archive/note.txt";
/// The name a server-side copy of that name leaves behind.
const COPIED_OBJECT: &str = "archive/copy.txt";
/// The name a multipart upload assembles part by part.
const UPLOAD_OBJECT: &str = "archive/big.bin";
/// A completion applies the S3 part rule: every part but the last is at least 5 MiB.
const FIRST_PART_LEN: usize = 5 * 1024 * 1024;
const FIRST_PART: &[u8] = b"the first part of a large object";
const SECOND_PART: &[u8] = b"and its second part";
/// A parts listing that asks for every part one upload can hold; a zero here means "list nothing".
const ALL_PARTS: PartsPage = PartsPage { part_number_marker: 0, max_parts: MAX_PARTS_LIST as i32 };
/// A well-formed upload ID of the form the server issues, which no pool was ever asked to start.
const UNKNOWN_UPLOAD: &str = "MGYwZTBkMGMtMGIwYS00OTA4LTg3MDYtMDUwNDAzMDIwMTAweDE3MDAwMDAwMDAwMDAwMDAwMDA";

/// The node held the way the S3 layer and the administration hold it: only through the object-layer trait.
fn surface(pools: &Arc<ErasureServerPools>) -> Arc<dyn ObjectLayer> {
    pools.clone()
}

/// The bytes of a part large enough that a completion accepts it as a non-final part.
fn first_part() -> Vec<u8> {
    (0..FIRST_PART_LEN).map(|index| (index % 251) as u8).collect()
}

/// The names of a walk that answered no error; an item answered with an error fails the test.
fn walked_names(items: &[ItemOrErr<ObjectInfo>]) -> Vec<String> {
    items
        .iter()
        .map(|item| {
            assert!(item.err.is_none(), "the walk answered an error: {}", item.err.as_ref().unwrap());
            item.item.name.clone()
        })
        .collect()
}

/// The source of a copy the way the S3 layer hands it: the metadata of the source version plus the
/// reader over its content, which a copy that cannot update in place writes again.
fn copy_source(info: &ObjectInfo, bytes: &[u8]) -> ObjectInfo {
    let mut info = info.clone();
    info.put_obj_reader = Some(Arc::new(body_of(bytes)));
    info
}

/// The healing of one version, recording the name it was handed.
fn healing(record: Arc<Mutex<Vec<String>>>) -> HealObjectFn {
    Arc::new(move |bucket: String, name: String, _: String, _: admin_types::HealScanMode| {
        let record = record.clone();
        Box::pin(async move {
            record.lock().unwrap().push(format!("{bucket}/{name}"));
            Ok(())
        })
    })
}

/// The POST of a client who wants a version back for `days` and no longer than `expiry`.
fn post(days: i32, expiry: s3lite_time::Timestamp) -> ObjectOptions {
    ObjectOptions {
        transition: TransitionOptions {
            restore_request: Some(Arc::new(RestoreObjectRequest { days, ..Default::default() })),
            restore_expiry: expiry,
            ..Default::default()
        },
        ..Default::default()
    }
}
