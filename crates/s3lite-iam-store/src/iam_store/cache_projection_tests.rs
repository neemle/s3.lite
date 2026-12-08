use super::deletion_cleanup::DeletionCleanup;
use super::iam_format_policy_cache::{policy_docs_matching_bucket, sorted_names};
use super::identity_table::IdentityTable;
use super::policy_members::PolicyMembers;
use super::without_absent::{reject_unless_absent, validate_svc_expiration_in_utc};
use super::{GroupInfo, IAMStoreSys, IamCache, MappedPolicy, PolicyDoc, UserIdentity, new_iam_cache};
use crate::s3_client::pkg::set::{StringSet, create_string_set};
use crate::{
    AppState, AuthCtx, ConfigError, IAMObjectStore, IamError, IamRevisionError, IamRevisionIndex, MappedPolicyKey,
    REG_USER, RequestError, SRV_USERS_SYS_TYPE, STATUS_DISABLED, STS_USER, SVC_USER, batch_policies_named,
    iam_replication_time, with_iam_replication_time,
};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

fn names(values: &[&str]) -> StringSet {
    create_string_set(values.iter().copied())
}

fn record_at(seconds: i64) -> Timestamp {
    Timestamp::from_secs_nanos(seconds, 0)
}

fn mapping(policies: &str) -> MappedPolicy {
    MappedPolicy {
        version: 1,
        policies: policies.to_owned(),
        updated_at: record_at(100),
        ..Default::default()
    }
}

fn policy_for(bucket: &str) -> PolicyDoc {
    let policy = serde_json::from_value(serde_json::json!({
        "Version": "2012-10-17",
        "Statement": [{"Effect": "Allow", "Action": ["s3:ListBucket"], "Resource": [format!("arn:aws:s3:::{bucket}")]}]
    }))
    .unwrap();
    PolicyDoc {
        version: 1,
        create_date: record_at(50),
        update_date: record_at(100),
        policy,
        ..Default::default()
    }
}

fn local_store(cache: IamCache) -> Arc<IAMStoreSys> {
    let app = Box::leak(Box::new(AppState::new()));
    let auth = AuthCtx::of(app);
    let storage = IAMObjectStore {
        iam_cache: Arc::new(parking_lot::RwLock::new(cache)),
        index: Arc::new(IamRevisionIndex::default()),
        users_sys_type: SRV_USERS_SYS_TYPE.get().to_owned(),
        obj_api: None,
        slow_load_after: Duration::ZERO,
        auth,
    };
    Arc::new(IAMStoreSys {
        iam_storage_api: Arc::new(storage),
        write_mu: Arc::new(tokio::sync::Mutex::new(())),
        group: None,
        policy: None,
        auth,
    })
}

#[test]
fn stale_or_equal_refresh_keeps_the_committed_cache_and_mapping_owners() {
    let mut cache = new_iam_cache();
    let loaded = new_iam_cache();
    let existing_users = Arc::clone(&cache.iam_user_policy_map);
    let existing_groups = Arc::clone(&cache.iam_group_policy_map);
    let existing_sts = Arc::clone(&cache.iam_sts_policy_map);
    cache.updated_at = record_at(100);
    cache
        .iam_policy_docs_map
        .insert("committed".to_owned(), policy_for("photos"));
    cache
        .iam_user_policy_map
        .insert("reader".to_owned(), mapping("committed"));
    loaded
        .iam_user_policy_map
        .insert("candidate".to_owned(), mapping("reloaded"));
    loaded
        .iam_sts_policy_map
        .insert("candidate".to_owned(), mapping("reloaded"));

    for loaded_at in [record_at(99), record_at(100)] {
        IAMStoreSys::swap_in_loaded_cache(&mut cache, &loaded, loaded_at, false);
        assert_eq!(cache.updated_at, record_at(100));
        assert!(Arc::ptr_eq(&existing_users, &cache.iam_user_policy_map));
        assert!(Arc::ptr_eq(&existing_groups, &cache.iam_group_policy_map));
        assert!(Arc::ptr_eq(&existing_sts, &cache.iam_sts_policy_map));
        assert!(cache.iam_user_policy_map.contains_key("reader"));
        assert!(!cache.iam_user_policy_map.contains_key("candidate"));
        assert!(!cache.iam_sts_policy_map.contains_key("candidate"));
        assert!(cache.iam_policy_docs_map.contains_key("committed"));
    }
}

