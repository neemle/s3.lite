//! IAM changes on a node with peers: what the peers are told, and that a peer that cannot be told does not fail the change.
use crate::cluster::Cluster;
use crate::common::{accepted, ctx};
use s3lite_rpc_proto::cmd::{PEER_REST_GROUP, PEER_REST_USER};
use s3lite_services::admin_types::{ACCOUNT_ENABLED, AddOrUpdateUserReq};
use s3lite_ports::hubs::iam::{GroupAdministration, ServiceAccountAdministration, UserAdministration};
use s3lite_rpc_client::cmd::peer_rest_client::{
    DELETE_SVC_ACT_RPC, DELETE_USER_RPC, LOAD_GROUP_RPC, LOAD_SVC_ACT_RPC, LOAD_USER_RPC,
};
use s3lite_service_core::cmd::{BucketMetadataRegistry, iam};
use s3lite_service_core::cmd::hub_ports::{IamAccountPeerBroadcast, IamPeerBroadcast, PoolDecommissionControl};
use s3lite_types::reloc::iam::NewServiceAccountOpts;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_change_of_a_group_is_announced_to_the_peers_and_a_peer_that_refuses_does_not_fail_it() {
    let cluster = Cluster::start("iam-groups", 2).await;
    cluster.answer(0, &LOAD_GROUP_RPC, "load-group", |_| accepted());
    cluster.answer(1, &LOAD_GROUP_RPC, "load-group", |_| Err("cannot load now".to_string()));
    let iam = cluster.server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "alice", AddOrUpdateUserReq { secret_key: "alice-secret-key".to_string(), policy: String::new(), status: ACCOUNT_ENABLED }).await.unwrap();
    let announced = || cluster.calls_of("load-group").iter().filter(|call| call.peer == 0).count();

    iam.add_users_to_group(&ctx, "devs", names(&["alice"])).await.expect("the second peer's refusal is not the caller's problem");
    assert_eq!(announced(), 1);
    assert!(cluster.calls_of("load-group").iter().all(|call| call.values[PEER_REST_GROUP] == "devs"), "the peers are told which group changed");
    iam.set_group_status(&ctx, "devs", false).await.unwrap();
    assert_eq!(announced(), 2);
    assert_eq!(iam.get_group_description("devs").await.unwrap().status, "disabled");

    let (_, removal) = iam.remove_users_from_group(&ctx, "devs", names(&["alice"])).await;
    removal.expect("alice leaves");
    assert_eq!(announced(), 3);
    assert!(iam.get_group_description("devs").await.unwrap().members.is_empty());
    let (_, deletion) = iam.remove_users_from_group(&ctx, "devs", Vec::new()).await;
    deletion.expect("the empty group is deleted");
    assert_eq!(announced(), 4);
    assert!(iam.get_group_description("devs").await.is_err(), "the group is gone");

    let (_, refused) = iam.remove_users_from_group(&ctx, "no-such-group", names(&["alice"])).await;
    assert!(refused.is_err());
    assert_eq!(announced(), 4, "a change that failed is not announced");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_users_and_service_accounts_that_change_are_announced_to_every_peer() {
    let cluster = Cluster::start("iam-users", 2).await;
    for (rpc, label) in [(&*LOAD_USER_RPC, "load-user"), (&*DELETE_USER_RPC, "delete-user"), (&*LOAD_SVC_ACT_RPC, "load-service-account"), (&*DELETE_SVC_ACT_RPC, "delete-service-account")] {
        cluster.answer_all(rpc, label, |_| accepted());
    }
    let iam = cluster.server.iam();
    let ctx = ctx();

    iam.create_user(&ctx, "alice", AddOrUpdateUserReq { secret_key: "alice-secret-key".to_string(), policy: String::new(), status: ACCOUNT_ENABLED }).await.unwrap();
    iam.new_service_account(&ctx, "alice", Vec::new(), NewServiceAccountOpts { access_key: "svc-of-alice".into(), secret_key: "svc-of-alice-secret".into(), ..Default::default() }).await.unwrap();
    iam.delete_service_account(&ctx, "svc-of-alice", true).await.unwrap();
    iam.delete_user(&ctx, "alice", true).await.unwrap();

    for (label, access_key) in [("load-user", "alice"), ("load-service-account", "svc-of-alice"), ("delete-service-account", "svc-of-alice"), ("delete-user", "alice")] {
        let calls = cluster.calls_of(label);
        assert_eq!(calls.iter().map(|call| call.peer).collect::<Vec<_>>(), vec![0, 1], "{label}: every peer is told once");
        assert!(calls.iter().all(|call| call.values[PEER_REST_USER] == access_key), "{label}: {calls:?}");
    }
}
