//! Groups of the built-in identity provider: membership, status, listing, removal and deletion.
use crate::common::{ctx, text, user_request};
use crate::server::TestServer;
use s3lite_services::cmd::GroupInfo;

async fn server_with_users(tag: &str, users: &[&str]) -> TestServer {
    let server = TestServer::start(tag).await;
    for user in users {
        server.iam().create_user(&ctx(), user, user_request(&format!("{user}-secret-key"))).await.unwrap();
    }
    server
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn members_join_a_group_and_the_group_is_described_and_listed() {
    let server = server_with_users("groups-join", &["alice", "bob"]).await;
    let iam = server.iam();
    let ctx = ctx();

    assert!(text(iam.add_users_to_group(&ctx, "de,vs", names(&["alice"])).await).contains("reserved characters"));
    assert!(text(iam.add_users_to_group(&ctx, "devs", names(&["nobody"])).await).contains("does not exist"));
    assert!(iam.add_users_to_group(&ctx, "", names(&["alice"])).await.is_err());

    iam.add_users_to_group(&ctx, "devs", names(&["alice"])).await.unwrap();
    iam.add_users_to_group(&ctx, "devs", names(&["bob", "alice"])).await.unwrap();
    let description = iam.get_group_description("devs").await.unwrap();
    assert_eq!(description.name, "devs");
    assert_eq!(description.members, names(&["alice", "bob"]));
    assert_eq!(description.status, "enabled");
    assert!(description.policy.is_empty());
    assert_eq!(iam.get_user_info(&ctx, "bob").await.unwrap().member_of, names(&["devs"]));
    assert_eq!(iam.list_groups(&ctx).await.unwrap(), names(&["devs"]));
    assert!(iam.get_group_description("nobody").await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_group_is_disabled_and_enabled_again() {
    let server = server_with_users("groups-status", &["alice"]).await;
    let iam = server.iam();
    let ctx = ctx();
    iam.add_users_to_group(&ctx, "devs", names(&["alice"])).await.unwrap();

    iam.set_group_status(&ctx, "devs", false).await.unwrap();
    assert_eq!(iam.get_group_description("devs").await.unwrap().status, "disabled");
    iam.set_group_status(&ctx, "devs", true).await.unwrap();
    assert_eq!(iam.get_group_description("devs").await.unwrap().status, "enabled");
    assert!(text(iam.set_group_status(&ctx, "nobody", true).await).contains("does not exist"));
    assert!(iam.set_group_status(&ctx, "", true).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn members_leave_and_an_empty_group_is_deleted() {
    let server = server_with_users("groups-leave", &["alice", "bob"]).await;
    let iam = server.iam();
    let ctx = ctx();
    iam.add_users_to_group(&ctx, "devs", names(&["alice", "bob"])).await.unwrap();

    let (_, outcome) = iam.remove_users_from_group(&ctx, "devs", names(&["nobody"])).await;
    assert!(text(outcome).contains("does not exist"));
    let (_, outcome) = iam.remove_users_from_group(&ctx, "nobody", names(&["alice"])).await;
    assert!(text(outcome).contains("Specified group does not exist"));
    let (_, outcome) = iam.remove_users_from_group(&ctx, "devs", Vec::new()).await;
    assert!(text(outcome).contains("not empty"), "a group with members is not deleted");
    let (_, outcome) = iam.remove_users_from_group(&ctx, "", names(&["alice"])).await;
    assert!(outcome.is_err());

    let (_, outcome) = iam.remove_users_from_group(&ctx, "devs", names(&["alice"])).await;
    outcome.unwrap();
    assert_eq!(iam.get_group_description("devs").await.unwrap().members, names(&["bob"]));
    assert!(iam.get_user_info(&ctx, "alice").await.unwrap().member_of.is_empty());
    let (_, outcome) = iam.remove_users_from_group(&ctx, "devs", names(&["bob"])).await;
    outcome.unwrap();
    let (_, outcome) = iam.remove_users_from_group(&ctx, "devs", Vec::new()).await;
    outcome.unwrap();
    assert!(iam.list_groups(&ctx).await.unwrap().is_empty());
    assert!(iam.get_group_description("devs").await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_a_user_takes_it_out_of_its_groups() {
    let server = server_with_users("groups-delete-user", &["alice", "bob"]).await;
    let iam = server.iam();
    let ctx = ctx();
    iam.add_users_to_group(&ctx, "devs", names(&["alice", "bob"])).await.unwrap();
    iam.delete_user(&ctx, "alice", true).await.unwrap();
    assert_eq!(iam.get_group_description("devs").await.unwrap().members, names(&["bob"]));
    iam.load(&ctx, false).await.unwrap();
    assert_eq!(iam.get_group_description("devs").await.unwrap().members, names(&["bob"]));
    iam.load_group(&ctx, "devs").await.unwrap();
    iam.load_group(&ctx, "gone").await.unwrap();
}

/// Stores a record as a peer would have written it, behind the back of the cache.
async fn store_group_record(server: &TestServer, group: &str, json: &str) {
    let meta = server.app.cells.rt.sys_dirs().meta().to_string();
    server.put_object(&meta, &format!("config/iam/groups/{group}/members.json"), json.as_bytes()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_is_merged_with_the_group_a_peer_stored_meanwhile() {
    let server = server_with_users("groups-merge", &["alice", "bob", "carol"]).await;
    let iam = server.iam();
    let ctx = ctx();
    iam.add_users_to_group(&ctx, "devs", names(&["alice"])).await.unwrap();
    // a peer added bob (and granted carol far in the future) while this server still knows the group with alice only
    store_group_record(&server, "devs", r#"{"version":1,"status":"enabled","members":["alice","bob","carol"],"memberGrants":{"carol":"2099-01-01T00:00:00Z"},"updatedAt":"2026-01-01T00:00:00Z"}"#).await;

    iam.add_users_to_group(&ctx, "devs", names(&["carol"])).await.unwrap();
    let mut stored = GroupInfo::default();
    iam.store().iam_storage_api.load_iam_config(&ctx, &mut stored, "config/iam/groups/devs/members.json").await.unwrap();
    assert_eq!(stored.members, names(&["alice", "bob", "carol"]), "the member the peer added is kept");
    assert_eq!(stored.member_grants["carol"].unix(), 4_070_908_800, "the later grant of the peer is kept");

    store_group_record(&server, "devs", r#"{"members":["alice","bob"],"status":"enabled"}"#).await;
    iam.set_group_status(&ctx, "devs", false).await.unwrap();
    let mut legacy = GroupInfo::default();
    iam.store().iam_storage_api.load_iam_config(&ctx, &mut legacy, "config/iam/groups/devs/members.json").await.unwrap();
    assert_eq!(legacy.status, "disabled");
    assert_eq!(legacy.members, names(&["alice", "bob", "carol"]), "a record without a version is not merged: the cached members are written, not the stored ones");
}
