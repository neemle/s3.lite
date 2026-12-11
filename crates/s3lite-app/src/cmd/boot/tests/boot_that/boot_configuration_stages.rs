use super::*;

/// The `StartArgs` of `s3lite server <line>`, parsed the way the process parses them.
pub(in super::super) fn server_arguments(line: &str) -> StartArgs {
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
pub(in super::super) fn unconfigured(environment: &mut Environment) {
    for name in [
        "S3LITE_ROOT_USER", "S3LITE_ROOT_PASSWORD", "S3LITE_ARGS", "S3LITE_VOLUMES", "S3LITE_KMS_SECRET_KEY", "S3LITE_KES_ENDPOINT", "S3LITE_DEFAULT_BUCKETS",
        "VENDOR_COMPAT", "S3LITE_INTERNAL_META_PREFIX", "S3LITE_SERVER_URL", "S3LITE_DOMAIN", "S3LITE_PUBLIC_IPS", "S3LITE_API_TRUSTED_PROXIES", "S3LITE_API_ROOT_ACCESS",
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

    // the secret file of the user is a directory, the command line has no drives
    environment.set("S3LITE_ROOT_USER_FILE", &directory.join("certs"));
    std::fs::create_dir_all(directory.join("certs")).unwrap();
    assert!(build(fresh_app(), &plain, &handles).await.err().unwrap().to_string().starts_with("Unable to validate credentials inherited from the secret file(s)"));
    environment.remove("S3LITE_ROOT_USER_FILE");
    environment.set("VENDOR_COMPAT", "Not A Name");
    assert!(build(fresh_app(), &plain, &handles).await.err().unwrap().to_string().contains("Invalid VENDOR_COMPAT value"));
    environment.remove("VENDOR_COMPAT");
    let no_drives = server_arguments(&format!("server --address 127.0.0.1:0 --certs-dir {certs}"));
    assert!(matches!(build(fresh_app(), &no_drives, &handles).await.err().unwrap(), BootError::Usage(_)));
    environment.set("S3LITE_API_TRUSTED_PROXIES", "not-a-network");
    assert!(build(fresh_app(), &plain, &handles).await.err().unwrap().to_string().contains("S3LITE_API_TRUSTED_PROXIES"));
}

#[tokio::test(flavor = "multi_thread")]
async fn root_access_can_be_disabled_with_kms_generated_credentials_and_bad_bootstrap_is_refused() {
    let mut environment = Environment::lock();
    unconfigured(&mut environment);
    environment.set("S3LITE_API_ROOT_ACCESS", "off");
    environment.set("S3LITE_KMS_SECRET_KEY", "bootstrap-key:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=");
    let directory = TempDir::new("boot-kms-root");
    let server = server_arguments(&format!("server --address 127.0.0.1:0 --certs-dir {} {}", directory.join("certs"), directory.join("drive")));
    let handles = RootHandles::new(restarted);
    let app = fresh_app();
    let requested = RefCell::new(None);
    boot_configuration(app, &server, &handles, &requested).await.unwrap();
    let credentials = app.iam.active_cred.read().clone();
    assert!(credentials.is_valid());
    assert_ne!(credentials.access_key, auth::default_credentials().access_key);
    assert!(!app.iam.node_auth_token.read().is_empty());
    assert!(requested.borrow().is_none());

    environment.set("S3LITE_DEFAULT_BUCKETS", "INVALID");
    let error = boot_configuration(fresh_app(), &server, &handles, &RefCell::new(None)).await.unwrap_err();
    assert!(error.to_string().contains("bootstrap"), "{error:#}");
}

#[tokio::test]
async fn failed_kms_root_credential_generation_keeps_internode_authentication_unset() {
    let mut environment = Environment::lock();
    unconfigured(&mut environment);
    environment.set("S3LITE_API_ROOT_ACCESS", "off");
    let app = crate::cmd::common_main::app_with_mac_replies([
        Err(std::io::Error::from(std::io::ErrorKind::ConnectionReset).into()),
    ]);
    let error = init_root_credentials(app).await.unwrap_err();
    assert!(error.to_string().contains("Unable to generate root access key using KMS"), "{error:#}");
    assert!(app.iam.node_auth_token.read().is_empty());
}

#[test]
fn a_distributed_http_layout_refuses_tls_certificates() {
    let app = fresh_app();
    app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    app.cells.rt.is_tls.store(true, Ordering::SeqCst);
    let layouts = vec![s3lite_types::reloc::layout::PoolDisksLayout {
        cmdline: String::new(),
        layout: vec![vec!["http://127.0.0.1:19301/tmp/http-a".into(), "http://127.0.0.1:19302/tmp/http-b".into()]],
    }];
    *app.cells.rt.endpoints.write() = create_server_endpoints(
        "127.0.0.1:19301", &layouts, false, &s3lite_types::cmd::EndpointCtx::default(),
    ).unwrap().0;
    let error = check_tls_consistency(app).unwrap_err();
    assert!(error.to_string().contains("HTTP"), "{error:#}");
}
