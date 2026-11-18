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

fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_else(|| panic!("{} is not a string in {}", key, v))
}

fn time_eq(rust: &Timestamp, go: &str) -> bool {
    **rust == DateTime::parse_from_rfc3339(go).unwrap().with_timezone(&chrono::Utc)
}

/// check_fi compares everything Go prints for a FileInfo with the Rust FileInfo.
fn check_fi(what: &str, file_info: &FileInfo, go: &Value) {
    assert_eq!(file_info.volume, s(go, "volume"), "{what}: volume");
    assert_eq!(file_info.name, s(go, "name"), "{what}: name");
    assert_eq!(file_info.version_id, s(go, "versionId"), "{what}: versionId");
    assert_eq!(file_info.is_latest, go["isLatest"].as_bool().unwrap(), "{what}: isLatest");
    assert_eq!(file_info.deleted, go["deleted"].as_bool().unwrap(), "{what}: deleted");
    assert_eq!(file_info.data_dir, s(go, "dataDir"), "{what}: dataDir");
    assert_eq!(file_info.xlv1, go["xlv1"].as_bool().unwrap(), "{what}: xlv1");
    assert!(time_eq(&file_info.mod_time, s(go, "modTime")), "{what}: modTime {:?} vs {}", file_info.mod_time, s(go, "modTime"));
    assert_eq!(file_info.size, go["size"].as_i64().unwrap(), "{what}: size");
    let want: std::collections::BTreeMap<String, String> = match go["metadata"].as_object() {
        // the Go fixture spells internal keys with the upstream prefix; FileInfo carries the logical one
        Some(m) => m.iter().map(|(k, v)| (s3lite_types::reloc::reserved::to_logical(k).into_owned(), v.as_str().unwrap().to_string())).collect(),
        None => Default::default(),
    };
    let got: std::collections::BTreeMap<String, String> = file_info.metadata.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    assert_eq!(got, want, "{what}: metadata");
    let parts = go["parts"].as_array().cloned().unwrap_or_default();
    assert_eq!(file_info.parts.len(), parts.len(), "{what}: parts");
    for (p, g) in file_info.parts.iter().zip(parts.iter()) {
        assert_eq!(p.number as i64, g["number"].as_i64().unwrap(), "{what}: part number");
        assert_eq!(p.e_tag, s(g, "etag"), "{what}: part etag");
        assert_eq!(p.size, g["size"].as_i64().unwrap(), "{what}: part size");
        assert_eq!(p.actual_size, g["actualSize"].as_i64().unwrap(), "{what}: part actualSize");
    }
    let e = &file_info.erasure;
    assert_eq!(e.algorithm, s(go, "algorithm"), "{what}: algorithm");
    assert_eq!(e.data_blocks as i64, go["data"].as_i64().unwrap(), "{what}: data");
    assert_eq!(e.parity_blocks as i64, go["parity"].as_i64().unwrap(), "{what}: parity");
    assert_eq!(e.block_size, go["blockSize"].as_i64().unwrap(), "{what}: blockSize");
    assert_eq!(e.index as i64, go["index"].as_i64().unwrap(), "{what}: index");
    let dist: Vec<i64> = go["distribution"].as_array().cloned().unwrap_or_default().iter().map(|v| v.as_i64().unwrap()).collect();
    assert_eq!(e.distribution.iter().map(|d| *d as i64).collect::<Vec<_>>(), dist, "{what}: distribution");
    let sums = go["checksums"].as_array().cloned().unwrap_or_default();
    assert_eq!(e.checksums.len(), sums.len(), "{what}: checksums");
    for (c, g) in e.checksums.iter().zip(sums.iter()) {
        assert_eq!(c.part_number as i64, g["part"].as_i64().unwrap(), "{what}: checksum part");
        assert_eq!(c.algorithm.string(), s(g, "algorithm"), "{what}: checksum algorithm");
        assert_eq!(hex::encode(&c.hash), s(g, "hash"), "{what}: checksum hash");
    }
    assert_eq!(file_info.num_versions as i64, go["numVersions"].as_i64().unwrap(), "{what}: numVersions");
}

