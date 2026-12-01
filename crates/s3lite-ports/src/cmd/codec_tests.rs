use super::{
    ExpirationOptions, HealingTracker, MakeBucketOptions, WalkOptions, walk_versions_sort_order_marshal_msg,
    walk_versions_sort_order_unmarshal_msg,
};
use s3lite_time::Timestamp;
use serde_json::json;

#[test]
fn a_healing_checkpoint_keeps_every_persisted_field_and_the_remainder_of_the_stream() {
    let checkpoint = json!({
        "ID": "disk-2", "PoolIndex": 0, "SetIndex": 1, "DiskIndex": 2,
        "Path": "/storage/disk-2", "Endpoint": "https://node2.example/disk-2",
        "Started": "2025-01-17T06:00:00Z", "LastUpdate": "2025-01-17T06:10:00Z",
        "ObjectsTotalCount": 30, "ObjectsTotalSize": 6000,
        "ItemsHealed": 15, "ItemsFailed": 2, "BytesDone": 3000, "BytesFailed": 400,
        "Bucket": "photos", "Object": "winter/raw.png",
        "ResumeItemsHealed": 11, "ResumeItemsFailed": 1, "ResumeItemsSkipped": 3,
        "ResumeBytesDone": 2200, "ResumeBytesFailed": 200, "ResumeBytesSkipped": 600,
        "QueuedBuckets": ["photos", "videos"], "HealedBuckets": ["logs"], "HealID": "replace-disk-2",
        "ItemsSkipped": 4, "BytesSkipped": 800, "RetryAttempts": 1, "Finished": true,
    });
    let original: HealingTracker = serde_json::from_value(checkpoint.clone()).unwrap();
    let mut encoded = original.marshal_msg(vec![1, 2]).unwrap();
    encoded.push(0x2a);
    assert_eq!(encoded[..2], [1, 2]);
    let mut restored = HealingTracker::default();
    assert_eq!(restored.unmarshal_msg(&encoded[2..]).unwrap(), &[0x2a]);
    assert_eq!(serde_json::to_value(restored).unwrap(), checkpoint);
}

#[test]
fn a_healing_checkpoint_reports_which_field_has_a_corrupt_type() {
    let encoded = s3lite_msgp::append_map_header(Vec::new(), 1);
    let encoded = s3lite_msgp::append_string(encoded, "DiskIndex");
    let encoded = s3lite_msgp::append_string(encoded, "two");
    let error = HealingTracker::default().unmarshal_msg(&encoded).unwrap_err();
    assert!(error.to_string().contains("DiskIndex"));
}

#[test]
fn bucket_creation_and_expiration_options_round_trip_the_fields_used_by_peers() {
    let bucket = MakeBucketOptions {
        lock_enabled: true,
        versioning_enabled: true,
        force_create: true,
        created_at: Timestamp::from_unix(1_760_000_000, 42).unwrap(),
        no_lock: true,
    };
    let item = ExpirationOptions { expire: true, checked_all_pools: true, ..Default::default() };
    let mut wire = bucket.marshal_msg(Vec::new()).unwrap();
    wire = item.marshal_msg(wire).unwrap();
    let mut created = MakeBucketOptions::default();
    let remainder = created.unmarshal_msg(&wire).unwrap();
    assert_eq!(serde_json::to_value(created).unwrap(), serde_json::to_value(bucket).unwrap());
    let mut expired = ExpirationOptions::default();
    assert!(expired.unmarshal_msg(remainder).unwrap().is_empty());
    assert!(expired.expire && expired.checked_all_pools);
}

#[test]
fn walk_options_keep_marker_order_and_limit_and_skip_the_local_filter() {
    let options = WalkOptions {
        marker: "photos/winter.png".into(),
        latest_only: true,
        ask_disks: "strict".into(),
        versions_sort: 1,
        limit: 42,
        filter: Some(std::sync::Arc::new(|_| false)),
    };
    let wire = options.marshal_msg(Vec::new()).unwrap();
    let wire = walk_versions_sort_order_marshal_msg(&options.versions_sort, wire).unwrap();
    let mut decoded = WalkOptions::default();
    let next = decoded.unmarshal_msg(&wire).unwrap();
    assert_eq!(serde_json::to_value(&decoded).unwrap(), serde_json::to_value(options).unwrap());
    assert!(decoded.filter.is_none());
    let mut order = 0;
    assert!(walk_versions_sort_order_unmarshal_msg(&mut order, next).unwrap().is_empty());
    assert_eq!(order, decoded.versions_sort);
}
