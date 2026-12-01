use crate::{
    IAM_REVISION_PROTOCOL, IamReplicationItem, IamRevision, IamRevisionBatch,
    IamRevisionBatchError, IamRevisionProgress, MAX_IAM_REVISION_BATCH, SiteClient,
    SiteReplicationSys, execute_iam_revision_request, iam_replication_marker,
};
use crate::prelude::{Error, Result};
use std::collections::HashMap;

#[cfg(test)]
#[path = "peer_replay_tests.rs"]
mod tests;

// The replay of the IAM deletions and revocation boundaries to one peer site.
pub(super) struct PeerReplay<'a> {
    pub(super) site: &'a SiteReplicationSys,
    pub(super) peer_id: &'a str,
    pub(super) client: SiteClient,
    pub(super) items: &'a [IamReplicationItem],
    pub(super) known_revisions: &'a HashMap<String, IamRevision>,
}

impl PeerReplay<'_> {
pub(super) async fn run(&self) -> Result<()> {
        let (status, outcome) = execute_iam_revision_request(&self.client, None).await;
        outcome?;
        let mut progress = self.site.iam_revision_progress.lock().get(self.peer_id).cloned().unwrap_or_default();
        progress.observe_peer(&status);
        let pending = self.pending_items(&mut progress);
        let outcome = self.send_batches(&pending, &mut progress).await;
        self.site.iam_revision_progress.lock().insert(self.peer_id.to_string(), progress);
        outcome
    }

// The items the peer has not acknowledged yet.
    fn pending_items(&self, progress: &mut IamRevisionProgress) -> Vec<IamReplicationItem> {
        let pending = self.items.iter().filter(|item| {
            let (path, version) = iam_replication_marker(item);
            progress.acknowledged.get(&path) != Some(&version)
        }).cloned().collect();
        // Acknowledgements are only a replay optimization, never GC proof.
        progress.acknowledged.retain(|path, _| self.known_revisions.contains_key(path));
        pending
    }

async fn send_batches(&self, pending: &[IamReplicationItem], progress: &mut IamRevisionProgress) -> Result<()> {
        let mut failures: Vec<Option<Error>> = Vec::new();
        for batch in pending.chunks(MAX_IAM_REVISION_BATCH) {
            let request = IamRevisionBatch { version: IAM_REVISION_PROTOCOL, items: batch.to_vec() };
            let (status, outcome) = execute_iam_revision_request(&self.client, Some(&request)).await;
            match outcome {
                // The peer failed the call, not only some items of the batch: stop here.
                Err(err) if s3lite_errkit::find::<_, IamRevisionBatchError>(&err).is_none() => {
                    failures.push(Some(err));
                    break;
                }
                Err(err) => failures.push(Some(err)),
                Ok(()) => {
                    progress.observe_peer(&status);
                    progress.acknowledged.extend(batch.iter().map(iam_replication_marker));
                }
            }
        }
        s3lite_errkit::ErrorSet::join(failures).map_or(Ok(()), Err)
    }
}
