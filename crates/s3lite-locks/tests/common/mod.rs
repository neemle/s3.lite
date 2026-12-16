//! Helpers shared by the integration tests of the lock table.
#![allow(dead_code)]
use s3lite_dsync::LockArgs;
use s3lite_host_ports::HostBed;
use s3lite_locks::LocalLocker;
use tokio_util::sync::CancellationToken;

/// The source a listing read names itself with: the only lock request that waits for a writer to leave.
pub const LISTING_READ: &str = "[metacache-server-pool.go:42:(*erasureServerPools).listingRLock()]";

pub fn locker() -> LocalLocker {
    let bed: &'static HostBed = Box::leak(Box::new(HostBed::new()));
    LocalLocker::new(bed.ports(), Box::new(|| "node-1:9000".to_string()))
}

pub fn args(uid: &str, resources: &[&str]) -> LockArgs {
    LockArgs {
        uid: uid.to_string(),
        resources: resources.iter().map(|resource| (*resource).to_string()).collect(),
        owner: "owner".to_string(),
        source: "[caller.rs:1:()]".to_string(),
        quorum: Some(1),
    }
}

pub fn listing_args(uid: &str, resources: &[&str]) -> LockArgs {
    LockArgs { source: LISTING_READ.to_string(), ..args(uid, resources) }
}

pub fn token() -> CancellationToken {
    CancellationToken::new()
}

pub fn cancelled_token() -> CancellationToken {
    let token = CancellationToken::new();
    token.cancel();
    token
}
