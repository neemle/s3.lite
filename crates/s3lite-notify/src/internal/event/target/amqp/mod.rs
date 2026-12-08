//! PORT OF go-src/internal/event/target/amqp.go (376 lines)

#![warn(unused_must_use)]

mod amqp_uri;
mod amqp_uri_obj;
mod amqp_uri_dial;
mod amqp_args;
mod constants;
mod amqp_target;

pub(crate) use amqp_uri::AmqpURI;
#[cfg(feature = "amqp")]
pub use amqp_uri_dial::new_amqp_target;
#[cfg(feature = "amqp")]
pub(crate) use s3lite_notify_adapters::amqp::AmqpConnection;
pub use amqp_args::AMQPArgs;
pub(crate) use constants::{
    AMQP_AUTO_DELETED, AMQP_DELIVERY_MODE, AMQP_DURABLE, AMQP_EXCHANGE, AMQP_EXCHANGE_TYPE,
    AMQP_IMMEDIATE, AMQP_INTERNAL, AMQP_MANDATORY, AMQP_NO_WAIT, AMQP_PUBLISHER_CONFIRMS,
    AMQP_QUEUE_DIR, AMQP_QUEUE_LIMIT, AMQP_ROUTING_KEY, AMQP_URL, ENV_AMQPURL,
    ENV_AMQP_AUTO_DELETED, ENV_AMQP_DELIVERY_MODE, ENV_AMQP_DURABLE, ENV_AMQP_ENABLE,
    ENV_AMQP_EXCHANGE, ENV_AMQP_EXCHANGE_TYPE, ENV_AMQP_IMMEDIATE, ENV_AMQP_INTERNAL,
    ENV_AMQP_MANDATORY, ENV_AMQP_NO_WAIT, ENV_AMQP_PUBLISHER_CONFIRMS, ENV_AMQP_QUEUE_DIR,
    ENV_AMQP_QUEUE_LIMIT, ENV_AMQP_ROUTING_KEY,
};
#[cfg(feature = "amqp")]
pub use amqp_target::AMQPTarget;
#[cfg(all(test, feature = "amqp"))]
pub(crate) use amqp_target::{BUCKET_HEADER, EVENT_HEADER};

#[cfg(not(feature = "amqp"))]
use amqp_uri_dial::{validate_amqp_url_without_client};
