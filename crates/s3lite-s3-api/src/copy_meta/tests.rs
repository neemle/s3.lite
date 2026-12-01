use super::*;
use s3lite_time::Timestamp;

#[test]
fn replica_copies_keep_newer_target_tags_and_accept_a_later_source_deletion() {
    let earlier = Timestamp::parse_rfc3339("2025-07-13T14:00:00Z").unwrap();
    let target = Timestamp::parse_rfc3339("2025-07-13T14:05:00Z")
        .unwrap()
        .to_rfc3339_nano();
    let later = Timestamp::parse_rfc3339("2025-07-13T14:10:00Z").unwrap();
    let later_stamp = later.to_rfc3339_nano();
    for (source_stamp, wanted_tags, wanted_stamp) in [
        (earlier, "classification=recent", target.clone()),
        (later, "", later_stamp),
    ] {
        let mut metadata = HashMap::new();
        let tags = TagState {
            tags: "",
            stored_tags: "classification=recent",
            stored_stamp: &target,
            local_stamp: "",
            source_stamp,
        };

        stamp_tags(&mut metadata, true, &tags);

        assert_eq!(metadata[xhttp::AMZ_OBJECT_TAGGING], wanted_tags);
        let copied = ObjectInfo {
            user_defined: metadata,
            ..Default::default()
        };
        assert_eq!(stored_stamp(&copied), wanted_stamp);
    }
}

#[test]
fn a_replica_from_an_older_site_without_a_tag_timestamp_preserves_local_tags() {
    for (stored_tags, stored_stamp_value) in [("classification=archive", "2025-07-13T14:05:00Z"), ("", "")] {
        let mut metadata = HashMap::new();
        let tags = TagState {
            tags: "classification=source",
            stored_tags,
            stored_stamp: stored_stamp_value,
            local_stamp: "",
            source_stamp: Timestamp::default(),
        };

        stamp_tags(&mut metadata, true, &tags);

        assert_eq!(metadata[xhttp::AMZ_OBJECT_TAGGING], stored_tags);
        let copied = ObjectInfo {
            user_defined: metadata,
            ..Default::default()
        };
        assert_eq!(stored_stamp(&copied), stored_stamp_value);
    }
}

#[test]
fn a_replica_copy_stamps_its_replication_status() {
    let mut metadata = HashMap::new();

    replica_markers(&mut metadata);

    assert_eq!(metadata[xhttp::AMZ_BUCKET_REPLICATION_STATUS], "REPLICA");
    assert_eq!(
        metadata[&format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICA_STATUS}")],
        "REPLICA"
    );
    let time = &metadata[&format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICA_TIMESTAMP}")];
    assert!(!Timestamp::parse_rfc3339(time).unwrap().is_zero());
}
