//! What every kind of caller gets from the identity calls of the admin API (account information, users, temporary accounts,
//! service accounts, access keys, token revocation): the root user, an administrator with a policy for the admin actions, a user
//! with object rights, a user with no policy, and temporary credentials and service accounts of the root user, of the
//! administrator and of the user, each with and without a session policy. One row of a table is one call, the cells are the
//! statuses the callers get, in the order of [`CALLERS`].
use crate::cmd::tests::identity_world::{READ_POLICY, Who, assume_role, send_as, service_account, start_with_users};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_services::cmd::{PoolDecommissionControl, target};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use super::server::TestServer;
use serde_json::json;

const CALLERS: [&str; 14] = [
    "root",
    "admin1",
    "alice",
    "bob",
    "temp of root",
    "temp of root, session policy",
    "temp of admin1",
    "temp of alice",
    "temp of alice, session policy",
    "service account of root",
    "service account of root, session policy",
    "service account of admin1",
    "service account of alice",
    "service account of alice, session policy",
];

/// The callers and the accounts the calls are about.
struct World {
    callers: Vec<Who>,
    temp_alice: String,
    sa_alice: String,
    sa_root: String,
    sa_bob: String,
}

async fn world(server: &TestServer) -> World {
    let (root, admin, alice, bob) = (Who::root(), Who::user("admin1"), Who::user("alice"), Who::user("bob"));
    let session_policy: serde_json::Value = serde_json::from_str(READ_POLICY).unwrap();
    let narrowed = json!({"policy": session_policy});
    let temp_alice = assume_role(server, &alice, None).await;
    let sa_alice = service_account(server, &alice, json!({})).await;
    let sa_root = service_account(server, &root, json!({})).await;
    let callers = vec![
        root.clone(),
        admin.clone(),
        alice.clone(),
        bob,
        assume_role(server, &root, None).await,
        assume_role(server, &root, Some(READ_POLICY)).await,
        assume_role(server, &admin, None).await,
        temp_alice.clone(),
        assume_role(server, &alice, Some(READ_POLICY)).await,
        sa_root.clone(),
        service_account(server, &root, narrowed.clone()).await,
        service_account(server, &admin, json!({})).await,
        sa_alice.clone(),
        service_account(server, &alice, narrowed).await,
    ];
    let sa_bob = service_account(server, &root, json!({"targetUser": "bob"})).await;
    World { callers, temp_alice: temp_alice.access_key, sa_alice: sa_alice.access_key, sa_root: sa_root.access_key, sa_bob: sa_bob.access_key }
}

