use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::{self, Message, ws, wsutil};
use s3lite_ports::cmd::storage_interface::StorageAPI;
use s3lite_ports::ports::storage::{RenameMove, StoragePath};
use s3lite_types::cmd::{
    DiskInfo, DiskInfoOptions, FileInfo, RenameDataHandlerParams, RenameDataInlineHandlerParams, RenameDataResp,
    RenameOptions, StorageError, VolInfo, new_endpoint,
};
use tokio::io::DuplexStream;

use super::rest_peer::in_memory_http_peer;
use crate::cmd::{StorageRESTClient, new_storage_rest_client};

mod peer_grid_tests;
mod peer_status_tests;
mod peer_stream_tests;
mod peer_workflow_tests;
mod storage_stream_tests;
mod storage_version_tests;

const DRIVE: &str = "/disks/drive-b";
const WAIT: Duration = Duration::from_secs(5);

struct GridPeer {
    ctx: Ctx,
    manager: Arc<grid::Manager>,
    remote: &'static str,
    wire: DuplexStream,
}

impl GridPeer {
    async fn connect() -> Self {
        let ctx = Ctx::background();
        let (client, mut wire) = tokio::io::duplex(4096);
        let client = Arc::new(Mutex::new(Some(client)));
        let node_a = "http://node-a.example.test:9000";
        let node_b = "http://node-b.example.test:9000";
        let manager_for = |local: &str| {
            let client = client.clone();
            grid::new_manager(
                ctx.clone(),
                grid::ManagerOptions {
                    local: local.into(),
                    hosts: vec![node_a.into(), node_b.into()],
                    dialer: Some(Arc::new(move |_, _| {
                        let connection = client.lock().unwrap().take();
                        Box::pin(async move {
                            connection
                                .map(|stream| Box::new(stream) as grid::NetConn)
                                .ok_or_else(|| anyhow::anyhow!("test peer disconnected"))
                        })
                    })),
                    auth_token: Some(Arc::new(|_| Ok(()))),
                    auth_fn: Some(Arc::new(String::new)),
                    ..Default::default()
                },
            )
            .unwrap()
        };
        let first = manager_for(node_a);
        let (manager, remote) = if first.connection(node_b).unwrap().should_connect() {
            (first, node_b)
        } else {
            (manager_for(node_b), node_a)
        };
        let (_, connect) = receive(&mut wire).await;
        assert_eq!(connect.op, grid::OP_CONNECT);
        reply(
            &mut wire,
            Message {
                op: grid::OP_CONNECT_RESPONSE,
                payload: Some(
                    grid::ConnectResp {
                        id: [3; 16],
                        accepted: true,
                        ..Default::default()
                    }
                    .marshal_msg(Vec::new())
                    .unwrap(),
                ),
                ..Default::default()
            },
        )
        .await;
        manager
            .connection(remote)
            .unwrap()
            .wait_for_connect(ctx.with_timeout(WAIT))
            .await
            .unwrap();
        Self {
            ctx,
            manager,
            remote,
            wire,
        }
    }

    fn drive(&self) -> StorageRESTClient {
        let endpoint = new_endpoint(&format!("{}{DRIVE}", self.remote)).unwrap();
        let (host, _) = in_memory_http_peer(200, Vec::new());
        let drive = new_storage_rest_client(endpoint, false, &self.manager, host).unwrap();
        drive.set_disk_id("drive-b-id");
        drive
    }

    fn register_stream(&self, handler: grid::HandlerID, subroute: &str, capacity: i32) {
        self.manager
            .register_streaming_handler(
                handler,
                grid::StreamHandler {
                    handle: Arc::new(|_, _, _| {
                        Box::pin(async { panic!("the dialer double is the only peer in this unit") })
                    }),
                    subroute: subroute.into(),
                    out_capacity: capacity,
                },
            )
            .unwrap();
    }
}

impl Drop for GridPeer {
    fn drop(&mut self) {
        self.ctx.cancel();
    }
}

async fn receive(wire: &mut DuplexStream) -> (Option<grid::SubHandlerID>, Message) {
    let (frame, _) = tokio::time::timeout(WAIT, wsutil::read_client_data(wire))
        .await
        .expect("grid message")
        .unwrap();
    let mut message = Message::default();
    let (route, remaining) = message.parse(&frame).unwrap();
    assert!(remaining.is_empty());
    (route, message)
}

async fn reply(wire: &mut DuplexStream, message: Message) {
    wsutil::write_message(
        wire,
        ws::STATE_SERVER_SIDE,
        ws::OP_BINARY,
        message.marshal_msg(Vec::new()).unwrap(),
    )
    .await
    .unwrap();
}

async fn storage_request<T>(
    wire: &mut DuplexStream,
    call: impl Future<Output = T>,
    handler: grid::HandlerID,
    response: Result<Vec<u8>, StorageError>,
) -> (T, Vec<u8>) {
    grid_request(wire, call, handler, Some(DRIVE), response).await
}

