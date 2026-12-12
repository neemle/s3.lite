//! Writing on a volume of the original server under the compatibility profile, in a process of its own: what is written again
//! from an object the original wrote keeps the original keys of internal metadata, with no setting besides the vendor name.
//! The objects are those of the volumes in `tests/fixtures/reference_oracle/` (encrypted, multipart, versioned, locked).

mod golden_common;

use golden_common::{TempDir, gunzip, install_compat, read, untar, walk};
use s3lite_types::cmd::XlMetaV2;
use std::path::PathBuf;

/// What an `xl.meta` stores per version, as it is stored: the keys of the system metadata with their values, and the keys of the
/// metadata the user set with their values (object-lock mode, retention and legal hold are user keys). The versions are decoded
/// from the stored bytes without the rewrite to the logical prefix the process works with, so the spelling of a key is the one on
/// the volume. Delete markers and legacy objects are versions, too.
type Raw = std::collections::BTreeMap<String, (std::collections::BTreeMap<String, Vec<u8>>, std::collections::BTreeMap<String, String>)>;

fn stored_keys(bytes: &[u8]) -> Raw {
    let mut stored = Raw::new();
    // decoded from the bytes of the file: the loader writes some old versions again under the prefix the process stores
    for (id, version) in XlMetaV2::stored_versions_of(bytes).expect("the versions the headers name") {
        let (system, user) = match (version.object_v2, version.delete_marker, version.object_v1) {
            (Some(object), _, _) => (object.meta_sys.iter().map(|(k, v)| (k.clone(), v.clone())).collect(), object.meta_user.iter().map(|(k, v)| (k.clone(), v.clone())).collect()),
            (None, Some(marker), _) => (marker.meta_sys.iter().map(|(k, v)| (k.clone(), v.clone())).collect(), Default::default()),
            (None, None, Some(legacy)) => (Default::default(), legacy.meta.unwrap_or_default().into_iter().collect()),
            (None, None, None) => Default::default(),
        };
        assert!(stored.insert(id.clone(), (system, user)).is_none(), "version {id} twice");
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
            if original_keys.values().all(|(system, user)| system.is_empty() && user.is_empty()) {
                continue;
            }
            let mut loaded = XlMetaV2::default();
            loaded.load(&original).unwrap_or_else(|error| panic!("{}: {error}", file.display()));
            let mut written = XlMetaV2::default();
            for version in loaded.list_versions("bucket", "object", true).unwrap().into_iter().rev() {
                written.add_version(version).unwrap();
            }
            let rewritten = stored_keys(&written.append_to(Vec::new()).unwrap());
            // the same versions, no more and no fewer: a dropped version cannot hide behind the ones that are compared
            assert_eq!(rewritten.keys().collect::<Vec<_>>(), original_keys.keys().collect::<Vec<_>>(), "{}: the version IDs", file.display());
            for (id, (system, user)) in &rewritten {
                let (original_system, original_user) = &original_keys[id];
                // every key is one the original wrote, in the very spelling it wrote it in, and none of them is missing
                assert_eq!(system.keys().collect::<Vec<_>>(), original_system.keys().collect::<Vec<_>>(), "{}: {id}: the internal keys as stored", file.display());
                assert_eq!(user.keys().collect::<Vec<_>>(), original_user.keys().collect::<Vec<_>>(), "{}: {id}: the user keys as stored", file.display());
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