#[test]
fn policy_document_bucket_selection_preserves_the_fixed_document_metadata() {
    let photos = policy_for("photos");
    let catalog = HashMap::from([
        ("read-photos".to_owned(), photos.clone()),
        ("read-audit".to_owned(), policy_for("audit")),
    ]);

    let filtered = policy_docs_matching_bucket(&catalog, "photos");
    assert_eq!(filtered.len(), 1);
    let found = &filtered["read-photos"];
    assert_eq!(found.policy, photos.policy);
    assert_eq!(found.create_date, photos.create_date);
    assert_eq!(found.update_date, photos.update_date);
    assert!(policy_docs_matching_bucket(&catalog, "unrelated").is_empty());
    assert_eq!(policy_docs_matching_bucket(&catalog, "").len(), 2);
}

#[test]
fn policy_members_deduplicate_decoded_names_and_only_include_requested_policies() {
    let requested = names(&["read", "write"]);
    let decode = |name: &str| name.to_ascii_lowercase();
    let mut members = PolicyMembers::new(&requested, Some(&decode));
    for (name, policies) in [
        ("JO", "read,write,archive"),
        ("jo", "read"),
        ("Lee", "read"),
        ("Morgan", "archive"),
    ] {
        members.add(name, &mapping(policies));
    }
    assert_eq!(members.members_by_policy.len(), 2);
    assert_eq!(sorted_names(&members.members_by_policy["read"]), ["jo", "lee"]);
    assert_eq!(sorted_names(&members.members_by_policy["write"]), ["jo"]);

    let all = names(&[]);
    let mut members = PolicyMembers::new(&all, None);
    members.add("Team-C", &mapping("archive,read"));
    assert_eq!(sorted_names(&members.members_by_policy["archive"]), ["Team-C"]);
    assert_eq!(sorted_names(&members.members_by_policy["read"]), ["Team-C"]);
}

#[test]
fn net_policy_change_returns_only_effective_changes_and_typed_validation_errors() {
    let mut cache = new_iam_cache();
    cache
        .iam_policy_docs_map
        .insert("write".to_owned(), policy_for("photos"));
    let existing = names(&["archive", "read"]);
    let attach = vec!["read".to_owned(), "write".to_owned(), "write".to_owned()];
    let (combined, applied) = IAMStoreSys::net_policy_change(&cache, existing.clone(), attach, true).unwrap();
    assert_eq!(sorted_names(&combined), ["archive", "read", "write"]);
    assert_eq!(sorted_names(&applied), ["write"]);

    let detach = vec!["archive".to_owned(), "unknown".to_owned()];
    let (remaining, removed) = IAMStoreSys::net_policy_change(&cache, combined, detach, false).unwrap();
    assert_eq!(sorted_names(&remaining), ["read", "write"]);
    assert_eq!(sorted_names(&removed), ["archive"]);

    for (policy, attach, expected) in [
        ("unknown", true, IamError::NoSuchPolicy),
        ("read", true, IamError::NoPolicyToAttachOrDetach),
        ("unknown", false, IamError::NoPolicyToAttachOrDetach),
    ] {
        let error = IAMStoreSys::net_policy_change(&cache, existing.clone(), vec![policy.to_owned()], attach)
            .err()
            .unwrap();
        assert_eq!(error.downcast_ref::<IamError>(), Some(&expected));
    }
}

