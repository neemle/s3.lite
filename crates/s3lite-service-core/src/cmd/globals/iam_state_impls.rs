use crate::prelude::*;
use crate::cmd::*;
use crate::internal::config::identity::plugin as idplugin;
use crate::internal::config::policy::plugin as polplugin;

// Clients can set this to bypass S3 API service freeze. Used by object pref tests.










// Add new variable global values here.


impl IamState {
    /// The authentication (identity) plugin, `None` when not configured.
    pub fn authn_plugin(&self) -> Option<Arc<idplugin::AuthNPlugin>> {
        let _g = self.auth_plugin_mutex.lock();
        self.auth_n_plugin.read().clone()
    }

    /// The authorization (policy) plugin, `None` when not configured.
    pub fn authz_plugin(&self) -> Option<Arc<polplugin::AuthZPlugin>> {
        let _g = self.auth_plugin_mutex.lock();
        self.auth_z_plugin.read().clone()
    }

    pub fn set_authn_plugin(&self, authn: Option<Arc<idplugin::AuthNPlugin>>) {
        let _g = self.auth_plugin_mutex.lock();
        *self.auth_n_plugin.write() = authn;
    }

    pub fn set_authz_plugin(&self, authz: Option<Arc<polplugin::AuthZPlugin>>) {
        let _g = self.auth_plugin_mutex.lock();
        *self.auth_z_plugin.write() = authz;
    }
}

// errSelfTestFailure lives in s3lite-erasure (cmd::erasure_coding).
