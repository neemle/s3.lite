use super::*;
use crate::internal::bucket::replication;

#[test]
fn a_target_lacks_the_version_when_it_says_so_or_has_no_quorum_and_not_for_any_other_error() {
    for error in [
        anyhow::Error::new(ObjectNotFound::default()),
        anyhow::Error::new(VersionNotFound::default()),
        anyhow::Error::new(InsufficientReadQuorum::default()),
        anyhow::Error::new(InsufficientWriteQuorum::default()),
    ] {
        assert!(target_lacks_version(&error), "{error:#}");
    }
    assert!(!target_lacks_version(&anyhow!("access denied")));
}

#[test]
fn the_metadata_of_a_copy_keeps_the_standard_classes_and_drops_the_tiers() {
    let object = |class: &str| ObjectInfo { storage_class: class.to_string(), e_tag: "etag".to_string(), content_type: "text/plain".to_string(), content_encoding: "gzip".to_string(), ..Default::default() };
    for class in [storageclass::RRS, storageclass::STANDARD] {
        let metadata = get_copy_obj_metadata(&object(class), "");
        assert_eq!(metadata.get(xhttp::AMZ_STORAGE_CLASS).map(String::as_str), Some(class));
    }
    assert!(!get_copy_obj_metadata(&object("GLACIER"), "").contains_key(xhttp::AMZ_STORAGE_CLASS), "a tier of the source is not copied");
    assert_eq!(get_copy_obj_metadata(&object("GLACIER"), storageclass::RRS).get(xhttp::AMZ_STORAGE_CLASS).map(String::as_str), Some(storageclass::RRS), "the class the target asks for wins");
    let metadata = get_copy_obj_metadata(&object(""), "");
    assert_eq!(metadata.get(xhttp::CONTENT_ENCODING).map(String::as_str), Some("gzip"));
    assert_eq!(metadata.get(xhttp::AMZ_BUCKET_REPLICATION_STATUS).map(String::as_str), Some(replication::REPLICA.string().as_str()));
}

#[test]
fn a_metadata_copy_requests_replacement_of_the_replicas_metadata_and_tags() {
    let source = ObjectInfo {
        user_defined: HashMap::from([("X-Amz-Meta-Owner".into(), "reports".into())]),
        user_tags: "state=published".into(),
        ..Default::default()
    };
    let headers = get_copy_obj_metadata(&source, "");
    assert_eq!(headers.get("X-Amz-Meta-Owner").map(String::as_str), Some("reports"));
    assert_eq!(headers.get(xhttp::AMZ_OBJECT_TAGGING).map(String::as_str), Some("state=published"));
    assert_eq!(headers.get(xhttp::AMZ_TAG_DIRECTIVE).map(String::as_str), Some("REPLACE"));
    assert_eq!(headers.get(xhttp::AMZ_METADATA_DIRECTIVE).map(String::as_str), Some("REPLACE"));
}

#[test]
fn only_the_entries_the_replication_keeps_in_sync_are_compared_and_an_empty_lock_is_no_entry() {
    let entries = vec![
        (xhttp::AMZ_OBJECT_LOCK_MODE, String::new()),
        (xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, String::new()),
        (xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD, String::new()),
        ("X-Amz-Meta-Color", "blue".to_string()),
        ("Content-Type", "text/plain".to_string()),
    ];
    let compared = comparable_metadata(entries.into_iter());
    let mut keys: Vec<_> = compared.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, vec!["x-amz-meta-color", "x-amz-object-lock-legal-hold"]);
}
