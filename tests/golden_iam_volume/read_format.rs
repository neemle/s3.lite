use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_erasure::cmd::*;
use crate::golden_common::{TempDir, compat_sys_volume, gunzip, read, untar};
use serde_json::Value;
use s3lite_ctx::Ctx;
use std::path::{Path, PathBuf};
use crate::assert_config::{assert_config_history, assert_config_semantic_roundtrip};
use crate::vol::Vol;
use crate::drive_entry::DriveEntry;
use crate::constants::VOLS;
use crate::iam_volume_check::IamVolumeCheck;

/// A state of its own for a test (leaked: the constructors take `&'static`).
pub(super) fn own_state() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/reference_iam").join(name)
}

pub(super) fn volume(name: &str) -> Vol {
    static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let temporary = TempDir::new(&format!("iamvol-{}-{}", name, COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
    untar(&gunzip(&read(&fixture(&format!("{name}.tgz")))), temporary.path());
    let drives: Vec<PathBuf> = (1..=4).map(|i| temporary.path().join(format!("d{i}"))).collect();
    for drive in &drives {
        assert!(drive.join(compat_sys_volume()).is_dir(), "{} missing", drive.display());
    }
    let manifest: Value = serde_json::from_slice(&read(&fixture(&format!("{name}.manifest.json")))).unwrap();
    Vol { _tmp: temporary, drives, manifest }
}

/// Reads one erasure-coded config object (inline data) of `.<vendor>.sys/<rel>` through xl.meta, bitrot
/// and Reed-Solomon, exactly like a reference server reads its config objects.
fn read_obj(drives: &[PathBuf], rel: &str) -> Option<Vec<u8>> {
    read_obj_meta(drives, rel).map(|(obj_meta, _)| obj_meta)
}

pub(super) fn read_obj_meta(drives: &[PathBuf], rel: &str) -> Option<(Vec<u8>, std::collections::HashMap<String, String>)> {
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
        let meta_path = drive.join(compat_sys_volume()).join(rel).join("xl.meta");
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
    let file_info = x.to_file_info_for(&FileInfoRequest { volume: compat_sys_volume(), path: rel, version_id: "", incl_free_vers: false, all_parts: true }).ok()?;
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

pub(super) fn must_read(vol: &Vol, rel: &str) -> Vec<u8> {
    read_obj(&vol.drives, rel).unwrap_or_else(|| panic!("{rel} not readable through erasure"))
}

/// iam_file returns the plaintext JSON of a config/iam file: the reference encrypts with the KMS (static
/// key) when one is configured, so on vol_kms the stored object is a config.EncryptBytes envelope.
pub(super) fn iam_file(vol: &Vol, rel: &str, kms: Option<&s3lite_api::internal::kms::KMS>) -> Vec<u8> {
    let raw = must_read(vol, rel);
    match kms {
        None => {
            assert!(std::str::from_utf8(&raw).is_ok(), "{rel} should be plain JSON on a volume without KMS");
            raw
        }
        Some(k) => {
            assert!(std::str::from_utf8(&raw).is_err() || raw[0] == 1, "{rel} should be encrypted");
            let ctx = s3lite_api::internal::kms::Context::from([(compat_sys_volume().to_string(), format!("{}/{rel}", compat_sys_volume()))]);
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            rt.block_on(s3lite_api::internal::config::decrypt_bytes(k, &raw, &ctx)).unwrap_or_else(|error| panic!("decrypt {rel}: {error:#}"))
        }
    }
}

fn kms_for(name: &str) -> Option<Box<s3lite_api::internal::kms::KMS>> {
    (name == "vol_kms").then(|| s3lite_api::internal::kms::parse_secret_key("iam-test-key:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap())
}

/// same_json compares two JSON documents semantically (object key order is ignored: the reference sorts
/// map keys and writes struct fields in declaration order, Rust hash maps have no order) and, when the
/// bytes differ only in such ways, reports it on stderr.
pub(super) fn same_json(what: &str, reference: &[u8], rust: &[u8]) {
    // The reference omits an empty credentials.sessionToken (omitempty), the port writes
    // `"sessionToken":""`: harmless for a reference reader, ignored here.
    fn drop_empty_token(mut value: Value) -> Value {
        if let Some(credentials) = value.get_mut("credentials").and_then(|credentials| credentials.as_object_mut())
            && credentials.get("sessionToken").is_some_and(|token| token == "") {
                credentials.remove("sessionToken");
            }
        value
    }
    // The reference marshals its action/resource *sets* in map iteration order (random), the port sorts
    // them: compare arrays of strings as sets.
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
    let test_sort_string_arrays: Value = sort_string_arrays(drop_empty_token(serde_json::from_slice(reference).unwrap_or_else(|error| panic!("{what}: go json: {error}"))));
    let rust_sorted: Value = sort_string_arrays(drop_empty_token(serde_json::from_slice(rust).unwrap_or_else(|error| panic!("{what}: rust json: {error}"))));
    assert_eq!(test_sort_string_arrays, rust_sorted, "{}", show_diff(what, reference, rust));
    if reference != rust {
        eprintln!("note: {} is not byte identical to the reference's output:
  ref:  {}
  rust: {}", what, String::from_utf8_lossy(reference), String::from_utf8_lossy(rust));
    }
}

fn show_diff(what: &str, reference: &[u8], rust: &[u8]) -> String {
    format!("{}\n  go:   {}\n  rust: {}", what, String::from_utf8_lossy(reference), String::from_utf8_lossy(rust))
}

#[test]
fn format_json_v3() {
    crate::golden_common::install_compat();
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
    let raw = read(&drive.join(compat_sys_volume()).join("format.json"));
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

/// The reference writes json.Marshal(format): same bytes back
fn assert_format_reencodes(f: &FormatErasureV3, raw: &[u8]) {
    let again = serde_json::to_vec(f).unwrap();
    assert_eq!(again, raw, "{}", show_diff("format.json re-encode", raw, &again));
}

#[test]
fn iam_identity_and_policy_files() {
    crate::golden_common::install_compat();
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

#[test]
fn server_config_and_history() {
    crate::golden_common::install_compat();
    for name in VOLS {
        let vol = volume(name);
        let kms = kms_for(name);
        let k = kms.as_deref();
        let raw = iam_file(&vol, "config/config.json", k);
        let cfg: s3lite_api::internal::config::Config = serde_json::from_slice(&raw).unwrap_or_else(|error| panic!("{name} config.json: {error}"));
        assert_persisted_config_keys(&cfg);
        // semantic round trip (the reference sorts map keys, Rust's HashMap does not)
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

/// The reference writes a nil KVS as null and an empty one as []: both are the same configuration
pub(super) fn normalize_nulls(value: Value) -> Value {
    match value {
        Value::Null => Value::Array(vec![]),
        Value::Object(object) => Value::Object(object.into_iter().map(|(k, value)| (k, normalize_nulls(value))).collect()),
        scalar => scalar,
    }
}
