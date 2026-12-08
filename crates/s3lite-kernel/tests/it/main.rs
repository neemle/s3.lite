//! Integration tests of s3lite-kernel: public contract only (`s3lite_kernel::{domain::kernel, internal, pkg}`).
#![expect(
    clippy::cognitive_complexity,
    reason = "assertion tables: every assert! macro counts as a branch"
)]
mod amztime;
mod arn_wildcard;
mod bandwidth;
mod bpool;
mod bucketname;
mod cachevalue;
mod edge_cases;
mod dynamic_sleeper;
mod ellipses;
mod reference_diff;
mod host_port;
mod env;
mod envname;
mod ioutil;
mod lsync;
mod net;
mod once;
mod panics;
mod pkg_misc;
mod pathx;
mod pubsub;
mod ringbuffer;
mod set;
mod small_algos;
mod transport;
mod units;
