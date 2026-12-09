use super::*;

#[tokio::test]
async fn merging_drive_streams_collapses_replicas_and_prefers_usable_metadata() {
    let name = "b/report";
    let first_version = version(name, 1, 100, false);
    let second_version = version(name, 2, 200, true);
    let mut missing = object(name);
    missing.metadata.truncate(8);
    let mut valid = versions(name, [first_version.clone(), second_version]);
    valid.reusable = true;
    let mut damaged = object(name);
    damaged.metadata.clear();
    let groups = vec![
        vec![directory("a/"), missing, object("f"), object("e")],
        vec![directory("a/"), valid, object("f")],
        vec![],
        vec![damaged, object("d")],
        vec![versions(name, [first_version.clone()]), object("z")],
    ];
    for host in [&DebugHost as &dyn MetacacheHost, &DefaultMetacacheHost] {
        let (result, mut merged) = merge(host, &Ctx::background(), groups.clone(), 2, MergeHooks::default()).await;
        result.unwrap();
        assert_eq!(names(&merged), ["a/", name, "d", "f", "z"]);
        assert!(merged[0].is_dir());
        let agreed = merged[1].file_info_versions("archives").unwrap();
        assert_eq!(agreed.versions.len(), 1);
        assert_eq!(agreed.versions[0].version_id, first_version.version_id);
    }

    let (result, merged) = merge(&DefaultMetacacheHost, &Ctx::background(), Vec::new(), 1, MergeHooks::default()).await;
    result.unwrap();
    assert!(merged.is_empty());
}

#[tokio::test]
async fn object_directory_collisions_preserve_real_trailing_slash_objects() {
    let context = Ctx::background();
    for host in [&DebugHost as &dyn MetacacheHost, &DefaultMetacacheHost] {
        let groups = vec![
            vec![directory("prefix/"), object("reports"), object("trailing/")],
            vec![object("prefix"), directory("reports/"), object("trailing")],
        ];
        let (status, entries) = merge(host, &context, groups, 1, MergeHooks::default()).await;
        status.unwrap();
        assert_eq!(names(&entries), ["prefix", "prefix/", "reports", "trailing", "trailing/"]);
        assert!(entries[1].is_dir());
        assert!(entries.last().unwrap().is_object_dir());
    }
}

#[tokio::test]
async fn single_drive_looks_ahead_before_resolving_and_can_skip_a_missing_object() {
    let context = Ctx::background();
    let host = DefaultMetacacheHost;
    let mut resolve = |group: Vec<MetaCacheEntry>| -> BoxFuture<'static, Result<Option<MetaCacheEntry>>> {
        Box::pin(async move {
            assert_eq!(group.len(), 1);
            let name = &group[0].name;
            Ok((name != "absent").then(|| object(name)))
        })
    };
    let hooks = MergeHooks { resolve: Some(&mut resolve), ..Default::default() };
    let (result, entries) = merge(&host, &context, vec![vec![pending("absent"), object("next"), pending("tail")]], 1, hooks).await;
    result.unwrap();
    assert_eq!(names(&entries), ["next", "tail"]);
    let hooks = MergeHooks { resolve: Some(&mut resolve), ..Default::default() };
    let (result, entries) = merge(&host, &context, vec![vec![pending("absent")]], 1, hooks).await;
    result.unwrap();
    assert!(entries.is_empty());
    let hooks = MergeHooks { resolve: Some(&mut resolve), ..Default::default() };
    let (result, entries) = merge(&host, &context, vec![vec![pending("a"), object("b")]], 1, hooks).await;
    result.unwrap();
    assert_eq!(names(&entries), ["a", "b"]);

    let terminal = |_| Err(anyhow::anyhow!("storage read interrupted"));
    let mut resolve = |_| -> BoxFuture<'static, Result<Option<MetaCacheEntry>>> { panic!("the terminal read error must precede the resolver") };
    let hooks = MergeHooks { terminal_err: Some(&terminal), resolve: Some(&mut resolve) };
    let (status, entries) = merge(&host, &context, vec![vec![object("first"), pending("second")]], 1, hooks).await;
    assert_eq!(status.unwrap_err().to_string(), "storage read interrupted");
    assert_eq!(names(&entries), ["first"]);

    let mut resolve = |_| -> BoxFuture<'static, Result<Option<MetaCacheEntry>>> {
        Box::pin(async { Err(anyhow::anyhow!("metadata lookup failed")) })
    };
    let hooks = MergeHooks { resolve: Some(&mut resolve), ..Default::default() };
    let (status, entries) = merge(&host, &context, vec![vec![pending("unknown")]], 1, hooks).await;
    assert_eq!(status.unwrap_err().to_string(), "metadata lookup failed");
    assert!(entries.is_empty());
}

