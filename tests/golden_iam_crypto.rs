//! Golden tests for the encryption layers of .minio.sys (DOS-83 volume switch):
//!   * the password protected payload reader DecryptData (argon2id|pbkdf2 + AES-256-GCM|ChaCha20-Poly1305 over sio-go STREAM),
//!     used for IAM files written under an older root secret;
//!   * config.EncryptBytes/DecryptBytes (builtin static-key KMS), used for IAM/config/history files when
//!     S3LITE_KMS_SECRET_KEY / KES is configured;
//!   * builtin KMS data keys, object key sealing, SSE-S3 metadata (internal/crypto).
//! Every ciphertext in tests/fixtures/go_iam/crypto_vectors.json was produced by the real Go code
//! (scripts/gen_go_iam.sh crypto). The test also writes what Rust produces into
//! $GOLDEN_RUST_OUT/rust_out.json so the Go program can decrypt it (scripts/gen_go_iam.sh checkcrypto).
use serde::{Deserialize, Serialize};
use s3lite_api::internal::config as iamcfg;
use s3lite_api::internal::crypto;
use s3lite_api::internal::kms;
use std::collections::HashMap;
use std::path::PathBuf;

mod b64 {
    use base64::Engine as _;
    pub fn ser<S: serde::Serializer>(v: &Vec<u8>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(v))
    }
    pub fn de<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        use serde::Deserialize;
        let s = Option::<String>::deserialize(deserializer)?.unwrap_or_default();
        base64::engine::general_purpose::STANDARD.decode(s.as_bytes()).map_err(serde::de::Error::custom)
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Vectors {
    #[serde(rename = "rootCred")]
    root_cred: String,
    plain: String,
    #[serde(rename = "kmsSecretKey")]
    kms_secret_key: String,
    #[serde(rename = "iamObjPath")]
    iam_obj_path: String,
    #[serde(rename = "madminAES")]
    #[serde(deserialize_with = "b64::de")]
    madmin_aes: Vec<u8>,
    #[serde(rename = "madminChaCha")]
    #[serde(deserialize_with = "b64::de")]
    madmin_cha_cha: Vec<u8>,
    #[serde(rename = "madminPBKDF2")]
    #[serde(deserialize_with = "b64::de")]
    madmin_pbkdf2: Vec<u8>,
    #[serde(rename = "madminBig")]
    #[serde(deserialize_with = "b64::de")]
    madmin_big: Vec<u8>,
    #[serde(rename = "configEnc")]
    #[serde(deserialize_with = "b64::de")]
    config_enc: Vec<u8>,
    #[serde(rename = "configEncLegacy")]
    #[serde(deserialize_with = "b64::de")]
    config_enc_legacy: Vec<u8>,
    #[serde(rename = "dekPlaintext")]
    #[serde(deserialize_with = "b64::de")]
    dek_plaintext: Vec<u8>,
    #[serde(rename = "dekCiphertext")]
    #[serde(deserialize_with = "b64::de")]
    dek_ciphertext: Vec<u8>,
    #[serde(rename = "dekLegacyJSON")]
    #[serde(deserialize_with = "b64::de")]
    dek_legacy_json: Vec<u8>,
    #[serde(rename = "dekLegacyPlain")]
    #[serde(deserialize_with = "b64::de")]
    dek_legacy_plain: Vec<u8>,
    #[serde(rename = "extKey")]
    #[serde(deserialize_with = "b64::de")]
    ext_key: Vec<u8>,
    #[serde(rename = "sealIV")]
    #[serde(deserialize_with = "b64::de")]
    seal_iv: Vec<u8>,
    #[serde(rename = "objectKey")]
    #[serde(deserialize_with = "b64::de")]
    object_key: Vec<u8>,
    #[serde(rename = "sealedKey")]
    #[serde(deserialize_with = "b64::de")]
    sealed_key: Vec<u8>,
    #[serde(rename = "sealDomain")]
    seal_domain: String,
    #[serde(rename = "sealBucket")]
    seal_bucket: String,
    #[serde(rename = "sealObject")]
    seal_object: String,
    #[serde(rename = "sealedETag")]
    #[serde(deserialize_with = "b64::de")]
    sealed_e_tag: Vec<u8>,
    #[serde(rename = "plainETag")]
    #[serde(deserialize_with = "b64::de")]
    plain_e_tag: Vec<u8>,
    #[serde(rename = "partKey1")]
    #[serde(deserialize_with = "b64::de")]
    part_key1: Vec<u8>,
    #[serde(rename = "s3Metadata")]
    s3_metadata: HashMap<String, String>,
    #[serde(rename = "s3MetadataObjectKey")]
    #[serde(deserialize_with = "b64::de")]
    s3_metadata_object_key: Vec<u8>,
    #[serde(rename = "defaultPolicyNames")]
    default_policy_names: Vec<String>,
    #[serde(rename = "defaultPolicies")]
    default_policies: HashMap<String, serde_json::Value>,
}

