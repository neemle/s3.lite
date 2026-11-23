//! Hand-written websocket peers for the transport tests.
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::{
    ConnectReq, ConnectResp, Connection, DEBUG_SHUTDOWN, FLAG_EOF, HandlerID, HttpTestServer,
    Manager, ManagerOptions, Message, MuxRouter, OP_CONNECT, OP_CONNECT_MUX, OP_CONNECT_RESPONSE,
    OP_MERGED, OP_REQUEST, ROUTE_PATH, Receiver, Sender, connect_ws, connection, dummy_new_token,
    dummy_request_validate, dummy_token_validate, get_hosts, manager, new_manager,
    start_http_server, stream, ws, ws_accept_key, wsutil,
};
use s3lite_grid::internal::grid::handlers::{Requester, RoundTripper};
use s3lite_grid::prelude::Result;
use base64::Engine as _;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

pub const TIMEOUT: Duration = Duration::from_secs(5);

// rustls needs a process wide crypto provider when a configuration is built without naming one.
pub fn install_crypto_provider() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

// connection.go shouldConnect for (local, remote)
pub fn should_connect(local: &str, remote: &str) -> bool {
    let forward = xxhash_rust::xxh3::xxh3_64(format!("{local}{remote}").as_bytes());
    let backward = xxhash_rust::xxh3::xxh3_64(format!("{remote}{local}").as_bytes());
    if forward == backward {
        return local < remote;
    }
    forward < backward
}

// A host name for which the node `fixed` does (`dials`) or does not dial.
pub fn peer_name(fixed: &str, dials: bool) -> String {
    (0..10_000).map(|n| format!("http://peer-{n}:9000")).find(|candidate| should_connect(fixed, candidate) == dials).unwrap()
}

pub fn options(local: &str, hosts: Vec<String>) -> ManagerOptions {
    ManagerOptions {
        dialer: Some(connect_ws(None, Arc::new(dummy_new_token), None)),
        local: local.to_string(),
        hosts,
        auth_fn: Some(Arc::new(dummy_new_token)),
        auth_token: Some(Arc::new(dummy_token_validate)),
        route_path: ROUTE_PATH.to_string(),
        ..Default::default()
    }
}

// A manager that serves the grid route on loopback and expects one peer that dials it.
pub struct ServerUnderTest {
    pub manager: Arc<Manager>,
    pub address: String,
    pub peer: String,
    server: HttpTestServer,
}

impl ServerUnderTest {
    pub async fn start() -> ServerUnderTest {
        Self::start_with(|_| {}).await
    }

    pub async fn start_with(tweak: impl FnOnce(&mut ManagerOptions)) -> ServerUnderTest {
        Self::start_with_peer(false, tweak).await
    }

    // `peer_is_dialed`: the peer is one this node dials itself (so it may not dial this node).
    pub async fn start_with_peer(peer_is_dialed: bool, tweak: impl FnOnce(&mut ManagerOptions)) -> ServerUnderTest {
        let (hosts, mut listeners) = get_hosts(1);
        let local = hosts[0].clone();
        let peer = peer_name(&local, peer_is_dialed);
        let mut manager_options = options(&local, vec![local.clone(), peer.clone()]);
        tweak(&mut manager_options);
        let manager = new_manager(Ctx::background(), manager_options).unwrap();
        let router = MuxRouter::new();
        router.handle(ROUTE_PATH, manager.handler(Arc::new(dummy_request_validate)));
        let server = start_http_server(listeners.remove(0), &router);
        ServerUnderTest { manager, address: local.trim_start_matches("http://").to_string(), peer, server }
    }

    pub fn connection(&self) -> Arc<Connection> {
        self.manager.connection(&self.peer).unwrap()
    }

    pub fn stop(self) {
        self.manager.debug_msg(DEBUG_SHUTDOWN, &[]);
        self.server.close();
    }
}

// What a raw websocket client sends in the connect message.
pub struct ConnectAs {
    pub host: String,
    pub token: String,
    pub time: SystemTime,
    pub id: [u8; 16],
}

impl ConnectAs {
    pub fn peer(sut: &ServerUnderTest) -> ConnectAs {
        ConnectAs { host: sut.peer.clone(), token: "debug".to_string(), time: SystemTime::now(), id: [7u8; 16] }
    }
}

// The HTTP upgrade request of a websocket client.
pub fn upgrade_request(address: &str, key: &str) -> String {
    format!(
        "GET /minio/grid/v1 HTTP/1.1\r\nHost: {address}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nAuthorization: Bearer debug\r\nX-Minio-Time: 1\r\n\r\n"
    )
}

pub trait Wire: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send> Wire for T {}

