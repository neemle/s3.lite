//! Items lowered out of `cmd/metacache_set/part_04_impl_erasure_objects` so that the crates form a DAG (services split, phase A).

use std::sync::Arc;
use std::time::Duration;
use crate::cmd::Error;
use s3lite_metacache::cmd::ListPathOptions;
use s3lite_metacache::cmd::METACACHE_MAX_CLIENT_WAIT;
use crate::cmd::Result;
use s3lite_metacache::cmd::SCAN_STATE_ERROR;
use s3lite_metacache::cmd::SCAN_STATE_SUCCESS;
use anyhow::anyhow;
use super::super::metacache::Metacache;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::color;
use s3lite_hash::internal::hash;
use futures::future::BoxFuture;
use rand::seq::SliceRandom;
use tokio::sync::mpsc::{Receiver, Sender};

//msgp:ignore metaCacheRPC
// The listing record of a running listing (the metacache entry kept in step with the peer that owns it).
// TODO(port): Go keeps `mu sync.Mutex` next to `meta *metacache`; here the mutex owns the metacache.
pub struct MetaCacheRPC {
    pub options: ListPathOptions,
    pub metacache: tokio::sync::Mutex<Metacache>,
    pub peer: MetacachePeerRef,
    pub cancel: Ctx,
}

impl MetaCacheRPC {
    pub fn new(options: ListPathOptions, metacache: Metacache, peer: MetacachePeerRef, cancel: Ctx) -> Self {
        Self { options, metacache: tokio::sync::Mutex::new(metacache), peer, cancel }
    }

    pub async fn set_err(&self, err: &str) {
        let mut guard = self.metacache.lock().await;
        if guard.status == SCAN_STATE_ERROR {
            // An error is already set.
            return;
        }
        let mut metadata = guard.clone();
        metadata.error = err.to_string();
        metadata.status = SCAN_STATE_ERROR;
        if let Ok(updated) = self.options.update_metacache_listing(metadata.clone(), &self.peer).await {
            metadata = updated;
        }
        *guard = metadata;
    }

    // getErr will return an error if the listing failed.
    // The error is not type safe.
    pub async fn get_err(&self) -> Option<Error> {
        let guard = self.metacache.lock().await;
        (guard.status == SCAN_STATE_ERROR).then(|| anyhow!("{}", guard.error))
    }

    // Saves continuous updates until the context is done or the listing is over.
    pub fn spawn_listing_updates(self: &Arc<Self>, ctx: Ctx) {
        let listing = self.clone();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval_at(tokio::time::Instant::now() + Duration::from_secs(10), Duration::from_secs(10));
            let mut exit = false;
            while !exit {
                tokio::select! {
                    _ = ticker.tick() => {}
                    _ = ctx.cancelled() => {
                        exit = true;
                    }
                }
                exit |= listing.push_listing_update().await;
            }
        });
    }

    // One round of the periodic update; true when the updates have to stop.
    pub async fn push_listing_update(&self) -> bool {
        let mut guard = self.metacache.lock().await;
        let mut stop = false;
        let first = self.options.update_metacache_listing(guard.clone(), &self.peer).await;
        let updated = match first {
            Ok(meta) if meta.last_handout.elapsed() > METACACHE_MAX_CLIENT_WAIT => {
                stop = true;
                self.expire_listing(meta).await
            }
            other => other,
        };
        if let Ok(meta) = updated {
            if meta.status == SCAN_STATE_ERROR {
                self.cancel.cancel();
                stop = true;
            }
            *guard = meta;
        }
        stop
    }

    // The client has not asked for entries for too long: records the listing as failed and stops it.
    pub async fn expire_listing(&self, mut meta: Metacache) -> Result<Metacache> {
        self.cancel.cancel();
        meta.status = SCAN_STATE_ERROR;
        meta.error = format!("listing canceled since time since last handout was {}s ago", meta.last_handout.elapsed().as_secs());
        self.options.debugln(&[&(color::green("saveMetaCacheStream: ") + &meta.error)]);
        self.options.update_metacache_listing(meta, &self.peer).await
    }

    // The writer of the blocks has finished with `written`: records a failure, or the success of the whole listing.
    pub async fn conclude(&self, written: Result<()>) -> Result<()> {
        if let Err(error) = &written {
            self.set_err(&error.to_string()).await;
        }
        let mut guard = self.metacache.lock().await;
        if !guard.error.is_empty() {
            return written;
        }
        // Save success
        guard.status = SCAN_STATE_SUCCESS;
        if let Ok(meta) = self.options.update_metacache_listing(guard.clone(), &self.peer).await {
            *guard = meta;
        }
        Ok(())
    }
}
