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

