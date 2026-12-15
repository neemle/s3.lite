use s3lite_iam_store::{IAMObjectStore, INHERITED_POLICY_TYPE, PARENT_CLAIM, admin_types, iam_policy_claim_name_sa, new_iam_object_store, with_iam_expiration_cleanup};
use s3lite_ports::cmd::iam_cache::new_iam_cache;
use s3lite_types::reloc::iam::{
    IAMUserType, LDAP_USERS_SYS_TYPE, REG_USER, STS_USER, SVC_USER, UserIdentity, get_group_info_path,
    get_mapped_policy_path, get_policy_doc_path, get_user_identity_path, new_group_info, new_mapped_policy,
    new_policy_doc, new_user_identity,
};
use crate::object::{audit_policy, local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_etcd::cmd::ConfigError;
use s3lite_iam_store::internal::{auth, logger};
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use s3lite_types::domain::types::IamError;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use serde_json::{Map, json};
use std::io::{self, Write};
use std::time::Duration;

fn service_key(key: &str, parent: &str) -> auth::Credentials {
    let secret = crate::keys::object_service_secret();
    let mut claims = Map::from_iter([
        (PARENT_CLAIM.to_owned(), json!(parent)),
        (iam_policy_claim_name_sa(), json!(INHERITED_POLICY_TYPE)),
    ]);
    let mut credentials = auth::create_new_credentials_with_metadata(key, secret, &mut claims, secret).unwrap();
    credentials.parent_user = parent.to_owned();
    credentials
}

fn session_key(key: &str, parent: &str, expiry_seconds: i64) -> auth::Credentials {
    let secret = crate::keys::object_session_secret();
    let expires_at = Timestamp::now().0.timestamp() + expiry_seconds;
    let mut claims = Map::from_iter([
        (PARENT_CLAIM.to_owned(), json!(parent)),
        ("exp".to_owned(), json!(expires_at)),
    ]);
    let mut credentials = auth::create_new_credentials_with_metadata(key, secret, &mut claims, secret).unwrap();
    credentials.parent_user = parent.to_owned();
    credentials.groups = vec!["cn=auditors,dc=example".to_owned()];
    credentials
}

async fn save_identity(store: &IAMObjectStore, ctx: &Ctx, credentials: auth::Credentials, kind: IAMUserType) {
    let path = get_user_identity_path(&credentials.access_key, kind);
    store.save_iam_config(ctx, &new_user_identity(credentials), &path, Vec::new()).await.unwrap();
}

async fn save_mapping(store: &IAMObjectStore, ctx: &Ctx, name: &str, kind: IAMUserType, group: bool) {
    let path = get_mapped_policy_path(name, kind, group);
    let mapping = new_mapped_policy("audit");
    store.save_iam_config(ctx, &mapping, &path, Vec::new()).await.unwrap();
}

#[tokio::test]
async fn a_full_reload_recovers_local_and_virtual_service_account_parents() {
    let (store, _) = local_objects();
    let ctx = Ctx::background();
    let local = auth::create_credentials("reader", "object-test-local-secret").unwrap();
    save_identity(&store, &ctx, local, REG_USER).await;
    save_identity(&store, &ctx, service_key("local-service", "reader"), SVC_USER).await;
    let directory_parent = "uid=reader,dc=example";
    save_identity(&store, &ctx, service_key("directory-service", directory_parent), SVC_USER).await;
    save_identity(&store, &ctx, service_key("oidc-service", "external-subject"), SVC_USER).await;
    save_mapping(&store, &ctx, "reader", REG_USER, false).await;
    save_mapping(&store, &ctx, directory_parent, STS_USER, false).await;

    let mut cache = new_iam_cache();
    store.load_all_from_obj_store(&ctx, &mut cache, false).await.unwrap();
    assert_eq!(cache.iam_users_map.len(), 4);
    assert_eq!(cache.iam_users_map["local-service"].credentials.parent_user, "reader");
    assert_eq!(cache.iam_users_map["directory-service"].credentials.parent_user, directory_parent);
    assert_eq!(cache.iam_user_policy_map.get("reader").unwrap().policies, "audit");
    assert_eq!(cache.iam_sts_policy_map.get(directory_parent).unwrap().policies, "audit");
    assert!(!cache.iam_sts_policy_map.contains_key("external-subject"));
}


const DIRECTORY_READER: &str = "uid=reader,dc=example";

/// A store of a node with an external directory, over records that a node with local users and sessions left.
async fn directory_store_with_old_records(ctx: &Ctx) -> IAMObjectStore {
    let (mut store, objects) = local_objects();
    store.users_sys_type = LDAP_USERS_SYS_TYPE.to_owned();
    let internal = auth::create_credentials("legacy-reader", "object-test-local-secret").unwrap();
    save_identity(&store, ctx, internal, REG_USER).await;
    save_identity(&store, ctx, session_key("live-token", DIRECTORY_READER, 900), STS_USER).await;
    save_identity(&store, ctx, session_key("expired-token", DIRECTORY_READER, -900), STS_USER).await;
    save_mapping(&store, ctx, "expired-token", STS_USER, false).await;
    save_mapping(&store, ctx, DIRECTORY_READER, STS_USER, false).await;
    let group_path = get_group_info_path("old-local-group");
    let group = new_group_info(vec!["legacy-reader".to_owned()]);
    store.save_iam_config(ctx, &group, &group_path, Vec::new()).await.unwrap();
    objects.insert(&get_user_identity_path("damaged-token", STS_USER), b"{".to_vec(), Timestamp::now());
    let damaged_mapping = get_mapped_policy_path("uid=damaged,dc=example", STS_USER, false);
    objects.insert(&damaged_mapping, b"{".to_vec(), Timestamp::now());
    store
}

#[tokio::test]
async fn an_external_directory_reload_skips_internal_groups_and_cleans_expired_sessions() {
    let ctx = Ctx::background();
    let store = directory_store_with_old_records(&ctx).await;
    let mut cache = new_iam_cache();
    let cleanup = with_iam_expiration_cleanup(&ctx);
    store.load_all_from_obj_store(&cleanup, &mut cache, true).await.unwrap();
    assert!(cache.iam_users_map.is_empty() && cache.iam_groups_map.is_empty());
    assert_eq!(cache.iam_sts_accounts_map.len(), 1);
    assert_eq!(cache.iam_sts_accounts_map["live-token"].credentials.parent_user, DIRECTORY_READER);
    assert_eq!(cache.iam_sts_policy_map.get(DIRECTORY_READER).unwrap().policies, "audit");
    assert!(!cache.iam_sts_policy_map.contains_key("expired-token"));

    let store = object_store_sys(store);
    store.load_iam_cache(&ctx, true).await.unwrap();
    store.load_user_by_access_key(&ctx, "live-token").await.unwrap();
    let user = store.get_user_info(DIRECTORY_READER).await.unwrap();
    assert_eq!(user.policy_name, "audit");
    assert_eq!(user.member_of, ["cn=auditors,dc=example"]);
}

#[tokio::test]
async fn unreadable_group_records_abort_rebuild_without_replacing_the_committed_cache() {
    let (storage, objects) = local_objects();
    let ctx = Ctx::background();
    let store = object_store_sys(storage);
    store.set_policy(&ctx, "audit", audit_policy()).await.unwrap();
    store.add_users_to_group(&ctx, "auditors", Vec::new()).await.unwrap();
    let key = MappedPolicyKey { name: "auditors", user_type: REG_USER, is_group: true };
    store.policy_db_set(&ctx, key, "audit").await.unwrap();
    let paths = [
        (get_group_info_path("auditors"), "unable to load the group"),
        (get_mapped_policy_path(key.name, key.user_type, key.is_group), "policy mapping for the group"),
    ];
    for (path, expected_context) in paths {
        objects.fail_next_read(&path, StorageError::FaultyDisk);
        let error = store.load_iam_cache(&ctx, false).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk));
        assert!(error.to_string().contains(expected_context));
        assert_eq!(store.get_group_description("auditors").await.unwrap().policy, "audit");
    }
}