#[tokio::test]
async fn cache_reports_filter_raw_names_then_sort_the_decoded_entities_and_policies() {
    let cache = new_iam_cache();
    cache.iam_user_policy_map.insert("A".to_owned(), mapping("write,read"));
    cache.iam_user_policy_map.insert("B".to_owned(), mapping("archive"));
    cache.iam_user_policy_map.insert("Skip".to_owned(), mapping("none"));
    cache.iam_group_policy_map.insert("A".to_owned(), mapping("write,read"));
    cache.iam_group_policy_map.insert("B".to_owned(), mapping("archive"));
    cache.iam_group_policy_map.insert("Skip".to_owned(), mapping("none"));
    let store = local_store(cache);
    let cache = store.rlock();
    let pick = |name: &str| name != "Skip";
    let display = |name: &str| {
        if name == "A" {
            "z-team".to_owned()
        } else {
            "a-team".to_owned()
        }
    };

    let users = store
        .list_user_policy_mappings(&cache, &HashMap::new(), Some(&pick), Some(&display))
        .await;
    assert_eq!(users.len(), 2);
    assert_eq!(users[0].user, "a-team");
    assert_eq!(users[0].policies.as_ref().unwrap(), &["archive"]);
    assert_eq!(users[1].user, "z-team");
    assert_eq!(users[1].policies.as_ref().unwrap(), &["read", "write"]);

    let all_groups = store.list_group_policy_mappings(&cache, names(&[]), Some(&pick), Some(&display));
    assert_eq!(
        all_groups.iter().map(|item| item.group.as_str()).collect::<Vec<_>>(),
        ["a-team", "z-team"]
    );
    let groups = store.list_group_policy_mappings(&cache, names(&["A", "Skip"]), Some(&pick), None);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].group, "A");
    assert_eq!(groups[0].policies, ["read", "write"]);

    let requested = HashMap::from([("A".to_owned(), names(&[]))]);
    let mut entities = HashMap::from([(
        "A".to_owned(),
        crate::admin_types::UserPolicyEntities {
            user: "already shown".to_owned(),
            ..Default::default()
        },
    )]);
    IAMStoreSys::add_local_user_policies(&cache, &requested, Some(&pick), Some(&display), &mut entities);
    assert_eq!(entities.len(), 1);
    assert_eq!(entities["A"].user, "already shown");
    assert_eq!(entities["A"].policies.as_ref().unwrap(), &["read", "write"]);
}

#[tokio::test]
async fn group_mapping_reads_distinguish_missing_disabled_and_enabled_cached_groups() {
    let mut cache = new_iam_cache();
    cache.iam_groups_map.insert(
        "disabled".to_owned(),
        GroupInfo {
            status: STATUS_DISABLED.to_string(),
            ..Default::default()
        },
    );
    cache.iam_groups_map.insert("enabled".to_owned(), GroupInfo::default());
    cache.iam_group_policy_map.insert("enabled".to_owned(), mapping("read"));
    let store = local_store(cache);
    let cache = store.rlock();
    for (group, expected) in [
        ("missing", IamError::NoSuchGroup),
        ("disabled", IamError::GroupDisabled),
    ] {
        let key = MappedPolicyKey {
            name: group,
            user_type: REG_USER,
            is_group: true,
        };
        let error = store.current_policy_mapping(&cache, key).await.err().unwrap();
        assert_eq!(error.downcast_ref::<IamError>(), Some(&expected));
    }
    let enabled = MappedPolicyKey {
        name: "enabled",
        user_type: REG_USER,
        is_group: true,
    };
    assert_eq!(
        store.current_policy_mapping(&cache, enabled).await.unwrap().policies,
        "read"
    );
    let absent = MappedPolicyKey {
        name: "enabled",
        user_type: REG_USER,
        is_group: false,
    };
    assert!(
        store
            .current_policy_mapping(&cache, absent)
            .await
            .unwrap()
            .policies
            .is_empty()
    );
}

#[test]
fn policy_reference_checks_prune_only_orphaned_local_mappings_and_keep_live_references() {
    let store = local_store(new_iam_cache());
    let mut cache = new_iam_cache();
    cache.iam_users_map.insert("live".to_owned(), UserIdentity::default());
    cache.iam_user_policy_map.insert("live".to_owned(), mapping("photos"));
    cache
        .iam_user_policy_map
        .insert("orphan".to_owned(), mapping("orphan-policy"));
    cache
        .iam_group_policy_map
        .insert("team".to_owned(), mapping("team-policy"));
    cache
        .iam_sts_policy_map
        .insert("session".to_owned(), mapping("session-policy"));

    for policy in ["photos", "team-policy"] {
        let used = store.ensure_policy_not_in_use(&mut cache, policy).unwrap_err();
        assert_eq!(used.downcast_ref::<IamError>(), Some(&IamError::PolicyInUse));
    }
    store.ensure_policy_not_in_use(&mut cache, "session-policy").unwrap();
    store.ensure_policy_not_in_use(&mut cache, "orphan-policy").unwrap();
    assert!(!cache.iam_user_policy_map.contains_key("orphan"));
    assert!(cache.iam_user_policy_map.contains_key("live"));
    assert!(cache.iam_group_policy_map.contains_key("team"));
    assert!(cache.iam_sts_policy_map.contains_key("session"));
}

