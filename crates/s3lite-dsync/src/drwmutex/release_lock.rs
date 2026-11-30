use crate::dsync::Dsync;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use crate::lock_args::LockArgs;
use crate::locker::NetLocker;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use crate::drwmutex::log_lock::{is_locked, log, request_lock, with_timeout};
use crate::drwmutex::Granted;
use crate::drwmutex::LockAttempt;
use crate::drwmutex::ReleaseTarget;
use crate::drwmutex::drw_mutex_state::LockerSnapshot;

// Waits until we have either
//
// a) received all lock responses
// b) received too many 'non-'locks for quorum to be still possible
// c) timed out
//
// marks the lockers that granted the lock in `locks` and returns how many did not.
async fn collect_grants(
    ctx: &CancellationToken,
    receiver: &mut tokio::sync::mpsc::UnboundedReceiver<Granted>,
    locks: &mut [String],
    clients: usize,
    tolerance: isize,
) -> isize {
    let mut locks_failed: isize = 0;
    // Loop until we acquired all locks
    for _ in 0..clients {
        let failed = tokio::select! {
            grant = receiver.recv() => match grant {
                // Mark that this node has acquired the lock
                Some(grant) if grant.is_locked() => {
                    locks[grant.index] = grant.lock_uid.clone();
                    false
                }
                Some(_) => true,
                None => false,
            },
            // Capture timedout locks as failed or took too long
            _ = ctx.cancelled() => true,
        };
        if failed {
            locks_failed += 1;
            if locks_failed > tolerance {
                // We know that we are not going to get the lock anymore,
                // so exit out and release any locks that did get acquired
                break;
            }
        }
    }
    locks_failed
}

// The grants that arrive after the decision are released again (rx is closed once all lock tasks are done).
async fn release_abandoned(
    ctx: CancellationToken,
    ds: Arc<Dsync>,
    mut receiver: tokio::sync::mpsc::UnboundedReceiver<Granted>,
    rest_clnts: Vec<Option<Arc<dyn NetLocker>>>,
    rel: ReleaseTarget,
) {
    while let Some(grant_to_be_released) = receiver.recv().await {
        if grant_to_be_released.is_locked() {
            // release abandoned lock
            log("Releasing abandoned lock\n".to_string());
            send_release(&ctx, &ds, &rest_clnts[grant_to_be_released.index], &grant_to_be_released.lock_uid, &rel).await;
        }
    }
}

// The lock request to all nodes: the answers (by locker index) arrive on the returned channel, which is closed once
// all lock tasks are done.
fn broadcast_lock(rest_clnts: &[Option<Arc<dyn NetLocker>>], args: &LockArgs, is_read_lock: bool) -> UnboundedReceiver<Granted> {
    let (sender, receiver) = unbounded_channel::<Granted>();

    // Special context for NetLockers - do not use timeouts.
    // Also, pass the trace context info if found for debugging
    let net_lock_ctx = CancellationToken::new();
    // TODO(port): mcontext.ContextTraceKey / TraceCtxt propagation via ctx.Value

    for (index, locker) in rest_clnts.iter().enumerate() {
        // broadcast lock request to all nodes
        let (sender, locker, args, net_lock_ctx) = (sender.clone(), locker.clone(), args.clone(), net_lock_ctx.clone());
        tokio::spawn(async move {
            let locked = request_lock(locker, net_lock_ctx, &args, is_read_lock).await;
            let lock_uid = if locked { args.uid.clone() } else { String::new() };
            let _ = sender.send(Granted { index, lock_uid });
        });
    }
    receiver
}

// lock tries to acquire the distributed lock, returning true or false.
pub async fn lock(ctx: &CancellationToken, ds: &Arc<Dsync>, locks: &mut Vec<String>, attempt: &LockAttempt<'_>) -> bool {
    let snapshot = (ds.get_lockers)();
    lock_on_snapshot(ctx, ds, locks, attempt, &snapshot).await
}

