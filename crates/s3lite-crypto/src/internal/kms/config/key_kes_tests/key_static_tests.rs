use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_blank_kes_endpoint_is_not_a_kes_server() {
    let _env = KmsEnv::new();
    _env.set(ENV_KES_ENDPOINT, "");
    _env.set(ENV_KES_DEFAULT_KEY, "mykey");
    _env.set(ENV_KESAPI_KEY, &api_key_text(&[3u8; 32]));

    let error = err_of(open_connection(CancellationToken::new(), None).await, "an endpoint set to nothing");
    assert_eq!(error.to_string(), "kms: no KES server endpoint provided");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_endpoint_whose_range_does_not_parse_is_refused() {
    let _env = KmsEnv::new();
    _env.set(ENV_KES_ENDPOINT, "http://host{5...1}.example:9603");
    _env.set(ENV_KES_DEFAULT_KEY, "mykey");
    _env.set(ENV_KESAPI_KEY, &api_key_text(&[3u8; 32]));

    let error = err_of(open_connection(CancellationToken::new(), None).await, "an endpoint with an inverted range");
    assert_eq!(error.to_string(), "kms: invalid endpoint 'http://host{5...1}.example:9603': incorrect range start 5 cannot be bigger than end 1");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_ca_path_of_the_environment_is_used_before_the_one_of_the_options() {
    let _env = KmsEnv::new();
    let server = fake_kes(vec![("GET /version", json_answer(200, json!({ "version": "mock-1" })))]).await;
    _env.kes_with_api_key(&server.endpoint);

    let junk = TempPath::file("kes-ca-junk", b"no certificate here");
    let options = ConnectionOptions { ca_dir: junk.text() };
    let error = err_of(open_connection(CancellationToken::new(), Some(&options)).await, "the CA file of the options holds no certificate");
    assert!(error.to_string().contains("does not contain a valid X.509 PEM-encoded certificate"), "the CA file is read: {error}");

    let good = TempPath::file("kes-ca-cert", &cert_pem(&[9u8; 32]));
    _env.set(ENV_KES_SERVER_CA, &good.text());
    let kms = open_connection(CancellationToken::new(), Some(&options)).await.expect("the variable of the environment wins over the options");
    assert_eq!(kms.version().await.expect("the answer of the fake KES"), "mock-1", "the roots of the file are added to the client");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_static_key_in_the_environment_builds_the_builtin_kms() {
    let _env = KmsEnv::new();
    _env.static_key(&static_key_text("mykey", &[7u8; 32]));

    let kms = open_connection(CancellationToken::new(), None).await.expect("the static key of the environment");
    assert_eq!(kms.type_, BUILTIN, "a static key is the built-in KMS, not KES");
    assert_eq!(kms.default_key, "mykey", "the name before the colon is the default key");

    let mut request = crate::internal::kms::MACRequest { name: String::new(), version: 0, message: b"the message to sign".to_vec() };
    let mac = kms.mac(&mut request).await.expect("the static key signs the message");
    assert_eq!(mac.len(), 32, "the signature is an HMAC-SHA256");
    assert_eq!(request.name, "mykey", "a request without a key name asks the default key");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_static_key_is_read_from_the_file_it_names() {
    let _env = KmsEnv::new();
    let file = TempPath::file("static-key", static_key_text("filekey", &[8u8; 32]).as_bytes());
    _env.set(ENV_KMS_SECRET_KEY_FILE, &file.text());

    let kms = open_connection(CancellationToken::new(), None).await.expect("the key file of the environment");
    assert_eq!(kms.type_, BUILTIN);
    assert_eq!(kms.default_key, "filekey", "the key of the file is the one that was read");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_static_key_file_that_cannot_be_read_is_reported() {
    let _env = KmsEnv::new();
    let directory = TempPath::directory("static-key-directory");
    _env.set(ENV_KMS_SECRET_KEY_FILE, &directory.text());

    let error = err_of(open_connection(CancellationToken::new(), None).await, "the key file is a directory");
    let io = error.chain().find_map(|cause| cause.downcast_ref::<std::io::Error>()).expect("the error of the read");
    assert_eq!(io.kind(), std::io::ErrorKind::IsADirectory, "a path that exists is kept, even when it cannot be read: {error}");

    let empty = TempPath::file("static-key-empty", b"");
    _env.set(ENV_KMS_SECRET_KEY_FILE, &empty.text());
    let error = err_of(open_connection(CancellationToken::new(), None).await, "the key file is empty");
    assert_eq!(error.to_string(), "kms: invalid secret key format", "an empty file is a key of no name and no bytes");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_implicit_static_key_of_the_container_image_is_dropped() {
    let _env = KmsEnv::new();

    // The image always sets the file variable; a path that is not there is no configuration.
    _env.set(ENV_KMS_SECRET_KEY_FILE, "/s3lite-crypto-absent/srv_master_key");
    let error = err_of(open_connection(CancellationToken::new(), None).await, "the file of the image is not there");
    assert_eq!(error.to_string(), "kms: no KMS configuration specified");

    // A variable set to nothing is no configuration either, for the key and for the file.
    _env.set(ENV_KMS_SECRET_KEY_FILE, "");
    let error = err_of(open_connection(CancellationToken::new(), None).await, "the file variable is empty");
    assert_eq!(error.to_string(), "kms: no KMS configuration specified");

    _env.set(ENV_KMS_SECRET_KEY, "");
    let error = err_of(open_connection(CancellationToken::new(), None).await, "the key variable is empty");
    assert_eq!(error.to_string(), "kms: no KMS configuration specified");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_static_key_file_below_a_regular_file_is_not_dropped() {
    let _env = KmsEnv::new();
    let file = TempPath::file("static-key-not-a-directory", b"not a directory");
    _env.set(ENV_KMS_SECRET_KEY_FILE, &format!("{}/srv_master_key", file.text()));

    let error = err_of(open_connection(CancellationToken::new(), None).await, "the path of the key file runs through a regular file");
    let io = error.chain().find_map(|cause| cause.downcast_ref::<std::io::Error>()).expect("the error of the read");
    assert_eq!(io.kind(), std::io::ErrorKind::NotADirectory, "only a path that is missing counts as implicit: {error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_keep_alive_task_describes_the_default_key_of_the_environment() {
    let _env = KmsEnv::new();
    _env.set(ENV_KES_DEFAULT_KEY, "mykey");
    let server = fake_kes(vec![("GET /v1/key/describe/mykey", json_answer(200, json!({})))]).await;

    let token = CancellationToken::new();
    spawn_kes_default_key_refresh(token.clone(), Arc::new(client_for(vec![server.endpoint.clone()])));

    // the first tick of the timer is spent before the loop, the second one comes after ten seconds
    tokio::time::sleep(Duration::from_secs(11)).await;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut seen = server.requests();
    while seen.is_empty() && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(5)).await;
        seen = server.requests();
    }
    assert_eq!(seen, vec![crate::kes_client::kes::kes_tests::Seen { method: "GET".into(), target: "/v1/key/describe/mykey".into(), body: String::new() }], "the task keeps the default key alive at KES");
    token.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_keep_alive_task_of_a_cancelled_context_asks_kes_nothing() {
    let _env = KmsEnv::new();
    _env.set(ENV_KES_DEFAULT_KEY, "mykey");
    let server = fake_kes(vec![("GET /v1/key/describe/mykey", json_answer(200, json!({})))]).await;

    let token = CancellationToken::new();
    token.cancel();
    spawn_kes_default_key_refresh(token, Arc::new(client_for(vec![server.endpoint.clone()])));

    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(server.requests().is_empty(), "the task returns as soon as the context is cancelled");
}
