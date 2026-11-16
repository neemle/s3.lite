//! Go `cmd/etcd.go` lives in crate `s3lite-etcd` (together with the four items of other stems it uses:
//! `defaultContextTimeout`, `etcdLogIf`/`etcdLogOnceIf`, `ConfigError::NotFound`, `options`); every old name resolves here.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
pub use s3lite_etcd::cmd::*;
