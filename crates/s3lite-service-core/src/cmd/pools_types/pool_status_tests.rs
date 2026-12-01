use super::{DecomBucketInfo, PoolDecommissionInfo, PoolStatus};
use s3lite_time::Timestamp;

#[test]
fn a_saved_pool_keeps_the_scope_and_progress_needed_to_resume_drainage() {
    let started = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let updated = Timestamp::from_secs_nanos(1_700_000_300, 0);
    let pool = PoolStatus {
        id: 3,
        cmd_line: "/mnt/drive{1...4}".into(),
        last_update: updated,
        decommission: Some(PoolDecommissionInfo {
            start_time: started,
            start_size: 100,
            total_size: 200,
            current_size: 40,
            failed: true,
            queued_buckets: vec!["photos".into()],
            decommissioned_buckets: vec!["archive".into()],
            bucket: "photos".into(),
            prefix: "2024/".into(),
            object: "2024/cover.jpg".into(),
            items_decommissioned: 11,
            items_decommission_failed: 2,
            bytes_done: 60,
            bytes_failed: 5,
            ..Default::default()
        }),
    };

    let serialized = pool.marshal_msg(Vec::new()).unwrap();
    let mut decoded = PoolStatus::default();
    assert!(decoded.unmarshal_msg(&serialized).unwrap().is_empty());
    assert_eq!(decoded.id, 3);
    assert_eq!(decoded.cmd_line, "/mnt/drive{1...4}");
    assert_eq!(decoded.last_update, updated);
    let progress = decoded.decommission.as_ref().unwrap();
    assert_eq!(progress.start_time, started);
    assert_eq!((progress.start_size, progress.total_size, progress.current_size), (100, 200, 40));
    assert!(!progress.complete && progress.failed && !progress.canceled);
    assert_eq!(progress.queued_buckets, ["photos"]);
    assert!(progress.is_bucket_decommissioned("archive"));
    assert_eq!((&*progress.bucket, &*progress.prefix, &*progress.object), ("photos", "2024/", "2024/cover.jpg"));
    assert_eq!((progress.items_decommissioned, progress.items_decommission_failed), (11, 2));
    assert_eq!((progress.bytes_done, progress.bytes_failed), (60, 5));
    assert_eq!(progress.marshal_msg(Vec::new()).unwrap(), progress.encode_msg(Vec::new()));

    let mut snapshot = decoded.duplicate();
    assert!(snapshot.decommission.as_mut().unwrap().bucket_pop("photos"));
    assert_eq!(decoded.decommission.as_ref().unwrap().queued_buckets, ["photos"]);

    let untouched = PoolStatus { decommission: None, ..pool };
    let encoded = untouched.marshal_msg(Vec::new()).unwrap();
    assert!(decoded.unmarshal_msg(&encoded).unwrap().is_empty());
    assert!(decoded.decommission.is_none());
}

#[test]
fn retrying_a_queued_bucket_preserves_the_single_entry_until_it_finishes() {
    let mut progress = PoolDecommissionInfo::default();
    let archive = DecomBucketInfo { name: "archive".into(), ..Default::default() };
    let photos = DecomBucketInfo { name: "photos".into(), ..Default::default() };
    progress.bucket_push(&archive);
    progress.bucket_push(&photos);
    progress.bucket_push(&photos);
    assert_eq!(progress.queued_buckets, ["archive", "photos"]);

    progress.object = "cover.jpg".into();
    assert!(progress.bucket_pop("archive"));
    assert_eq!(progress.bucket, "photos");
    assert_eq!(progress.object, "cover.jpg");
    assert!(!progress.is_bucket_decommissioned("photos"));
    assert!(progress.bucket_pop("photos"));
    assert!(progress.queued_buckets.is_empty());
    assert!(progress.bucket.is_empty() && progress.prefix.is_empty() && progress.object.is_empty());
    assert_eq!(progress.decommissioned_buckets, ["archive", "photos"]);
}