#[derive(Serialize, Default)]
struct RustOut {
    #[serde(rename = "configEnc")]
    #[serde(serialize_with = "b64::ser")]
    config_enc: Vec<u8>,
    #[serde(rename = "configEncLegacy")]
    #[serde(serialize_with = "b64::ser")]
    config_enc_legacy: Vec<u8>,
    #[serde(rename = "dekCiphertext")]
    #[serde(serialize_with = "b64::ser")]
    dek_ciphertext: Vec<u8>,
    #[serde(rename = "dekPlaintext")]
    #[serde(serialize_with = "b64::ser")]
    dek_plaintext: Vec<u8>,
    #[serde(rename = "s3Metadata")]
    s3_metadata: HashMap<String, String>,
    #[serde(rename = "s3MetadataObjectKey")]
    #[serde(serialize_with = "b64::ser")]
    s3_metadata_object_key: Vec<u8>,
    #[serde(rename = "sealedKey")]
    #[serde(serialize_with = "b64::ser")]
    sealed_key: Vec<u8>,
    #[serde(rename = "sealedETag")]
    #[serde(serialize_with = "b64::ser")]
    sealed_e_tag: Vec<u8>,
}

fn load() -> Vectors {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/go_iam/crypto_vectors.json");
    serde_json::from_slice(&std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {}", p.display(), e))).expect("vectors json")
}

fn big_plain() -> Vec<u8> {
    b"0123456789abcdefghijklmnopqrstuvwxyz".repeat(1834)
}

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap()
}

fn kms_ctx(key: &str, v: &str) -> kms::Context {
    kms::Context::from([(key.to_string(), v.to_string())])
}

#[test]
fn admin_decrypts_go_ciphertexts() {
    let v = load();
    // 0x00 argon2id+AES-256-GCM, 0x01 argon2id+ChaCha20-Poly1305, 0x02 pbkdf2+AES-256-GCM (FIPS builds)
    for (name, ct) in [("aes", &v.madmin_aes), ("chacha", &v.madmin_cha_cha), ("pbkdf2", &v.madmin_pbkdf2)] {
        let pt = crypto::legacy_payload::decrypt_data(&v.root_cred, std::io::Cursor::new(ct.clone())).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(String::from_utf8(pt).unwrap(), v.plain, "{name}");
    }
    let pt = crypto::legacy_payload::decrypt_data(&v.root_cred, std::io::Cursor::new(v.madmin_big.clone())).unwrap();
    assert_eq!(pt, big_plain(), "multi package stream");
}

#[test]
fn admin_rejects_wrong_password_and_truncation() {
    let v = load();
    assert!(crypto::legacy_payload::decrypt_data("rootuser:other", std::io::Cursor::new(v.madmin_aes.clone())).is_err());
    let mut cut = v.madmin_big.clone();
    cut.truncate(cut.len() - 20);
    assert!(crypto::legacy_payload::decrypt_data(&v.root_cred, std::io::Cursor::new(cut)).is_err(), "truncated stream must fail");
    assert!(crypto::legacy_payload::decrypt_data(&v.root_cred, std::io::Cursor::new(vec![0u8; 10])).is_err());
}

#[test]
fn admin_is_encrypted_matches_go() {
    // admin_types.IsEncrypted: len > 32 and data[32] is one of 0x00,0x01,0x02
    let v = load();
    assert!(crypto::legacy_payload::is_encrypted(&v.madmin_aes));
    assert!(crypto::legacy_payload::is_encrypted(&v.madmin_cha_cha));
    assert!(crypto::legacy_payload::is_encrypted(&v.madmin_pbkdf2));
    assert!(!crypto::legacy_payload::is_encrypted(v.plain.as_bytes()));
    assert!(!crypto::legacy_payload::is_encrypted(&[0u8; 32]));
}

