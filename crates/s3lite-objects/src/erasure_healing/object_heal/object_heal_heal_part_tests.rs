//! The bookkeeping one healed part leaves behind: a drive that wrote nothing, or could not close what
//! it wrote, stops taking the remaining parts, and the drives that finished learn the new data directory.

use crate::admin_types;
use crate::erasure_healing::object_heal::heal_exit::HealExit;
use crate::erasure_healing::object_heal::heal_plan::HealPlan;
use crate::erasure_healing::object_heal::heal_subject::HealSubject;
use crate::erasure_healing::object_heal::object_heal::ObjectHeal;
use crate::prelude::*;
use crate::restore_generation_tests::{drive, erasure_set};
use crate::*;
use s3lite_time::Timestamp;

#[test]
fn a_drive_that_wrote_nothing_or_could_not_close_its_shard_stops_taking_the_remaining_parts() {
    let healed = Arc::new(std::sync::Mutex::new(vec![7u8; 8]));
    let mut plan = HealPlan {
        latest_meta: FileInfo::default(),
        parts_metadata: (0..3).map(|_| FileInfo::default()).collect(),
        copy_parts_metadata: Vec::new(),
        latest_disks: Vec::new(),
        outdated_disks: (0..3)
            .map(|_| Some(Arc::new(drive::MetadataDrive::new(Ok(Vec::new()))) as Arc<dyn StorageAPI>))
            .collect(),
        disks_to_heal: 3,
        data_errs_by_part: HashMap::new(),
        erasure: Erasure::default(),
        tmp_id: "tmp-id".into(),
        src_data_dir: "src-dir".into(),
        dst_data_dir: "dst-dir".into(),
        inline_buffers: vec![None, None, Some(healed.clone())],
    };
    let part = ObjectPartInfo {
        number: 1,
        size: 8,
        actual_size: 8,
        index: vec![2],
        mod_time: Timestamp::from_secs_nanos(1_700_000_000, 0),
        checksums: Some(HashMap::from([("sha256".to_string(), "aa".to_string())])),
        ..Default::default()
    };
    let writers = vec![
        None,
        Some(new_streaming_bitrot_writer_buffer(healed.clone(), 8)),
        Some(new_streaming_bitrot_writer_buffer(healed.clone(), 8)),
    ];
    let close_errs = vec![None, Some(anyhow!("the shard could not be closed")), None];

    ObjectHeal::record_healed_part(&mut plan, &part, &writers, &close_errs);

    assert!(plan.outdated_disks[0].is_none(), "the drive that wrote no shard is dropped from the plan");
    assert!(plan.outdated_disks[1].is_none(), "the drive that could not close its shard is dropped from the plan");
    assert_eq!(plan.disks_to_heal, 1, "only the drive that finished remains to heal");
    assert!(
        plan.parts_metadata[0].parts.is_empty() && plan.parts_metadata[1].parts.is_empty(),
        "a dropped drive learns nothing about the part"
    );

    let taken = &plan.parts_metadata[2];
    assert_eq!(taken.data_dir, "dst-dir", "the drive that finished moves to the new data directory");
    assert_eq!(taken.parts.len(), 1);
    assert_eq!(taken.parts[0].number, 1);
    assert_eq!(
        taken.parts[0].checksums.as_ref().map(|sums| sums.len()),
        Some(1),
        "the checksums of the part travel to the drive that took it"
    );
    assert!(taken.inline_data(), "a shard held in memory is marked inline");
    assert_eq!(taken.data.as_deref(), Some(healed.lock().unwrap().as_slice()));
}

#[test]
fn a_part_without_checksums_is_recorded_without_any() {
    let healed = Arc::new(std::sync::Mutex::new(vec![9u8; 4]));
    let mut plan = HealPlan {
        latest_meta: FileInfo::default(),
        parts_metadata: (0..1).map(|_| FileInfo::default()).collect(),
        copy_parts_metadata: Vec::new(),
        latest_disks: Vec::new(),
        outdated_disks: vec![Some(Arc::new(drive::MetadataDrive::new(Ok(Vec::new()))) as Arc<dyn StorageAPI>)],
        disks_to_heal: 1,
        data_errs_by_part: HashMap::new(),
        erasure: Erasure::default(),
        tmp_id: "tmp-id".into(),
        src_data_dir: "src-dir".into(),
        dst_data_dir: "dst-dir".into(),
        inline_buffers: vec![Some(healed.clone())],
    };
    let part = ObjectPartInfo {
        number: 2,
        size: 4,
        actual_size: 4,
        index: vec![0],
        mod_time: Timestamp::from_secs_nanos(1_700_000_000, 0),
        checksums: Some(HashMap::new()),
        ..Default::default()
    };
    let writers = vec![Some(new_streaming_bitrot_writer_buffer(healed.clone(), 4))];
    let close_errs = vec![None];

    ObjectHeal::record_healed_part(&mut plan, &part, &writers, &close_errs);

    let taken = &plan.parts_metadata[0];
    assert_eq!(taken.parts.len(), 1);
    assert!(
        taken.parts[0].checksums.is_none(),
        "an empty checksum map is not stored as if the part carried some"
    );
    assert_eq!(plan.disks_to_heal, 1, "the drive that wrote and closed stays in the plan");
}

// What the shard files take of a part is laid out before any shard is read or written: a coding without a layout, and a
// part length no shard file can have, and a part of unknown length, stop the heal of the part there.
#[tokio::test]
async fn a_part_without_a_shard_layout_is_not_healed() {
    let set = erasure_set(vec![None; 4]);
    let ctx = s3lite_ctx::Ctx::background();
    let options = admin_types::HealOpts::default();
    let subject = HealSubject::new(&set, ObjectRef::new("reports", "report.csv"), "");
    let heal = ObjectHeal::new(&set, &ctx, subject, &options);
    for (erasure, size) in [(Erasure::default(), 8), (new_erasure(&ctx, 2, 2, 8).unwrap(), -2), (new_erasure(&ctx, 2, 2, 8).unwrap(), -1)] {
        let mut plan = HealPlan {
            latest_meta: FileInfo { parts: vec![ObjectPartInfo { number: 1, size, actual_size: size, ..Default::default() }], ..Default::default() },
            parts_metadata: Vec::new(),
            copy_parts_metadata: Vec::new(),
            latest_disks: Vec::new(),
            outdated_disks: Vec::new(),
            disks_to_heal: 0,
            data_errs_by_part: HashMap::new(),
            erasure,
            tmp_id: "tmp-id".into(),
            src_data_dir: "src-dir".into(),
            dst_data_dir: "dst-dir".into(),
            inline_buffers: Vec::new(),
        };
        let healed = heal.heal_part(&ctx, &mut plan, 0).await;
        assert!(matches!(healed, Err(HealExit::Failed(_))), "{size}");
        assert!(plan.inline_buffers.is_empty(), "nothing is rebuilt for it, {size}");
    }
}
