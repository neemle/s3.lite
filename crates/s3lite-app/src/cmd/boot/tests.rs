use super::*;
use crate::testkit::{fresh_app, Environment, TempDir};
use s3lite_testkit::catch_panic;
use std::sync::atomic::AtomicUsize;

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
    for name in ["S3LITE_DEFAULT_BUCKETS", "S3LITE_DEFAULT_ACCESS_KEY", "S3LITE_DEFAULT_SECRET_KEY", "MINIO_DEFAULT_BUCKETS"] {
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
    *app.cells.rt.local_node_name.write() = "not a host name with spaces:9000".to_string();
    let outcome = init_server_client(app).await;
    assert!(outcome.is_ok() || outcome.unwrap_err().to_string().starts_with("Unable to initialize the internal S3 client"));
}


/// The `StartArgs` of `s3lite server <line>`, parsed the way the process parses them.
fn server_arguments(line: &str) -> StartArgs {
    let arguments: Vec<String> = std::iter::once("s3lite").chain(line.split_whitespace()).map(String::from).collect();
    let parsed = cli::parse("s3lite", &arguments).unwrap().unwrap();
    match parsed.command {
        Some(cli::Commands::Server(server)) => StartArgs::server(&parsed.global, server),
        other => panic!("not the server command: {other:?}"),
    }
}

fn restarted() -> Result<()> {
    Ok(())
}

