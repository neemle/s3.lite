//! The tier ownership of one name over the pools of a node whose drives are all in memory: the remote copies the drives
//! of every pool point at, the drive that holds nothing for the name, the drive whose answer cannot be read or parsed,
//! the caller that is gone, and the cleanup a live reference refuses.
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool::tier_fixture_tests::*;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::{StoragePath, VersionLoc};
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_types::cmd::UpdateMetadataOpts;
use s3lite_types::reloc::xl_consts::ReadOptions;

mod tier_history_ownership;
mod copy_cleanup_records;

const BODY: &[u8] = b"the bytes of the object the pools hold";

/// The write of one object through the pools layer, as a client of a non-versioned bucket does it.
async fn write(pools: &ErasureServerPools) -> ObjectInfo {
    let mut body = body_of(BODY);
    pools.put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, Default::default()).await.unwrap()
}

/// The node of two pools whose drives are in memory, holding one tiered version of the writable name.
async fn tiered_node() -> Arc<ErasureServerPools> {
    let (pools, _) = writable_pools(2, 4);
    install_tier_services(&pools);
    let written = write(&pools).await;
    tier_a_version(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, &written).await;
    pools
}

/// The remote copy a cleanup is asked to remove.
fn tuple(tier: &str, object: &str, version_id: &str) -> TierRemoteTuple {
    TierRemoteTuple { tier: tier.to_string(), object: object.to_string(), version_id: version_id.to_string() }
}

/// The node whose drives replaced the tiered version with a new write: the drives that held the version hold the
/// entry of the new version and, next to it, the free-version record of the copy the tier still holds.
async fn freed_node() -> (Arc<ErasureServerPools>, Arc<MemoryTier>, Vec<Arc<TestDrive>>) {
    let (pools, drives) = writable_pools(2, 4);
    let tier = install_tier_services(&pools);
    let written = write(&pools).await;
    tier_a_version(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, &written).await;
    let holding: Vec<_> = drives.iter().filter(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)).collect();
    assert!(!holding.is_empty(), "the transition left the version on a drive");
    for drive in holding {
        drive.record_freed_tier_version(WRITABLE_BUCKET, WRITABLE_OBJECT).expect("the drive records the copy it freed");
    }
    (pools, tier, drives)
}

/// The copy a drive of the freed node recorded as freed.
async fn freed_copy(pools: &ErasureServerPools) -> TierRemoteTuple {
    let history = history_of(pools, &Ctx::background()).await;
    assert!(!history.free.is_empty(), "the drives of the freed node record a freed copy");
    history.free[0].tuple.clone()
}

/// The history of the writable name over every drive of every pool.
async fn history_of(pools: &ErasureServerPools, ctx: &Ctx) -> TierHistory {
    pools.read_tier_history(ctx, WRITABLE_BUCKET, WRITABLE_OBJECT).await.unwrap()
}

/// The node whose drives name a transition that completed with some of its tier fields cleared, and replaced by a write.
async fn half_named_freed_node(keep_tier: bool) -> Arc<ErasureServerPools> {
    let (pools, drives) = writable_pools(2, 4);
    install_tier_services(&pools);
    write(&pools).await;
    let holding: Vec<_> = drives.iter().filter(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)).collect();
    let path = StoragePath::new(WRITABLE_BUCKET.to_string(), WRITABLE_OBJECT.to_string());
    let loc = VersionLoc { origvolume: WRITABLE_BUCKET.to_string(), path: path.clone(), version_id: String::new() };
    let mut half_named = holding[0].read_version(&Ctx::background(), loc, ReadOptions::default()).await.unwrap();
    half_named.transition_status = "complete".to_string();
    half_named.transition_tier = if keep_tier { TIER_NAME.to_string() } else { String::new() };
    half_named.transitioned_obj_name.clear();
    half_named.transition_version_id.clear();
    for drive in &holding {
        drive.update_metadata(&Ctx::background(), path.clone(), half_named.clone(), UpdateMetadataOpts::default()).await.unwrap();
        drive.record_freed_tier_version(WRITABLE_BUCKET, WRITABLE_OBJECT).expect("the drive records the copy it freed");
    }
    pools
}
