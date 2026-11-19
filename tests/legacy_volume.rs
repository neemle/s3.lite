//! DOS-83: volumes written by old s3.lite releases. The expected values in tests/fixtures/go_legacy/vectors.json come from the
//! real Go code (scripts/go_oracle/legacy_vectors.sh, scratch test zz_oracle_legacyvec_test.go compiled into package cmd of
//! go-src with `go test -overlay`):
//!   * xl.json (pre-2020 object metadata): how getFileInfo / getAllFileInfoVersions decode the document written by the
//!     legacy conversion of the oracle volume, what Go answers for invalid documents (StorageError::FileCorrupt), and the xl.meta bytes Go
//!     persists for it;
//!   * format.json V1 -> V2 -> V3 migration (formatErasureMigrate), including what it refuses (the "fs" backend);
//! plus the Rust side of the legacy xl.json file layout (readers for a volume whose format.json has the CRCMOD algorithm are
//! covered end to end by scripts/go_oracle/oracle_run.sh legacy-ops / rust-on-go, which need Docker).
use s3lite_time::Timestamp;
use chrono::DateTime;
use serde_json::Value;
use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_erasure::cmd::*;
use std::path::PathBuf;

const VECTORS: &str = include_str!("fixtures/go_legacy/vectors.json");

fn vectors() -> Value {
    serde_json::from_str(VECTORS).unwrap()
}

fn string_field<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_else(|| panic!("{} is not a string in {}", key, value))
}

fn time_eq(rust: &Timestamp, go: &str) -> bool {
    **rust == DateTime::parse_from_rfc3339(go).unwrap().with_timezone(&chrono::Utc)
}

fn check_fi_identity(what: &str, file_info: &FileInfo, go: &Value) {
    assert_eq!(file_info.volume, string_field(go, "volume"), "{what}: volume");
    assert_eq!(file_info.name, string_field(go, "name"), "{what}: name");
    assert_eq!(file_info.version_id, string_field(go, "versionId"), "{what}: versionId");
    assert_eq!(file_info.is_latest, go["isLatest"].as_bool().unwrap(), "{what}: isLatest");
    assert_eq!(file_info.deleted, go["deleted"].as_bool().unwrap(), "{what}: deleted");
}

fn check_fi_content(what: &str, file_info: &FileInfo, go: &Value) {
    assert_eq!(file_info.data_dir, string_field(go, "dataDir"), "{what}: dataDir");
    assert_eq!(file_info.xlv1, go["xlv1"].as_bool().unwrap(), "{what}: xlv1");
    assert!(time_eq(&file_info.mod_time, string_field(go, "modTime")), "{what}: modTime {:?} vs {}", file_info.mod_time, string_field(go, "modTime"));
    assert_eq!(file_info.size, go["size"].as_i64().unwrap(), "{what}: size");
}

fn check_fi_metadata(what: &str, file_info: &FileInfo, go: &Value) {
    let want: std::collections::BTreeMap<String, String> = match go["metadata"].as_object() {
        // the Go fixture spells internal keys with the upstream prefix; FileInfo carries the logical one
        Some(go_metadata) => go_metadata.iter().map(|(k, value)| (s3lite_types::reloc::reserved::to_logical(k).into_owned(), value.as_str().unwrap().to_string())).collect(),
        None => Default::default(),
    };
    let got: std::collections::BTreeMap<String, String> = file_info.metadata.iter().map(|(k, value)| (k.clone(), value.clone())).collect();
    assert_eq!(got, want, "{what}: metadata");
}

fn check_fi_parts(what: &str, file_info: &FileInfo, go: &Value) {
    let parts = go["parts"].as_array().cloned().unwrap_or_default();
    assert_eq!(file_info.parts.len(), parts.len(), "{what}: parts");
    for (part, go_part) in file_info.parts.iter().zip(parts.iter()) {
        assert_eq!(part.number as i64, go_part["number"].as_i64().unwrap(), "{what}: part number");
        assert_eq!(part.e_tag, string_field(go_part, "etag"), "{what}: part etag");
        assert_eq!(part.size, go_part["size"].as_i64().unwrap(), "{what}: part size");
        assert_eq!(part.actual_size, go_part["actualSize"].as_i64().unwrap(), "{what}: part actualSize");
    }
}

