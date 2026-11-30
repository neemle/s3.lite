use super::*;
use crate::admin_types;
use crate::cmd::iam_directory_tests::TestDirectory;
use crate::cmd::site_replication_types::target_health_tests::TargetHealth;
use std::sync::atomic::{AtomicUsize, Ordering};

fn state() -> SrState {
    SrState {
        name: "east".into(),
        peers: HashMap::from([
            ("deployment-a".into(), admin_types::PeerInfo { name: "east".into(), ..Default::default() }),
            ("deployment-b".into(), admin_types::PeerInfo { name: "west".into(), ..Default::default() }),
        ]),
        ..Default::default()
    }
}

#[test]
fn replication_operation_reports_put_peer_outcomes_in_deployment_order() {
    let state = state();
    assert!(state.to_error_from_err_map(&HashMap::new(), "reload").is_ok());
    let outcomes = HashMap::from([
        ("deployment-b".into(), Err(anyhow!("peer configuration unavailable"))),
        ("deployment-a".into(), Ok(())),
    ]);
    let error = state.to_error_from_err_map(&outcomes, "reload").unwrap_err().to_string();
    let mut lines = error.lines();
    assert_eq!(lines.next().unwrap().trim_end(), "Site replication error(s):");
    assert_eq!(lines.next(), Some("'reload' on site east (deployment-a): succeeded"));
    assert_eq!(lines.next(), Some("'reload' on site west (deployment-b): failed(peer configuration unavailable)"));
    assert!(lines.next().is_none());
    let successes = HashMap::from([("deployment-a".into(), Ok(())), ("deployment-b".into(), Ok(()))]);
    assert!(state.to_error_from_err_map(&successes, "reload").is_ok());
}

#[test]
fn a_bad_peer_address_or_failed_authorization_does_not_mark_a_peer_offline() {
    let app = AppState::new();
    app.repl.bucket_target_sys.svc_set(Some(Arc::new(TargetHealth::default())));
    let mut state = state();
    let good = "https://west.example.test:9000";
    state.peers.get_mut("deployment-b").unwrap().endpoint = good.into();
    let denied = anyhow::Error::new(s3_client::ErrorResponse { code: "AccessDenied".into(), ..Default::default() });
    state.mark_peer_offline_when_unreachable(&app.repl, "deployment-b", &denied);
    assert!(!app.repl.bucket_target_sys.is_offline(&url::Url::parse(good).unwrap()));

    state.peers.get_mut("deployment-b").unwrap().endpoint = "https://[misconfigured-address".into();
    let unreachable = std::io::Error::from(std::io::ErrorKind::ConnectionRefused).into();
    state.mark_peer_offline_when_unreachable(&app.repl, "deployment-b", &unreachable);
    assert!(!app.repl.bucket_target_sys.is_offline(&url::Url::parse(good).unwrap()));
    state.log_peer_failure("west", "reload site configuration", unreachable);
}

#[tokio::test]
async fn a_replication_action_dispatches_local_and_remote_work_to_their_own_callbacks() {
    let state = state();
    let local_calls = AtomicUsize::new(0);
    let remote_calls = AtomicUsize::new(0);
    let local_action: Option<SelfActionFn<'_>> = Some(Box::new(|| {
        local_calls.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Ok(()) })
    }));
    let peer_action: PeerActionFn<'_> = Box::new(|deployment, peer| {
        assert_eq!(deployment, "deployment-b");
        assert_eq!(peer.name, "west");
        remote_calls.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Err(anyhow!("peer rejected reload")) })
    });
    state.run_action("deployment-a", "deployment-a", &local_action, &peer_action).await.unwrap();
    state.run_action("deployment-a", "deployment-a", &None, &peer_action).await.unwrap();
    let error = state.run_action("deployment-b", "deployment-a", &local_action, &peer_action).await.unwrap_err();

    assert_eq!(local_calls.load(Ordering::Relaxed), 1);
    assert_eq!(remote_calls.load(Ordering::Relaxed), 1);
    assert_eq!(error.to_string(), "peer rejected reload");
    assert_eq!(
        state.annotate_peer_err("west", "reload", Err(error)).unwrap_err().to_string(),
        "east->west: reload: peer rejected reload",
    );
    assert_eq!(
        state.annotate_err("reload", Err(anyhow!("configuration unavailable"))).unwrap_err().to_string(),
        "east: reload: configuration unavailable",
    );
    assert!(state.annotate_err("reload", Ok(())).is_ok());
}

#[tokio::test]
async fn a_site_client_uses_the_recorded_replication_identity_and_known_peer() {
    let app = Box::leak(Box::new(AppState::new()));
    app.repl.bucket_target_sys.svc_set(Some(Arc::new(TargetHealth::default())));
    let account = "site-replication-key";
    let mut state = state();
    state.service_account_access_key = account.into();
    state.peers.get_mut("deployment-b").unwrap().endpoint = "https://west.example.test:9000".into();
    let deps = SrDeps::of(app);

    app.iam.iam_sys.svc_set(Some(Arc::new(TestDirectory { lookup_unavailable: true, ..Default::default() })));
    let unavailable = state.get_site_client(deps, "deployment-b").err().unwrap();
    assert!(s3lite_errkit::has(&unavailable, &IamError::IAMNotInitialized));

    app.iam.iam_sys.svc_set(Some(Arc::new(TestDirectory::default())));
    let missing = state.get_site_client(deps, "deployment-b").err().unwrap();
    assert_eq!(missing.to_string(), "site replication service account not found");
    let missing = state.get_site_client_with_endpoint(deps, "deployment-b", "https://new-west.example.test:9000").err().unwrap();
    assert_eq!(missing.to_string(), "site replication service account not found");

    let credentials = auth::Credentials {
        access_key: account.into(),
        secret_key: "site-replication-test-secret".into(),
        ..Default::default()
    };
    app.iam.iam_sys.svc_set(Some(Arc::new(TestDirectory {
        users: HashMap::from([(account.into(), UserIdentity { credentials, ..Default::default() })]),
        ..Default::default()
    })));

    let client = state.get_site_client(deps, "deployment-b").unwrap();
    assert_eq!(client.endpoint(), "https://west.example.test:9000");
    let alternate = state.get_site_client_with_endpoint(deps, "deployment-b", "https://new-west.example.test:9000").unwrap();
    assert_eq!(alternate.endpoint(), "https://new-west.example.test:9000");

    let malformed = state.get_site_client_with_endpoint(deps, "deployment-b", "https://[2001:db8::1").err().unwrap();
    assert_eq!(malformed.downcast_ref::<url::ParseError>(), Some(&url::ParseError::InvalidIpv6Address));

    let unknown = state.get_site_client(deps, "removed-peer").err().unwrap();
    assert_eq!(unknown.to_string(), ERR_SR_PEER_NOT_FOUND.to_string());
    let unknown = state.get_site_client_with_endpoint(deps, "removed-peer", "https://west.example.test:9000").err().unwrap();
    assert_eq!(unknown.to_string(), ERR_SR_PEER_NOT_FOUND.to_string());
}
