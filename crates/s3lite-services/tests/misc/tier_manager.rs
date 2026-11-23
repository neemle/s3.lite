//! The tier configuration manager: add, edit, remove and verify tiers against a remote S3, and the persisted tier-config.bin.
use crate::tier_bed::{admin_code, TierBed, TIER_BUCKET};
use s3lite_services::admin_types::{self, TierConfig, TierCreds};
use s3lite_ports::cmd::ObjectOptions;
use s3lite_crypto::internal::kms;
use s3lite_erasure::env::EngineHost;
use s3lite_iam::{AuthPorts, IamStoreSlots};
use s3lite_metacache::host::MetacacheHost;
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::cmd::warm_backend::err_is_tier_perm_error;
use s3lite_ports::hubs::iam::IamLifecycle;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{BucketMetadataRegistry, BucketMetadataStore, BucketQuotaQueries, ObjectIO, tier};
use s3lite_service_core::cmd::hub_ports::{
    KmsAccess, SiteReplicationStartup, TierConfigEditing, TierConfigReloading, TierLookup,
};
use s3lite_tier::{RefreshSchedule, new_tier_config_mgr};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;

fn remote_paths(bed: &TierBed, method: &str) -> Vec<String> {
    bed.remote.requests().into_iter().filter(|request| request.method == method).map(|request| request.path).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_added_tier_is_probed_on_the_remote_and_listed() {
    let bed = TierBed::start("tiers-add").await;
    assert!(bed.manager().empty());
    bed.add_s3_tier("COLD").await;
    let listed = bed.manager().list_tiers();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "COLD");
    assert_eq!(listed[0].s3.as_ref().unwrap().secret_key, "REDACTED", "the listing never carries a secret");
    assert_eq!(bed.manager().tier_type("COLD"), "s3");
    assert_eq!(bed.manager().tier_type("OTHER"), "internal");
    assert!(!bed.manager().empty());
    assert_eq!(remote_paths(&bed, "PUT"), vec![format!("/{TIER_BUCKET}/tier/probeobject")]);
    assert_eq!(remote_paths(&bed, "DELETE"), vec![format!("/{TIER_BUCKET}/tier/probeobject")], "the probe object is removed again");
    assert!(bed.remote.keys(TIER_BUCKET).iter().all(|key| key != "tier/probeobject") || bed.remote.latest(TIER_BUCKET, "tier/probeobject").is_some_and(|version| version.delete_marker));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tier_name_is_upper_case_and_unique() {
    let bed = TierBed::start("tiers-names").await;
    let lower = bed.manager().add_entry(&bed.ctx(), bed.s3_tier("cold"), false).await.unwrap_err();
    assert_eq!(admin_code(&lower), "XMinioAdminTierNameNotUpperCase");
    bed.add_s3_tier("COLD").await;
    let again = bed.manager().add_entry(&bed.ctx(), bed.s3_tier("COLD"), false).await.unwrap_err();
    assert_eq!(admin_code(&again), "XMinioAdminTierAlreadyExists");
    assert_eq!(bed.manager().list_tiers().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_remote_that_holds_objects_is_refused_unless_forced() {
    let bed = TierBed::start("tiers-in-use").await;
    bed.remote.put(TIER_BUCKET, "tier/somebody-elses", crate::memory_s3::ObjectSpec::new(b"data"));
    let refused = bed.manager().add_entry(&bed.ctx(), bed.s3_tier("COLD"), false).await.unwrap_err();
    assert_eq!(admin_code(&refused), "XMinioAdminTierBackendInUse");
    assert!(bed.manager().empty());
    bed.manager().add_entry(&bed.ctx(), bed.s3_tier("COLD"), true).await.unwrap();
    assert_eq!(bed.manager().list_tiers().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tier_that_cannot_be_reached_or_written_is_refused() {
    let bed = TierBed::start("tiers-probe").await;
    let mut missing_bucket = bed.s3_tier("COLD");
    missing_bucket.s3.as_mut().unwrap().bucket = "no-such-bucket".to_string();
    let error = bed.manager().add_entry(&bed.ctx(), missing_bucket, true).await.unwrap_err();
    assert!(err_is_tier_perm_error(&error), "{error:#}");
    let mut unreachable = bed.s3_tier("COLD");
    unreachable.s3.as_mut().unwrap().endpoint = "http://127.0.0.1:1".to_string();
    assert!(bed.manager().add_entry(&bed.ctx(), unreachable, true).await.is_err());
    assert!(bed.manager().empty(), "a refused tier is not kept");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tier_with_an_unusable_configuration_is_invalid() {
    let bed = TierBed::start("tiers-invalid").await;
    let mut cases: Vec<(&str, TierConfig)> = Vec::new();
    let mut with = |label: &'static str, change: &dyn Fn(&mut admin_types::TierS3)| {
        let mut tier = bed.s3_tier("COLD");
        change(tier.s3.as_mut().unwrap());
        cases.push((label, tier));
    };
    with("endpoint is not a URL", &|s3| s3.endpoint = "::not a url".to_string());
    with("role file without role ARN", &|s3| s3.aws_role_web_identity_token_file = "/token".to_string());
    with("access key without secret", &|s3| s3.secret_key.clear());
    with("role with static keys", &|s3| s3.aws_role = true);
    with("no bucket", &|s3| s3.bucket.clear());
    with("no credentials", &|s3| {
        s3.access_key.clear();
        s3.secret_key.clear();
    });
    for (label, tier) in cases {
        let error = bed.manager().add_entry(&bed.ctx(), tier, true).await.unwrap_err();
        assert_eq!(admin_code(&error), "XMinioAdminTierInvalidConfig", "{label}: {error:#}");
    }
    assert!(bed.manager().empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tier_of_a_missing_or_unknown_backend_is_invalid() {
    let bed = TierBed::start("tiers-sections").await;
    let mut without_section = bed.s3_tier("COLD");
    without_section.s3 = None;
    let error = bed.manager().add_entry(&bed.ctx(), without_section, true).await.unwrap_err();
    assert!(!error.to_string().is_empty());
    assert!(bed.manager().empty());
    let unsupported = TierConfig { version: admin_types::TIER_CONFIG_VER.to_string(), name: "COLD".to_string(), ..Default::default() };
    let error = bed.manager().add_entry(&bed.ctx(), unsupported, true).await.unwrap_err();
    assert!(!error.to_string().is_empty());
    assert!(bed.manager().empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_tier_needs_an_empty_remote_unless_forced() {
    let bed = TierBed::start("tiers-remove").await;
    bed.add_s3_tier("COLD").await;
    bed.remote.put(TIER_BUCKET, "tier/moved-object", crate::memory_s3::ObjectSpec::new(b"data"));
    let refused = bed.manager().remove_entries(&bed.ctx(), "COLD", false).await.unwrap_err();
    assert_eq!(admin_code(&refused), "XMinioAdminTierBackendNotEmpty");
    assert_eq!(bed.manager().list_tiers().len(), 1);
    bed.manager().remove_entries(&bed.ctx(), "COLD", true).await.unwrap();
    assert!(bed.manager().empty());
    bed.manager().remove_entries(&bed.ctx(), "COLD", false).await.expect("a tier that does not exist is removed already");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_remote_lets_the_tier_go() {
    let bed = TierBed::start("tiers-remove-empty").await;
    bed.add_s3_tier("COLD").await;
    bed.manager().remove_entries(&bed.ctx(), "COLD", false).await.unwrap();
    assert!(bed.manager().empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn verifying_a_tier_runs_the_probe_again() {
    let bed = TierBed::start("tiers-verify").await;
    bed.add_s3_tier("COLD").await;
    let before = remote_paths(&bed, "PUT").len();
    bed.manager().verify(&bed.ctx(), "COLD").await.unwrap();
    assert_eq!(remote_paths(&bed, "PUT").len(), before + 1);
    let missing = bed.manager().verify(&bed.ctx(), "NOPE").await.unwrap_err();
    assert_eq!(admin_code(&missing), "XMinioAdminTierNotFound");
}

fn s3_credentials(access_key: &str, secret_key: &str) -> TierCreds {
    TierCreds { access_key: access_key.to_string(), secret_key: secret_key.to_string(), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn editing_a_tier_signs_the_next_calls_with_the_new_keys() {
    let bed = TierBed::start("tiers-edit").await;
    bed.add_s3_tier("COLD").await;
    bed.manager().edit(&bed.ctx(), "COLD", s3_credentials("rotated-access", "rotated-secret")).await.unwrap();
    let last = bed.remote.requests().into_iter().rev().find(|request| request.method == "PUT").unwrap();
    assert!(last.header("authorization").unwrap().contains("Credential=rotated-access/"), "{:?}", last.header("authorization"));
    let missing = bed.manager().edit(&bed.ctx(), "NOPE", s3_credentials("a", "b")).await.unwrap_err();
    assert_eq!(admin_code(&missing), "XMinioAdminTierNotFound");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_credential_change_the_remote_does_not_accept_is_not_kept() {
    let bed = TierBed::start("tiers-edit-role").await;
    bed.add_s3_tier("COLD").await;
    let token_file = TierCreds {
        aws_role_web_identity_token_file: "/no/such/token".to_string(),
        aws_role_arn: "arn:aws:iam::1:role/tier".to_string(),
        ..Default::default()
    };
    assert!(bed.manager().edit(&bed.ctx(), "COLD", token_file).await.is_err(), "the role cannot be assumed here");
    let role = TierCreds { aws_role: true, ..Default::default() };
    assert!(bed.manager().edit(&bed.ctx(), "COLD", role).await.is_err());
    bed.manager().verify(&bed.ctx(), "COLD").await.expect("the tier keeps working with its old credentials");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_tier_takes_both_keys_or_none() {
    let bed = TierBed::start("tiers-edit-srv").await;
    bed.manager().add_entry(&bed.ctx(), bed.srv_tier("WARM"), false).await.unwrap();
    assert_eq!(bed.manager().tier_type("WARM"), "minio");
    for incomplete in [s3_credentials("only-access", ""), s3_credentials("", "only-secret")] {
        let error = bed.manager().edit(&bed.ctx(), "WARM", incomplete).await.unwrap_err();
        assert_eq!(admin_code(&error), "XMinioAdminTierMissingCredentials");
    }
    bed.manager().edit(&bed.ctx(), "WARM", s3_credentials("new-access", "new-secret")).await.unwrap();
    let last = bed.remote.requests().into_iter().rev().find(|request| request.method == "PUT").unwrap();
    assert!(last.header("authorization").unwrap().contains("Credential=new-access/"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cloud_tier_without_new_credentials_is_refused() {
    let bed = TierBed::start("tiers-edit-gcs").await;
    let gcs = TierConfig {
        version: admin_types::TIER_CONFIG_VER.to_string(),
        type_: admin_types::GCS,
        name: "GCS".to_string(),
        gcs: Some(admin_types::TierGCS { name: "GCS".to_string(), bucket: "b".to_string(), ..Default::default() }),
        ..Default::default()
    };
    bed.manager().tiers.write().insert("GCS".to_string(), gcs);
    let error = bed.manager().edit(&bed.ctx(), "GCS", TierCreds::default()).await.unwrap_err();
    assert_eq!(admin_code(&error), "XMinioAdminTierMissingCredentials");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_credentials_of_a_cloud_tier_are_replaced_before_the_backend_is_built() {
    let bed = TierBed::start("tiers-edit-clouds").await;
    let azure = TierConfig {
        version: admin_types::TIER_CONFIG_VER.to_string(),
        type_: admin_types::AZURE,
        name: "AZ".to_string(),
        azure: Some(admin_types::TierAzure { name: "AZ".to_string(), account_name: "acct".to_string(), account_key: "a2V5".to_string(), bucket: "b".to_string(), endpoint: "http://127.0.0.1:1".to_string(), ..Default::default() }),
        ..Default::default()
    };
    bed.manager().tiers.write().insert("AZ".to_string(), azure);
    let service_principal = TierCreds {
        az_sp: admin_types::ServicePrincipalAuth { tenant_id: "tenant".to_string(), client_id: "client".to_string(), client_secret: "secret".to_string() },
        ..Default::default()
    };
    let error = bed.manager().edit(&bed.ctx(), "AZ", service_principal).await.unwrap_err();
    assert_eq!(admin_code(&error), "XMinioAdminTierInvalidConfig", "an account key and a service principal together are no configuration: {error:#}");
    let stored = bed.manager().tiers.read().get("AZ").cloned().unwrap();
    assert_eq!(stored.azure.unwrap().sp_auth.tenant_id, "", "a refused edit leaves the stored tier alone");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_configuration_survives_a_save_and_a_reload() {
    let bed = TierBed::start("tiers-save").await;
    bed.add_s3_tier("COLD").await;
    bed.manager().save(&bed.ctx(), &*bed.server.objects()).await.unwrap();
    bed.manager().remove_entries(&bed.ctx(), "COLD", true).await.unwrap();
    assert!(bed.manager().empty());
    let before = bed.manager().refreshed_at();
    bed.manager().reload(&bed.ctx(), &*bed.server.objects()).await.unwrap();
    assert_eq!(bed.manager().list_tiers().iter().map(|tier| tier.name.clone()).collect::<Vec<_>>(), vec!["COLD".to_string()]);
    assert!(bed.manager().refreshed_at() > before);
    bed.manager().verify(&bed.ctx(), "COLD").await.expect("the driver is built again from the stored configuration");
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_to_reload_still_counts_as_a_refresh() {
    let bed = TierBed::start("tiers-reload-empty").await;
    let before = bed.manager().refreshed_at();
    bed.manager().reload(&bed.ctx(), &*bed.server.objects()).await.unwrap();
    assert!(bed.manager().refreshed_at() >= before);
    assert!(bed.manager().empty());
}

async fn store_config_object(bed: &TierBed, bytes: &[u8]) {
    let objects = bed.server.objects();
    let bucket = objects.sys_dirs().meta().to_string();
    bed.server.put_object(&bucket, "config/tier-config.bin", bytes).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_configuration_object_is_reported_and_keeps_the_tiers() {
    let bed = TierBed::start("tiers-damaged").await;
    bed.add_s3_tier("COLD").await;
    let cases: [(&str, Vec<u8>, &str); 4] = [
        ("too short", vec![1, 0, 2], "no data"),
        ("unknown format", vec![9, 0, 2, 0, 0x81, 0xa5], "unknown format"),
        ("unknown version", vec![1, 0, 7, 0, 0x80], "unknown version"),
        ("broken body", vec![1, 0, 2, 0, 0x91, 0x01], ""),
    ];
    for (label, bytes, wanted) in cases {
        store_config_object(&bed, &bytes).await;
        let error = bed.manager().reload(&bed.ctx(), &*bed.server.objects()).await.unwrap_err();
        assert!(error.to_string().contains(wanted), "{label}: {error:#}");
        assert_eq!(bed.manager().list_tiers().len(), 1, "{label}: the tiers in memory are kept");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_one_configuration_object_loads() {
    let bed = TierBed::start("tiers-v1").await;
    bed.add_s3_tier("COLD").await;
    let mut bytes = bed.manager().bytes().unwrap();
    bytes[2..4].copy_from_slice(&1u16.to_le_bytes());
    store_config_object(&bed, &bytes).await;
    bed.manager().remove_entries(&bed.ctx(), "COLD", true).await.unwrap();
    bed.manager().reload(&bed.ctx(), &*bed.server.objects()).await.unwrap();
    assert_eq!(bed.manager().list_tiers().len(), 1);
}

fn install_kms(bed: &TierBed) {
    let key = [7u8; 32];
    let kms = s3lite_services::internal::kms::new_builtin("tier-test-key", &key).expect("kms");
    *bed.server.app.cells.cfg.kms.write() = Some(std::sync::Arc::from(kms));
}

#[tokio::test(flavor = "multi_thread")]
async fn with_a_kms_the_configuration_is_stored_encrypted_and_read_back() {
    let bed = TierBed::start("tiers-kms").await;
    install_kms(&bed);
    bed.add_s3_tier("COLD").await;
    bed.manager().save(&bed.ctx(), &*bed.server.objects()).await.unwrap();
    let stored = bed.server.objects().sys_dirs().meta().to_string();
    let info = bed.server.objects().get_object_info(&bed.ctx(), &stored, "config/tier-config.bin", ObjectOptions::default()).await.unwrap();
    assert!(info.user_defined.keys().any(|key| key.to_lowercase().contains("sealed")), "{:?}", info.user_defined);
    bed.manager().remove_entries(&bed.ctx(), "COLD", true).await.unwrap();
    bed.manager().reload(&bed.ctx(), &*bed.server.objects()).await.unwrap();
    assert_eq!(bed.manager().list_tiers().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_refresh_loop_reloads_until_it_is_stopped() {
    let bed = TierBed::start("tiers-refresh").await;
    bed.add_s3_tier("COLD").await;
    bed.manager().save(&bed.ctx(), &*bed.server.objects()).await.unwrap();
    bed.manager().remove_entries(&bed.ctx(), "COLD", true).await.unwrap();
    let ctx = bed.ctx();
    let objects = bed.server.objects();
    let schedule = RefreshSchedule { period: std::time::Duration::from_millis(50), jitter: std::time::Duration::from_millis(5) };
    let manager = bed.manager();
    let refresh = manager.refresh_tier_config(&ctx, &*objects, schedule);
    let stopper = async {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        assert_eq!(bed.manager().list_tiers().len(), 1, "the loop brought the tier back");
        store_config_object(&bed, b"broken").await;
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert_eq!(bed.manager().list_tiers().len(), 1, "a failed reload keeps the tiers");
        ctx.cancel();
    };
    tokio::time::timeout(std::time::Duration::from_secs(20), async { tokio::join!(refresh, stopper) }).await.expect("the loop ends when its context is cancelled");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_distributed_node_refreshes_its_tiers_in_the_background() {
    let bed = TierBed::start("tiers-initialize").await;
    bed.server.app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    let ctx = bed.ctx();
    let manager = std::sync::Arc::new(new_tier_config_mgr(&bed.server.app.repl, bed.server.app.host_ports()));
    manager.clone().initialize(&ctx, bed.server.objects()).await.unwrap();
    assert!(manager.empty());
    ctx.cancel();
}
