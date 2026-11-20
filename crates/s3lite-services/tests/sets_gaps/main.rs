//! Gaps of the set layer that need a whole node: the purge barrier of delete markers when the drives fail, the bulk delete and
//! the locks of a pool whose sets keep separate (distributed) locks, and the calls of the notification system that gather the
//! tier statistics and the replication backlog from the peers.
#![recursion_limit = "512"]
mod dist;
mod notify;
mod purge;
#[allow(dead_code, reason = "the node of the notification tests: only part of it is used here")]
#[path = "../notify_iam/cluster.rs"]
mod cluster;
#[allow(dead_code, reason = "the helpers of the notification tests: only part of them are used here")]
#[path = "../notify_iam/common.rs"]
mod common;
#[allow(dead_code, reason = "the memory etcd of the IAM tests: only part of it is used here")]
#[path = "../iam_locks_listing/memory_etcd.rs"]
mod memory_etcd;
#[allow(dead_code, reason = "the server of the IAM tests: only part of it is used here")]
#[path = "../iam_locks_listing/server.rs"]
mod server;
