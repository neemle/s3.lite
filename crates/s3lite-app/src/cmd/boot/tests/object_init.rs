use super::*;
use crate::cmd::boot::object_boot::ObjectBoot;
use crate::testkit::boot_objects::BootObjects;
use crate::testkit::{Environment, RecordedExits, fresh_app};
use s3lite_api::internal::auth;
use s3lite_services::first_start::server::spec_from_env;
use std::cell::RefCell;

#[tokio::test(start_paused = true)]
async fn bucket_listing_retries_an_unavailable_drive_and_keeps_names() {
    let objects = Arc::new(BootObjects::default());
    objects.queue_bucket_listing(Err(StorageError::DiskNotFound.into()));
    objects.queue_bucket_listing(Ok(vec![
        BucketInfo { name: "photos".into(), ..Default::default() },
        BucketInfo { name: "logs".into(), ..Default::default() },
    ]));
    let layer: Obj = objects;
    assert_eq!(list_bucket_names(&layer).await, ["photos", "logs"]);
}

#[tokio::test]
async fn bucket_listing_returns_no_buckets_when_the_error_cannot_be_retried() {
    let objects = Arc::new(BootObjects::default());
    objects.queue_bucket_listing(Err(StorageError::DiskAccessDenied.into()));
    let layer: Obj = objects;
    assert!(list_bucket_names(&layer).await.is_empty());
}

#[tokio::test]
async fn a_healthy_object_layer_supplies_the_stored_startup_configuration() {
    let _environment = Environment::lock();
    let app = fresh_app();
    let objects = Arc::new(BootObjects::default());
    objects.insert(
        &format!("{SYS_CONFIG_PREFIX}/{SYS_CONFIG_FILE}"),
        br#"{"site":{"_":[{"key":"name","value":"startup-site"}]}}"#.to_vec(),
        std::time::UNIX_EPOCH,
    );
    let boot = ObjectBoot {
        app,
        warnings: BootWarnings::default(),
        env_bootstrap: RefCell::new(None),
        object: RefCell::new(Some(objects)),
        config_error: RefCell::new(None),
    };

    boot.load_configuration().await.unwrap();
    assert_eq!(app.cells.cfg.site.read().name(), "startup-site");
    assert!(boot.config_error.borrow().is_none());
}

fn configured_site(objects: &BootObjects) {
    objects.insert(
        &format!("{SYS_CONFIG_PREFIX}/{SYS_CONFIG_FILE}"),
        br#"{"site":{"_":[{"key":"name","value":"startup-site"}]}}"#.to_vec(),
        std::time::UNIX_EPOCH,
    );
}

#[tokio::test(start_paused = true)]
async fn configuration_startup_retries_storage_and_treats_cancellation_as_terminal() {
    let _environment = Environment::lock();
    let app = fresh_app();
    app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    let objects = Arc::new(BootObjects::default());
    configured_site(&objects);
    objects.fail_next_read(StorageError::DiskNotFound.into());
    initialize_server_config(app, Ctx::background(), objects.clone()).await.unwrap();
    assert_eq!(app.cells.cfg.site.read().name(), "startup-site");

    let canceled = Ctx::background().child();
    canceled.cancel();
    let error = initialize_server_config(app, canceled, objects).await.unwrap_err();
    assert!(error.to_string().contains("stopped gracefully context canceled"), "{error:#}");
}

#[tokio::test]
async fn startup_continues_after_a_nonretriable_storage_error() {
    let _environment = Environment::lock();
    let app = fresh_app();
    let objects = Arc::new(BootObjects::default());
    objects.fail_next_read(StorageError::DiskAccessDenied.into());
    initialize_server_config(app, Ctx::background(), objects.clone()).await.unwrap();
    assert!(app.cells.cfg.server_config.read().is_none());
}

