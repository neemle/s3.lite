//! The contract of the two IAM stores (over the object layer and over an etcd): what they load, what they refuse and how
//! they treat records that are tombstones. Both run the same scenario.
use crate::common::{READ_DATA_POLICY, WRITE_DATA_POLICY, ctx, policy_of, text, user_request};
use crate::memory_etcd::MemoryEtcd;
use crate::server::TestServer;
use s3lite_config::internal::config::drive;
use s3lite_iam::{IAMSys, IamStoreSlots};
use s3lite_ports::cmd::iam_cache::IamMappingLoader;
use s3lite_ports::hubs::iam::{
    GroupAdministration, IamGroupReload, IamSecretKeys, PolicyAdministration, PolicyAssignment,
    PolicyEntityQueries, ServiceAccountAdministration, UserAdministration,
};
use s3lite_ports::ports::iam::{IAMStorageAPI, MappedPolicyKey};
use s3lite_service_core::cmd::{etcd, groups, iam, policies};
use s3lite_service_core::cmd::hub_ports::{IamAccountPeerBroadcast, IamPeerBroadcast};
use s3lite_types::reloc::iam::{
    GroupInfo, NewServiceAccountOpts, PolicyDoc, REG_USER, SRV_USERS_SYS_TYPE, STS_USER, SVC_USER,
    UserIdentity,
};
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
use s3lite_types::reloc::iam::MappedPolicyMap;
use std::collections::HashMap;
use std::sync::Arc;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

fn sorted(map_keys: impl Iterator<Item = String>) -> Vec<String> {
    let mut keys: Vec<String> = map_keys.collect();
    keys.sort();
    keys
}

