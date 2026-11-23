use s3lite_kernel::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
use s3lite_types::cmd::{
    FileInfo, FileInfoOpts, FileInfoRequest, FileInfoVersions, ObjectInfo, XlMetaV2,
    XlMetaV2ShallowVersion, XlMetaV2VersionHeader, get_file_info, get_file_info_versions,
    is_indexed_meta_v2, is_xl2_v1_format, merge_xlv2_versions, meta_data_pool_get,
    meta_data_pool_put,
};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::erasure::TIME_SENTINEL1970;
use crate::prelude::Result;
use std::sync::Arc;
use crate::cmd::support::bug_log_if;
use crate::host::MetacacheHost;
use s3lite_ctx::Ctx;
use crate::internal::bucket::versioning;
use s3lite_types::domain::types::typed_errors::RequestError;
use crate::domain::kernel::pathx;
use crate::pkg::console;
use futures::future::BoxFuture;
use tokio::sync::mpsc::{Receiver, Sender};
use crate::cmd::metacache_entries::meta_cache_entry::MetaCacheEntry;
use crate::cmd::metacache_entries::merge_entry::merge_cancelled;
use crate::cmd::metacache_entries::resolver::Resolver;
use crate::cmd::metacache_entries::terminal_err::TerminalErr;
use crate::cmd::metacache_entries::merge_plan::MergePlan;

// Merger is the state of a `mergeEntryChannelsWithResolver` run.
pub(super) struct Merger<'a, 'r> {
    pub(super) host: &'a dyn MetacacheHost,
    pub(super) ctx: &'a Ctx,
    pub(super) in_: &'a mut Vec<Receiver<MetaCacheEntry>>,
    pub(super) out: Sender<MetaCacheEntry>,
    pub(super) read_quorum: i32,
    pub(super) terminal_err: Option<TerminalErr<'a>>,
    pub(super) resolve: Option<Resolver<'a, 'r>>,
    // top is the next entry of every input, None when the input is exhausted.
    pub(super) top: Vec<Option<MetaCacheEntry>>,
    pub(super) n_done: usize,
}

