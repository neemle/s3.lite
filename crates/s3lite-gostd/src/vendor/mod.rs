#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
pub mod bytesink;
pub mod cors;
pub mod errors;
pub mod gzhttp;
#[cfg(feature = "httptest")]
pub mod httptest;
pub mod mux;
pub mod net_http;
pub mod net_textproto;
pub mod xmlref;
