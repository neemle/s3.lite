//! An in-process Kafka broker for the producer tests (feature `kafka-broker`).
//!
//! It speaks the six requests a producer sends (ApiVersions, Metadata, SaslHandshake, SaslAuthenticate, Produce and nothing
//! else) at the lowest versions the `rskafka` client accepts, so every frame is plain and the whole protocol fits one file.
//! It records what it was asked to produce (topic, partition, key, value, compression codec) and the SASL mechanisms it saw.
//!
//! Not verified against a real broker: SCRAM exchanges (the fake refuses any mechanism but PLAIN), tagged-field versions of the
//! requests, and replication. The client library has its own tests for those.

use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

const PRODUCE: i16 = 0;
const METADATA: i16 = 3;
const SASL_HANDSHAKE: i16 = 17;
const API_VERSIONS: i16 = 18;
const SASL_AUTHENTICATE: i16 = 36;

const NO_ERROR: i16 = 0;
const UNSUPPORTED_SASL_MECHANISM: i16 = 33;
const SASL_AUTHENTICATION_FAILED: i16 = 58;

/// What the fake broker is told to do.
#[derive(Clone)]
pub struct BrokerSettings {
    /// Topic name and partition count of every topic the broker knows.
    pub topics: Vec<(String, i32)>,
    /// `(user, password)` the PLAIN mechanism accepts; None accepts every login.
    pub plain_login: Option<(String, String)>,
    /// Error code answered for every produced partition (0 is success).
    pub produce_error: i16,
    /// Host the metadata names for the broker itself (the name a TLS certificate has to match).
    pub advertised_host: String,
    /// Port the metadata names for the broker itself; None is the port the broker listens on.
    pub advertised_port: Option<u16>,
    /// Serve TLS with this configuration instead of plain TCP.
    pub tls: Option<Arc<rustls::ServerConfig>>,
}

impl Default for BrokerSettings {
    fn default() -> BrokerSettings {
        BrokerSettings { topics: Vec::new(), plain_login: None, produce_error: NO_ERROR, advertised_host: "127.0.0.1".to_string(), advertised_port: None, tls: None }
    }
}

/// One message the broker received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProducedMessage {
    pub topic: String,
    pub partition: i32,
    pub key: Option<Vec<u8>>,
    /// The value; empty for a compressed batch (the broker does not decompress).
    pub value: Vec<u8>,
    /// The compression codec of the record batch (0 none, 1 gzip, 2 snappy, 3 lz4, 4 zstd).
    pub codec: u8,
}

#[derive(Default)]
struct Observed {
    produced: Vec<ProducedMessage>,
    mechanisms: Vec<String>,
}

struct Shared {
    settings: BrokerSettings,
    port: u16,
    observed: Mutex<Observed>,
    /// The tasks that serve the open connections.
    connections: Mutex<Vec<JoinHandle<()>>>,
}

/// A running fake broker; it stops when dropped.
pub struct FakeKafka {
    address: String,
    shared: Arc<Shared>,
    acceptor: JoinHandle<()>,
}

impl FakeKafka {
    /// Binds a free port on 127.0.0.1 and starts serving.
    pub async fn start(settings: BrokerSettings) -> FakeKafka {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("the loopback address binds");
        let port = listener.local_addr().expect("a bound listener has an address").port();
        let shared = Arc::new(Shared { settings, port, observed: Mutex::new(Observed::default()), connections: Mutex::new(Vec::new()) });
        let acceptor = tokio::spawn(accept_loop(listener, shared.clone()));
        FakeKafka { address: format!("127.0.0.1:{port}"), shared, acceptor }
    }

    /// `host:port` of the broker, for the bootstrap list of a producer.
    pub fn address(&self) -> &str {
        &self.address
    }

    /// Every message produced so far, in arrival order.
    pub fn produced(&self) -> Vec<ProducedMessage> {
        self.shared.observed.lock().expect("the observation lock is not poisoned").produced.clone()
    }

    /// Stops listening and drops every open connection (the broker went away).
    pub fn shutdown(&self) {
        self.acceptor.abort();
        for connection in self.shared.connections.lock().expect("the connection list is not poisoned").drain(..) {
            connection.abort();
        }
    }

    /// The SASL mechanisms clients asked for, in arrival order.
    pub fn mechanisms(&self) -> Vec<String> {
        self.shared.observed.lock().expect("the observation lock is not poisoned").mechanisms.clone()
    }
}

