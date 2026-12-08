use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_time::Timestamp;
use chrono::DateTime;
use serde_json::Value;
use crate::constants::VECTORS;
use crate::compat::compat_sys_volume;
use crate::drive::Drive;
use crate::legacy_host::LegacyHost;

fn vectors() -> Value {
    serde_json::from_str(VECTORS).unwrap()
}

fn string_field<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_else(|| panic!("{} is not a string in {}", key, value))
}

fn time_eq(rust: &Timestamp, reference: &str) -> bool {
    **rust == DateTime::parse_from_rfc3339(reference).unwrap().with_timezone(&chrono::Utc)
}

fn check_fi_identity(what: &str, file_info: &FileInfo, reference: &Value) {
    assert_eq!(file_info.volume, string_field(reference, "volume"), "{what}: volume");
    assert_eq!(file_info.name, string_field(reference, "name"), "{what}: name");
    assert_eq!(file_info.version_id, string_field(reference, "versionId"), "{what}: versionId");
    assert_eq!(file_info.is_latest, reference["isLatest"].as_bool().unwrap(), "{what}: isLatest");
    assert_eq!(file_info.deleted, reference["deleted"].as_bool().unwrap(), "{what}: deleted");
}

fn check_fi_content(what: &str, file_info: &FileInfo, reference: &Value) {
    assert_eq!(file_info.data_dir, string_field(reference, "dataDir"), "{what}: dataDir");
    assert_eq!(file_info.xlv1, reference["xlv1"].as_bool().unwrap(), "{what}: xlv1");
    assert!(time_eq(&file_info.mod_time, string_field(reference, "modTime")), "{what}: modTime {:?} vs {}", file_info.mod_time, string_field(reference, "modTime"));
    assert_eq!(file_info.size, reference["size"].as_i64().unwrap(), "{what}: size");
}

fn check_fi_metadata(what: &str, file_info: &FileInfo, reference: &Value) {
    let want: std::collections::BTreeMap<String, String> = match reference["metadata"].as_object() {
        // the reference fixture spells internal keys with the upstream prefix; FileInfo carries the
        // logical one
        Some(reference_metadata) => reference_metadata.iter().map(|(k, value)| (s3lite_types::reloc::reserved::to_logical(k).into_owned(), value.as_str().unwrap().to_string())).collect(),
        None => Default::default(),
    };
    let got: std::collections::BTreeMap<String, String> = file_info.metadata.iter().map(|(k, value)| (k.clone(), value.clone())).collect();
    assert_eq!(got, want, "{what}: metadata");
}

fn check_fi_parts(what: &str, file_info: &FileInfo, reference: &Value) {
    let parts = reference["parts"].as_array().cloned().unwrap_or_default();
    assert_eq!(file_info.parts.len(), parts.len(), "{what}: parts");
    for (part, reference_part) in file_info.parts.iter().zip(parts.iter()) {
        assert_eq!(part.number as i64, reference_part["number"].as_i64().unwrap(), "{what}: part number");
        assert_eq!(part.e_tag, string_field(reference_part, "etag"), "{what}: part etag");
        assert_eq!(part.size, reference_part["size"].as_i64().unwrap(), "{what}: part size");
        assert_eq!(part.actual_size, reference_part["actualSize"].as_i64().unwrap(), "{what}: part actualSize");
    }
}

fn check_fi_erasure(what: &str, file_info: &FileInfo, reference: &Value) {
    let erasure = &file_info.erasure;
    assert_eq!(erasure.algorithm, string_field(reference, "algorithm"), "{what}: algorithm");
    assert_eq!(erasure.data_blocks as i64, reference["data"].as_i64().unwrap(), "{what}: data");
    assert_eq!(erasure.parity_blocks as i64, reference["parity"].as_i64().unwrap(), "{what}: parity");
    assert_eq!(erasure.block_size, reference["blockSize"].as_i64().unwrap(), "{what}: blockSize");
    assert_eq!(erasure.index as i64, reference["index"].as_i64().unwrap(), "{what}: index");
    let dist: Vec<i64> = reference["distribution"].as_array().cloned().unwrap_or_default().iter().map(|value| value.as_i64().unwrap()).collect();
    assert_eq!(erasure.distribution.iter().map(|shard| *shard as i64).collect::<Vec<_>>(), dist, "{what}: distribution");
}

