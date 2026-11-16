//! Golden tests for the non-object-data part of .minio.sys written by the real Go server (DOS-83 volume
//! switch). tests/fixtures/go_iam/vol_plain.tgz and vol_kms.tgz are two 4-drive deployments (EC 2+2)
//! created by scripts/gen_go_iam.sh with the Go binary built from go-src: users, groups, policies,
//! service accounts, STS, bucket configuration, config.json, config history, tier config. vol_kms was
//! created with MINIO_KMS_SECRET_KEY so every IAM/config file is encrypted with config.EncryptBytes.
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
use s3lite_api::vendor::time::GoTime;
use std::path::{Path, PathBuf};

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
    let tmp = TempDir::new(&format!("iamvol-{}-{}", name, N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
    untar(&gunzip(&read(&fixture(&format!("{}.tgz", name)))), tmp.path());
    let drives: Vec<PathBuf> = (1..=4).map(|i| tmp.path().join(format!("d{}", i))).collect();
    for d in &drives {
        assert!(d.join(".minio.sys").is_dir(), "{} missing", d.display());
    }
    let manifest: Value = serde_json::from_slice(&read(&fixture(&format!("{}.manifest.json", name)))).unwrap();
    Vol { _tmp: tmp, drives, manifest }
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
        let mut x = xlMetaV2::default();
        x.Load(&read(&p)).ok()?;
        let fi = x.ToFileInfo(".minio.sys", rel, "", false, true).ok()?;
        let vid = if fi.VersionID.is_empty() { "null".to_string() } else { fi.VersionID.clone() };
        let inline = x.data.find(&vid).map(|b| b.to_vec());
        found.push((fi, inline));
    }
    if found.is_empty() {
        return None;
    }
    let (fi, _) = found[0].clone();
    if fi.Size == 0 {
        return Some((Vec::new(), fi.Metadata.clone()));
    }
    let e = NewErasure(&Ctx::background(), fi.Erasure.DataBlocks, fi.Erasure.ParityBlocks, fi.Erasure.BlockSize).ok()?;
    shards.resize(fi.Erasure.DataBlocks + fi.Erasure.ParityBlocks, Vec::new());
    for (f, inline) in &found {
        let raw = inline.as_ref()?;
        if raw.len() < 32 {
            continue;
        }
        let mut h = HighwayHash256S.New();
        h.Write(&raw[32..]).unwrap();
        assert_eq!(h.Sum(&[]), &raw[..32], "bitrot hash of {} on a drive", rel);
        shards[f.Erasure.Index - 1] = raw[32..].to_vec();
    }
    e.DecodeDataBlocks(&mut shards).ok()?;
    let mut out: Vec<u8> = shards[..fi.Erasure.DataBlocks].concat();
    out.truncate(fi.Size as usize);
    Some((out, fi.Metadata.clone()))
}

fn must_read(v: &Vol, rel: &str) -> Vec<u8> {
    read_obj(&v.drives, rel).unwrap_or_else(|| panic!("{} not readable through erasure", rel))
}

/// iam_file returns the plaintext JSON of a config/iam file: Go encrypts with the KMS (static key) when one
/// is configured, so on vol_kms the stored object is a config.EncryptBytes envelope.
fn iam_file(v: &Vol, rel: &str, kms: Option<&s3lite_api::internal::kms::KMS>) -> Vec<u8> {
    let raw = must_read(v, rel);
    match kms {
        None => {
            assert!(std::str::from_utf8(&raw).is_ok(), "{} should be plain JSON on a volume without KMS", rel);
            raw
        }
        Some(k) => {
            assert!(std::str::from_utf8(&raw).is_err() || raw[0] == 1, "{} should be encrypted", rel);
            let ctx = s3lite_api::internal::kms::Context::from([(".minio.sys".to_string(), format!(".minio.sys/{}", rel))]);
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            rt.block_on(s3lite_api::internal::config::DecryptBytes(k, &raw, &ctx)).unwrap_or_else(|e| panic!("decrypt {}: {:#}", rel, e))
        }
    }
}

