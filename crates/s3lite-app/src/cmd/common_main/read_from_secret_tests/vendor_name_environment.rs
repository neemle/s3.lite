use super::*;

/// A server whose four local drives are directories under `root`.
fn app_with_drives(root: &TempDir) -> crate::cmd::App {
    let app = fresh_app();
    let layouts = vec![s3lite_types::reloc::layout::PoolDisksLayout { cmdline: String::new(), layout: vec![(1..=4).map(|index| root.join(&format!("d{index}"))).collect()] }];
    let context = s3lite_types::cmd::EndpointCtx::default();
    *app.cells.rt.endpoints.write() = crate::cmd::create_server_endpoints("127.0.0.1:9000", &layouts, false, &context).expect("endpoints").0;
    app
}

#[test]
fn another_vendor_name_takes_up_the_default_volume_of_the_drives_and_two_volumes_stop_the_boot() {
    let _environment = clean_environment();
    let root = TempDir::new("sys-volumes");
    let acme = s3lite_kernel::domain::kernel::vendor::Vendor::new("acme").unwrap();
    std::fs::create_dir_all(root.join("d1/.s3lite.sys")).unwrap();
    let adopting = app_with_drives(&root);
    init_sys_dirs_of(adopting, &acme).unwrap();
    assert_eq!(adopting.cells.rt.sys_dirs().meta(), ".s3lite.sys");

    std::fs::create_dir_all(root.join("d2/.acme.sys")).unwrap();
    let error = init_sys_dirs_of(app_with_drives(&root), &acme).unwrap_err().to_string();
    assert!(error.contains("Unable to choose the system directory of the drives"), "{error}");
}

#[test]
fn the_vendor_name_is_read_once_before_anything_uses_it_and_a_bad_or_late_value_stops_the_boot() {
    let mut environment = clean_environment();
    init_vendor().unwrap();
    assert!(s3lite_kernel::domain::kernel::vendor::active().is_default(), "no setting: the default profile");
    environment.set("VENDOR_COMPAT", "s3lite");
    init_vendor().unwrap();

    environment.set("VENDOR_COMPAT", "Not A Name");
    let error = init_vendor().unwrap_err().to_string();
    assert!(error.contains("Invalid VENDOR_COMPAT value in environment variable"), "{error}");
    let app = fresh_app();
    let error = server_handle_early_env_vars(app).unwrap_err().to_string();
    assert!(error.contains("Invalid VENDOR_COMPAT value"), "the early settings stop at the vendor name: {error}");
    // the profile of this process is the default one: a different name cannot be applied after it was set
    environment.set("VENDOR_COMPAT", "acme");
    let error = init_vendor().unwrap_err().to_string();
    assert!(error.contains("Unable to set the vendor name"), "{error}");
    assert!(s3lite_kernel::domain::kernel::vendor::active().is_default(), "a refused name changes nothing");
}

#[test]
fn the_vendor_name_of_the_process_applies_before_the_files_are_loaded() {
    let mut environment = clean_environment();
    init_vendor().unwrap();
    environment.set("VENDOR_COMPAT", "s3lite");
    assert!(load_env_vars_from_files().unwrap().is_empty());
    // the files are named by variables that carry the vendor's prefix: a name that cannot be applied stops the boot here
    environment.set("VENDOR_COMPAT", "acme");
    let error = load_env_vars_from_files().unwrap_err().to_string();
    assert!(error.contains("Unable to set the vendor name"), "{error}");
    environment.set("VENDOR_COMPAT", "Not A Name");
    let error = load_env_vars_from_files().unwrap_err().to_string();
    assert!(error.contains("Invalid VENDOR_COMPAT value"), "{error}");
}

