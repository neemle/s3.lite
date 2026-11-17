//! Console inbound adapter: serves the built Angular console and the `/api/v1` REST API (web/swagger.yml)
//! over hyper. It drives the `ConsoleBackend` and `IamBackend` ports only; `console_objects` (and the root `adapters::console_iam`) implement them
//! over `ports::object::ObjectLayer` and the IAM system; the composition root wires them
//! (`cmd::common_main::initConsoleServer`).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub mod access_rules_api;
pub mod account_api;
pub mod auth_api;
pub mod authz;
pub mod backend;
pub mod bucket_api;
pub mod bucket_cfg_api;
pub mod bucket_events_api;
pub mod config_api;
pub mod go_api;
pub mod groups_api;
pub mod http;
pub mod idp_api;
pub mod iam_json;
pub mod iam_port;
pub mod iam_router;
pub mod kms_api;
pub mod login_limiter;
pub mod multipart;
pub mod object_api;
pub mod object_ops_api;
pub mod ops_router;
pub mod policies_api;
pub mod policy_rules;
pub mod remote_api;
pub mod replication_api;
pub mod route_table;
pub mod router;
pub mod server_port;
pub mod server;
pub mod sessions;
pub mod static_files;
pub mod svcacct_api;
pub mod users_api;
pub mod xml_lite;
pub mod zip_stream;
pub mod ws;

pub use backend::ConsoleBackend;
pub use iam_port::IamBackend;
pub use router::ConsoleApp;