impl Drop for FakeKafka {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// A TLS server configuration for the fake broker from PEM files (`tls12_only` offers TLS 1.2 and nothing newer).
pub fn tls_server_config(certificate_pem: &[u8], key_pem: &[u8], tls12_only: bool) -> Arc<rustls::ServerConfig> {
    use rustls::pki_types::{pem::PemObject as _, CertificateDer, PrivateKeyDer};
    let certificates: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(certificate_pem).map(|certificate| certificate.expect("a test certificate parses")).collect();
    let key = PrivateKeyDer::from_pem_slice(key_pem).expect("a test key parses");
    let versions: &[&'static rustls::SupportedProtocolVersion] = if tls12_only { &[&rustls::version::TLS12] } else { rustls::ALL_VERSIONS };
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(versions)
        .expect("the provider supports the versions")
        .with_no_client_auth()
        .with_single_cert(certificates, key)
        .expect("the test key matches the certificate");
    Arc::new(config)
}

async fn accept_loop(listener: TcpListener, shared: Arc<Shared>) {
    while let Ok((stream, _)) = listener.accept().await {
        let handle = tokio::spawn(serve_connection(stream, shared.clone()));
        shared.connections.lock().expect("the connection list is not poisoned").push(handle);
    }
}

async fn serve_connection(stream: TcpStream, shared: Arc<Shared>) {
    match shared.settings.tls.clone() {
        Some(config) => {
            if let Ok(secure) = tokio_rustls::TlsAcceptor::from(config).accept(stream).await {
                serve_frames(secure, shared).await;
            }
        }
        None => serve_frames(stream, shared).await,
    }
}

/// Reads length-prefixed requests and answers each one until the client hangs up or asks for something unknown.
async fn serve_frames<Stream: AsyncRead + AsyncWrite + Unpin>(mut stream: Stream, shared: Arc<Shared>) {
    while let Some(frame) = read_frame(&mut stream).await {
        let Some(body) = answer(&shared, &frame) else { return };
        let framed = [&(body.len() as i32).to_be_bytes()[..], &body].concat();
        if stream.write_all(&framed).await.is_err() {
            return;
        }
    }
}

async fn read_frame<Stream: AsyncRead + Unpin>(stream: &mut Stream) -> Option<Vec<u8>> {
    let mut length = [0_u8; 4];
    stream.read_exact(&mut length).await.ok()?;
    let mut frame = vec![0_u8; i32::from_be_bytes(length) as usize];
    stream.read_exact(&mut frame).await.ok()?;
    Some(frame)
}

/// The response body (after the length prefix) to one request frame; None for an API the fake does not speak.
fn answer(shared: &Shared, frame: &[u8]) -> Option<Vec<u8>> {
    let mut request = Reader { bytes: frame };
    let api_key = request.int16();
    let _api_version = request.int16();
    let correlation_id = request.int32();
    let _client_id = request.nullable_string();
    let mut response = Writer::default();
    response.int32(correlation_id);
    match api_key {
        API_VERSIONS => api_versions(&mut response),
        METADATA => metadata(shared, &mut request, &mut response),
        SASL_HANDSHAKE => sasl_handshake(shared, &mut request, &mut response),
        SASL_AUTHENTICATE => sasl_authenticate(shared, &mut request, &mut response),
        PRODUCE => produce(shared, &mut request, &mut response),
        _ => return None,
    }
    Some(response.finish())
}

fn api_versions(response: &mut Writer) {
    response.int16(NO_ERROR);
    let supported = [(PRODUCE, 3), (METADATA, 1), (SASL_HANDSHAKE, 1), (API_VERSIONS, 0), (SASL_AUTHENTICATE, 0)];
    response.int32(supported.len() as i32);
    for (api_key, version) in supported {
        response.int16(api_key);
        response.int16(version);
        response.int16(version);
    }
}

/// The metadata of the topics the request names (all of them when it names none).
fn metadata(shared: &Shared, request: &mut Reader, response: &mut Writer) {
    let settings = &shared.settings;
    let asked = request.int32();
    let names: Vec<String> = (0..asked.max(0)).map(|_| request.string()).collect();
    let topics: Vec<&(String, i32)> = settings.topics.iter().filter(|(name, _)| asked < 0 || names.contains(name)).collect();
    response.int32(1);
    response.int32(1);
    response.string(&settings.advertised_host);
    response.int32(i32::from(settings.advertised_port.unwrap_or(shared.port)));
    response.int16(-1);
    response.int32(1);
    response.int32(topics.len() as i32);
    for (name, partitions) in topics {
        response.int16(NO_ERROR);
        response.string(name);
        response.int8(0);
        response.int32(*partitions);
        for index in 0..*partitions {
            response.int16(NO_ERROR);
            response.int32(index);
            response.int32(1);
            response.int32(1);
            response.int32(1);
            response.int32(1);
            response.int32(1);
        }
    }
}

fn sasl_handshake(shared: &Shared, request: &mut Reader, response: &mut Writer) {
    let mechanism = request.string();
    let accepted = mechanism == "PLAIN";
    shared.observed.lock().expect("the observation lock is not poisoned").mechanisms.push(mechanism);
    response.int16(if accepted { NO_ERROR } else { UNSUPPORTED_SASL_MECHANISM });
    response.int32(1);
    response.string("PLAIN");
}

fn sasl_authenticate(shared: &Shared, request: &mut Reader, response: &mut Writer) {
    let token = request.bytes();
    let mut fields = token.split(|byte| *byte == 0).skip(1);
    let login = (fields.next().unwrap_or_default().to_vec(), fields.next().unwrap_or_default().to_vec());
    let accepted = shared.settings.plain_login.as_ref().is_none_or(|(user, password)| login == (user.clone().into_bytes(), password.clone().into_bytes()));
    response.int16(if accepted { NO_ERROR } else { SASL_AUTHENTICATION_FAILED });
    if accepted {
        response.int16(-1);
    } else {
        response.string("bad credentials");
    }
    response.int32(0);
}

fn produce(shared: &Shared, request: &mut Reader, response: &mut Writer) {
    let _transactional_id = request.nullable_string();
    let _acknowledgements = request.int16();
    let _timeout = request.int32();
    let topic_count = request.int32();
    response.int32(topic_count);
    for _ in 0..topic_count {
        let topic = request.string();
        let partition_count = request.int32();
        response.string(&topic);
        response.int32(partition_count);
        for _ in 0..partition_count {
            let partition = request.int32();
            let batch = request.bytes();
            shared.observed.lock().expect("the observation lock is not poisoned").produced.extend(decode_batch(&topic, partition, batch));
            response.int32(partition);
            response.int16(shared.settings.produce_error);
            response.int64(0);
            response.int64(-1);
        }
    }
    response.int32(0);
}

/// The messages of one record batch (magic 2); a compressed batch yields one message with an empty value.
fn decode_batch(topic: &str, partition: i32, batch: &[u8]) -> Vec<ProducedMessage> {
    let mut reader = Reader { bytes: batch };
    let _base_offset = reader.int64();
    let _batch_length = reader.int32();
    let _leader_epoch = reader.int32();
    let _magic = reader.int8();
    let _crc = reader.int32();
    let codec = (reader.int16() & 0x7) as u8;
    let _last_offset_delta = reader.int32();
    let _first_timestamp = reader.int64();
    let _max_timestamp = reader.int64();
    let _producer_id = reader.int64();
    let _producer_epoch = reader.int16();
    let _base_sequence = reader.int32();
    let record_count = reader.int32();
    if codec != 0 {
        return vec![ProducedMessage { topic: topic.to_string(), partition, key: None, value: Vec::new(), codec }];
    }
    let mut messages = Vec::new();
    for _ in 0..record_count {
        let _length = reader.varint();
        let _attributes = reader.int8();
        let _timestamp_delta = reader.varint();
        let _offset_delta = reader.varint();
        let key = reader.varint_bytes();
        let value = reader.varint_bytes().unwrap_or_default();
        let _header_count = reader.varint();
        messages.push(ProducedMessage { topic: topic.to_string(), partition, key, value, codec });
    }
    messages
}

/// Big-endian reads from a request; a request too short for what it announces is a bug of the test, so it panics.
struct Reader<'bytes> {
    bytes: &'bytes [u8],
}

impl<'bytes> Reader<'bytes> {
    fn take(&mut self, count: usize) -> &'bytes [u8] {
        let (head, tail) = self.bytes.split_at(count);
        self.bytes = tail;
        head
    }

