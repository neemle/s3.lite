//! Integration tests of s3lite-kernel: public contract only (`crate::{domain::kernel, internal, pkg}`).
#![expect(
    clippy::cognitive_complexity,
    reason = "assertion tables: every assert! macro counts as a branch"
)]
pub(crate) mod amztime;
pub(crate) mod arn_wildcard;
pub(crate) mod bandwidth;
pub(crate) mod bpool;
pub(crate) mod bucketname;
pub(crate) mod cachevalue;
pub(crate) mod edge_cases;
pub(crate) mod dynamic_sleeper;
pub(crate) mod ellipses;
pub(crate) mod go_diff;
pub(crate) mod host_port;
pub(crate) mod env;
pub(crate) mod envname;
pub(crate) mod ioutil;
pub(crate) mod lsync;
pub(crate) mod net;
pub(crate) mod once;
pub(crate) mod panics;
pub(crate) mod pkg_misc;
pub(crate) mod pathx;
pub(crate) mod pubsub;
pub(crate) mod ringbuffer;
pub(crate) mod set;
pub(crate) mod small_algos;
pub(crate) mod transport;
pub(crate) mod units;
