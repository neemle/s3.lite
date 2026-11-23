use parking_lot::Mutex as PMutex;
use crate::dsync::Dsync;
use crate::utils::backoff_wait;
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use crate::lock_args::LockArgs;
use crate::locker::NetLocker;
use rand::RngExt;
use anyhow::anyhow;
use crate::prelude::Result;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use crate::drwmutex::cancel_func::CancelFunc;
use crate::drwmutex::constants::{DRW_MUTEX_REFRESH_INTERVAL, DSYNC_LOG, LOCK_RETRY_MIN_INTERVAL};
use crate::drwmutex::drw_mutex_state::DRWMutexState;
use crate::drwmutex::drw_mutex::DRWMutex;
use crate::drwmutex::refresh_result::RefreshResult;

/// context.WithTimeout(parent, d). Must be called inside a tokio runtime.
pub fn with_timeout(parent: &CancellationToken, timeout: Duration) -> (CancellationToken, CancelFunc) {
    let child = parent.child_token();
    let c2 = child.clone();
    tokio::spawn(async move {
        tokio::select! {
            _ = tokio::time::sleep(timeout) => c2.cancel(),
            _ = c2.cancelled() => {}
        }
    });
    (child.clone(), CancelFunc(child))
}

// init(): lockRetryMinInterval = 250 * time.Millisecond, overridden by a millisecond count in the environment.
// Panics (like Go's init) when the value is not an unsigned integer.
pub fn retry_interval_from_env(lri: &str) -> Duration {
    if lri.is_empty() {
        return Duration::from_millis(250);
    }
    match lri.parse::<u64>() {
        Ok(millis) => Duration::from_millis(millis),
        Err(error) => panic!("{}", error),
    }
}

// log(format string, data ...any): callers pass an already formatted String.
pub fn log(text: String) {
    log_to(*DSYNC_LOG, &mut std::io::stdout(), text);
}

// logTo writes `s` to `w` when tracing is `enabled` (console.Printf).
pub fn log_to(enabled: bool, w: &mut dyn std::io::Write, text: String) {
    if enabled {
        let _ = w.write_all(text.as_bytes());
    }
}

pub fn is_locked(uid: &str) -> bool {
    !uid.is_empty()
}

// NewDRWMutex - initializes a new dsync RW mutex.
pub fn new_drw_mutex(clnt: Arc<Dsync>, names: Vec<String>) -> DRWMutex {
    let mut names = names;
    let (rest_clnts, _) = (clnt.get_lockers)();
    names.sort();
    DRWMutex {
        state: PMutex::new(DRWMutexState {
            write_locks: vec![String::new(); rest_clnts.len()],
            read_locks: vec![String::new(); rest_clnts.len()],
            cancel_refresh: None,
        }),
        names: names,
        clnt,
        refresh_interval: DRW_MUTEX_REFRESH_INTERVAL,
        lock_retry_min_interval: *LOCK_RETRY_MIN_INTERVAL,
    }
}

// Tolerance is not set, defaults to half of the locker clients. Quorum is effectively = total clients subtracted with
// tolerance limit; returns (tolerance, quorum).
pub(super) fn lock_quorum(clients: usize, is_read_lock: bool) -> (isize, isize) {
    let tolerance: isize = (clients / 2) as isize;
    let mut quorum: isize = clients as isize - tolerance;
    // In situations for write locks, as a special case
    // to avoid split brains we make sure to acquire
    // quorum + 1 when tolerance is exactly half of the
    // total locker clients.
    if !is_read_lock && quorum == tolerance {
        quorum += 1;
    }
    (tolerance, quorum)
}

pub async fn force_unlock(ctx: &CancellationToken, ds: &Dsync, id: &str) {
    let (ctx, _cancel) = with_timeout(ctx, ds.timeouts.force_unlock_call);

    let (rest_clnts, _) = (ds.get_lockers)();

    let args = LockArgs {
        uid: id.to_string(),
        ..Default::default()
    };

    // Send refresh request to all nodes
    let mut futs = Vec::new();
    for (_index, locker) in rest_clnts.iter().enumerate() {
        let ctx = ctx.clone();
        let args = args.clone();
        futs.push(async move {
            if let Some(locker) = locker {
                let _ = locker.force_unlock(ctx, args).await;
            }
        });
    }
    futures::future::join_all(futs).await; // wg.Wait()
}

