//! s3lite-urlkit: the URL pieces of the S3 server on `percent-encoding` and `url`.
//!
//! - [`s3_escape`] (and `Values::Encode`): the one S3 query escaping, tier 1 (SigV4 canonical query, presign, redirects).
//! - [`Values`]: the query / form multimap (`r.Form`, `r.URL.Query()`), strict [`ParseQuery`].
//! - [`URL`]: a URI reference with decoded `Path` + `RawPath` hint, request targets and drive paths (see its module).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
mod escape;
mod url;
mod values;

pub use escape::{escape, s3_escape, unescape, EscapeError, Mode, PathEscape, PathUnescape, QueryEscape, QueryUnescape};
pub use url::{Parse, ParseRequestURI, Userinfo, URL};
pub use values::{ParseQuery, ParseQueryPartial, Values};