pub async fn read_head(stream: &mut (impl tokio::io::AsyncRead + Unpin)) -> String {
    let mut head = vec![];
    let mut one = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        tokio::time::timeout(TIMEOUT, stream.read_exact(&mut one)).await.expect("head within 5s").unwrap();
        head.push(one[0]);
    }
    String::from_utf8(head).unwrap()
}

// A masked client frame with the given first header byte (FIN and opcode) and payload.
pub fn client_frame(first: u8, payload: &[u8]) -> Vec<u8> {
    let mask = [0x11u8, 0x22, 0x33, 0x44];
    let mut frame = vec![first];
    match payload.len() {
        length if length <= 125 => frame.push(0x80 | length as u8),
        length if length <= 0xffff => {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(length as u16).to_be_bytes());
        }
        length => {
            frame.push(0x80 | 127);
            frame.extend_from_slice(&(length as u64).to_be_bytes());
        }
    }
    frame.extend_from_slice(&mask);
    frame.extend(payload.iter().enumerate().map(|(index, byte)| byte ^ mask[index % 4]));
    frame
}

// An unmasked server frame with the given first header byte (FIN and opcode) and payload.
pub fn server_frame(first: u8, payload: &[u8]) -> Vec<u8> {
    let mut frame = vec![first];
    match payload.len() {
        length if length <= 125 => frame.push(length as u8),
        length if length <= 0xffff => {
            frame.push(126);
            frame.extend_from_slice(&(length as u16).to_be_bytes());
        }
        length => {
            frame.push(127);
            frame.extend_from_slice(&(length as u64).to_be_bytes());
        }
    }
    frame.extend_from_slice(payload);
    frame
}

// One frame as the manager sent it: first header byte and payload.
pub async fn read_raw_frame(stream: &mut (impl tokio::io::AsyncRead + Unpin)) -> (u8, Vec<u8>) {
    let mut head = [0u8; 2];
    tokio::time::timeout(TIMEOUT, stream.read_exact(&mut head)).await.expect("frame within 5s").unwrap();
    let length = match head[1] & 0x7f {
        126 => {
            let mut bytes = [0u8; 2];
            stream.read_exact(&mut bytes).await.unwrap();
            u16::from_be_bytes(bytes) as usize
        }
        127 => {
            let mut bytes = [0u8; 8];
            stream.read_exact(&mut bytes).await.unwrap();
            u64::from_be_bytes(bytes) as usize
        }
        length => length as usize,
    };
    let mut payload = vec![0u8; length];
    stream.read_exact(&mut payload).await.unwrap();
    (head[0], payload)
}

// Unpacks the frame of a message: the messages it carries, merged ones included.
fn unpack(data: &[u8]) -> Vec<Message> {
    let mut message = Message::default();
    let (_sub, mut rest) = message.parse(data).unwrap();
    if message.op != OP_MERGED {
        return vec![message];
    }
    let mut messages = vec![];
    for _ in 0..message.seq {
        let (one, remaining) = s3lite_msgp::read_bytes_zc(rest).unwrap();
        rest = remaining;
        let mut inner = Message::default();
        inner.parse(one).unwrap();
        messages.push(inner);
    }
    messages
}

// A websocket client that is connected to a manager and has been accepted.
pub struct RawPeer {
    pub stream: TcpStream,
    pub response: ConnectResp,
    queued: std::collections::VecDeque<Message>,
}

impl RawPeer {
    // The websocket upgrade only; nothing is sent after it.
    pub async fn upgraded(sut: &ServerUnderTest) -> TcpStream {
        let mut stream = TcpStream::connect(&sut.address).await.unwrap();
        stream.write_all(upgrade_request(&sut.address, "dGhlIHNhbXBsZSBub25jZQ==").as_bytes()).await.unwrap();
        let head = read_head(&mut stream).await;
        assert!(head.starts_with("HTTP/1.1 101"), "{head}");
        stream
    }

    pub fn from_stream(stream: TcpStream) -> RawPeer {
        RawPeer { stream, response: ConnectResp::default(), queued: Default::default() }
    }

    pub async fn connect(sut: &ServerUnderTest) -> RawPeer {
        Self::connect_as(sut, ConnectAs::peer(sut)).await
    }

    pub async fn connect_as(sut: &ServerUnderTest, who: ConnectAs) -> RawPeer {
        let mut stream = Self::upgraded(sut).await;
        let request = ConnectReq { id: who.id, host: who.host, time: who.time, token: who.token };
        let frame = Message { op: OP_CONNECT, payload: Some(request.marshal_msg(Vec::new()).unwrap()), ..Default::default() }.marshal_msg(Vec::new()).unwrap();
        wsutil::write_message(&mut stream, ws::STATE_CLIENT_SIDE, ws::OP_BINARY, frame).await.unwrap();
        let mut peer = RawPeer::from_stream(stream);
        let message = peer.next(|message| message.op == OP_CONNECT_RESPONSE).await;
        peer.response.unmarshal_msg(message.payload.as_deref().unwrap()).unwrap();
        peer
    }

