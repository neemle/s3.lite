//! Items lowered out of `cmd/config_versions` so that the crates form a DAG (services split, phase A).

use serde::Deserialize;
use serde::Serialize;
use s3lite_auth::auth;
use crate::internal::config;
use s3lite_config::internal::config::compress;
use s3lite_idp::internal::config::identity::ldap as xldap;
use s3lite_idp::internal::config::identity::openid;
use s3lite_notify::internal::config::notify;
use s3lite_idp::internal::config::policy::opa;
use s3lite_config::internal::config::storageclass;
use crate::internal::logger;

// anonymous struct in serverConfigV33.Policy
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
#[serde(rename = "serverConfigV33_Policy")]
pub struct ServerConfigV33Policy {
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
    pub policy: ServerConfigV33Policy,

    #[serde(rename = "ldapserverconfig")]
    pub ldap_server_config: xldap::LegacyConfig,
}
