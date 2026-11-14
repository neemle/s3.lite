//! PORT OF go-src/cmd/config-versions.go (79 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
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

/// FileLogger is introduced to workaround the dependency about logrus
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct FileLogger {
    #[serde(rename = "enable")]
    pub Enable: bool,
    #[serde(rename = "filename")]
    pub Filename: String,
}

/// ConsoleLogger is introduced to workaround the dependency about logrus
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ConsoleLogger {
    #[serde(rename = "enable")]
    pub Enable: bool,
}

// anonymous struct in serverConfigV33.Policy
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct serverConfigV33_Policy {
    // OPA configuration.
    #[serde(rename = "opa")]
    pub OPA: opa::Args,

    // Add new external policy enforcements here.
}

/// serverConfigV33 is just like version '32', removes clientID from NATS and MQTT, and adds queueDir, queueLimit in all notification targets.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct serverConfigV33 {
    #[serde(skip)]
    pub Config: quick::Config, // ignore interfaces

    #[serde(rename = "version")]
    pub Version: String,

    // S3 API configuration.
    #[serde(rename = "credential")]
    pub Credential: auth::Credentials,
    #[serde(rename = "region")]
    pub Region: String,
    #[serde(rename = "worm")]
    pub Worm: config::BoolFlag,

    // Storage class configuration
    #[serde(rename = "storageclass")]
    pub StorageClass: storageclass::Config,

    // Notification queue configuration.
    #[serde(rename = "notify")]
    pub Notify: notify::Config,

    // Logger configuration
    #[serde(rename = "logger")]
    pub Logger: logger::Config,

    // Compression configuration
    #[serde(rename = "compress")]
    pub Compression: compress::Config,

    // OpenID configuration
    #[serde(rename = "openid", skip)] // TODO(compile): openid::Config is not (de)serializable; legacy v30 data is reset on migrate anyway
    pub OpenID: openid::Config,

    // External policy enforcements.
    #[serde(rename = "policy")]
    pub Policy: serverConfigV33_Policy,

    #[serde(rename = "ldapserverconfig")]
    pub LDAPServerConfig: xldap::LegacyConfig,
}
