use super::*;

#[tokio::test]
async fn grpc_key_and_lease_calls_carry_their_parameters_to_the_channel() {
    let config = config();
    let backend = GrpcBackend::after_dial(&config, ready(dial(&config, key_rpcs).await))
        .await
        .unwrap();
    assert_eq!(backend.endpoints(), config.endpoints);
    let key = b"archive/catalog".to_vec();
    assert_eq!(
        backend.range(key.clone(), false, false).await.unwrap(),
        [(key.clone(), b"ready".to_vec())]
    );
    assert_eq!(
        backend.range(key.clone(), true, true).await.unwrap(),
        [(key.clone(), Vec::new())]
    );
    backend.put(key.clone(), b"ready".to_vec(), 0).await.unwrap();
    let lease = backend.grant(30).await.unwrap();
    assert_eq!(lease, 17);
    backend.put(key.clone(), b"ready".to_vec(), lease).await.unwrap();
    backend.lock(b"archive/lock".to_vec(), lease).await.unwrap();
    backend.delete(key.clone(), false).await.unwrap();
    backend.delete(key, true).await.unwrap();
    backend.revoke(lease).await.unwrap();
    assert_eq!(backend.grant(60).await.unwrap_err().to_string(), "lease quota exceeded");
}

#[tokio::test(start_paused = true)]
async fn connecting_requires_a_successful_status_reply_before_the_dial_deadline() {
    let mut config = config();
    config.dial_timeout = Duration::from_secs(3);
    let denied = dial(&config, |request: Request| async move {
        assert_eq!(request.uri().path(), "/etcdserverpb.Maintenance/Status");
        Ok(unary(request, |_: PbStatusRequest| {
            Err::<PbStatusResponse, _>(Status::permission_denied("no status"))
        })
        .await)
    })
    .await;
    let error = GrpcBackend::after_dial(&config, ready(denied)).await.err().unwrap();
    assert!(error.to_string().contains("no status"));

    let stalled = dial(&config, |request: Request| async move {
        assert_eq!(request.uri().path(), "/etcdserverpb.Maintenance/Status");
        std::future::pending().await
    })
    .await;
    let error = GrpcBackend::after_dial(&config, ready(stalled)).await.err().unwrap();
    assert_eq!(error.downcast_ref(), Some(&s3lite_ctx::CtxError::DeadlineExceeded));

    config.endpoints.clear();
    let no_endpoints = dial(&config, key_rpcs).await;
    let error = GrpcBackend::after_dial(&config, ready(no_endpoints))
        .await
        .err()
        .unwrap();
    assert!(error.to_string().contains("empty endpoints"));
}

#[tokio::test(start_paused = true)]
async fn connected_clients_use_the_namespace_and_the_configured_call_timeout() {
    use crate::EtcdClient;

    let mut config = config();
    let backend = GrpcBackend::after_dial(&config, ready(dial(&config, key_rpcs).await)).await;
    let client = EtcdClient::after_dial(&config, "archive/", ready(backend))
        .await
        .unwrap();
    assert_eq!(client.get("catalog").await.unwrap().unwrap(), b"ready");

    config.call_timeout = Duration::from_secs(4);
    let dial = dial(&config, |request: Request| async move {
        if request.uri().path() == "/etcdserverpb.KV/Range" {
            return std::future::pending().await;
        }
        key_rpcs(request).await
    })
    .await;
    let backend = GrpcBackend::after_dial(&config, ready(dial)).await;
    let client = EtcdClient::after_dial(&config, "archive/", ready(backend))
        .await
        .unwrap();
    let start = tokio::time::Instant::now();
    let error = client.get("catalog").await.unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&s3lite_ctx::CtxError::DeadlineExceeded));
    assert_eq!(start.elapsed(), Duration::from_secs(4));

    config.endpoints.clear();
    let failed = GrpcBackend::connect(&config).await;
    let error = EtcdClient::after_dial(&config, "archive/", ready(failed))
        .await
        .err()
        .unwrap();
    assert!(error.to_string().contains("empty endpoints"));
}

#[test]
fn grpc_options_accept_keepalive_credentials_and_empty_tls_configuration() {
    let mut client_config = config();
    client_config.keep_alive_time = Duration::from_secs(15);
    client_config.username = "unit-user".into();
    assert!(connect_options(&client_config).is_ok());
    client_config.keep_alive_timeout = Duration::from_secs(3);
    client_config.tls = Some(EtcdTls::default());
    assert!(connect_options(&client_config).is_ok());
}

#[tokio::test]
async fn grpc_tls_configuration_reports_missing_identity_files_before_dialing() {
    let files = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/reference_tls");
    let cert = files.join("valid.crt").to_string_lossy().into_owned();
    let key = files.join("valid.key").to_string_lossy().into_owned();
    let missing = files.join("missing-identity.pem").to_string_lossy().into_owned();
    let usable = EtcdTls {
        ca_pem: std::fs::read(files.join("ca1.pem")).unwrap(),
        client_cert_file: cert.clone(),
        client_key_file: key.clone(),
    };
    assert!(tls_options(&usable).is_ok());
    let incomplete = EtcdTls {
        client_cert_file: cert.clone(),
        ..Default::default()
    };
    assert!(tls_options(&incomplete).is_ok());
    let mut client_config = config();
    for (cert, key) in [(missing.clone(), key), (cert, missing.clone())] {
        client_config.tls = Some(EtcdTls {
            client_cert_file: cert,
            client_key_file: key,
            ..Default::default()
        });
        let error = GrpcBackend::connect(&client_config).await.err().unwrap();
        assert!(error.to_string().contains(&missing));
    }
}
