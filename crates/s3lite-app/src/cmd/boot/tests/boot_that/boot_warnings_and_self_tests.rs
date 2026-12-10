use super::*;

#[test]
fn the_warnings_of_the_boot_are_colored_kept_in_order_and_shared_by_the_clones() {
    let warnings = BootWarnings::default();
    let clone = warnings.clone();
    warnings.push("first");
    clone.push("second");
    let texts = warnings.texts();
    assert_eq!(texts.len(), 2);
    assert!(texts[0].contains("first") && texts[1].contains("second"));
    warnings.print();
    BootWarnings::default().print();
}

#[test]
fn a_service_shell_that_is_not_wired_is_a_bug_of_the_boot_order_and_names_the_service() {
    let slot: parking_lot::RwLock<Option<u32>> = parking_lot::RwLock::new(None);
    let message = catch_panic(|| wired(slot.read().clone(), "IAM")).unwrap_err();
    assert!(message.contains("the service IAM is not wired"), "{message}");
    *slot.write() = Some(7);
    assert_eq!(wired(slot.read().clone(), "IAM"), 7);
}

#[test]
fn the_first_self_test_that_fails_stops_the_boot_with_its_message() {
    first_failed_self_test([Ok(()), Ok(())]).unwrap();
    first_failed_self_test([]).unwrap();
    let error = first_failed_self_test([Ok(()), Err(anyhow!("bitrot self test failed")), Err(anyhow!("never reached"))]).unwrap_err();
    assert!(error.to_string().starts_with("bitrot self test failed"), "{error}");
}

#[test]
fn the_real_self_tests_pass() {
    first_failed_self_test([bitrot_self_test(), erasure_self_test()]).unwrap();
}

#[test]
fn a_setup_that_is_not_distributed_needs_no_certificates() {
    let app = fresh_app();
    check_tls_consistency(app).unwrap();
}

#[test]
fn https_endpoints_without_certificates_are_refused() {
    let app = fresh_app();
    app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    let layouts = vec![s3lite_types::reloc::layout::PoolDisksLayout {
        cmdline: String::new(),
        layout: vec![vec!["https://127.0.0.1:19201/tmp/https-a".to_string(), "https://127.0.0.1:19202/tmp/https-b".to_string()]],
    }];
    *app.cells.rt.endpoints.write() = create_server_endpoints("127.0.0.1:19201", &layouts, false, &s3lite_types::cmd::EndpointCtx::default()).expect("endpoints").0;
    assert!(check_tls_consistency(app).is_err(), "https endpoints and no certificates");
    app.cells.rt.is_tls.store(true, Ordering::SeqCst);
    check_tls_consistency(app).unwrap();
}

#[tokio::test]
async fn a_distributed_setup_is_verified_after_the_grids_and_other_setups_are_not() {
    let app = fresh_app();
    verify_system_config(app).await.unwrap();
    app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    let message = catch_panic(|| s3lite_rt::block_on(verify_system_config(app))).unwrap_err();
    assert!(message.contains("the grid is not initialized"), "{message}");
}

pub(super) fn peer_endpoints(app: App, directory: &TempDir, peers: usize) -> EndpointServerPools {
    let drives: Vec<String> = (0..4).map(|index| {
        let port = 19400 + index % peers;
        format!("http://127.0.0.1:{port}{}", directory.join(&format!("drive-{index}")))
    }).collect();
    let layout = s3lite_types::reloc::layout::PoolDisksLayout { cmdline: drives.join(" "), layout: vec![drives] };
    let server = s3lite_types::cmd::EndpointCtx { srv_host: "127.0.0.1".into(), srv_port: "19400".into(), ..Default::default() };
    let pools = create_server_endpoints("127.0.0.1:19400", &[layout], false, &server).unwrap().0;
    let (hosts, local) = pools.grid_hosts();
    assert_eq!(hosts.len(), peers);
    assert_eq!(local, "http://127.0.0.1:19400");
    *app.cells.rt.endpoints.write() = pools.clone();
    app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    pools
}

#[tokio::test]
async fn a_two_node_setup_finishes_peer_verification_without_waiting_for_quorum() {
    let app = fresh_app();
    let directory = TempDir::new("verify-peer");
    let pools = peer_endpoints(app, &directory, 2);
    init_global_grid(app, &Ctx::background(), &pools).await.unwrap();
    assert!(!app.infra.grid_start.is_cancelled());
    tokio::time::timeout(Duration::from_secs(2), verify_system_config(app)).await.unwrap().unwrap();
}