fn check_fi_erasure(what: &str, file_info: &FileInfo, go: &Value) {
    let erasure = &file_info.erasure;
    assert_eq!(erasure.algorithm, string_field(go, "algorithm"), "{what}: algorithm");
    assert_eq!(erasure.data_blocks as i64, go["data"].as_i64().unwrap(), "{what}: data");
    assert_eq!(erasure.parity_blocks as i64, go["parity"].as_i64().unwrap(), "{what}: parity");
    assert_eq!(erasure.block_size, go["blockSize"].as_i64().unwrap(), "{what}: blockSize");
    assert_eq!(erasure.index as i64, go["index"].as_i64().unwrap(), "{what}: index");
    let dist: Vec<i64> = go["distribution"].as_array().cloned().unwrap_or_default().iter().map(|value| value.as_i64().unwrap()).collect();
    assert_eq!(erasure.distribution.iter().map(|shard| *shard as i64).collect::<Vec<_>>(), dist, "{what}: distribution");
}

fn check_fi_checksums(what: &str, file_info: &FileInfo, go: &Value) {
    let erasure = &file_info.erasure;
    let sums = go["checksums"].as_array().cloned().unwrap_or_default();
    assert_eq!(erasure.checksums.len(), sums.len(), "{what}: checksums");
    for (checksum, go_part) in erasure.checksums.iter().zip(sums.iter()) {
        assert_eq!(checksum.part_number as i64, go_part["part"].as_i64().unwrap(), "{what}: checksum part");
        assert_eq!(checksum.algorithm.string(), string_field(go_part, "algorithm"), "{what}: checksum algorithm");
        assert_eq!(hex::encode(&checksum.hash), string_field(go_part, "hash"), "{what}: checksum hash");
    }
}

/// check_fi compares everything Go prints for a FileInfo with the Rust FileInfo.
fn check_fi(what: &str, file_info: &FileInfo, go: &Value) {
    check_fi_identity(what, file_info, go);
    check_fi_content(what, file_info, go);
    check_fi_metadata(what, file_info, go);
    check_fi_parts(what, file_info, go);
    check_fi_erasure(what, file_info, go);
    check_fi_checksums(what, file_info, go);
    assert_eq!(file_info.num_versions as i64, go["numVersions"].as_i64().unwrap(), "{what}: numVersions");
}

#[test]
fn legacy_xl_json_decodes_like_go() {
    let test_vectors = vectors();
    let docs = test_vectors["xlJson"].as_array().unwrap();
    assert!(docs.len() >= 13);
    for doc in docs {
        let what = format!("{}/{} on {}", string_field(doc, "bucket"), string_field(doc, "name"), string_field(doc, "drive"));
        let buffer = string_field(doc, "xlJson").as_bytes();
        // the document is not the msgp container: the loader must convert it
        assert!(!is_xl2_v1_format(buffer), "{what}: xl.json taken for xl.meta");
        let file_info = get_file_info(buffer, string_field(doc, "bucket"), string_field(doc, "name"), "", FileInfoOpts::default()).unwrap_or_else(|error| panic!("{what}: {error}"));
        check_fi(&what, &file_info, &doc["fileInfo"]);
        let fivs = get_all_file_info_versions(buffer, string_field(doc, "bucket"), string_field(doc, "name"), true).unwrap_or_else(|error| panic!("{what}: {error}"));
        let want = doc["versions"].as_array().unwrap();
        assert_eq!(fivs.versions.len(), want.len(), "{what}: versions");
        for (file_info, want_version) in fivs.versions.iter().zip(want.iter()) {
            check_fi(&format!("{what} (versions)"), file_info, want_version);
        }
        assert_eq!(fivs.versions.len(), 1, "{what}: a legacy object has exactly one version");
        // the xl.meta Go writes when the legacy object is converted: the legacy version in a v2 container
        let mut xl = XlMetaV2::with_prefix(s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::Upstream); // the bytes Go writes carry the upstream prefix
        xl.load_or_convert(buffer).unwrap();
        let rust = xl.append_to(Vec::new()).unwrap();
        let go = hex::decode(string_field(doc, "xlMetaHex")).unwrap();
        assert!(xl_meta_same(&rust, &go), "{what}: xl.meta bytes after conversion: {}", first_diff(&rust, &go));
    }
}

#[test]
fn legacy_xl_json_variants_and_invalid_documents_behave_like_go() {
    let test_vectors = vectors();
    for document in test_vectors["documents"].as_array().unwrap() {
        let name = string_field(document, "name");
        let buffer = string_field(document, "xlJson").as_bytes();
        let test_file_info = get_file_info(buffer, "bkt", "obj", "", FileInfoOpts::default());
        match document.get("error").and_then(|entry| entry.as_str()) {
            Some(error) => {
                let got = test_file_info.expect_err(&format!("{name}: Go rejects this document, Rust accepted it"));
                assert_eq!(got.to_string(), error, "{name}: error text");
            }
            None => {
                let file_info = test_file_info.unwrap_or_else(|entry| panic!("{name}: Go accepts this document, Rust says {entry}"));
                check_fi(name, &file_info, &document["fileInfo"]);
                let mut xl = XlMetaV2::with_prefix(s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::Upstream); // the bytes Go writes carry the upstream prefix
                xl.load_or_convert(buffer).unwrap();
                let rust = xl.append_to(Vec::new()).unwrap();
                let go = hex::decode(string_field(document, "xlMetaHex")).unwrap();
                assert!(xl_meta_same(&rust, &go), "{name}: xl.meta bytes: {}", first_diff(&rust, &go));
            }
        }
    }
}

