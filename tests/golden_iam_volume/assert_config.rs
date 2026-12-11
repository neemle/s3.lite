use s3lite_api::cmd::*;
use s3lite_time::Timestamp;
use serde_json::Value;
use crate::read_format::{iam_file, must_read, normalize_nulls, own_state, read_obj_meta, same_json, volume};
use crate::legacy_files::tier_manager_over;
use crate::golden_common::compat_sys_volume;
use crate::vol::Vol;
use crate::constants::VOLS;
use crate::kms_ref::KmsRef;

pub(super) fn assert_config_semantic_roundtrip(raw: &[u8], again: &[u8]) {
    let test_norm: Value = normalize_nulls(serde_json::from_slice(raw).unwrap());
    let again_norm: Value = normalize_nulls(serde_json::from_slice(again).unwrap());
    if test_norm != again_norm {
        for (k, va) in test_norm.as_object().unwrap() {
            assert_eq!(Some(va), again_norm.get(k), "config.json subsystem {k} differs");
        }
        for k in again_norm.as_object().unwrap().keys() {
            assert!(test_norm.get(k).is_some(), "config.json subsystem {k} appeared on re-encode");
        }
    }
}

/// history: each `config set` leaves a `.kv` text file
pub(super) fn assert_config_history(vol: &Vol, k: KmsRef<'_>) {
    let mut found = 0;
    for dir in std::fs::read_dir(vol.drives[0].join(format!("{}/config/history", compat_sys_volume()))).unwrap() {
        let id = dir.unwrap().file_name().into_string().unwrap();
        let kv = iam_file(vol, &format!("config/history/{id}"), k);
        let txt = String::from_utf8(kv).unwrap();
        assert!(txt.contains('='), "{id}: {txt}");
        found += 1;
    }
    assert!(found >= 3, "{found} history entries");
}

#[test]
fn bucket_metadata_bin_from_reference() {
    crate::golden_common::install_compat();
    for name in VOLS {
        check_bucket_metadata_volume(name);
    }
}

fn check_bucket_metadata_volume(name: &str) {
    let vol = volume(name);
    for bucket in vol.manifest["buckets"].as_array().unwrap() {
        assert_bucket_metadata_roundtrip(&vol, name, bucket.as_str().unwrap());
    }
    // contents semantics
    let bm = load_bucket_metadata(&vol, "data1");
    assert_data1_contents(&bm);
    if name == "vol_kms" {
        assert_kms_bucket_targets(&bm);
    } else {
        assert!(bm.bucket_targets_config_meta_json.is_empty());
        let targets_json: Value = serde_json::from_slice(&bm.bucket_targets_config_json).expect("plain targets JSON");
        assert!(targets_json["targets"].is_array());
    }
    let bm = load_bucket_metadata(&vol, "locked");
    assert!(String::from_utf8_lossy(&bm.object_lock_config_xml).contains("GOVERNANCE"));
    if name == "vol_kms" {
        assert_kms_encryption_configs(&vol);
    }
}

fn load_bucket_metadata(vol: &Vol, bucket: &str) -> BucketMetadata {
    let data = must_read(vol, &format!("buckets/{bucket}/.metadata.bin"));
    let mut bm = BucketMetadata::default();
    bm.unmarshal_msg(&data[4..]).unwrap();
    bm
}

fn assert_bucket_metadata_roundtrip(vol: &Vol, name: &str, bucket: &str) {
    let data = must_read(vol, &format!("buckets/{bucket}/.metadata.bin"));
    assert_eq!(u16::from_le_bytes([data[0], data[1]]), 1, "format");
    assert_eq!(u16::from_le_bytes([data[2], data[3]]), 1, "version");
    let mut bm = BucketMetadata::default();
    let rest = bm.unmarshal_msg(&data[4..]).unwrap_or_else(|error| panic!("{name} {bucket}: {error:#}"));
    assert!(rest.is_empty());
    assert_eq!(bm.name, bucket);
    let again = bm.marshal_msg(Vec::new()).unwrap();
    assert_eq!(again, &data[4..], "{name} {bucket}: BucketMetadata re-encode must be byte identical");
}

fn assert_data1_contents(bm: &BucketMetadata) {
    assert!(String::from_utf8_lossy(&bm.policy_config_json).contains("data1/public/*"));
    assert!(String::from_utf8_lossy(&bm.lifecycle_config_xml).contains("expire-tmp"));
    assert!(String::from_utf8_lossy(&bm.versioning_config_xml).contains("Enabled"));
    assert!(String::from_utf8_lossy(&bm.tagging_config_xml).contains("storage"));
    assert!(String::from_utf8_lossy(&bm.quota_config_json).contains("1073741824"));
    assert!(!bm.bucket_targets_config_json.is_empty(), "replication target stored");
    assert!(String::from_utf8_lossy(&bm.replication_config_xml).contains("repl-dst") || !bm.replication_config_xml.is_empty());
}

