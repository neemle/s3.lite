//! Tests of the crate: the behaviour of the client against a scripted S3 endpoint (`fake`, `memstore`), the pure helpers and the packages.

//! Tests of the crate: the behaviour of the client against a scripted S3 endpoint (`fake`, `memstore`), the pure helpers and the packages.
mod client_basic;
mod client_buckets;
mod client_calls;
mod client_edge_cases;
mod client_list;
mod client_more;
mod client_malformed;
mod client_misc;
mod client_objects;
mod client_put;
mod client_retry;
mod client_transport;
mod common;
mod credentials_cache;
mod credentials_iam;
mod error_arms;
mod fake;
mod memstore;
mod panics;
mod object_reading;
mod pkg_edge_cases;
mod pkg_helpers;
mod request_flows;
mod request_helpers;
mod request_more;
mod pkg_s3utils;
mod pkg_set;
mod pkg_units;
mod signer;
mod signer_branches;
mod signer_vectors;
mod types;

mod errors_are;
mod reading_an;

use errors_are::{inner, utc};
