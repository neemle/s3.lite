//! Writing on a volume of the original server under the compatibility profile, in a process of its own: what is written again
//! from an object the original wrote keeps the original keys of internal metadata, with no setting besides the vendor name.
//! The objects are those of the volumes in `tests/fixtures/reference_oracle/` (encrypted, multipart, versioned, locked).

mod golden_common;

use golden_common::{TempDir, gunzip, install_compat, read, untar, walk};
use s3lite_types::cmd::XlMetaV2;
use std::path::PathBuf;

/// What an `xl.meta` stores per version, in the spelling it is stored in: the keys of the system metadata with their values, and
/// the keys of the metadata the user set with their values (object-lock mode, retention and legal hold are user keys).
type StoredKeys = std::collections::BTreeMap<String, (std::collections::BTreeMap<String, Vec<u8>>, std::collections::BTreeMap<String, String>)>;

fn stored_keys(bytes: &[u8]) -> StoredKeys {
    let mut meta = XlMetaV2::default();
    meta.load(bytes).expect("an xl.meta");
    let mut stored = StoredKeys::new();
    for shallow in &meta.versions {
        let hex: String = shallow.header.version_id.iter().map(|byte| format!("{byte:02x}")).collect();
        let id = format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]);
        let (_, version) = meta.find_version_str(&id).expect("the version the header names");
        if let Some(object) = version.object_v2 {
            let system = object.meta_sys.iter().map(|(key, value)| (key.clone(), value.clone())).collect();
            let user = object.meta_user.iter().map(|(key, value)| (key.clone(), value.clone())).collect();
            stored.insert(id, (system, user));
        }
    }
    stored
}

/// Whether the key is one of the encryption or object-lock fields, whose values the original reads back and must be unchanged.
fn is_guarded_field(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    ["server-side-encryption", "sealed-key", "object-lock", "objectlock", "legal-hold", "retention", "encrypted-multipart", "kms"].iter().any(|field| key.contains(field))
}

#[test]
fn objects_of_the_original_are_written_again_with_the_original_internal_keys() {
    install_compat();
    let (mut rewritten_files, mut guarded) = (0, 0);
    for volume in ["single", "four"] {
        let directory = TempDir::new("takeover-write");
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/reference_oracle/{volume}.tar.gz"));
        untar(&gunzip(&read(&fixture)), directory.path());
        for file in walk(directory.path()).into_iter().filter(|file| file.ends_with("xl.meta")).map(|file| directory.path().join(file)) {
            let original = read(&file);
            let original_keys = stored_keys(&original);
            if original_keys.values().all(|(system, _)| system.is_empty()) {
                continue;
            }
            let mut loaded = XlMetaV2::default();
            loaded.load(&original).unwrap_or_else(|error| panic!("{}: {error}", file.display()));
            let mut written = XlMetaV2::default();
            for version in loaded.list_versions("bucket", "object", true).unwrap().into_iter().rev() {
                written.add_version(version).unwrap();
            }
            let rewritten = stored_keys(&written.append_to(Vec::new()).unwrap());
            for (id, (system, user)) in &rewritten {
                let (original_system, original_user) = original_keys.get(id).unwrap_or_else(|| panic!("{}: version {id} is new", file.display()));
                // each internal key is one the original wrote, in the very spelling it wrote it in
                for key in system.keys() {
                    assert!(original_system.contains_key(key), "{}: {id}: wrote the internal key {key}, the original has {:?}", file.display(), original_system.keys().collect::<Vec<_>>());
                }
                for key in user.keys() {
                    assert!(original_user.contains_key(key), "{}: {id}: wrote the user key {key}, the original has {:?}", file.display(), original_user.keys().collect::<Vec<_>>());
                }
                // and the encryption and object-lock fields it reads back are the same ones, with the same values
                for (key, value) in original_system.iter().filter(|(key, _)| is_guarded_field(key)) {
                    assert_eq!(system.get(key), Some(value), "{}: {id}: {key}", file.display());
                    guarded += 1;
                }
                for (key, value) in original_user.iter().filter(|(key, _)| is_guarded_field(key)) {
                    assert_eq!(user.get(key), Some(value), "{}: {id}: {key}", file.display());
                    guarded += 1;
                }
            }
            rewritten_files += 1;
        }
    }
    assert!(rewritten_files > 20, "only {rewritten_files} objects with internal metadata");
    assert!(guarded > 5, "only {guarded} encryption or object-lock fields were compared");
}

/// The remote targets of a bucket are sealed inside `.metadata.bin`, outside any `xl.meta`: the original reads the sealing
/// keys under its own prefix only, and without them it loads nothing of that bucket.
#[tokio::test]
async fn sealed_remote_targets_name_their_keys_as_the_original_reads_them() {
    use s3lite_api::cmd::{AppState, encrypt_bucket_metadata};
    use s3lite_api::internal::kms;
    install_compat();
    let state = AppState::new();
    state.cells.cfg.kms.svc_set(Some(std::sync::Arc::from(kms::new_builtin("takeover-key", &[7; 32]).unwrap())));

    let (_, keys) = encrypt_bucket_metadata(state.host_ports(), state.host_ports(), "bucket", b"{}", kms::Context::default()).await.unwrap();

    let keys: std::collections::BTreeMap<String, String> = serde_json::from_slice(&keys).unwrap();
    let prefix = format!("{}Internal-", golden_common::compat_vendor().header_prefix_canonical());
    assert!(!keys.is_empty() && keys.keys().all(|key| key.starts_with(&prefix)), "{:?}", keys.keys().collect::<Vec<_>>());
}