impl<'a, 'r> Merger<'a, 'r> {
// terminalFor returns the terminal error of input idx, if the caller supplied a way to get it.
    pub(super) fn terminal_for(&self, index: usize) -> Result<()> {
        match self.terminal_err {
            Some(terminal_err) => terminal_err(index),
            None => Ok(()),
        }
    }

// requireResolver fails when a pending entry shows up although no resolver was given.
    pub(super) fn require_resolver(&self) -> Result<()> {
        if self.resolve.is_none() {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }
        Ok(())
    }

// recvFrom receives the next entry of input idx; None when the input is closed.
    pub(super) async fn recv_from(&mut self, index: usize) -> Result<Option<MetaCacheEntry>> {
        let ctx = self.ctx;
        tokio::select! {
            _ = ctx.cancelled() => merge_cancelled(ctx),
            entry = self.in_[index].recv() => Ok(entry),
        }
    }

// send passes an entry on; false means the consumer is gone, which ends the merge successfully.
    pub(super) async fn send(&mut self, entry: MetaCacheEntry) -> Result<bool> {
        tokio::select! {
            _ = self.ctx.cancelled() => merge_cancelled(self.ctx),
            sent = self.out.send(entry) => Ok(sent.is_ok()),
        }
    }

// selectFrom (closure in Go) reads the next entry from in[idx] into top[idx].
    pub(super) async fn select_from(&mut self, index: usize) -> Result<()> {
        match self.recv_from(index).await? {
            Some(entry) => self.top[index] = Some(entry),
            None => {
                self.terminal_for(index)?;
                self.top[index] = None;
                self.n_done += 1;
            }
        }
        Ok(())
    }

// advance reads the next entry of every listed input.
    pub(super) async fn advance(&mut self, idxs: &[usize]) -> Result<()> {
        for &index in idxs {
            self.select_from(index).await?;
        }
        Ok(())
    }

// resolveGroup runs the resolver; it has to be present, see `requireResolver`.
    pub(super) async fn resolve_group(&mut self, group: Vec<MetaCacheEntry>) -> Result<Option<MetaCacheEntry>> {
        (self.resolve.as_mut().unwrap())(group).await
    }

// mergeSingle merges the only input: entries pass through, pending ones are resolved one by one.
    pub(super) async fn merge_single(&mut self) -> Result<()> {
        let mut buffered: Option<MetaCacheEntry> = None;
        loop {
            let next = match buffered.take() {
                Some(entry) => Some(entry),
                None => self.recv_from(0).await?,
            };
            let Some(mut entry) = next else { return self.terminal_for(0) };
            let mut exhausted = false;
            if entry.listing_set.is_some() {
                self.require_resolver()?;
                (buffered, exhausted) = self.look_ahead().await?;
                match self.resolve_group(vec![entry]).await? {
                    Some(resolved) => entry = resolved,
                    None if exhausted => return Ok(()),
                    None => continue,
                }
            }
            if !self.send(entry).await? || exhausted {
                return Ok(());
            }
        }
    }

// lookAhead reads the entry after a pending one to observe the terminal error of the stream first.
    // Returns the buffered entry and whether the input is exhausted.
    pub(super) async fn look_ahead(&mut self) -> Result<(Option<MetaCacheEntry>, bool)> {
        match self.recv_from(0).await? {
            Some(entry) => Ok((Some(entry), false)),
            None => {
                self.terminal_for(0)?;
                Ok((None, true))
            }
        }
    }

// mergeMany merges several sorted inputs.
    pub(super) async fn merge_many(&mut self) -> Result<()> {
        // Populate all...
        for i in 0..self.in_.len() {
            self.select_from(i).await?;
        }
        let mut last = String::new();
        let mut plan = MergePlan::default();

        // Choose the best to return.
        loop {
            if self.n_done == self.in_.len() {
                return Ok(());
            }
            self.choose_best(&mut plan);
            let consumer_alive = if self.has_pending(&plan) {
                self.resolve_pending(&plan, &mut last).await?
            } else {
                self.merge_and_emit(&mut plan, &mut last).await?
            };
            if !consumer_alive {
                return Ok(());
            }
        }
    }

// chooseBest fills plan with the entry to return next, the entries to merge into it and the colliding directories.
    pub(super) fn choose_best(&self, plan: &mut MergePlan) {
        plan.best_idx = 0;
        let mut best_is_nil = self.top[0].is_none();
        plan.to_merge.clear();
        plan.directory_collisions.clear();
        for other_idx in 1..self.top.len() {
            if self.top[other_idx].is_none() {
                continue;
            }
            if best_is_nil {
                plan.best_idx = other_idx;
                best_is_nil = false;
                continue;
            }
            self.consider_other(plan, other_idx);
        }
    }

// considerOther compares the current best with the entry at otherIdx and updates plan.
    pub(super) fn consider_other(&self, plan: &mut MergePlan, other_idx: usize) {
        let best = self.top[plan.best_idx].as_ref().unwrap();
        let other = self.top[other_idx].as_ref().unwrap();
        if pathx::clean(&best.name) == pathx::clean(&other.name) && self.plan_same_name(plan, other_idx) {
            return;
        }
        if best.name > other.name {
            plan.to_merge.clear();
            plan.directory_collisions.clear();
            plan.best_idx = other_idx;
        }
    }

// planSameName handles two entries whose cleaned names are equal. Returns false when the names still differ
    // (a trailing slash), which leaves it to the name comparison.
    pub(super) fn plan_same_name(&self, plan: &mut MergePlan, other_idx: usize) -> bool {
        let best = self.top[plan.best_idx].as_ref().unwrap();
        let other = self.top[other_idx].as_ref().unwrap();
        // We may be in a situation where we have a directory and an object with the same name.
        // In that case we will drop the directory entry.
        // This should however not be confused with an object with a trailing slash.
        let dir_matches = best.is_dir() == other.is_dir();
        let suffix_matches = best.name.ends_with(SLASH_PATH_SEPARATOR) == other.name.ends_with(SLASH_PATH_SEPARATOR);

        // Simple case. Both are same type with same suffix.
        if dir_matches && suffix_matches {
            plan.to_merge.push(other_idx);
            return true;
        }
        if dir_matches {
            // Leave it to be resolved. Names are different.
            return false;
        }
        // We have an object `name` or 'name/' and a directory `name/`.
        if other.is_dir() {
            if self.host.debug_log() {
                console::debugln(&["mergeEntryChannels: discarding directory", &other.name, "for object", &best.name]);
            }
            // A pending object can resolve to absence. Keep the
            // directory until the whole object group is confirmed.
            plan.directory_collisions.push(other_idx);
            return true;
        }
        // Replace directory with object.
        if self.host.debug_log() {
            console::debugln(&["mergeEntryChannels: discarding directory", &best.name, "for object", &other.name]);
        }
        plan.to_merge.clear();
        plan.best_idx = other_idx;
        true
    }

// hasPending reports whether the best entry or one of the entries merged into it is an unresolved listing entry.
    pub(super) fn has_pending(&self, plan: &MergePlan) -> bool {
        let is_pending = |index: usize| self.top[index].as_ref().unwrap().listing_set.is_some();
        is_pending(plan.best_idx) || plan.to_merge.iter().any(|&index| is_pending(index))
    }

// resolvePending resolves a group with a pending entry and sends the result.
    // Returns false when the consumer is gone.
    pub(super) async fn resolve_pending(&mut self, plan: &MergePlan, last: &mut String) -> Result<bool> {
        self.require_resolver()?;
        let mut group: Vec<MetaCacheEntry> = Vec::with_capacity(plan.to_merge.len() + 1);
        group.push(self.top[plan.best_idx].as_ref().unwrap().clone());
        for &index in plan.to_merge.iter() {
            group.push(self.top[index].as_ref().unwrap().clone());
            self.select_from(index).await?;
        }
        self.select_from(plan.best_idx).await?;
        let Some(resolved) = self.resolve_group(group).await? else { return Ok(true) };
        // discardDirectories
        self.advance(&plan.directory_collisions).await?;
        if resolved.name <= *last {
            return Ok(true);
        }
        let name = resolved.name.clone();
        if !self.send(resolved).await? {
            return Ok(false);
        }
        *last = name;
        Ok(true)
    }

// mergeAndEmit sends the best entry (with the versions of its duplicates merged in) and advances the inputs.
    // Returns false when the consumer is gone.
    pub(super) async fn merge_and_emit(&mut self, plan: &mut MergePlan, last: &mut String) -> Result<bool> {
        // discardDirectories
        self.advance(&plan.directory_collisions).await?;

        // Merge any unmerged
        if !plan.to_merge.is_empty() {
            self.merge_duplicates(plan).await?;
        }
        if !self.emit_best(plan.best_idx, last).await? {
            return Ok(false);
        }
        // Replace entry we just sent.
        self.select_from(plan.best_idx).await?;
        Ok(true)
    }

// decodedCopy returns a copy of the decoded metadata of the entry at idx.
    pub(super) fn decoded_copy(&mut self, index: usize) -> Option<XlMetaV2> {
        self.top[index].as_mut().unwrap().xlmeta().ok().map(|x| x.clone())
    }
}