#[test]
fn the_vendor_name_of_the_config_environment_file_applies_before_its_entries_are_loaded() {
    let mut environment = clean_environment();
    init_vendor().unwrap();
    let directory = TempDir::new("vendor-file");
    let file = directory.join("config.env");
    environment.set("S3LITE_CONFIG_ENV_FILE", &file);

    std::fs::write(&file, "VENDOR_COMPAT=s3lite
").unwrap();
    init_vendor_before_files().unwrap();
    // the last entry wins, as when the file is loaded
    std::fs::write(&file, "VENDOR_COMPAT=s3lite
VENDOR_COMPAT=acme
").unwrap();
    let error = load_env_vars_from_files().unwrap_err().to_string();
    assert!(error.contains("Unable to set the vendor name"), "{error}");
    std::fs::write(&file, "VENDOR_COMPAT=Not A Name
").unwrap();
    let error = init_vendor_before_files().unwrap_err().to_string();
    assert!(error.contains("Invalid VENDOR_COMPAT value"), "{error}");
    // the process environment names it: the file is not asked
    environment.set("VENDOR_COMPAT", "s3lite");
    init_vendor_before_files().unwrap();
    environment.remove("VENDOR_COMPAT");
    // a file that cannot be read is reported by the loading, not here
    std::fs::write(&file, "not an entry
").unwrap();
    init_vendor_before_files().unwrap();
    assert!(s3lite_kernel::domain::kernel::vendor::active().is_default());
}

#[tokio::test]
async fn the_environment_of_a_server_that_sets_nothing_is_accepted() {
    let _environment = clean_environment();
    server_handle_env_vars(fresh_app()).await.unwrap();
}

#[tokio::test]
async fn a_malformed_list_of_trusted_proxies_stops_the_boot() {
    let mut environment = clean_environment();
    environment.set("S3LITE_API_TRUSTED_PROXIES", "not-a-network");
    let error = server_handle_env_vars(fresh_app()).await.unwrap_err().to_string();
    assert!(error.starts_with("Invalid S3LITE_API_TRUSTED_PROXIES value in environment variable"), "{error}");
}

#[test]
fn the_url_of_the_server_must_be_a_plain_http_url_without_a_path() {
    let mut environment = clean_environment();
    let app = fresh_app();
    handle_server_url_env(app).unwrap();
    assert!(app.cells.rt.srv_endpoint_url.read().is_none());

    environment.set("S3LITE_SERVER_URL", "https://s3.example.com/");
    handle_server_url_env(app).unwrap();
    assert_eq!(*app.cells.rt.srv_endpoint.read(), "https://s3.example.com");
    assert!(app.cells.rt.srv_endpoint_url.read().is_some());

    environment.set("S3LITE_SERVER_URL", "ftp://s3.example.com");
    assert!(handle_server_url_env(app).unwrap_err().to_string().starts_with("Invalid S3LITE_SERVER_URL value in environment variable"));
    for unexpected in ["http://user:secret@s3.example.com", "http://s3.example.com/?query=1", "http://s3.example.com/?", "http://s3.example.com/#fragment", "http:opaque"] {
        environment.set("S3LITE_SERVER_URL", unexpected);
        assert!(handle_server_url_env(app).is_err(), "{unexpected}");
    }
}

#[test]
fn the_synchronous_writes_flag_takes_a_boolean() {
    let mut environment = clean_environment();
    let app = fresh_app();
    handle_fso_sync_env(app).unwrap();
    assert!(!app.cells.rt.fso_sync.load(Ordering::SeqCst));
    environment.set("S3LITE_FS_OSYNC", "on");
    handle_fso_sync_env(app).unwrap();
    assert!(app.cells.rt.fso_sync.load(Ordering::SeqCst));
    environment.set("S3LITE_FS_OSYNC", "sometimes");
    assert!(handle_fso_sync_env(app).unwrap_err().to_string().starts_with("Invalid S3LITE_FS_OSYNC value in environment variable"));
    environment.remove("S3LITE_FS_OSYNC");
}

#[test]
fn the_root_drive_threshold_is_a_size() {
    let mut environment = clean_environment();
    let app = fresh_app();
    handle_root_disk_threshold_env(app).unwrap();
    assert_eq!(app.cells.rt.root_disk_threshold.load(Ordering::SeqCst), 0);
    environment.set("S3LITE_ROOTDRIVE_THRESHOLD_SIZE", "2GiB");
    handle_root_disk_threshold_env(app).unwrap();
    assert_eq!(app.cells.rt.root_disk_threshold.load(Ordering::SeqCst), 2 << 30);
    environment.set("S3LITE_ROOTDRIVE_THRESHOLD_SIZE", "much");
    assert!(handle_root_disk_threshold_env(app).unwrap_err().to_string().contains("root drive threshold environment variable"));
}

#[test]
fn the_domains_are_sorted_names_that_do_not_overlap() {
    let mut environment = clean_environment();
    let app = fresh_app();
    handle_domain_env(app).unwrap();
    assert!(app.cells.rt.domain_names.read().is_empty());

    environment.set("S3LITE_DOMAIN", "s3.b.example.org,s3.a.example.com");
    handle_domain_env(app).unwrap();
    assert_eq!(*app.cells.rt.domain_names.read(), vec!["s3.a.example.com".to_string(), "s3.b.example.org".to_string()]);
    environment.set("S3LITE_DOMAIN", "single.example.com");
    handle_domain_env(fresh_app()).unwrap();

    environment.set("S3LITE_DOMAIN", "bad..domain");
    assert!(handle_domain_env(app).unwrap_err().to_string().starts_with("Invalid S3LITE_DOMAIN value in environment variable"));
    environment.set("S3LITE_DOMAIN", "example.com,s3.example.com");
    let error = handle_domain_env(app).unwrap_err().to_string();
    assert!(error.contains("Overlapping domains"), "{error}");
}

#[tokio::test]
async fn the_public_addresses_are_the_listed_ones_or_the_ones_of_the_host() {
    let mut environment = clean_environment();
    let app = fresh_app();
    handle_public_i_ps_env(app).await.unwrap();

    environment.set("S3LITE_PUBLIC_IPS", "10.1.2.3,localhost");
    handle_public_i_ps_env(app).await.unwrap();

    environment.set("S3LITE_PUBLIC_IPS", "host-that-does-not-exist.invalid");
    let error = handle_public_i_ps_env(app).await.unwrap_err().to_string();
    assert!(error.contains("invalid entry found in S3LITE_PUBLIC_IPS"), "{error}");
}

#[test]
fn a_root_user_needs_its_password_and_the_other_way_round() {
    let mut environment = clean_environment();
    check_root_credential_env().unwrap();
    environment.set("S3LITE_ROOT_USER", "root");
    assert!(check_root_credential_env().is_err());
    environment.set("S3LITE_ROOT_PASSWORD", "root-password");
    check_root_credential_env().unwrap();
    environment.remove("S3LITE_ROOT_USER");
    assert!(check_root_credential_env().is_err());
}

#[test]
fn the_root_credentials_come_from_the_environment_else_from_the_config_file() {
    let mut environment = clean_environment();
    let app = fresh_app();
    assert!(!load_root_credentials(app).unwrap().is_valid(), "nothing configured");
    assert!(!app.iam.cred_via_env.load(Ordering::SeqCst));

    {
        let mut ctxt = app.cells.rt.server_ctxt.write();
        ctxt.root_user = "file-user".to_string();
        ctxt.root_pwd = "file-password".to_string();
    }
    let from_file = load_root_credentials(app).unwrap();
    assert_eq!(from_file.access_key, "file-user");

    environment.set("S3LITE_ROOT_USER", "env-user");
    environment.set("S3LITE_ROOT_PASSWORD", "env-password");
    let from_environment = load_root_credentials(app).unwrap();
    assert_eq!((from_environment.access_key.as_str(), from_environment.secret_key.as_str()), ("env-user", "env-password"));
    assert!(app.iam.cred_via_env.load(Ordering::SeqCst));

    environment.set("S3LITE_ROOT_USER", "u");
    let error = load_root_credentials(app).unwrap_err().to_string();
    assert!(error.starts_with("Unable to validate credentials inherited from the shell environment"), "{error}");
}

#[tokio::test]
async fn handling_the_environment_stops_at_each_invalid_server_setting() {
    let mut environment = clean_environment();
    for (option, value, message) in [
        ("S3LITE_SERVER_URL", "ftp://s3.example", "Invalid S3LITE_SERVER_URL"),
        ("S3LITE_FS_OSYNC", "sometimes", "Invalid S3LITE_FS_OSYNC"),
        ("S3LITE_ROOTDRIVE_THRESHOLD_SIZE", "much", "root drive threshold"),
        ("S3LITE_DOMAIN", "bad..domain", "Invalid S3LITE_DOMAIN"),
        ("S3LITE_PUBLIC_IPS", "host with spaces", "S3LITE_PUBLIC_IPS"),
    ] {
        environment.set(option, value);
        let error = server_handle_env_vars(fresh_app()).await.unwrap_err();
        assert!(error.to_string().contains(message), "{error}");
        environment.remove(option);
    }
}

#[test]
fn an_incomplete_root_credentials_pair_in_the_config_file_is_ignored() {
    let _environment = clean_environment();
    let app = fresh_app();
    app.cells.rt.server_ctxt.write().root_user = "file-user".into();
    assert!(!load_root_credentials(app).unwrap().is_valid());
    assert!(!app.iam.cred_via_env.load(Ordering::SeqCst));
}

#[test]
fn the_url_of_the_server_is_checked_part_by_part() {
    for (url, valid) in [
        ("https://s3.example.com", true),
        ("https://s3.example.com/", true),
        ("http://user@s3.example.com", false),
        ("http://s3.example.com/?a=b", false),
        ("http://s3.example.com/?", false),
        ("http://s3.example.com/#top", false),
        ("http:opaque", false),
    ] {
        assert_eq!(xnet::parse_httpurl(url).map(|endpoint| is_valid_xnet_url_endpoint(&endpoint)).unwrap_or(false), valid, "{url}");
    }
}
