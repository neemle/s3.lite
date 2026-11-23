//! An in-process LDAP server (plain, ldaps and StartTLS) with a small in-memory directory behind it.
//! It decodes the client's requests with the independent codec of `ber.rs`, so the tests assert on what the
//! client really sent (bind credentials, search base, scope, decoded filter, attribute list, paging control).

mod constants;
mod filter;
mod decode_result;
mod ctl;
mod op;
mod req;
mod out;
mod entry;
mod dir;
mod search_parameters;
mod handler;
mod server;
mod stream;
mod acceptor;

pub use constants::{PAGING_OID, START_TLS_OID};
pub use filter::Filter;
pub(crate) use decode_result::{decode_req, result};
pub use decode_result::{bind_result, done, entry, message, norm_dn, paging_control, result_op};
pub use ctl::Ctl;
pub use op::Op;
pub use req::Req;
pub use out::Out;
pub use entry::Entry;
pub use dir::Dir;
pub(crate) use handler::Handler;
pub use server::Server;

use decode_result::{paged, select, serve, substr_match, substring_pattern};
use search_parameters::{SearchParameters};
use stream::{Stream};
use acceptor::{Acceptor};
