//! PORT OF go-src/cmd/config-versions.go (79 lines)
#![warn(unused_must_use)]
use crate::prelude::*;
use crate::internal::auth;
use crate::internal::config;
use crate::internal::config::compress;
use crate::internal::config::identity::ldap as xldap;
use crate::internal::config::identity::openid;
use crate::internal::config::notify;
use crate::internal::config::policy::opa;
use crate::internal::config::storageclass;
use crate::internal::logger;
use crate::pkg::quick;

// anonymous struct in serverConfigV33.Policy
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
#[serde(rename = "serverConfigV33_Policy")]
pub(crate) struct ServerConfigV33Policy {
    // OPA configuration.
    #[serde(rename = "opa")]
    pub opa: opa::Args,

    // Add new external policy enforcements here.
}

/// serverConfigV33 is just like version '32', removes clientID from NATS and MQTT, and adds queueDir, queueLimit in all notification targets.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
#[serde(rename = "serverConfigV33")]
pub struct ServerConfigV33 {
    #[serde(skip)]
    pub config: quick::Config, // ignore interfaces

    #[serde(rename = "version")]
    pub version: String,

    // S3 API configuration.
    #[serde(rename = "credential")]
    pub credential: auth::Credentials,
    #[serde(rename = "region")]
    pub region: String,
    #[serde(rename = "worm")]
    pub worm: config::BoolFlag,

    // Storage class configuration
    #[serde(rename = "storageclass")]
    pub storage_class: storageclass::Config,

    // Notification queue configuration.
    #[serde(rename = "notify")]
    pub notify: notify::Config,

    // Logger configuration
    #[serde(rename = "logger")]
    pub logger: logger::Config,

    // Compression configuration
    #[serde(rename = "compress")]
    pub compression: compress::Config,

    // OpenID configuration
    #[serde(rename = "openid", skip)] // TODO(compile): openid::Config is not (de)serializable; legacy v30 data is reset on migrate anyway
    pub open_id: openid::Config,

    // External policy enforcements.
    #[serde(rename = "policy")]
    pub(crate) policy: ServerConfigV33Policy,

    #[serde(rename = "ldapserverconfig")]
    pub ldap_server_config: xldap::LegacyConfig,
}