pub(super) async fn lock_on_snapshot(
    ctx: &CancellationToken,
    ds: &Arc<Dsync>,
    locks: &mut Vec<String>,
    attempt: &LockAttempt<'_>,
    (rest_clnts, owner): &LockerSnapshot,
) -> bool {
    locks.clear();
    if rest_clnts.is_empty() {
        return false;
    }
    locks.resize_with(rest_clnts.len(), String::new);

    let args = LockArgs {
        owner: owner.clone(),
        uid: attempt.req.id.to_string(),
        resources: attempt.names.to_vec(),
        source: attempt.req.source.to_string(),
        quorum: Some(attempt.quorum as i64),
    };

    // Combined timeout for the lock attempt.
    let (ctx, _cancel) = with_timeout(ctx, ds.timeouts.acquire);

    // Create channel of results (Go: buffered channel of size equal to total number of nodes).
    let mut receiver = broadcast_lock(rest_clnts, &args, attempt.req.is_read_lock);

    let locks_failed = collect_grants(&ctx, &mut receiver, locks, rest_clnts.len(), attempt.tolerance).await;

    let rel = ReleaseTarget { owner: owner.clone(), is_read_lock: attempt.req.is_read_lock, names: attempt.names.to_vec(), tolerance: attempt.tolerance };
    let quorum_locked = check_quorum_locked(locks, attempt.quorum) && locks_failed <= attempt.tolerance;
    if !quorum_locked {
        log(format!("dsync: Unable to acquire lock in quorum {args:?}\n"));
        // Release all acquired locks without quorum.
        if !release_all(&ctx, ds, locks, rest_clnts, &rel).await {
            log(format!("Unable to release acquired locks, these locks will expire automatically {args:?}\n"));
        }
    }

    // We may have some unused results in rx, release them async.
    tokio::spawn(release_abandoned(ctx.clone(), ds.clone(), receiver, rest_clnts.clone(), rel));

    quorum_locked
}

// checkFailedUnlocks determines whether we have sufficiently unlocked all
// resources to ensure no deadlocks for future callers
pub fn check_failed_unlocks(locks: &[String], tolerance: isize) -> bool {
    let mut unlocks_failed: isize = 0;
    for lock_id in 0..locks.len() {
        if is_locked(&locks[lock_id]) {
            unlocks_failed += 1;
        }
    }

    // Unlock failures are higher than tolerance limit
    // for this instance of unlocker, we should let the
    // caller know that lock is not successfully released
    // yet.
    if locks.len() as isize - tolerance == tolerance {
        // In case of split brain scenarios where
        // tolerance is exactly half of the len(*locks)
        // then we need to make sure we have unlocked
        // upto tolerance+1 - especially for RUnlock
        // to ensure that we don't end up with active
        // read locks on the resource after unlocking
        // only half of the lockers.
        return unlocks_failed >= tolerance;
    }
    unlocks_failed > tolerance
}

// checkQuorumLocked determines whether we have locked the required quorum of underlying locks or not
pub fn check_quorum_locked(locks: &[String], quorum: isize) -> bool {
    let mut count: isize = 0;
    for uid in locks.iter() {
        if is_locked(uid) {
            count += 1;
        }
    }

    count >= quorum
}

// releaseAll releases all locks that are marked as locked
pub async fn release_all(
    ctx: &CancellationToken,
    ds: &Dsync,
    locks: &mut Vec<String>,
    rest_clnts: &[Option<Arc<dyn NetLocker>>],
    rel: &ReleaseTarget,
) -> bool {
    {
        let snapshot: Vec<String> = locks.clone();
        let mut futs = Vec::new();
        for lock_id in 0..rest_clnts.len() {
            let uid = snapshot[lock_id].clone();
            let locker = &rest_clnts[lock_id];
            futs.push(async move {
                let ok = send_release(ctx, ds, locker, &uid, rel).await;
                (lock_id, ok)
            });
        }
        let results = futures::future::join_all(futs).await; // wg.Wait()
        for (lock_id, ok) in results {
            if ok {
                locks[lock_id] = String::new();
            }
        }
    }

    // Return true if releaseAll was successful, otherwise we return 'false'
    // to indicate we haven't sufficiently unlocked lockers to avoid deadlocks.
    //
    // Caller may use this as an indication to call again.
    !check_failed_unlocks(locks, rel.tolerance)
}

// sendRelease sends a release message to a node that previously granted a lock
pub async fn send_release(_ctx: &CancellationToken, ds: &Dsync, locker: &Option<Arc<dyn NetLocker>>, uid: &str, rel: &ReleaseTarget) -> bool {
    let Some(locker) = locker else {
        log(format!("Unable to call RUnlock failed with {}\n", "netLocker is offline"));
        return false;
    };

    if uid.is_empty() {
        return false;
    }

    let args = LockArgs {
        owner: rel.owner.clone(),
        uid: uid.to_string(),
        resources: rel.names.clone(),
        ..Default::default()
    };

    let (net_lock_ctx, _cancel) = with_timeout(&CancellationToken::new(), ds.timeouts.unlock_call);

    // TODO(port): mcontext.ContextTraceKey / TraceCtxt propagation via ctx.Value

    let (kind, result) = if rel.is_read_lock {
        ("RUnlock", locker.r_unlock(net_lock_ctx, args.clone()).await)
    } else {
        ("Unlock", locker.unlock_exclusive(net_lock_ctx, args.clone()).await)
    };
    match result {
        Ok(released) => released,
        Err(error) => {
            log(format!("dsync: Unable to call {kind} failed with {} for {:?} at {}\n", error, args, locker.string()));
            false
        }
    }
}
