use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_time::Timestamp;
use crate::golden_common::{TempDir, gunzip, read, untar};
use serde_json::Value;
use s3lite_ctx::Ctx;
use std::path::{Path, PathBuf};
use crate::read_format::{must_read, own_state, volume};
use crate::vol::Vol;

#[test]
fn legacy_layouts_written_by_old_releases() {
    let vol = volume("vol_legacy");
    check_legacy_format_migration(&vol);
    check_legacy_bucket_folding(&vol);
    check_legacy_object_lock_files(&vol);
    check_legacy_iam_files(&vol);
    check_legacy_encrypted_identity(&vol);
    check_legacy_server_config(&vol);
}

/// format.json in the V1 layout (built from the real V3 file of the volume) migrates to V2
/// (Go: formatErasureMigrateV1ToV2; Go's migration does not carry the deployment id over)
fn check_legacy_format_migration(vol: &Vol) {
    for drive in &vol.drives {
        let raw = read(&drive.join(".minio.sys").join("format.json"));
        let f3: Value = serde_json::from_slice(&raw).unwrap();
        let v1 = serde_json::json!({"version":"1","format":"xl","xl":{"version":"1","drive":f3["xl"]["this"],"jbod":f3["xl"]["sets"][0]}});
        let v1 = serde_json::to_vec(&v1).unwrap();
        assert_eq!(format_get_backend_erasure_version(&v1).unwrap(), "1");
        let v2 = format_erasure_migrate_v1_to_v2(&v1, "1").expect("V1 -> V2");
        let f: FormatErasureV2 = serde_json::from_slice(&v2).unwrap();
        assert_eq!(f.erasure.version, "2");
        assert_eq!(f.erasure.distribution_algo, "CRCMOD");
        assert_eq!(f.erasure.this, f3["xl"]["this"].as_str().unwrap());
        assert_eq!(f.erasure.sets.len(), 1);
        assert_eq!(serde_json::to_value(&f.erasure.sets[0]).unwrap(), f3["xl"]["sets"][0]);
    }
}

/// legacy per-file bucket configuration folds into BucketMetadata
fn check_legacy_bucket_folding(vol: &Vol) {
    let mut bm = BucketMetadata::default();
    bm.name = "legacy1".to_string();
    let mut configs = std::collections::HashMap::new();
    for f in ["policy.json", "lifecycle.xml", "notification.xml", "bucket-encryption.xml", "tagging.xml", "quota.json"] {
        configs.insert(f.to_string(), must_read(vol, &format!("buckets/legacy1/{f}")));
    }
    bm.apply_legacy_configs(&configs);
    assert!(String::from_utf8_lossy(&bm.policy_config_json).contains("legacy1/pub/*"));
    assert!(String::from_utf8_lossy(&bm.lifecycle_config_xml).contains("<ID>old</ID>"));
    assert!(String::from_utf8_lossy(&bm.encryption_config_xml).contains("AES256"));
    assert!(String::from_utf8_lossy(&bm.tagging_config_xml).contains("legacy"));
    assert!(String::from_utf8_lossy(&bm.quota_config_json).contains("1048576"));
}

fn check_legacy_object_lock_files(vol: &Vol) {
    let mut lk = BucketMetadata::default();
    lk.name = "locked-legacy".to_string();
    let mut configs = std::collections::HashMap::new();
    // (both files present: Go iterates a map, so which of them wins is random there as well; apply separately)
    configs.insert("object-lock.xml".to_string(), must_read(vol, "buckets/locked-legacy/object-lock.xml"));
    lk.apply_legacy_configs(&configs);
    let mut lk2 = BucketMetadata::default();
    let mut en = std::collections::HashMap::new();
    en.insert("object-lock-enabled.json".to_string(), must_read(vol, "buckets/locked-legacy/object-lock-enabled.json"));
    lk2.apply_legacy_configs(&en);
    assert!(String::from_utf8_lossy(&lk2.object_lock_config_xml).contains("<ObjectLockEnabled>Enabled</ObjectLockEnabled>"));
    assert!(String::from_utf8_lossy(&lk.object_lock_config_xml).contains("COMPLIANCE"));
    assert!(String::from_utf8_lossy(&lk.versioning_config_xml).contains("Enabled"), "object lock implies versioning");
}

/// IAM: bare policy.Policy (pre PolicyDoc) and identities without the newer fields
fn check_legacy_iam_files(vol: &Vol) {
    let raw = must_read(vol, "config/iam/policies/oldpolicy/policy.json");
    let mut doc = PolicyDoc::default();
    doc.parse_json(&raw).expect("old policy format");
    assert_eq!(doc.policy.statements.len(), 1);
    assert_eq!(doc.version, 0, "Version 0 marks the old format (Go then takes the mod time as create/update date)");
    let raw = must_read(vol, "config/iam/users/olduser/identity.json");
    let mut user_identity = UserIdentity::default();
    unmarshal_iam_any(&raw, &mut user_identity).unwrap();
    assert_eq!(user_identity.credentials.secret_key, "oldsecret123");
    assert!(user_identity.expires_at.is_zero() && user_identity.revoked_before.is_zero());
    let raw = must_read(vol, "config/iam/policydb/users/olduser.json");
    let mut mp = MappedPolicy::default();
    unmarshal_iam_any(&raw, &mut mp).unwrap();
    assert_eq!(mp.policies, "oldpolicy");
}

/// identity encrypted with admin_types.EncryptData under the root credentials: decryptData tries that
/// first when the object is not valid UTF-8
fn check_legacy_encrypted_identity(vol: &Vol) {
    let raw = must_read(vol, "config/iam/users/encuser/identity.json");
    assert!(std::str::from_utf8(&raw).is_err());
    let state = own_state();
    *state.iam.active_cred.write() = s3lite_api::internal::auth::Credentials { access_key: "rootuser".into(), secret_key: "rootsecret123".into(), ..Default::default() };
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let plain = rt.block_on(decrypt_data_with(&AuthCtx::of(state), &Ctx::background(), &raw, "config/iam/users/encuser/identity.json")).expect("decryptData with root credentials");
    let mut user_identity = UserIdentity::default();
    unmarshal_iam_any(&plain, &mut user_identity).unwrap();
    assert_eq!(user_identity.credentials.access_key, "encuser");
    assert_eq!(user_identity.credentials.secret_key, "encsecret123");
}

/// legacy config.json (serverConfigV33)
fn check_legacy_server_config(vol: &Vol) {
    let raw = must_read(vol, "config/config.json");
    // (Go writes nil maps as null; the loader strips nulls before decoding like encoding/json ignores them)
    let mut jv: Value = serde_json::from_slice(&raw).unwrap();
    strip_json_nulls(&mut jv);
    let config: ServerConfigV33 = serde_json::from_value(jv).expect("serverConfigV33");
    assert_eq!(config.version, "33");
    assert_eq!(config.region, "us-legacy-1");
    assert_eq!(config.credential.access_key, "rootuser");
}

pub(super) fn tier_manager_over(app: &'static AppState) -> TierConfigMgr {
    new_tier_config_mgr(&app.repl, app.host_ports())
}