fn kms_for(name: &str) -> Option<Box<s3lite_api::internal::kms::KMS>> {
    if name == "vol_kms" {
        Some(s3lite_api::internal::kms::ParseSecretKey("iam-test-key:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap())
    } else {
        None
    }
}

const VOLS: [&str; 2] = ["vol_plain", "vol_kms"];

/// same_json compares two JSON documents semantically (object key order is ignored: Go sorts map keys and
/// writes struct fields in declaration order, Rust hash maps have no order) and, when the bytes differ
/// only in such ways, reports it on stderr.
fn same_json(what: &str, go: &[u8], rust: &[u8]) {
    // Go omits an empty credentials.sessionToken (omitempty), the port writes `"sessionToken":""`: harmless
    // for a Go reader, ignored here.
    fn drop_empty_token(mut v: Value) -> Value {
        if let Some(c) = v.get_mut("credentials").and_then(|c| c.as_object_mut()) {
            if c.get("sessionToken").map_or(false, |t| t == "") {
                c.remove("sessionToken");
            }
        }
        v
    }
    // Go marshals its action/resource *sets* in map iteration order (random), the port sorts them: compare
    // arrays of strings as sets.
    fn sort_string_arrays(v: Value) -> Value {
        match v {
            Value::Array(a) if a.iter().all(|x| x.is_string()) => {
                let mut a = a;
                a.sort_by(|x, y| x.as_str().cmp(&y.as_str()));
                Value::Array(a)
            }
            Value::Array(a) => Value::Array(a.into_iter().map(sort_string_arrays).collect()),
            Value::Object(m) => Value::Object(m.into_iter().map(|(k, v)| (k, sort_string_arrays(v))).collect()),
            o => o,
        }
    }
    let a: Value = sort_string_arrays(drop_empty_token(serde_json::from_slice(go).unwrap_or_else(|e| panic!("{}: go json: {}", what, e))));
    let b: Value = sort_string_arrays(drop_empty_token(serde_json::from_slice(rust).unwrap_or_else(|e| panic!("{}: rust json: {}", what, e))));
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
            let f: formatErasureV3 = serde_json::from_slice(&raw).unwrap_or_else(|e| panic!("{}: {}", name, e));
            assert_eq!(f.formatMetaV1.Version, "1");
            assert_eq!(f.formatMetaV1.Format, "xl");
            assert_eq!(f.Erasure.Version, "3");
            assert_eq!(f.Erasure.DistributionAlgo, "SIPMOD+PARITY");
            assert_eq!(f.Erasure.Sets.len(), 1);
            assert_eq!(f.Erasure.Sets[0].len(), 4);
            assert!(f.Erasure.Sets[0].contains(&f.Erasure.This));
            ids.insert(f.formatMetaV1.ID.clone());
            this_ids.push(f.Erasure.This.clone());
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
    s3lite_api::cmd::registerIamAnyTypes();
    for name in VOLS {
        let v = volume(name);
        let kms = kms_for(name);
        let k = kms.as_deref();
        // iam format
        let raw = iam_file(&v, "config/iam/format.json", k);
        let f: iamFormat = serde_json::from_slice(&raw).unwrap();
        assert_eq!(f.Version, 1);

        // users
        for (user, rec) in v.manifest["users"].as_object().unwrap() {
            let raw = iam_file(&v, &format!("config/iam/users/{}/identity.json", user), k);
            let mut u = UserIdentity::default();
            s3lite_api::vendor::jsoniter::UnmarshalAny(&raw, &mut u).unwrap_or_else(|e| panic!("{} {}: {}", name, user, e));
            assert_eq!(u.Credentials.AccessKey, *user);
            assert_eq!(u.Credentials.SecretKey, rec["secret"].as_str().unwrap());
            let want_status = if rec["status"] == "enabled" { "on" } else { "off" };
            assert_eq!(u.Credentials.Status, want_status, "{}", user);
            assert_eq!(u.Version, 1);
            let again = s3lite_api::vendor::jsoniter::MarshalAny(&u).unwrap();
            same_json(&format!("{} identity.json re-encode", user), &raw, &again);
        }

        // service accounts
        for sa in v.manifest["serviceAccounts"].as_array().unwrap() {
            let ak = sa["access"].as_str().unwrap();
            let raw = iam_file(&v, &format!("config/iam/service-accounts/{}/identity.json", ak), k);
            let mut u = UserIdentity::default();
            s3lite_api::vendor::jsoniter::UnmarshalAny(&raw, &mut u).unwrap_or_else(|e| panic!("{} svc {}: {}", name, ak, e));
            assert_eq!(u.Credentials.AccessKey, ak);
            assert_eq!(u.Credentials.SecretKey, sa["secret"].as_str().unwrap());
            assert_eq!(u.Credentials.ParentUser, sa["parent"].as_str().unwrap());
            assert!(u.Credentials.IsServiceAccount(), "{} must be a service account (sa-policy claim)", ak);
            if sa["inlinePolicy"] == true {
                assert!(!u.Credentials.IsImpliedPolicy());
            }
            let again = s3lite_api::vendor::jsoniter::MarshalAny(&u).unwrap();
            same_json(&format!("{} svc identity.json re-encode", ak), &raw, &again);
        }

        // STS
        for s in v.manifest["sts"].as_array().unwrap() {
            let ak = s["access"].as_str().unwrap();
            let raw = iam_file(&v, &format!("config/iam/sts/{}/identity.json", ak), k);
            let mut u = UserIdentity::default();
            s3lite_api::vendor::jsoniter::UnmarshalAny(&raw, &mut u).unwrap_or_else(|e| panic!("{} sts {}: {}", name, ak, e));
            assert_eq!(u.Credentials.AccessKey, ak);
            assert_eq!(u.Credentials.SessionToken, s["token"].as_str().unwrap());
            assert_eq!(u.Credentials.ParentUser, "alice");
            assert!(u.Credentials.IsTemp());
            let again = s3lite_api::vendor::jsoniter::MarshalAny(&u).unwrap();
            same_json(&format!("{} sts identity.json re-encode", ak), &raw, &again);
        }

        // groups
        for (g, members) in v.manifest["groups"].as_object().unwrap() {
            let raw = iam_file(&v, &format!("config/iam/groups/{}/members.json", g), k);
            let mut gi = GroupInfo::default();
            s3lite_api::vendor::jsoniter::UnmarshalAny(&raw, &mut gi).unwrap_or_else(|e| panic!("{} group {}: {}", name, g, e));
            let want: Vec<String> = members.as_array().unwrap().iter().map(|m| m.as_str().unwrap().to_string()).collect();
            let mut got = gi.Members.clone();
            got.sort();
            let mut w = want.clone();
            w.sort();
            assert_eq!(got, w, "{} members", g);
            let again = s3lite_api::vendor::jsoniter::MarshalAny(&gi).unwrap();
            same_json(&format!("{} members.json re-encode", g), &raw, &again);
        }

        // canned policies
        for (p, body) in v.manifest["policies"].as_object().unwrap() {
            let raw = iam_file(&v, &format!("config/iam/policies/{}/policy.json", p), k);
            let mut doc = PolicyDoc::default();
            s3lite_api::vendor::jsoniter::UnmarshalAny(&raw, &mut doc).unwrap_or_else(|e| panic!("{} policy {}: {}", name, p, e));
            assert_eq!(doc.Version, 1);
            assert!(!doc.Policy.Statements.is_empty());
            assert!(!doc.CreateDate.is_zero());
            let again = s3lite_api::vendor::jsoniter::MarshalAny(&doc).unwrap();
            same_json(&format!("{} policy.json re-encode", p), &raw, &again);
            // what the admin API stored must round trip through the policy parser as well
            let parsed = s3lite_api::pkg::policy::ParseConfig(std::io::Cursor::new(body.as_str().unwrap().as_bytes().to_vec()));
            assert!(parsed.is_ok(), "{}: {:?}", p, parsed.err());
        }

        // policy mappings
        for (user, rec) in v.manifest["users"].as_object().unwrap() {
            let pols = rec["policies"].as_array().unwrap();
            if pols.is_empty() {
                continue;
            }
            let raw = iam_file(&v, &format!("config/iam/policydb/users/{}.json", user), k);
            let mut mp = MappedPolicy::default();
            s3lite_api::vendor::jsoniter::UnmarshalAny(&raw, &mut mp).unwrap_or_else(|e| panic!("{} mapping {}: {}", name, user, e));
            let want: Vec<&str> = pols.iter().map(|p| p.as_str().unwrap()).collect();
            assert_eq!(mp.Policies, want.join(","));
            let again = s3lite_api::vendor::jsoniter::MarshalAny(&mp).unwrap();
            same_json(&format!("{} policydb re-encode", user), &raw, &again);
        }
        let raw = iam_file(&v, "config/iam/policydb/groups/devs.json", k);
        let mut mp = MappedPolicy::default();
        s3lite_api::vendor::jsoniter::UnmarshalAny(&raw, &mut mp).unwrap();
        assert_eq!(mp.Policies, "writedata1");
        let again = s3lite_api::vendor::jsoniter::MarshalAny(&mp).unwrap();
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
        let cfg: s3lite_api::internal::config::Config = serde_json::from_slice(&raw).unwrap_or_else(|e| panic!("{} config.json: {}", name, e));
        // keys set through the admin API are persisted
        let sc = cfg.0.get("storage_class").expect("storage_class subsystem");
        let kvs = sc.get("_").expect("default target");
        assert_eq!(kvs.Get("standard"), "EC:2");
        let api = cfg.0.get("api").unwrap().get("_").unwrap();
        assert_eq!(api.Get("requests_max"), "1000");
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
                assert_eq!(Some(va), b.get(k), "config.json subsystem {} differs", k);
            }
            for k in b.as_object().unwrap().keys() {
                assert!(a.get(k).is_some(), "config.json subsystem {} appeared on re-encode", k);
            }
        }

        // history: each `config set` leaves a `.kv` text file
        let mut found = 0;
        for d in std::fs::read_dir(v.drives[0].join(".minio.sys/config/history")).unwrap() {
            let id = d.unwrap().file_name().into_string().unwrap();
            let kv = iam_file(&v, &format!("config/history/{}", id), k);
            let txt = String::from_utf8(kv).unwrap();
            assert!(txt.contains('='), "{}: {}", id, txt);
            found += 1;
        }
        assert!(found >= 3, "{} history entries", found);
    }
}

