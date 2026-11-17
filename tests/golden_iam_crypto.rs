//! Golden tests for the encryption layers of .minio.sys (DOS-83 volume switch):
//!   * madmin EncryptData/DecryptData (argon2id|pbkdf2 + AES-256-GCM|ChaCha20-Poly1305 over sio-go STREAM),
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
    pub fn de<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        use serde::Deserialize;
        let s = Option::<String>::deserialize(d)?.unwrap_or_default();
        base64::engine::general_purpose::STANDARD.decode(s.as_bytes()).map_err(serde::de::Error::custom)
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Vectors {
    rootCred: String,
    plain: String,
    kmsSecretKey: String,
    iamObjPath: String,
    #[serde(deserialize_with = "b64::de")]
    madminAES: Vec<u8>,
    #[serde(deserialize_with = "b64::de")]
    madminChaCha: Vec<u8>,
    #[serde(deserialize_with = "b64::de")]
    madminPBKDF2: Vec<u8>,
    #[serde(deserialize_with = "b64::de")]
    madminBig: Vec<u8>,
    #[serde(deserialize_with = "b64::de")]
    configEnc: Vec<u8>,
    #[serde(deserialize_with = "b64::de")]
    configEncLegacy: Vec<u8>,
    #[serde(deserialize_with = "b64::de")]
    dekPlaintext: Vec<u8>,
    #[serde(deserialize_with = "b64::de")]
    dekCiphertext: Vec<u8>,
    #[serde(deserialize_with = "b64::de")]
    dekLegacyJSON: Vec<u8>,
    #[serde(deserialize_with = "b64::de")]
    dekLegacyPlain: Vec<u8>,
    #[serde(deserialize_with = "b64::de")]
    extKey: Vec<u8>,
    #[serde(deserialize_with = "b64::de")]
    sealIV: Vec<u8>,
    #[serde(deserialize_with = "b64::de")]
    objectKey: Vec<u8>,
    #[serde(deserialize_with = "b64::de")]
    sealedKey: Vec<u8>,
    sealDomain: String,
    sealBucket: String,
    sealObject: String,
    #[serde(deserialize_with = "b64::de")]
    sealedETag: Vec<u8>,
    #[serde(deserialize_with = "b64::de")]
    plainETag: Vec<u8>,
    #[serde(deserialize_with = "b64::de")]
    partKey1: Vec<u8>,
    s3Metadata: HashMap<String, String>,
    #[serde(deserialize_with = "b64::de")]
    s3MetadataObjectKey: Vec<u8>,
    defaultPolicyNames: Vec<String>,
    defaultPolicies: HashMap<String, serde_json::Value>,
}

