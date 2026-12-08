//! The HTTP stack of the KES client: the client is rebuilt exactly when the client certificate changes.
use super::*;
use parking_lot::Mutex;
use std::sync::Arc;

fn certificate_of(seed_byte: u8) -> Certificate {
    generate_certificate(&[seed_byte; 32])
}

/// A stack whose client certificate is whatever the test last stored in the returned cell.
fn stack_with(initial: Certificate) -> (KesHttp, Arc<Mutex<Certificate>>) {
    let current = Arc::new(Mutex::new(initial));
    let source = current.clone();
    (KesHttp::new(Vec::new(), Box::new(move || source.lock().clone())), current)
}

fn cached_fingerprint(stack: &KesHttp) -> Option<Vec<u8>> {
    stack.cache.lock().as_ref().map(|(fingerprint, _)| fingerprint.clone())
}

#[test]
fn the_client_is_built_once_per_certificate_and_rebuilt_when_the_certificate_rotates() {
    let (first, second) = (certificate_of(1), certificate_of(2));
    let (stack, current) = stack_with(first.clone());
    assert_eq!(cached_fingerprint(&stack), None, "nothing is built before the first request");

    stack.client().expect("a client for the first certificate");
    assert_eq!(cached_fingerprint(&stack), Some(first.certificate.concat()));
    stack.client().expect("the cached client");
    assert_eq!(cached_fingerprint(&stack), Some(first.certificate.concat()), "an unchanged certificate keeps the cached client");

    *current.lock() = second.clone();
    stack.client().expect("a client for the rotated certificate");
    assert_eq!(cached_fingerprint(&stack), Some(second.certificate.concat()), "the rotated certificate replaces the cached client");
}

#[test]
fn a_private_key_under_no_pem_label_leaves_the_cache_untouched() {
    let (stack, current) = stack_with(certificate_of(1));
    stack.client().expect("a client for a usable certificate");
    let kept = cached_fingerprint(&stack);

    *current.lock() = Certificate { certificate: certificate_of(2).certificate, private_key: vec![0u8; 8] };
    let error = stack.client().expect_err("an unusable private key");
    assert_eq!(error.to_string(), "kes: unable to use the client certificate / private key");
    assert_eq!(cached_fingerprint(&stack), kept, "the working client stays cached");
}

#[test]
fn an_api_key_is_the_seed_of_its_ed25519_pair_with_or_without_the_algorithm_byte() {
    let seed = [42u8; 32];
    let pair = [seed.as_slice(), ed25519_dalek::SigningKey::from_bytes(&seed).verifying_key().as_bytes()].concat();
    let with_algorithm = [[0u8].as_slice(), pair.as_slice()].concat();
    for text in [format!("kes:v1:{}", b64(&pair)), format!("kes:v1: {} ", b64(&with_algorithm))] {
        assert_eq!(api_key_seed(&text).expect("an accepted API key"), seed, "the 32 byte seed of the pair");
    }
    let refused = [
        "not-a-kes-key".to_string(),
        format!("kes:v2:{}", b64(&pair)),
        "kes:v1:!!!".to_string(),
        format!("kes:v1:{}", b64(&pair[..40])),
        format!("kes:v1:{}", b64(&[with_algorithm.as_slice(), &[0u8]].concat())),
    ];
    for text in refused {
        assert_eq!(api_key_seed(&text).expect_err("a refused API key").to_string(), "kes: invalid API key", "{text}");
    }
}