/// What a row does to the world before each of its calls.
#[derive(Clone, Copy)]
enum Fresh {
    /// Nothing: the calls change nothing that the other calls depend on.
    No,
    /// The callers and accounts are made again for every call (the call revokes or removes what the callers are).
    World,
    /// A new service account of the user (made by the root user) is the target of every call.
    ServiceAccountOf(&'static str),
}

struct Row {
    name: &'static str,
    method: &'static str,
    path: &'static str,
    body: &'static str,
    fresh: Fresh,
    statuses: [u16; 14],
}

const fn row(name: &'static str, method: &'static str, path: &'static str, body: &'static str, statuses: [u16; 14]) -> Row {
    Row { name, method, path, body, fresh: Fresh::No, statuses }
}

const fn fresh_row(name: &'static str, method: &'static str, path: &'static str, fresh: Fresh, statuses: [u16; 14]) -> Row {
    Row { name, method, path, body: "", fresh, statuses }
}

fn filled(path: &str, world: &World, target: &str) -> String {
    path.replace("{temp}", &world.temp_alice).replace("{sa_alice}", &world.sa_alice).replace("{sa_root}", &world.sa_root).replace("{sa_bob}", &world.sa_bob).replace("{target}", target)
}

/// The statuses the callers get from the row, as the row's expectation is written.
async fn statuses_of(server: &TestServer, shared: &World, row: &Row) -> Vec<u16> {
    let mut statuses = Vec::new();
    for index in 0..CALLERS.len() {
        let made = match row.fresh {
            Fresh::World => Some(world(server).await),
            Fresh::No | Fresh::ServiceAccountOf(_) => None,
        };
        let target = match row.fresh {
            Fresh::ServiceAccountOf(user) => service_account(server, &Who::root(), json!({"targetUser": user})).await.access_key,
            Fresh::No | Fresh::World => String::new(),
        };
        let current = made.as_ref().unwrap_or(shared);
        let path = filled(row.path, current, &target);
        statuses.push(send_as(server, &current.callers[index], row.method, &path, row.body).await.status);
    }
    statuses
}

async fn check(server: &TestServer, rows: &[Row]) {
    let shared = world(server).await;
    let mut wrong = Vec::new();
    for row in rows {
        let actual = statuses_of(server, &shared, row).await;
        if actual != row.statuses {
            wrong.push(format!("{} ({} {}): {:?}", row.name, row.method, row.path, actual));
        }
    }
    assert!(wrong.is_empty(), "callers in the order {CALLERS:?}\n{}", wrong.join("\n"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_account_information_is_answered_to_every_caller() {
    let server = start_with_users("matrix-account").await;
    server.make_bucket("photos").await;
    check(&server, &[
        row("the account", "GET", "/api/v1/account", "", [200; 14]),
        row("the account with the usage of prefixes", "GET", "/api/v1/account?prefix-usage=true", "", [200; 14]),
    ]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn users_groups_and_temporary_accounts_are_read_by_who_may_list_them_or_read_themselves() {
    let server = start_with_users("matrix-read").await;
    check(&server, &[
        row("a user, as itself or as another", "GET", "/api/v1/users/alice", "", [200, 200, 200, 403, 200, 403, 200, 403, 403, 200, 403, 200, 403, 403]),
        row("another user", "GET", "/api/v1/users/bob", "", [200, 200, 403, 403, 200, 403, 200, 403, 403, 200, 403, 200, 403, 403]),
        row("all users", "GET", "/api/v1/users", "", [200, 200, 403, 403, 200, 403, 200, 403, 403, 200, 403, 200, 403, 403]),
        row("a temporary account", "GET", "/api/v1/temporary-accounts/{temp}", "", [200, 200, 403, 403, 200, 403, 200, 403, 403, 200, 403, 200, 403, 403]),
    ]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn service_accounts_and_access_keys_are_listed_and_read_by_their_owner_or_an_administrator() {
    let server = start_with_users("matrix-list").await;
    check(&server, &[
        row("own service accounts", "GET", "/api/v1/service-accounts", "", [200, 200, 200, 200, 200, 403, 200, 200, 403, 200, 403, 200, 200, 403]),
        row("service accounts of bob", "GET", "/api/v1/service-accounts?user=bob", "", [200, 200, 403, 200, 200, 403, 200, 403, 403, 200, 403, 200, 403, 403]),
        row("service accounts of root", "GET", "/api/v1/service-accounts?user=rootaccesskey", "", [200, 200, 403, 403, 200, 403, 200, 403, 403, 200, 403, 200, 403, 403]),
        row("a service account of alice", "GET", "/api/v1/service-accounts/{sa_alice}", "", [200, 200, 200, 403, 200, 403, 200, 200, 403, 200, 403, 200, 200, 403]),
        row("a service account of root", "GET", "/api/v1/service-accounts/{sa_root}", "", [200, 200, 403, 403, 200, 403, 200, 403, 403, 200, 403, 200, 403, 403]),
        row("a service account of bob", "GET", "/api/v1/service-accounts/{sa_bob}", "", [200, 200, 403, 200, 200, 403, 200, 403, 403, 200, 403, 200, 403, 403]),
        row("an access key that is a service account", "GET", "/api/v1/access-keys/{sa_alice}", "", [200, 200, 200, 403, 200, 403, 200, 200, 403, 200, 403, 200, 200, 403]),
        row("an access key that is a temporary account", "GET", "/api/v1/access-keys/{temp}", "", [200, 200, 200, 403, 200, 403, 200, 200, 403, 200, 403, 200, 200, 403]),
        row("an access key of root", "GET", "/api/v1/access-keys/{sa_root}", "", [200, 200, 403, 403, 200, 403, 200, 403, 403, 200, 403, 200, 403, 403]),
        row("an access key of bob", "GET", "/api/v1/access-keys/{sa_bob}", "", [200, 200, 403, 200, 200, 403, 200, 403, 403, 200, 403, 200, 403, 403]),
        row("an access key that is a user", "GET", "/api/v1/access-keys/alice", "", [404, 404, 403, 403, 404, 403, 404, 403, 403, 404, 403, 404, 403, 403]),
        row("own access keys", "GET", "/api/v1/access-keys?listType=all", "", [200, 200, 200, 200, 200, 403, 200, 200, 403, 200, 403, 200, 200, 403]),
        row("access keys of bob", "GET", "/api/v1/access-keys?listType=all&users=bob", "", [200, 200, 403, 200, 200, 403, 200, 403, 403, 200, 403, 200, 403, 403]),
        row("access keys of alice", "GET", "/api/v1/access-keys?listType=all&users=alice", "", [200, 200, 200, 403, 200, 403, 200, 200, 403, 200, 403, 200, 200, 403]),
        row("access keys of all users", "GET", "/api/v1/access-keys?listType=users-only&all=true", "", [200, 200, 403, 403, 200, 403, 200, 403, 403, 200, 403, 200, 403, 403]),
        row("service accounts of all users", "GET", "/api/v1/access-keys?listType=svcacc-only&all=true", "", [200, 200, 403, 403, 200, 403, 200, 403, 403, 200, 403, 200, 403, 403]),
    ]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn service_accounts_and_passwords_are_made_for_oneself_or_by_those_who_may_for_others() {
    let server = start_with_users("matrix-create").await;
    check(&server, &[
        row("a service account for the caller", "PUT", "/api/v1/service-accounts", "{}", [200, 200, 200, 403, 200, 403, 200, 200, 403, 200, 403, 200, 200, 403]),
        row("a service account for bob", "PUT", "/api/v1/service-accounts", r#"{"targetUser":"bob"}"#, [200, 200, 403, 403, 200, 403, 200, 403, 403, 200, 403, 200, 403, 403]),
        row("a service account for root", "PUT", "/api/v1/service-accounts", r#"{"targetUser":"rootaccesskey"}"#, [200, 403, 403, 403, 200, 403, 403, 403, 403, 200, 403, 403, 403, 403]),
        row("a service account for alice", "PUT", "/api/v1/service-accounts", r#"{"targetUser":"alice"}"#, [200, 200, 200, 403, 200, 403, 200, 200, 403, 200, 403, 200, 200, 403]),
        row("a new name of a service account of alice", "POST", "/api/v1/service-accounts/{sa_alice}", r#"{"newName":"x"}"#, [200, 200, 403, 403, 200, 403, 200, 403, 403, 200, 403, 200, 403, 403]),
        row("a new name of a service account of root", "POST", "/api/v1/service-accounts/{sa_root}", r#"{"newName":"x"}"#, [200, 403, 403, 403, 200, 403, 403, 403, 403, 200, 403, 403, 403, 403]),
        row("a new name of a service account of bob", "POST", "/api/v1/service-accounts/{sa_bob}", r#"{"newName":"x"}"#, [200, 200, 403, 403, 200, 403, 200, 403, 403, 200, 403, 200, 403, 403]),
        row("the password of bob", "PUT", "/api/v1/users/bob", r#"{"secretKey":"bob-secret-123","status":"enabled"}"#, [200, 200, 403, 403, 200, 403, 200, 403, 403, 200, 403, 200, 403, 403]),
        row("the password of alice", "PUT", "/api/v1/users/alice", r#"{"secretKey":"alice-secret-123","status":"enabled"}"#, [200, 200, 200, 403, 200, 403, 200, 403, 403, 200, 403, 200, 403, 403]),
        row("a temporary account as a user", "PUT", "/api/v1/users/{temp}", r#"{"secretKey":"bob-secret-123","status":"enabled"}"#, [403; 14]),
        row("a service account as a user", "PUT", "/api/v1/users/{sa_alice}", r#"{"secretKey":"bob-secret-123","status":"enabled"}"#, [403; 14]),
    ]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_account_is_removed_by_its_owner_or_by_who_may_and_the_others_do_not_learn_that_it_exists() {
    let server = start_with_users("matrix-remove").await;
    check(&server, &[
        fresh_row("a service account of alice", "DELETE", "/api/v1/service-accounts/{target}", Fresh::ServiceAccountOf("alice"), [200, 200, 200, 404, 200, 404, 200, 200, 403, 200, 404, 200, 200, 403]),
        fresh_row("a service account of bob", "DELETE", "/api/v1/service-accounts/{target}", Fresh::ServiceAccountOf("bob"), [200, 200, 404, 200, 200, 404, 200, 404, 404, 200, 404, 200, 404, 404]),
        fresh_row("a service account of root", "DELETE", "/api/v1/service-accounts/{target}", Fresh::ServiceAccountOf("rootaccesskey"), [200, 404, 404, 404, 200, 403, 404, 404, 404, 200, 403, 404, 404, 404]),
    ]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn tokens_are_revoked_for_oneself_or_for_a_user_by_who_may() {
    let server = start_with_users("matrix-revoke").await;
    check(&server, &[
        fresh_row("the tokens of the caller", "DELETE", "/api/v1/tokens/builtin", Fresh::World, [400, 400, 400, 400, 400, 403, 400, 400, 403, 400, 403, 400, 400, 403]),
        fresh_row("all tokens of alice", "DELETE", "/api/v1/tokens/builtin?user=alice&fullRevoke=true", Fresh::World, [200, 200, 200, 403, 200, 403, 200, 200, 403, 200, 403, 200, 200, 403]),
        fresh_row("all tokens of root", "DELETE", "/api/v1/tokens/builtin?user=rootaccesskey&fullRevoke=true", Fresh::World, [200, 403, 403, 403, 200, 403, 403, 403, 403, 200, 403, 403, 403, 403]),
    ]).await;
}