fn canon_map(entries: Vec<(rmpv::Value, rmpv::Value)>) -> rmpv::Value {
    let mut entries: Vec<(rmpv::Value, rmpv::Value)> = entries.into_iter().map(|(k, value)| (canon_norm(k), canon_norm(value))).collect();
    entries.sort_by(|left, right| format!("{:?}", left.0).cmp(&format!("{:?}", right.0)));
    rmpv::Value::Map(entries)
}

/// a bin may carry a whole msgp stream (the version list of the xl.meta container)
fn canon_msgp_stream(right: &[u8]) -> Vec<rmpv::Value> {
    let mut current = std::io::Cursor::new(right);
    let mut seq = Vec::new();
    while (current.position() as usize) < right.len() {
        match rmpv::decode::read_value(&mut current) {
            Ok(value) => seq.push(canon_norm(value)),
            Err(_) => {
                seq.clear();
                break;
            }
        }
    }
    seq
}

fn canon_binary(right: Vec<u8>) -> rmpv::Value {
    let seq = canon_msgp_stream(&right);
    if seq.iter().any(|value| matches!(value, rmpv::Value::Map(_) | rmpv::Value::Array(_))) {
        rmpv::Value::Array(std::iter::once(rmpv::Value::String("bin".into())).chain(seq).collect())
    } else {
        rmpv::Value::Binary(right)
    }
}

fn canon_norm(value: rmpv::Value) -> rmpv::Value {
    match value {
        rmpv::Value::Map(entries) => canon_map(entries),
        rmpv::Value::Array(left) => rmpv::Value::Array(left.into_iter().map(canon_norm).collect()),
        rmpv::Value::Binary(right) => canon_binary(right),
        scalar => scalar,
    }
}

/// canon decodes msgp and sorts map entries (Go map iteration order, and therefore the byte order of the metadata maps in
/// xl.meta, is random); nested msgp documents carried as bin (the versions in the xl.meta container) are decoded too.
fn canon(bytes: &[u8]) -> rmpv::Value {
    // the container: 4 byte magic + 4 byte format version, then the meta blob (bin) and its checksum, which covers the
    // map order and is therefore left out
    let mut current = std::io::Cursor::new(&bytes[8..]);
    canon_norm(rmpv::decode::read_value(&mut current).expect("xl.meta blob"))
}

/// xl_meta_same: byte-identical, or identical once map order is ignored (what a Go run against itself also gives).
fn xl_meta_same(rust: &[u8], go: &[u8]) -> bool {
    rust == go || (rust.len() == go.len() && rust[..8] == go[..8] && canon(rust) == canon(go))
}

/// first_diff names the first differing byte of two buffers and shows both sides around it.
fn first_diff(rust: &[u8], go: &[u8]) -> String {
    let n = rust.iter().zip(go.iter()).position(|(x, y)| x != y).unwrap_or(rust.len().min(go.len()));
    let around = |bytes: &[u8]| hex::encode(&bytes[n.saturating_sub(24)..(n + 40).min(bytes.len())]);
    format!("len {} vs {}, first difference at {}: rust ..{} | go ..{}", rust.len(), go.len(), n, around(rust), around(go))
}

struct Drive(PathBuf);

impl Drive {
    fn new(tag: &str, format: &str) -> Drive {
        let directory = std::env::temp_dir().join(format!("s3lite-legacy-{}-{}-{}", tag, std::process::id(), rand_suffix()));
        std::fs::create_dir_all(directory.join(".minio.sys").join("multipart").join("bkt").join("obj")).unwrap();
        std::fs::write(directory.join(".minio.sys").join("format.json"), format).unwrap();
        Drive(directory)
    }
}

impl Drop for Drive {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The engine host of these tests: the defaults, with the upstream system directory of the Go volumes they migrate.
struct LegacyHost;
impl s3lite_erasure::env::EngineHost for LegacyHost {
    fn sys_dirs(&self) -> s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        s3lite_kernel::domain::kernel::sysdirs::SysDirs::new(".minio.sys").unwrap()
    }
}

fn rand_suffix() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
}

