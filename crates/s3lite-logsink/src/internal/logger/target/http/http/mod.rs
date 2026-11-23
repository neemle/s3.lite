//! PORT OF go-src/internal/logger/target/http/http.go (654 lines)

#![warn(unused_must_use)]

mod queue_worker;

mod constants;
mod log_chan;
mod payload;
mod log_once_fn;
mod block_batch;
mod config;
mod target;
mod target_start_log;

pub(crate) use constants::{
    LOG_CH_LOCK, MAX_WORKERS, MAX_WORKERS_WITH_BATCH_EVENTS, STATUS_CLOSED, STATUS_OFFLINE,
    STATUS_ONLINE,
};
pub use constants::{HTTP_LOGGER_EXTENSION, LOG_CH_BUFFERS};
pub(crate) use log_chan::LogChan;
pub use payload::Payload;
pub(crate) use log_once_fn::LogOnceFn;
pub use block_batch::{create_or_adjust_global_buffer, new};
pub use config::Config;
pub use target::Target;

use constants::{CONTENT_TYPE, SRV_DEPLOYMENT_ID, SRV_VERSION, WEBHOOK_EVENT_PAYLOAD_COUNT};
use block_batch::{batch_count, block_on, entry_to_value};
