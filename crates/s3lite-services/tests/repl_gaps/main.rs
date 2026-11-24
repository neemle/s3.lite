//! The gaps of the bucket replication tests: the trust of a replication request, the reads and tag calls proxied to the
//! targets of an active-active setup, the queues of the replication pool, the comparison with the replica a target holds,
//! the files of the failed objects and of the resync status, and the difference of a bucket. They run on the beds of the
//! behaviour tests (`tests/it`): a real object layer on temporary drives and a scripted in-memory remote S3.
#[allow(dead_code, unused_imports)]
#[path = "../it/prelude.rs"]
mod prelude;
#[allow(dead_code, unused_imports)]
#[path = "../it/remote_s3/mod.rs"]
mod remote_s3;
#[allow(dead_code, unused_imports)]
#[path = "../it/replication.rs"]
mod replication;
#[allow(dead_code, unused_imports)]
#[path = "../it/support.rs"]
mod support;

mod bed;
mod diff;
mod head;
mod mrf;
mod pool_queue;
mod proxy;
mod resync_files;
mod tagging;
mod trust;
mod delete_run;
mod resync_ctl;
mod object_run;
mod pool_ops;
mod robust;
mod unreadable;
mod mrf_heal;
mod creation;
mod heal_infos;
