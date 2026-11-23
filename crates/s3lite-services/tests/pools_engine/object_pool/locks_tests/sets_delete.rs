use crate::env::*;
use s3lite_services::prelude::*;
use crate::object_pool::fixture::{PoolShape, TestServer};
use s3lite_ctx::{Ctx, CtxError};
use crate::object_pool::locks_tests::constants::BUCKET;
use crate::object_pool::locks_tests::lock_that::{all_in_millis, request, timed_out};

// ----------------------------------------------------------------------------- the locks of objects and the bulk delete

/// The names, `per_set` of each of the two sets of the pool, in the order of the set they hash to.
fn names_of_both_sets(pools: &ErasureServerPools, per_set: [usize; 2]) -> [Vec<String>; 2] {
    let mut names: [Vec<String>; 2] = [Vec::new(), Vec::new()];
    for number in 0..10_000 {
        let name = format!("object-{number}");
        let set = pools.server_pools[0].get_hashed_set_index(&name) as usize;
        if names[set].len() < per_set[set] {
            names[set].push(name);
        }
        if names[0].len() == per_set[0] && names[1].len() == per_set[1] {
            return names;
        }
    }
    panic!("not enough names for the two sets");
}

fn to_delete(names: &[String]) -> Vec<ObjectToDelete> {
    names.iter().map(|name| ObjectToDelete { object_v: s3lite_types::reloc::usage::ObjectV { object_name: name.clone(), ..Default::default() }, ..Default::default() }).collect()
}

fn fresh_results(count: usize) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
    (vec![DeletedObject::default(); count], (0..count).map(|_| None).collect())
}

async fn delete_in_sets(pools: &ErasureServerPools, ctx: &Ctx, objects: &[ObjectToDelete], timeout: &DynamicTimeout, results: &mut (Vec<DeletedObject>, Vec<Option<Error>>)) {
    delete_in_sets_with(pools, ctx, objects, (ObjectOptions::default(), timeout), results).await;
}

