//! The kit of the REST surfaces under the admin API, the STS and the internode servers: how a call answers on a node that has not
//! started, the proxying of a call to another node, the STS form, the route tables, the error replies, the keep-alive replies and
//! the streamed replies.

mod call_its;
mod body_its;
mod unencodable;

use call_its::{call_on, fresh, get, gone_after_work, text};
use unencodable::{Unencodable};
