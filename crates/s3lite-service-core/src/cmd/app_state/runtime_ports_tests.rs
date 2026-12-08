use super::*;
use crate::cmd::get_api_endpoints;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::hubs::node::DeploymentRecorder;
use std::sync::atomic::Ordering;

#[test]
fn rebinding_the_remote_instance_transport_keeps_existing_callers_on_their_transport() {
    use crate::cmd::new_http_transport_with_timeout;
    use crate::internal::http::RoundTripper;
    use std::{sync::Arc, time::Duration};

    let app = AppState::new();
    let other = AppState::new();
    assert!(app.repl.instance_transport().is_none());
    let original: Arc<dyn RoundTripper> = Arc::new(new_http_transport_with_timeout(app.host_ports(), Duration::from_secs(2)));
    app.repl.set_instance_transport(original.clone());
    let in_flight = app.repl.instance_transport().unwrap();
    let updated: Arc<dyn RoundTripper> = Arc::new(new_http_transport_with_timeout(app.host_ports(), Duration::from_secs(5)));
    app.repl.set_instance_transport(updated.clone());
    assert!(Arc::ptr_eq(&in_flight, &original));
    assert!(Arc::ptr_eq(&app.repl.instance_transport().unwrap(), &updated));
    assert!(other.repl.instance_transport().is_none());
}

#[test]
fn runtime_ports_publish_boot_values_and_refuse_replacing_the_storage_namespace() {
    let app = AppState::default();
    let rt = &app.cells.rt;
    let host = app.host_ports();
    assert_eq!(host.node.sys_dirs(), SysDirs::standard());
    assert_eq!(host.node.meta_prefix(), MetaPrefix::S3lite);
    assert_eq!(host.node.deployment_id(), "");
    assert!(rt.nodes.read().is_empty());

    let legacy = SysDirs::new(".other.sys").unwrap();
    rt.set_sys_dirs(legacy.clone()).unwrap();
    rt.set_sys_dirs(legacy.clone()).unwrap();
    assert_eq!(rt.set_sys_dirs(SysDirs::standard()), Err(SysDirs::standard()));
    rt.set_meta_prefix(upstream()).unwrap();
    rt.set_meta_prefix(upstream()).unwrap();
    assert_eq!(rt.set_meta_prefix(MetaPrefix::S3lite), Err(MetaPrefix::S3lite));
    rt.record_deployment_id("deployment-west");

    assert_eq!(host.node.sys_dirs(), legacy);
    assert_eq!(host.node.meta_prefix(), upstream());
    assert_eq!(host.node.deployment_id(), "deployment-west");
}

#[test]
fn a_node_starts_with_drive_monitoring_and_no_batch_metrics_or_custom_heal_settings() {
    use crate::internal::config::heal;
    use std::time::Duration;

    let app = AppState::new();
    assert_eq!(*app.life.drive_monitoring, crate::pkg::env::get_value("_S3LITE_DRIVE_ACTIVE_MONITORING", "on") == "on");
    assert!(app.batch.batch_jobs_metrics.report("nightly-copy").jobs.is_empty());
    assert_eq!(app.batch.batch_config.read().replication_wait(), Duration::ZERO);
    assert_eq!(app.heal.new_disk_healing_timeout.timeout(), Duration::from_secs(30));
    assert_eq!(app.heal.heal_config.read().duplicate(), heal::Config::default().duplicate());
}

#[test]
fn a_listener_bound_to_all_interfaces_advertises_the_node_addresses_at_the_configured_port() {
    use crate::cmd::{LOCAL_IP4, LOCAL_IP6};

    let app = AppState::new();
    *app.cells.rt.srv_port.write() = "9443".into();
    app.cells.rt.is_tls.store(true, Ordering::SeqCst);
    let endpoints = get_api_endpoints(app.host_ports());
    let count = LOCAL_IP4.len() + LOCAL_IP6.len();
    assert_eq!(endpoints.len(), count);
    assert!(endpoints.iter().all(|endpoint| endpoint.starts_with("https://") && endpoint.ends_with(":9443")));
    for ip in LOCAL_IP6.iter() {
        assert!(endpoints.contains(&format!("https://[{ip}]:9443")));
    }
}

