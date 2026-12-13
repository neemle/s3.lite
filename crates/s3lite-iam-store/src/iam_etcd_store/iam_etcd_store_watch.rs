use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::iam_etcd_store::etcd_kvs::forward_watch_events;
use crate::iam_etcd_store::iam_etcd_store::IAMEtcdStore;

impl IAMEtcdStore {
    pub async fn load_mapped_policies(&self, ctx: &Ctx, user_type: IAMUserType, is_group: bool, mapping: &MappedPolicyMap) -> Result<()> {
        let bounded_ctx = ctx.with_timeout(DEFAULT_CONTEXT_TIMEOUT);
        let _cancel = scopeguard::guard((), |_| bounded_ctx.cancel());
        let base_prefix = policy_db_prefix(user_type, is_group);
        // Retrieve all keys and values to avoid too many calls to etcd in case of
        // a large number of policy mappings
        let entries = self.records_below(ctx, base_prefix, false).await?;

        // Parse all policies mapping to create the proper data model
        for entry in entries.iter() {
            if let Err(error) = self.get_mapped_policy(ctx, entry, mapping, base_prefix).await
                && !s3lite_errkit::has(&error, &IamError::NoSuchPolicy) {
                    return Err(error);
                }
        }
        Ok(())
    }
}

impl IAMEtcdStore {
    pub fn watch(self: &Arc<Self>, ctx: &Ctx, key_path: &str) -> tokio::sync::mpsc::Receiver<IamWatchEvent> {
        let (ch, receiver) = tokio::sync::mpsc::channel::<IamWatchEvent>(1);

        // a task reads the events of the etcd watch and sends them down `ch`; when the watch fails or ends it starts a new
        // one after a second
        let ies = self.clone();
        let ctx = ctx.clone();
        let key_path = key_path.to_string();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = ctx.cancelled() => return,
                    err = ies.watch_once(&key_path, &ch) => {
                        if let Some(err) = err {
                            iam_log_if(&ctx, Some(&err), &[]);
                        }
                    }
                }
                // Upon an error on the watch re-init it.
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
        receiver
    }

    // One watch of the keys below `keyPath` until it fails or ends; its error, if any.
    pub(super) async fn watch_once(&self, key_path: &str, channel: &tokio::sync::mpsc::Sender<IamWatchEvent>) -> Option<Error> {
        let mut watch = match self.client.watch_prefix(key_path).await {
            Ok(watch) => watch,
            Err(error) => return Some(error),
        };
        loop {
            let events = match watch.next().await {
                Ok(Some(events)) => events,
                Ok(None) => return None,
                Err(error) => return Some(error),
            };
            if !forward_watch_events(channel, events).await {
                return None;
            }
        }
    }
}
