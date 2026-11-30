use crate::cmd::*;
use crate::prelude::*;
use parking_lot::RwLock;
use crate::cmd::site_replication_types::constants::SITE_REPLICATOR_SVC_ACC;

#[derive(Default)]
pub struct SiteReplicatorCred {
    // secretKey + embedded sync.RWMutex
    pub secret_key: RwLock<String>,
}

impl SiteReplicatorCred {
    /// Get or attempt to load site replicator credentials from disk.
    pub async fn get_value(&self, iam: &IamState) -> Result<String> {
        let secret_key = self.secret_key.read().clone();

        if !secret_key.is_empty() {
            return Ok(secret_key);
        }

        let secret_key = iam.iam_sys.load_secret_key(&GLOBAL_CONTEXT, SITE_REPLICATOR_SVC_ACC, SVC_USER).await?;
        self.set(&secret_key);
        Ok(secret_key)
    }

    pub fn set(&self, secret_key: &str) {
        *self.secret_key.write() = secret_key.to_string();
    }

    pub fn is_valid(&self) -> bool {
        !(*self.secret_key.read()).is_empty()
    }
}

#[cfg(test)]
#[path = "site_replicator_cred_tests.rs"]
mod site_replicator_cred_tests;