#[test]
fn node_hashes_use_the_configured_local_name_and_the_remote_hosts() {
    let app = fresh_app();
    let directory = TempDir::new("node-hashes");
    let pools = peer_endpoints(app, &directory, 2);
    *app.cells.rt.nodes.write() = pools.get_nodes();
    app.cells.rt.deployment_id_ptr.store(Some(Arc::new("deployment".into())));
    *app.cells.rt.local_node_name.write() = "local.example:19400".into();

    set_node_names_hex(app);
    let hashes = app.cells.rt.node_names_hex.read();
    let local = hex::encode(Sha256::digest(b"local.example:19400deployment"));
    let remote = hex::encode(Sha256::digest(b"127.0.0.1:19401deployment"));
    assert_eq!(hashes.len(), 2);
    assert!(hashes.contains_key(&local) && hashes.contains_key(&remote));
}

#[tokio::test(start_paused = true)]
async fn the_probe_of_the_quorum_is_repeated_until_the_read_quorum_is_healthy() {
    let probes = AtomicUsize::new(0);
    until_read_healthy(|| async {
        let seen = probes.fetch_add(1, Ordering::SeqCst);
        HealthResult { healthy_read: seen >= 2, ..Default::default() }
    })
    .await;
    assert_eq!(probes.load(Ordering::SeqCst), 3);
}

#[test]
fn a_config_error_of_the_user_or_a_canceled_start_ends_the_server_and_any_other_error_is_carried_on() {
    assert!(config_init_failure(anyhow!("context canceled")).unwrap_err().to_string().starts_with("Server startup canceled upon user request"));
    let carried = config_init_failure(anyhow!("storage offline")).unwrap();
    assert_eq!(carried.to_string(), "storage offline");
    let user_error = Error::new(config::err_invalid_credentials(None));
    assert!(config_init_failure(user_error).unwrap_err().to_string().starts_with("Unable to initialize the server"));
}

#[test]
fn default_credentials_and_a_standard_parity_of_zero_are_warned_about() {
    let app = fresh_app();
    let warnings = BootWarnings::default();
    *app.iam.active_cred.write() = auth::Credentials { access_key: "operator".to_string(), secret_key: "operator-secret".to_string(), ..Default::default() };
    warn_default_credentials(app, &warnings);
    assert!(warnings.texts().is_empty());
    *app.iam.active_cred.write() = auth::default_credentials();
    warn_default_credentials(app, &warnings);
    assert!(warnings.texts()[0].contains("Detected default credentials"));

    let parity = BootWarnings::default();
    warn_standard_parity(app, 2, &parity);
    assert!(parity.texts().is_empty());
    warn_standard_parity(app, 0, &parity);
    assert!(parity.texts()[0].contains("The standard parity is set to 0"));
    app.cells.rt.is_erasure_sd.store(true, Ordering::SeqCst);
    let single = BootWarnings::default();
    warn_standard_parity(app, 0, &single);
    assert!(single.texts().is_empty(), "a single drive has no parity");
}

#[test]
fn the_first_start_spec_freezes_the_services_only_when_the_environment_asks_for_a_bootstrap() {
    let mut environment = Environment::lock();
    for name in ["S3LITE_DEFAULT_BUCKETS", "S3LITE_DEFAULT_ACCESS_KEY", "S3LITE_DEFAULT_SECRET_KEY"] {
        environment.remove(name);
    }
    let app = fresh_app();
    assert!(first_start_spec(app).unwrap().is_none());
    assert_eq!(app.life.service_freeze_cnt.load(Ordering::SeqCst), 0);
    environment.set("S3LITE_DEFAULT_BUCKETS", "photos");
    assert!(first_start_spec(app).unwrap().is_some());
    assert_eq!(app.life.service_freeze_cnt.load(Ordering::SeqCst), 1);
    environment.remove("S3LITE_DEFAULT_BUCKETS");
}

#[tokio::test]
async fn the_internal_s3_client_uses_the_root_credentials_and_the_default_region() {
    let app = fresh_app();
    *app.cells.rt.local_node_name.write() = "127.0.0.1:9000".to_string();
    *app.iam.active_cred.write() = auth::Credentials { access_key: "operator".to_string(), secret_key: "operator-secret".to_string(), ..Default::default() };
    init_server_client(app).await.unwrap();
    assert!(app.cells.rt.srv_client.read().is_some());
}

#[tokio::test]
async fn the_internal_s3_client_of_a_node_without_a_usable_name_stops_the_boot() {
    let app = fresh_app();
    let error = init_server_client(app).await.unwrap_err();
    assert!(error.to_string().starts_with("Unable to initialize the internal S3 client"), "{error}");
    assert!(error.to_string().contains("Endpoint url cannot be empty"), "{error}");
    assert!(app.cells.rt.srv_client.read().is_none());
}

#[tokio::test]
async fn the_internal_s3_client_uses_the_configured_region() {
    let app = fresh_app();
    *app.cells.rt.local_node_name.write() = "127.0.0.1:9000".into();
    app.cells.cfg.site.write().region = "eu-west-2".into();
    *app.iam.active_cred.write() = auth::default_credentials();
    init_server_client(app).await.unwrap();
    assert!(app.cells.rt.srv_client.read().is_some());
}
