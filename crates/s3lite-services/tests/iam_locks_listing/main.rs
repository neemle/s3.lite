//! Behaviour tests of the IAM subsystem, the node-local lock table and the listing code of the object layer. They run
//! against the real services: IAM over a real erasure object layer on temporary drives (and over an in-memory etcd),
//! the lock table directly, the listing over drives that are damaged on purpose.
mod common;
mod iam_accounts;
mod iam_damage;
mod iam_cache_locks;
mod iam_decisions;
mod iam_edges;
mod iam_encryption;
mod iam_entities;
mod iam_etcd;
mod iam_gaps;
mod ims_tail;
mod etcd_sweep;
#[path = "../iam_sweeps/flaky_storage.rs"]
mod flaky_storage;
#[path = "../iam_sweeps/scenarios.rs"]
mod scenarios;
mod store_failures;
mod store_forged;
mod store_sweeps;
mod iam_groups;
mod iam_init;
mod iam_plugin;
mod iam_policies;
mod iam_protocol;
mod iam_refresh;
mod iam_storage;
mod iam_store_edges;
mod iam_tail;
mod iam_replicated;
mod iam_users;
mod jwt;
mod listing;
mod listing_damage;
mod local_locker;
mod local_locker_codec;
mod memory_etcd;
mod server;
mod walk;
