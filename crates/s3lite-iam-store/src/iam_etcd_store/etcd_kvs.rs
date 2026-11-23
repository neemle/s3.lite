use crate::*;
use crate::prelude::*;
use crate::s3_client::pkg::set;
use crate::domain::kernel::pathx;
use s3lite_etcd::{EtcdClient, KeyValue, WatchEvent};
use crate::iam_etcd_store::iam_etcd_store::IAMEtcdStore;

// encoding/json (MarshalAny/UnmarshalAny operate on dyn Any items)



 // go.etcd.io/etcd/client/v3
 // go.etcd.io/etcd/api/v3/mvccpb

// defaultContextTimeout lives in crate s3lite-etcd (re-exported by cmd::etcd).

pub fn etcd_kvs_to_set(prefix: &str, kvs: &[KeyValue]) -> set::StringSet {
    let mut users = set::new_string_set();
    for kv in kvs {
        let key = kv.key.clone();
        let user = extract_path_prefix_and_suffix(&key, prefix, &pathx::base(&key));
        users.add_entry(&user);
    }
    users
}

// Extract path string by stripping off the `prefix` value and the suffix,
// value, usually in the following form.
//
//	s := "config/iam/users/foo/config.json"
//	prefix := "config/iam/users/"
//	suffix := "config.json"
//	result is foo
pub fn extract_path_prefix_and_suffix(text: &str, prefix: &str, suffix: &str) -> String {
    let rest = text.strip_prefix(prefix).unwrap_or(text);
    let rest = rest.strip_suffix(suffix).unwrap_or(rest);
    path_clean(rest)
}

pub fn new_iam_etcd_store(client: Arc<EtcdClient>, users_sys_type: UsersSysType, auth: AuthCtx<'static>) -> IAMEtcdStore {
    let mut cache = new_iam_cache();
    let index = Arc::new(IamRevisionIndex::default());
    // store.revisions = &store.index
    cache.revisions = Some(index.clone());
    
    IAMEtcdStore {
        iam_cache: Arc::new(parking_lot::RwLock::new(cache)),
        index: index,
        client: client,
        users_sys_type: users_sys_type,
        auth,
    }
}

// Sends the watch events down the channel; false when the receiver is gone.
pub(super) async fn forward_watch_events(channel: &tokio::sync::mpsc::Sender<IamWatchEvent>, events: Vec<WatchEvent>) -> bool {
    for event in events {
        let (is_created, key_path) = match event {
            WatchEvent::Put(key) => (true, key),
            WatchEvent::Delete(key) => (false, key),
        };
        if channel.send(IamWatchEvent { is_created, key_path }).await.is_err() {
            return false;
        }
    }
    true
}