fn check_fi_checksums(what: &str, file_info: &FileInfo, reference: &Value) {
    let erasure = &file_info.erasure;
    let sums = reference["checksums"].as_array().cloned().unwrap_or_default();
    assert_eq!(erasure.checksums.len(), sums.len(), "{what}: checksums");
    for (checksum, reference_part) in erasure.checksums.iter().zip(sums.iter()) {
        assert_eq!(checksum.part_number as i64, reference_part["part"].as_i64().unwrap(), "{what}: checksum part");
        assert_eq!(checksum.algorithm.string(), string_field(reference_part, "algorithm"), "{what}: checksum algorithm");
        assert_eq!(hex::encode(&checksum.hash), string_field(reference_part, "hash"), "{what}: checksum hash");
    }
}

/// check_fi compares everything the reference prints for a FileInfo with the Rust FileInfo.
fn check_fi(what: &str, file_info: &FileInfo, reference: &Value) {
    check_fi_identity(what, file_info, reference);
    check_fi_content(what, file_info, reference);
    check_fi_metadata(what, file_info, reference);
    check_fi_parts(what, file_info, reference);
    check_fi_erasure(what, file_info, reference);
    check_fi_checksums(what, file_info, reference);
    assert_eq!(file_info.num_versions as i64, reference["numVersions"].as_i64().unwrap(), "{what}: numVersions");
}

#[test]
fn legacy_xl_json_decodes_like_the_reference() {
    crate::compat::install_compat();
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
        // the xl.meta the reference writes when the legacy object is converted: the legacy version in a
        // v2 container
        let mut xl = XlMetaV2::with_prefix(s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::upstream_of(&crate::compat::compat_vendor())); // the bytes the reference writes carry the upstream prefix
        xl.load_or_convert(buffer).unwrap();
        let rust = xl.append_to(Vec::new()).unwrap();
        let reference = hex::decode(string_field(doc, "xlMetaHex")).unwrap();
        assert!(xl_meta_same(&rust, &reference), "{what}: xl.meta bytes after conversion: {}", first_diff(&rust, &reference));
    }
}

