//! What GetObject and HeadObject share: the request context, the authorization with the stored tags of the object, the
//! replication trust, the range, the expiry rule applied on read, the object lock filter and the response headers.
//! The old handlers `getObjectHandler` and `headObjectHandler` did these steps inline; here each is a function.

mod constants;
mod read;
mod trust_headers;

pub(crate) use read::Read;
pub(crate) use trust_headers::{access_event, put, sse_headers, trust_replication_of};

use constants::{RESPONSE_OVERRIDES};
use trust_headers::{marker_headers, response_overrides};
