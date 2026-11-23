//! PORT OF go-src/internal/grid/manager.go (385 lines)

#![warn(unused_must_use)]

mod constants;
mod http_request;
mod upgrade_fn;
mod http_response;
mod http_handler_func;
mod auth_req_fn;
mod upgrade_manager;
mod manager;
mod manager_options;
mod manager_setup;
mod auth_fn;

pub use constants::{ROUTE_LOCK_PATH, ROUTE_PATH};
pub use http_request::HttpRequest;
pub use upgrade_fn::UpgradeFn;
pub use http_response::HttpResponse;
pub use http_handler_func::HttpHandlerFunc;
pub use auth_req_fn::AuthReqFn;
pub(crate) use upgrade_manager::upgrade_http;
pub use upgrade_manager::new_manager;
pub use manager::Manager;
pub use manager_options::ManagerOptions;
pub use auth_fn::AuthFn;

use upgrade_manager::{mark_local_host};
use manager_setup::{ManagerSetup};
