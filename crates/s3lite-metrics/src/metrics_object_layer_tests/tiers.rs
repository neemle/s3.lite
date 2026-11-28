use super::app_with_storage;
use crate::{
    DataUsageInfoTiers, MetricsGroupOpts, TierConfigEditing, TierConfigReloading, TierLookup, get_cluster_tier_metrics,
};
use anyhow::Result;
use s3lite_admin_types::{TierConfig, TierCreds};
use s3lite_ctx::Ctx;
use s3lite_ports::ports::{object::ObjectLayer, tier::WarmBackend};
use s3lite_time::Timestamp;
use std::sync::Arc;

const TIER_SCAN: &[u8] = br#"{
    "lastUpdate": "2026-11-01T00:00:00Z",
    "tierStats": {"ts": {
        "INTERNAL": {"ts": 256, "no": 1, "nv": 1},
        "COLD-EAST": {"ts": 4096, "no": 3, "nv": 5},
        "COLD-WEST": {"ts": 1024, "no": 1, "nv": 2}
    }}
}"#;

struct TierCatalog(&'static [&'static str]);

s3lite_service_core::impl_hub_any!(TierCatalog);

#[async_trait::async_trait]
impl TierLookup for TierCatalog {
    fn empty(&self) -> bool {
        self.0.is_empty()
    }

    fn tier_type(&self, name: &str) -> String {
        if self.0.contains(&name) { "s3" } else { "internal" }.into()
    }

    fn list_tiers(&self) -> Vec<TierConfig> {
        panic!("usage reads the names already captured by the scanner")
    }

    fn is_tier_valid(&self, name: &str) -> bool {
        self.0.contains(&name)
    }

    async fn get_driver(&self, _: &Ctx, _: &str) -> Result<Arc<dyn WarmBackend>> {
        panic!("usage metrics do not connect to tiers")
    }
}

#[async_trait::async_trait]
impl TierConfigEditing for TierCatalog {
    async fn add_entry(&self, _: &Ctx, _: TierConfig, _: bool) -> Result<()> {
        panic!("metrics must not edit the tier catalog")
    }

    async fn edit(&self, _: &Ctx, _: &str, _: TierCreds) -> Result<()> {
        panic!("metrics must not edit the tier catalog")
    }

    async fn remove_entries(&self, _: &Ctx, _: &str, _: bool) -> Result<()> {
        panic!("metrics must not edit the tier catalog")
    }

    async fn verify(&self, _: &Ctx, _: &str) -> Result<()> {
        panic!("metrics must not contact a tier")
    }

    async fn save(&self, _: &Ctx, _: &dyn ObjectLayer) -> Result<()> {
        panic!("metrics must not persist the tier catalog")
    }
}

#[async_trait::async_trait]
impl TierConfigReloading for TierCatalog {
    async fn reload(&self, _: &Ctx, _: &dyn ObjectLayer) -> Result<()> {
        panic!("metrics only read the loaded catalog")
    }

    fn refreshed_at(&self) -> Timestamp {
        panic!("metrics use the scanner timestamp")
    }

    async fn initialize(self: Arc<Self>, _: &Ctx, _: Arc<dyn ObjectLayer>) -> Result<()> {
        panic!("metrics only read the loaded catalog")
    }
}

fn app_with_configured_tiers() -> &'static crate::AppState {
    let app = app_with_storage(Some(TIER_SCAN));
    app.tiers
        .tier_config_mgr
        .svc_set(Some(Arc::new(TierCatalog(&["COLD-WEST", "COLD-EAST"]))));
    app
}

#[tokio::test]
async fn tier_stats_list_the_internal_tier_first_then_order_remote_tiers_by_name() {
    let app = app_with_configured_tiers();
    let data_usage =
        crate::load_data_usage_from_backend(&Ctx::background().to_token(), app.infra.object_layer().unwrap())
            .await
            .unwrap();
    let stats = data_usage.tier_stats(&app.tiers);
    let names: Vec<_> = stats.iter().map(|info| info.name.as_str()).collect();
    assert_eq!(names, ["INTERNAL", "COLD-EAST", "COLD-WEST"]);
    assert_eq!(stats[1].type_, "s3");
    assert_eq!(stats[1].stats.total_size, 4096);
}

#[tokio::test]
async fn transitioned_objects_are_labelled_with_the_tier_and_counted_by_bytes_objects_and_versions() {
    let app = app_with_configured_tiers();
    let report = get_cluster_tier_metrics(app, MetricsGroupOpts::default())
        .get_value()
        .await;
    assert_eq!(report.len(), 9);
    for (name, value) in [
        ("transitioned_bytes", 4096.0),
        ("transitioned_objects", 3.0),
        ("transitioned_versions", 5.0),
    ] {
        assert_eq!(
            report
                .iter()
                .find(|metric| metric.description.name == name && metric.variable_labels["tier"] == "COLD-EAST")
                .unwrap()
                .value,
            value
        );
    }
}

#[tokio::test]
async fn the_cluster_leaves_out_tier_metrics_without_a_catalog_or_a_readable_scan() {
    let app = app_with_storage(Some(TIER_SCAN));
    app.tiers.tier_config_mgr.svc_set(Some(Arc::new(TierCatalog(&[]))));
    assert!(
        get_cluster_tier_metrics(app, MetricsGroupOpts::default())
            .get_value()
            .await
            .is_empty()
    );
    let ctx = Ctx::background();
    let data_usage = crate::load_data_usage_from_backend(&ctx.to_token(), app.infra.object_layer().unwrap())
        .await
        .unwrap();
    assert!(data_usage.tier_stats(&app.tiers).is_empty());

    for scan in [None, Some(b"{truncated".as_slice())] {
        let app = app_with_storage(scan);
        app.tiers
            .tier_config_mgr
            .svc_set(Some(Arc::new(TierCatalog(&["COLD-EAST"]))));
        assert!(
            get_cluster_tier_metrics(app, MetricsGroupOpts::default())
                .get_value()
                .await
                .is_empty()
        );
    }

    let empty_scan = s3lite_types::cmd::DataUsageInfo::default();
    assert!(empty_scan.tier_stats(&app.tiers).is_empty());
    assert!(empty_scan.tier_metrics().is_empty());
}