#[test]
fn legacy_xl_json_decodes_like_go() {
    let v = vectors();
    let docs = v["xlJson"].as_array().unwrap();
    assert!(docs.len() >= 13);
    for d in docs {
        let what = format!("{}/{} on {}", s(d, "bucket"), s(d, "name"), s(d, "drive"));
        let buffer = s(d, "xlJson").as_bytes();
        // the document is not the msgp container: the loader must convert it
        assert!(!is_xl2_v1_format(buffer), "{what}: xl.json taken for xl.meta");
        let file_info = get_file_info(buffer, s(d, "bucket"), s(d, "name"), "", FileInfoOpts::default()).unwrap_or_else(|e| panic!("{what}: {e}"));
        check_fi(&what, &file_info, &d["fileInfo"]);
        let fivs = get_all_file_info_versions(buffer, s(d, "bucket"), s(d, "name"), true).unwrap_or_else(|e| panic!("{what}: {e}"));
        let want = d["versions"].as_array().unwrap();
        assert_eq!(fivs.versions.len(), want.len(), "{what}: versions");
        for (file_info, g) in fivs.versions.iter().zip(want.iter()) {
            check_fi(&format!("{what} (versions)"), file_info, g);
        }
        assert_eq!(fivs.versions.len(), 1, "{what}: a legacy object has exactly one version");
        // the xl.meta Go writes when the legacy object is converted: the legacy version in a v2 container
        let mut xl = XlMetaV2::with_prefix(s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::Upstream); // the bytes Go writes carry the upstream prefix
        xl.load_or_convert(buffer).unwrap();
        let rust = xl.append_to(Vec::new()).unwrap();
        let go = hex::decode(s(d, "xlMetaHex")).unwrap();
        assert!(xl_meta_same(&rust, &go), "{what}: xl.meta bytes after conversion: {}", first_diff(&rust, &go));
    }
}

#[test]
fn legacy_xl_json_variants_and_invalid_documents_behave_like_go() {
    let v = vectors();
    for d in v["documents"].as_array().unwrap() {
        let name = s(d, "name");
        let buffer = s(d, "xlJson").as_bytes();
        let r = get_file_info(buffer, "bkt", "obj", "", FileInfoOpts::default());
        match d.get("error").and_then(|e| e.as_str()) {
            Some(error) => {
                let got = r.expect_err(&format!("{name}: Go rejects this document, Rust accepted it"));
                assert_eq!(got.to_string(), error, "{name}: error text");
            }
            None => {
                let file_info = r.unwrap_or_else(|e| panic!("{name}: Go accepts this document, Rust says {e}"));
                check_fi(name, &file_info, &d["fileInfo"]);
                let mut xl = XlMetaV2::with_prefix(s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::Upstream); // the bytes Go writes carry the upstream prefix
                xl.load_or_convert(buffer).unwrap();
                let rust = xl.append_to(Vec::new()).unwrap();
                let go = hex::decode(s(d, "xlMetaHex")).unwrap();
                assert!(xl_meta_same(&rust, &go), "{name}: xl.meta bytes: {}", first_diff(&rust, &go));
            }
        }
    }
}

/// canon decodes msgp and sorts map entries (Go map iteration order, and therefore the byte order of the metadata maps in
/// xl.meta, is random); nested msgp documents carried as bin (the versions in the xl.meta container) are decoded too.
fn canon(bytes: &[u8]) -> rmpv::Value {
    fn norm(v: rmpv::Value) -> rmpv::Value {
        match v {
            rmpv::Value::Map(m) => {
                let mut m: Vec<(rmpv::Value, rmpv::Value)> = m.into_iter().map(|(k, v)| (norm(k), norm(v))).collect();
                m.sort_by(|a, b| format!("{:?}", a.0).cmp(&format!("{:?}", b.0)));
                rmpv::Value::Map(m)
            }
            rmpv::Value::Array(a) => rmpv::Value::Array(a.into_iter().map(norm).collect()),
            rmpv::Value::Binary(b) => {
                // a bin may carry a whole msgp stream (the version list of the xl.meta container)
                let mut current = std::io::Cursor::new(&b[..]);
                let mut seq = Vec::new();
                while (current.position() as usize) < b.len() {
                    match rmpv::decode::read_value(&mut current) {
                        Ok(v) => seq.push(norm(v)),
                        Err(_) => {
                            seq.clear();
                            break;
                        }
                    }
                }
                if seq.iter().any(|v| matches!(v, rmpv::Value::Map(_) | rmpv::Value::Array(_))) {
                    rmpv::Value::Array(std::iter::once(rmpv::Value::String("bin".into())).chain(seq).collect())
                } else {
                    rmpv::Value::Binary(b)
                }
            }
            o => o,
        }
    }
    // the container: 4 byte magic + 4 byte format version, then the meta blob (bin) and its checksum, which covers the
    // map order and is therefore left out
    let mut current = std::io::Cursor::new(&bytes[8..]);
    norm(rmpv::decode::read_value(&mut current).expect("xl.meta blob"))
}