async fn delete_in_sets_with(pools: &ErasureServerPools, ctx: &Ctx, objects: &[ObjectToDelete], (options, timeout): (ObjectOptions, &DynamicTimeout), results: &mut (Vec<DeletedObject>, Vec<Option<Error>>)) {
    let request = SetsDelete { bucket: BUCKET, objects, options, timeout };
    pools.delete_objects_in_sets(ctx, request, &mut results.0, &mut results.1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bulk_delete_over_sets_with_separate_locks_deletes_every_group_and_keeps_the_position_of_each_result() {
    let server = TestServer::start_shaped("locks-bulk", &[PoolShape::new(2, 4)]).await;
    server.make_bucket(BUCKET).await;
    let pools = server.pools();
    // one name alone in its set (locked as one name) and three in the other (locked as a list of names)
    let [alone, group] = names_of_both_sets(&pools, [1, 3]);
    for name in alone.iter().chain(&group) {
        server.put_object(BUCKET, name, b"data").await;
    }
    let names = vec![group[0].clone(), "never-written".to_string(), alone[0].clone(), group[1].clone(), group[2].clone()];
    let objects = to_delete(&names);
    let mut results = fresh_results(objects.len());

    delete_in_sets(&pools, &Ctx::background(), &objects, &pools.deps.operation_timeout, &mut results).await;

    let (deleted, errs) = results;
    assert_eq!(deleted.len(), 5);
    for position in [0, 2, 3, 4] {
        assert!(errs[position].is_none(), "{position}: {:?}", errs[position]);
        assert!(deleted[position].found, "{position}");
        assert!(server.stat_object(BUCKET, &names[position], ObjectOptions::default()).await.is_err(), "{} is gone", names[position]);
    }
    assert!(errs[1].is_none(), "there is nothing to delete of an object that was never there, which is no error: {:?}", errs[1]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bulk_delete_by_a_request_that_is_canceled_fails_every_object_without_touching_the_storage() {
    let server = TestServer::start_shaped("locks-bulk-canceled", &[PoolShape::new(2, 4)]).await;
    server.make_bucket(BUCKET).await;
    let pools = server.pools();
    let [first, second] = names_of_both_sets(&pools, [2, 2]);
    let names: Vec<String> = first.into_iter().chain(second).collect();
    for name in &names {
        server.put_object(BUCKET, name, b"data").await;
    }
    let objects = to_delete(&names);
    let mut results = fresh_results(objects.len());
    let ctx = Ctx::background();
    ctx.cancel();

    delete_in_sets(&pools, &ctx, &objects, &pools.deps.operation_timeout, &mut results).await;

    for (position, error) in results.1.iter().enumerate() {
        let error = error.as_ref().unwrap_or_else(|| panic!("{position} did not fail"));
        assert!(s3lite_ctx::is_canceled(error), "{error:#}");
    }
    for name in &names {
        assert!(server.stat_object(BUCKET, name, ObjectOptions::default()).await.is_ok(), "{name} was deleted");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_group_whose_lock_is_held_elsewhere_fails_as_a_whole_and_the_other_group_is_deleted() {
    let server = TestServer::start_shaped("locks-bulk-held", &[PoolShape::new(2, 4)]).await;
    server.make_bucket(BUCKET).await;
    let pools = server.pools();
    let [blocked, free] = names_of_both_sets(&pools, [3, 3]);
    for name in blocked.iter().chain(&free) {
        server.put_object(BUCKET, name, b"data").await;
    }
    let holder = ObjectLayer::new_ns_lock(&*pools, BUCKET, &[blocked[1].as_str()]);
    let held = holder.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("the lock of one name");
    let names: Vec<String> = blocked.iter().cloned().chain(free.iter().cloned()).collect();
    let objects = to_delete(&names);
    let mut results = fresh_results(objects.len());

    delete_in_sets(&pools, &Ctx::background(), &objects, &all_in_millis(300), &mut results).await;
    holder.unlock_exclusive(held);

    for position in 0..3 {
        let error = results.1[position].as_ref().unwrap_or_else(|| panic!("{position} was deleted under a lock that is held"));
        assert!(timed_out(error), "{error:#}");
        assert!(server.stat_object(BUCKET, &names[position], ObjectOptions::default()).await.is_ok());
    }
    for position in 3..6 {
        assert!(results.1[position].is_none() && results.0[position].found, "{position}: {:?}", results.1[position]);
        assert!(server.stat_object(BUCKET, &names[position], ObjectOptions::default()).await.is_err());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_result_that_already_holds_an_error_keeps_it_when_the_set_refuses_the_delete() {
    let server = TestServer::start_shaped("locks-bulk-kept", &[PoolShape::new(2, 4)]).await;
    server.make_bucket(BUCKET).await;
    let pools = server.pools();
    let objects = to_delete(&["first".to_string(), "second".to_string()]);
    let mut results = fresh_results(2);
    results.0[0].object_name = "named before".to_string();
    results.1[0] = Some(anyhow!("refused before the delete"));
    let delete_all_versions = ObjectOptions { delete_all_versions: true, ..Default::default() };

    delete_in_sets_with(&pools, &Ctx::background(), &objects, (delete_all_versions, &pools.deps.operation_timeout), &mut results).await;

    assert_eq!(results.1[0].as_ref().map(ToString::to_string).as_deref(), Some("refused before the delete"), "the first error of a result stays");
    assert_eq!(results.0[0].object_name, "named before");
    assert!(results.1[1].is_some(), "a result without an error takes the error of the set, which cannot delete all versions at once");
}

fn lock_of(bucket: &str, object: &str, write: bool) -> ObjectLockRequest {
    ObjectLockRequest { bucket: bucket.to_string(), object: object.to_string(), write }
}

#[tokio::test(flavor = "multi_thread")]
async fn locks_of_several_objects_are_taken_once_per_name_as_a_write_lock_when_any_request_wants_one() {
    let server = TestServer::start_shaped("locks-objects", &[PoolShape::new(2, 4)]).await;
    let pools = server.pools();
    let ctx = Ctx::background();
    let short = all_in_millis(150);

    let requests = [lock_of("b", "shared", false), lock_of("b", "other", false), lock_of("b", "shared", true), lock_of("b", "shared", true), lock_of("b", "shared", false)];
    let (_, unlock) = ObjectLayer::lock_objects(&*pools, &ctx, &requests).await.expect("locks");

    let writer = pools.new_object_ns_lock("b", "shared").get_lock(&ctx, &short).await;
    assert!(writer.is_err(), "the name asked for twice, once for writing, is locked for writing");
    let reader = pools.new_object_ns_lock("b", "other").get_r_lock(&ctx, &short).await;
    assert!(reader.is_ok(), "a name that was asked for reading can be read by others");
    unlock();
    assert!(pools.new_object_ns_lock("b", "shared").get_lock(&ctx, &short).await.is_ok(), "released");
}
