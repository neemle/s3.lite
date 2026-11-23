//! The REST client (internode RPC): request construction, error mapping, offline marking, health-check recovery,
//! and the logging hooks, against a fake `RoundTripper` and (for the transport adapters) a real in-process server.

mod seen;
mod answer;
mod fake;
mod client_error;
mod reqwest_adapter;

use seen::{Seen};
use answer::{Answer};
use fake::{Fake};
use client_error::{no_values};
