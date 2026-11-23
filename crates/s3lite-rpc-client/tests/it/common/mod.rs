//! Shared doubles: a fake HTTP/1.1 peer (one request per connection, `Connection: close`), the test host.

#![allow(dead_code)]

mod constants;
mod seen;
mod reply;
mod responder;
mod fake_server;
mod head_read;
mod test_env;

pub use constants::TOKEN;
pub use seen::Seen;
pub use reply::Reply;
pub use fake_server::FakeServer;
pub use head_read::{dead_addr, env, eventually, manager_for, rpc_host, storage_client, storage_client_at};
pub use test_env::TestEnv;

use responder::{Responder};
use head_read::{accept_loop};