/// remote targets are encrypted with the KMS: DARE payload + SSE-S3 style metadata JSON
fn assert_kms_bucket_targets(bm: &BucketMetadata) {
    assert!(!bm.bucket_targets_config_meta_json.is_empty(), "BucketTargetsConfigMetaJSON present with KMS");
    let metadata: std::collections::HashMap<String, String> = serde_json::from_slice(&bm.bucket_targets_config_meta_json).unwrap();
    assert!(metadata.contains_key(&format!("{}Internal-Server-Side-Encryption-S3-Sealed-Key", crate::vendor_fixture::expect("header_prefix_canonical"))));
    // and Rust can decrypt them with the same static key (DARE v2.0 payload, sealed key bound to the bucket)
    let k = s3lite_api::internal::kms::parse_secret_key("iam-test-key:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap();
    let state = own_state();
    *state.cells.cfg.kms.write() = Some(std::sync::Arc::from(k));
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let dec = rt.block_on(decrypt_bucket_metadata(state.host_ports(), &bm.bucket_targets_config_json, "data1", &metadata, s3lite_api::internal::kms::Context::from([("data1".to_string(), "data1".to_string()), ("bucket-targets.json".to_string(), "bucket-targets.json".to_string())]))).expect("decrypt");
    eprintln!("decrypted targets: {}", String::from_utf8_lossy(&dec));
    let targets = rt
        .block_on(parse_bucket_target_config(state.host_ports(), "data1", &bm.bucket_targets_config_json, &bm.bucket_targets_config_meta_json))
        .unwrap_or_else(|error| panic!("decrypt bucket targets: {error:#}"))
        .expect("targets");
    assert_eq!(targets.targets.len(), 1);
    assert_eq!(targets.targets[0].target_bucket, "repl-dst");
    assert_eq!(targets.targets[0].credentials.access_key, "rootuser");
    *state.cells.cfg.kms.write() = None;
}

fn assert_kms_encryption_configs(vol: &Vol) {
    let bm = load_bucket_metadata(vol, "plain");
    assert!(String::from_utf8_lossy(&bm.encryption_config_xml).contains("AES256"));
    let bm = load_bucket_metadata(vol, "repl-dst");
    assert!(String::from_utf8_lossy(&bm.encryption_config_xml).contains("aws:kms"));
}

/// The lifecycle document of a reference bucket must evaluate: an object under another prefix, written an
/// hour ago, must not be expired (regression: the volume switch run deleted every object of a bucket whose
/// lifecycle had a prefix-filtered rule).
#[test]
fn lifecycle_from_reference_evaluates_like_the_reference() {
    crate::golden_common::install_compat();
    use s3lite_api::internal::bucket::lifecycle as lc;
    let vol = volume("vol_plain");
    let data = must_read(&vol, "buckets/data1/.metadata.bin");
    let mut bm = BucketMetadata::default();
    bm.unmarshal_msg(&data[4..]).unwrap();
    eprintln!("lifecycle xml: {}", String::from_utf8_lossy(&bm.lifecycle_config_xml));
    let lifecycle_config = lc::parse_lifecycle_config(std::io::Cursor::new(bm.lifecycle_config_xml.clone())).expect("lifecycle parse");
    let now = Timestamp::now();
    let hour_ago = now - chrono::Duration::hours(1);
    let mut object_opts = lc::ObjectOpts::default();
    object_opts.name = "a/one.txt".to_string();
    object_opts.mod_time = hour_ago;
    object_opts.is_latest = true;
    object_opts.num_versions = 1;
    let ev = lifecycle_config.evaluate(&object_opts);
    assert!((ev.action.0 == 0), "a/one.txt must not be expired, got {:?} (rule {})", ev.action, ev.rule_id);
    // latest version, 40 days old, under tmp/: expiration rule applies
    object_opts.name = "tmp/x".to_string();
    object_opts.mod_time = now - chrono::Duration::days(40);
    let ev = lifecycle_config.evaluate(&object_opts);
    assert!(!(ev.action.0 == 0), "tmp/x older than 30 days must expire");
    // non-current version of any object: removed after 7 days only
    let mut nc = lc::ObjectOpts::default();
    nc.name = "ver.txt".to_string();
    nc.mod_time = hour_ago;
    nc.is_latest = false;
    nc.successor_mod_time = now - chrono::Duration::minutes(30);
    nc.num_versions = 2;
    let ev = lifecycle_config.evaluate(&nc);
    assert!((ev.action.0 == 0), "a version superseded 30 minutes ago must stay, got {:?}", ev.action);
}

#[test]
fn tier_config_bin_from_reference() {
    crate::golden_common::install_compat();
    for name in VOLS {
        check_tier_config_volume(name);
    }
}

fn assert_warm_tier(mgr: &TierConfigMgr) {
    let tiers = mgr.tiers.read();
    let test_tiers = tiers.get("WARMTIER").expect("WARMTIER");
    assert_eq!(test_tiers.name, "WARMTIER");
    assert_eq!((test_tiers.type_, test_tiers.type_.string().as_str()), (s3lite_admin_types::SRV, "s3lite"), "stored as a number, named by the product");
    let srv = test_tiers.srv.as_ref().expect("s3.lite tier");
    assert_eq!(srv.bucket, "tierbkt");
    assert_eq!(srv.prefix, "tier/");
    assert_eq!(srv.access_key, "rootuser");
}

fn check_tier_config_volume(name: &str) {
    let vol = volume(name);
    let (mut data, metadata) = read_obj_meta(&vol.drives, "config/tier-config.bin").expect("tier-config.bin");
    if name == "vol_kms" {
        data = decrypt_tier_config(&data, &metadata);
    }
    eprintln!("{}: tier-config.bin {} bytes, head {:02x?}", name, data.len(), &data[..data.len().min(24)]);
    assert_eq!(u16::from_le_bytes([data[0], data[1]]), 1, "tier format");
    assert_eq!(u16::from_le_bytes([data[2], data[3]]), 2, "tier version");
    let mgr = tier_manager_over(own_state());
    let rest = mgr.unmarshal_msg(&data[4..]).unwrap_or_else(|error| panic!("{name}: {error:#}"));
    assert!(rest.is_empty());
    assert_warm_tier(&mgr);
    let again = mgr.marshal_msg(Vec::new()).unwrap();
    assert_eq!(again, &data[4..], "{name}: tier-config.bin msgp must be byte identical to the reference's");
}

/// with a KMS the tier config is an SSE-S3 encrypted object: sealed object key in the object
/// metadata, DARE v2 payload
fn decrypt_tier_config(data: &[u8], metadata: &std::collections::HashMap<String, String>) -> Vec<u8> {
    assert!(metadata.contains_key("X-S3lite-Internal-Server-Side-Encryption-S3-Sealed-Key"), "{:?}", metadata.keys().collect::<Vec<_>>());
    let k = s3lite_api::internal::kms::parse_secret_key("iam-test-key:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap();
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let key = rt.block_on(s3lite_api::internal::crypto::S3.unseal_object_key(Some(&*k), metadata, compat_sys_volume(), "config/tier-config.bin")).expect("unseal tier config key");
    let mut out = Vec::new();
    s3lite_sio::decrypt(&mut out, &mut std::io::Cursor::new(data), s3lite_sio::Config { key: key.0.to_vec(), min_version: s3lite_sio::VERSION20, ..Default::default() }).expect("DARE decrypt");
    out
}

#[test]
fn site_replication_state_from_reference() {
    crate::golden_common::install_compat();
    let vol = volume("vol_sr");
    let raw = must_read(&vol, "config/site-replication/state.json");
    let sd: SrStateData = serde_json::from_slice(&raw).unwrap_or_else(|error| panic!("state.json: {}\n{}", error, String::from_utf8_lossy(&raw)));
    assert_eq!(sd.version, 1);
    let want = &vol.manifest["siteReplication"];
    assert_site_replication_state(&sd, want);
    // what Rust writes must keep every key the reference reads back
    let again = serde_json::to_vec(&sd).unwrap();
    let _a: Value = serde_json::from_slice(&raw).unwrap();
    assert_site_replication_keys_kept(&again);
    same_json("site replication state.json", &raw, &again);
    assert_site_replication_service_account(&vol, want);
}

fn assert_site_replication_state(sd: &SrStateData, want: &Value) {
    assert_eq!(sd.sr_state.name, want["name"].as_str().unwrap());
    assert_eq!(sd.sr_state.service_account_access_key, want["serviceAccountAccessKey"].as_str().unwrap());
    assert_eq!(sd.sr_state.peers.len(), 2);
    let mut names: Vec<String> = sd.sr_state.peers.values().map(|peer| peer.name.clone()).collect();
    names.sort();
    assert_eq!(names, vec!["siteA".to_string(), "siteB".to_string()]);
    for (dep, peer) in &sd.sr_state.peers {
        assert_eq!(*dep, peer.deployment_id);
        assert!(peer.endpoint.starts_with("https://127.0.0.1:"), "{}", peer.endpoint);
    }
}

fn assert_site_replication_keys_kept(again: &[u8]) {
    let json: Value = serde_json::from_slice(again).unwrap();
    for k in ["version", "srState"] {
        assert!(json.get(k).is_some(), "{k} lost");
    }
    for k in ["name", "peers", "serviceAccountAccessKey", "updatedAt"] {
        assert!(json["srState"].get(k).is_some(), "srState.{k} lost");
    }
}

/// IAM entries created by site replication (service account of the replicator) are ordinary IAM files
fn assert_site_replication_service_account(vol: &Vol, want: &Value) {
    let sa = want["serviceAccountAccessKey"].as_str().unwrap();
    let raw = must_read(vol, &format!("config/iam/service-accounts/{sa}/identity.json"));
    let mut user_identity = UserIdentity::default();
    unmarshal_iam_any(&raw, &mut user_identity).unwrap();
    assert_eq!(user_identity.credentials.access_key, sa);
}
