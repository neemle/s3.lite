//! The NATS target against an in-process server that speaks the core protocol (INFO, CONNECT, PING/PONG, SUB, PUB, HPUB, MSG):
//! plain publishing, credentials, JetStream acknowledgements, a lost connection, an unreachable server, TLS options that a
//! plain server cannot satisfy, and the persistent queue.
//!
//! Not verified against a real nats-server: TLS handshakes, JWT/nkey authentication and JetStream stream management.

mod nats;
mod shared;
mod outcome;
mod an_error;
mod server_when;

