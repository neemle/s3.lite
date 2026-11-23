//! The Redis target against an in-process server that speaks RESP2 (arrays of bulk strings in, simple strings and integers
//! out): the namespace and the access format, authentication, the type check of an existing key, offline detection, the
//! connection pool and the persistent queue.
//!
//! Not verified against a real Redis: RESP3, TLS, Sentinel and Cluster (the target uses a plain connection to one server).

mod behaviour;
mod redis;
mod target_an;
mod queue_an;

use behaviour::{Behaviour};
use redis::{Redis};
use target_an::{args_for, serve, target_for};