#[tokio::test]
async fn startup_stops_with_the_typed_invalid_legacy_notification_error() {
    use s3lite_api::internal::config::notify::LegacyDatabaseTargetError;

    let _environment = Environment::lock();
    let app = fresh_app();
    let objects = Arc::new(BootObjects::default());
    let mut legacy = ServerConfigV33 { version: "33".into(), ..Default::default() };
    let target = legacy.notify.my_sql.entry("events".into()).or_default();
    target.enable = true;
    target.format = "access".into();
    target.table = "events".into();
    objects.insert(
        &format!("{SYS_CONFIG_PREFIX}/{SYS_CONFIG_FILE}"),
        serde_json::to_vec(&legacy).unwrap(),
        std::time::UNIX_EPOCH,
    );
    let boot = ObjectBoot {
        app,
        warnings: BootWarnings::default(),
        env_bootstrap: RefCell::new(None),
        object: RefCell::new(Some(objects)),
        config_error: RefCell::new(None),
    };
    let Err(failure) = boot.load_configuration().await else {
        panic!("an invalid legacy notification must stop startup, carried error: {:?}", boot.config_error.borrow());
    };
    let BootError::Fatal { message, source } = failure else { panic!("expected fatal configuration error: {failure:?}") };
    assert_eq!(message, "Unable to initialize the server");
    assert!(format!("{source:#}").contains("Unable to initialize config system"));
    let target = s3lite_errkit::find::<_, LegacyDatabaseTargetError>(&source).expect("legacy error in the fatal cause chain");
    assert_eq!((target.subsystem.as_str(), target.target.as_str(), target.connection_key.as_str()), ("notify_mysql", "events", "dsn_string"));
    assert!(!target.invalid);
}

fn bootstrap_app() -> App {
    let app = fresh_app();
    *app.cells.rt.srv_addr.write() = "127.0.0.1:9000".into();
    *app.cells.rt.srv_host.write() = "127.0.0.1".into();
    *app.cells.rt.srv_port.write() = "9000".into();
    init_help(app.host_ports());
    *app.cells.cfg.server_config.write() = Some(new_server_config());
    *app.iam.active_cred.write() = auth::default_credentials();
    wire(app, Ctx::background());
    app
}

fn photos_bootstrap() -> BootstrapSpec {
    spec_from_env(&|name| (name == "S3LITE_DEFAULT_BUCKETS").then(|| "photos".into()), "s3literoot").unwrap().unwrap()
}

#[tokio::test]
async fn bootstrap_keeps_an_existing_bucket_and_releases_the_held_services() {
    let _environment = Environment::lock();
    let app = bootstrap_app();
    let objects = Arc::new(BootObjects::default());
    objects.existing_bucket("photos");
    let layer: Obj = objects.clone();
    app.life.freeze_services();

    tokio::time::timeout(Duration::from_secs(3), init_iam(app, &layer, Some(photos_bootstrap()))).await.unwrap();
    assert!(app.iam.iam_sys.as_ref().unwrap().initialized());
    assert_eq!(app.life.service_freeze_cnt.load(Ordering::SeqCst), 0);
    assert_eq!(objects.bucket_requests(), ["photos"]);
}

#[tokio::test]
async fn bootstrap_rejects_default_buckets_when_federation_is_configured() {
    let environment = Environment::lock();
    let exits = RecordedExits::install(&environment);
    let app = bootstrap_app();
    *app.cells.cfg.dns_config.write() = Some(
        s3lite_api::internal::config::dns::new_operator_dns("https://dns.example/buckets", Vec::new()).unwrap(),
    );
    let objects = Arc::new(BootObjects::default());
    let layer: Obj = objects.clone();
    app.life.freeze_services();

    tokio::time::timeout(Duration::from_secs(3), init_iam(app, &layer, Some(photos_bootstrap()))).await.unwrap();
    assert_eq!(exits.codes(), [1]);
    assert!(objects.bucket_requests().is_empty());
}