    pub async fn send(&mut self, message: Message) {
        self.send_bytes(message.marshal_msg(Vec::new()).unwrap()).await;
    }

    pub async fn send_bytes(&mut self, frame: Vec<u8>) {
        wsutil::write_message(&mut self.stream, ws::STATE_CLIENT_SIDE, ws::OP_BINARY, frame).await.unwrap();
    }

    // Writes bytes as they are, a websocket frame header included.
    pub async fn send_raw(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).await.unwrap();
    }

    pub async fn request(&mut self, mux_id: u64, handler: HandlerID, payload: &[u8]) {
        self.send(Message { op: OP_REQUEST, mux_id, handler, flags: FLAG_EOF, deadline_ms: 5000, payload: Some(payload.to_vec()), ..Default::default() }).await;
    }

    pub async fn connect_mux(&mut self, mux_id: u64, handler: HandlerID, payload: &[u8]) {
        self.send(Message { op: OP_CONNECT_MUX, mux_id, handler, flags: FLAG_EOF, payload: Some(payload.to_vec()), ..Default::default() }).await;
    }

    // The next message of the manager that satisfies `wanted` (merged messages are unpacked, the others are skipped).
    pub async fn next(&mut self, wanted: impl Fn(&Message) -> bool) -> Message {
        loop {
            if let Some(index) = self.queued.iter().position(&wanted) {
                return self.queued.remove(index).unwrap();
            }
            let (data, _op) = match tokio::time::timeout(TIMEOUT, wsutil::read_data(&mut self.stream, ws::STATE_CLIENT_SIDE)).await {
                Ok(frame) => frame.unwrap(),
                Err(_) => panic!("no frame within 5s; waiting messages: {:?}", self.queued.iter().map(|message| format!("{}#{}", message.op, message.mux_id)).collect::<Vec<_>>()),
            };
            self.queued.extend(unpack(&data));
        }
    }

    // The messages of a merged message: header, then each message as a msgp bin.
    pub fn merged(messages: &[Message]) -> Vec<u8> {
        let mut wire = Message { op: OP_MERGED, seq: messages.len() as u32, ..Default::default() }.marshal_msg(Vec::new()).unwrap();
        for message in messages {
            wire = s3lite_msgp::append_bytes(wire, &message.marshal_msg(Vec::new()).unwrap());
        }
        wire
    }

    // True when the manager closed the connection (end of stream) within the timeout.
    pub async fn closed_by_server(&mut self) -> bool {
        let mut buffer = [0u8; 4096];
        loop {
            match tokio::time::timeout(TIMEOUT, self.stream.read(&mut buffer)).await {
                Ok(Ok(0)) | Ok(Err(_)) => return true,
                Ok(Ok(_)) => continue,
                Err(_) => return false,
            }
        }
    }
}

// A websocket server that a manager dials: it accepts the upgrade, reads the connect message and answers as the test says.
pub struct FakeServer {
    pub listener: TcpListener,
    pub host: String,
    tls: Option<Arc<rustls::ServerConfig>>,
}

impl FakeServer {
    pub async fn start() -> FakeServer {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        FakeServer { listener, host, tls: None }
    }

    // A server that speaks TLS with the certificate of the fixtures (valid for 127.0.0.1); the host is an https one.
    pub async fn start_tls() -> FakeServer {
        install_crypto_provider();
        use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
        let certificates: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(include_bytes!("../fixtures/go_tls/valid.crt")).map(Result::unwrap).collect();
        let key = PrivateKeyDer::from_pem_slice(include_bytes!("../fixtures/go_tls/valid.key")).unwrap();
        let config = rustls::ServerConfig::builder().with_no_client_auth().with_single_cert(certificates, key).unwrap();
        let mut server = FakeServer::start().await;
        server.host = server.host.replacen("http://", "https://", 1);
        server.tls = Some(Arc::new(config));
        server
    }

    // The client side of the TLS fixtures: trusts the CA that signed the server certificate.
    pub fn trusting_client_config() -> Arc<rustls::ClientConfig> {
        install_crypto_provider();
        use rustls::pki_types::{pem::PemObject, CertificateDer};
        let mut roots = rustls::RootCertStore::empty();
        for certificate in CertificateDer::pem_slice_iter(include_bytes!("../fixtures/go_tls/ca1.pem")) {
            roots.add(certificate.unwrap()).unwrap();
        }
        Arc::new(rustls::ClientConfig::builder().with_root_certificates(roots).with_no_client_auth())
    }

