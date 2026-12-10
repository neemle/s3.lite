use super::*;

#[tokio::test]
async fn an_invalid_inline_key_retains_the_readable_replica_when_merged_encoding_is_rejected() {
    let name = "reports/statement";
    let mut existing = object(name);
    let original = existing.metadata.clone();
    existing.xlmeta().unwrap().data.serialize(-1, &[b""], &[b"inline data"]);
    let recovered = versions(name, [version(name, 1, 100, false), version(name, 2, 250, true)]);
    let (status, entries) = merge(
        &DefaultMetacacheHost, &Ctx::background(), vec![vec![existing], vec![recovered]], 1, MergeHooks::default(),
    ).await;
    status.unwrap();
    assert_eq!(names(&entries), [name]);
    assert_eq!(entries[0].metadata, original);
}

#[tokio::test]
async fn multistream_merge_propagates_read_errors_before_the_affected_entry_is_delivered() {
    let context = Ctx::background();
    let host = DefaultMetacacheHost;
    let failed = |index| move |drive| {
        if drive == index { Err(anyhow::anyhow!("drive {drive} read interrupted")) } else { Ok(()) }
    };
    let assert_read_error = |result: Result<()>, drive| {
        assert_eq!(result.unwrap_err().to_string(), format!("drive {drive} read interrupted"));
    };

    let terminal = failed(0);
    let hooks = MergeHooks { terminal_err: Some(&terminal), ..Default::default() };
    let (result, out) = merge(&host, &context, vec![vec![], vec![object("latest")]], 1, hooks).await;
    assert_read_error(result, 0);
    assert!(out.is_empty());

    let hooks = MergeHooks { terminal_err: Some(&terminal), ..Default::default() };
    let (result, out) = merge(&host, &context, vec![vec![object("early")], vec![object("late")]], 1, hooks).await;
    assert_read_error(result, 0);
    assert_eq!(names(&out), ["early"]);

    let terminal = failed(1);
    let hooks = MergeHooks { terminal_err: Some(&terminal), ..Default::default() };
    let (result, out) = merge(&host, &context, vec![vec![object("shared")], vec![directory("shared/")]], 1, hooks).await;
    assert_read_error(result, 1);
    assert!(out.is_empty());

    let terminal = failed(1);
    let hooks = MergeHooks { terminal_err: Some(&terminal), ..Default::default() };
    let (result, out) = merge(&host, &context, vec![vec![object("shared")], vec![object("shared")]], 1, hooks).await;
    assert_read_error(result, 1);
    assert!(out.is_empty());

    let mut damaged = object("shared");
    damaged.metadata.truncate(8);
    let terminal = failed(0);
    let hooks = MergeHooks { terminal_err: Some(&terminal), ..Default::default() };
    let (result, out) = merge(&host, &context, vec![vec![damaged], vec![object("shared")]], 1, hooks).await;
    assert_read_error(result, 0);
    assert!(out.is_empty());
}