#[test]
fn mapping_and_identity_tables_distinguish_groups_and_sts_from_local_accounts() {
    let mut cache = new_iam_cache();
    for (user_type, is_group, policy) in [
        (REG_USER, false, "local"),
        (STS_USER, false, "session"),
        (STS_USER, true, "group"),
    ] {
        let key = MappedPolicyKey {
            name: "same-label",
            user_type,
            is_group,
        };
        IAMStoreSys::policy_map_of(&cache, key).insert(key.name.to_owned(), mapping(policy));
    }
    let service = MappedPolicyKey {
        name: "same-label",
        user_type: SVC_USER,
        is_group: false,
    };
    assert_eq!(
        IAMStoreSys::policy_map_of(&cache, service)
            .get(service.name)
            .unwrap()
            .policies,
        "local"
    );
    assert_eq!(cache.iam_group_policy_map.get("same-label").unwrap().policies, "group");
    assert_eq!(cache.iam_sts_policy_map.get("same-label").unwrap().policies, "session");

    let user = UserIdentity {
        updated_at: record_at(10),
        ..Default::default()
    };
    let session = UserIdentity {
        updated_at: record_at(20),
        ..Default::default()
    };
    IdentityTable::UsersAndServiceAccounts
        .of(&mut cache)
        .insert("same-label".to_owned(), user);
    IdentityTable::StsAccounts
        .of(&mut cache)
        .insert("same-label".to_owned(), session);

    let store = local_store(cache);
    assert!(!store.has_watcher());
    let (identity, found) = store.get_user("same-label");
    assert!(found);
    assert_eq!(identity.updated_at, record_at(10));
    store
        .iam_storage_api
        .cache_lock()
        .write()
        .iam_users_map
        .remove("same-label");
    let (identity, found) = store.get_user("same-label");
    assert!(found);
    assert_eq!(identity.updated_at, record_at(20));
    assert!(!store.get_user("unknown").1);
}

#[tokio::test]
async fn batch_snapshot_reads_cached_policy_documents_and_releases_its_writer_guard() {
    let mut cache = new_iam_cache();
    let photos = policy_for("photos");
    let audit = policy_for("audit");
    cache.iam_policy_docs_map.insert("photos".to_owned(), photos.clone());
    cache.iam_policy_docs_map.insert("audit".to_owned(), audit.clone());
    let store = local_store(cache);

    let loaded = store.get_policy_doc(" photos ").unwrap();
    assert_eq!(loaded.policy, photos.policy);
    for (key, expected) in [(" ", None), ("missing", Some(IamError::NoSuchPolicy))] {
        let error = store.get_policy_doc(key).err().unwrap();
        if let Some(kind) = expected {
            assert_eq!(error.downcast_ref::<IamError>(), Some(&kind));
        } else {
            assert_eq!(
                error.downcast_ref::<RequestError>(),
                Some(&RequestError::InvalidArgument)
            );
        }
    }

    let ctx = Ctx::background();
    let snapshot = store.batch_snapshot(&ctx).await;
    assert!(store.write_mu.try_lock().is_err());
    let policies = batch_policies_named(&snapshot, &["audit".to_owned(), "photos".to_owned()])
        .await
        .unwrap();
    assert_eq!(policies, [audit.policy, photos.policy]);
    assert_eq!(snapshot.cache().iam_policy_docs_map.len(), 2);
    drop(snapshot);
    assert!(store.write_mu.try_lock().is_ok());
}

