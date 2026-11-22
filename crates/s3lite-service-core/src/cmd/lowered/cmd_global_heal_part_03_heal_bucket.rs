//! Items lowered out of `cmd/global_heal/part_03_heal_bucket` so that the crates form a DAG (services split, phase A).

use crate::cmd::AllHealState;
use crate::cmd::BG_HEALING_UUID;
use crate::cmd::HealSource;
use anyhow::Result;
use s3lite_admin_types as admin_types;

pub async fn heal_bucket(bg: &AllHealState, bucket: &str, _scan: admin_types::HealScanMode) -> Result<()> {
    // Get background heal sequence to send elements to heal
    if let Some(bg_seq) = bg.get_heal_sequence_by_token(BG_HEALING_UUID).0 {
        return bg_seq.queue_heal_task(HealSource { bucket: bucket.to_string(), ..Default::default() }, admin_types::HEAL_ITEM_BUCKET).await;
    }
    Ok(())
}

// healObject sends the given object/version to the background healing workers
pub async fn perform_heal_object(bg: &AllHealState, bucket: &str, object: &str, version_id: &str, scan: admin_types::HealScanMode) -> Result<()> {
    // Get background heal sequence to send elements to heal
    if let Some(bg_seq) = bg.get_heal_sequence_by_token(BG_HEALING_UUID).0 {
        return bg_seq.perform_heal_object(bucket, object, version_id, scan).await;
    }
    Ok(())
}
