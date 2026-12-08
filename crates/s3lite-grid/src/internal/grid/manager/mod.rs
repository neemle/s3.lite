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
mod manager_incoming_conn;

pub use constants::{ROUTE_LOCK_PATH, ROUTE_PATH, ROUTE_PREFIX};
pub use http_request::HttpRequest;
pub use upgrade_fn::UpgradeFn;
pub use http_response::HttpResponse;
pub use http_handler_func::HttpHandlerFunc;
pub use auth_req_fn::AuthReqFn;
pub use upgrade_manager::new_manager;
pub use manager::Manager;
pub use manager_options::ManagerOptions;
pub use auth_fn::AuthFn;

