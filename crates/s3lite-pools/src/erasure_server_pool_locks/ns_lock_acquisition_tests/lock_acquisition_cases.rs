use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_locks_of_a_copy_are_taken_together_and_given_back_together() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background();
    let (_lock_ctx, unlock) = pools
        .lock_objects(
            &ctx,
            &[
                ObjectLockRequest { bucket: WRITABLE_BUCKET.into(), object: FIRST.into(), write: true },
                ObjectLockRequest { bucket: WRITABLE_BUCKET.into(), object: SECOND.into(), write: false },
            ],
        )
        .await
        .unwrap();
    let first = pools.new_object_ns_lock(WRITABLE_BUCKET, FIRST);
    let error = refused(first.get_lock(&ctx, &budget(Duration::from_millis(100))).await);
    assert!(s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some(), "the copy still holds the write lock of its first name: {error:#}");
    unlock();
    let granted = first.get_lock(&ctx, &budget(Duration::from_millis(100))).await;
    assert!(granted.is_ok(), "giving the locks back frees every name of the copy");
    if let Ok(lkctx) = granted {
        first.unlock_exclusive(lkctx);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_acquisition_that_names_no_lock_is_granted_at_once() {
    let (_pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background();
    let (lock_ctx, unlock) = get_ns_locks(&ctx, Vec::new(), &budget(Duration::from_millis(100))).await.unwrap();
    assert!(lock_ctx.context().err().is_none(), "no lock was taken, so the caller keeps the context it came with");
    unlock();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_another_writer_holds_is_refused_when_the_budget_of_the_acquisition_is_spent() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background();
    let (held, held_ctx) = hold_write(&pools, FIRST).await;
    let error = refused(get_ns_locks(&ctx, vec![object_lock(&pools, FIRST, true)], &budget(Duration::from_millis(100))).await);
    assert!(s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some(), "the whole budget went to the name that was held: {error:#}");
    held.unlock_exclusive(held_ctx);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_caller_that_goes_away_while_a_blocked_name_is_waited_for_alone_ends_the_acquisition() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background().child();
    let (held, held_ctx) = hold_write(&pools, SECOND).await;
    let gone = ctx.clone();
    let watcher = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(2_400)).await;
        gone.cancel();
    });
    let locks = vec![object_lock(&pools, FIRST, true), object_lock(&pools, SECOND, true)];
    let error = refused(get_ns_locks(&ctx, locks, &budget(Duration::from_secs(8))).await);
    assert!(s3lite_ctx::is_canceled(&error), "the caller was gone while the blocked name was waited for alone: {error:#}");
    held.unlock_exclusive(held_ctx);
    watcher.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_that_frees_itself_while_it_is_waited_for_alone_lets_the_acquisition_through() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background();
    let writer = writer_for_a_while(&pools, SECOND, Duration::from_millis(2_400)).await;
    let locks = vec![object_lock(&pools, FIRST, true), object_lock(&pools, SECOND, true)];
    let (_lock_ctx, unlock) = get_ns_locks(&ctx, locks, &budget(Duration::from_secs(8))).await.unwrap();
    unlock();
    writer.await.unwrap();
    let second = pools.new_object_ns_lock(WRITABLE_BUCKET, SECOND);
    let granted = second.get_lock(&ctx, &budget(Duration::from_millis(100))).await;
    assert!(granted.is_ok(), "the acquisition that went through gave every name back");
    if let Ok(lkctx) = granted {
        second.unlock_exclusive(lkctx);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_read_lock_of_a_name_that_frees_itself_while_waited_for_alone_is_given_back_as_a_read_lock() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background();
    let writer = writer_for_a_while(&pools, SECOND, Duration::from_millis(2_400)).await;
    let locks = vec![object_lock(&pools, FIRST, true), object_lock(&pools, SECOND, false)];
    let (_lock_ctx, unlock) = get_ns_locks(&ctx, locks, &budget(Duration::from_secs(8))).await.unwrap();
    unlock();
    writer.await.unwrap();
    let second = pools.new_object_ns_lock(WRITABLE_BUCKET, SECOND);
    let granted = second.get_r_lock(&ctx, &budget(Duration::from_millis(100))).await;
    assert!(granted.is_ok(), "the read lock the acquisition waited for alone is back for a reader");
    if let Ok(lkctx) = granted {
        second.r_unlock(lkctx);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_lock_of_one_set_over_several_names_holds_every_name_of_the_group() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background();
    let names = ["group/one.jpg", "group/two.jpg"];
    let (_lock_ctx, unlock) = get_ns_locks(&ctx, vec![set_group_lock(&pools, &names)], &budget(Duration::from_secs(5))).await.unwrap();
    let set = pools.server_pools[0].sets[0].clone();
    for name in names {
        let probe = set.new_ns_lock(WRITABLE_BUCKET, name);
        let error = refused(probe.get_lock(&ctx, &budget(Duration::from_millis(100))).await);
        assert!(s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some(), "the group lock holds {name}: {error:#}");
    }
    unlock();
    for name in names {
        let probe = set.new_ns_lock(WRITABLE_BUCKET, name);
        let granted = probe.get_lock(&ctx, &budget(Duration::from_millis(100))).await;
        assert!(granted.is_ok(), "the group lock gave {name} back");
        if let Ok(lkctx) = granted {
            probe.unlock_exclusive(lkctx);
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lock_that_fails_for_a_reason_that_is_no_wait_ends_the_acquisition_with_that_reason_at_once() {
    let (first, first_asked) = scripted(vec![(Duration::ZERO, None)], None);
    let (second, second_asked) = scripted(vec![(Duration::ZERO, Some(disk_not_found))], None);

    let error = refused(get_ns_locks(&Ctx::background(), vec![first, second], &budget(Duration::from_secs(8))).await);

    assert!(s3lite_errkit::has(&error, &StorageError::DiskNotFound), "{error:#}");
    assert_eq!((asked(&first_asked), asked(&second_asked)), (1, 1), "a failure that is no wait is not retried");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_caller_that_is_gone_before_the_first_lock_answers_is_not_retried() {
    let ctx = Ctx::background().child();
    ctx.cancel();
    let (lock, lock_asked) = scripted(vec![(Duration::ZERO, Some(timed_out))], None);

    let error = refused(get_ns_locks(&ctx, vec![lock], &budget(Duration::from_secs(8))).await);

    assert!(s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some(), "{error:#}");
    assert_eq!(asked(&lock_asked), 1, "the acquisition of a caller that is gone ends with the first answer");
}

#[tokio::test(flavor = "current_thread")]
async fn a_caller_that_goes_away_in_the_pause_between_two_attempts_is_answered_as_canceled() {
    let ctx = Ctx::background().child();
    let gone = ctx.clone();
    // The lock answers at once; the caller goes away as soon as the acquisition first waits, which is in its pause.
    let on_ask: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        let gone = gone.clone();
        tokio::spawn(async move { gone.cancel() });
    });
    let (lock, lock_asked) = scripted(vec![(Duration::ZERO, Some(timed_out))], Some(on_ask));

    let error = refused(get_ns_locks(&ctx, vec![lock], &budget(Duration::from_secs(8))).await);

    assert!(s3lite_ctx::is_canceled(&error), "{error:#}");
    assert_eq!(asked(&lock_asked), 1, "the acquisition did not try again after the caller went away");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_caller_whose_deadline_passes_while_a_blocked_name_is_waited_for_alone_is_answered_as_a_timeout() {
    let ctx = Ctx::background().with_timeout(Duration::from_millis(100));
    let (first, _) = scripted(vec![(Duration::ZERO, None)], None);
    // The second name is blocked, then the wait for it alone lasts past the deadline of the caller.
    let (second, second_asked) = scripted(vec![(Duration::ZERO, Some(timed_out)), (Duration::from_millis(150), Some(disk_not_found))], None);

    let error = refused(get_ns_locks(&ctx, vec![first, second], &budget(Duration::from_secs(8))).await);

    assert!(s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some(), "the deadline of the caller is a timeout of the acquisition: {error:#}");
    assert!(!s3lite_ctx::is_canceled(&error), "{error:#}");
    assert_eq!(asked(&second_asked), 2, "the blocked name was asked for once with the others and once alone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_budget_that_is_spent_before_a_later_name_is_asked_for_refuses_the_acquisition_without_asking() {
    let (first, _) = scripted(vec![(Duration::from_millis(40), None)], None);
    let (second, second_asked) = scripted(vec![(Duration::ZERO, None)], None);

    let error = refused(get_ns_locks(&Ctx::background(), vec![first, second], &budget(Duration::from_millis(20))).await);

    assert!(s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some(), "{error:#}");
    assert_eq!(asked(&second_asked), 0, "a name is not asked for when nothing is left of the budget");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_budget_that_is_spent_on_a_blocked_name_is_not_spent_again_on_waiting_for_it_alone() {
    let (first, _) = scripted(vec![(Duration::ZERO, None)], None);
    let (second, second_asked) = scripted(vec![(Duration::from_millis(60), Some(timed_out))], None);

    let error = refused(get_ns_locks(&Ctx::background(), vec![first, second], &budget(Duration::from_millis(20))).await);

    assert!(s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some(), "{error:#}");
    assert_eq!(asked(&second_asked), 1, "nothing was left to wait for the name alone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_that_stays_blocked_while_it_is_waited_for_alone_ends_the_acquisition_with_that_timeout() {
    let (first, _) = scripted(vec![(Duration::ZERO, None)], None);
    let (second, second_asked) = scripted(vec![(Duration::ZERO, Some(timed_out))], None);

    let error = refused(get_ns_locks(&Ctx::background(), vec![first, second], &budget(Duration::from_secs(8))).await);

    assert!(s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some(), "{error:#}");
    assert_eq!(asked(&second_asked), 2, "once with the others and once alone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_that_fails_for_another_reason_while_it_is_waited_for_alone_ends_the_acquisition_with_that_reason() {
    let (first, _) = scripted(vec![(Duration::ZERO, None)], None);
    let (second, second_asked) = scripted(vec![(Duration::ZERO, Some(timed_out)), (Duration::ZERO, Some(disk_not_found))], None);

    let error = refused(get_ns_locks(&Ctx::background(), vec![first, second], &budget(Duration::from_secs(8))).await);

    assert!(s3lite_errkit::has(&error, &StorageError::DiskNotFound), "{error:#}");
    assert_eq!(asked(&second_asked), 2, "once with the others and once alone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_context_of_a_granted_acquisition_can_be_cancelled_without_ending_the_caller() {
    let ctx = Ctx::background().child();
    let (lock, _) = scripted(vec![(Duration::ZERO, None)], None);

    let (named, unlock) = get_ns_locks(&ctx, vec![lock], &budget(Duration::from_secs(8))).await.unwrap();
    assert!(named.cancel.is_some());
    named.cancel();
    unlock();
    let (none_named, unlock) = get_ns_locks(&ctx, Vec::new(), &budget(Duration::from_secs(8))).await.unwrap();
    assert!(none_named.cancel.is_some());
    none_named.cancel();
    unlock();

    assert!(ctx.err().is_none(), "cancelling the context of the locks does not end the context of the caller");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_that_times_out_without_holding_the_others_to_it_is_not_waited_for_alone() {
    let (first, first_asked) = scripted(vec![(Duration::ZERO, None)], None);
    let (mut second, second_asked) = scripted(vec![(Duration::ZERO, Some(timed_out))], None);
    second.atomic = false;

    // The pause between two attempts is random, up to NS_LOCK_RETRY_WAIT (250 ms): a budget that is not several times
    // as long could end the acquisition after the first attempt on a draw of the pause.
    let error = refused(get_ns_locks(&Ctx::background(), vec![first, second], &budget(Duration::from_secs(1))).await);

    assert!(s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some(), "{error:#}");
    assert!(asked(&second_asked) >= 2, "the acquisition tried again until its budget was spent");
    assert_eq!(asked(&first_asked), asked(&second_asked), "every attempt took both names together, and none waited for the second one alone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lock_whose_own_context_was_canceled_while_the_caller_is_still_there_is_tried_again() {
    let (lock, lock_asked) = scripted(vec![(Duration::ZERO, Some(canceled)), (Duration::ZERO, None)], None);

    let granted = get_ns_locks(&Ctx::background(), vec![lock], &budget(Duration::from_secs(8))).await;

    assert!(granted.is_ok(), "a lost lease is not the end of the request");
    assert_eq!(asked(&lock_asked), 2, "the lock was asked for again");
}