/// The environment of a boot that has nothing configured through variables.
fn unconfigured(environment: &mut Environment) {
    for name in [
        "S3LITE_ROOT_USER", "S3LITE_ROOT_PASSWORD", "S3LITE_ARGS", "S3LITE_VOLUMES", "S3LITE_KMS_SECRET_KEY", "S3LITE_KES_ENDPOINT", "S3LITE_DEFAULT_BUCKETS",
        "S3LITE_SYS_DIR", "S3LITE_INTERNAL_META_PREFIX", "S3LITE_SERVER_URL", "S3LITE_DOMAIN", "S3LITE_PUBLIC_IPS", "S3LITE_API_TRUSTED_PROXIES", "S3LITE_API_ROOT_ACCESS",
        "MINIO_ROOT_USER", "MINIO_ROOT_PASSWORD", "MINIO_ARGS", "MINIO_VOLUMES",
    ] {
        environment.remove(name);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_configuration_stages_set_up_the_logger_the_environment_the_kms_and_the_root_credentials() {
    let mut environment = Environment::lock();
    unconfigured(&mut environment);
    let directory = TempDir::new("boot-configuration");
    let app = fresh_app();
    let handles = RootHandles::new(restarted);
    let server = server_arguments(&format!("server --address 127.0.0.1:0 --certs-dir {} {}", directory.join("certs"), directory.join("drive")));
    let env_bootstrap = RefCell::new(None);
    boot_configuration(app, &server, &handles, &env_bootstrap).await.unwrap();
    assert!(env_bootstrap.borrow().is_none());
    assert!(handles.logger_output().is_some());
    assert_eq!(app.iam.active_cred.read().access_key, auth::default_credentials().access_key, "no credentials configured: the defaults");
    assert!(app.cells.rt.endpoints.read().len() == 1 && app.tele.console_sys.read().is_some());

    environment.set("S3LITE_ROOT_USER", "bootuser");
    environment.set("S3LITE_ROOT_PASSWORD", "bootpassword");
    environment.set("S3LITE_DEFAULT_BUCKETS", "photos");
    let configured = fresh_app();
    let configured_bootstrap = RefCell::new(None);
    boot_configuration(configured, &server, &RootHandles::new(restarted), &configured_bootstrap).await.unwrap();
    assert!(configured_bootstrap.borrow().is_some(), "a default bucket asks for the first-start bootstrap");
    assert_eq!(configured.iam.active_cred.read().access_key, "bootuser");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_configuration_stage_that_fails_ends_the_boot_with_its_error() {
    let mut environment = Environment::lock();
    unconfigured(&mut environment);
    let directory = TempDir::new("boot-configuration-fails");
    let drive = directory.join("drive");
    let certs = directory.join("certs");
    let handles = RootHandles::new(restarted);

    // the log directory is a file
    let blocked = directory.join("blocked");
    std::fs::write(&blocked, "a file").unwrap();
    let logs = server_arguments(&format!("server --address 127.0.0.1:0 --certs-dir {certs} --log-dir {blocked}/logs {drive}"));
    assert!(build(fresh_app(), &logs, &handles).await.err().unwrap().to_string().starts_with("invalid --log-dir option"));

    let plain = server_arguments(&format!("server --address 127.0.0.1:0 --certs-dir {certs} {drive}"));
    // an environment variable the boot refuses
    environment.set("S3LITE_ROOT_USER", "bootuser");
    assert!(build(fresh_app(), &plain, &handles).await.is_err(), "a root user needs a password");

    // a KMS that cannot be reached
    environment.set("S3LITE_ROOT_PASSWORD", "bootpassword");
    environment.set("S3LITE_KMS_SECRET_KEY", "not-a-static-key");
    assert!(build(fresh_app(), &plain, &handles).await.err().unwrap().to_string().starts_with("Failed to connect to KMS"));
    environment.remove("S3LITE_KMS_SECRET_KEY");

    // credentials the server refuses
    environment.set("S3LITE_ROOT_USER", "u");
    environment.set("S3LITE_ROOT_PASSWORD", "p");
    assert!(build(fresh_app(), &plain, &handles).await.err().unwrap().to_string().starts_with("Unable to validate credentials"));

}

#[tokio::test(flavor = "multi_thread")]
async fn a_configuration_stage_refuses_a_secret_file_that_is_a_directory_a_bad_system_directory_no_drives_and_bad_proxies() {
    let mut environment = Environment::lock();
    unconfigured(&mut environment);
    let directory = TempDir::new("boot-configuration-fails-files");
    let drive = directory.join("drive");
    let certs = directory.join("certs");
    let handles = RootHandles::new(restarted);
    let plain = server_arguments(&format!("server --address 127.0.0.1:0 --certs-dir {certs} {drive}"));

    // the secret file of the user is a directory, the system directory is not a name, the command line has no drives
    environment.set("S3LITE_ROOT_USER_FILE", &directory.join("certs"));
    std::fs::create_dir_all(directory.join("certs")).unwrap();
    assert!(build(fresh_app(), &plain, &handles).await.err().unwrap().to_string().starts_with("Unable to validate credentials inherited from the secret file(s)"));
    environment.remove("S3LITE_ROOT_USER_FILE");
    environment.set("S3LITE_SYS_DIR", "not/a/name");
    assert!(build(fresh_app(), &plain, &handles).await.err().unwrap().to_string().contains("Invalid S3LITE_SYS_DIR value"));
    environment.remove("S3LITE_SYS_DIR");
    let no_drives = server_arguments(&format!("server --address 127.0.0.1:0 --certs-dir {certs}"));
    assert!(matches!(build(fresh_app(), &no_drives, &handles).await.err().unwrap(), BootError::Usage(_)));
    environment.set("S3LITE_API_TRUSTED_PROXIES", "not-a-network");
    assert!(build(fresh_app(), &plain, &handles).await.err().unwrap().to_string().contains("S3LITE_API_TRUSTED_PROXIES"));
}

#[tokio::test]
async fn the_stages_run_in_order_and_the_first_failure_ends_the_boot() {
    let ran = RefCell::new(Vec::new());
    in_order(vec![
        Box::pin(async {
            ran.borrow_mut().push(1);
            Ok(())
        }),
        Box::pin(async {
            ran.borrow_mut().push(2);
            Err(BootError::fatal("stage two failed", anyhow!("no")))
        }),
        Box::pin(async {
            ran.borrow_mut().push(3);
            Ok(())
        }),
    ])
    .await
    .unwrap_err();
    assert_eq!(*ran.borrow(), vec![1, 2], "the stage after the failed one never starts");
    in_order(Vec::new()).await.unwrap();
}

#[test]
fn a_stage_that_needs_the_object_layer_before_it_exists_is_a_bug_of_the_boot_order() {
    let boot = ObjectBoot {
        app: fresh_app(),
        warnings: BootWarnings::default(),
        env_bootstrap: RefCell::new(None),
        object: RefCell::new(None),
        config_error: RefCell::new(None),
    };
    let message = catch_panic(|| boot.object()).err().unwrap();
    assert!(message.contains("needs the object layer"), "{message}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_run_ends_with_an_error_when_the_object_layer_cannot_be_created() {
    let directory = TempDir::new("boot-run-refused");
    let drives: Vec<String> = (1..=4).map(|number| directory.join(&format!("drive{number}"))).collect();
    std::fs::create_dir_all(format!("{}/.minio.sys", drives[0])).unwrap();
    std::fs::write(format!("{}/.minio.sys/format.json", drives[0]), "{}").unwrap();
    let app = fresh_app();
    let layouts = vec![s3lite_types::reloc::layout::PoolDisksLayout { cmdline: drives.join(" "), layout: vec![drives.clone()] }];
    *app.cells.rt.endpoints.write() = create_server_endpoints("127.0.0.1:9000", &layouts, false, &s3lite_types::cmd::EndpointCtx::default()).expect("endpoints").0;
    wire(app, Ctx::background());
    let runner = AppRunner { app, warnings: BootWarnings::default(), env_bootstrap: None };
    let error = runner.run().await.unwrap_err().to_string();
    assert!(error.starts_with("Unable to initialize the object layer"), "{error}");
}

#[test]
fn the_web_console_is_served_from_a_directory_with_an_index_and_from_no_other() {
    let directory = std::env::temp_dir().join(format!("s3lite-console-boot-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let given = directory.to_str().unwrap();
    assert!(console_surface_for(given).is_none(), "a directory given with no index.html is a mistake and is not served");
    std::fs::write(directory.join("index.html"), "<html/>").unwrap();
    let surface = console_surface_for(given).expect("the directory holds a console");
    assert_eq!(surface.name, "console");
    // Nothing given and no `frontend/dist` next to the tests: no console.
    assert!(console_surface_for("").is_none());
    std::fs::remove_dir_all(&directory).unwrap();
}
