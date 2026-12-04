//! The bulk delete of a single pool whose sets do not share one lock table: the names of the request are grouped by
//! the set they hash to, every group takes the lock of its own set over all of its names in one acquisition, deletes
//! its sub-batch under it, and every result keeps the position it had in the request.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool_locks::{ErasureSetsErasureServerPoolLocks1, SetsDelete};
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::locking::RWLocker;

const FIRST: &[u8] = b"the bytes of the first object";
const SECOND: &[u8] = b"the bytes of the second object, which is longer";

/// The names of one DELETE request, each naming the name itself and no version.
fn to_delete(names: &[&str]) -> Vec<ObjectToDelete> {
    names
        .iter()
        .map(|name| ObjectToDelete { object_v: ObjectV { object_name: (*name).to_string(), ..Default::default() }, ..Default::default() })
        .collect()
}

/// `per_set` names for every set of the single pool of `pools`, in the order of the set they hash to. The pool
/// distributes a name over its sets by hashing it, exactly as the writers of the node do.
fn names_for_sets(pools: &ErasureServerPools, set_count: usize, per_set: usize) -> Vec<Vec<String>> {
    let mut names: Vec<Vec<String>> = vec![Vec::new(); set_count];
    for number in 0..10_000 {
        let name = format!("object-{number}");
        let set = pools.server_pools[0].get_hashed_set_index(&name) as usize;
        if names[set].len() < per_set {
            names[set].push(name);
        }
        if names.iter().all(|set| set.len() == per_set) {
            return names;
        }
    }
    panic!("the distribution of the pool gave no {per_set} names for every one of its {set_count} sets");
}

/// The whole budget of one lock acquisition; the minimum equals the timeout, so the wait of the test never shrinks.
fn budget(wait: Duration) -> Arc<DynamicTimeout> {
    new_dynamic_timeout(wait, wait)
}

async fn write(pools: &ErasureServerPools, object: &str, bytes: &[u8]) {
    let ctx = Ctx::background();
    let mut body = body_of(bytes);
    pools
        .put_object(&ctx, ObjectRef::new(WRITABLE_BUCKET, object), &mut body, Default::default())
        .await
        .expect("a drive in memory holds the write");
}

/// The answer of the node for one name: an error means the name is gone.
async fn read_outcome(pools: &ErasureServerPools, object: &str) -> Result<ObjectInfo> {
    pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, object, Default::default()).await
}

async fn gone(pools: &ErasureServerPools, object: &str) {
    let err = read_outcome(pools, object).await.err().expect("the name is no longer there");
    assert!(is_err_object_not_found(&err), "{object} is still readable: {err:#}");
}

async fn still_there(pools: &ErasureServerPools, object: &str) {
    read_outcome(pools, object).await.unwrap_or_else(|err| panic!("{object} should still be readable: {err:#}"));
}

