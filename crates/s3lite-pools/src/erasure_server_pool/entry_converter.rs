use crate::prelude::*;
use crate::*;
use crate::internal::bucket::versioning;
use crate::erasure_server_pool::walk_results::WalkResults;

// EntryConverter converts the merged entries of a walk into objects, and filters them.
pub(super) struct EntryConverter {
    pub(super) results: WalkResults,
    pub(super) bucket: String,
    pub(super) options: WalkOptions,
    pub(super) versioning: Option<versioning::Versioning>,
    pub(super) deps: Arc<ObjectLayerDeps>,
}

impl EntryConverter {
pub(super) async fn run(self, merged_rx: tokio::sync::mpsc::Receiver<MetaCacheEntry>, err_rx: tokio::sync::oneshot::Receiver<Option<Error>>) {
        // The conversion is a task of its own: the sender kept here holds the results open until it has ended.
        let report = WalkResults { results: self.results.results.clone(), parent_ctx: self.results.parent_ctx.clone(), cancel: self.results.cancel.clone() };
        if let Err(died) = tokio::spawn(self.convert_all(merged_rx, err_rx)).await {
            report.cancel.cancel(None);
            report.send_err(anyhow::Error::new(died).context("walk: the conversion of the listing ended without finishing")).await;
        }
    }

async fn convert_all(self, mut merged_rx: tokio::sync::mpsc::Receiver<MetaCacheEntry>, err_rx: tokio::sync::oneshot::Receiver<Option<Error>>) {
        // body; the `defer` of the reference task runs once the loop is left
        self.forward(&mut merged_rx, err_rx).await;
        // defer func() { select { case <-ctx.Done(): sendErr(ctx.Err().unwrap_or_else(|| anyhow::anyhow!("context canceled"))) default: }; SafeClose(results); cancelCause(nil) }()
        if let Some(ended) = self.results.cancel.ended_by() {
            self.results.send_err(ended).await;
        }
        let WalkResults { results, cancel, .. } = self.results;
        drop(results);
        cancel.cancel(None);
    }

async fn forward(&self, merged_rx: &mut tokio::sync::mpsc::Receiver<MetaCacheEntry>, err_rx: tokio::sync::oneshot::Receiver<Option<Error>>) {
        while let Some(entry) = merged_rx.recv().await {
            if !self.convert(entry).await {
                return;
            }
        }
        match err_rx.await {
            Ok(None) => {}
            // As in the reference, the cause of the walk stands for the error the merge saw.
            Ok(Some(err)) => self.results.send_err(self.results.cancel.ended_by().unwrap_or(err)).await,
            Err(gone) => self.results.send_err(anyhow::Error::new(gone).context("walk: the merge of the listings ended without its result")).await,
        }
    }

// Returns false when the walk stops at this entry.
    async fn convert(&self, entry: MetaCacheEntry) -> bool {
        let mut entry = entry;
        if self.options.latest_only {
            return match entry.file_info(&self.bucket) {
                Ok(file_info) => self.send_version(&file_info).await,
                Err(err) => {
                    self.results.send_err(err).await;
                    false
                }
            };
        }
        let mut listed = match entry.file_info_versions(&self.bucket) {
            Ok(listed) => listed,
            Err(err) => {
                self.results.send_err(err).await;
                return false;
            }
        };

        // Note: entry.fileInfoVersions returns versions sorted in reverse chronological order based on ModTime
        if self.options.versions_sort == WALK_VERSIONS_SORT_ASC {
            VersionsSorter(&mut listed.versions).reverse();
        }

        for version in listed.versions.iter() {
            if !self.send_version(version).await {
                return false;
            }
        }
        true
    }

// Sends the version unless the filter drops it; false when the walk was cancelled.
    async fn send_version(&self, file_info: &FileInfo) -> bool {
        if let Some(filter) = &self.options.filter
            && !filter(file_info.clone())
        {
            return true;
        }
        let versioned = self.versioning.as_ref().is_some_and(|versioning| versioning.versioned(&file_info.name));
        self.results.send(file_info.to_object_info(&HostDecrypter(self.deps.host), &self.bucket, &file_info.name, versioned)).await
    }
}
