//! IAM over drives that fail at the n-th call of an operation: every change of the identity store is met by a failure at each
//! of its first calls of each drive operation, one operation at a time. The change must then fail (never panic), and a
//! failure that comes after the last call of the change must leave it done.
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::{ACCOUNT_DISABLED, ACCOUNT_ENABLED, AddOrUpdateUserReq, PolicyAssociationReq};
use s3lite_services::internal::auth;
use s3lite_services::pkg::policy;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_testkit::services_server::{ROOT_SECRET_KEY, TestServer};
use s3lite_time::Timestamp;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

type Step<'a> = Pin<Box<dyn Future<Output = bool> + Send + 'a>>;

const OPS: [Op; 8] = [Op::CreateFile, Op::RenameData, Op::WriteMetadata, Op::ReadXl, Op::ReadVersion, Op::DeleteVersion, Op::RenameFile, Op::UpdateMetadata];
const DRIVES: usize = 4;
const DEPTH: usize = 8;

/// A change of the identity store: `prepare` builds what it needs under the name, `act` is the change that meets the faults
/// and tells whether it succeeded.
struct Change {
    prepare: for<'a> fn(&'a TestServer, &'a str) -> Step<'a>,
    act: for<'a> fn(&'a TestServer, &'a str) -> Step<'a>,
}

fn iam(server: &TestServer) -> Arc<IAMSys> {
    iam_system(&server.app.iam)
}

fn user_request() -> AddOrUpdateUserReq {
    AddOrUpdateUserReq { secret_key: "a-secret-key-1234".to_string(), policy: String::new(), status: ACCOUNT_ENABLED }
}

fn user_key(name: &str) -> MappedPolicyKey<'_> {
    MappedPolicyKey { name, user_type: REG_USER, is_group: false }
}

fn temporary_of(parent: &str) -> auth::Credentials {
    let mut claims = serde_json::Map::new();
    claims.insert("exp".to_string(), serde_json::json!((Timestamp::now() + Duration::from_secs(3600)).unix()));
    claims.insert("parent".to_string(), serde_json::json!(parent));
    let mut credentials = auth::get_new_credentials_with_metadata(&mut claims, ROOT_SECRET_KEY).unwrap();
    credentials.parent_user = parent.to_string();
    credentials
}

fn nothing<'a>(_: &'a TestServer, _: &'a str) -> Step<'a> {
    Box::pin(async { true })
}

fn a_user<'a>(server: &'a TestServer, name: &'a str) -> Step<'a> {
    Box::pin(async move { iam(server).create_user(&Ctx::background(), name, user_request()).await.is_ok() })
}

/// A user with a policy mapping, a group, a service account and a temporary credential.
fn a_user_with_dependents<'a>(server: &'a TestServer, name: &'a str) -> Step<'a> {
    Box::pin(async move {
        let (iam, ctx) = (iam(server), Ctx::background());
        let group = format!("g-{name}");
        iam.create_user(&ctx, name, user_request()).await.unwrap();
        iam.policy_db_set(&ctx, user_key(name), "readonly").await.unwrap();
        iam.add_users_to_group(&ctx, &group, vec![name.to_string()]).await.unwrap();
        iam.new_service_account(&ctx, name, Vec::new(), NewServiceAccountOpts { access_key: format!("sa-{name}"), secret_key: format!("sa-{name}-secret-key"), ..Default::default() }).await.unwrap();
        let temporary = temporary_of(name);
        iam.set_temp_user(&ctx, &temporary.access_key, temporary.clone(), "").await.unwrap();
        true
    })
}

fn a_group<'a>(server: &'a TestServer, name: &'a str) -> Step<'a> {
    Box::pin(async move {
        let (iam, ctx) = (iam(server), Ctx::background());
        iam.create_user(&ctx, name, user_request()).await.unwrap();
        iam.add_users_to_group(&ctx, &format!("g-{name}"), vec![name.to_string()]).await.unwrap();
        true
    })
}

fn a_service_account<'a>(server: &'a TestServer, name: &'a str) -> Step<'a> {
    Box::pin(async move {
        let (iam, ctx) = (iam(server), Ctx::background());
        iam.create_user(&ctx, name, user_request()).await.unwrap();
        iam.new_service_account(&ctx, name, Vec::new(), NewServiceAccountOpts { access_key: format!("sa-{name}"), secret_key: format!("sa-{name}-secret-key"), ..Default::default() }).await.unwrap();
        true
    })
}

/// Runs the change at every first call of every drive operation; returns how many runs failed and how many succeeded.
async fn sweep(tag: &str, change: Change) -> (usize, usize) {
    let (server, faults) = TestServer::start_faulty(tag).await;
    let (mut failed, mut done, mut index) = (0, 0, 0);
    for op in OPS {
        for skip in 0..DEPTH {
            index += 1;
            let name = format!("user{index}");
            assert!((change.prepare)(&server, &name).await, "the state of {name} is built");
            faults.clear();
            for drive in 0..DRIVES {
                faults.inject(Rule::failing(op, drive).after(skip).times(1));
            }
            if (change.act)(&server, &name).await {
                done += 1;
            } else {
                failed += 1;
            }
            faults.clear();
        }
    }
    (failed, done)
}

