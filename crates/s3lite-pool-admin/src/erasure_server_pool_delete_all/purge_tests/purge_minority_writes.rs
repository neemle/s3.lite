use super::*;

#[tokio::test]
async fn a_failed_minority_write_is_left_for_healing_after_the_retry_limit() {
    let (pools, disks) = purge_fixture(true);
    disks[0]
        .delete_failures
        .lock()
        .extend([StorageError::FaultyDisk; crate::DELETE_ALL_RETRIES + 1]);
    let options = batch_approval(MARKER, written_versions(0)[1].mod_time);
    pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, options)
        .await
        .unwrap();
    assert_eq!(&*disks[0].deleted_versions.lock(), &[MARKER]);
    assert!(
        disks[1..]
            .iter()
            .all(|disk| disk.deleted_versions.lock().as_slice() == [OLD, MARKER])
    );

    let mrf = pools.deps.heal.mrf_state();
    let mut queued = mrf.op_ch_rx.lock().await;
    let retry = queued.try_recv().unwrap();
    assert_eq!(retry.version_id, OLD);
    assert!(queued.try_recv().is_err());
}

#[tokio::test]
async fn a_batch_with_more_versions_than_the_budget_can_resume_with_the_latest_intact() {
    let limit = crate::DELETE_ALL_BUDGET.versions;
    let version_id = |index| format!("6ad4a1c6-2066-4e67-81a3-{index:012x}");
    let modified = |index| Timestamp::from_secs_nanos(1_700_000_000 + index as i64, 0);
    let (pools, disks) = configured_purge_fixture(false, |index, drive| {
        let template = written_versions(index).remove(0);
        let history = (0..=limit)
            .map(|revision| FileInfo {
                version_id: version_id(revision),
                mod_time: modified(revision),
                ..template.clone()
            })
            .collect();
        drive.seed_versions(BUCKET, OBJECT, history);
    });
    let ctx = Ctx::background();
    let result = Arc::new(parking_lot::Mutex::new(DeleteAllResult::default()));
    let mut approval = batch_approval(&version_id(limit), modified(limit));
    approval.delete_all_result = Some(result.clone());
    let error = pools
        .delete_object(&ctx, BUCKET, OBJECT, approval.clone())
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &crate::DeleteAllError::DeleteAllBudget));
    assert_eq!(result.lock().removed, limit);
    assert!(!result.lock().complete);

    approval.delete_all_result = None;
    pools.delete_object(&ctx, BUCKET, OBJECT, approval).await.unwrap();
    for disk in disks {
        let deletions = disk.deleted_versions.lock();
        assert_eq!(deletions.len(), limit + 1);
        assert_eq!(deletions.last().unwrap(), &version_id(limit));
    }
}
