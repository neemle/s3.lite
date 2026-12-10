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

#[path = "listing_merge_tests/object_merging_tests.rs"]
mod object_merging_tests;
#[path = "listing_merge_tests/multistream_errors_tests.rs"]
mod multistream_errors_tests;