fn met_by_failures(counts: (usize, usize)) {
    assert!(counts.0 > 0, "a drive that fails makes the change fail: {counts:?}");
    assert!(counts.1 > 0, "a failure after the last call of the change leaves it done: {counts:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_user_is_created_changed_and_deleted_while_drives_fail() {
    met_by_failures(sweep("iamf-create-user", Change { prepare: nothing, act: |server, name| Box::pin(async move { iam(server).create_user(&Ctx::background(), name, user_request()).await.is_ok() }) }).await);
    met_by_failures(sweep("iamf-user-status", Change { prepare: a_user, act: |server, name| Box::pin(async move { iam(server).set_user_status(&Ctx::background(), name, ACCOUNT_DISABLED).await.is_ok() }) }).await);
    met_by_failures(sweep("iamf-delete-user", Change { prepare: a_user_with_dependents, act: |server, name| Box::pin(async move { iam(server).delete_user(&Ctx::background(), name, false).await.is_ok() }) }).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_group_and_a_policy_are_changed_while_drives_fail() {
    met_by_failures(sweep("iamf-group-add", Change { prepare: a_user, act: |server, name| Box::pin(async move { iam(server).add_users_to_group(&Ctx::background(), &format!("g-{name}"), vec![name.to_string()]).await.is_ok() }) }).await);
    met_by_failures(sweep("iamf-group-remove", Change { prepare: a_group, act: |server, name| Box::pin(async move { iam(server).remove_users_from_group(&Ctx::background(), &format!("g-{name}"), vec![name.to_string()]).await.1.is_ok() }) }).await);
    met_by_failures(sweep("iamf-group-status", Change { prepare: a_group, act: |server, name| Box::pin(async move { iam(server).set_group_status(&Ctx::background(), &format!("g-{name}"), false).await.is_ok() }) }).await);
    met_by_failures(sweep("iamf-policy-set", Change { prepare: nothing, act: |server, name| Box::pin(async move {
        let document = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::data/*"]}]}"#;
        iam(server).set_policy(&Ctx::background(), name, policy::parse_config(document.as_bytes()).unwrap()).await.is_ok()
    }) }).await);
    met_by_failures(sweep("iamf-mapping", Change { prepare: a_user, act: |server, name| Box::pin(async move {
        let request = PolicyAssociationReq { user: name.to_string(), policies: vec!["readonly".to_string()], ..Default::default() };
        iam(server).policy_db_update_builtin(&Ctx::background(), true, request).await.is_ok()
    }) }).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn service_accounts_and_temporary_credentials_are_changed_while_drives_fail() {
    met_by_failures(sweep("iamf-svc-new", Change { prepare: a_user, act: |server, name| Box::pin(async move {
        iam(server).new_service_account(&Ctx::background(), name, Vec::new(), NewServiceAccountOpts { access_key: format!("sa-{name}"), secret_key: format!("sa-{name}-secret-key"), ..Default::default() }).await.is_ok()
    }) }).await);
    met_by_failures(sweep("iamf-svc-update", Change { prepare: a_service_account, act: |server, name| Box::pin(async move {
        let options = UpdateServiceAccountOpts { description: "edited".to_string(), ..Default::default() };
        iam(server).update_service_account(&Ctx::background(), &format!("sa-{name}"), options).await.is_ok()
    }) }).await);
    met_by_failures(sweep("iamf-svc-delete", Change { prepare: a_service_account, act: |server, name| Box::pin(async move { iam(server).delete_service_account(&Ctx::background(), &format!("sa-{name}"), false).await.is_ok() }) }).await);
    met_by_failures(sweep("iamf-temp-set", Change { prepare: a_user, act: |server, name| Box::pin(async move {
        let temporary = temporary_of(name);
        iam(server).set_temp_user(&Ctx::background(), &temporary.access_key, temporary.clone(), "").await.is_ok()
    }) }).await);
    met_by_failures(sweep("iamf-temp-revoke", Change { prepare: a_user_with_dependents, act: |server, name| Box::pin(async move { iam(server).revoke_tokens(&Ctx::background(), name, "").await.is_ok() }) }).await);
}

/// The drive operations the reads of the identity store make, and how many of their first calls are failed in turn.
const READ_OPS: [(Op, usize); 7] = [(Op::WalkDir, 20), (Op::ListDir, 40), (Op::DiskInfo, 20), (Op::ReadXl, 120), (Op::ReadVersion, 120), (Op::ReadAll, 80), (Op::ReadFile, 60)];

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_reads_of_the_identity_store_meet_drives_that_fail_at_each_of_their_first_calls() {
    let (server, faults) = TestServer::start_faulty("iamf-reads").await;
    let iam = iam(&server);
    let temporary = crate::scenarios::populate(&iam).await;
    for (op, depth) in READ_OPS {
        for skip in 0..depth {
            faults.clear();
            for drive in 0..DRIVES {
                faults.inject(Rule::failing(op, drive).after(skip).times(1));
            }
            crate::scenarios::reads(&iam, &temporary).await;
        }
    }
    faults.clear();
    iam.load(&Ctx::background(), false).await.expect("the store loads again");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_reads_of_a_directory_node_meet_drives_that_fail_at_each_of_their_first_calls() {
    use s3lite_testkit::ldap_server::fake::Server as LdapServer;
    use s3lite_testkit::ldap_server::standard_directory;
    let directory = LdapServer::dir(standard_directory::standard());
    let (server, faults) = TestServer::start_faulty_with_config("iamf-directory", &[crate::scenarios::directory_config_line(&directory.addr())]).await;
    let iam = iam(&server);
    let temporaries = crate::scenarios::populate_directory(&iam).await;
    for (op, depth) in READ_OPS {
        for skip in 0..depth {
            faults.clear();
            for drive in 0..DRIVES {
                faults.inject(Rule::failing(op, drive).after(skip).times(1));
            }
            crate::scenarios::directory_reads(&iam, &temporaries).await;
        }
    }
    faults.clear();
    iam.load(&Ctx::background(), false).await.expect("the store loads again");
}
