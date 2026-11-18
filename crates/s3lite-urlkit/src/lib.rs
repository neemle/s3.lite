//! s3lite-urlkit: the URL pieces of the S3 server on `percent-encoding` and `url`.
//!
//! - [`s3_escape`] (and `Values::Encode`): the one S3 query escaping, tier 1 (SigV4 canonical query, presign, redirects).
//! - [`Values`]: the query / form multimap (`r.Form`, `r.URL.Query()`), strict [`ParseQuery`].
//! - [`URL`]: a URI reference with decoded `Path` + `RawPath` hint, request targets and drive paths (see its module).
#![warn(unused_must_use)]
mod escape;
mod url;
mod values;

pub use escape::{escape, s3_escape, unescape, EscapeError, Mode, path_escape, path_unescape, query_escape, query_unescape};
pub use url::{parse_text, parse_request_uri, Userinfo, URL};
pub use values::{parse_query, parse_query_partial, Values};
