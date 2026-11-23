//! PORT OF go-src/internal/event/target/nats.go (481 lines)

#![warn(unused_must_use)]

mod nats_servers;
mod nats_conn;
mod nats_jet_stream;
mod constants;
mod nats_args_jet_stream;
mod nats_args;
mod nats_target;

#[cfg(feature = "nats")]
pub use nats_servers::new_nats_target;
#[cfg(feature = "nats")]
pub(crate) use nats_conn::NatsConn;
#[cfg(feature = "nats")]
pub(crate) use nats_jet_stream::NatsJetStream;
pub(crate) use constants::{
    ENV_NATSN_KEY_SEED, ENV_NATSTLS, ENV_NATSTLS_SKIP_VERIFY, ENV_NATS_ADDRESS,
    ENV_NATS_CERT_AUTHORITY, ENV_NATS_CLIENT_CERT, ENV_NATS_CLIENT_KEY, ENV_NATS_ENABLE,
    ENV_NATS_JET_STREAM, ENV_NATS_PASSWORD, ENV_NATS_PING_INTERVAL, ENV_NATS_QUEUE_DIR,
    ENV_NATS_QUEUE_LIMIT, ENV_NATS_SUBJECT, ENV_NATS_TLS_HANDSHAKE_FIRST, ENV_NATS_TOKEN,
    ENV_NATS_USERNAME, ENV_NATS_USER_CREDENTIALS, NATSN_KEY_SEED, NATSTLS,
    NATSTLS_HANDSHAKE_FIRST, NATSTLS_SKIP_VERIFY, NATS_ADDRESS, NATS_CERT_AUTHORITY,
    NATS_CLIENT_CERT, NATS_CLIENT_KEY, NATS_JET_STREAM, NATS_PASSWORD, NATS_PING_INTERVAL,
    NATS_QUEUE_DIR, NATS_QUEUE_LIMIT, NATS_SUBJECT, NATS_TOKEN, NATS_USERNAME,
    NATS_USER_CREDENTIALS,
};
pub use nats_args_jet_stream::NATSArgsJetStream;
pub use nats_args::NATSArgs;
#[cfg(feature = "nats")]
pub use nats_target::NATSTarget;

#[cfg(feature = "nats")]
use nats_servers::{flush_for_close, nats_block, not_connected_if_no_servers, store_dialed};
use nats_servers::{is_nats_err_no_servers};
#[cfg(feature = "nats")]
use constants::{FLUSH_TIMEOUT};
