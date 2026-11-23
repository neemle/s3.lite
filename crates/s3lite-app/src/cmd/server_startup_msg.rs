//! PORT OF go-src/cmd/server-startup-msg.go (196 lines)
//!
//! What the server prints once it is up: the endpoints of its API, and a notice when the start was incomplete. (The copyright
//! banner, the root credentials, the region, the documentation link and the notification ARNs of the original are not printed.)
#![warn(unused_must_use)]
use crate::cmd::App;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_services::cmd::{NotificationRules, cfg, new_console_logger};
use s3lite_erasure::prelude::Engine as _;
use s3lite_ports::prelude::Engine as _;
use s3lite_services::cmd::Engine as _;
use s3lite_types::prelude::Engine as _;
use s3lite_xl_storage::prelude::Engine as _;
use std::io::Write as _;
use anyhow::anyhow;
use s3lite_service_core::prelude::Error;

use s3lite_api::internal::color;
use s3lite_api::internal::logger;

/// The line that names the endpoints the API answers on.
pub(crate) fn api_line(api_endpoints: &[String]) -> String {
    color::blue("API: ") + &color::bold(&format!("{} ", api_endpoints.join("  ").trim()))
}

/// Prints the startup message; an incomplete start is also delivered to the console log of the server.
pub(crate) fn print_startup_message(app: App, api_endpoints: Vec<String>, err: Option<Error>) {
    // TODO(port): Send is async in Rust; fire and forget
    err.zip(app.tele.console_sys.read().clone()).into_iter().for_each(|(error, console)| {
        let message = format!("Server startup failed with '{error}', some features may be missing");
        tokio::spawn(async move { let _ = console.deliver_entry(&GLOBAL_CONTEXT, &message).await; });
    });

    logger::startup(&api_line(&api_endpoints), &[]);
}

#[cfg(test)]
mod tests;
