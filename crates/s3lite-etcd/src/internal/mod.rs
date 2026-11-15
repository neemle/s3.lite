//! Go package `internal`: only `config::{dns, etcd}` live in this crate; `http` is the consumed http crate (private).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod config;
pub(crate) use s3lite_http::internal::http;
