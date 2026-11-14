//! Console inbound adapter: serves the built Angular console and the `/api/v1` REST API (web/swagger.yml)
//! over hyper. It drives the `ConsoleBackend` and `IamBackend` ports only; `vendor::console_objects` implements them
//! over `ports::object::ObjectLayer` and the IAM system; the composition root wires them
//! (`cmd::common_main::initConsoleServer`).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub mod account_api;
pub mod auth_api;
pub mod authz;
pub mod backend;
pub mod bucket_api;
pub mod groups_api;
pub mod http;
pub mod iam_json;
pub mod iam_port;
pub mod iam_router;
pub mod multipart;
pub mod object_api;
pub mod policies_api;
pub mod router;
pub mod server;
pub mod sessions;
pub mod static_files;
pub mod svcacct_api;
pub mod users_api;
pub mod ws;

pub use backend::ConsoleBackend;
pub use iam_port::IamBackend;
pub use router::ConsoleApp;
