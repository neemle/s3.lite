//! Calls of a manager that is traced: what is published for single requests, with and without subroutes and parameters.
use anyhow::anyhow;
use bytes::Bytes;
use crate::support::{FakeConnection, FakeServer, TIMEOUT, options};
use s3lite_grid::internal::grid::{
    Connection, DEBUG_SHUTDOWN, FLAG_EOF, FLAG_PAYLOAD_IS_ERR, FLAG_SUBROUTE, Flags, JSON, MSS,
    Manager, Message, NoPayload, OP_REQUEST, OP_RESPONSE, Receiver, Sender, URLValues, new_bytes,
    new_bytes_with, new_json_pool, new_mss, new_no_payload, new_url_values, new_url_values_with,
};
use s3lite_grid::internal::grid::handlers::{
    HANDLER_READ_ALL, HANDLER_TEST, Requester, RoundTripper, SingleHandler, new_single_handler,
};
use super::support::{connection, manager, trace};
use base64::Engine as _;
use s3lite_admin_types::{TraceInfo, TraceType, TRACE_INTERNAL};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pubsub;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

type Published = mpsc::Receiver<TraceInfo>;

async fn traced_pair() -> (Arc<Manager>, Arc<Connection>, FakeConnection, Published, CancellationToken, Arc<pubsub::PubSub<TraceInfo, TraceType>>) {
    let hub = pubsub::new::<TraceInfo, TraceType>(4);
    let (tx, rx) = mpsc::channel(16);
    let done = CancellationToken::new();
    let server = FakeServer::start().await;
    let trace_to = hub.clone();
    let manager = server.manager_dialing(move |options| options.trace_to = Some(trace_to));
    let fake = server.accept_connected().await;
    let connection = manager.connection(&server.host).unwrap();
    tokio::time::timeout(TIMEOUT, connection.wait_for_connect(Ctx::background())).await.expect("connected").unwrap();
    hub.subscribe(TRACE_INTERNAL, tx, done.clone(), None).unwrap();
    (manager, connection, fake, rx, done, hub)
}

async fn answer_next(fake: &mut FakeConnection, payload: &[u8], error: bool) {
    let request = fake.next(|message| message.op == OP_REQUEST).await;
    let flags = if error { FLAG_EOF | FLAG_PAYLOAD_IS_ERR } else { FLAG_EOF };
    fake.send(Message { op: OP_RESPONSE, mux_id: request.mux_id, flags, payload: Some(payload.to_vec()), ..Default::default() }).await;
}

fn spawn_mss_call(handler: &SingleHandler<MSS, Bytes>, connection: &Arc<Connection>, request: &MSS) -> tokio::task::JoinHandle<anyhow::Result<Bytes>> {
    let (handler, connection, request) = (handler.clone(), connection.clone(), request.clone());
    tokio::spawn(async move { handler.call(Ctx::background(), Some(&*connection), request).await })
}

fn assert_success_trace(trace: &TraceInfo, connection: &Connection) {
    assert_eq!(trace.trace_type, TRACE_INTERNAL);
    assert!(trace.func_name.ends_with(&format!(".{}", HANDLER_READ_ALL.string())), "{}", trace.func_name);
    assert_eq!(trace.node_name, connection.remote_host.trim_start_matches("http://"));
    assert_eq!(trace.path, "?volume=bucket");
    assert_eq!(trace.error, "");
    assert!(trace.bytes > 0);
}

fn assert_success_http_info(trace: TraceInfo, connection: &Connection) {
    let http = trace.http.unwrap();
    assert_eq!((http.req_info.proto.as_str(), http.req_info.method.as_str(), http.resp_info.status_code), ("grid", "REQ", 200));
    assert_eq!(http.req_info.path, "?volume=bucket");
    assert_eq!(http.req_info.client, connection.local.trim_start_matches("http://"));
}

// A connected client of a traced manager: the connection, the raw server side of it and the published traces.
struct TracedClient {
    connection: Arc<Connection>,
    fake: FakeConnection,
    published: Published,
}

impl TracedClient {
    // success
    async fn assert_success_is_published(&mut self, by_mss: &SingleHandler<MSS, Bytes>, request: &MSS) {
        let call = spawn_mss_call(by_mss, &self.connection, request);
        answer_next(&mut self.fake, &new_bytes_with(b"data".to_vec()).marshal_msg(Vec::new()).unwrap(), false).await;
        call.await.unwrap().unwrap();
        let trace = self.published.recv().await.unwrap();
        assert_success_trace(&trace, &self.connection);
        assert_success_http_info(trace, &self.connection);
    }

    // an error of the remote handler is a 400
    async fn assert_remote_error_is_a_400(&mut self, by_mss: &SingleHandler<MSS, Bytes>, request: &MSS) {
        let call = spawn_mss_call(by_mss, &self.connection, request);
        answer_next(&mut self.fake, b"file not found", true).await;
        assert!(call.await.unwrap().is_err());
        let trace = self.published.recv().await.unwrap();
        assert_eq!((trace.error.as_str(), trace.http.unwrap().resp_info.status_code), ("file not found", 400));
    }