#[tokio::test]
async fn a_failed_group_notification_leaves_membership_intact_until_it_can_be_read() {
    let (storage, objects) = local_objects();
    let peer_storage = new_iam_object_store(Some(objects.clone()), storage.users_sys_type.clone(), storage.auth);
    let writer = object_store_sys(storage);
    let peer = object_store_sys(peer_storage);
    let ctx = Ctx::background();
    let reader = admin_types::AddOrUpdateUserReq {
        secret_key: "object-test-reader-secret".into(),
        status: admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    };
    writer.add_user(&ctx, "reader", reader).await.unwrap();
    writer.add_users_to_group(&ctx, "auditors", vec!["reader".into()]).await.unwrap();
    peer.load_iam_cache(&ctx, true).await.unwrap();
    writer.remove_users_from_group(&ctx, "auditors", vec!["reader".into()]).await.unwrap();
    let path = get_group_info_path("auditors");
    objects.fail_next_read(&path, StorageError::FaultyDisk);

    let error = peer.group_notification_handler(&ctx, "auditors").await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk));
    assert_eq!(peer.get_user_info("reader").await.unwrap().member_of, ["auditors"]);
    peer.group_notification_handler(&ctx, "auditors").await.unwrap();
    assert!(peer.get_user_info("reader").await.unwrap().member_of.is_empty());
}

