//! PORT OF go-src/internal/event/target/webhook.go (316 lines)

#![warn(unused_must_use)]

mod constants;
mod webhook_args;
mod webhook_target;
mod client_webhook;

pub(crate) use constants::{
    ENV_WEBHOOK_CLIENT_CERT, ENV_WEBHOOK_CLIENT_KEY, ENV_WEBHOOK_QUEUE_DIR,
    ENV_WEBHOOK_QUEUE_LIMIT, WEBHOOK_AUTH_TOKEN, WEBHOOK_CLIENT_CERT, WEBHOOK_CLIENT_KEY,
    WEBHOOK_ENDPOINT, WEBHOOK_QUEUE_DIR, WEBHOOK_QUEUE_LIMIT,
};
pub use constants::{ENV_WEBHOOK_AUTH_TOKEN, ENV_WEBHOOK_ENABLE, ENV_WEBHOOK_ENDPOINT};
pub use webhook_args::WebhookArgs;
pub use webhook_target::WebhookTarget;
pub use client_webhook::new_webhook_target;

use client_webhook::{client_with_certificate, connect_to_first};