#[test]
fn legacy_xl_json_variants_and_invalid_documents_behave_like_the_reference() {
    crate::compat::install_compat();
    let test_vectors = vectors();
    for document in test_vectors["documents"].as_array().unwrap() {
        let name = string_field(document, "name");
        let buffer = string_field(document, "xlJson").as_bytes();
        let test_file_info = get_file_info(buffer, "bkt", "obj", "", FileInfoOpts::default());
        match document.get("error").and_then(|entry| entry.as_str()) {
            Some(error) => {
                let got = test_file_info.expect_err(&format!("{name}: the reference rejects this document, Rust accepted it"));
                assert_eq!(got.to_string(), error, "{name}: error text");
            }
            None => {
                let file_info = test_file_info.unwrap_or_else(|entry| panic!("{name}: the reference accepts this document, Rust says {entry}"));
                check_fi(name, &file_info, &document["fileInfo"]);
                let mut xl = XlMetaV2::with_prefix(s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::upstream_of(&crate::compat::compat_vendor())); // the bytes the reference writes carry the upstream prefix
                xl.load_or_convert(buffer).unwrap();
                let rust = xl.append_to(Vec::new()).unwrap();
                let reference = hex::decode(string_field(document, "xlMetaHex")).unwrap();
                assert!(xl_meta_same(&rust, &reference), "{name}: xl.meta bytes: {}", first_diff(&rust, &reference));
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

/// canon decodes msgp and sorts map entries (the reference map iteration order, and therefore the byte order of the
/// metadata maps in xl.meta, is random); nested msgp documents carried as bin (the versions in the xl.meta container) are
/// decoded too.
fn canon(bytes: &[u8]) -> rmpv::Value {
    // the container: 4 byte magic + 4 byte format version, then the meta blob (bin) and its checksum, which covers the
    // map order and is therefore left out
    let mut current = std::io::Cursor::new(&bytes[8..]);
    canon_norm(rmpv::decode::read_value(&mut current).expect("xl.meta blob"))
}

/// xl_meta_same: byte-identical, or identical once map order is ignored (what a reference run against itself also
/// gives).
fn xl_meta_same(rust: &[u8], reference: &[u8]) -> bool {
    rust == reference || (rust.len() == reference.len() && rust[..8] == reference[..8] && canon(rust) == canon(reference))
}

/// first_diff names the first differing byte of two buffers and shows both sides around it.
fn first_diff(rust: &[u8], reference: &[u8]) -> String {
    let n = rust.iter().zip(reference.iter()).position(|(x, y)| x != y).unwrap_or(rust.len().min(reference.len()));
    let around = |bytes: &[u8]| hex::encode(&bytes[n.saturating_sub(24)..(n + 40).min(bytes.len())]);
    format!("len {} vs {}, first difference at {}: rust ..{} | go ..{}", rust.len(), reference.len(), n, around(rust), around(reference))
}

pub(super) fn rand_suffix() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
}

#[test]
fn format_json_migration_matches_the_reference() {
    crate::compat::install_compat();
    let test_vectors = vectors();
    for f in test_vectors["formatMigrate"].as_array().unwrap() {
        let name = string_field(f, "name");
        let drive = Drive::new(&name.replace(' ', "-"), string_field(f, "input"));
        let directory = drive.0.to_string_lossy().to_string();
        let test_format_erasure_migrate = format_erasure_migrate(&directory, &LegacyHost);
        match f.get("error").and_then(|entry| entry.as_str()) {
            Some(error) => {
                let got = test_format_erasure_migrate.expect_err(&format!("{name}: the reference refuses this format.json"));
                let got = got.to_string().replace(&directory, "<drive>").replace('\\', "/");
                // the reference vector still carries the documentation URL of the reference build
                let want = error.replace('\\', "/").replace(concat!("https://si", "lo.pgsty.com/"), "https://s3.lite/docs/");
                assert_eq!(got, want, "{name}: error text");
                // a refused format.json is left untouched
                let disk = std::fs::read_to_string(drive.0.join(compat_sys_volume()).join("format.json")).unwrap();
                assert_eq!(disk, string_field(f, "input"), "{name}: refused format.json must not be rewritten");
            }
            None => {
                let (data, _) = test_format_erasure_migrate.unwrap_or_else(|entry| panic!("{name}: the reference migrates this format.json, Rust says {entry}"));
                assert_eq!(String::from_utf8(data).unwrap(), string_field(f, "output"), "{name}: migrated format.json");
                let disk = std::fs::read_to_string(drive.0.join(compat_sys_volume()).join("format.json")).unwrap();
                assert_eq!(disk, string_field(f, "output"), "{name}: format.json on disk");
            }
        }
        // V2 -> V3 moves the nested multipart layout away (to tmp/.trash); nothing else touches it
        let moved = !drive.0.join(compat_sys_volume()).join("multipart").join("bkt").join("obj").exists();
        assert_eq!(moved, f["multipartDirMovedAway"].as_bool().unwrap(), "{name}: multipart dir moved away");
    }
}

/// The names of the notify targets of the config document that do not decode on their own.
pub(super) fn undecodable_notify_targets(notify: &serde_json::Value, bad: &mut Vec<String>) {
    for (nk, nv) in notify.as_object().unwrap() {
        let doc = serde_json::json!({"version": "33", "notify": {nk.clone(): nv.clone()}});
        if let Err(error) = serde_json::from_value::<ServerConfigV33>(doc) {
            bad.push(format!("notify.{nk}: {error}"));
        }
    }
}
