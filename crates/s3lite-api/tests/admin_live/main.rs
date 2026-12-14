//! The admin REST API of a running server, called with signed requests: what each call changes and what it refuses.

mod support;
mod users;
mod groups;
mod policies;
mod service_accounts;
mod access_keys;
mod iam_transfer;
mod config;
mod bucket_settings;
mod tiers_and_jobs;
mod pools;
mod ldap_identity;
mod openid_identity;
mod server_calls;
mod plugin_identity;