    fn int8(&mut self) -> i8 {
        i8::from_be_bytes([self.take(1)[0]])
    }

    fn int16(&mut self) -> i16 {
        i16::from_be_bytes(self.take(2).try_into().expect("two bytes"))
    }

    fn int32(&mut self) -> i32 {
        i32::from_be_bytes(self.take(4).try_into().expect("four bytes"))
    }

    fn int64(&mut self) -> i64 {
        i64::from_be_bytes(self.take(8).try_into().expect("eight bytes"))
    }

    fn string(&mut self) -> String {
        self.nullable_string().unwrap_or_default()
    }

    fn nullable_string(&mut self) -> Option<String> {
        let length = self.int16();
        usize::try_from(length).ok().map(|length| String::from_utf8_lossy(self.take(length)).into_owned())
    }

    fn bytes(&mut self) -> &'bytes [u8] {
        let length = self.int32();
        self.take(usize::try_from(length).unwrap_or_default())
    }

    /// A zig-zag variable-length integer.
    fn varint(&mut self) -> i64 {
        let mut value: u64 = 0;
        let mut shift = 0;
        loop {
            let byte = self.take(1)[0];
            value |= u64::from(byte & 0x7f) << shift;
            shift += 7;
            if byte & 0x80 == 0 {
                return ((value >> 1) as i64) ^ -((value & 1) as i64);
            }
        }
    }

    /// Bytes behind a varint length; a negative length is null.
    fn varint_bytes(&mut self) -> Option<Vec<u8>> {
        let length = self.varint();
        usize::try_from(length).ok().map(|length| self.take(length).to_vec())
    }
}

#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    fn int8(&mut self, value: i8) {
        self.bytes.extend_from_slice(&value.to_be_bytes());
    }

    fn int16(&mut self, value: i16) {
        self.bytes.extend_from_slice(&value.to_be_bytes());
    }

    fn int32(&mut self, value: i32) {
        self.bytes.extend_from_slice(&value.to_be_bytes());
    }

    fn int64(&mut self, value: i64) {
        self.bytes.extend_from_slice(&value.to_be_bytes());
    }

    fn string(&mut self, value: &str) {
        self.int16(value.len() as i16);
        self.bytes.extend_from_slice(value.as_bytes());
    }

    fn finish(self) -> Vec<u8> {
        self.bytes
    }
}
