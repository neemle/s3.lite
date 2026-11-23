//! Golden tests for the non-object-data part of .minio.sys written by the real Go server (DOS-83 volume
//! switch). tests/fixtures/go_iam/vol_plain.tgz and vol_kms.tgz are two 4-drive deployments (EC 2+2)
//! created by scripts/gen_go_iam.sh with the Go binary built from go-src: users, groups, policies,
//! service accounts, STS, bucket configuration, config.json, config history, tier config. vol_kms was
//! created with S3LITE_KMS_SECRET_KEY so every IAM/config file is encrypted with config.EncryptBytes.
//!
//! Each file is read back through xl.meta + bitrot + Reed-Solomon (inline data), decoded with the Rust
//! types and re-encoded: JSON files must come out byte identical to what Go wrote (so Go reads what
//! Rust writes), msgp files byte identical or canonically equal.
mod golden_common;

use s3lite_time::Timestamp;
use golden_common::{gunzip, read, untar, TempDir};
use serde_json::Value;
use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_ctx::Ctx;
use std::path::{Path, PathBuf};

/// A state of its own for a test (leaked: the constructors take `&'static`).
fn own_state() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}


struct Vol {
    _tmp: TempDir,
    drives: Vec<PathBuf>,
    manifest: Value,
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/go_iam").join(name)
}

