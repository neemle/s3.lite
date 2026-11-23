//! The adapters between the grid and the async handlers of the storage server, and the report of the errors of a drive at
//! start-up (fatal when the server starts, logged once when a drive comes back).
use anyhow::anyhow;
use crate::cmd::peer_rest_server::no_payload;
use crate::cmd::storage_rest_server::{grid_single, grid_stream, log_fatal_errs};
use s3lite_services::cmd::{BucketMetadataStore, NotificationRules, RemoteTargetAdministration};
use s3lite_types::cmd::{VolInfo, endpoint};
use s3lite_types::cmd::endpoint::Endpoint;
use s3lite_types::cmd::storage_errors::StorageError;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::internal::grid;
use crate::internal::logger;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use std::sync::{Arc, Once};
use tokio::sync::mpsc;

thread_local! {
    /// The fatal reports of the thread: a test counts the ones it made itself, whatever the other tests report meanwhile.
    static EXITS: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

/// A fatal report ends the process; here it is counted instead (the count of the calling thread).
pub(super) fn count_exits() -> i32 {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| *logger::EXIT_FUNC.write() = Arc::new(|_| EXITS.with(|exits| exits.set(exits.get() + 1))));
    EXITS.with(std::cell::Cell::get)
}

fn drive_endpoint() -> Endpoint {
    Endpoint { url: s3lite_urlkit::URL { path: "/mnt/drive1".to_string(), host: "node1:9000".to_string(), ..Default::default() }, is_local: true, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_unary_handler_answers_the_payload_or_the_default_of_a_failed_call() {
    let call = grid_single::<VolInfoRequest, VolInfo, Option<Box<VolInfo>>, _>(|request| {
        Box::pin(async move {
            match request.name.as_str() {
                "" => (None, grid::new_remote_err_string("no volume named")),
                name => (Some(Box::new(VolInfo { name: name.to_string(), ..Default::default() })), None),
            }
        })
    });
    let (volume, error) = call(&mut VolInfoRequest { name: "photos".to_string() });
    assert_eq!((volume.name.as_str(), error), ("photos", None));
    let (volume, error) = call(&mut VolInfoRequest::default());
    assert_eq!((volume.name.as_str(), error.map(|error| error.0).as_deref()), ("", Some("no volume named")));
    let no_payload = grid_single::<VolInfoRequest, grid::NoPayload, grid::NoPayload, _>(|_| Box::pin(async { (grid::NoPayload::default(), None) }));
    assert!(no_payload(&mut VolInfoRequest::default()).1.is_none());
}

#[derive(Default)]
struct VolInfoRequest {
    name: String,
}

#[tokio::test]
async fn a_streaming_handler_forwards_what_it_sends_until_it_ends() {
    let stream = grid_stream::<String, String, _>(|_ctx, payload, out| {
        Box::pin(async move {
            for part in 0..3 {
                let _ = out.send(Box::new(format!("{payload}-{part}"))).await;
            }
            grid::new_remote_err_string("stream over")
        })
    });
    let (out, mut received) = mpsc::channel(8);
    let answer = stream(grid::Ctx::background(), "chunk".to_string(), out).await;
    assert_eq!(answer.map(|error| error.0).as_deref(), Some("stream over"));
    let mut chunks = Vec::new();
    while let Some(chunk) = received.recv().await {
        chunks.push(chunk);
    }
    assert_eq!(chunks, ["chunk-0", "chunk-1", "chunk-2"]);
}

#[tokio::test]
async fn a_streaming_handler_stops_forwarding_when_the_caller_is_gone() {
    let stream = grid_stream::<String, String, _>(|_ctx, _payload, out| {
        Box::pin(async move {
            for part in 0..50 {
                if out.send(Box::new(part.to_string())).await.is_err() {
                    return grid::new_remote_err_string("receiver is gone");
                }
            }
            None
        })
    });
    let (out, received) = mpsc::channel(1);
    drop(received);
    let answer = stream(grid::Ctx::background(), String::new(), out).await;
    assert_eq!(answer.map(|error| error.0).as_deref(), Some("receiver is gone"));
}

/// The exits are counted by a hook of the whole process, so the two kinds of start are checked one after the other.
#[test]
fn a_drive_error_ends_the_process_at_start_up_only() {
    let before = count_exits();
    let endpoint = drive_endpoint();
    let nameless = Endpoint::default();
    let kinds = [
        StorageError::XLBackend,
        StorageError::UnsupportedDisk,
        StorageError::DiskNotDir,
        StorageError::DiskAccessDenied,
        StorageError::FaultyDisk,
        StorageError::DiskFull,
        StorageError::InconsistentDisk,
    ];
    for kind in kinds {
        log_fatal_errs(&anyhow::Error::new(kind), &endpoint, false);
    }
    log_fatal_errs(&anyhow!("something unexpected"), &endpoint, false);
    let host_only = Endpoint { url: s3lite_urlkit::URL { host: "node1:9000".to_string(), ..Default::default() }, is_local: true, ..Default::default() };
    for kind in [StorageError::UnsupportedDisk, StorageError::DiskNotDir, StorageError::DiskAccessDenied] {
        log_fatal_errs(&anyhow::Error::new(kind), &host_only, false);
    }
    assert_eq!(count_exits() - before, 3 + 2, "only a wrong backend, an unsupported drive and a drive that is no directory end the process after the start-up");

    let before = count_exits();
    for kind in kinds {
        log_fatal_errs(&anyhow::Error::new(kind), &endpoint, true);
        log_fatal_errs(&anyhow::Error::new(kind), &nameless, true);
    }
    log_fatal_errs(&anyhow!("something unexpected"), &endpoint, true);
    assert_eq!(count_exits() - before, 2 * kinds.len() as i32 + 1, "at the start-up every drive error ends the process, the unexpected one too");
}
