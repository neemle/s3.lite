//! The drives of this node that wait on a faulty drive, as the service calls and the peer report them.
use super::scripted_drive::ScriptedDrive;
use crate::cmd::peer_rest_server::waiting_drives_node;
use s3lite_config::internal::config::drive;
use s3lite_crypto::internal::crypto::Type;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_services::cmd::AppState;
use s3lite_types::cmd::HTTPRangeSpecMethods;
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
use std::collections::HashMap;
use std::sync::Arc;

fn node_with(drives: Vec<ScriptedDrive>) -> &'static AppState {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    let map: HashMap<String, Arc<dyn StorageAPI>> = drives.into_iter().map(|drive| (drive.endpoint().string(), Arc::new(drive) as Arc<dyn StorageAPI>)).collect();
    state.infra.drives.replace_map(map);
    state
}

#[tokio::test]
async fn only_a_faulty_drive_with_waiting_calls_is_reported() {
    let state = node_with(vec![
        ScriptedDrive::faulty("/mnt/hung", 3),
        ScriptedDrive::faulty("/mnt/idle", 0),
        ScriptedDrive::healthy("/mnt/busy", 5),
    ]);
    let waiting = waiting_drives_node(&state.infra).await;
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    assert_eq!(waiting["/mnt/hung"].total_waiting, 3);
}

#[tokio::test]
async fn a_node_without_drives_reports_none() {
    assert!(waiting_drives_node(&node_with(Vec::new()).infra).await.is_empty());
}
