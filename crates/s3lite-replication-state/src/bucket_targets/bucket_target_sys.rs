use crate::*;
use crate::prelude::*;
use crate::admin_types;
use crate::bucket_targets::url_health::url_host;
use crate::bucket_targets::arn_target::ArnTarget;
use crate::bucket_targets::arn_errs::ArnErrs;
use crate::bucket_targets::health_client::HealthClient;

/// BucketTargetSys represents bucket targets subsystem
// TODO(port): sync.RWMutex embedded guards the maps below; here the lock is a
// separate marker (RLock()/Lock() helpers) and each map has its own inner Mutex.
pub struct BucketTargetSys {
    pub rw_mutex: parking_lot::RwLock<()>,
    pub arn_remotes_map: parking_lot::Mutex<HashMap<String, ArnTarget>>,
    pub targets_map: parking_lot::Mutex<HashMap<String, Vec<admin_types::BucketTarget>>>,
    pub h_mutex: parking_lot::RwLock<()>,
    pub hc: parking_lot::Mutex<HashMap<String, EpHealth>>,
    pub hc_client: HealthClient,
    pub a_mutex: parking_lot::RwLock<()>,
    pub arn_errs_map: parking_lot::Mutex<HashMap<String, ArnErrs>>, // map of ARN to error count of failures to get target
    // The replication state (bandwidth monitor, remote-target transport) and the bucket systems the targets are checked against.
    pub repl: &'static ReplState,
    pub buckets: &'static BucketsState,
    pub app: &'static AppState,
    /// The registry itself (the health probes it spawns own it): set once at construction, so the narrow ports stay `&self`.
    pub me: std::sync::Weak<BucketTargetSys>,
}

impl BucketTargetSys {
    pub fn r_lock(&self) -> parking_lot::RwLockReadGuard<'_, ()> {
        self.rw_mutex.read()
    }

    pub fn lock_exclusive(&self) -> parking_lot::RwLockWriteGuard<'_, ()> {
        self.rw_mutex.write()
    }
}

impl BucketTargetSys {
    /// isOffline returns current liveness result of remote target. Add endpoint to
    /// healthCheck map if missing and default to online status
    pub fn is_offline(&self, endpoint: &url::Url) -> bool {
        let _guard = self.h_mutex.read();
        if let Some(health) = self.hc.lock().get(&url_host(endpoint)) {
            return !health.online;
        }
        let Some(target_sys) = self.me.upgrade() else {
            return false;
        };
        let endpoint = endpoint.clone();
        // go sys.initHC(ep)
        tokio::spawn(async move {
            target_sys.init_hc(&endpoint);
        });
        false
    }

    /// markOffline sets endpoint to offline if network i/o timeout seen.
    pub fn mark_offline(&self, endpoint: &url::Url) {
        let _guard = self.h_mutex.write();
        if let Some(health) = self.hc.lock().get_mut(&url_host(endpoint)) {
            health.online = false;
        }
    }

    pub fn init_hc(&self, endpoint: &url::Url) {
        let _guard = self.h_mutex.write();
        self.hc.lock().insert(url_host(endpoint), EpHealth { endpoint: url_host(endpoint), scheme: endpoint.scheme().to_string(), online: true, ..Default::default() });
    }
}
