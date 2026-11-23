//! PORT OF go-src/internal/event/target/nsq.go (288 lines)

#![warn(unused_must_use)]

mod constants;
mod nsq_args_tls;
mod nsq_args;
mod nsq_producer;
mod nsq_functions;
mod nsq_target;

pub use constants::MAX_RESPONSE_FRAME;
pub(crate) use constants::{
    ENV_NSQTLS, ENV_NSQTLS_SKIP_VERIFY, ENV_NSQ_ADDRESS, ENV_NSQ_ENABLE, ENV_NSQ_QUEUE_DIR,
    ENV_NSQ_QUEUE_LIMIT, ENV_NSQ_TOPIC, NSQTLS, NSQTLS_SKIP_VERIFY, NSQ_ADDRESS, NSQ_QUEUE_DIR,
    NSQ_QUEUE_LIMIT, NSQ_TOPIC,
};
pub use nsq_args_tls::NSQArgsTLS;
pub use nsq_args::NSQArgs;
#[cfg(feature = "nsq")]
pub use nsq_producer::NSQProducer;
#[cfg(feature = "nsq")]
pub use nsq_functions::new_nsq_target;
#[cfg(feature = "nsq")]
pub use nsq_target::NSQTarget;

#[cfg(feature = "nsq")]
use nsq_functions::{read_reply};
