//! The AMQP target against an in-process broker that speaks AMQP 0-9-1 by hand (connection and channel handshake,
//! exchange declaration, publisher confirms, basic.publish with its content frames): publishing with the options of the
//! target, confirms and refusals, credentials and virtual host, an unreachable broker and the persistent queue.
//!
//! Not verified against a real RabbitMQ: TLS (`amqps`), queue bindings and consumers, flow control, mandatory returns
//! and the properties the broker validates.

mod constants;
mod published;
mod behaviour;
mod broker;
mod an_error;
mod broker_an;
mod pending;
mod session;

use constants::{FRAME_END};
use published::{Published};
use behaviour::{Behaviour};
use broker::{Broker};
use an_error::{args_for, close_channel, close_connection, long_string, long_string_at, method, read_frame, recording_logger, serve, short_string_at, stored_with_url, target_for};
use pending::{Pending};
use session::{Session};
