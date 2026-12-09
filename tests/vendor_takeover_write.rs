//! Writing on a volume of the original server under the compatibility profile, in a process of its own: what is written again
//! from an object the original wrote keeps the original keys of internal metadata, with no setting besides the vendor name.
//! The objects are those of the volumes in `tests/fixtures/reference_oracle/` (encrypted, multipart, versioned, locked).

mod golden_common;

use golden_common::{TempDir, gunzip, install_compat, read, untar, walk};
use s3lite_types::cmd::XlMetaV2;
use std::collections::BTreeSet;
use std::path::PathBuf;

/// Every internal metadata key named in the bytes of an `xl.meta`, in the spelling they are stored in.
fn internal_keys(bytes: &[u8]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for start in 0..bytes.len() {
        if !bytes[start..].starts_with(b"x-") && !bytes[start..].starts_with(b"X-") {
            continue;
        }
        let key: String = bytes[start..].iter().take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'-').map(|byte| char::from(*byte)).collect();
        if key.to_ascii_lowercase().split_once("-internal-").is_some_and(|(prefix, rest)| prefix.matches('-').count() == 1 && !rest.is_empty()) {
            // the length byte of the next msgp value can look like one more letter: keys are compared by their prefix
            let end = key.to_ascii_lowercase().find("-internal-").unwrap_or(0) + "-internal-".len();
            found.insert(key[..end].to_string());
        }
    }
    found
}

#[test]
fn objects_of_the_original_are_written_again_with_the_original_internal_keys() {
    install_compat();
    let mut rewritten_files = 0;
    for volume in ["single", "four"] {
        let directory = TempDir::new("takeover-write");
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/reference_oracle/{volume}.tar.gz"));
        untar(&gunzip(&read(&fixture)), directory.path());
        for file in walk(directory.path()).into_iter().filter(|file| file.ends_with("xl.meta")).map(|file| directory.path().join(file)) {
            let original = read(&file);
            let original_keys = internal_keys(&original);
            if original_keys.is_empty() {
                continue;
            }
            let mut loaded = XlMetaV2::default();
            loaded.load(&original).unwrap_or_else(|error| panic!("{}: {error}", file.display()));
            let mut written = XlMetaV2::default();
            for version in loaded.list_versions("bucket", "object", true).unwrap().into_iter().rev() {
                written.add_version(version).unwrap();
            }
            let keys = internal_keys(&written.append_to(Vec::new()).unwrap());
            assert!(!keys.is_empty() && keys.is_subset(&original_keys), "{}: wrote {keys:?}, the original has {original_keys:?}", file.display());
            rewritten_files += 1;
        }
    }
    assert!(rewritten_files > 20, "only {rewritten_files} objects with internal metadata");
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