#[tokio::test]
async fn expired_session_cleanup_resumes_on_the_next_scan_after_a_storage_error() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let parent = "uid=reader,dc=example";
    let expired = ["expired-first", "expired-second"];
    for key in expired {
        save_identity(&store, &ctx, session_key(key, parent, -900), STS_USER).await;
    }
    save_identity(&store, &ctx, session_key("live-token", parent, 900), STS_USER).await;
    save_mapping(&store, &ctx, expired[0], STS_USER, false).await;
    let mapping = get_mapped_policy_path(expired[0], STS_USER, false);
    objects.fail_next_delete(&mapping, StorageError::FaultyDisk);

    let mut accounts = HashMap::new();
    store.load_users(&ctx, STS_USER, &mut accounts).await.unwrap();
    assert_eq!(accounts.keys().map(String::as_str).collect::<Vec<_>>(), ["live-token"]);
    for key in expired {
        let path = get_user_identity_path(key, STS_USER);
        store.load_iam_config(&ctx, &mut UserIdentity::default(), &path).await.unwrap();
    }

    accounts.clear();
    store.load_users(&ctx, STS_USER, &mut accounts).await.unwrap();
    assert_eq!(accounts.keys().map(String::as_str).collect::<Vec<_>>(), ["live-token"]);
    for key in expired {
        let path = get_user_identity_path(key, STS_USER);
        let error = store.load_iam_config(&ctx, &mut UserIdentity::default(), &path).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &ConfigError::NotFound));
    }
}

#[tokio::test]
async fn expiration_replaces_a_service_account_with_a_tombstone_at_its_original_revision() {
    let (store, _) = local_objects();
    let ctx = Ctx::background();
    let key = "expired-service";
    let mut credentials = service_key(key, "reader");
    credentials.expiration = Timestamp::now() - Duration::from_secs(3_600);
    let identity = new_user_identity(credentials);
    let path = get_user_identity_path(key, SVC_USER);
    store.save_iam_config(&ctx, &identity, &path, Vec::new()).await.unwrap();

    let error = store.load_user(&ctx, key, SVC_USER, &mut HashMap::new()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchUser));
    let mut persisted = UserIdentity::default();
    store.load_iam_config(&ctx, &mut persisted, &path).await.unwrap();
    assert!(persisted.deleted);
    assert!(persisted.credentials.secret_key.is_empty());
    assert_eq!(persisted.updated_at, identity.updated_at);
}

#[tokio::test]
async fn failed_service_account_reads_are_reported_with_their_reload_phase() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let parent = "uid=reader,dc=example";
    save_identity(&store, &ctx, service_key("directory-service", parent), SVC_USER).await;
    save_mapping(&store, &ctx, parent, STS_USER, false).await;
    let paths = [
        (get_user_identity_path("directory-service", SVC_USER), "unable to load the service account"),
        (get_mapped_policy_path(parent, STS_USER, false), "policy mapping for the STS user"),
    ];
    for (path, expected_context) in paths {
        objects.fail_next_read(&path, StorageError::FaultyDisk);
        let error = store.load_all_from_obj_store(&ctx, &mut new_iam_cache(), false).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk));
        assert!(error.to_string().contains(expected_context));
    }
}

#[derive(Clone, Default)]
struct LogOutput(Arc<Mutex<Vec<u8>>>);

impl Write for LogOutput {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

async fn save_logged_cache_fixture(store: &IAMObjectStore, ctx: &Ctx) {
    let reader = auth::create_credentials("reader", "object-test-local-secret").unwrap();
    save_identity(store, ctx, reader, REG_USER).await;
    let external = "uid=external,dc=example";
    save_identity(store, ctx, service_key("external-service", external), SVC_USER).await;
    save_identity(store, ctx, session_key("live-token", external, 900), STS_USER).await;
    save_mapping(store, ctx, "reader", REG_USER, false).await;
    save_mapping(store, ctx, "auditors", REG_USER, true).await;
    save_mapping(store, ctx, external, STS_USER, false).await;
    let group = new_group_info(vec!["reader".to_owned()]);
    let group_path = get_group_info_path("auditors");
    store.save_iam_config(ctx, &group, &group_path, Vec::new()).await.unwrap();
    let doc = new_policy_doc(audit_policy());
    store.save_iam_config(ctx, &doc, &get_policy_doc_path("audit"), Vec::new()).await.unwrap();
}

#[tokio::test]
async fn the_configured_slow_reload_diagnostic_reports_the_object_cache_phases() {
    let (mut store, _) = local_objects();
    store.slow_load_after = Duration::ZERO;
    let ctx = Ctx::background();
    save_logged_cache_fixture(&store, &ctx).await;
    let captured = LogOutput::default();
    let original = std::mem::replace(&mut *logger::OUTPUT.lock(), Box::new(captured.clone()));
    let _restore = scopeguard::guard(original, |writer| *logger::OUTPUT.lock() = writer);

    let mut cache = new_iam_cache();
    store.load_all_from_obj_store(&ctx, &mut cache, true).await.unwrap();
    assert_eq!(cache.iam_groups_map["auditors"].members, ["reader"]);
    assert_eq!(cache.iam_policy_docs_map["audit"].policy, audit_policy());
    assert_eq!(cache.iam_sts_accounts_map.len(), 1);
    let bytes = captured.0.lock().unwrap();
    let log = String::from_utf8_lossy(&bytes);
    for phase in [
        "listAllIAMConfigItems took", "Policy docs load took", "Reg. users load took", "Groups load took",
        "User policy mappings load took", "Group policy mappings load took",
        "Service accounts load took", "STS policy mappings load took", "IAM expired STS purge took",
    ] {
        assert!(log.contains(phase), "{phase} missing from the diagnostic");
    }
}