#[test]
fn config_decrypts_go_kms_ciphertexts() {
    let v = load();
    let k = kms::parse_secret_key(&v.kms_secret_key).expect("secret key");
    let runtime = rt();
    let ctx_new = kms_ctx(".minio.sys", &format!(".minio.sys/{}", v.iam_obj_path));
    let ctx_old = kms_ctx(".minio.sys", &v.iam_obj_path);
    let pt = runtime.block_on(iamcfg::decrypt_bytes(&k, &v.config_enc, &ctx_new)).expect("decrypt (current context)");
    assert_eq!(String::from_utf8(pt).unwrap(), v.plain);
    // Go falls back to the legacy associated data (object path without the bucket prefix)
    assert!(runtime.block_on(iamcfg::decrypt_bytes(&k, &v.config_enc_legacy, &ctx_new)).is_err());
    let pt = runtime.block_on(iamcfg::decrypt_bytes(&k, &v.config_enc_legacy, &ctx_old)).expect("decrypt (legacy context)");
    assert_eq!(String::from_utf8(pt).unwrap(), v.plain);
}

#[test]
fn builtin_kms_data_keys_match_go() {
    let v = load();
    let k = kms::parse_secret_key(&v.kms_secret_key).unwrap();
    let runtime = rt();
    let pt = runtime
        .block_on(k.decrypt(&kms::DecryptRequest { name: "iam-test-key".into(), ciphertext: v.dek_ciphertext.clone(), associated_data: kms_ctx("bucket", "bucket/object"), ..Default::default() }))
        .expect("go DEK");
    assert_eq!(pt, v.dek_plaintext);
    // wrong associated data must fail
    assert!(runtime
        .block_on(k.decrypt(&kms::DecryptRequest { name: "iam-test-key".into(), ciphertext: v.dek_ciphertext.clone(), associated_data: kms_ctx("bucket", "bucket/other"), ..Default::default() }))
        .is_err());
    // wrong key name
    assert!(runtime
        .block_on(k.decrypt(&kms::DecryptRequest { name: "other".into(), ciphertext: v.dek_ciphertext.clone(), associated_data: kms_ctx("bucket", "bucket/object"), ..Default::default() }))
        .is_err());
    // legacy JSON ciphertext (pre binary format)
    let pt = runtime
        .block_on(k.decrypt(&kms::DecryptRequest { name: "iam-test-key".into(), ciphertext: v.dek_legacy_json.clone(), associated_data: kms_ctx("bucket", "bucket/object"), ..Default::default() }))
        .expect("legacy json DEK");
    assert_eq!(pt, v.dek_legacy_plain);
}

#[test]
fn object_key_sealing_matches_go() {
    let v = load();
    let mut iv = [0u8; 32];
    iv.copy_from_slice(&v.seal_iv);
    let mut sealed = crypto::SealedKey::default();
    sealed.key.copy_from_slice(&v.sealed_key);
    sealed.iv = iv;
    sealed.algorithm = crypto::SEAL_ALGORITHM.to_string();
    let mut key = crypto::ObjectKey::default();
    key.unseal(&v.ext_key, &sealed, &v.seal_domain, crypto::ObjectPath { bucket: &v.seal_bucket, object: &v.seal_object }).expect("unseal go sealed key");
    assert_eq!(key.0.to_vec(), v.object_key);
    assert!(key.unseal(&v.ext_key, &sealed, "SSE-C", crypto::ObjectPath { bucket: &v.seal_bucket, object: &v.seal_object }).is_err(), "domain bound");
    assert!(key.unseal(&v.ext_key, &sealed, &v.seal_domain, crypto::ObjectPath { bucket: &v.seal_bucket, object: "other" }).is_err(), "path bound");
    assert_eq!(key.derive_part_key(1).to_vec(), v.part_key1);
    assert_eq!(key.unseal_e_tag(&v.sealed_e_tag).expect("unseal etag"), v.plain_e_tag);
    // sealing is deterministic for a fixed IV: Rust must produce exactly the Go bytes
    let again = crypto::ObjectKey(key.0).seal(&v.ext_key, iv, &v.seal_domain, crypto::ObjectPath { bucket: &v.seal_bucket, object: &v.seal_object });
    // (sio.Encrypt uses a random nonce, so only the length and decryptability are fixed)
    assert_eq!(again.key.len(), 64);
    let mut key2 = crypto::ObjectKey::default();
    key2.unseal(&v.ext_key, &again, &v.seal_domain, crypto::ObjectPath { bucket: &v.seal_bucket, object: &v.seal_object }).unwrap();
    assert_eq!(key2.0, key.0);
}