#[test]
fn format_json_migration_matches_go() {
    let test_vectors = vectors();
    for f in test_vectors["formatMigrate"].as_array().unwrap() {
        let name = string_field(f, "name");
        let drive = Drive::new(&name.replace(' ', "-"), string_field(f, "input"));
        let directory = drive.0.to_string_lossy().to_string();
        let test_format_erasure_migrate = format_erasure_migrate(&directory, &LegacyHost);
        match f.get("error").and_then(|entry| entry.as_str()) {
            Some(error) => {
                let got = test_format_erasure_migrate.expect_err(&format!("{name}: Go refuses this format.json"));
                let got = got.to_string().replace(&directory, "<drive>").replace('\\', "/");
                // the Go vector still carries the documentation URL of the reference build
                let want = error.replace('\\', "/").replace(concat!("https://si", "lo.pgsty.com/"), "https://s3.lite/docs/");
                assert_eq!(got, want, "{name}: error text");
                // a refused format.json is left untouched
                let disk = std::fs::read_to_string(drive.0.join(".minio.sys").join("format.json")).unwrap();
                assert_eq!(disk, string_field(f, "input"), "{name}: refused format.json must not be rewritten");
            }
            None => {
                let (data, _) = test_format_erasure_migrate.unwrap_or_else(|entry| panic!("{name}: Go migrates this format.json, Rust says {entry}"));
                assert_eq!(String::from_utf8(data).unwrap(), string_field(f, "output"), "{name}: migrated format.json");
                let disk = std::fs::read_to_string(drive.0.join(".minio.sys").join("format.json")).unwrap();
                assert_eq!(disk, string_field(f, "output"), "{name}: format.json on disk");
            }
        }
        // V2 -> V3 moves the nested multipart layout away (to tmp/.trash); nothing else touches it
        let moved = !drive.0.join(".minio.sys").join("multipart").join("bkt").join("obj").exists();
        assert_eq!(moved, f["multipartDirMovedAway"].as_bool().unwrap(), "{name}: multipart dir moved away");
    }
}

/// The names of the notify targets of the config document that do not decode on their own.
fn undecodable_notify_targets(notify: &serde_json::Value, bad: &mut Vec<String>) {
    for (nk, nv) in notify.as_object().unwrap() {
        let doc = serde_json::json!({"version": "33", "notify": {nk.clone(): nv.clone()}});
        if let Err(error) = serde_json::from_value::<ServerConfigV33>(doc) {
            bad.push(format!("notify.{nk}: {error}"));
        }
    }
}

/// The sections of the config document that do not decode on their own (the whole document fails with one message).
fn undecodable_sections(parsed: &serde_json::Value) -> Vec<String> {
    let mut bad = Vec::new();
    for (k, val) in parsed.as_object().unwrap() {
        if k == "notify" {
            undecodable_notify_targets(val, &mut bad);
            continue;
        }
        let doc = serde_json::json!({"version": "33", k.clone(): val.clone()});
        if let Err(error) = serde_json::from_value::<ServerConfigV33>(doc) {
            bad.push(format!("{k}: {error}"));
        }
    }
    bad
}

fn assert_compression_section(config: &ServerConfigV33) {
    assert!(config.compression.enabled);
    assert_eq!(config.compression.extensions, vec![".txt".to_string(), ".log".to_string()]);
    assert_eq!(config.compression.mime_types, vec!["text/*".to_string(), "application/json".to_string()]);
}

/// The pre-KV server config (.minio.sys/config/config.json of releases before 2020) as the real Go struct serverConfigV33
/// marshals it (scripts/go_oracle/go/zz_oracle_legacysys_test.go): readConfigWithoutMigrate must be able to decode it, or the
/// whole persisted configuration is silently re-initialised.
#[test]
fn legacy_config_json_v33_written_by_go_decodes() {
    let raw = include_str!("fixtures/go_legacy/config_v33.json");
    let mut parsed: serde_json::Value = serde_json::from_str(raw).unwrap();
    strip_json_nulls(&mut parsed);
    // find the sections that do not decode (the whole document fails with one message)
    let bad = undecodable_sections(&parsed);
    assert!(bad.is_empty(), "sections of the Go-written config.json that serverConfigV33 cannot decode: {bad:?}");
    let config: ServerConfigV33 = serde_json::from_value(parsed).unwrap_or_else(|error| panic!("serverConfigV33: {error}"));
    assert_eq!(config.version, "33");
    assert_eq!(config.region, "eu-west-1");
    assert_eq!(config.storage_class.standard.parity, 2);
    assert_eq!(config.storage_class.rrs.parity, 1);
    assert_compression_section(&config);
    let hook = config.notify.webhook.get("legacy").expect("webhook target legacy");
    assert!(hook.enable);
    assert_eq!(hook.auth_token, "legacy-token");
}
