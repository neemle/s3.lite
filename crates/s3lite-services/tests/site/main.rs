//! Site replication between real sites in one process: every site is a services server with its own drives, object layer and
//! state; the sites call each other over loopback gRPC like in production (see `s3lite_testkit::site_pair`).
#![recursion_limit = "512"]
mod disk_faults;
mod fixture;
mod buckets;
mod heal;
mod heal_more;
mod heal_support;
mod iam;
mod iam_peer;
mod initial_sync;
mod meta;
mod peer_ops;
mod perf;
mod resync;
mod rpc;
mod status;
mod targets;
mod topology;
mod linking;
