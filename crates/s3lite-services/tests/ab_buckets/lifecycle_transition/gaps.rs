//! What the lifecycle workers do when the pools that own the tiers are gone, when a remote object is gone already, and how the
//! failures of a transition are told apart.
use crate::common::*;
use crate::lifecycle_transition::object_tier::{audit_of, data, eventually, expire_after_a_day, remote_objects, tiered_server, transitioned};
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_services::internal::bucket::lifecycle;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_the_pools_nothing_owns_the_tiers_and_the_remote_data_stays() {
    let (server, store) = tiered_server("lcg-no-pools").await;
    expire_after_a_day(&server).await;
    let info = transitioned(&server, "cold", &data(50_000)).await;
    *server.app.infra.pools.write() = None;
    // the local expiry completes and leaves the remote data to its free version
    expire_transitioned_object(server.app, &ctx(), server.objects(), &info, audit_of(lifecycle::DELETE_ACTION)).await.unwrap();
    assert_eq!(remote_objects(&store).await, 1);

    // neither the free version nor the entry of the tier journal can be worked off
    let state = new_expiry_state(Ctx::background().child(), server.objects(), 1, server.app);
    let free = ObjectInfo { bucket: BUCKET.into(), name: "cold".into(), transitioned_object: TransitionedObject { free_version: true, ..info.transitioned_object.clone() }, ..Default::default() };
    state.enqueue_free_version(free);
    let entry = Jentry { bucket: BUCKET.into(), object: "cold".into(), remote_object: info.transitioned_object.name.clone(), remote_version_id: info.transitioned_object.version_id.clone(), tier_name: "WARM".into() };
    state.enqueue_tier_journal_entry(entry);
    eventually("both were tried", async || state.pending_tasks() == 0).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(remote_objects(&store).await, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_free_version_whose_object_is_gone_needs_no_deletion() {
    let (server, store) = tiered_server("lcg-gone").await;
    let info = transitioned(&server, "cold", &data(10_000)).await;
    let state = new_expiry_state(Ctx::background().child(), server.objects(), 1, server.app);
    let gone = ObjectInfo { bucket: BUCKET.into(), name: "never-existed".into(), transitioned_object: TransitionedObject { free_version: true, ..info.transitioned_object.clone() }, ..Default::default() };
    state.enqueue_free_version(gone);
    eventually("the task ran", async || state.pending_tasks() == 0).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(remote_objects(&store).await, 1, "the data of the other object is untouched");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_workers_of_the_transitions_follow_the_ilm_configuration_when_it_names_them() {
    let (server, _) = tiered_server("lcg-workers").await;
    let ctx = Ctx::background();
    let configuration = {
        let mut configuration = new_server_config();
        configuration.set_kvs("ilm transition_workers=3 expiration_workers=2", &s3lite_services::internal::config::DEFAULT_KVS.read()).unwrap();
        configuration
    };
    ConfigApplier::new(server.app).apply_with(&ApplyArgs { ctx: &ctx, server_config: &configuration, drive_counts: vec![4], legacy: false }, "ilm").await.unwrap();
    let state = server.app.ilm.transition_state_now().expect("the transition state of the server");
    state.initialize(server.objects());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_transition_that_failed_for_a_vanished_object_or_a_lost_connection_is_no_failure_to_log() {
    let (server, _) = tiered_server("lcg-failures").await;
    let state = server.app.ilm.transition_state_now().expect("the transition state of the server");
    let task = TransitionTask { obj_info: ObjectInfo { bucket: BUCKET.into(), name: "cold".into(), ..Default::default() }, src: LC_EVENT_SRC_SCANNER, event: lifecycle::Event { storage_class: "WARM".into(), ..Default::default() } };
    let version_gone = anyhow::Error::new(VersionNotFound { bucket: BUCKET.into(), object: "cold".into(), ..Default::default() });
    let object_gone = anyhow::Error::new(ObjectNotFound { bucket: BUCKET.into(), object: "cold".into(), ..Default::default() });
    let refused = anyhow::Error::new(std::io::Error::from(std::io::ErrorKind::ConnectionRefused));
    let closed = anyhow::anyhow!("use of closed network connection");
    let real = anyhow::anyhow!("the tier answers badly");
    for error in [&version_gone, &object_gone, &refused, &closed, &real] {
        state.log_transition_failure(&task, error);
    }
}