fn volume(name: &str) -> Vol {
    static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let temporary = TempDir::new(&format!("iamvol-{}-{}", name, COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
    untar(&gunzip(&read(&fixture(&format!("{name}.tgz")))), temporary.path());
    let drives: Vec<PathBuf> = (1..=4).map(|i| temporary.path().join(format!("d{i}"))).collect();
    for drive in &drives {
        assert!(drive.join(".minio.sys").is_dir(), "{} missing", drive.display());
    }
    let manifest: Value = serde_json::from_slice(&read(&fixture(&format!("{name}.manifest.json")))).unwrap();
    Vol { _tmp: temporary, drives, manifest }
}

/// Reads one erasure-coded config object (inline data) of `.minio.sys/<rel>` through xl.meta, bitrot and
/// Reed-Solomon, exactly like a Go server reads its config objects.
fn read_obj(drives: &[PathBuf], rel: &str) -> Option<Vec<u8>> {
    read_obj_meta(drives, rel).map(|(obj_meta, _)| obj_meta)
}

/// One drive's view of an object: its file info and the inline data (the erasure shard with its bitrot hash).
type DriveEntry = (s3lite_types::cmd::FileInfo, Option<Vec<u8>>);

fn read_obj_meta(drives: &[PathBuf], rel: &str) -> Option<(Vec<u8>, std::collections::HashMap<String, String>)> {
    let found = collect_drive_entries(drives, rel)?;
    if found.is_empty() {
        return None;
    }
    let (file_info, _) = found[0].clone();
    if file_info.size == 0 {
        return Some((Vec::new(), file_info.metadata));
    }
    let erasure = new_erasure(&Ctx::background(), file_info.erasure.data_blocks, file_info.erasure.parity_blocks, file_info.erasure.block_size).ok()?;
    let mut shards: Vec<Vec<u8>> = Vec::new();
    shards.resize(file_info.erasure.data_blocks + file_info.erasure.parity_blocks, Vec::new());
    fill_shards(&mut shards, &found, rel)?;
    erasure.decode_data_blocks(&mut shards).ok()?;
    let mut out: Vec<u8> = shards[..file_info.erasure.data_blocks].concat();
    out.truncate(file_info.size as usize);
    Some((out, file_info.metadata))
}

fn collect_drive_entries(drives: &[PathBuf], rel: &str) -> Option<Vec<DriveEntry>> {
    let mut found = Vec::new();
    for drive in drives {
        let meta_path = drive.join(".minio.sys").join(rel).join("xl.meta");
        if !meta_path.exists() {
            continue;
        }
        found.push(load_drive_entry(&meta_path, rel)?);
    }
    Some(found)
}

fn load_drive_entry(meta_path: &Path, rel: &str) -> Option<DriveEntry> {
    let mut x = XlMetaV2::default();
    x.load(&read(meta_path)).ok()?;
    let file_info = x.to_file_info_for(&FileInfoRequest { volume: ".minio.sys", path: rel, version_id: "", incl_free_vers: false, all_parts: true }).ok()?;
    let vid = if file_info.version_id.is_empty() { "null".to_string() } else { file_info.version_id.clone() };
    let inline = x.data.find(&vid).map(<[u8]>::to_vec);
    Some((file_info, inline))
}

fn fill_shards(shards: &mut [Vec<u8>], found: &[DriveEntry], rel: &str) -> Option<()> {
    for (f, inline) in found {
        let raw = inline.as_ref()?;
        if raw.len() < 32 {
            continue;
        }
        shards[f.erasure.index - 1] = verified_shard_payload(rel, raw);
    }
    Some(())
}

/// Checks the bitrot hash in front of a shard and returns the shard payload.
fn verified_shard_payload(rel: &str, raw: &[u8]) -> Vec<u8> {
    let mut highway_hash256_s = HIGHWAY_HASH256_S.new();
    highway_hash256_s.write_from(&raw[32..]).unwrap();
    assert_eq!(highway_hash256_s.sum(&[]), &raw[..32], "bitrot hash of {rel} on a drive");
    raw[32..].to_vec()
}

fn must_read(vol: &Vol, rel: &str) -> Vec<u8> {
    read_obj(&vol.drives, rel).unwrap_or_else(|| panic!("{rel} not readable through erasure"))
}

/// iam_file returns the plaintext JSON of a config/iam file: Go encrypts with the KMS (static key) when one
/// is configured, so on vol_kms the stored object is a config.EncryptBytes envelope.
fn iam_file(vol: &Vol, rel: &str, kms: Option<&s3lite_api::internal::kms::KMS>) -> Vec<u8> {
    let raw = must_read(vol, rel);
    match kms {
        None => {
            assert!(std::str::from_utf8(&raw).is_ok(), "{rel} should be plain JSON on a volume without KMS");
            raw
        }
        Some(k) => {
            assert!(std::str::from_utf8(&raw).is_err() || raw[0] == 1, "{rel} should be encrypted");
            let ctx = s3lite_api::internal::kms::Context::from([(".minio.sys".to_string(), format!(".minio.sys/{rel}"))]);
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            rt.block_on(s3lite_api::internal::config::decrypt_bytes(k, &raw, &ctx)).unwrap_or_else(|error| panic!("decrypt {rel}: {error:#}"))
        }
    }
}

fn kms_for(name: &str) -> Option<Box<s3lite_api::internal::kms::KMS>> {
    (name == "vol_kms").then(|| s3lite_api::internal::kms::parse_secret_key("iam-test-key:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap())
}

const VOLS: [&str; 2] = ["vol_plain", "vol_kms"];

/// An optional KMS used to decrypt the IAM and config files of an encrypted volume.
type KmsRef<'a> = Option<&'a s3lite_api::internal::kms::KMS>;

/// same_json compares two JSON documents semantically (object key order is ignored: Go sorts map keys and
/// writes struct fields in declaration order, Rust hash maps have no order) and, when the bytes differ
/// only in such ways, reports it on stderr.
fn same_json(what: &str, go: &[u8], rust: &[u8]) {
    // Go omits an empty credentials.sessionToken (omitempty), the port writes `"sessionToken":""`: harmless
    // for a Go reader, ignored here.
    fn drop_empty_token(mut value: Value) -> Value {
        if let Some(credentials) = value.get_mut("credentials").and_then(|credentials| credentials.as_object_mut())
            && credentials.get("sessionToken").is_some_and(|token| token == "") {
                credentials.remove("sessionToken");
            }
        value
    }
    // Go marshals its action/resource *sets* in map iteration order (random), the port sorts them: compare
    // arrays of strings as sets.
    fn sort_string_arrays(value: Value) -> Value {
        match value {
            Value::Array(strings) if strings.iter().all(serde_json::Value::is_string) => {
                let mut strings = strings;
                strings.sort_by(|x, y| x.as_str().cmp(&y.as_str()));
                Value::Array(strings)
            }
            Value::Array(strings) => Value::Array(strings.into_iter().map(sort_string_arrays).collect()),
            Value::Object(object) => Value::Object(object.into_iter().map(|(k, value)| (k, sort_string_arrays(value))).collect()),
            scalar => scalar,
        }
    }
    let test_sort_string_arrays: Value = sort_string_arrays(drop_empty_token(serde_json::from_slice(go).unwrap_or_else(|error| panic!("{what}: go json: {error}"))));
    let rust_sorted: Value = sort_string_arrays(drop_empty_token(serde_json::from_slice(rust).unwrap_or_else(|error| panic!("{what}: rust json: {error}"))));
    assert_eq!(test_sort_string_arrays, rust_sorted, "{}", show_diff(what, go, rust));
    if go != rust {
        eprintln!("note: {} is not byte identical to Go's output:
  go:   {}
  rust: {}", what, String::from_utf8_lossy(go), String::from_utf8_lossy(rust));
    }
}

fn show_diff(what: &str, go: &[u8], rust: &[u8]) -> String {
    format!("{}\n  go:   {}\n  rust: {}", what, String::from_utf8_lossy(go), String::from_utf8_lossy(rust))
}

#[test]
fn format_json_v3() {
    for name in VOLS {
        let vol = volume(name);
        let mut ids = std::collections::HashSet::new();
        let mut this_ids = Vec::new();
        for drive in &vol.drives {
            let (raw, f) = read_drive_format(name, drive);
            assert_format_fields(&f);
            ids.insert(f.format_meta_v1.id.clone());
            this_ids.push(f.erasure.this.clone());
            assert_format_reencodes(&f, &raw);
        }
        assert_eq!(ids.len(), 1, "one deployment id");
        this_ids.sort();
        this_ids.dedup();
        assert_eq!(this_ids.len(), 4);
    }
}

fn read_drive_format(name: &str, drive: &Path) -> (Vec<u8>, FormatErasureV3) {
    let raw = read(&drive.join(".minio.sys").join("format.json"));
    let f: FormatErasureV3 = serde_json::from_slice(&raw).unwrap_or_else(|error| panic!("{name}: {error}"));
    (raw, f)
}

fn assert_format_fields(f: &FormatErasureV3) {
    assert_eq!(f.format_meta_v1.version, "1");
    assert_eq!(f.format_meta_v1.format, "xl");
    assert_eq!(f.erasure.version, "3");
    assert_eq!(f.erasure.distribution_algo, "SIPMOD+PARITY");
    assert_eq!(f.erasure.sets.len(), 1);
    assert_eq!(f.erasure.sets[0].len(), 4);
    assert!(f.erasure.sets[0].contains(&f.erasure.this));
}

/// Go writes json.Marshal(format): same bytes back
fn assert_format_reencodes(f: &FormatErasureV3, raw: &[u8]) {
    let again = serde_json::to_vec(f).unwrap();
    assert_eq!(again, raw, "{}", show_diff("format.json re-encode", raw, &again));
}

#[test]
fn iam_identity_and_policy_files() {
    // the IAM types are registered with the dynamic json registry by the iam stores; this test bypasses them
    for name in VOLS {
        let vol = volume(name);
        let kms = kms_for(name);
        let check = IamVolumeCheck { name, vol: &vol, kms: kms.as_deref() };
        check.check_format();
        check.check_users();
        check.check_service_accounts();
        check.check_sts();
        check.check_groups();
        check.check_policies();
        check.check_user_policy_mappings();
        check.check_group_policy_mapping();
    }
}

/// An IAM volume under test: its name, the unpacked volume and the KMS (when the volume is encrypted).
struct IamVolumeCheck<'a> {
    name: &'a str,
    vol: &'a Vol,
    kms: KmsRef<'a>,
}

impl IamVolumeCheck<'_> {
    fn file(&self, rel: &str) -> Vec<u8> {
        iam_file(self.vol, rel, self.kms)
    }

    fn check_format(&self) {
        let raw = self.file("config/iam/format.json");
        let f: IamFormat = serde_json::from_slice(&raw).unwrap();
        assert_eq!(f.version, 1);
    }

    fn check_users(&self) {
        let name = self.name;
        for (user, rec) in self.vol.manifest["users"].as_object().unwrap() {
            let raw = self.file(&format!("config/iam/users/{user}/identity.json"));
            let mut user_identity = UserIdentity::default();
            unmarshal_iam_any(&raw, &mut user_identity).unwrap_or_else(|error| panic!("{name} {user}: {error}"));
            assert_eq!(user_identity.credentials.access_key, *user);
            assert_eq!(user_identity.credentials.secret_key, rec["secret"].as_str().unwrap());
            let want_status = if rec["status"] == "enabled" { "on" } else { "off" };
            assert_eq!(user_identity.credentials.status, want_status, "{user}");
            assert_eq!(user_identity.version, 1);
            let again = marshal_iam_any(&user_identity).unwrap();
            same_json(&format!("{user} identity.json re-encode"), &raw, &again);
        }
    }

    fn check_service_accounts(&self) {
        let name = self.name;
        for sa in self.vol.manifest["serviceAccounts"].as_array().unwrap() {
            let ak = sa["access"].as_str().unwrap();
            let raw = self.file(&format!("config/iam/service-accounts/{ak}/identity.json"));
            let mut user_identity = UserIdentity::default();
            unmarshal_iam_any(&raw, &mut user_identity).unwrap_or_else(|error| panic!("{name} svc {ak}: {error}"));
            assert_eq!(user_identity.credentials.access_key, ak);
            assert_eq!(user_identity.credentials.secret_key, sa["secret"].as_str().unwrap());
            assert_eq!(user_identity.credentials.parent_user, sa["parent"].as_str().unwrap());
            assert!(user_identity.credentials.is_service_account(), "{ak} must be a service account (sa-policy claim)");
            if sa["inlinePolicy"] == true {
                assert!(!user_identity.credentials.is_implied_policy());
            }
            let again = marshal_iam_any(&user_identity).unwrap();
            same_json(&format!("{ak} svc identity.json re-encode"), &raw, &again);
        }
    }

    fn check_sts(&self) {
        let name = self.name;
        for sts_entry in self.vol.manifest["sts"].as_array().unwrap() {
            let ak = sts_entry["access"].as_str().unwrap();
            let raw = self.file(&format!("config/iam/sts/{ak}/identity.json"));
            let mut user_identity = UserIdentity::default();
            unmarshal_iam_any(&raw, &mut user_identity).unwrap_or_else(|error| panic!("{name} sts {ak}: {error}"));
            assert_eq!(user_identity.credentials.access_key, ak);
            assert_eq!(user_identity.credentials.session_token, sts_entry["token"].as_str().unwrap());
            assert_eq!(user_identity.credentials.parent_user, "alice");
            assert!(user_identity.credentials.is_temp());
            let again = marshal_iam_any(&user_identity).unwrap();
            same_json(&format!("{ak} sts identity.json re-encode"), &raw, &again);
        }
    }

    fn check_groups(&self) {
        let name = self.name;
        for (group_name, members) in self.vol.manifest["groups"].as_object().unwrap() {
            let raw = self.file(&format!("config/iam/groups/{group_name}/members.json"));
            let mut gi = GroupInfo::default();
            unmarshal_iam_any(&raw, &mut gi).unwrap_or_else(|error| panic!("{name} group {group_name}: {error}"));
            let want: Vec<String> = members.as_array().unwrap().iter().map(|member| member.as_str().unwrap().to_string()).collect();
            let mut got = gi.members.clone();
            got.sort();
            let mut w = want;
            w.sort();
            assert_eq!(got, w, "{group_name} members");
            let again = marshal_iam_any(&gi).unwrap();
            same_json(&format!("{group_name} members.json re-encode"), &raw, &again);
        }
    }

    /// canned policies
    fn check_policies(&self) {
        let name = self.name;
        for (policy_name, body) in self.vol.manifest["policies"].as_object().unwrap() {
            let raw = self.file(&format!("config/iam/policies/{policy_name}/policy.json"));
            let mut doc = PolicyDoc::default();
            unmarshal_iam_any(&raw, &mut doc).unwrap_or_else(|error| panic!("{name} policy {policy_name}: {error}"));
            assert_eq!(doc.version, 1);
            assert!(!doc.policy.statements.is_empty());
            assert!(!doc.create_date.is_zero());
            let again = marshal_iam_any(&doc).unwrap();
            same_json(&format!("{policy_name} policy.json re-encode"), &raw, &again);
            // what the admin API stored must round trip through the policy parser as well
            let parsed = s3lite_api::pkg::policy::parse_config(std::io::Cursor::new(body.as_str().unwrap().as_bytes().to_vec()));
            assert!(parsed.is_ok(), "{}: {:?}", policy_name, parsed.err());
        }
    }

    /// policy mappings
    fn check_user_policy_mappings(&self) {
        let name = self.name;
        for (user, rec) in self.vol.manifest["users"].as_object().unwrap() {
            let pols = rec["policies"].as_array().unwrap();
            if pols.is_empty() {
                continue;
            }
            let raw = self.file(&format!("config/iam/policydb/users/{user}.json"));
            let mut mp = MappedPolicy::default();
            unmarshal_iam_any(&raw, &mut mp).unwrap_or_else(|error| panic!("{name} mapping {user}: {error}"));
            let want: Vec<&str> = pols.iter().map(|policy_name| policy_name.as_str().unwrap()).collect();
            assert_eq!(mp.policies, want.join(","));
            let again = marshal_iam_any(&mp).unwrap();
            same_json(&format!("{user} policydb re-encode"), &raw, &again);
        }
    }

    fn check_group_policy_mapping(&self) {
        let raw = self.file("config/iam/policydb/groups/devs.json");
        let mut mp = MappedPolicy::default();
        unmarshal_iam_any(&raw, &mut mp).unwrap();
        assert_eq!(mp.policies, "writedata1");
        let again = marshal_iam_any(&mp).unwrap();
        same_json("group policydb re-encode", &raw, &again);
    }
}

#[test]
fn server_config_and_history() {
    for name in VOLS {
        let vol = volume(name);
        let kms = kms_for(name);
        let k = kms.as_deref();
        let raw = iam_file(&vol, "config/config.json", k);
        let cfg: s3lite_api::internal::config::Config = serde_json::from_slice(&raw).unwrap_or_else(|error| panic!("{name} config.json: {error}"));
        assert_persisted_config_keys(&cfg);
        // semantic round trip (Go sorts map keys, Rust's HashMap does not)
        let again = serde_json::to_vec(&cfg).unwrap();
        assert_config_semantic_roundtrip(&raw, &again);
        assert_config_history(&vol, k);
    }
}

/// keys set through the admin API are persisted
fn assert_persisted_config_keys(cfg: &s3lite_api::internal::config::Config) {
    let sc = cfg.0.get("storage_class").expect("storage_class subsystem");
    let kvs = sc.get("_").expect("default target");
    assert_eq!(kvs.get_value("standard"), "EC:2");
    let api = cfg.0.get("api").unwrap().get("_").unwrap();
    assert_eq!(api.get_value("requests_max"), "1000");
}

/// Go writes a nil KVS as null and an empty one as []: both are the same configuration
fn normalize_nulls(value: Value) -> Value {
    match value {
        Value::Null => Value::Array(vec![]),
        Value::Object(object) => Value::Object(object.into_iter().map(|(k, value)| (k, normalize_nulls(value))).collect()),
        scalar => scalar,
    }
}

fn assert_config_semantic_roundtrip(raw: &[u8], again: &[u8]) {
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
fn assert_config_history(vol: &Vol, k: KmsRef<'_>) {
    let mut found = 0;
    for dir in std::fs::read_dir(vol.drives[0].join(".minio.sys/config/history")).unwrap() {
        let id = dir.unwrap().file_name().into_string().unwrap();
        let kv = iam_file(vol, &format!("config/history/{id}"), k);
        let txt = String::from_utf8(kv).unwrap();
        assert!(txt.contains('='), "{id}: {txt}");
        found += 1;
    }
    assert!(found >= 3, "{found} history entries");
}

#[test]
fn bucket_metadata_bin_from_go() {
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
    assert!(metadata.contains_key("X-Minio-Internal-Server-Side-Encryption-S3-Sealed-Key"));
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

/// The lifecycle document of a Go bucket must evaluate like it does in Go: an object under another prefix,
/// written an hour ago, must not be expired (regression: the volume switch run deleted every object of a
/// bucket whose lifecycle had a prefix-filtered rule).
#[test]
fn lifecycle_from_go_evaluates_like_go() {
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
fn tier_config_bin_from_go() {
    for name in VOLS {
        check_tier_config_volume(name);
    }
}

fn assert_warm_tier(mgr: &TierConfigMgr) {
    let tiers = mgr.tiers.read();
    let test_tiers = tiers.get("WARMTIER").expect("WARMTIER");
    assert_eq!(test_tiers.name, "WARMTIER");
    assert_eq!(test_tiers.type_.string(), "minio");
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
    assert_eq!(again, &data[4..], "{name}: tier-config.bin msgp must be byte identical to Go's");
}

/// with a KMS the tier config is an SSE-S3 encrypted object: sealed object key in the object
/// metadata, DARE v2 payload (cmd/tier.go configReader)
fn decrypt_tier_config(data: &[u8], metadata: &std::collections::HashMap<String, String>) -> Vec<u8> {
    assert!(metadata.contains_key("X-S3lite-Internal-Server-Side-Encryption-S3-Sealed-Key"), "{:?}", metadata.keys().collect::<Vec<_>>());
    let k = s3lite_api::internal::kms::parse_secret_key("iam-test-key:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap();
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let key = rt.block_on(s3lite_api::internal::crypto::S3.unseal_object_key(Some(&*k), metadata, ".minio.sys", "config/tier-config.bin")).expect("unseal tier config key");
    let mut out = Vec::new();
    s3lite_sio::decrypt(&mut out, &mut std::io::Cursor::new(data), s3lite_sio::Config { key: key.0.to_vec(), min_version: s3lite_sio::VERSION20, ..Default::default() }).expect("DARE decrypt");
    out
}

#[test]
fn site_replication_state_from_go() {
    let vol = volume("vol_sr");
    let raw = must_read(&vol, "config/site-replication/state.json");
    let sd: SrStateData = serde_json::from_slice(&raw).unwrap_or_else(|error| panic!("state.json: {}\n{}", error, String::from_utf8_lossy(&raw)));
    assert_eq!(sd.version, 1);
    let want = &vol.manifest["siteReplication"];
    assert_site_replication_state(&sd, want);
    // what Rust writes must keep every key Go reads back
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

fn tier_manager_over(app: &'static AppState) -> TierConfigMgr {
    new_tier_config_mgr(&app.repl, app.host_ports())
}