/// A writer that takes the write lock of one name and holds it for the whole test.
async fn hold_write(pools: &ErasureServerPools, object: &str) -> (Arc<dyn RWLocker>, LockContext) {
    let lock = pools.new_object_ns_lock(WRITABLE_BUCKET, object);
    let held = lock.get_lock(&Ctx::background(), &budget(Duration::from_secs(30))).await.expect("the name is free at the start of the test");
    (lock, held)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bulk_delete_over_the_sets_of_a_distributed_node_deletes_every_group_and_keeps_the_position_of_each_result() {
    let (pools, _) = dist_writable_pools(2, 4);
    let sets = names_for_sets(&pools, 2, 2);
    for name in sets.iter().flatten() {
        write(&pools, name, FIRST).await;
    }
    // One name of each set, a name nothing ever wrote, and the names in the order of the request, not of their set.
    let names: Vec<String> = vec![sets[1][0].clone(), "never-written.txt".to_string(), sets[0][0].clone(), sets[0][1].clone(), sets[1][1].clone()];
    let ctx = Ctx::background();

    let (deleted, errs) = pools.delete_objects(&ctx, WRITABLE_BUCKET, to_delete(&names.iter().map(String::as_str).collect::<Vec<_>>()), Default::default()).await;

    assert_eq!(deleted.len(), 5);
    assert!(errs.iter().all(Option::is_none), "every name of the request was deleted by its own set: {errs:?}");
    for position in [0, 2, 3, 4] {
        assert_eq!(deleted[position].object_name, names[position], "the result of a name must keep its position");
        assert!(deleted[position].found, "{} was held by a set of the pool", names[position]);
        gone(&pools, &names[position]).await;
    }
    assert_eq!(deleted[1].object_name, "never-written.txt");
    assert!(deleted[1].found, "the set answered the removal of a name it does not hold without an error, which is a done delete here as it is for a local node");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bulk_delete_of_a_request_that_was_canceled_fails_every_name_of_every_group_without_touching_the_storage() {
    let (pools, _) = dist_writable_pools(2, 4);
    let sets = names_for_sets(&pools, 2, 2);
    for name in sets.iter().flatten() {
        write(&pools, name, SECOND).await;
    }
    let names: Vec<String> = sets.iter().flatten().cloned().collect();
    let ctx = Ctx::background();
    ctx.cancel();

    let (_deleted, errs) = pools.delete_objects(&ctx, WRITABLE_BUCKET, to_delete(&names.iter().map(String::as_str).collect::<Vec<_>>()), Default::default()).await;

    for (position, err) in errs.iter().enumerate() {
        let err = err.as_ref().unwrap_or_else(|| panic!("{} did not fail although the request was over", names[position]));
        assert!(s3lite_ctx::is_canceled(err), "the group of {} reported the end of the request: {err:#}", names[position]);
    }
    for name in &names {
        still_there(&pools, name).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_group_whose_lock_another_writer_holds_fails_as_a_whole_while_the_other_group_is_deleted() {
    let (pools, _) = dist_writable_pools(2, 4);
    let sets = names_for_sets(&pools, 2, 3);
    for name in sets.iter().flatten() {
        write(&pools, name, FIRST).await;
    }
    let (holder, held) = hold_write(&pools, &sets[0][1]).await;
    let names: Vec<String> = sets[0].iter().chain(sets[1].iter()).cloned().collect();
    let objects = to_delete(&names.iter().map(String::as_str).collect::<Vec<_>>());
    let mut deleted = vec![DeletedObject::default(); names.len()];
    let mut errs: Vec<Option<Error>> = (0..names.len()).map(|_| None).collect();
    let short = budget(Duration::from_millis(300));
    let request = SetsDelete { bucket: WRITABLE_BUCKET, objects: &objects, options: Default::default(), timeout: &short };

    pools.delete_objects_in_sets(&Ctx::background(), request, &mut deleted, &mut errs).await;
    holder.unlock_exclusive(held);

    for position in 0..3 {
        let err = errs[position].as_ref().unwrap_or_else(|| panic!("{} was deleted under a lock another writer holds", names[position]));
        assert!(s3lite_errkit::find::<_, OperationTimedOut>(err).is_some(), "the whole group of the held name waited for its lock and lost it: {err:#}");
        still_there(&pools, &names[position]).await;
    }
    for position in 3..6 {
        assert!(errs[position].is_none(), "the group of the other set ran anyway: {errs:?}");
        assert!(deleted[position].found, "{} was held by the set of its own group", names[position]);
        gone(&pools, &names[position]).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_result_that_already_holds_an_error_keeps_it_and_a_group_that_refuses_the_delete_gives_its_error_to_the_results_without_one() {
    let (pools, _) = dist_writable_pools(2, 4);
    let objects = to_delete(&["first.txt", "second.txt"]);
    let mut deleted = vec![DeletedObject::default(); 2];
    let mut errs: Vec<Option<Error>> = (0..2).map(|_| None).collect();
    deleted[0].object_name = "named before".to_string();
    errs[0] = Some(anyhow!("refused before the delete"));
    let purge = ObjectOptions { delete_all_versions: true, ..Default::default() };
    let request = SetsDelete { bucket: WRITABLE_BUCKET, objects: &objects, options: purge, timeout: &pools.deps.operation_timeout };

    pools.delete_objects_in_sets(&Ctx::background(), request, &mut deleted, &mut errs).await;

    assert_eq!(errs[0].as_ref().map(ToString::to_string).as_deref(), Some("refused before the delete"), "the first error of a result is never replaced by the answer of a set");
    assert_eq!(deleted[0].object_name, "named before", "and neither is the result it already carries");
    let err = errs[1].as_ref().expect("a group that cannot purge all versions answers its own error");
    assert!(s3lite_errkit::find::<_, NotImplemented>(err).is_some(), "the pools purge one version at a time: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_locks_of_one_name_asked_for_several_times_are_taken_once_and_a_write_among_them_makes_the_lock_a_write() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background();
    let requests: Vec<ObjectLockRequest> = ["a/one.txt", "a/one.txt", "a/one.txt", "a/one.txt", "a/two.txt"]
        .iter()
        .enumerate()
        .map(|(index, object)| ObjectLockRequest { bucket: WRITABLE_BUCKET.into(), object: (*object).into(), write: index == 2 })
        .collect();

    let (_lock_ctx, unlock) = pools.lock_objects(&ctx, &requests).await.expect("the node takes the locks of a copy in one transaction");

    let lock = pools.new_object_ns_lock(WRITABLE_BUCKET, "a/one.txt");
    let blocked = lock.get_r_lock(&Ctx::background(), &budget(Duration::from_millis(300))).await;
    assert!(blocked.is_err(), "the name was locked once, and for writing, so not even a reader passes it");
    let other = pools
        .new_object_ns_lock(WRITABLE_BUCKET, "a/two.txt")
        .get_lock(&Ctx::background(), &budget(Duration::from_millis(300)))
        .await;
    assert!(other.is_err(), "the second name of the copy is held as well");
    let reader = pools
        .new_object_ns_lock(WRITABLE_BUCKET, "a/two.txt")
        .get_r_lock(&Ctx::background(), &budget(Duration::from_millis(300)))
        .await
        .expect("a name locked for reading lets a reader in");
    pools.new_object_ns_lock(WRITABLE_BUCKET, "a/two.txt").r_unlock(reader);
    unlock();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_locks_of_a_node_of_two_pools_are_taken_in_one_domain() {
    let (pools, _) = writable_pools(2, 4);
    let requests: Vec<ObjectLockRequest> = ["a/one.txt", "b/two.txt"].iter().map(|object| ObjectLockRequest { bucket: WRITABLE_BUCKET.into(), object: (*object).into(), write: true }).collect();

    let (_lock_ctx, unlock) = pools.lock_objects(&Ctx::background(), &requests).await.expect("the node takes the locks of both names");

    for name in ["a/one.txt", "b/two.txt"] {
        let blocked = pools.new_object_ns_lock(WRITABLE_BUCKET, name).get_lock(&Ctx::background(), &budget(Duration::from_millis(300))).await;
        assert!(blocked.is_err(), "the write lock of {name} is held");
    }
    unlock();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_locks_of_a_distributed_node_are_taken_in_the_domain_of_the_set_each_name_hashes_to() {
    let (pools, _) = dist_writable_pools(2, 4);
    let sets = names_for_sets(&pools, 2, 1);
    let ctx = Ctx::background();
    let requests: Vec<ObjectLockRequest> = sets
        .iter()
        .flatten()
        .map(|object| ObjectLockRequest { bucket: WRITABLE_BUCKET.into(), object: object.clone(), write: true })
        .collect();

    let (_lock_ctx, unlock) = pools.lock_objects(&ctx, &requests).await.expect("the locks of both sets are taken in one transaction");

    for name in sets.iter().flatten() {
        let blocked = pools
            .new_object_ns_lock(WRITABLE_BUCKET, name)
            .get_lock(&Ctx::background(), &budget(Duration::from_millis(300)))
            .await;
        assert!(blocked.is_err(), "the write lock of {} of its own set is held", name);
    }
    unlock();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sets_of_a_single_node_share_one_lock_table_and_those_of_a_distributed_node_do_not() {
    let (local, _) = local_sets_writable_pools(2, 4);
    let (distributed, _) = dist_writable_pools(2, 4);
    let (one_set, _) = writable_pools(1, 4);

    assert!(local.server_pools[0].shares_local_ns_lock(), "two sets of one node are one lock domain");
    assert!(!distributed.server_pools[0].shares_local_ns_lock(), "every set of a distributed node locks through its own lockers");
    assert!(one_set.server_pools[0].shares_local_ns_lock(), "the one set of a pool is its own domain");
}