#[test]
fn sse_s3_metadata_from_go_unseals() {
    let mut v = load();
    let k = kms::parse_secret_key(&v.kms_secret_key).unwrap();
    let runtime = rt();
    // the Go fixture spells the keys with the upstream prefix; the crypto code works with the logical one
    s3lite_types::cmd::rekey_metadata(&mut v.s3_metadata, s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::S3lite);
    let key = runtime
        .block_on(crypto::S3.unseal_object_key(Some(&*k), &v.s3_metadata, "bucket", "dir/object.bin"))
        .expect("unseal go SSE-S3 metadata");
    assert_eq!(key.0.to_vec(), v.s3_metadata_object_key);
    assert!(runtime.block_on(crypto::S3.unseal_object_key(Some(&*k), &v.s3_metadata, "bucket", "dir/other.bin")).is_err());
    assert!(runtime.block_on(crypto::S3.unseal_object_key(None, &v.s3_metadata, "bucket", "dir/object.bin")).is_err(), "no KMS configured");
}

/// Writes everything Rust produces so scripts/gen_go_iam.sh checkcrypto can verify the Go side
/// decrypts it (rollback direction).
#[test]
fn write_rust_ciphertexts_for_go() {
    let v = load();
    let k = kms::parse_secret_key(&v.kms_secret_key).unwrap();
    let runtime = rt();
    let mut out = RustOut::default();
    out.config_enc = runtime.block_on(iamcfg::encrypt_bytes(&k, v.plain.as_bytes(), &kms_ctx(".minio.sys", &format!(".minio.sys/{}", v.iam_obj_path)))).expect("config enc");
    out.config_enc_legacy = runtime.block_on(iamcfg::encrypt_bytes(&k, v.plain.as_bytes(), &kms_ctx(".minio.sys", &v.iam_obj_path))).expect("config enc legacy");
    let dek = runtime
        .block_on(k.generate_key(&mut kms::GenerateKeyRequest { name: "iam-test-key".into(), associated_data: kms_ctx("bucket", "bucket/object") }))
        .expect("generate key");
    out.dek_plaintext = dek.plaintext.clone();
    out.dek_ciphertext = dek.ciphertext;

    // SSE-S3 metadata exactly as the PUT path builds it
    let dek = runtime
        .block_on(k.generate_key(&mut kms::GenerateKeyRequest { name: "iam-test-key".into(), associated_data: kms_ctx("bucket", "bucket/dir/object.bin") }))
        .expect("generate key 2");
    let obj_key = crypto::generate_key(&dek.plaintext, None);
    let sealed = obj_key.seal(&dek.plaintext, crypto::generate_iv(None), "SSE-S3", crypto::ObjectPath { bucket: "bucket", object: "dir/object.bin" });
    out.s3_metadata = crypto::S3.create_metadata(Some(HashMap::new()), &dek.key_id, &dek.ciphertext, &sealed);
    out.s3_metadata_object_key = obj_key.0.to_vec();

    // sealed key / etag with the Go ext key, iv and object key
    let mut iv = [0u8; 32];
    iv.copy_from_slice(&v.seal_iv);
    let mut ok = crypto::ObjectKey::default();
    ok.0.copy_from_slice(&v.object_key);
    out.sealed_key = ok.seal(&v.ext_key, iv, &v.seal_domain, crypto::ObjectPath { bucket: &v.seal_bucket, object: &v.seal_object }).key.to_vec();
    out.sealed_e_tag = ok.seal_e_tag(&v.plain_e_tag);

    let directory = std::env::var("GOLDEN_RUST_OUT").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".check/iam/rust_out"));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("rust_out.json"), serde_json::to_vec_pretty(&out).unwrap()).unwrap();
}

/// The built-in canned policies must be exactly Go's (pkg policy.DefaultPolicies): same names, same
/// order, same statements. A user or group mapped to a name Rust lacks silently loses its permissions.
#[test]
fn default_canned_policies_match_go() {
    fn norm(v: serde_json::Value) -> serde_json::Value {
        use serde_json::Value;
        match v {
            Value::Array(a) if a.iter().all(serde_json::Value::is_string) => {
                let mut a = a;
                a.sort_by(|x, y| x.as_str().cmp(&y.as_str()));
                Value::Array(a)
            }
            Value::Array(a) => Value::Array(a.into_iter().map(norm).collect()),
            Value::Object(m) => Value::Object(m.into_iter().map(|(k, v)| (k, norm(v))).collect()),
            o => o,
        }
    }
    let v = load();
    let names: Vec<String> = s3lite_api::pkg::policy::DEFAULT_POLICIES.iter().map(|p| p.name.clone()).collect();
    assert_eq!(names, v.default_policy_names, "built-in policy names/order");
    for p in s3lite_api::pkg::policy::DEFAULT_POLICIES.iter() {
        let rust = norm(serde_json::to_value(&p.definition).unwrap());
        let go = norm(v.default_policies[&p.name].clone());
        assert_eq!(rust, go, "built-in policy {}", p.name);
    }
}
