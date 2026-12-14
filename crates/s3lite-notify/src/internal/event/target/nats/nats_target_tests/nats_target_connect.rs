use super::*;

#[test]
fn directly_sending_an_event_before_connecting_returns_not_connected() {
    let args = args();
    args.ensure_valid().unwrap();
    let target = new_nats_target("archive", args, Arc::new(|_, _, _, _| {})).unwrap();

    let error = target.send(created_event()).unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}

#[test]
fn the_first_save_reports_a_refused_nats_connection_as_offline() {
    let mut target = NATSTarget::new("archive", args(), Arc::new(|_, _, _, _| {}), None);
    target.dial = Arc::new(|_, address| {
        assert_eq!(address, "broker.example:4222");
        Err(io::Error::from(io::ErrorKind::ConnectionRefused).into())
    });

    let error = target.save(created_event()).unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}

#[test]
fn configured_nats_ping_interval_reaches_the_sdk_options() {
    // ConnectOptions exposes its timer setting through Debug, without opening a connection.
    let mut nats_args = args();
    nats_args.ping_interval = 25_000_000_000;
    let options = nats_args.connect_options().unwrap();

    assert!(format!("{options:?}").contains(r#""ping_interval": 25s"#));
}

#[test]
fn enabled_nats_targets_require_an_address_subject_and_complete_credential_pairs() {
    type InvalidConfig = (&'static str, fn(&mut NATSArgs));
    let cases: [InvalidConfig; 7] = [
        ("empty address", |args| args.address = Default::default()),
        ("empty subject", |args| args.subject.clear()),
        ("cert and key must be specified as a pair", |args| {
            args.client_cert = "client.pem".into()
        }),
        ("cert and key must be specified as a pair", |args| {
            args.client_key = "client.key".into()
        }),
        ("username and password must be specified as a pair", |args| {
            args.username = "username".into()
        }),
        ("username and password must be specified as a pair", |args| {
            args.password = "password".into()
        }),
        ("queueDir path should be absolute", |args| {
            args.queue_dir = "relative/queue".into()
        }),
    ];

    for (expected, change) in cases {
        let mut cfg = args();
        change(&mut cfg);
        assert_eq!(cfg.ensure_valid().unwrap_err().to_string(), expected);
    }
    assert!(NATSArgs::default().ensure_valid().is_ok());
}

#[test]
fn nats_handshake_first_keeps_the_requested_root_and_client_certificates() {
    let mut cfg = args();
    cfg.tls_handshake_first = true;
    cfg.cert_authority = "root.pem".into();
    cfg.client_cert = "client.pem".into();
    cfg.client_key = "client.key".into();
    cfg.username = "fixture-user".into();
    cfg.password = "fixture-password".into();
    cfg.ensure_valid().unwrap();

    let options = format!("{:?}", cfg.connect_options().unwrap());

    for expected in [
        r#""tls_required": true"#,
        r#""tls_first": true"#,
        r#""certificates": ["root.pem"]"#,
        r#""client_cert": Some("client.pem")"#,
        r#""client_key": Some("client.key")"#,
    ] {
        assert!(options.contains(expected), "{expected} was absent");
    }
}

#[test]
fn nats_tls_modes_require_the_sdk_to_use_tls() {
    for (secure, tls, skip_verify) in [(true, false, false), (false, true, false), (false, true, true)] {
        let cfg = NATSArgs {
            secure,
            tls,
            tls_skip_verify: skip_verify,
            ..args()
        };
        let options = format!("{:?}", cfg.connect_options().unwrap());
        assert!(options.contains(r#""tls_required": true"#));
        assert!(options.contains(r#""tls_first": false"#));
    }
}

#[tokio::test]
async fn a_missing_nats_credentials_file_is_reported_before_dialing() {
    let directory = ScratchDir::new();
    let path = directory.path().join("missing.creds");
    let mut cfg = args();
    cfg.user_credentials = path.to_string_lossy().into_owned();
    let mut target = NATSTarget::new("archive", cfg, silent_logger(), None);
    target.dial = Arc::new(|_, _| panic!("dialed before loading credentials"));

    let error = target.check_active().unwrap_err();

    assert!(error.downcast_ref::<io::Error>().is_some());
    assert!(error.to_string().contains("missing.creds"));
}

#[tokio::test]
async fn a_nats_credentials_file_with_a_user_jwt_and_seed_allows_dialing() {
    let directory = ScratchDir::new();
    let creds_path = directory.path().join("archive.creds");
    std::fs::write(&creds_path, nats_test_credentials()).unwrap();
    let mut cfg = args();
    cfg.user_credentials = creds_path.to_string_lossy().into_owned();
    let (target, broker) = connected_target(cfg);

    target.save(created_event()).unwrap();

    let state = broker.0.lock().unwrap();
    assert_eq!(state.deliveries.len(), 1);
    assert_eq!(state.deliveries[0].subject, "objects.created");
}