#[tokio::test]
async fn a_missing_pending_object_keeps_a_directory_but_a_resolved_object_replaces_it() {
    let host = DefaultMetacacheHost;
    let context = Ctx::background();
    let mut resolve = |group: Vec<MetaCacheEntry>| -> BoxFuture<'static, Result<Option<MetaCacheEntry>>> {
        Box::pin(async move {
            assert!(group.iter().any(|entry| entry.listing_set.is_some()));
            let name = group[0].name.as_str();
            if name == "available" {
                assert_eq!(group.len(), 2);
            }
            Ok((name != "missing").then(|| object(name)))
        })
    };
    let groups = vec![
        vec![object("available"), pending("missing"), object("steady"), pending("steady")],
        vec![directory("available/"), directory("missing/")],
        vec![pending("available"), object("tail")],
    ];
    let hooks = MergeHooks { resolve: Some(&mut resolve), ..Default::default() };
    let (status, entries) = merge(&host, &context, groups, 1, hooks).await;
    status.unwrap();
    assert_eq!(names(&entries), ["available", "missing/", "steady", "tail"]);
    assert!(entries[1].is_dir());
    assert!(entries.iter().all(|entry| entry.listing_set.is_none()));

    for group in [vec![vec![pending("waiting")]], vec![vec![pending("waiting")], vec![object("z")]]] {
        let (status, entries) = merge(&host, &context, group, 1, MergeHooks::default()).await;
        assert!(s3lite_errkit::has(&status.unwrap_err(), &RequestError::InvalidArgument));
        assert!(entries.is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn merging_respects_cancellation_while_waiting_on_a_drive_or_a_full_output() {
    for sending in [false, true] {
        let context = Ctx::background();
        let (drive, receive) = channel(1);
        let mut inputs = vec![receive];
        let (output, consumer) = channel(1);
        if sending {
            drive.try_send(object("incoming")).ok().unwrap();
            output.try_send(object("already-buffered")).ok().unwrap();
        }
        let merged = merge_entry_channels_with_resolver(&DefaultMetacacheHost, &context, MergeStreams { inputs: &mut inputs, output, read_quorum: 1 }, MergeHooks::default());
        let cancel = async {
            tokio::time::sleep(Duration::from_millis(10)).await;
            context.cancel();
        };
        let (result, ()) = tokio::join!(merged, cancel);
        assert!(s3lite_errkit::has(&result.unwrap_err(), &s3lite_ctx::CtxError::Canceled));
        drop((drive, consumer));
    }
}

#[tokio::test]
async fn merging_stops_successfully_when_the_listing_client_stops_reading() {
    let context = Ctx::background();
    let host = DefaultMetacacheHost;
    for inputs in [vec![vec![object("first")]], vec![vec![object("first")], vec![object("last")]]] {
        let mut inputs = inputs.into_iter().map(input).collect();
        let (output, abandoned) = channel(1);
        drop(abandoned);
        let status = merge_entry_channels_with_resolver(&host, &context, MergeStreams { inputs: &mut inputs, output, read_quorum: 1 }, MergeHooks::default()).await;
        status.unwrap();
    }

    let mut inputs = vec![input(vec![pending("first")]), input(vec![object("first")])];
    let (output, abandoned) = channel(1);
    drop(abandoned);
    let mut resolve = |group: Vec<MetaCacheEntry>| -> BoxFuture<'static, Result<Option<MetaCacheEntry>>> {
        Box::pin(async move { Ok(group.into_iter().find(|entry| entry.listing_set.is_none())) })
    };
    let hooks = MergeHooks { resolve: Some(&mut resolve), ..Default::default() };
    let status = merge_entry_channels_with_resolver(&host, &context, MergeStreams { inputs: &mut inputs, output, read_quorum: 1 }, hooks).await;
    status.unwrap();
}
