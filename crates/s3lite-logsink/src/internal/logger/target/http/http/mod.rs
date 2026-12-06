//! PORT OF go-src/internal/logger/target/http/http.go (654 lines)

#![warn(unused_must_use)]

mod queue_worker;

mod constants;
#[cfg(test)]
mod vendor_idents_tests;
mod log_chan;
mod payload;
mod log_once_fn;
mod block_batch;
mod config;
mod target;
mod target_stores;
mod target_start_log;

pub(crate) use constants::LOG_CH_LOCK;
pub use constants::{HTTP_LOGGER_EXTENSION, LOG_CH_BUFFERS};
pub(crate) use log_chan::LogChan;
pub use payload::Payload;
pub(crate) use log_once_fn::LogOnceFn;
pub use block_batch::{create_or_adjust_global_buffer, new};
pub use config::Config;
pub use target::Target;

use block_batch::block_on;
