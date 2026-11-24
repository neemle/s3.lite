//! What the IAM stores do when the world around them fails in one way for a whole call: a KMS that cannot seal or open a
//! record, a context that is canceled before the call.
use crate::common::ctx;
use crate::memory_etcd::MemoryEtcd;
use crate::scenarios::{changes, populate, reads};
use crate::server::{Setup, TestServer};
use s3lite_ctx::Ctx;
use s3lite_services::cmd::*;
use s3lite_testkit::kms_faults::{KmsFaults, faulty_kms};
use s3lite_types::reloc::iam::{GroupInfo, MappedPolicyMap, PolicyDoc, UserIdentity};
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;

/// A server whose IAM data is sealed by a KMS that fails on demand (the same key the server was started with).
async fn server_with_failing_kms(tag: &str, etcd: Option<&MemoryEtcd>) -> (TestServer, KmsFaults) {
    let server = TestServer::start_with(tag, Setup { pools: 1, kms: true, etcd: etcd.map(|etcd| etcd.client("s3lite/")), ..Default::default() }).await;
    let (kms, faults) = faulty_kms("iam-test-key").expect("the faulty KMS");
    *server.app.cells.cfg.kms.write() = Some(kms);
    (server, faults)
}

fn switch(on: &AtomicBool, failing: bool) {
    KmsFaults::set(on, failing);
}

async fn seal_and_open_failures(server: &TestServer, faults: &KmsFaults) {
    let iam = server.iam();
    let temporary = populate(&iam).await;

    switch(&faults.generate_key, true);
    for round in 0..2 {
        changes(&iam, round).await;
    }
    switch(&faults.generate_key, false);

    switch(&faults.decrypt, true);
    reads(&iam, &temporary).await;
    assert!(iam.load(&ctx(), false).await.is_err(), "the records cannot be opened");
    switch(&faults.decrypt, false);

    iam.load(&ctx(), false).await.expect("the store loads once the KMS answers again");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kms_that_cannot_seal_or_open_fails_the_changes_and_the_reads_over_the_object_layer() {
    let (server, faults) = server_with_failing_kms("kms-fail-objects", None).await;
    seal_and_open_failures(&server, &faults).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kms_that_cannot_seal_or_open_fails_the_changes_and_the_reads_over_an_etcd() {
    let etcd = MemoryEtcd::new();
    let (server, faults) = server_with_failing_kms("kms-fail-etcd", Some(&etcd)).await;
    seal_and_open_failures(&server, &faults).await;
}

fn canceled() -> Ctx {
    let ctx = Ctx::background().child();
    ctx.cancel();
    ctx
}

/// Every load of the storage port with a context that is canceled already.
async fn loads_with_a_canceled_context(server: &TestServer) {
    let store = server.iam().store();
    let api = &store.iam_storage_api;
    let ctx = canceled();
    let _ = api.load_policy_docs(&ctx, &mut HashMap::<String, PolicyDoc>::new()).await;
    let _ = api.load_policy_doc(&ctx, "read-data", &mut HashMap::<String, PolicyDoc>::new()).await;
    let _ = api.load_groups(&ctx, &mut HashMap::<String, GroupInfo>::new()).await;
    for user_type in [REG_USER, SVC_USER, STS_USER] {
        let _ = api.load_users(&ctx, user_type, &mut HashMap::<String, UserIdentity>::new()).await;
    }
    for (user_type, is_group) in [(REG_USER, false), (REG_USER, true), (STS_USER, false)] {
        let _ = api.load_mapped_policies(&ctx, user_type, is_group, &MappedPolicyMap::new()).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_canceled_context_stops_the_loads_of_the_object_store_and_of_the_etcd_store() {
    let etcd = MemoryEtcd::new();
    let empty = TestServer::start_over_etcd("canceled-etcd-empty", &etcd).await;
    loads_with_a_canceled_context(&empty).await;

    let full = TestServer::start_over_etcd("canceled-etcd-full", &MemoryEtcd::new()).await;
    populate(&full.iam()).await;
    loads_with_a_canceled_context(&full).await;

    let objects = TestServer::start("canceled-objects").await;
    loads_with_a_canceled_context(&objects).await;
    populate(&objects.iam()).await;
    loads_with_a_canceled_context(&objects).await;
}

/// Changes under a context that is canceled already: the lock that serializes them is not taken. Over an etcd the lock and the
/// cancellation are two futures of one select, so the call is made often enough for the cancellation to win.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_under_a_canceled_context_does_not_wait_for_the_lock_of_its_record() {
    let objects = TestServer::start("canceled-change-objects").await;
    let etcd = TestServer::start_over_etcd("canceled-change-etcd", &MemoryEtcd::new()).await;
    for server in [&objects, &etcd] {
        let iam = server.iam();
        populate(&iam).await;
        for round in 0..40 {
            let ctx = canceled();
            let _ = iam.set_policy(&ctx, &format!("canceled-{round}"), crate::common::policy_of(crate::common::READ_DATA_POLICY)).await;
            let _ = iam.create_user(&ctx, &format!("canceled-user-{round}"), crate::common::user_request("canceled-secret-key")).await;
        }
        iam.load(&crate::common::ctx(), false).await.expect("the store loads again");
    }
}
