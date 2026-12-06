use super::*;
use ::http::{Request, Response};
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper, empty_body};
use s3lite_types::cmd::endpoint::{Endpoints, PoolEndpoints};
use std::sync::atomic::Ordering;

#[derive(Default)]
struct HealthProbes(parking_lot::Mutex<Vec<String>>);

#[async_trait::async_trait]
impl RoundTripper for HealthProbes {
    async fn round_trip_streaming(&self, request: Request<ReqBody>) -> Result<Response<ReqBody>> {
        assert_eq!(request.method(), ::http::Method::GET);
        assert_eq!(request.headers()[crate::internal::http::SRV_PEER_CALL.get()], "true");
        let host = request.uri().host().unwrap();
        self.0.lock().push(host.to_string());
        match host {
            "healthy.example.test" => Ok(Response::new(empty_body())),
            "offline.example.test" => Err(std::io::Error::from(std::io::ErrorKind::ConnectionRefused).into()),
            "unknown.example.test" => Err(anyhow!("health probe was interrupted")),
            _ => panic!("unexpected probe host {host}"),
        }
    }
}

fn endpoint(host: &str, path: &str, is_local: bool, pool_idx: i64) -> Endpoint {
    Endpoint {
        url: s3lite_urlkit::URL { scheme: "http".into(), host: host.into(), path: path.into(), ..Default::default() },
        is_local,
        pool_idx,
        ..Default::default()
    }
}

fn pool(endpoints: Vec<Endpoint>) -> PoolEndpoints {
    PoolEndpoints { endpoints: Endpoints(endpoints), ..Default::default() }
}

#[tokio::test]
async fn server_info_and_the_single_node_notification_service_report_local_storage() {
    use crate::cmd::memory_objects_tests::MemoryObjects;

    let app = AppState::new();
    let mut memory = MemoryObjects::new("records");
    memory.storage.disks.push(admin_types::Disk {
        endpoint: "/drives/a".into(), state: admin_types::ITEM_ONLINE.to_string(), ..Default::default()
    });
    let memory = Arc::new(memory);
    app.infra.objects.svc_set(Some(memory.clone()));
    let pools = EndpointServerPools(vec![pool(vec![endpoint("", "/drives/a", true, 0)])]);
    let report = get_local_server_property(&app, pools, None, true).await;
    assert_eq!(report.state, "online");
    assert_eq!(report.disks[0].endpoint, "/drives/a");
    let inventory = NoPeers.storage_info(&GLOBAL_CONTEXT, memory.as_ref(), true).await;
    assert_eq!(inventory.disks[0].endpoint, "/drives/a");
    assert_eq!(inventory.disks[0].state, "online");
}

#[test]
fn offline_disk_reports_filter_by_locality_or_the_requested_peer_address() {
    let pools = EndpointServerPools(vec![pool(vec![
        endpoint("east.example.test:9000", "/drives/a", true, 0),
        endpoint("west.example.test:9000", "/drives/a", false, 0),
        endpoint("north.example.test:9000", "/drives/a", false, 0),
    ])]);
    let local = get_offline_disks("", &pools);
    assert_eq!(local.len(), 1);
    assert!(local[0].endpoint.contains("east.example.test"));
    let peer = get_offline_disks("west.example.test:9000", &pools);
    assert_eq!(peer.len(), 1);
    assert!(peer[0].endpoint.contains("west.example.test"));
    assert_eq!(peer[0].state, "offline");
}

#[test]
fn diagnostics_also_mask_password_and_key_settings() {
    use s3lite_kernel::pkg::envname::{drop_override, override_var};

    let names = ["S3LITE_NOTIFY_MQTT_PASSWORD_monitoring", "S3LITE_DEFAULT_SECRET_KEY"];
    let _restore = scopeguard::guard(names, |names| names.into_iter().for_each(drop_override));
    for name in names {
        override_var(name, Some("placeholder"));
    }
    let values = server_env_vars();
    for name in names {
        assert_eq!(values[name], "*** EXISTS, REDACTED ***");
    }
}

#[tokio::test]
async fn server_info_reports_initializing_and_local_offline_disks_before_storage_is_ready() {
    let app = AppState::new();
    let pools = EndpointServerPools(vec![pool(vec![endpoint("", "/drives/a", true, 0)])]);
    *app.cells.rt.endpoints.write() = pools.clone();

    let properties = get_local_server_property(&app, pools, Some("public.example.test:9000"), false).await;

    assert_eq!(properties.state, "initializing");
    assert_eq!(properties.endpoint, "public.example.test:9000");
    assert_eq!(properties.network["public.example.test:9000"], "online");
    assert_eq!(properties.pool_numbers, [1]);
    assert_eq!(properties.pool_number, 1);
    assert_eq!(properties.disks.len(), 1);
    assert_eq!(properties.disks[0].endpoint, "/drives/a");
    assert_eq!(properties.disks[0].state, "offline");
}

#[tokio::test]
async fn distributed_server_info_uses_the_local_node_address_and_probes_a_remote_node_once() {
    let app = AppState::new();
    *app.cells.rt.local_node_name.write() = "local.example.test:9000".into();
    app.cells.rt.is_dist_erasure.store(true, Ordering::Relaxed);
    let probes = Arc::new(HealthProbes::default());
    *app.infra.internode_transport.write() = Some(probes.clone());
    let pools = EndpointServerPools(vec![
        pool(vec![
            endpoint("local.example.test:9000", "/drives/a", true, 0),
            endpoint("healthy.example.test:9000", "/drives/a", false, 0),
            endpoint("healthy.example.test:9000", "/drives/b", false, 0),
            endpoint("offline.example.test:9000", "/drives/a", false, 0),
        ]),
        pool(vec![
            endpoint("local.example.test:9000", "/drives/b", true, 1),
            endpoint("unknown.example.test:9000", "/drives/a", false, 1),
        ]),
    ]);

    let properties = get_local_server_property(&app, pools, None, false).await;

    assert_eq!(properties.endpoint, "local.example.test:9000");
    assert_eq!(properties.network["local.example.test:9000"], "online");
    assert_eq!(properties.network["healthy.example.test:9000"], "online");
    assert_eq!(properties.network["offline.example.test:9000"], "offline");
    assert!(!properties.network.contains_key("unknown.example.test:9000"));
    assert_eq!(properties.pool_numbers, [1, 2]);
    assert_eq!(properties.pool_number, i64::MAX);
    assert_eq!(*probes.0.lock(), ["healthy.example.test", "offline.example.test", "unknown.example.test"]);
}