#[test]
fn a_refused_request_becomes_the_message_the_server_gave_or_the_reason_of_its_status() {
    let refused = api_error(403, br#"{"message":"prohibited by policy"}"#);
    let api = refused.downcast_ref::<ApiError>().expect("an API error");
    assert_eq!((api.status, &*api.message), (403, "prohibited by policy"));

    let plain_text = api_error(500, b"disk on fire");
    assert_eq!(&*plain_text.downcast_ref::<ApiError>().expect("an API error").message, "disk on fire", "a body that is not JSON is the message");

    let silent = api_error(404, b"");
    assert_eq!(&*silent.downcast_ref::<ApiError>().expect("an API error").message, "Not Found", "an empty body falls back to the reason of the status");

    let odd = api_error(599, b"");
    assert_eq!(&*odd.downcast_ref::<ApiError>().expect("an API error").message, "", "a status without a canonical reason has no message");
}

#[test]
fn a_key_name_is_percent_encoded_and_a_payload_member_is_base64() {
    assert_eq!(esc("my-key/2024"), "my%2Dkey%2F2024", "a key name cannot open another route");
    assert_eq!(b64(b"hi"), "aGk=");
    assert_eq!(unb64("aGk=").expect("valid base64"), b"hi");
    let error = unb64("not base64!!").expect_err("invalid base64");
    assert!(error.to_string().starts_with("kes: invalid response encoding: "), "{error}");
}

/// A self-signed RSA root CA (valid until 2036): what an operator points S3LITE_KMS_KES_CAPATH at.
const TEST_ROOT_CA_DER: &str = "MIIDGTCCAgGgAwIBAgIUfzpf7ux3FA7/bhgF9LQwQQlYaokwDQYJKoZIhvcNAQELBQAwHDEaMBgGA1UEAwwRczMubGl0ZSB0ZXN0IHJvb3QwHhcNMjYxMjAxMTAyMzI4WhcNMzYxMTI4MTAyMzI4WjAcMRowGAYDVQQDDBFzMy5saXRlIHRlc3Qgcm9vdDCCASIwDQYJKoZIhvcNAQEBBQADggEPADCCAQoCggEBALkh5ZJcfjGHxBaJdQHvRaHjl85uCTzAHDIeNKgIloLp4l23iLbLEVyKzITZqFUuM5vM1hQY50LIXK8XsGAiqGJDsQ0yPzW4M84Kw611sJm57/yzwHM8Om/YbAIv992y5pxEch2qXLGgAjKV1+grInLu3/VkmDHUKXNEosWHW3u0VPCGvWd30OztrJTqdtsT3oIzqm642caJ1WujX4OA1UjDOPOjMAlz2Pzpsqegrz2oSrJf5ZtTw5Wuf04/3Lrl6sqJUJysLrH0zqKsy5uVQz7+m8J8xp+H96mrOPioYyJz8+9ePUL7it7KRxehoBvN3So3YN82KAc+QtolKH6F2ssCAwEAAaNTMFEwHQYDVR0OBBYEFNc4XDo4UsE3PypHtK9rErbDuJypMB8GA1UdIwQYMBaAFNc4XDo4UsE3PypHtK9rErbDuJypMA8GA1UdEwEB/wQFMAMBAf8wDQYJKoZIhvcNAQELBQADggEBAGxyrcUvV12W0sCtVUIfWVbD1S87+/ROrxMHnjQ4ywd2tEsL7KjvyLlOePGY+fa5pB/4/LojB0Vywf47kjI+sQXM47L03J3oio75kcp6gPNGIGgFOUPtL2MTjkCSEx4Vvl/7wFi54PWiSTOW/jSmtGJg/+xUaerDDTBOZKB0F56xwYCc5MDhVdzLMfcICiGghwy9UtETA0W9ajSVozyLxSFPXS3uxSvTkmrRt+zdtrP6YMQCcNbpcplCfTydXYs+KAKlhzGWpuWe17j+Bp6KVQ6rMFuSE5Ty+JoeooyodUhToGsKiaGetC+J3NLXogHVs/ipFOD/wiCyntjkemf05QM=";

#[test]
fn the_root_cas_of_the_kes_server_are_trusted_by_the_built_client() {
    let roots = vec![unb64(TEST_ROOT_CA_DER).expect("the DER of the test root CA")];
    let certificate = certificate_of(3);
    let source = certificate.clone();
    let stack = KesHttp::new(roots, Box::new(move || source.clone()));
    stack.client().expect("a client that trusts the root CA of the KES server");
    assert_eq!(cached_fingerprint(&stack), Some(certificate.certificate.concat()), "the client that trusts the root CA is the cached one");
}

/// A KES server that announces a longer body than it ever sends.
async fn truncated_kes() -> String {
    use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a free port");
    let endpoint = format!("http://{}", listener.local_addr().expect("the address of the truncated KES"));
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let (reader, mut writer) = socket.into_split();
            let mut reader = tokio::io::BufReader::new(reader);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) if line.trim().is_empty() => break,
                    Ok(_) => continue,
                }
            }
            let _ = writer.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 64\r\nConnection: close\r\n\r\nshort\n").await;
            let _ = writer.shutdown().await;
        }
    });
    endpoint
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_body_shorter_than_its_announced_length_is_neither_an_api_error_nor_a_connection_error() {
    let endpoint = truncated_kes().await;
    let error = crate::kes_client::kes::kes_tests::client_for(vec![endpoint]).version().await.expect_err("the announced body never arrives");
    assert!(crate::kes_client::kes::is_conn_error(&error).is_none(), "the endpoint did answer the request: {error}");
    assert!(error.downcast_ref::<ApiError>().is_none(), "a half body is not an API error: {error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unusable_client_certificate_stops_the_request_before_the_endpoint_is_dialed() {
    let server = crate::kes_client::kes::kes_tests::fake_kes(vec![("GET /version", crate::kes_client::kes::kes_tests::json_answer(200, serde_json::json!({ "version": "mock-1" })))]).await;
    let good = generate_certificate(&[5u8; 32]);
    let stack = KesHttp::new(Vec::new(), Box::new(move || Certificate { certificate: good.certificate.clone(), private_key: vec![0u8; 8] }));
    let error = Client::new(vec![server.endpoint.clone()], stack).version().await.expect_err("the private key cannot be used");
    assert_eq!(error.to_string(), "kes: unable to use the client certificate / private key");
    assert!(server.requests().is_empty(), "no request left the process");
}
