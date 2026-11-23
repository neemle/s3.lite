use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use crate::kafka_broker::constants::{API_VERSIONS, METADATA, NO_ERROR, PRODUCE, SASL_AUTHENTICATE, SASL_AUTHENTICATION_FAILED, SASL_HANDSHAKE, UNSUPPORTED_SASL_MECHANISM};
use crate::kafka_broker::produced_message::ProducedMessage;
use crate::kafka_broker::shared::Shared;
use crate::kafka_broker::reader::Reader;
use crate::kafka_broker::writer::Writer;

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

pub(super) async fn accept_loop(listener: TcpListener, shared: Arc<Shared>) {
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