#[derive(Serialize, Default)]
struct RustOut {
    #[serde(serialize_with = "b64::ser")]
    madminAES: Vec<u8>,
    #[serde(serialize_with = "b64::ser")]
    madminChaCha: Vec<u8>,
    #[serde(serialize_with = "b64::ser")]
    madminBig: Vec<u8>,
    #[serde(serialize_with = "b64::ser")]
    configEnc: Vec<u8>,
    #[serde(serialize_with = "b64::ser")]
    configEncLegacy: Vec<u8>,
    #[serde(serialize_with = "b64::ser")]
    dekCiphertext: Vec<u8>,
    #[serde(serialize_with = "b64::ser")]
    dekPlaintext: Vec<u8>,
    s3Metadata: HashMap<String, String>,
    #[serde(serialize_with = "b64::ser")]
    s3MetadataObjectKey: Vec<u8>,
    #[serde(serialize_with = "b64::ser")]
    sealedKey: Vec<u8>,
    #[serde(serialize_with = "b64::ser")]
    sealedETag: Vec<u8>,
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

fn kms_ctx(k: &str, v: &str) -> kms::Context {
    kms::Context::from([(k.to_string(), v.to_string())])
}

#[test]
fn madmin_decrypts_go_ciphertexts() {
    let v = load();
    // 0x00 argon2id+AES-256-GCM, 0x01 argon2id+ChaCha20-Poly1305, 0x02 pbkdf2+AES-256-GCM (FIPS builds)
    for (name, ct) in [("aes", &v.madminAES), ("chacha", &v.madminChaCha), ("pbkdf2", &v.madminPBKDF2)] {
        let pt = s3lite_madmin::DecryptData(&v.rootCred, std::io::Cursor::new(ct.clone())).unwrap_or_else(|e| panic!("{}: {}", name, e));
        assert_eq!(String::from_utf8(pt).unwrap(), v.plain, "{}", name);
    }
    let pt = s3lite_madmin::DecryptData(&v.rootCred, std::io::Cursor::new(v.madminBig.clone())).unwrap();
    assert_eq!(pt, big_plain(), "multi package stream");
}

#[test]
fn madmin_rejects_wrong_password_and_truncation() {
    let v = load();
    assert!(s3lite_madmin::DecryptData("rootuser:other", std::io::Cursor::new(v.madminAES.clone())).is_err());
    let mut cut = v.madminBig.clone();
    cut.truncate(cut.len() - 20);
    assert!(s3lite_madmin::DecryptData(&v.rootCred, std::io::Cursor::new(cut)).is_err(), "truncated stream must fail");
    assert!(s3lite_madmin::DecryptData(&v.rootCred, std::io::Cursor::new(vec![0u8; 10])).is_err());
}

#[test]
fn madmin_is_encrypted_matches_go() {
    // madmin.IsEncrypted: len > 32 and data[32] is one of 0x00,0x01,0x02
    let v = load();
    assert!(s3lite_madmin::IsEncrypted(&v.madminAES));
    assert!(s3lite_madmin::IsEncrypted(&v.madminChaCha));
    assert!(s3lite_madmin::IsEncrypted(&v.madminPBKDF2));
    assert!(!s3lite_madmin::IsEncrypted(v.plain.as_bytes()));
    assert!(!s3lite_madmin::IsEncrypted(&[0u8; 32]));
}

#[test]
fn config_decrypts_go_kms_ciphertexts() {
    let v = load();
    let k = kms::ParseSecretKey(&v.kmsSecretKey).expect("secret key");
    let rt = rt();
    let ctx_new = kms_ctx(".minio.sys", &format!(".minio.sys/{}", v.iamObjPath));
    let ctx_old = kms_ctx(".minio.sys", &v.iamObjPath);
    let pt = rt.block_on(iamcfg::DecryptBytes(&k, &v.configEnc, &ctx_new)).expect("decrypt (current context)");
    assert_eq!(String::from_utf8(pt).unwrap(), v.plain);
    // Go falls back to the legacy associated data (object path without the bucket prefix)
    assert!(rt.block_on(iamcfg::DecryptBytes(&k, &v.configEncLegacy, &ctx_new)).is_err());
    let pt = rt.block_on(iamcfg::DecryptBytes(&k, &v.configEncLegacy, &ctx_old)).expect("decrypt (legacy context)");
    assert_eq!(String::from_utf8(pt).unwrap(), v.plain);
}

#[test]
fn builtin_kms_data_keys_match_go() {
    let v = load();
    let k = kms::ParseSecretKey(&v.kmsSecretKey).unwrap();
    let rt = rt();
    let pt = rt
        .block_on(k.Decrypt(&kms::DecryptRequest { Name: "iam-test-key".into(), Ciphertext: v.dekCiphertext.clone(), AssociatedData: kms_ctx("bucket", "bucket/object"), ..Default::default() }))
        .expect("go DEK");
    assert_eq!(pt, v.dekPlaintext);
    // wrong associated data must fail
    assert!(rt
        .block_on(k.Decrypt(&kms::DecryptRequest { Name: "iam-test-key".into(), Ciphertext: v.dekCiphertext.clone(), AssociatedData: kms_ctx("bucket", "bucket/other"), ..Default::default() }))
        .is_err());
    // wrong key name
    assert!(rt
        .block_on(k.Decrypt(&kms::DecryptRequest { Name: "other".into(), Ciphertext: v.dekCiphertext.clone(), AssociatedData: kms_ctx("bucket", "bucket/object"), ..Default::default() }))
        .is_err());
    // legacy JSON ciphertext (pre binary format)
    let pt = rt
        .block_on(k.Decrypt(&kms::DecryptRequest { Name: "iam-test-key".into(), Ciphertext: v.dekLegacyJSON.clone(), AssociatedData: kms_ctx("bucket", "bucket/object"), ..Default::default() }))
        .expect("legacy json DEK");
    assert_eq!(pt, v.dekLegacyPlain);
}

#[test]
fn object_key_sealing_matches_go() {
    let v = load();
    let mut iv = [0u8; 32];
    iv.copy_from_slice(&v.sealIV);
    let mut sealed = crypto::SealedKey::default();
    sealed.Key.copy_from_slice(&v.sealedKey);
    sealed.IV = iv;
    sealed.Algorithm = crypto::SealAlgorithm.to_string();
    let mut key = crypto::ObjectKey::default();
    key.Unseal(&v.extKey, &sealed, &v.sealDomain, &v.sealBucket, &v.sealObject).expect("unseal go sealed key");
    assert_eq!(key.0.to_vec(), v.objectKey);
    assert!(key.Unseal(&v.extKey, &sealed, "SSE-C", &v.sealBucket, &v.sealObject).is_err(), "domain bound");
    assert!(key.Unseal(&v.extKey, &sealed, &v.sealDomain, &v.sealBucket, "other").is_err(), "path bound");
    assert_eq!(key.DerivePartKey(1).to_vec(), v.partKey1);
    assert_eq!(key.UnsealETag(&v.sealedETag).expect("unseal etag"), v.plainETag);
    // sealing is deterministic for a fixed IV: Rust must produce exactly the Go bytes
    let again = crypto::ObjectKey(key.0).Seal(&v.extKey, iv, &v.sealDomain, &v.sealBucket, &v.sealObject);
    // (sio.Encrypt uses a random nonce, so only the length and decryptability are fixed)
    assert_eq!(again.Key.len(), 64);
    let mut key2 = crypto::ObjectKey::default();
    key2.Unseal(&v.extKey, &again, &v.sealDomain, &v.sealBucket, &v.sealObject).unwrap();
    assert_eq!(key2.0, key.0);
}

#[test]
fn sse_s3_metadata_from_go_unseals() {
    let mut v = load();
    let k = kms::ParseSecretKey(&v.kmsSecretKey).unwrap();
    let rt = rt();
    // the Go fixture spells the keys with the upstream prefix; the crypto code works with the logical one
    s3lite_types::cmd::rekey_metadata(&mut v.s3Metadata, s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::S3lite);
    let key = rt
        .block_on(crypto::S3.UnsealObjectKey(Some(&*k), &v.s3Metadata, "bucket", "dir/object.bin"))
        .expect("unseal go SSE-S3 metadata");
    assert_eq!(key.0.to_vec(), v.s3MetadataObjectKey);
    assert!(rt.block_on(crypto::S3.UnsealObjectKey(Some(&*k), &v.s3Metadata, "bucket", "dir/other.bin")).is_err());
    assert!(rt.block_on(crypto::S3.UnsealObjectKey(None, &v.s3Metadata, "bucket", "dir/object.bin")).is_err(), "no KMS configured");
}

/// Writes everything Rust produces so scripts/gen_go_iam.sh checkcrypto can verify the Go side
/// decrypts it (rollback direction).
#[test]
fn write_rust_ciphertexts_for_go() {
    let v = load();
    let k = kms::ParseSecretKey(&v.kmsSecretKey).unwrap();
    let rt = rt();
    let mut out = RustOut::default();
    out.madminAES = s3lite_madmin::EncryptData(&v.rootCred, v.plain.as_bytes()).expect("encrypt");
    out.madminBig = s3lite_madmin::EncryptData(&v.rootCred, &big_plain()).expect("encrypt big");
    // ChaCha is only picked by EncryptData on CPUs without AES; Go decrypts both, so also emit the
    // other algorithm explicitly through the same sio stream.
    out.madminChaCha = s3lite_madmin::EncryptDataWith(s3lite_madmin::AlgorithmChaCha20Poly1305, &v.rootCred, v.plain.as_bytes()).expect("encrypt chacha");
    out.configEnc = rt.block_on(iamcfg::EncryptBytes(&k, v.plain.as_bytes(), &kms_ctx(".minio.sys", &format!(".minio.sys/{}", v.iamObjPath)))).expect("config enc");
    out.configEncLegacy = rt.block_on(iamcfg::EncryptBytes(&k, v.plain.as_bytes(), &kms_ctx(".minio.sys", &v.iamObjPath))).expect("config enc legacy");
    let dek = rt
        .block_on(k.GenerateKey(&mut kms::GenerateKeyRequest { Name: "iam-test-key".into(), AssociatedData: kms_ctx("bucket", "bucket/object") }))
        .expect("generate key");
    out.dekPlaintext = dek.Plaintext.clone();
    out.dekCiphertext = dek.Ciphertext.clone();

    // SSE-S3 metadata exactly as the PUT path builds it
    let dek = rt
        .block_on(k.GenerateKey(&mut kms::GenerateKeyRequest { Name: "iam-test-key".into(), AssociatedData: kms_ctx("bucket", "bucket/dir/object.bin") }))
        .expect("generate key 2");
    let objKey = crypto::GenerateKey(&dek.Plaintext, None);
    let sealed = objKey.Seal(&dek.Plaintext, crypto::GenerateIV(None), "SSE-S3", "bucket", "dir/object.bin");
    out.s3Metadata = crypto::S3.CreateMetadata(Some(HashMap::new()), &dek.KeyID, &dek.Ciphertext, &sealed);
    out.s3MetadataObjectKey = objKey.0.to_vec();

    // sealed key / etag with the Go ext key, iv and object key
    let mut iv = [0u8; 32];
    iv.copy_from_slice(&v.sealIV);
    let mut ok = crypto::ObjectKey::default();
    ok.0.copy_from_slice(&v.objectKey);
    out.sealedKey = ok.Seal(&v.extKey, iv, &v.sealDomain, &v.sealBucket, &v.sealObject).Key.to_vec();
    out.sealedETag = ok.SealETag(&v.plainETag);

    let dir = std::env::var("GOLDEN_RUST_OUT").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".check/iam/rust_out"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rust_out.json"), serde_json::to_vec_pretty(&out).unwrap()).unwrap();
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
    let names: Vec<String> = s3lite_api::pkg::policy::DefaultPolicies.iter().map(|p| p.Name.clone()).collect();
    assert_eq!(names, v.defaultPolicyNames, "built-in policy names/order");
    for p in s3lite_api::pkg::policy::DefaultPolicies.iter() {
        let rust = norm(serde_json::to_value(&p.Definition).unwrap());
        let go = norm(v.defaultPolicies[&p.Name].clone());
        assert_eq!(rust, go, "built-in policy {}", p.Name);
    }
}
