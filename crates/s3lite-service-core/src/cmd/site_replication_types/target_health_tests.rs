use super::site_topology_tests::SiteTopology;
use super::*;
use crate::admin_types;
use crate::cmd::*;
use crate::internal::bucket::replication;
use crate::prelude::*;
use s3lite_ctx::Ctx;

#[derive(Default)]
pub(in crate::cmd) struct TargetHealth {
    offline: parking_lot::Mutex<Vec<url::Url>>,
    metrics: HashMap<String, EpHealth>,
    validation_error: Option<APIError>,
}
s3lite_host_ports::impl_hub_any!(TargetHealth);

impl TargetHealth {
    pub(super) fn reporting(metrics: HashMap<String, EpHealth>) -> Self {
        Self {
            metrics,
            ..Default::default()
        }
    }
}

impl RemoteTargetHealth for TargetHealth {
    fn is_offline(&self, endpoint: &url::Url) -> bool {
        self.offline.lock().contains(endpoint)
    }

    fn mark_offline(&self, endpoint: &url::Url) {
        self.offline.lock().push(endpoint.clone());
    }

    fn health_stats(&self) -> HashMap<String, EpHealth> {
        self.metrics.clone()
    }
}

impl RemoteTargetCatalog for TargetHealth {
    fn list_targets(&self, _: &Ctx, _: &str, _: &str) -> Vec<admin_types::BucketTarget> {
        unreachable!()
    }
    fn list_bucket_targets(&self, _: &Ctx, _: &str) -> Result<admin_types::BucketTargets> {
        unreachable!()
    }
    fn get_remote_bucket_target_by_arn(&self, _: &Ctx, _: &str, _: &str) -> admin_types::BucketTarget {
        unreachable!()
    }
    fn get_remote_target_client(&self, _: &str, _: &str) -> Option<Arc<TargetClient>> {
        unreachable!()
    }
    fn get_remote_arn(&self, _: &str, _: Option<&admin_types::BucketTarget>, _: &str) -> (String, bool) {
        unreachable!()
    }
}

#[async_trait::async_trait]
impl RemoteTargetAdministration for TargetHealth {
    async fn set_target(&self, _: &Ctx, _: &str, _: &admin_types::BucketTarget, _: bool) -> Result<()> {
        unreachable!()
    }
    async fn remove_target(&self, _: &Ctx, _: &str, _: &str) -> Result<()> {
        unreachable!()
    }
    fn update_all_targets(&self, _: &str, _: Option<&admin_types::BucketTargets>) {
        unreachable!()
    }
    fn set(&self, _: &str, _: &BucketMetadata) {
        unreachable!()
    }
    fn delete(&self, _: &str) {
        unreachable!()
    }
}

impl SitePeerTargetArns for TargetHealth {
    fn get_remote_arn_for_peer(&self, _: &str, _: &admin_types::PeerInfo) -> String {
        unreachable!()
    }
}

#[async_trait::async_trait]
impl RemoteTargetValidation for TargetHealth {
    async fn validate_replication_destination(
        &self,
        _: &Ctx,
        bucket: &str,
        config: &replication::Config,
        options: Option<&ValidateReplicationDestinationOptions>,
    ) -> (bool, APIError) {
        assert_eq!(bucket, "records");
        assert_eq!(config.rules[0].id, "archive-reports");
        assert!(options.unwrap().check_remote_bucket);
        (false, self.validation_error.clone().expect("the destination probe result"))
    }
}

#[tokio::test]
async fn replication_destination_validation_uses_the_configured_catalog_and_reports_a_missing_destination() {
    let app = Box::leak(Box::new(AppState::new()));
    let expected = get_api_error(ERR_NO_SUCH_BUCKET);
    app.repl.bucket_target_sys.svc_set(Some(Arc::new(TargetHealth {
        validation_error: Some(expected.clone()),
        ..Default::default()
    })));
    let xml = b"<ReplicationConfiguration><Rule><ID>archive-reports</ID><Status>Enabled</Status><Priority>1</Priority><Destination><Bucket>arn:aws:s3:::archive</Bucket></Destination></Rule></ReplicationConfiguration>";
    let config = replication::parse_config(&mut xml.as_slice()).unwrap();
    let options = ValidateReplicationDestinationOptions { check_remote_bucket: true, ..Default::default() };
    let (local, actual) = validate_replication_destination(app, &Ctx::background(), "records", &config, Some(&options)).await;
    assert!(!local);
    assert_eq!((actual.code, actual.http_status_code), (expected.code, expected.http_status_code));
}

impl RemoteTargetLocks for TargetHealth {
    fn r_lock(&self) -> parking_lot::RwLockReadGuard<'_, ()> {
        unreachable!()
    }
    fn lock_exclusive(&self) -> parking_lot::RwLockWriteGuard<'_, ()> {
        unreachable!()
    }
}

#[tokio::test]
async fn a_refused_site_connection_marks_its_target_once_and_future_dials_report_it_offline() {
    let app = Box::leak(Box::new(AppState::new()));
    let endpoint = "https://west.example.test:9000";
    let east = admin_types::PeerInfo {
        name: "east".into(),
        deployment_id: "east".into(),
        ..Default::default()
    };
    let west = admin_types::PeerInfo {
        name: "west".into(),
        deployment_id: "west".into(),
        endpoint: endpoint.into(),
        ..Default::default()
    };
    let state = SrState {
        name: "east".into(),
        peers: HashMap::from([("east".into(), east.clone()), ("west".into(), west.clone())]),
        ..Default::default()
    };
    *app.repl.site_replication_sys.write() = Some(Arc::new(SiteTopology {
        deployment_id: "east".into(),
        info: admin_types::SiteReplicationInfo {
            enabled: true,
            sites: vec![east, west],
            ..Default::default()
        },
    }));
    let health = Arc::new(TargetHealth::default());
    *app.repl.bucket_target_sys.write() = Some(health.clone());
    let deps = SrDeps::of(app);
    let dial = || get_site_client(deps, endpoint, "replication-account", "replication-test-credential");
    assert_eq!(dial().unwrap().endpoint(), endpoint);

    for _ in 0..2 {
        let run: PeerActionFn<'_> = Box::new(|id, _| {
            assert_eq!(id, "west");
            Box::pin(async {
                Err(std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "connection refused").into())
            })
        });
        let error = state.conc_do(&app.repl, None, run, "reload").await.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("site west (west): failed(connection refused)")
        );
    }

    assert_eq!(*health.offline.lock(), [url::Url::parse(endpoint).unwrap()]);
    let offline = dial().err().unwrap();
    assert!(s3lite_errkit::find::<_, RemoteTargetConnectionErr>(&offline).is_some());
    assert!(offline.to_string().contains(endpoint));
}
