//! Process-state context `iam`: IAM system, auth plugins, active credentials.
#![warn(unused_must_use)]
use super::super::*;
use std::sync::LazyLock;
use parking_lot::Mutex as PLMutex;
use parking_lot::RwLock as PLRwLock;
use std::sync::atomic::AtomicBool;
use crate::internal::auth;
use crate::internal::config::identity::ldap;
use crate::internal::config::identity::plugin as idplugin;
use crate::internal::config::policy::plugin as polplugin;
use s3lite_ldap::pkg::ldap::DNSearchResult;

type LdapUserDnLookup = fn(&ldap::Config, &str) -> anyhow::Result<Option<DNSearchResult>>;

s3lite_state::state_struct! {
    /// IAM system, auth plugins, active credentials.
    pub struct IamState {
        /// Was `static globalActiveCred`.
        pub active_cred: LazyLock<PLRwLock<auth::Credentials>> = LazyLock::new(|| PLRwLock::new(Default::default()));
        /// Was `static globalAuthNPlugin`.
        pub auth_n_plugin: Svc<idplugin::AuthNPlugin> = Svc::new();
        /// Captures if root credentials are set via ENV.
        /// Was `static globalCredViaEnv`.
        pub cred_via_env: AtomicBool = AtomicBool::new(false);
        /// Was `static globalIAMSys`.
        pub iam_sys: Svc<dyn IamHandle> = Svc::new();
        /// Finds the directory's canonical DN using the current LDAP configuration.
        pub(crate) lookup_ldap_user_dn: LdapUserDnLookup = ldap::Config::get_validated_dn_for_username;
        /// The request authentication (signature verification, token checks, authorization of a request): installed by the composition root.
        pub request_auth: Svc<dyn RequestAuthHandle> = Svc::new();
        /// The batch policy port of the IAM system (installed with it).
        pub batch_policies: Svc<dyn HubAny> = Svc::new();
        /// Was `static globalNodeAuthToken`.
        pub node_auth_token: LazyLock<PLRwLock<String>> = LazyLock::new(|| PLRwLock::new(String::new()));
        /// Was `static globalAuthPluginMutex`.
        pub auth_plugin_mutex: PLMutex<()> = PLMutex::new(());
        /// AuthZ Plugin system.
        /// Was `static globalAuthZPlugin`.
        pub auth_z_plugin: Svc<polplugin::AuthZPlugin> = Svc::new();
    }
}