/// Stores a policy that stays, one that is deleted again, a user that stays and one that is deleted again.
async fn populate_policies_and_users(iam: &Arc<IAMSys>) {
    let ctx = ctx();
    iam.set_policy(&ctx, "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    iam.set_policy(&ctx, "write-data", policy_of(WRITE_DATA_POLICY)).await.unwrap();
    iam.delete_policy(&ctx, "write-data", true).await.unwrap();
    for user in ["alice", "bob"] {
        iam.create_user(&ctx, user, user_request(&format!("{user}-secret-key"))).await.unwrap();
    }
    iam.delete_user(&ctx, "bob", true).await.unwrap();
}

/// Stores a group that stays and one whose last member leaves, and the mappings of a user, a group and a federated user.
async fn populate_groups_and_mappings(iam: &Arc<IAMSys>) {
    let ctx = ctx();
    iam.add_users_to_group(&ctx, "devs", names(&["alice"])).await.unwrap();
    iam.add_users_to_group(&ctx, "gone", names(&["alice"])).await.unwrap();
    iam.remove_users_from_group(&ctx, "gone", names(&["alice"])).await.1.unwrap();
    iam.remove_users_from_group(&ctx, "gone", Vec::new()).await.1.unwrap();
    iam.policy_db_set(&ctx, MappedPolicyKey { name: "alice", user_type: REG_USER, is_group: false }, "read-data").await.unwrap();
    iam.policy_db_set(&ctx, MappedPolicyKey { name: "devs", user_type: REG_USER, is_group: true }, "read-data").await.unwrap();
    iam.policy_db_set(&ctx, MappedPolicyKey { name: "cn=virtual", user_type: STS_USER, is_group: false }, "read-data").await.unwrap();
}

async fn populate(server: &TestServer) -> Arc<dyn IAMStorageAPI> {
    let iam = server.iam();
    populate_policies_and_users(&iam).await;
    populate_groups_and_mappings(&iam).await;
    let ctx = ctx();
    iam.new_service_account(&ctx, "alice", Vec::new(), NewServiceAccountOpts { access_key: "svcacct1".into(), secret_key: "svcacct1-secret".into(), ..Default::default() }).await.unwrap();
    iam.store().iam_storage_api.clone()
}

/// The contract of the store for the users: the tombstone of a deleted user and a name that never existed are absent.
async fn check_the_user_records(store: &Arc<dyn IAMStorageAPI>) {
    let ctx = ctx();
    let mut users: HashMap<String, UserIdentity> = HashMap::new();
    store.load_users(&ctx, REG_USER, &mut users).await.unwrap();
    assert_eq!(sorted(users.keys().cloned()), names(&["alice"]), "bob was deleted");
    let mut one: HashMap<String, UserIdentity> = HashMap::new();
    store.load_user(&ctx, "alice", REG_USER, &mut one).await.unwrap();
    assert_eq!(one["alice"].credentials.secret_key, "alice-secret-key");
    for missing in ["bob", "nobody"] {
        assert!(text(store.load_user(&ctx, missing, REG_USER, &mut one).await).contains("user does not exist"), "{missing}");
        assert!(text(store.load_secret_key(&ctx, missing, REG_USER).await).contains("user does not exist"), "{missing}");
    }
}

/// The contract of the store for the secret keys and the kinds of accounts.
async fn check_the_secret_keys_and_kinds_of_accounts(store: &Arc<dyn IAMStorageAPI>) {
    let ctx = ctx();
    assert_eq!(store.load_secret_key(&ctx, "alice", REG_USER).await.unwrap(), "alice-secret-key");
    let mut service_accounts: HashMap<String, UserIdentity> = HashMap::new();
    store.load_users(&ctx, SVC_USER, &mut service_accounts).await.unwrap();
    assert_eq!(sorted(service_accounts.keys().cloned()), names(&["svcacct1"]));
    let mut temporary: HashMap<String, UserIdentity> = HashMap::new();
    store.load_users(&ctx, STS_USER, &mut temporary).await.unwrap();
    assert!(temporary.is_empty());
}

/// The contract of the store for the groups.
async fn check_the_group_records(store: &Arc<dyn IAMStorageAPI>) {
    let ctx = ctx();
    // groups: a group whose last member left and that was deleted is absent
    let mut groups: HashMap<String, GroupInfo> = HashMap::new();
    store.load_groups(&ctx, &mut groups).await.unwrap();
    assert_eq!(sorted(groups.keys().cloned()), names(&["devs"]));
    store.load_group(&ctx, "devs", &mut groups).await.unwrap();
    for missing in ["gone", "nobody"] {
        assert!(text(store.load_group(&ctx, missing, &mut groups).await).contains("group does not exist"), "{missing}");
    }
}

/// The contract of the store for the policies.
async fn check_the_policy_records(store: &Arc<dyn IAMStorageAPI>) {
    let ctx = ctx();
    // policies
    let mut policies: HashMap<String, PolicyDoc> = HashMap::new();
    store.load_policy_docs(&ctx, &mut policies).await.unwrap();
    assert!(policies.contains_key("read-data") && !policies.contains_key("write-data"), "the deleted policy is absent: {:?}", policies.keys().collect::<Vec<_>>());
    store.load_policy_doc(&ctx, "read-data", &mut policies).await.unwrap();
    store.load_policy_doc_with_retry(&ctx, "read-data", &mut policies, 3).await.unwrap();
    for missing in ["write-data", "nobody"] {
        assert!(text(store.load_policy_doc(&ctx, missing, &mut policies).await).contains("canned policy does not exist"), "{missing}");
        assert!(text(store.load_policy_doc_with_retry(&ctx, missing, &mut policies, 3).await).contains("canned policy does not exist"), "{missing}");
    }
}

/// The contract of the store for the mappings.
async fn check_the_mappings(store: &Arc<dyn IAMStorageAPI>) {
    let ctx = ctx();
    // mappings
    let users_map = MappedPolicyMap::new();
    store.load_mapped_policies(&ctx, REG_USER, false, &users_map).await.unwrap();
    assert_eq!(sorted(users_map.iter().map(|entry| entry.key().clone())), names(&["alice"]));
    let groups_map = MappedPolicyMap::new();
    store.load_mapped_policies(&ctx, REG_USER, true, &groups_map).await.unwrap();
    assert_eq!(sorted(groups_map.iter().map(|entry| entry.key().clone())), names(&["devs"]));
    let sts_map = MappedPolicyMap::new();
    store.load_mapped_policies(&ctx, STS_USER, false, &sts_map).await.unwrap();
    assert_eq!(sorted(sts_map.iter().map(|entry| entry.key().clone())), names(&["cn=virtual"]));
}

/// The contract of the store for the lookup of one mapping, with and without the retries.
async fn check_the_mapping_lookups(store: &Arc<dyn IAMStorageAPI>) {
    let ctx = ctx();
    let users_map = MappedPolicyMap::new();
    store.load_mapped_policies(&ctx, REG_USER, false, &users_map).await.unwrap();
    let key = |name| MappedPolicyKey { name, user_type: REG_USER, is_group: false };
    store.load_mapped_policy(&ctx, key("alice"), &users_map).await.unwrap();
    store.load_mapped_policy_with_retry(&ctx, key("alice"), &users_map, 3).await.unwrap();
    assert!(text(store.load_mapped_policy(&ctx, key("nobody"), &users_map).await).contains("canned policy does not exist"));
    assert!(text(store.load_mapped_policy_with_retry(&ctx, key("nobody"), &users_map, 3).await).contains("canned policy does not exist"));
}

/// The contract of the store for the raw records.
async fn check_the_raw_records(store: &Arc<dyn IAMStorageAPI>) {
    let ctx = ctx();
    // raw records
    let path = "config/iam/custom-record.json";
    let record = serde_json::json!({"hello": "world"});
    store.save_iam_config(&ctx, &record, path, Vec::new()).await.unwrap();
    let mut read = serde_json::Value::Null;
    store.load_iam_config(&ctx, &mut read, path).await.unwrap();
    assert_eq!(read, record);
    let mut wrong_kind = 5_u8;
    assert!(store.load_iam_config(&ctx, &mut wrong_kind, path).await.is_err(), "a record type the store does not know");
    assert!(store.save_iam_config(&ctx, &5_u8, path, Vec::new()).await.is_err());
}

/// The contract of the store for the deletion of a raw record.
async fn check_the_raw_record_deletion(store: &Arc<dyn IAMStorageAPI>) {
    let ctx = ctx();
    let path = "config/iam/custom-record.json";
    store.save_iam_config(&ctx, &serde_json::json!({"hello": "world"}), path, Vec::new()).await.unwrap();
    store.delete_iam_config(&ctx, path).await.unwrap();
    let mut read = serde_json::Value::Null;
    assert!(store.load_iam_config(&ctx, &mut read, path).await.is_err(), "deleted");
}

async fn check_the_contract(store: Arc<dyn IAMStorageAPI>) {
    check_the_user_records(&store).await;
    check_the_secret_keys_and_kinds_of_accounts(&store).await;
    check_the_group_records(&store).await;
    check_the_policy_records(&store).await;
    check_the_mappings(&store).await;
    check_the_mapping_lookups(&store).await;
    check_the_raw_records(&store).await;
    check_the_raw_record_deletion(&store).await;
    assert_eq!(store.get_users_sys_type(), SRV_USERS_SYS_TYPE);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_object_store_loads_what_the_iam_system_stored() {
    let server = TestServer::start("storage-object").await;
    let store = populate(&server).await;
    check_the_contract(store).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_etcd_store_loads_what_the_iam_system_stored() {
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_over_etcd("storage-etcd", &etcd).await;
    let store = populate(&server).await;
    check_the_contract(store).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_read_that_fails_is_retried_a_given_number_of_times_and_then_reported() {
    let server = TestServer::start("storage-retry").await;
    let store = populate(&server).await;
    let ctx = ctx();
    // the record of one policy and one mapping is damaged on three of the four drives: no quorum can read it
    for drive in 0..3 {
        for path in ["policies/read-data/policy.json", "policydb/users/alice.json"] {
            let record = server.meta_path(drive, &format!("config/iam/{path}"));
            std::fs::write(record.join("xl.meta"), b"damaged").unwrap();
        }
    }
    let mut policies: HashMap<String, PolicyDoc> = HashMap::new();
    let outcome = store.load_policy_doc_with_retry(&ctx, "read-data", &mut policies, 2).await;
    assert!(outcome.is_err() && !text(outcome).contains("canned policy does not exist"), "a read failure is no absence");
    let outcome = store.load_policy_doc_with_retry(&ctx, "read-data", &mut policies, 1).await;
    assert!(outcome.is_err(), "the last try ends the retries at once");
    let mapping = MappedPolicyMap::new();
    let key = MappedPolicyKey { name: "alice", user_type: REG_USER, is_group: false };
    assert!(store.load_mapped_policy_with_retry(&ctx, key, &mapping, 2).await.is_err());
}
