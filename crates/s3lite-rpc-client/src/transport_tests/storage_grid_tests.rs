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

mod volume_data_tests;
