//! A server in the test process: one pool of four temporary drives under a real object layer, the service shells the boot
//! wires (IAM, bucket metadata, config, notification, replication, tiers), the root credentials, and a client that signs
//! its calls (SigV4) and sends them through the admin router. The integration tests of the handlers share it, so a handler is
//! driven the way a caller drives it: signed request in, reply out.

mod constants;
mod reply;
mod call;
mod setup;
mod test_server;
mod server_functions;

pub use constants::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY};
pub(crate) use constants::REGION;
pub(crate) use reply::Reply;
pub(crate) use call::Call;
pub(crate) use setup::Setup;
pub use test_server::TestServer;
pub(super) use server_functions::free_port;

use constants::{DRIVES};
use server_functions::{initialize, listen_on, signed_request, wire};
