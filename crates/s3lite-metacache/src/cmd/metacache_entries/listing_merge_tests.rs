use super::*;
use crate::{DefaultMetacacheHost, MetacacheHost};
use crate::cmd::listing_fixtures_tests::{directory, object, version, versions};
use crate::prelude::Result;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_types::domain::types::typed_errors::RequestError;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::{Receiver, channel};

fn pending(name: &str) -> MetaCacheEntry {
    MetaCacheEntry { name: name.into(), listing_set: Some(Arc::new(1_usize)), ..Default::default() }
}

fn input(entries: Vec<MetaCacheEntry>) -> Receiver<MetaCacheEntry> {
    let (send, receive) = channel(entries.len().max(1));
    for entry in entries {
        send.try_send(entry).ok().unwrap();
    }
    receive
}

async fn merge(
    host: &dyn MetacacheHost,
    context: &Ctx,
    groups: Vec<Vec<MetaCacheEntry>>,
    quorum: i32,
    hooks: MergeHooks<'_, '_>,
) -> (Result<()>, Vec<MetaCacheEntry>) {
    let (output, mut receive) = channel(24);
    let mut inputs = groups.into_iter().map(input).collect();
    let result = merge_entry_channels_with_resolver(host, context, MergeStreams { inputs: &mut inputs, output, read_quorum: quorum }, hooks).await;
    let mut entries = Vec::new();
    while let Some(entry) = receive.recv().await {
        entries.push(entry);
    }
    (result, entries)
}

fn names(entries: &[MetaCacheEntry]) -> Vec<&str> {
    entries.iter().map(|entry| entry.name.as_str()).collect()
}

struct DebugHost;

#[async_trait::async_trait]
impl MetacacheHost for DebugHost {
    fn debug_log(&self) -> bool { true }
}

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