#[tokio::test]
async fn pending_groups_stop_on_drive_errors_or_on_a_failed_metadata_lookup() {
    let context = Ctx::background();
    let host = DefaultMetacacheHost;
    for failed_drive in [0, 1] {
        let terminal = |drive| {
            if drive == failed_drive { Err(anyhow::anyhow!("pending drive {drive} failed")) } else { Ok(()) }
        };
        let mut cannot_resolve = |_| -> BoxFuture<'static, Result<Option<MetaCacheEntry>>> {
            panic!("a failed pending drive must be reported before looking up metadata")
        };
        let hooks = MergeHooks { terminal_err: Some(&terminal), resolve: Some(&mut cannot_resolve) };
        let (status, out) = merge(&host, &context, vec![vec![pending("join")], vec![object("join")]], 1, hooks).await;
        assert_eq!(status.unwrap_err().to_string(), format!("pending drive {failed_drive} failed"));
        assert!(out.is_empty());
    }

    let mut stale = |_| -> BoxFuture<'static, Result<Option<MetaCacheEntry>>> {
        Box::pin(async { Err(anyhow::anyhow!("object version changed before resolution")) })
    };
    let hooks = MergeHooks { resolve: Some(&mut stale), ..Default::default() };
    let (status, out) = merge(&host, &context, vec![vec![pending("join")], vec![object("join")]], 1, hooks).await;
    assert_eq!(status.unwrap_err().to_string(), "object version changed before resolution");
    assert!(out.is_empty());

    let mut recovered = |_| -> BoxFuture<'static, Result<Option<MetaCacheEntry>>> {
        Box::pin(async { Ok(Some(object("join"))) })
    };
    let terminal = |drive| {
        if drive == 1 { Err(anyhow::anyhow!("prefix stream lost while dropping collision")) } else { Ok(()) }
    };
    let hooks = MergeHooks { terminal_err: Some(&terminal), resolve: Some(&mut recovered) };
    let (status, out) = merge(&host, &context, vec![vec![pending("join")], vec![directory("join/")]], 1, hooks).await;
    assert_eq!(status.unwrap_err().to_string(), "prefix stream lost while dropping collision");
    assert!(out.is_empty());
}

#[tokio::test(start_paused = true)]
async fn cancellation_reaches_multistream_sends_and_the_read_ahead_for_a_pending_entry() {
    async fn cancel(context: &Ctx) {
        tokio::time::sleep(Duration::from_millis(10)).await;
        context.cancel();
    }

    let host = DefaultMetacacheHost;
    for unresolved in [false, true] {
        let context = Ctx::background();
        let first = if unresolved { pending("join") } else { object("join") };
        let mut inputs = vec![input(vec![first]), input(vec![object("join")])];
        let (output, consumer) = channel(1);
        output.try_send(object("buffered")).ok().unwrap();
        let mut resolve = |_| -> BoxFuture<'static, Result<Option<MetaCacheEntry>>> {
            Box::pin(async { Ok(Some(object("join"))) })
        };
        let hooks = MergeHooks { resolve: Some(&mut resolve), ..Default::default() };
        let running = merge_entry_channels_with_resolver(&host, &context, MergeStreams { inputs: &mut inputs, output, read_quorum: 1 }, hooks);
        let (status, ()) = tokio::join!(running, cancel(&context));
        assert!(s3lite_errkit::has(&status.unwrap_err(), &s3lite_ctx::CtxError::Canceled));
        drop(consumer);
    }

    let context = Ctx::background();
    let (drive, waiting) = channel(1);
    let mut inputs = vec![waiting, input(vec![object("other")])];
    let (output, _consumer) = channel(1);
    let running = merge_entry_channels_with_resolver(&host, &context, MergeStreams { inputs: &mut inputs, output, read_quorum: 1 }, MergeHooks::default());
    let (status, ()) = tokio::join!(running, cancel(&context));
    assert!(s3lite_errkit::has(&status.unwrap_err(), &s3lite_ctx::CtxError::Canceled));
    drop(drive);

    let context = Ctx::background();
    let (drive, waiting) = channel(1);
    drive.try_send(pending("look-ahead")).ok().unwrap();
    let mut inputs = vec![waiting];
    let (output, _consumer) = channel(1);
    let mut resolve = |_| -> BoxFuture<'static, Result<Option<MetaCacheEntry>>> { panic!("look-ahead never reached the next result") };
    let hooks = MergeHooks { resolve: Some(&mut resolve), ..Default::default() };
    let running = merge_entry_channels_with_resolver(&host, &context, MergeStreams { inputs: &mut inputs, output, read_quorum: 1 }, hooks);
    let (status, ()) = tokio::join!(running, cancel(&context));
    assert!(s3lite_errkit::has(&status.unwrap_err(), &s3lite_ctx::CtxError::Canceled));
    drop(drive);
}
