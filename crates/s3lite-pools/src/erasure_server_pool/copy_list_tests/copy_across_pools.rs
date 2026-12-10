use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_of_a_name_onto_itself_updates_the_name_in_place_and_gives_the_lock_back() {
    let (pools, drives) = writable_pools(1, 4);
    write(&pools).await;
    let info = source_info(&pools, Default::default()).await;

    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, true), Default::default(), Default::default())).await.expect("a copy onto the same name");

    assert_eq!((copied.name.as_str(), copied.size), (WRITABLE_OBJECT, BODY.len() as i64), "the copy answers with the name and the size it read");
    assert_eq!(read_back(&pools, WRITABLE_OBJECT).await, BODY, "an in-place copy of the same name leaves the content where it is");
    assert!(drives.iter().all(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)), "one pool keeps the one copy it already had");

    let lock = name_lock(&pools);
    match lock.get_lock(&Ctx::background(), &short_budget()).await {
        Ok(held) => lock.unlock_exclusive(held),
        Err(err) => panic!("the copy of the name left the destination locked: {err:#}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_whose_caller_holds_the_lock_of_the_name_is_not_made_to_wait_for_it() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools).await;
    let info = source_info(&pools, Default::default()).await;

    let lock = name_lock(&pools);
    let held = lock.get_lock(&Ctx::background(), &short_budget()).await.expect("the caller takes the lock of the name first");

    let dst_opts = ObjectOptions { no_lock: true, ..Default::default() };
    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, true), Default::default(), dst_opts)).await;
    lock.unlock_exclusive(held);

    assert!(copied.is_ok(), "a caller that says it holds the lock is not asked to take it again: {:#}", copied.unwrap_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_that_cannot_take_the_lock_of_the_destination_is_refused_before_it_writes() {
    let (pools, drives) = writable_pools(1, 4);
    write(&pools).await;
    let info = source_info(&pools, Default::default()).await;

    let ctx = Ctx::background();
    ctx.cancel();
    let refused = pools.copy_object(&ctx, copy_of(WRITABLE_OBJECT, COPY_NAME, copy_source(info, false), Default::default(), Default::default())).await;

    let err = refused.expect_err("a caller that is gone cannot lock the destination name");
    assert!(s3lite_ctx::is_canceled(&err), "the lock of the name is what the copy waits for: {err:#}");
    assert!(pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, COPY_NAME, Default::default()).await.is_err(), "the destination was never written");
    assert!(drives.iter().all(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)), "the source name is left as it was");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_to_another_name_writes_the_content_of_the_source_again_under_the_new_name() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools).await;
    let info = source_info(&pools, Default::default()).await;

    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, COPY_NAME, copy_source(info, false), Default::default(), Default::default())).await.expect("a copy to another name");

    assert_eq!((copied.name.as_str(), copied.size), (COPY_NAME, BODY.len() as i64), "the destination is a written object of its own");
    assert_eq!(read_back(&pools, COPY_NAME).await, BODY, "the bytes of the source are the bytes of the destination");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_that_has_to_write_the_content_but_carries_no_reader_is_refused() {
    let (pools, drives) = writable_pools(1, 4);
    write(&pools).await;
    let info = source_info(&pools, Default::default()).await;

    let refused = copy(&pools, copy_of(WRITABLE_OBJECT, COPY_NAME, copy_source_without_reader(info, false), Default::default(), Default::default())).await;

    let err = refused.expect_err("a copy of the content needs the content");
    assert!(s3lite_errkit::has(&err, &RequestError::InvalidArgument), "the object layer says the request is bad rather than writing an empty object: {err:#}");
    assert!(pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, COPY_NAME, Default::default()).await.is_err(), "nothing was written for the destination");
    assert!(drives.iter().all(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)), "the source keeps its content");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_that_brings_its_own_plan_is_not_planned_again_and_rewrites_the_content() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools).await;
    let info = source_info(&pools, Default::default()).await;

    let plan = CopyObjectPlan { pool_idx: 0, rewrite: true };
    let dst_opts = ObjectOptions { copy_plan: Some(Arc::new(plan)), ..Default::default() };
    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, true), Default::default(), dst_opts)).await.expect("a copy whose plan the caller made");

    assert_eq!(copied.size, BODY.len() as i64, "the plan asked for a rewrite, so the destination holds the bytes again");
    assert_eq!(read_back(&pools, WRITABLE_OBJECT).await, BODY, "the name is still served with the content it was given");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_of_one_version_onto_itself_in_a_versioned_bucket_updates_that_version_in_place() {
    let (pools, _) = writable_pools(1, 4);
    let mut body = body_of(BODY);
    let written = (&*pools).put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, versioned()).await.unwrap();
    let ids = at_version(&written.version_id);
    let info = source_info(&pools, ids.clone()).await;

    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, true), ids.clone(), ids)).await.expect("a copy that addresses one version of the name");

    assert_eq!(copied.version_id, written.version_id, "the copy updated the version it addressed instead of making a new one");
    assert_eq!(read_back(&pools, WRITABLE_OBJECT).await, BODY, "the version keeps the content it had");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_of_a_version_to_a_new_version_of_the_same_name_references_the_content_it_already_has() {
    let (pools, drives) = writable_pools(1, 4);
    let mut body = body_of(BODY);
    let first = (&*pools).put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, versioned()).await.unwrap();
    let info = source_info(&pools, at_version(&first.version_id)).await;

    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, true), at_version(&first.version_id), versioned())).await.expect("a copy that makes a new version of the name");

    assert!(!copied.version_id.is_empty() && copied.version_id != first.version_id, "the copy made another version of the name: {}", copied.version_id);
    assert_eq!(read_back(&pools, WRITABLE_OBJECT).await, BODY, "the newest version is served from the content the first version wrote");
    assert_eq!(drives.iter().filter(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)).count(), drives.len(), "a reference costs no new shards on the drives");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_of_a_name_whose_content_is_of_the_older_format_is_rewritten_with_the_bytes() {
    let (pools, _) = writable_pools(1, 4);
    let mut body = body_of(BODY);
    let first = (&*pools).put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, versioned()).await.unwrap();
    let mut info = copy_source(source_info(&pools, at_version(&first.version_id)).await, true);
    info.legacy = true;

    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, info, at_version(&first.version_id), versioned())).await.expect("a copy of a version the drives hold in the older format");

    assert_ne!(copied.version_id, first.version_id, "the new version is written in the current format");
    assert_eq!(copied.size, BODY.len() as i64, "the rewrite carried the content of the source again");
    assert_eq!(read_back(&pools, WRITABLE_OBJECT).await, BODY, "the name is served with the rewritten content");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_to_another_name_over_two_pools_places_the_copy_in_one_pool_and_leaves_the_source() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, Default::default()).await;
    let info = source_info(&pools, Default::default()).await;

    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, COPY_NAME, copy_source(info, false), Default::default(), Default::default())).await.expect("a copy of a name to another name over two pools");

    assert_eq!((copied.name.as_str(), copied.size), (COPY_NAME, BODY.len() as i64), "the destination is a written object of its own");
    assert_eq!(read_back(&pools, COPY_NAME).await, BODY, "the copy is served from the pool it was placed in");
    let placed = [pool_holds(&drives, 0, COPY_NAME), pool_holds(&drives, 1, COPY_NAME)];
    assert_eq!(placed.iter().filter(|held| **held).count(), 1, "a new name is placed in exactly one pool of the node: {placed:?}");
    assert!(pool_holds(&drives, 0, WRITABLE_OBJECT), "the source name keeps the copy the node wrote for it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_of_a_name_two_pools_hold_that_reconciles_the_replicas_leaves_one_copy() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, Default::default()).await;
    write_into_pool(&pools, 1, Default::default()).await;
    let info = source_info(&pools, Default::default()).await;

    let dst_opts = ObjectOptions { replica_lock_reconcile: true, ..Default::default() };
    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, false), Default::default(), dst_opts)).await.expect("a copy that writes the name again in one pool");

    assert_eq!(copied.size, BODY.len() as i64, "the pool the copy chose holds the content again");
    assert_ne!(pool_holds(&drives, 0, WRITABLE_OBJECT), pool_holds(&drives, 1, WRITABLE_OBJECT), "the other pool gave its copy of the name up once the replacement was committed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_of_a_replicated_write_over_two_pools_retires_no_copy_of_the_name() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, Default::default()).await;
    write_into_pool(&pools, 1, Default::default()).await;
    let info = source_info(&pools, Default::default()).await;

    let dst_opts = ObjectOptions { replication_request: true, ..Default::default() };
    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, false), Default::default(), dst_opts)).await.expect("a copy a replication asked for");

    assert_eq!(copied.size, BODY.len() as i64, "the replicated write landed in the pool it was told to write");
    assert!(pool_holds(&drives, 0, WRITABLE_OBJECT) && pool_holds(&drives, 1, WRITABLE_OBJECT), "a replicated write is not the reconciler of the name: every pool keeps its copy");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_that_moves_data_between_the_pools_of_a_name_keeps_the_copy_of_the_other_pool() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, versioned()).await;
    write_into_pool(&pools, 1, versioned()).await;
    let newest = source_info(&pools, versioned()).await;
    let src_opts = at_version(&newest.version_id);

    let dst_opts = ObjectOptions { replica_lock_reconcile: true, data_movement: true, ..versioned() };
    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(newest.clone(), true), src_opts, dst_opts)).await.expect("a movement that copies a version to a new version of the same name");

    assert!(!copied.version_id.is_empty() && copied.version_id != newest.version_id, "the movement made its own version of the name: {}", copied.version_id);
    assert!(pool_holds(&drives, 0, WRITABLE_OBJECT) && pool_holds(&drives, 1, WRITABLE_OBJECT), "a movement cleans up the copy it moved itself: the reconciler retires nothing here");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reconciled_copy_that_never_wrote_the_name_retires_no_copy_of_the_other_pool() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, Default::default()).await;
    write_into_pool(&pools, 1, Default::default()).await;
    let info = source_info(&pools, Default::default()).await;

    let dst_opts = ObjectOptions { replica_lock_reconcile: true, ..Default::default() };
    let refused = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source_without_reader(info, false), Default::default(), dst_opts)).await;

    let err = refused.expect_err("a reconciled copy of the content needs the content");
    assert!(s3lite_errkit::has(&err, &RequestError::InvalidArgument), "the copy is refused before any pool is cleaned up: {err:#}");
    assert!(pool_holds(&drives, 0, WRITABLE_OBJECT) && pool_holds(&drives, 1, WRITABLE_OBJECT), "retiring the copies of the name happens only after a committed replacement");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_metadata_copy_of_one_version_two_pools_hold_that_does_not_reconcile_the_replicas_changes_the_pool_it_chose_only() {
    let (pools, drives) = writable_pools(2, 4);
    let older = ObjectOptions { m_time: at(1_700_000_100), versioned: true, version_id: V_ONE.into(), ..tagged("a=1") };
    let newer = ObjectOptions { m_time: at(1_700_000_300), versioned: true, version_id: V_ONE.into(), ..tagged("b=2") };
    write_into_pool(&pools, 0, older).await;
    write_into_pool(&pools, 1, newer).await;
    let ids = at_version(V_ONE);
    let info = source_info(&pools, ids.clone()).await;

    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, true), ids.clone(), ids.clone())).await.expect("a metadata copy that is not a reconciliation");

    assert_eq!(copied.version_id, V_ONE);
    assert!(pool_holds(&drives, 0, WRITABLE_OBJECT) && pool_holds(&drives, 1, WRITABLE_OBJECT), "only a reconciling copy retires the copies of the other pools");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_metadata_copy_of_one_version_two_pools_hold_merges_their_metadata_and_keeps_one_copy() {
    let (pools, drives) = writable_pools(2, 4);
    let older = ObjectOptions { m_time: at(1_700_000_100), versioned: true, version_id: V_ONE.into(), ..tagged("a=1") };
    let newer = ObjectOptions { m_time: at(1_700_000_300), versioned: true, version_id: V_ONE.into(), ..tagged("b=2") };
    write_into_pool(&pools, 0, older).await;
    write_into_pool(&pools, 1, newer).await;
    let ids = at_version(V_ONE);
    let info = source_info(&pools, ids.clone()).await;

    let dst_opts = ObjectOptions { replica_lock_reconcile: true, ..ids.clone() };
    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, true), ids.clone(), dst_opts)).await.expect("a metadata copy of a version both pools hold");

    assert_eq!(copied.version_id, V_ONE, "the reconciled copy keeps the version the pools agree on");
    assert_ne!(pool_holds(&drives, 0, WRITABLE_OBJECT), pool_holds(&drives, 1, WRITABLE_OBJECT), "the merged copy is kept, the stale copy of the other pool is retired");
    let held = usize::from(pool_holds(&drives, 0, WRITABLE_OBJECT)) + usize::from(pool_holds(&drives, 1, WRITABLE_OBJECT));
    let surviving = pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, ids).await.expect("the surviving copy answers");
    assert_eq!((surviving.version_id.as_str(), surviving.size, surviving.delete_marker), (V_ONE, BODY.len() as i64, false), "the version the pools agree on is the one that is served: {surviving:?}");
    assert_eq!(held, 1, "one copy of the version is left on the node");
}
