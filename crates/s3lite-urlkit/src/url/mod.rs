//! `url.URL`: a URI reference with the fields Go code reads (decoded `Path` plus the `RawPath` hint, `Host` kept as
//! written including the port). It is not `url::Url`: HTTP request targets (`/bucket/key?x`), local drive paths and the
//! S3 object path decoding need relative references and a verbatim `host:port`, which `url::Url` normalises away.
//! Resolving a reference against a base (redirects) is `url::Url::join`.

#![warn(unused_must_use)]

mod userinfo;
mod url;
mod valid_parse;

pub use userinfo::Userinfo;
pub use url::URL;
pub use valid_parse::{parse_request_uri, parse_text};

use valid_parse::{split_host_port, valid_encoded};