/// xl_meta_same: byte-identical, or identical once map order is ignored (what a Go run against itself also gives).
fn xl_meta_same(rust: &[u8], go: &[u8]) -> bool {
    rust == go || (rust.len() == go.len() && rust[..8] == go[..8] && canon(rust) == canon(go))
}

/// first_diff names the first differing byte of two buffers and shows both sides around it.
fn first_diff(rust: &[u8], go: &[u8]) -> String {
    let n = rust.iter().zip(go.iter()).position(|(x, y)| x != y).unwrap_or(rust.len().min(go.len()));
    let around = |b: &[u8]| hex::encode(&b[n.saturating_sub(24)..(n + 40).min(b.len())]);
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
    let v = vectors();
    for f in v["formatMigrate"].as_array().unwrap() {
        let name = s(f, "name");
        let drive = Drive::new(&name.replace(' ', "-"), s(f, "input"));
        let directory = drive.0.to_string_lossy().to_string();
        let r = format_erasure_migrate(&directory, &LegacyHost);
        match f.get("error").and_then(|e| e.as_str()) {
            Some(error) => {
                let got = r.expect_err(&format!("{name}: Go refuses this format.json"));
                let got = got.to_string().replace(&directory, "<drive>").replace('\\', "/");
                // the Go vector still carries the documentation URL of the reference build
                let want = error.replace('\\', "/").replace(concat!("https://si", "lo.pgsty.com/"), "https://s3.lite/docs/");
                assert_eq!(got, want, "{name}: error text");
                // a refused format.json is left untouched
                let disk = std::fs::read_to_string(drive.0.join(".minio.sys").join("format.json")).unwrap();
                assert_eq!(disk, s(f, "input"), "{name}: refused format.json must not be rewritten");
            }
            None => {
                let (data, _) = r.unwrap_or_else(|e| panic!("{name}: Go migrates this format.json, Rust says {e}"));
                assert_eq!(String::from_utf8(data).unwrap(), s(f, "output"), "{name}: migrated format.json");
                let disk = std::fs::read_to_string(drive.0.join(".minio.sys").join("format.json")).unwrap();
                assert_eq!(disk, s(f, "output"), "{name}: format.json on disk");
            }
        }
        // V2 -> V3 moves the nested multipart layout away (to tmp/.trash); nothing else touches it
        let moved = !drive.0.join(".minio.sys").join("multipart").join("bkt").join("obj").exists();
        assert_eq!(moved, f["multipartDirMovedAway"].as_bool().unwrap(), "{name}: multipart dir moved away");
    }
}

/// The pre-KV server config (.minio.sys/config/config.json of releases before 2020) as the real Go struct serverConfigV33
/// marshals it (scripts/go_oracle/go/zz_oracle_legacysys_test.go): readConfigWithoutMigrate must be able to decode it, or the
/// whole persisted configuration is silently re-initialised.
#[test]
fn legacy_config_json_v33_written_by_go_decodes() {
    let raw = include_str!("fixtures/go_legacy/config_v33.json");
    let mut v: serde_json::Value = serde_json::from_str(raw).unwrap();
    strip_json_nulls(&mut v);
    // find the sections that do not decode (the whole document fails with one message)
    let mut bad = Vec::new();
    for (k, val) in v.as_object().unwrap() {
        if k == "notify" {
            for (nk, nv) in val.as_object().unwrap() {
                let doc = serde_json::json!({"version": "33", "notify": {nk.clone(): nv.clone()}});
                if let Err(e) = serde_json::from_value::<ServerConfigV33>(doc) {
                    bad.push(format!("notify.{nk}: {e}"));
                }
            }
            continue;
        }
        let doc = serde_json::json!({"version": "33", k.clone(): val.clone()});
        if let Err(e) = serde_json::from_value::<ServerConfigV33>(doc) {
            bad.push(format!("{k}: {e}"));
        }
    }
    assert!(bad.is_empty(), "sections of the Go-written config.json that serverConfigV33 cannot decode: {bad:?}");
    let config: ServerConfigV33 = serde_json::from_value(v).unwrap_or_else(|e| panic!("serverConfigV33: {e}"));
    assert_eq!(config.version, "33");
    assert_eq!(config.region, "eu-west-1");
    assert_eq!(config.storage_class.standard.parity, 2);
    assert_eq!(config.storage_class.rrs.parity, 1);
    assert!(config.compression.enabled);
    assert_eq!(config.compression.extensions, vec![".txt".to_string(), ".log".to_string()]);
    assert_eq!(config.compression.mime_types, vec!["text/*".to_string(), "application/json".to_string()]);
    let hook = config.notify.webhook.get("legacy").expect("webhook target legacy");
    assert!(hook.enable);
    assert_eq!(hook.auth_token, "legacy-token");
}