async fn grid_request<T>(
    wire: &mut DuplexStream,
    call: impl Future<Output = T>,
    handler: grid::HandlerID,
    subroute: Option<&str>,
    response: Result<Vec<u8>, StorageError>,
) -> (T, Vec<u8>) {
    let remote = async {
        let (route, request) = receive(wire).await;
        assert_eq!(request.op, grid::OP_REQUEST);
        assert_eq!(request.handler, handler);
        assert_eq!(route, subroute.map(|path| grid::make_sub_handler_id(handler, path)));
        let (flags, payload) = match response {
            Ok(data) => (grid::FLAG_EOF, data),
            Err(error) => (
                grid::FLAG_EOF | grid::FLAG_PAYLOAD_IS_ERR,
                error.to_string().into_bytes(),
            ),
        };
        reply(
            wire,
            Message {
                op: grid::OP_RESPONSE,
                mux_id: request.mux_id,
                flags,
                payload: Some(payload),
                ..Default::default()
            },
        )
        .await;
        request.payload.unwrap_or_default()
    };
    tokio::time::timeout(WAIT, async { tokio::join!(call, remote) })
        .await
        .unwrap()
}

async fn storage_stream<T>(
    wire: &mut DuplexStream,
    call: impl Future<Output = T>,
    handler: grid::HandlerID,
    frames: Vec<Vec<u8>>,
    error: Option<StorageError>,
) -> (T, Vec<u8>) {
    grid_stream(wire, call, handler, Some(DRIVE), frames, error).await
}

async fn grid_stream<T>(
    wire: &mut DuplexStream,
    call: impl Future<Output = T>,
    handler: grid::HandlerID,
    subroute: Option<&str>,
    frames: Vec<Vec<u8>>,
    error: Option<StorageError>,
) -> (T, Vec<u8>) {
    let remote = async {
        let (route, request) = receive(wire).await;
        assert_eq!(request.op, grid::OP_CONNECT_MUX);
        assert_eq!(request.handler, handler);
        assert_eq!(route, subroute.map(|path| grid::make_sub_handler_id(handler, path)));
        reply(
            wire,
            Message {
                op: grid::OP_ACK_MUX,
                mux_id: request.mux_id,
                ..Default::default()
            },
        )
        .await;
        let mut seq = 1;
        let mut frames = frames.into_iter().peekable();
        while let Some(payload) = frames.next() {
            reply(
                wire,
                Message {
                    op: grid::OP_MUX_SERVER_MSG,
                    mux_id: request.mux_id,
                    seq,
                    payload: Some(payload),
                    ..Default::default()
                },
            )
            .await;
            seq += 1;
            if frames.peek().is_some() {
                let (_, credit) = receive(wire).await;
                assert_eq!(credit.op, grid::OP_UNBLOCK_SRV_MUX);
                assert_eq!(credit.mux_id, request.mux_id);
            }
        }
        let (flags, payload) = match error {
            None => (grid::FLAG_EOF, None),
            Some(error) => (
                grid::FLAG_EOF | grid::FLAG_PAYLOAD_IS_ERR,
                Some(error.to_string().into_bytes()),
            ),
        };
        reply(
            wire,
            Message {
                op: grid::OP_MUX_SERVER_MSG,
                mux_id: request.mux_id,
                seq,
                flags,
                payload,
                ..Default::default()
            },
        )
        .await;
        request.payload.unwrap()
    };
    tokio::time::timeout(WAIT, async { tokio::join!(call, remote) })
        .await
        .unwrap()
}

#[tokio::test]
async fn stat_volume_uses_the_drive_subroute_and_returns_the_peers_volume() {
    let mut peer = GridPeer::connect().await;
    let endpoint = new_endpoint(&format!("{}{DRIVE}", peer.remote)).unwrap();
    let (host, http_request) = in_memory_http_peer(200, Vec::new());
    let drive = new_storage_rest_client(endpoint, false, &peer.manager, host).unwrap();
    let storage: &dyn StorageAPI = &drive;
    storage.set_disk_id("drive-b-id");

    let stat = storage.stat_vol(&peer.ctx, "catalog".into());
    let remote = async {
        let (route, request) = receive(&mut peer.wire).await;
        assert_eq!(request.op, grid::OP_REQUEST);
        assert_eq!(request.handler, grid::HANDLER_STAT_VOL);
        assert_eq!(route, Some(grid::make_sub_handler_id(grid::HANDLER_STAT_VOL, DRIVE)));
        let mut fields = grid::new_mss();
        fields.unmarshal_msg(request.payload.as_deref().unwrap()).unwrap();
        assert_eq!(fields.get_value("did"), "drive-b-id");
        assert_eq!(fields.get_value("vol"), "catalog");
        reply(
            &mut peer.wire,
            Message {
                op: grid::OP_RESPONSE,
                mux_id: request.mux_id,
                flags: grid::FLAG_EOF,
                payload: Some(
                    VolInfo {
                        name: "catalog".into(),
                        ..Default::default()
                    }
                    .marshal_msg(Vec::new())
                    .unwrap(),
                ),
                ..Default::default()
            },
        )
        .await;
    };
    let (result, ()) = tokio::time::timeout(WAIT, async { tokio::join!(stat, remote) })
        .await
        .unwrap();
    assert_eq!(result.unwrap().name, "catalog");
    assert!(storage.is_online());
    assert_eq!(storage.get_disk_id().unwrap(), "drive-b-id");
    drop(drive);
    assert!(http_request.await.is_err());
}

