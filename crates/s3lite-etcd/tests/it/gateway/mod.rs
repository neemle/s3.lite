//! An in-memory etcd for the tests: an ordered key space with leases, ranges, prefix deletes, a log of every request in
//! the shape of the etcd v3 API paths, fault injection, and a watch and a lock for the clients that use them. It is a
//! `KvBackend`, so a test builds an `EtcdClient` over it and asserts what the client asks the cluster for.

#![allow(dead_code)]

mod b64_webhook;
mod entry;
mod logged;
mod state;
mod gateway;
mod mem;
mod mem_watch;
mod seen;
mod webhook;

pub use b64_webhook::b64;
pub use entry::Entry;
pub use logged::Logged;
pub use state::State;
pub use gateway::Gateway;
pub use seen::Seen;
pub use webhook::Webhook;

use b64_webhook::{accept_webhook_connections, prefix_end, select};
use mem::{Mem};
use mem_watch::{MemWatch};