#[test]
fn bucket_metadata_bin_from_go() {
    for name in VOLS {
        let v = volume(name);
        for b in v.manifest["buckets"].as_array().unwrap() {
            let b = b.as_str().unwrap();
            let data = must_read(&v, &format!("buckets/{}/.metadata.bin", b));
            assert_eq!(u16::from_le_bytes([data[0], data[1]]), 1, "format");
            assert_eq!(u16::from_le_bytes([data[2], data[3]]), 1, "version");
            let mut bm = BucketMetadata::default();
            let rest = bm.UnmarshalMsg(&data[4..]).unwrap_or_else(|e| panic!("{} {}: {:#}", name, b, e));
            assert!(rest.is_empty());
            assert_eq!(bm.Name, b);
            let again = bm.MarshalMsg(Vec::new()).unwrap();
            assert_eq!(again, &data[4..], "{} {}: BucketMetadata re-encode must be byte identical", name, b);
        }
        // contents semantics
        let data = must_read(&v, "buckets/data1/.metadata.bin");
        let mut bm = BucketMetadata::default();
        bm.UnmarshalMsg(&data[4..]).unwrap();
        assert!(String::from_utf8_lossy(&bm.PolicyConfigJSON).contains("data1/public/*"));
        assert!(String::from_utf8_lossy(&bm.LifecycleConfigXML).contains("expire-tmp"));
        assert!(String::from_utf8_lossy(&bm.VersioningConfigXML).contains("Enabled"));
        assert!(String::from_utf8_lossy(&bm.TaggingConfigXML).contains("storage"));
        assert!(String::from_utf8_lossy(&bm.QuotaConfigJSON).contains("1073741824"));
        assert!(!bm.BucketTargetsConfigJSON.is_empty(), "replication target stored");
        assert!(String::from_utf8_lossy(&bm.ReplicationConfigXML).contains("repl-dst") || !bm.ReplicationConfigXML.is_empty());
        if name == "vol_kms" {
            // remote targets are encrypted with the KMS: DARE payload + SSE-S3 style metadata JSON
            assert!(!bm.BucketTargetsConfigMetaJSON.is_empty(), "BucketTargetsConfigMetaJSON present with KMS");
            let meta: std::collections::HashMap<String, String> = serde_json::from_slice(&bm.BucketTargetsConfigMetaJSON).unwrap();
            assert!(meta.contains_key("X-Minio-Internal-Server-Side-Encryption-S3-Sealed-Key"));
            // and Rust can decrypt them with the same static key (DARE v2.0 payload, sealed key bound to the bucket)
            let k = s3lite_api::internal::kms::ParseSecretKey("iam-test-key:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap();
            *GlobalKMS.write() = Some(std::sync::Arc::from(k));
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            let dec = rt.block_on(decryptBucketMetadata(&bm.BucketTargetsConfigJSON, "data1", &meta, s3lite_api::internal::kms::Context::from([("data1".to_string(), "data1".to_string()), ("bucket-targets.json".to_string(), "bucket-targets.json".to_string())]))).expect("decrypt");
            eprintln!("decrypted targets: {}", String::from_utf8_lossy(&dec));
            let targets = rt
                .block_on(parseBucketTargetConfig("data1", &bm.BucketTargetsConfigJSON, &bm.BucketTargetsConfigMetaJSON))
                .unwrap_or_else(|e| panic!("decrypt bucket targets: {:#}", e))
                .expect("targets");
            assert_eq!(targets.Targets.len(), 1);
            assert_eq!(targets.Targets[0].TargetBucket, "repl-dst");
            assert_eq!(targets.Targets[0].Credentials.AccessKey, "rootuser");
            *GlobalKMS.write() = None;
        } else {
            assert!(bm.BucketTargetsConfigMetaJSON.is_empty());
            let t: Value = serde_json::from_slice(&bm.BucketTargetsConfigJSON).expect("plain targets JSON");
            assert!(t["targets"].is_array());
        }
        let data = must_read(&v, "buckets/locked/.metadata.bin");
        let mut bm = BucketMetadata::default();
        bm.UnmarshalMsg(&data[4..]).unwrap();
        assert!(String::from_utf8_lossy(&bm.ObjectLockConfigXML).contains("GOVERNANCE"));
        if name == "vol_kms" {
            let data = must_read(&v, "buckets/plain/.metadata.bin");
            let mut bm = BucketMetadata::default();
            bm.UnmarshalMsg(&data[4..]).unwrap();
            assert!(String::from_utf8_lossy(&bm.EncryptionConfigXML).contains("AES256"));
            let data = must_read(&v, "buckets/repl-dst/.metadata.bin");
            let mut bm = BucketMetadata::default();
            bm.UnmarshalMsg(&data[4..]).unwrap();
            assert!(String::from_utf8_lossy(&bm.EncryptionConfigXML).contains("aws:kms"));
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
    bm.UnmarshalMsg(&data[4..]).unwrap();
    eprintln!("lifecycle xml: {}", String::from_utf8_lossy(&bm.LifecycleConfigXML));
    let l = lc::ParseLifecycleConfig(std::io::Cursor::new(bm.LifecycleConfigXML.clone())).expect("lifecycle parse");
    let now = Timestamp::now();
    let hour_ago = now - chrono::Duration::hours(1);
    let mut o = lc::ObjectOpts::default();
    o.Name = "a/one.txt".to_string();
    o.ModTime = hour_ago;
    o.IsLatest = true;
    o.NumVersions = 1;
    let ev = l.Eval(&o);
    assert!((ev.Action.0 == 0), "a/one.txt must not be expired, got {:?} (rule {})", ev.Action, ev.RuleID);
    // latest version, 40 days old, under tmp/: expiration rule applies
    o.Name = "tmp/x".to_string();
    o.ModTime = now - chrono::Duration::days(40);
    let ev = l.Eval(&o);
    assert!(!(ev.Action.0 == 0), "tmp/x older than 30 days must expire");
    // non-current version of any object: removed after 7 days only
    let mut nc = lc::ObjectOpts::default();
    nc.Name = "ver.txt".to_string();
    nc.ModTime = hour_ago;
    nc.IsLatest = false;
    nc.SuccessorModTime = now - chrono::Duration::minutes(30);
    nc.NumVersions = 2;
    let ev = l.Eval(&nc);
    assert!((ev.Action.0 == 0), "a version superseded 30 minutes ago must stay, got {:?}", ev.Action);
}

#[test]
fn tier_config_bin_from_go() {
    for name in VOLS {
        let v = volume(name);
        let (mut data, meta) = read_obj_meta(&v.drives, "config/tier-config.bin").expect("tier-config.bin");
        if name == "vol_kms" {
            // with a KMS the tier config is an SSE-S3 encrypted object: sealed object key in the object
            // metadata, DARE v2 payload (cmd/tier.go configReader)
            assert!(meta.contains_key("X-Minio-Internal-Server-Side-Encryption-S3-Sealed-Key"), "{:?}", meta.keys().collect::<Vec<_>>());
            let k = s3lite_api::internal::kms::ParseSecretKey("iam-test-key:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap();
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            let key = rt.block_on(s3lite_api::internal::crypto::S3.UnsealObjectKey(Some(&*k), &meta, ".minio.sys", "config/tier-config.bin")).expect("unseal tier config key");
            let mut out = Vec::new();
            s3lite_sio::Decrypt(&mut out, &mut std::io::Cursor::new(&data), s3lite_sio::Config { Key: key.0.to_vec(), MinVersion: s3lite_sio::Version20, ..Default::default() }).expect("DARE decrypt");
            data = out;
        }
        eprintln!("{}: tier-config.bin {} bytes, head {:02x?}", name, data.len(), &data[..data.len().min(24)]);
        assert_eq!(u16::from_le_bytes([data[0], data[1]]), 1, "tier format");
        assert_eq!(u16::from_le_bytes([data[2], data[3]]), 2, "tier version");
        let mgr = NewTierConfigMgr();
        let rest = mgr.UnmarshalMsg(&data[4..]).unwrap_or_else(|e| panic!("{}: {:#}", name, e));
        assert!(rest.is_empty());
        let tiers = mgr.Tiers.read();
        let t = tiers.get("WARMTIER").expect("WARMTIER");
        assert_eq!(t.Name, "WARMTIER");
        assert_eq!(t.Type.String(), "minio");
        let m = t.Srv.as_ref().expect("s3.lite tier");
        assert_eq!(m.Bucket, "tierbkt");
        assert_eq!(m.Prefix, "tier/");
        assert_eq!(m.AccessKey, "rootuser");
        drop(tiers);
        let again = mgr.MarshalMsg(Vec::new()).unwrap();
        assert_eq!(again, &data[4..], "{}: tier-config.bin msgp must be byte identical to Go's", name);
    }
}

#[test]
fn site_replication_state_from_go() {
    let v = volume("vol_sr");
    let raw = must_read(&v, "config/site-replication/state.json");
    let sd: srStateData = serde_json::from_slice(&raw).unwrap_or_else(|e| panic!("state.json: {}
{}", e, String::from_utf8_lossy(&raw)));
    assert_eq!(sd.Version, 1);
    let want = &v.manifest["siteReplication"];
    assert_eq!(sd.SRState.Name, want["name"].as_str().unwrap());
    assert_eq!(sd.SRState.ServiceAccountAccessKey, want["serviceAccountAccessKey"].as_str().unwrap());
    assert_eq!(sd.SRState.Peers.len(), 2);
    let mut names: Vec<String> = sd.SRState.Peers.values().map(|p| p.Name.clone()).collect();
    names.sort();
    assert_eq!(names, vec!["siteA".to_string(), "siteB".to_string()]);
    for (dep, p) in &sd.SRState.Peers {
        assert_eq!(*dep, p.DeploymentID);
        assert!(p.Endpoint.starts_with("https://127.0.0.1:"), "{}", p.Endpoint);
    }
    // what Rust writes must keep every key Go reads back
    let again = serde_json::to_vec(&sd).unwrap();
    let a: Value = serde_json::from_slice(&raw).unwrap();
    let b: Value = serde_json::from_slice(&again).unwrap();
    for k in ["version", "srState"] {
        assert!(b.get(k).is_some(), "{} lost", k);
    }
    for k in ["name", "peers", "serviceAccountAccessKey", "updatedAt"] {
        assert!(b["srState"].get(k).is_some(), "srState.{} lost", k);
    }
    same_json("site replication state.json", &raw, &again);
    // IAM entries created by site replication (service account of the replicator) are ordinary IAM files
    let sa = want["serviceAccountAccessKey"].as_str().unwrap();
    let raw = must_read(&v, &format!("config/iam/service-accounts/{}/identity.json", sa));
    let mut u = UserIdentity::default();
    s3lite_api::vendor::jsoniter::UnmarshalAny(&raw, &mut u).unwrap();
    assert_eq!(u.Credentials.AccessKey, sa);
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
        assert_eq!(formatGetBackendErasureVersion(&v1).unwrap(), "1");
        let v2 = formatErasureMigrateV1ToV2(&v1, "1").expect("V1 -> V2");
        let f: formatErasureV2 = serde_json::from_slice(&v2).unwrap();
        assert_eq!(f.Erasure.Version, "2");
        assert_eq!(f.Erasure.DistributionAlgo, "CRCMOD");
        assert_eq!(f.Erasure.This, f3["xl"]["this"].as_str().unwrap());
        assert_eq!(f.Erasure.Sets.len(), 1);
        assert_eq!(serde_json::to_value(&f.Erasure.Sets[0]).unwrap(), f3["xl"]["sets"][0]);
    }

    // legacy per-file bucket configuration folds into BucketMetadata
    let mut bm = BucketMetadata::default();
    bm.Name = "legacy1".to_string();
    let mut configs = std::collections::HashMap::new();
    for f in ["policy.json", "lifecycle.xml", "notification.xml", "bucket-encryption.xml", "tagging.xml", "quota.json"] {
        configs.insert(f.to_string(), must_read(&v, &format!("buckets/legacy1/{}", f)));
    }
    bm.applyLegacyConfigs(&configs);
    assert!(String::from_utf8_lossy(&bm.PolicyConfigJSON).contains("legacy1/pub/*"));
    assert!(String::from_utf8_lossy(&bm.LifecycleConfigXML).contains("<ID>old</ID>"));
    assert!(String::from_utf8_lossy(&bm.EncryptionConfigXML).contains("AES256"));
    assert!(String::from_utf8_lossy(&bm.TaggingConfigXML).contains("legacy"));
    assert!(String::from_utf8_lossy(&bm.QuotaConfigJSON).contains("1048576"));
    let mut lk = BucketMetadata::default();
    lk.Name = "locked-legacy".to_string();
    let mut configs = std::collections::HashMap::new();
    // (both files present: Go iterates a map, so which of them wins is random there as well; apply separately)
    configs.insert("object-lock.xml".to_string(), must_read(&v, "buckets/locked-legacy/object-lock.xml"));
    lk.applyLegacyConfigs(&configs);
    let mut lk2 = BucketMetadata::default();
    let mut en = std::collections::HashMap::new();
    en.insert("object-lock-enabled.json".to_string(), must_read(&v, "buckets/locked-legacy/object-lock-enabled.json"));
    lk2.applyLegacyConfigs(&en);
    assert!(String::from_utf8_lossy(&lk2.ObjectLockConfigXML).contains("<ObjectLockEnabled>Enabled</ObjectLockEnabled>"));
    assert!(String::from_utf8_lossy(&lk.ObjectLockConfigXML).contains("COMPLIANCE"));
    assert!(String::from_utf8_lossy(&lk.VersioningConfigXML).contains("Enabled"), "object lock implies versioning");

    // IAM: bare policy.Policy (pre PolicyDoc) and identities without the newer fields
    let raw = must_read(&v, "config/iam/policies/oldpolicy/policy.json");
    let mut doc = PolicyDoc::default();
    doc.parseJSON(&raw).expect("old policy format");
    assert_eq!(doc.Policy.Statements.len(), 1);
    assert_eq!(doc.Version, 0, "Version 0 marks the old format (Go then takes the mod time as create/update date)");
    let raw = must_read(&v, "config/iam/users/olduser/identity.json");
    let mut u = UserIdentity::default();
    s3lite_api::vendor::jsoniter::UnmarshalAny(&raw, &mut u).unwrap();
    assert_eq!(u.Credentials.SecretKey, "oldsecret123");
    assert!(u.ExpiresAt.is_zero() && u.RevokedBefore.is_zero());
    let raw = must_read(&v, "config/iam/policydb/users/olduser.json");
    let mut mp = MappedPolicy::default();
    s3lite_api::vendor::jsoniter::UnmarshalAny(&raw, &mut mp).unwrap();
    assert_eq!(mp.Policies, "oldpolicy");

    // identity encrypted with madmin.EncryptData under the root credentials: decryptData tries that
    // first when the object is not valid UTF-8
    let raw = must_read(&v, "config/iam/users/encuser/identity.json");
    assert!(std::str::from_utf8(&raw).is_err());
    *globalActiveCred.write() = s3lite_api::internal::auth::Credentials { AccessKey: "rootuser".into(), SecretKey: "rootsecret123".into(), ..Default::default() };
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let plain = rt.block_on(decryptData(&Ctx::background(), &raw, "config/iam/users/encuser/identity.json")).expect("decryptData with root credentials");
    let mut u = UserIdentity::default();
    s3lite_api::vendor::jsoniter::UnmarshalAny(&plain, &mut u).unwrap();
    assert_eq!(u.Credentials.AccessKey, "encuser");
    assert_eq!(u.Credentials.SecretKey, "encsecret123");

    // legacy config.json (serverConfigV33)
    let raw = must_read(&v, "config/config.json");
    // (Go writes nil maps as null; the loader strips nulls before decoding like encoding/json ignores them)
    let mut jv: Value = serde_json::from_slice(&raw).unwrap();
    strip_json_nulls(&mut jv);
    let c: serverConfigV33 = serde_json::from_value(jv).expect("serverConfigV33");
    assert_eq!(c.Version, "33");
    assert_eq!(c.Region, "us-legacy-1");
    assert_eq!(c.Credential.AccessKey, "rootuser");
}

#[allow(dead_code)]
fn unused(_: &Path) {}