    // A manager that dials this server; its connection to it starts at once.
    pub fn manager_dialing(&self, tweak: impl FnOnce(&mut ManagerOptions)) -> Arc<Manager> {
        self.manager_dialing_in(Ctx::background(), tweak)
    }

    // The same, with the context the manager (and so its dials) lives in.
    pub fn manager_dialing_in(&self, ctx: Ctx, tweak: impl FnOnce(&mut ManagerOptions)) -> Arc<Manager> {
        let scheme = if self.host.starts_with("https") { "https" } else { "http" };
        let local = (0..10_000).map(|n| format!("{scheme}://local-{n}:9000")).find(|candidate| should_connect(candidate, &self.host)).unwrap();
        let mut manager_options = options(&local, vec![local.clone(), self.host.clone()]);
        tweak(&mut manager_options);
        new_manager(ctx, manager_options).unwrap()
    }

    pub async fn accept(&self) -> FakeConnection {
        let (tcp, _) = tokio::time::timeout(TIMEOUT, self.listener.accept()).await.expect("no dial within 5s").unwrap();
        let mut stream: Box<dyn Wire> = match &self.tls {
            Some(config) => Box::new(tokio_rustls::TlsAcceptor::from(config.clone()).accept(tcp).await.expect("the TLS handshake")),
            None => Box::new(tcp),
        };
        let head = read_head(&mut stream).await;
        let key = head.lines().find_map(|line| line.strip_prefix("Sec-WebSocket-Key: ")).unwrap().trim().to_string();
        let reply = format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n", ws_accept_key(&key));
        stream.write_all(reply.as_bytes()).await.unwrap();
        FakeConnection { stream, request: ConnectReq::default(), queued: Default::default() }
    }

    // The upgrade, the connect message and an accepting answer.
    pub async fn accept_connected(&self) -> FakeConnection {
        let mut connection = self.accept().await;
        connection.read_connect().await;
        connection.answer_connect(true, "").await;
        connection
    }
}

pub struct FakeConnection {
    pub stream: Box<dyn Wire>,
    pub request: ConnectReq,
    queued: std::collections::VecDeque<Message>,
}

impl FakeConnection {
    // Reads the connect message of the manager.
    pub async fn read_connect(&mut self) {
        let (data, _) = tokio::time::timeout(TIMEOUT, wsutil::read_client_data(&mut self.stream)).await.expect("connect message").unwrap();
        let mut message = Message::default();
        message.parse(&data).unwrap();
        assert_eq!(message.op, OP_CONNECT);
        self.request.unmarshal_msg(message.payload.as_deref().unwrap()).unwrap();
    }

    pub async fn answer_connect(&mut self, accepted: bool, reason: &str) {
        let response = ConnectResp { id: [3u8; 16], accepted, rejected_reason: reason.to_string() };
        let payload = response.marshal_msg(Vec::new()).unwrap();
        self.send(Message { op: OP_CONNECT_RESPONSE, payload: Some(payload), ..Default::default() }).await;
    }

    pub async fn send(&mut self, message: Message) {
        self.send_bytes(message.marshal_msg(Vec::new()).unwrap()).await;
    }

    pub async fn send_bytes(&mut self, frame: Vec<u8>) {
        wsutil::write_message(&mut self.stream, ws::STATE_SERVER_SIDE, ws::OP_BINARY, frame).await.unwrap();
    }

    pub async fn send_raw(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).await.unwrap();
    }

    // The next message of the manager that satisfies `wanted` (merged messages are unpacked, the others are skipped).
    pub async fn next(&mut self, wanted: impl Fn(&Message) -> bool) -> Message {
        loop {
            if let Some(index) = self.queued.iter().position(&wanted) {
                return self.queued.remove(index).unwrap();
            }
            let (data, _op) = match tokio::time::timeout(TIMEOUT, wsutil::read_client_data(&mut self.stream)).await {
                Ok(frame) => frame.unwrap(),
                Err(_) => panic!("no frame within 5s; waiting messages: {:?}", self.queued.iter().map(|message| format!("{}#{}", message.op, message.mux_id)).collect::<Vec<_>>()),
            };
            self.queued.extend(unpack(&data));
        }
    }
}

pub async fn eventually(what: &str, mut condition: impl FnMut() -> bool) {
    let start = tokio::time::Instant::now();
    while !condition() {
        assert!(start.elapsed() < TIMEOUT, "timed out waiting for: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

// `eventually` for conditions that need longer than the usual five seconds (timeouts of the connection itself).
pub async fn eventually_within(what: &str, seconds: u64, mut condition: impl FnMut() -> bool) {
    let start = tokio::time::Instant::now();
    while !condition() {
        assert!(start.elapsed() < Duration::from_secs(seconds), "timed out waiting for: {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