#[tokio::test]
async fn iam_initializes_when_no_first_start_settings_were_requested() {
    let _environment = Environment::lock();
    let app = bootstrap_app();
    let objects = Arc::new(BootObjects::default());
    let layer: Obj = objects.clone();
    tokio::time::timeout(Duration::from_secs(3), init_iam(app, &layer, None)).await.unwrap();
    assert!(app.iam.iam_sys.as_ref().unwrap().initialized());
    assert!(objects.bucket_requests().is_empty());
}

#[tokio::test]
async fn the_object_stages_start_services_and_announce_readiness() {
    const CHILD: &str = "S3LITE_APP_UNIT_TEST_STOP_BACKGROUND";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "cmd::boot::config_init::object_init_tests::the_object_stages_start_services_and_announce_readiness", "--nocapture"])
            .env(CHILD, "1")
            .output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success() && stdout.contains("1 passed"), "{stdout}\n{}", String::from_utf8_lossy(&output.stderr));
        return;
    }

    let mut environment = Environment::lock();
    let directory = crate::testkit::TempDir::new("boot-ready");
    let socket_path = directory.join("notify.sock");
    let socket = std::os::unix::net::UnixDatagram::bind(&socket_path).unwrap();
    socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    environment.set("NOTIFY_SOCKET", &socket_path);
    let app = bootstrap_app();
    let drives: Vec<String> = (1..=4).map(|number| directory.join(&format!("drive{number}"))).collect();
    let layout = s3lite_types::reloc::layout::PoolDisksLayout { cmdline: drives.join(" "), layout: vec![drives] };
    let pools = create_server_endpoints("127.0.0.1:9000", &[layout], false, &s3lite_types::cmd::EndpointCtx::default()).unwrap().0;
    app.cells.rt.is_cicd.store(true, Ordering::SeqCst);
    app.cells.rt.is_erasure.store(true, Ordering::SeqCst);
    *app.cells.rt.nodes.write() = pools.get_nodes();
    *app.cells.rt.endpoints.write() = pools;
    *app.cells.rt.local_node_name.write() = "127.0.0.1:9000".into();
    let boot = ObjectBoot {
        app,
        warnings: BootWarnings::default(),
        env_bootstrap: RefCell::new(None),
        object: RefCell::new(None),
        config_error: RefCell::new(None),
    };

    boot.create_object_layer().await.unwrap();
    let local_layer = boot.object();
    assert!(Arc::ptr_eq(&app.infra.object_layer().unwrap(), &local_layer));
    assert!(!app.cells.rt.node_names_hex.read().is_empty());

    let objects = Arc::new(BootObjects::default());
    configured_site(&objects);
    *boot.object.borrow_mut() = Some(objects.clone());
    app.infra.objects.svc_set(Some(objects));
    boot.load_configuration().await.unwrap();
    *app.cells.cfg.dns_config.write() = Some(
        s3lite_api::internal::config::dns::new_operator_dns("https://dns.example/buckets", Vec::new()).unwrap(),
    );
    boot.start_background_services().await.unwrap();
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let events = app.tele.bootstrap_tracer.events();
            let complete = |stage| events.iter().any(|event| event.message.contains(stage));
            if complete("newBatchJobPool") && complete("globalTierConfigMgr.Init") && complete("globalIAMSys.Init") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }).await.unwrap();
    boot.start_metrics().await.unwrap();
    let mut bytes = [0; 64];
    let count = socket.recv(&mut bytes).unwrap();
    assert_eq!(&bytes[..count], b"READY=1\n");
    *app.cells.cfg.dns_config.write() = None;
    init_bucket_services(app, &boot.object(), &[]).await;
    local_layer.shutdown(&Ctx::background()).await.unwrap();
    GLOBAL_CONTEXT.cancel();
    tokio::time::timeout(Duration::from_secs(3), async {
        while !app.tele.bootstrap_tracer.events().iter().any(|event| event.message.contains("startResourceMetricsCollection")) {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }).await.unwrap();
}
