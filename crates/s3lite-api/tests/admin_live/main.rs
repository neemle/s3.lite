//! The admin REST API of a running server, called with signed requests: what each call changes and what it refuses.

mod access_keys;
mod bucket_settings;
mod config;
mod groups;
mod iam_transfer;
mod ldap_identity;
mod openid_identity;
mod plugin_identity;
mod policies;
mod pools;
mod server_calls;
mod service_accounts;
mod support;
mod tiers_and_jobs;
mod users;
