//! The IAM store over a storage that fails one call at a time, every call of the administrator's work in turn and each time
//! with every kind of failure the store tells apart: the answer is an error or the work, the cache and the storage stay usable.
use crate::common::ctx;
use crate::flaky_storage::{FAULTS, Fault, swept};
use crate::memory_etcd::MemoryEtcd;
use crate::scenarios::{changes, directory_config_line, directory_reads, populate, populate_directory, reads, replicated_changes, replicated_snapshots};
use crate::server::{Setup, TestServer};
use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use s3lite_testkit::ldap_server::standard_directory;
use std::sync::atomic::{AtomicUsize, Ordering};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_reads_of_the_store_meet_every_failure_of_the_storage_over_the_object_layer() {
    let server = TestServer::start("sweep-reads-objects").await;
    let iam = server.iam();
    let temporary = populate(&iam).await;
    let met = swept(&iam, &FAULTS, || reads(&iam, &temporary)).await;
    assert!(met > 100, "the reads make many calls: {met}");
    reads(&iam, &temporary).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_reads_of_the_store_meet_every_failure_of_the_storage_over_an_etcd() {
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_over_etcd("sweep-reads-etcd", &etcd).await;
    let iam = server.iam();
    let temporary = populate(&iam).await;
    let met = swept(&iam, &FAULTS, || reads(&iam, &temporary)).await;
    assert!(met > 100, "the reads make many calls: {met}");
    reads(&iam, &temporary).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_changes_of_the_store_meet_every_failure_of_the_storage_over_an_etcd() {
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_over_etcd("sweep-changes-etcd", &etcd).await;
    let iam = server.iam();
    populate(&iam).await;
    let round = AtomicUsize::new(0);
    let met = swept(&iam, &FAULTS, || changes(&iam, round.fetch_add(1, Ordering::SeqCst))).await;
    assert!(met > 100, "the changes make many calls: {met}");
    iam.load(&ctx(), false).await.expect("the store loads again");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_changes_of_the_store_meet_every_failure_of_the_storage_over_the_object_layer() {
    let server = TestServer::start("sweep-changes-objects").await;
    let iam = server.iam();
    populate(&iam).await;
    let round = AtomicUsize::new(0);
    let met = swept(&iam, &[Fault::Plain, Fault::Stale], || changes(&iam, round.fetch_add(1, Ordering::SeqCst))).await;
    assert!(met > 100, "the changes make many calls: {met}");
    iam.load(&ctx(), false).await.expect("the store loads again");
}

/// A node whose users are in the directory that stays up with it, over the object layer or over the etcd.
async fn directory_node(tag: &str, etcd: Option<&MemoryEtcd>) -> (TestServer, LdapServer) {
    let directory = LdapServer::dir(standard_directory::standard());
    let setup = Setup { pools: 1, config_lines: vec![directory_config_line(&directory.addr())], etcd: etcd.map(|etcd| etcd.client("s3lite/")), ..Default::default() };
    (TestServer::start_with(tag, setup).await, directory)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_reads_of_a_directory_node_meet_every_failure_of_the_storage_over_the_object_layer() {
    let (server, _directory) = directory_node("sweep-directory-objects", None).await;
    let iam = server.iam();
    let temporaries = populate_directory(&iam).await;
    let met = swept(&iam, &FAULTS, || directory_reads(&iam, &temporaries)).await;
    assert!(met > 50, "the reads make many calls: {met}");
    directory_reads(&iam, &temporaries).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_reads_of_a_directory_node_meet_every_failure_of_the_storage_over_an_etcd() {
    let etcd = MemoryEtcd::new();
    let (server, _directory) = directory_node("sweep-directory-etcd", Some(&etcd)).await;
    let iam = server.iam();
    let temporaries = populate_directory(&iam).await;
    let met = swept(&iam, &FAULTS, || directory_reads(&iam, &temporaries)).await;
    assert!(met > 50, "the reads make many calls: {met}");
    directory_reads(&iam, &temporaries).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_changes_of_another_site_meet_what_is_stored_over_an_etcd_and_over_the_object_layer() {
    let etcd = MemoryEtcd::new();
    let over_etcd = TestServer::start_over_etcd("replicated-churn-etcd", &etcd).await;
    populate(&over_etcd.iam()).await;
    let over_objects = TestServer::start("replicated-churn-objects").await;
    populate(&over_objects.iam()).await;
    for (round, server) in [&over_etcd, &over_objects].into_iter().enumerate() {
        replicated_changes(&server.iam(), round, &[-30, 20, -5, 40, 60, 30]).await;
        server.iam().load(&ctx(), false).await.expect("the store loads again");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_snapshots_of_another_site_meet_every_failure_of_the_storage() {
    let etcd = MemoryEtcd::new();
    let over_etcd = TestServer::start_over_etcd("replicated-snapshots-etcd", &etcd).await;
    let iam = over_etcd.iam();
    let round = AtomicUsize::new(0);
    let met = swept(&iam, &FAULTS, || replicated_snapshots(&iam, round.fetch_add(1, Ordering::SeqCst))).await;
    assert!(met > 20, "the snapshots make many calls: {met}");

    let over_objects = TestServer::start("replicated-snapshots-objects").await;
    let iam = over_objects.iam();
    swept(&iam, &[Fault::Plain, Fault::Stale], || replicated_snapshots(&iam, round.fetch_add(1, Ordering::SeqCst))).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn records_the_store_did_not_write_are_read_and_expired_over_both_backends() {
    use crate::scenarios::{expired_identities, forge_expired, forged_records, read_expired};
    let etcd = MemoryEtcd::new();
    let over_etcd = TestServer::start_over_etcd("forged-records-etcd", &etcd).await;
    let over_objects = TestServer::start("forged-records-objects").await;
    for server in [&over_etcd, &over_objects] {
        let iam = server.iam();
        populate(&iam).await;
        for round in 0..2 {
            forged_records(&iam, round).await;
            expired_identities(&iam, round).await;
        }
    }
    // the removal of the expired credentials is refused by the etcd
    let forged = forge_expired(&over_etcd.iam(), 7).await;
    etcd.fail_writes_below("s3lite/config/iam/sts/", "etcd refuses the removal");
    read_expired(&over_etcd.iam(), &forged).await;
    etcd.recover();
    over_etcd.iam().load(&ctx(), false).await.expect("the store loads again");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_expiry_of_credentials_meets_every_failure_of_the_storage() {
    use crate::scenarios::expired_identities;
    let etcd = MemoryEtcd::new();
    let over_etcd = TestServer::start_over_etcd("expired-sweep-etcd", &etcd).await;
    let iam = over_etcd.iam();
    let round = AtomicUsize::new(0);
    let met = swept(&iam, &FAULTS, || expired_identities(&iam, round.fetch_add(1, Ordering::SeqCst))).await;
    assert!(met > 20, "the expiry makes many calls: {met}");

    let over_objects = TestServer::start("expired-sweep-objects").await;
    let iam = over_objects.iam();
    swept(&iam, &[Fault::Plain, Fault::NotFound, Fault::Stale], || expired_identities(&iam, round.fetch_add(1, Ordering::SeqCst))).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_removal_of_expired_credentials_meets_every_failure_of_the_storage() {
    use crate::scenarios::expire_directly;
    let etcd = MemoryEtcd::new();
    let over_etcd = TestServer::start_over_etcd("expire-directly-etcd", &etcd).await;
    let iam = over_etcd.iam();
    let round = AtomicUsize::new(100);
    let met = swept(&iam, &FAULTS, || expire_directly(&iam, round.fetch_add(1, Ordering::SeqCst))).await;
    assert!(met > 10, "the removal makes calls: {met}");

    let over_objects = TestServer::start("expire-directly-objects").await;
    let iam = over_objects.iam();
    swept(&iam, &[Fault::Plain, Fault::NotFound], || expire_directly(&iam, round.fetch_add(1, Ordering::SeqCst))).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_changes_of_another_site_meet_every_failure_of_the_storage_over_an_etcd() {
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_over_etcd("replicated-sweep-etcd", &etcd).await;
    let iam = server.iam();
    populate(&iam).await;
    let round = AtomicUsize::new(500);
    let met = swept(&iam, &[Fault::Plain, Fault::Stale], || replicated_changes(&iam, round.fetch_add(1, Ordering::SeqCst), &[-30, 20])).await;
    assert!(met > 100, "the changes make many calls: {met}");
}
