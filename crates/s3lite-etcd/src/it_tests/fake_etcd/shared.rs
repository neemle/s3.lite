use parking_lot::Mutex;
use tokio::sync::{Notify, broadcast};
use crate::it_tests::fake_etcd::constants::DELETE;
use crate::it_tests::fake_etcd::cluster::Cluster;

pub(super) struct Shared {
    pub(super) cluster: Mutex<Cluster>,
    pub(super) changes: broadcast::Sender<(i32, Vec<u8>)>,
    pub(super) lock_released: Notify,
}

impl Shared {
pub(super) fn drop_lease(&self, lease: i64) {
        let mut cluster = self.cluster.lock();
        cluster.leases.remove(&lease);
        let attached: Vec<Vec<u8>> = cluster.keys.iter().filter(|(_, (_, owner))| *owner == lease).map(|(key, _)| key.clone()).collect();
        for key in attached {
            cluster.keys.remove(&key);
            let _ = self.changes.send((DELETE, key));
        }
        cluster.locks.retain(|_, holder| *holder != lease);
        drop(cluster);
        self.lock_released.notify_waiters();
    }
}
