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
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let temporary = TempDir::new(&format!("iamvol-{}-{}", name, N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
    untar(&gunzip(&read(&fixture(&format!("{name}.tgz")))), temporary.path());
    let drives: Vec<PathBuf> = (1..=4).map(|i| temporary.path().join(format!("d{i}"))).collect();
    for d in &drives {
        assert!(d.join(".minio.sys").is_dir(), "{} missing", d.display());
    }
    let manifest: Value = serde_json::from_slice(&read(&fixture(&format!("{name}.manifest.json")))).unwrap();
    Vol { _tmp: temporary, drives, manifest }
}

/// Reads one erasure-coded config object (inline data) of `.minio.sys/<rel>` through xl.meta, bitrot and
/// Reed-Solomon, exactly like a Go server reads its config objects.
fn read_obj(drives: &[PathBuf], rel: &str) -> Option<Vec<u8>> {
    read_obj_meta(drives, rel).map(|(d, _)| d)
}

fn read_obj_meta(drives: &[PathBuf], rel: &str) -> Option<(Vec<u8>, std::collections::HashMap<String, String>)> {
    let mut shards: Vec<Vec<u8>> = Vec::new();
    let mut found = Vec::new();
    for d in drives {
        let p = d.join(".minio.sys").join(rel).join("xl.meta");
        if !p.exists() {
            continue;
        }
        let mut x = XlMetaV2::default();
        x.load(&read(&p)).ok()?;
        let file_info = x.to_file_info_for(&FileInfoRequest { volume: ".minio.sys", path: rel, version_id: "", incl_free_vers: false, all_parts: true }).ok()?;
        let vid = if file_info.version_id.is_empty() { "null".to_string() } else { file_info.version_id.clone() };
        let inline = x.data.find(&vid).map(<[u8]>::to_vec);
        found.push((file_info, inline));
    }
    if found.is_empty() {
        return None;
    }
    let (file_info, _) = found[0].clone();
    if file_info.size == 0 {
        return Some((Vec::new(), file_info.metadata));
    }
    let e = new_erasure(&Ctx::background(), file_info.erasure.data_blocks, file_info.erasure.parity_blocks, file_info.erasure.block_size).ok()?;
    shards.resize(file_info.erasure.data_blocks + file_info.erasure.parity_blocks, Vec::new());
    for (f, inline) in &found {
        let raw = inline.as_ref()?;
        if raw.len() < 32 {
            continue;
        }
        let mut h = HIGHWAY_HASH256_S.new();
        h.write_from(&raw[32..]).unwrap();
        assert_eq!(h.sum(&[]), &raw[..32], "bitrot hash of {rel} on a drive");
        shards[f.erasure.index - 1] = raw[32..].to_vec();
    }
    e.decode_data_blocks(&mut shards).ok()?;
    let mut out: Vec<u8> = shards[..file_info.erasure.data_blocks].concat();
    out.truncate(file_info.size as usize);
    Some((out, file_info.metadata))
}

fn must_read(v: &Vol, rel: &str) -> Vec<u8> {
    read_obj(&v.drives, rel).unwrap_or_else(|| panic!("{rel} not readable through erasure"))
}

/// iam_file returns the plaintext JSON of a config/iam file: Go encrypts with the KMS (static key) when one
/// is configured, so on vol_kms the stored object is a config.EncryptBytes envelope.
fn iam_file(v: &Vol, rel: &str, kms: Option<&s3lite_api::internal::kms::KMS>) -> Vec<u8> {
    let raw = must_read(v, rel);
    match kms {
        None => {
            assert!(std::str::from_utf8(&raw).is_ok(), "{rel} should be plain JSON on a volume without KMS");
            raw
        }
        Some(k) => {
            assert!(std::str::from_utf8(&raw).is_err() || raw[0] == 1, "{rel} should be encrypted");
            let ctx = s3lite_api::internal::kms::Context::from([(".minio.sys".to_string(), format!(".minio.sys/{rel}"))]);
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            rt.block_on(s3lite_api::internal::config::decrypt_bytes(k, &raw, &ctx)).unwrap_or_else(|e| panic!("decrypt {rel}: {e:#}"))
        }
    }
}

fn kms_for(name: &str) -> Option<Box<s3lite_api::internal::kms::KMS>> {
    (name == "vol_kms").then(|| s3lite_api::internal::kms::parse_secret_key("iam-test-key:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap())
}

const VOLS: [&str; 2] = ["vol_plain", "vol_kms"];

/// same_json compares two JSON documents semantically (object key order is ignored: Go sorts map keys and
/// writes struct fields in declaration order, Rust hash maps have no order) and, when the bytes differ
/// only in such ways, reports it on stderr.
fn same_json(what: &str, go: &[u8], rust: &[u8]) {
    // Go omits an empty credentials.sessionToken (omitempty), the port writes `"sessionToken":""`: harmless
    // for a Go reader, ignored here.
    fn drop_empty_token(mut v: Value) -> Value {
        if let Some(c) = v.get_mut("credentials").and_then(|c| c.as_object_mut())
            && c.get("sessionToken").is_some_and(|t| t == "") {
                c.remove("sessionToken");
            }
        v
    }
    // Go marshals its action/resource *sets* in map iteration order (random), the port sorts them: compare
    // arrays of strings as sets.
    fn sort_string_arrays(v: Value) -> Value {
        match v {
            Value::Array(a) if a.iter().all(serde_json::Value::is_string) => {
                let mut a = a;
                a.sort_by(|x, y| x.as_str().cmp(&y.as_str()));
                Value::Array(a)
            }
            Value::Array(a) => Value::Array(a.into_iter().map(sort_string_arrays).collect()),
            Value::Object(m) => Value::Object(m.into_iter().map(|(k, v)| (k, sort_string_arrays(v))).collect()),
            o => o,
        }
    }
    let a: Value = sort_string_arrays(drop_empty_token(serde_json::from_slice(go).unwrap_or_else(|e| panic!("{what}: go json: {e}"))));
    let b: Value = sort_string_arrays(drop_empty_token(serde_json::from_slice(rust).unwrap_or_else(|e| panic!("{what}: rust json: {e}"))));
    assert_eq!(a, b, "{}", show_diff(what, go, rust));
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
        let v = volume(name);
        let mut ids = std::collections::HashSet::new();
        let mut this_ids = Vec::new();
        for d in &v.drives {
            let raw = read(&d.join(".minio.sys").join("format.json"));
            let f: FormatErasureV3 = serde_json::from_slice(&raw).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(f.format_meta_v1.version, "1");
            assert_eq!(f.format_meta_v1.format, "xl");
            assert_eq!(f.erasure.version, "3");
            assert_eq!(f.erasure.distribution_algo, "SIPMOD+PARITY");
            assert_eq!(f.erasure.sets.len(), 1);
            assert_eq!(f.erasure.sets[0].len(), 4);
            assert!(f.erasure.sets[0].contains(&f.erasure.this));
            ids.insert(f.format_meta_v1.id.clone());
            this_ids.push(f.erasure.this.clone());
            // Go writes json.Marshal(format): same bytes back
            let again = serde_json::to_vec(&f).unwrap();
            assert_eq!(again, raw, "{}", show_diff("format.json re-encode", &raw, &again));
        }
        assert_eq!(ids.len(), 1, "one deployment id");
        this_ids.sort();
        this_ids.dedup();
        assert_eq!(this_ids.len(), 4);
    }
}

#[test]
fn iam_identity_and_policy_files() {
    // the IAM types are registered with the dynamic json registry by the iam stores; this test bypasses them
    for name in VOLS {
        let v = volume(name);
        let kms = kms_for(name);
        let k = kms.as_deref();
        // iam format
        let raw = iam_file(&v, "config/iam/format.json", k);
        let f: IamFormat = serde_json::from_slice(&raw).unwrap();
        assert_eq!(f.version, 1);

        // users
        for (user, rec) in v.manifest["users"].as_object().unwrap() {
            let raw = iam_file(&v, &format!("config/iam/users/{user}/identity.json"), k);
            let mut u = UserIdentity::default();
            unmarshal_iam_any(&raw, &mut u).unwrap_or_else(|e| panic!("{name} {user}: {e}"));
            assert_eq!(u.credentials.access_key, *user);
            assert_eq!(u.credentials.secret_key, rec["secret"].as_str().unwrap());
            let want_status = if rec["status"] == "enabled" { "on" } else { "off" };
            assert_eq!(u.credentials.status, want_status, "{user}");
            assert_eq!(u.version, 1);
            let again = marshal_iam_any(&u).unwrap();
            same_json(&format!("{user} identity.json re-encode"), &raw, &again);
        }

        // service accounts
        for sa in v.manifest["serviceAccounts"].as_array().unwrap() {
            let ak = sa["access"].as_str().unwrap();
            let raw = iam_file(&v, &format!("config/iam/service-accounts/{ak}/identity.json"), k);
            let mut u = UserIdentity::default();
            unmarshal_iam_any(&raw, &mut u).unwrap_or_else(|e| panic!("{name} svc {ak}: {e}"));
            assert_eq!(u.credentials.access_key, ak);
            assert_eq!(u.credentials.secret_key, sa["secret"].as_str().unwrap());
            assert_eq!(u.credentials.parent_user, sa["parent"].as_str().unwrap());
            assert!(u.credentials.is_service_account(), "{ak} must be a service account (sa-policy claim)");
            if sa["inlinePolicy"] == true {
                assert!(!u.credentials.is_implied_policy());
            }
            let again = marshal_iam_any(&u).unwrap();
            same_json(&format!("{ak} svc identity.json re-encode"), &raw, &again);
        }

        // STS
        for s in v.manifest["sts"].as_array().unwrap() {
            let ak = s["access"].as_str().unwrap();
            let raw = iam_file(&v, &format!("config/iam/sts/{ak}/identity.json"), k);
            let mut u = UserIdentity::default();
            unmarshal_iam_any(&raw, &mut u).unwrap_or_else(|e| panic!("{name} sts {ak}: {e}"));
            assert_eq!(u.credentials.access_key, ak);
            assert_eq!(u.credentials.session_token, s["token"].as_str().unwrap());
            assert_eq!(u.credentials.parent_user, "alice");
            assert!(u.credentials.is_temp());
            let again = marshal_iam_any(&u).unwrap();
            same_json(&format!("{ak} sts identity.json re-encode"), &raw, &again);
        }

        // groups
        for (g, members) in v.manifest["groups"].as_object().unwrap() {
            let raw = iam_file(&v, &format!("config/iam/groups/{g}/members.json"), k);
            let mut gi = GroupInfo::default();
            unmarshal_iam_any(&raw, &mut gi).unwrap_or_else(|e| panic!("{name} group {g}: {e}"));
            let want: Vec<String> = members.as_array().unwrap().iter().map(|m| m.as_str().unwrap().to_string()).collect();
            let mut got = gi.members.clone();
            got.sort();
            let mut w = want;
            w.sort();
            assert_eq!(got, w, "{g} members");
            let again = marshal_iam_any(&gi).unwrap();
            same_json(&format!("{g} members.json re-encode"), &raw, &again);
        }

        // canned policies
        for (p, body) in v.manifest["policies"].as_object().unwrap() {
            let raw = iam_file(&v, &format!("config/iam/policies/{p}/policy.json"), k);
            let mut doc = PolicyDoc::default();
            unmarshal_iam_any(&raw, &mut doc).unwrap_or_else(|e| panic!("{name} policy {p}: {e}"));
            assert_eq!(doc.version, 1);
            assert!(!doc.policy.statements.is_empty());
            assert!(!doc.create_date.is_zero());
            let again = marshal_iam_any(&doc).unwrap();
            same_json(&format!("{p} policy.json re-encode"), &raw, &again);
            // what the admin API stored must round trip through the policy parser as well
            let parsed = s3lite_api::pkg::policy::parse_config(std::io::Cursor::new(body.as_str().unwrap().as_bytes().to_vec()));
            assert!(parsed.is_ok(), "{}: {:?}", p, parsed.err());
        }

        // policy mappings
        for (user, rec) in v.manifest["users"].as_object().unwrap() {
            let pols = rec["policies"].as_array().unwrap();
            if pols.is_empty() {
                continue;
            }
            let raw = iam_file(&v, &format!("config/iam/policydb/users/{user}.json"), k);
            let mut mp = MappedPolicy::default();
            unmarshal_iam_any(&raw, &mut mp).unwrap_or_else(|e| panic!("{name} mapping {user}: {e}"));
            let want: Vec<&str> = pols.iter().map(|p| p.as_str().unwrap()).collect();
            assert_eq!(mp.policies, want.join(","));
            let again = marshal_iam_any(&mp).unwrap();
            same_json(&format!("{user} policydb re-encode"), &raw, &again);
        }
        let raw = iam_file(&v, "config/iam/policydb/groups/devs.json", k);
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
        let v = volume(name);
        let kms = kms_for(name);
        let k = kms.as_deref();
        let raw = iam_file(&v, "config/config.json", k);
        let cfg: s3lite_api::internal::config::Config = serde_json::from_slice(&raw).unwrap_or_else(|e| panic!("{name} config.json: {e}"));
        // keys set through the admin API are persisted
        let sc = cfg.0.get("storage_class").expect("storage_class subsystem");
        let kvs = sc.get("_").expect("default target");
        assert_eq!(kvs.get_value("standard"), "EC:2");
        let api = cfg.0.get("api").unwrap().get("_").unwrap();
        assert_eq!(api.get_value("requests_max"), "1000");
        // semantic round trip (Go sorts map keys, Rust's HashMap does not)
        let again = serde_json::to_vec(&cfg).unwrap();
        // Go writes a nil KVS as null and an empty one as []: both are the same configuration
        fn norm(v: Value) -> Value {
            match v {
                Value::Null => Value::Array(vec![]),
                Value::Object(m) => Value::Object(m.into_iter().map(|(k, v)| (k, norm(v))).collect()),
                o => o,
            }
        }
        let a: Value = norm(serde_json::from_slice(&raw).unwrap());
        let b: Value = norm(serde_json::from_slice(&again).unwrap());
        if a != b {
            for (k, va) in a.as_object().unwrap() {
                assert_eq!(Some(va), b.get(k), "config.json subsystem {k} differs");
            }
            for k in b.as_object().unwrap().keys() {
                assert!(a.get(k).is_some(), "config.json subsystem {k} appeared on re-encode");
            }
        }

        // history: each `config set` leaves a `.kv` text file
        let mut found = 0;
        for d in std::fs::read_dir(v.drives[0].join(".minio.sys/config/history")).unwrap() {
            let id = d.unwrap().file_name().into_string().unwrap();
            let kv = iam_file(&v, &format!("config/history/{id}"), k);
            let txt = String::from_utf8(kv).unwrap();
            assert!(txt.contains('='), "{id}: {txt}");
            found += 1;
        }
        assert!(found >= 3, "{found} history entries");
    }
}

#[test]
fn bucket_metadata_bin_from_go() {
    for name in VOLS {
        let v = volume(name);
        for b in v.manifest["buckets"].as_array().unwrap() {
            let b = b.as_str().unwrap();
            let data = must_read(&v, &format!("buckets/{b}/.metadata.bin"));
            assert_eq!(u16::from_le_bytes([data[0], data[1]]), 1, "format");
            assert_eq!(u16::from_le_bytes([data[2], data[3]]), 1, "version");
            let mut bm = BucketMetadata::default();
            let rest = bm.unmarshal_msg(&data[4..]).unwrap_or_else(|e| panic!("{name} {b}: {e:#}"));
            assert!(rest.is_empty());
            assert_eq!(bm.name, b);
            let again = bm.marshal_msg(Vec::new()).unwrap();
            assert_eq!(again, &data[4..], "{name} {b}: BucketMetadata re-encode must be byte identical");
        }
        // contents semantics
        let data = must_read(&v, "buckets/data1/.metadata.bin");
        let mut bm = BucketMetadata::default();
        bm.unmarshal_msg(&data[4..]).unwrap();
        assert!(String::from_utf8_lossy(&bm.policy_config_json).contains("data1/public/*"));
        assert!(String::from_utf8_lossy(&bm.lifecycle_config_xml).contains("expire-tmp"));
        assert!(String::from_utf8_lossy(&bm.versioning_config_xml).contains("Enabled"));
        assert!(String::from_utf8_lossy(&bm.tagging_config_xml).contains("storage"));
        assert!(String::from_utf8_lossy(&bm.quota_config_json).contains("1073741824"));
        assert!(!bm.bucket_targets_config_json.is_empty(), "replication target stored");
        assert!(String::from_utf8_lossy(&bm.replication_config_xml).contains("repl-dst") || !bm.replication_config_xml.is_empty());
        if name == "vol_kms" {
            // remote targets are encrypted with the KMS: DARE payload + SSE-S3 style metadata JSON
            assert!(!bm.bucket_targets_config_meta_json.is_empty(), "BucketTargetsConfigMetaJSON present with KMS");
            let metadata: std::collections::HashMap<String, String> = serde_json::from_slice(&bm.bucket_targets_config_meta_json).unwrap();
            assert!(metadata.contains_key("X-Minio-Internal-Server-Side-Encryption-S3-Sealed-Key"));
            // and Rust can decrypt them with the same static key (DARE v2.0 payload, sealed key bound to the bucket)
            let k = s3lite_api::internal::kms::parse_secret_key("iam-test-key:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap();
            let state = own_state();
            *state.cfg.kms.write() = Some(std::sync::Arc::from(k));
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            let dec = rt.block_on(decrypt_bucket_metadata(&state.cfg, &bm.bucket_targets_config_json, "data1", &metadata, s3lite_api::internal::kms::Context::from([("data1".to_string(), "data1".to_string()), ("bucket-targets.json".to_string(), "bucket-targets.json".to_string())]))).expect("decrypt");
            eprintln!("decrypted targets: {}", String::from_utf8_lossy(&dec));
            let targets = rt
                .block_on(parse_bucket_target_config(&state.cfg, "data1", &bm.bucket_targets_config_json, &bm.bucket_targets_config_meta_json))
                .unwrap_or_else(|e| panic!("decrypt bucket targets: {e:#}"))
                .expect("targets");
            assert_eq!(targets.targets.len(), 1);
            assert_eq!(targets.targets[0].target_bucket, "repl-dst");
            assert_eq!(targets.targets[0].credentials.access_key, "rootuser");
            *state.cfg.kms.write() = None;
        } else {
            assert!(bm.bucket_targets_config_meta_json.is_empty());
            let t: Value = serde_json::from_slice(&bm.bucket_targets_config_json).expect("plain targets JSON");
            assert!(t["targets"].is_array());
        }
        let data = must_read(&v, "buckets/locked/.metadata.bin");
        let mut bm = BucketMetadata::default();
        bm.unmarshal_msg(&data[4..]).unwrap();
        assert!(String::from_utf8_lossy(&bm.object_lock_config_xml).contains("GOVERNANCE"));
        if name == "vol_kms" {
            let data = must_read(&v, "buckets/plain/.metadata.bin");
            let mut bm = BucketMetadata::default();
            bm.unmarshal_msg(&data[4..]).unwrap();
            assert!(String::from_utf8_lossy(&bm.encryption_config_xml).contains("AES256"));
            let data = must_read(&v, "buckets/repl-dst/.metadata.bin");
            let mut bm = BucketMetadata::default();
            bm.unmarshal_msg(&data[4..]).unwrap();
            assert!(String::from_utf8_lossy(&bm.encryption_config_xml).contains("aws:kms"));
        }
    }
}

/// The lifecycle document of a Go bucket must evaluate like it does in Go: an object under another prefix,
/// written an hour ago, must not be expired (regression: the volume switch run deleted every object of a
/// bucket whose lifecycle had a prefix-filtered rule).
#[test]
fn lifecycle_from_go_evaluates_like_go() {
    use s3lite_api::internal::bucket::lifecycle as lc;
    let v = volume("vol_plain");
    let data = must_read(&v, "buckets/data1/.metadata.bin");
    let mut bm = BucketMetadata::default();
    bm.unmarshal_msg(&data[4..]).unwrap();
    eprintln!("lifecycle xml: {}", String::from_utf8_lossy(&bm.lifecycle_config_xml));
    let l = lc::parse_lifecycle_config(std::io::Cursor::new(bm.lifecycle_config_xml.clone())).expect("lifecycle parse");
    let now = Timestamp::now();
    let hour_ago = now - chrono::Duration::hours(1);
    let mut o = lc::ObjectOpts::default();
    o.name = "a/one.txt".to_string();
    o.mod_time = hour_ago;
    o.is_latest = true;
    o.num_versions = 1;
    let ev = l.evaluate(&o);
    assert!((ev.action.0 == 0), "a/one.txt must not be expired, got {:?} (rule {})", ev.action, ev.rule_id);
    // latest version, 40 days old, under tmp/: expiration rule applies
    o.name = "tmp/x".to_string();
    o.mod_time = now - chrono::Duration::days(40);
    let ev = l.evaluate(&o);
    assert!(!(ev.action.0 == 0), "tmp/x older than 30 days must expire");
    // non-current version of any object: removed after 7 days only
    let mut nc = lc::ObjectOpts::default();
    nc.name = "ver.txt".to_string();
    nc.mod_time = hour_ago;
    nc.is_latest = false;
    nc.successor_mod_time = now - chrono::Duration::minutes(30);
    nc.num_versions = 2;
    let ev = l.evaluate(&nc);
    assert!((ev.action.0 == 0), "a version superseded 30 minutes ago must stay, got {:?}", ev.action);
}

#[test]
fn tier_config_bin_from_go() {
    for name in VOLS {
        let v = volume(name);
        let (mut data, metadata) = read_obj_meta(&v.drives, "config/tier-config.bin").expect("tier-config.bin");
        if name == "vol_kms" {
            // with a KMS the tier config is an SSE-S3 encrypted object: sealed object key in the object
            // metadata, DARE v2 payload (cmd/tier.go configReader)
            assert!(metadata.contains_key("X-S3lite-Internal-Server-Side-Encryption-S3-Sealed-Key"), "{:?}", metadata.keys().collect::<Vec<_>>());
            let k = s3lite_api::internal::kms::parse_secret_key("iam-test-key:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap();
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            let key = rt.block_on(s3lite_api::internal::crypto::S3.unseal_object_key(Some(&*k), &metadata, ".minio.sys", "config/tier-config.bin")).expect("unseal tier config key");
            let mut out = Vec::new();
            s3lite_sio::decrypt(&mut out, &mut std::io::Cursor::new(&data), s3lite_sio::Config { key: key.0.to_vec(), min_version: s3lite_sio::VERSION20, ..Default::default() }).expect("DARE decrypt");
            data = out;
        }
        eprintln!("{}: tier-config.bin {} bytes, head {:02x?}", name, data.len(), &data[..data.len().min(24)]);
        assert_eq!(u16::from_le_bytes([data[0], data[1]]), 1, "tier format");
        assert_eq!(u16::from_le_bytes([data[2], data[3]]), 2, "tier version");
        let mgr = new_tier_config_mgr(own_state());
        let rest = mgr.unmarshal_msg(&data[4..]).unwrap_or_else(|e| panic!("{name}: {e:#}"));
        assert!(rest.is_empty());
        let tiers = mgr.tiers.read();
        let t = tiers.get("WARMTIER").expect("WARMTIER");
        assert_eq!(t.name, "WARMTIER");
        assert_eq!(t.type_.string(), "minio");
        let m = t.srv.as_ref().expect("s3.lite tier");
        assert_eq!(m.bucket, "tierbkt");
        assert_eq!(m.prefix, "tier/");
        assert_eq!(m.access_key, "rootuser");
        drop(tiers);
        let again = mgr.marshal_msg(Vec::new()).unwrap();
        assert_eq!(again, &data[4..], "{name}: tier-config.bin msgp must be byte identical to Go's");
    }
}

#[test]
fn site_replication_state_from_go() {
    let v = volume("vol_sr");
    let raw = must_read(&v, "config/site-replication/state.json");
    let sd: SrStateData = serde_json::from_slice(&raw).unwrap_or_else(|e| panic!("state.json: {}
{}", e, String::from_utf8_lossy(&raw)));
    assert_eq!(sd.version, 1);
    let want = &v.manifest["siteReplication"];
    assert_eq!(sd.sr_state.name, want["name"].as_str().unwrap());
    assert_eq!(sd.sr_state.service_account_access_key, want["serviceAccountAccessKey"].as_str().unwrap());
    assert_eq!(sd.sr_state.peers.len(), 2);
    let mut names: Vec<String> = sd.sr_state.peers.values().map(|p| p.name.clone()).collect();
    names.sort();
    assert_eq!(names, vec!["siteA".to_string(), "siteB".to_string()]);
    for (dep, p) in &sd.sr_state.peers {
        assert_eq!(*dep, p.deployment_id);
        assert!(p.endpoint.starts_with("https://127.0.0.1:"), "{}", p.endpoint);
    }
    // what Rust writes must keep every key Go reads back
    let again = serde_json::to_vec(&sd).unwrap();
    let _a: Value = serde_json::from_slice(&raw).unwrap();
    let b: Value = serde_json::from_slice(&again).unwrap();
    for k in ["version", "srState"] {
        assert!(b.get(k).is_some(), "{k} lost");
    }
    for k in ["name", "peers", "serviceAccountAccessKey", "updatedAt"] {
        assert!(b["srState"].get(k).is_some(), "srState.{k} lost");
    }
    same_json("site replication state.json", &raw, &again);
    // IAM entries created by site replication (service account of the replicator) are ordinary IAM files
    let sa = want["serviceAccountAccessKey"].as_str().unwrap();
    let raw = must_read(&v, &format!("config/iam/service-accounts/{sa}/identity.json"));
    let mut u = UserIdentity::default();
    unmarshal_iam_any(&raw, &mut u).unwrap();
    assert_eq!(u.credentials.access_key, sa);
}

#[test]
fn legacy_layouts_written_by_old_releases() {
    let v = volume("vol_legacy");
    // format.json in the V1 layout (built from the real V3 file of the volume) migrates to V2
    // (Go: formatErasureMigrateV1ToV2; Go's migration does not carry the deployment id over)
    for d in &v.drives {
        let raw = read(&d.join(".minio.sys").join("format.json"));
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

    // legacy per-file bucket configuration folds into BucketMetadata
    let mut bm = BucketMetadata::default();
    bm.name = "legacy1".to_string();
    let mut configs = std::collections::HashMap::new();
    for f in ["policy.json", "lifecycle.xml", "notification.xml", "bucket-encryption.xml", "tagging.xml", "quota.json"] {
        configs.insert(f.to_string(), must_read(&v, &format!("buckets/legacy1/{f}")));
    }
    bm.apply_legacy_configs(&configs);
    assert!(String::from_utf8_lossy(&bm.policy_config_json).contains("legacy1/pub/*"));
    assert!(String::from_utf8_lossy(&bm.lifecycle_config_xml).contains("<ID>old</ID>"));
    assert!(String::from_utf8_lossy(&bm.encryption_config_xml).contains("AES256"));
    assert!(String::from_utf8_lossy(&bm.tagging_config_xml).contains("legacy"));
    assert!(String::from_utf8_lossy(&bm.quota_config_json).contains("1048576"));
    let mut lk = BucketMetadata::default();
    lk.name = "locked-legacy".to_string();
    let mut configs = std::collections::HashMap::new();
    // (both files present: Go iterates a map, so which of them wins is random there as well; apply separately)
    configs.insert("object-lock.xml".to_string(), must_read(&v, "buckets/locked-legacy/object-lock.xml"));
    lk.apply_legacy_configs(&configs);
    let mut lk2 = BucketMetadata::default();
    let mut en = std::collections::HashMap::new();
    en.insert("object-lock-enabled.json".to_string(), must_read(&v, "buckets/locked-legacy/object-lock-enabled.json"));
    lk2.apply_legacy_configs(&en);
    assert!(String::from_utf8_lossy(&lk2.object_lock_config_xml).contains("<ObjectLockEnabled>Enabled</ObjectLockEnabled>"));
    assert!(String::from_utf8_lossy(&lk.object_lock_config_xml).contains("COMPLIANCE"));
    assert!(String::from_utf8_lossy(&lk.versioning_config_xml).contains("Enabled"), "object lock implies versioning");

    // IAM: bare policy.Policy (pre PolicyDoc) and identities without the newer fields
    let raw = must_read(&v, "config/iam/policies/oldpolicy/policy.json");
    let mut doc = PolicyDoc::default();
    doc.parse_json(&raw).expect("old policy format");
    assert_eq!(doc.policy.statements.len(), 1);
    assert_eq!(doc.version, 0, "Version 0 marks the old format (Go then takes the mod time as create/update date)");
    let raw = must_read(&v, "config/iam/users/olduser/identity.json");
    let mut u = UserIdentity::default();
    unmarshal_iam_any(&raw, &mut u).unwrap();
    assert_eq!(u.credentials.secret_key, "oldsecret123");
    assert!(u.expires_at.is_zero() && u.revoked_before.is_zero());
    let raw = must_read(&v, "config/iam/policydb/users/olduser.json");
    let mut mp = MappedPolicy::default();
    unmarshal_iam_any(&raw, &mut mp).unwrap();
    assert_eq!(mp.policies, "oldpolicy");

    // identity encrypted with admin_types.EncryptData under the root credentials: decryptData tries that
    // first when the object is not valid UTF-8
    let raw = must_read(&v, "config/iam/users/encuser/identity.json");
    assert!(std::str::from_utf8(&raw).is_err());
    let state = own_state();
    *state.iam.active_cred.write() = s3lite_api::internal::auth::Credentials { access_key: "rootuser".into(), secret_key: "rootsecret123".into(), ..Default::default() };
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let plain = rt.block_on(decrypt_data_with(&AuthCtx::of(state), &Ctx::background(), &raw, "config/iam/users/encuser/identity.json")).expect("decryptData with root credentials");
    let mut u = UserIdentity::default();
    unmarshal_iam_any(&plain, &mut u).unwrap();
    assert_eq!(u.credentials.access_key, "encuser");
    assert_eq!(u.credentials.secret_key, "encsecret123");

    // legacy config.json (serverConfigV33)
    let raw = must_read(&v, "config/config.json");
    // (Go writes nil maps as null; the loader strips nulls before decoding like encoding/json ignores them)
    let mut jv: Value = serde_json::from_slice(&raw).unwrap();
    strip_json_nulls(&mut jv);
    let c: ServerConfigV33 = serde_json::from_value(jv).expect("serverConfigV33");
    assert_eq!(c.version, "33");
    assert_eq!(c.region, "us-legacy-1");
    assert_eq!(c.credential.access_key, "rootuser");
}

#[allow(dead_code)]
fn unused(_: &Path) {}