#[test]
fn listener_and_storage_ports_read_the_current_node_configuration() {
    let app = AppState::builder()
        .with(|app| {
            let rt = &app.cells.rt;
            *rt.srv_host.write() = "storage.example.test".into();
            *rt.srv_port.write() = "9443".into();
            *rt.srv_addr.write() = "storage.example.test:9443".into();
            *rt.srv_endpoint.write() = "https://storage.example.test:9443".into();
            *rt.local_node_name_hex.write() = "node-hex".into();
            rt.node_names_hex.write().insert("node-hex".into(), ());
            *rt.domain_names.write() = vec!["storage.example.test".into()];
            rt.is_tls.store(true, Ordering::SeqCst);
            rt.is_testing.store(true, Ordering::SeqCst);
            rt.is_cicd.store(true, Ordering::SeqCst);
            rt.version_unix.store(1_700_000_000, Ordering::SeqCst);
            rt.fso_sync.store(true, Ordering::SeqCst);
            rt.root_disk_threshold.store(1 << 30, Ordering::SeqCst);
            rt.server_ctxt.write().mem_limit = 1 << 30;
            app.cells.cfg.bucket_federation.store(true, Ordering::SeqCst);
            app.cells.cfg.auto_encryption.store(true, Ordering::SeqCst);
        })
        .build();
    let host = app.host_ports();
    assert_eq!(host.node.srv_host(), "storage.example.test");
    assert_eq!(host.node.srv_port(), "9443");
    assert_eq!(host.node.srv_addr(), "storage.example.test:9443");
    assert_eq!(host.node.srv_endpoint(), "https://storage.example.test:9443");
    assert_eq!(host.node.local_node_name_hex(), "node-hex");
    assert!(host.node.is_node_name_hex("node-hex"));
    assert!(!host.node.is_node_name_hex("other-node"));
    assert_eq!(host.node.domain_names(), ["storage.example.test"]);
    assert!(host.node.is_tls() && host.node.is_testing() && host.node.is_cicd());
    assert_eq!(host.tuning.version_unix(), 1_700_000_000);
    assert_eq!(host.tuning.root_disk_threshold(), 1 << 30);
    assert!(host.tuning.fso_sync());
    assert_eq!(host.options.server_ctxt().mem_limit, 1 << 30);
    assert!(host.etcd.bucket_federation() && host.etcd.auto_encryption());
    assert!(host.etcd.etcd_client().is_none());
    assert!(std::ptr::eq(
        host.etcd.server_config_lock(),
        &app.cells.cfg.server_config_mu
    ));
}

#[test]
fn advertised_endpoints_use_the_listener_address_until_an_endpoint_is_configured() {
    let app = AppState::new();
    let runtime = &app.cells.rt;
    *runtime.srv_host.write() = "2001:db8::4".into();
    *runtime.srv_port.write() = "9443".into();
    runtime.is_tls.store(true, Ordering::SeqCst);
    let host = app.host_ports();
    assert_eq!(get_api_endpoints(host), ["https://[2001:db8::4]:9443"]);

    *runtime.srv_endpoint.write() = "https://objects.example.test".into();
    assert_eq!(get_api_endpoints(host), ["https://objects.example.test"]);
}

#[test]
fn runtime_accessors_expose_the_configured_domain_addresses_and_endpoint_health_state() {
    let app = AppState::new();
    let runtime = &app.cells.rt;
    runtime.domain_i_ps.write().add_entry("192.0.2.66");
    let host = app.host_ports();
    assert!(host.options.domain_ips().includes("192.0.2.66"));
    assert!(std::ptr::eq(host.options.endpoint_errors(), &*runtime.print_endpoint_error_state));
    assert!(host.tls.public_certs().is_empty());
}

/// The prefix of the vendor name of an older server (any name that is not the default one).
fn upstream() -> MetaPrefix {
    MetaPrefix::upstream_of(&s3lite_kernel::domain::kernel::vendor::Vendor::new("older").expect("a vendor name"))
}