    // any other failure is a 500
    async fn assert_other_failure_is_a_500(&mut self) {
        let failing = self.connection.request(Ctx::background().with_timeout(std::time::Duration::from_millis(200)), HANDLER_READ_ALL, &[0u8; 300]).await;
        assert!(failing.is_err());
        // the request nobody answered is still in the pipe of the fake server
        self.fake.next(|message| message.op == OP_REQUEST).await;
        let trace = self.published.recv().await.unwrap();
        assert_eq!(trace.http.unwrap().resp_info.status_code, 500);
    }

    // the other parameter types: URLValues and anything else are named in the path, Bytes and NoPayload are not
    async fn assert_url_values_are_named_in_the_path(&mut self) {
        let by_values = new_single_handler::<URLValues, NoPayload>(HANDLER_READ_ALL, Arc::new(new_url_values), Arc::new(new_no_payload));
        let values = new_url_values_with([("k".to_string(), vec!["v".to_string()])].into());
        let call = {
            let (connection, values) = (self.connection.clone(), values.clone());
            let handler = by_values.clone();
            tokio::spawn(async move { handler.call(Ctx::background(), Some(&*connection), values).await })
        };
        answer_next(&mut self.fake, &[], false).await;
        call.await.unwrap().unwrap();
        assert_eq!(self.published.recv().await.unwrap().path, "k=v");
    }

    async fn assert_bytes_are_not_named_in_the_path(&mut self) {
        let by_bytes = new_single_handler::<Bytes, NoPayload>(HANDLER_READ_ALL, Arc::new(new_bytes), Arc::new(new_no_payload));
        let call = {
            let connection = self.connection.clone();
            tokio::spawn(async move { by_bytes.call(Ctx::background(), Some(&*connection), new_bytes_with(b"x".to_vec())).await })
        };
        answer_next(&mut self.fake, &[], false).await;
        call.await.unwrap().unwrap();
        assert_eq!(self.published.recv().await.unwrap().path, "");
    }

    // any other type is named, and a handler without a trace prefix is published without one
    async fn assert_other_types_are_named_in_the_path(&mut self) {
        let pool = new_json_pool::<u32>();
        let by_json = new_single_handler::<JSON<u32>, NoPayload>(HANDLER_TEST, Arc::new({ let pool = pool.clone(); move || pool.new_json() }), Arc::new(new_no_payload));
        let call = {
            let (connection, request) = (self.connection.clone(), pool.new_json_with(Box::new(7)));
            tokio::spawn(async move { by_json.call(Ctx::background(), Some(&*connection), request).await })
        };
        answer_next(&mut self.fake, &[], false).await;
        call.await.unwrap().unwrap();
        let trace = self.published.recv().await.unwrap();
        assert!(trace.path.starts_with("?type=") && trace.path.contains("JSON"), "{}", trace.path);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn single_requests_are_published_with_their_outcome_and_parameters() {
    let (manager, connection, fake, published, _done, _hub) = traced_pair().await;
    let mut traced = TracedClient { connection, fake, published };
    let by_mss = new_single_handler::<MSS, Bytes>(HANDLER_READ_ALL, Arc::new(new_mss), Arc::new(new_bytes));
    let mut request = new_mss();
    request.set("volume", "bucket");

    traced.assert_success_is_published(&by_mss, &request).await;
    traced.assert_remote_error_is_a_400(&by_mss, &request).await;
    traced.assert_other_failure_is_a_500().await;
    traced.assert_url_values_are_named_in_the_path().await;
    traced.assert_bytes_are_not_named_in_the_path().await;
    traced.assert_other_types_are_named_in_the_path().await;
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_subroute_is_part_of_the_published_path_and_nobody_listening_costs_nothing() {
    let (manager, connection, mut fake, mut published, done, hub) = traced_pair().await;
    let call = {
        let drive = connection.subroute("drive1").unwrap().subroute("disk2");
        tokio::spawn(async move { drive.request(Ctx::background(), HANDLER_READ_ALL, b"x").await })
    };
    let request = fake.next(|message| message.op == OP_REQUEST).await;
    assert!(request.flags & FLAG_SUBROUTE != Flags(0));
    fake.send(Message { op: OP_RESPONSE, mux_id: request.mux_id, flags: FLAG_EOF, payload: Some(b"y".to_vec()), ..Default::default() }).await;
    assert_eq!(call.await.unwrap().unwrap(), b"y");
    assert_eq!(published.recv().await.unwrap().path, "drive1/disk2");

    // without subscribers the call is not traced
    done.cancel();
    for _ in 0..100 {
        if hub.num_subscribers(TRACE_INTERNAL) == 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(hub.num_subscribers(TRACE_INTERNAL), 0);
    let call = {
        let connection = connection.clone();
        tokio::spawn(async move { connection.request(Ctx::background(), HANDLER_READ_ALL, b"x").await })
    };
    answer_next(&mut fake, b"z", false).await;
    assert_eq!(call.await.unwrap().unwrap(), b"z");
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}