#[test]
fn cleanup_classifies_absence_and_stale_outcomes_without_losing_observed_failures() {
    let parent = Ctx::background();
    let at = record_at(100);
    let mut cleanup = DeletionCleanup::new(&parent, "reader", at);
    assert_eq!(cleanup.access_key, "reader");
    assert_eq!(cleanup.boundary, at);
    assert_eq!(iam_replication_time(&cleanup.ctx), (at, true));
    assert!(!iam_replication_time(&parent).1);
    cleanup.record(Ok(()));
    cleanup.record(Err(
        anyhow::Error::new(IamRevisionError::StaleUpdate).context("older event")
    ));
    cleanup.record(Err(
        anyhow::Error::new(IamRevisionError::IdentityGone).context("other cleanup")
    ));
    assert_eq!(cleanup.failures.len(), 1);
    let error = cleanup.failures[0].as_ref().unwrap();
    assert_eq!(
        error.downcast_ref::<IamRevisionError>(),
        Some(&IamRevisionError::IdentityGone)
    );

    assert!(reject_unless_absent(None).unwrap().is_none());
    let missing_user = reject_unless_absent(Some(anyhow::Error::new(IamError::NoSuchUser)))
        .unwrap()
        .unwrap();
    assert_eq!(missing_user.downcast_ref::<IamError>(), Some(&IamError::NoSuchUser));
    let missing_config = reject_unless_absent(Some(anyhow::Error::new(ConfigError::NotFound)))
        .unwrap()
        .unwrap();
    assert_eq!(
        missing_config.downcast_ref::<ConfigError>(),
        Some(&ConfigError::NotFound)
    );
    let fault = reject_unless_absent(Some(anyhow::Error::new(IamError::NoSuchPolicy))).unwrap_err();
    assert_eq!(fault.downcast_ref::<IamError>(), Some(&IamError::NoSuchPolicy));

    validate_svc_expiration_in_utc(&parent, Timestamp::default()).unwrap();
    let replicated = with_iam_replication_time(&parent, at);
    validate_svc_expiration_in_utc(&replicated, record_at(50)).unwrap();
}

#[test]
fn a_deleted_policy_is_stripped_from_every_mapping_that_names_it() {
    let store = local_store(new_iam_cache());
    let mut cache = new_iam_cache();
    cache.iam_user_policy_map.insert("quiet".to_owned(), mapping("other"));
    cache.iam_users_map.insert("reader".to_owned(), UserIdentity::default());
    cache.iam_user_policy_map.insert("reader".to_owned(), mapping("photos,other"));
    // The mapping of an account that is no longer cached leaves nothing behind.
    cache.iam_user_policy_map.insert("expired".to_owned(), mapping("photos"));
    cache.iam_group_policy_map.insert("team".to_owned(), mapping("other"));
    cache.iam_group_policy_map.insert("readers".to_owned(), mapping("photos"));

    store.strip_policy_from_mappings(&mut cache, "photos");

    assert_eq!(cache.iam_user_policy_map.get("quiet").unwrap().policies, "other", "a mapping that does not name the policy is untouched");
    assert_eq!(cache.iam_user_policy_map.get("reader").unwrap().policies, "other", "a live account keeps its other policies");
    assert!(!cache.iam_user_policy_map.contains_key("expired"), "the mapping of an account that is gone is dropped");
    assert_eq!(cache.iam_group_policy_map.get("team").unwrap().policies, "other", "an unrelated group mapping is untouched");
    assert_eq!(cache.iam_group_policy_map.get("readers").unwrap().policies, "", "the group keeps its mapping without that policy");
}

#[test]
fn the_first_load_replaces_a_cache_that_only_looks_newer() {
    let mut cache = new_iam_cache();
    cache.updated_at = record_at(200);
    let mut loaded = new_iam_cache();
    loaded.iam_policy_docs_map.insert("audit".to_string(), policy_for("photos"));

    IAMStoreSys::swap_in_loaded_cache(&mut cache, &loaded, record_at(150), true);

    assert_eq!(cache.iam_policy_docs_map.keys().map(String::as_str).collect::<Vec<_>>(), ["audit"],
        "the first load of the store replaces what it found, even when the found cache carries a later stamp");
}