//! s3.lite-kernel (Z0): small pure helpers, ids, pubsub, buffers. Moved from internal/* and pkg/*.
#![warn(unused_must_use)]

pub mod errcode;
pub mod once;
pub mod ids;
pub mod parse;
pub mod units;
pub mod global_context;
pub mod objnames;
pub mod vendor;
pub mod vendor_ident;
pub mod sysdirs;
mod sysdirs_reserved;
pub mod metaprefix;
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
pub mod ellipses;
pub mod workers;
pub mod randreader;
pub mod mimedb;
pub mod url;
pub mod wire_json;
pub mod json_text;
pub mod headerkey;
pub mod roundtrip;
pub mod pathx;
pub mod pathjoin;
pub mod net;
pub mod dynamic_sleeper;
pub mod dynamic_timeouts;

#[cfg(test)]
pub(crate) mod vendor_tests;
#[cfg(test)]
mod vendor_ident_tests;
#[cfg(test)]
mod small_helpers_tests;
#[cfg(test)]
mod pattern_tests;
#[cfg(test)]
mod timing_and_path_tests;
#[cfg(test)]
mod concurrency_tests;
#[cfg(test)]
mod value_tests;
#[cfg(test)]
mod single_path_segment_tests;
