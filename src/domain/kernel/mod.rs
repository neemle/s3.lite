//! s3.lite-kernel (Z0): small pure helpers, ids, pubsub, buffers. Moved from internal/* and pkg/*.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub mod once;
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
pub mod time;
pub mod xtime;
pub mod goduration;
pub mod gotime;
pub mod ellipses;
pub mod workers;
pub mod randreader;
pub mod mimedb;
pub mod url;
pub mod net;
pub mod dynamic_timeouts;