#[tokio::test]
async fn disk_info_reuses_cached_metrics_but_sends_no_op_probes_immediately() {
    let mut peer = GridPeer::connect().await;
    let drive = peer.drive();
    let storage: &dyn StorageAPI = &drive;
    let info = DiskInfo {
        total: 8192,
        free: 3072,
        ..Default::default()
    };
    let (result, request) = storage_request(
        &mut peer.wire,
        storage.disk_info(&peer.ctx, DiskInfoOptions::default()),
        grid::HANDLER_DISK_INFO,
        Ok(info.marshal_msg(Vec::new()).unwrap()),
    )
    .await;
    let mut options = DiskInfoOptions::default();
    assert!(options.unmarshal_msg(&request).unwrap().is_empty());
    assert_eq!(options.disk_id, "drive-b-id");
    assert!(options.metrics);
    assert!(!options.no_op);
    assert_eq!(result.unwrap().free, 3072);

    let cached = tokio::time::timeout(WAIT, storage.disk_info(&peer.ctx, DiskInfoOptions::default()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(cached.total, 8192);

    let refused = DiskInfo {
        error: StorageError::DiskStale.to_string(),
        ..Default::default()
    };
    let (result, request) = storage_request(
        &mut peer.wire,
        storage.disk_info(
            &peer.ctx,
            DiskInfoOptions {
                no_op: true,
                ..Default::default()
            },
        ),
        grid::HANDLER_DISK_INFO,
        Ok(refused.marshal_msg(Vec::new()).unwrap()),
    )
    .await;
    assert!(options.unmarshal_msg(&request).unwrap().is_empty());
    assert!(options.no_op);
    assert_eq!(
        result.unwrap_err().downcast_ref::<StorageError>(),
        Some(&StorageError::DiskNotFound)
    );

    let options = DiskInfoOptions {
        no_op: true,
        ..Default::default()
    };
    let (result, _) = storage_request(
        &mut peer.wire,
        storage.disk_info(&peer.ctx, options),
        grid::HANDLER_DISK_INFO,
        Err(StorageError::DiskNotFound),
    )
    .await;
    assert_eq!(
        result.unwrap_err().downcast_ref::<StorageError>(),
        Some(&StorageError::DiskNotFound)
    );
}

#[tokio::test]
async fn rename_data_selects_the_inline_handler_only_when_the_version_carries_data() {
    let mut peer = GridPeer::connect().await;
    let drive = peer.drive();
    let storage: &dyn StorageAPI = &drive;
    let paths = RenameMove {
        src: StoragePath::new(".s3lite.sys", "tmp/commit"),
        dst: StoragePath::new("catalog", "reports/q4.csv"),
    };
    let version = FileInfo {
        name: "reports/q4.csv".into(),
        ..Default::default()
    };
    let (result, request) = storage_request(
        &mut peer.wire,
        storage.rename_data(&peer.ctx, paths.clone(), version.clone(), RenameOptions::default()),
        grid::HANDLER_RENAME_DATA2,
        Err(StorageError::DiskFull),
    )
    .await;
    let mut params = RenameDataHandlerParams::default();
    assert!(params.unmarshal_msg(&request).unwrap().is_empty());
    assert!(params.fi.data.is_none());
    assert_eq!(params.dst_path, "reports/q4.csv");
    assert_eq!(
        result.unwrap_err().downcast_ref::<StorageError>(),
        Some(&StorageError::DiskFull)
    );

    let payload = b"quarter,sales".to_vec();
    let inline = FileInfo {
        data: Some(payload.clone()),
        ..version
    };
    let response = RenameDataResp {
        sign: vec![1, 2, 3, 4],
        ..Default::default()
    };
    let (result, request) = storage_request(
        &mut peer.wire,
        storage.rename_data(&peer.ctx, paths, inline, RenameOptions::default()),
        grid::HANDLER_RENAME_DATA_INLINE,
        Ok(response.marshal_msg(Vec::new()).unwrap()),
    )
    .await;
    let mut params = RenameDataInlineHandlerParams::default();
    assert!(params.unmarshal_msg(&request).unwrap().is_empty());
    let info = params.rename_data_handler_params;
    assert_eq!(info.fi.data, Some(payload));
    assert_eq!(info.src_path, "tmp/commit");
    assert_eq!(result.unwrap().sign, response.sign);
}
