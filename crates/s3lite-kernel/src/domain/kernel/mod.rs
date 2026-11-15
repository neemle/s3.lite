//! s3.lite-kernel (Z0): small pure helpers, ids, pubsub, buffers. Moved from internal/* and pkg/*.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub mod once;
pub mod ids;
pub mod parse;
pub mod units;
pub mod global_context;
pub mod objnames;
pub mod miscutil;
pub mod hostaddr;
pub mod bucketname;
pub mod cachevalue;
pub mod color;
pub mod amztime;
pub mod arn;
pub mod bpool;
pub mod ringbuffer;
pub mod lsync;
pub mod pubsub;
pub mod set;
pub mod wildcard;
pub mod trie;
pub mod words;
pub mod xtime;
// Go time shims live in s3lite-gostd (R0); the old paths keep resolving.
pub use s3lite_gostd::domain::kernel::{goduration, gotime, time};
pub mod ellipses;
pub mod workers;
pub mod randreader;
pub mod mimedb;
pub mod url;
pub mod pathx;
pub mod pathjoin;
pub mod net;
pub mod dynamic_timeouts;