// One refresh request to a locker: the answer (an unreachable locker is offline) goes to `tx`.
async fn refresh_one(
    locker: Option<Arc<dyn NetLocker>>,
    ctx: CancellationToken,
    args: LockArgs,
    timeout: Duration,
    sender: tokio::sync::mpsc::UnboundedSender<RefreshResult>,
) {
    let Some(locker) = locker else {
        let _ = sender.send(RefreshResult { offline: true, refreshed: false });
        return;
    };

    let (ctx, _cancel) = with_timeout(&ctx, timeout);

    match locker.refresh(ctx, args.clone()).await {
        Err(error) => {
            let _ = sender.send(RefreshResult { offline: true, refreshed: false });
            log(format!("dsync: Unable to call Refresh failed with {} for {:?} at {}\n", error, args, locker.string()));
        }
        Ok(refreshed) => {
            let _ = sender.send(RefreshResult { offline: false, refreshed });
            if !refreshed {
                log(format!("dsync: Refresh returned false for {:?} at {}\n", args, locker.string()));
            }
        }
    }
}

// Waits until we have either
//
// a) received all refresh responses
// b) received too many refreshed for quorum to be still possible
// c) timed out
//
// and returns how many lockers did not know the lock.
async fn tally_refreshes(
    ctx: &CancellationToken,
    receiver: &mut tokio::sync::mpsc::UnboundedReceiver<RefreshResult>,
    clients: usize,
    quorum: isize,
) -> Result<isize> {
    let (mut lock_not_found, mut lock_refreshed): (isize, isize) = (0, 0);
    for _ in 0..clients {
        let result = tokio::select! {
            result = receiver.recv() => result,
            // Refreshing is canceled
            _ = ctx.cancelled() => return Err(anyhow!("context canceled")),
        };
        if let Some(refresh_result) = result
            && !refresh_result.offline
        {
            if refresh_result.refreshed {
                lock_refreshed += 1;
            } else {
                lock_not_found += 1;
            }
            if lock_refreshed >= quorum || lock_not_found > clients as isize - quorum {
                break;
            }
        }
    }
    Ok(lock_not_found)
}

// Refresh the given lock in all nodes, return true to indicate if a lock
// does not exist in enough quorum nodes.
pub async fn refresh_lock(ctx: &CancellationToken, ds: &Arc<Dsync>, id: &str, _source: &str, quorum: isize) -> Result<bool> {
    let (rest_clnts, _) = (ds.get_lockers)();

    // Create channel for results (Go: buffered channel of size equal to total number of nodes).
    let (sender, mut receiver) = unbounded_channel::<RefreshResult>();

    let args = LockArgs {
        uid: id.to_string(),
        ..Default::default()
    };
    let refresh_call_timeout = ds.timeouts.refresh_call;

    for locker in rest_clnts.iter() {
        // Send refresh request to all nodes
        tokio::spawn(refresh_one(locker.clone(), ctx.clone(), args.clone(), refresh_call_timeout, sender.clone()));
    }
    drop(sender);

    let lock_not_found = tally_refreshes(ctx, &mut receiver, rest_clnts.len(), quorum).await?;

    // We may have some unused results in rx; dropping rx lets the tasks finish (their sends are ignored).
    drop(receiver);

    let no_quorum = lock_not_found > rest_clnts.len() as isize - quorum;
    Ok(no_quorum)
}

// One lock request to a locker: true when it granted the lock (a missing or failing locker did not).
pub(super) async fn request_lock(locker: Option<Arc<dyn NetLocker>>, ctx: CancellationToken, args: &LockArgs, is_read_lock: bool) -> bool {
    let Some(locker) = locker else {
        log("dsync: nil locker\n".to_string());
        return false;
    };
    let (kind, result) = if is_read_lock {
        ("RLock", locker.r_lock(ctx, args.clone()).await)
    } else {
        ("Lock", locker.lock_exclusive(ctx, args.clone()).await)
    };
    match result {
        Ok(locked) => locked,
        Err(error) => {
            log(format!("dsync: Unable to call {kind} failed with {} for {:?} at {}\n", error, args, locker.string()));
            false
        }
    }
}
