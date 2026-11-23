//! The helpers behind the bucket handlers of the admin API: the overlay of a target update, the absent configs of an export, the
//! names of the config files, the encoder of the replication streams.
use crate::admin_types;
use crate::cmd::rest_kit::Frame;
use anyhow::anyhow;
use crate::cmd::admin_bucket_handlers::{
    ExportedConfig, ImportMetadataFields, ImportedConfig, REPLICATED_IMPORTS,
    apply_imported_bucket_metadata, apply_target_update, json_lines, or_absent,
};
use s3lite_config::internal::config;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_services::cmd::{BUCKET_REPLICATION_CONFIG, BucketMetadata, REPLICATED_BUCKET_CONFIGS, target};
use s3lite_types::cmd::EndpointsListExt;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;

fn update() -> admin_types::BucketTarget {
    admin_types::BucketTarget { endpoint: "remote:9000".into(), target_bucket: "dst".into(), secure: true, path: "auto".into(), bandwidth_limit: 7, replication_sync: true, disable_proxy: true, ..Default::default() }
}

fn stored() -> admin_types::BucketTarget {
    admin_types::BucketTarget { endpoint: "old:9000".into(), target_bucket: "old".into(), path: "off".into(), arn: "arn:1".into(), ..Default::default() }
}

#[test]
fn an_update_overlays_only_the_operation_it_names() {
    let cases: [(admin_types::TargetUpdateType, fn(&admin_types::BucketTarget) -> bool); 5] = [
        (admin_types::SYNC_UPDATE_TYPE, |target| target.replication_sync && target.endpoint == "old:9000" && target.path == "off"),
        (admin_types::PROXY_UPDATE_TYPE, |target| target.disable_proxy && !target.replication_sync),
        (admin_types::PATH_UPDATE_TYPE, |target| target.path == "auto" && target.endpoint == "old:9000"),
        (admin_types::BANDWIDTH_LIMIT_UPDATE_TYPE, |target| target.bandwidth_limit == 7 && target.path == "off"),
        (admin_types::CREDENTIALS_UPDATE_TYPE, |target| target.endpoint == "remote:9000" && target.target_bucket == "dst" && target.secure && target.path == "off"),
    ];
    for (operation, expected) in cases {
        let mut target = stored();
        apply_target_update(&mut target, &update(), operation, false);
        assert!(expected(&target), "{operation}: {} {} {}", target.endpoint, target.path, target.bandwidth_limit);
        assert_eq!(target.arn, "arn:1", "{operation}: the ARN stays");
    }
    let mut unchanged = stored();
    apply_target_update(&mut unchanged, &update(), admin_types::CONFIGURATION_UPDATE_TYPE, false);
    assert_eq!((unchanged.endpoint.as_str(), unchanged.path.as_str()), ("old:9000", "off"));
}

#[test]
fn the_credentials_of_a_site_replication_target_are_never_updated() {
    let mut target = stored();
    apply_target_update(&mut target, &update(), admin_types::CREDENTIALS_UPDATE_TYPE, true);
    assert_eq!((target.endpoint.as_str(), target.target_bucket.as_str(), target.secure), ("old:9000", "old", false));
    apply_target_update(&mut target, &update(), admin_types::SYNC_UPDATE_TYPE, true);
    assert!(target.replication_sync, "the other operations still apply");
}

#[test]
fn a_missing_config_is_absent_and_other_errors_stay() {
    let absent = |error: &anyhow::Error| error.to_string() == "gone";
    assert_eq!(or_absent(Ok(5), absent).unwrap(), Some(5));
    assert_eq!(or_absent::<i32>(Err(anyhow::anyhow!("gone")), absent).unwrap(), None);
    assert_eq!(or_absent::<i32>(Err(anyhow::anyhow!("disk")), absent).unwrap_err().to_string(), "disk");
}

#[test]
fn the_config_files_are_named_once_for_the_export_and_the_import() {
    let exported: Vec<&str> = ExportedConfig::ALL.iter().map(|config| config.file()).collect();
    assert_eq!(exported.len(), 11);
    let distinct: std::collections::HashSet<&&str> = exported.iter().collect();
    assert_eq!(distinct.len(), 11, "{exported:?}");
    for config in ImportedConfig::ALL {
        assert!(exported.contains(&config.file()), "{} is exported", config.file());
        assert_eq!(ImportedConfig::from_file(config.file()), Some(config));
    }
    assert_eq!(ImportedConfig::from_file(BUCKET_REPLICATION_CONFIG), None, "the replication config and the targets are not imported");
    assert_eq!(ImportedConfig::from_file("other.json"), None);
    let replicated: Vec<&str> = REPLICATED_IMPORTS.iter().map(|config| config.file()).collect();
    assert_eq!(replicated, REPLICATED_BUCKET_CONFIGS.to_vec(), "the import orders the replicated configs as the replication does");
}

#[test]
fn the_streams_write_lines_and_a_space_when_idle() {
    let line = json_lines(Frame::Item(serde_json::json!({"bucket": "photos"}))).unwrap();
    assert_eq!(line.as_ref(), b"{\"bucket\":\"photos\"}\n");
    assert_eq!(json_lines::<u8>(Frame::Idle).unwrap().as_ref(), b" ");
}

#[test]
fn the_imported_configs_are_copied_with_their_own_times() {
    let mut imported = BucketMetadata::default();
    imported.quota_config_json = b"{}".to_vec();
    imported.quota_config_updated_at = s3lite_time::Timestamp::now();
    imported.cors_config_xml = b"<cors/>".to_vec();
    imported.policy_config_json = b"left alone".to_vec();
    let mut stored = BucketMetadata::default();
    stored.created = s3lite_time::Timestamp::now();
    let mut fields = ImportMetadataFields::default();
    assert!(fields.is_empty());
    fields.add(ImportedConfig::Quota);
    fields.add(ImportedConfig::Cors);
    apply_imported_bucket_metadata(&mut stored, &mut imported, &fields);
    assert_eq!((stored.quota_config_json.as_slice(), stored.quota_config_updated_at), (&b"{}"[..], imported.quota_config_updated_at));
    assert_eq!(stored.cors_config_xml, b"<cors/>");
    assert!(stored.cors_config_updated_at > stored.created, "a CORS document is stamped after the creation of the bucket");
    assert!(stored.policy_config_json.is_empty(), "a config the import did not set is not copied");
}
