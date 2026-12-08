use super::startup_tests::register_identity_defaults;
use super::test_objects::MemoryObjects;
use super::test_support::{stored_client, stored_iam_for};
use crate::internal::{auth, config};
use crate::*;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::Duration;

fn startup_iam() -> Arc<IAMSys> {
    register_identity_defaults();
    let app = Box::leak(Box::new(AppState::new()));
    *app.cells.cfg.server_config.write() = Some(config::new());
    *app.notify.notification_sys.write() = Some(Arc::new(NoPeers));
    let auth = AuthCtx::of(app);
    *auth.active_cred().write() = auth::create_credentials("unit-root", "unit-iam-signing-key").unwrap();
    Arc::new(new_iam_sys_with(auth))
}

#[tokio::test(start_paused = true)]
async fn object_backed_startup_retries_a_transient_read_and_writes_the_iam_format() {
    let iam = startup_iam();
    let objects = Arc::new(MemoryObjects::default());
    let path = get_iam_format_file_path();
    objects.fail_next_read(&path, StorageError::DiskNotFound);
    let ctx = Ctx::background().child();
    let lifecycle: Arc<dyn IamLifecycle> = iam.clone();
    lifecycle.clone().initialize(&ctx, objects, None, Duration::from_secs(90)).await;
    assert!(lifecycle.initialized());
    assert!(lifecycle.ready_for_decisions());
    assert!(!iam.has_watcher());
    let mut format = new_iam_format_version1();
    iam.store().load_iam_config(&ctx, &mut format, &path).await.unwrap();
    assert_eq!(format.version, 1);
    assert!(iam.info_policy("readonly").is_ok());
    ctx.cancel();
}

#[tokio::test]
async fn a_corrupt_iam_format_leaves_the_storage_attached_and_startup_readiness_unset() {
    let iam = startup_iam();
    let objects = Arc::new(MemoryObjects::default());
    let path = get_iam_format_file_path();
    objects.insert(&path, b"{".to_vec(), utc_now());
    let ctx = Ctx::background().child();
    IAMSys::initialize(&iam, &ctx, objects, None, Duration::from_secs(90)).await;

    assert!(iam.initialized());
    assert!(!iam.ready_for_decisions());
    assert_eq!(IamRefreshStatistics::total_refresh_successes(&*iam), 0);
    let mut format = new_iam_format_version1();
    let error = iam.store().load_iam_config(&ctx, &mut format, &path).await.unwrap_err();
    assert!(error.downcast_ref::<serde_json::Error>().is_some());
    ctx.cancel();
}

#[tokio::test]
async fn startup_with_a_key_value_backend_installs_its_watcher_and_loads_the_iam_cache() {
    let previous = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let iam = startup_iam();
    let ctx = Ctx::background().child();
    let client = Some(stored_client(&previous));
    let unused_objects = Arc::new(MemoryObjects::default());
    IAMSys::initialize(&iam, &ctx, unused_objects, client, Duration::from_secs(90)).await;

    assert!(iam.ready_for_decisions());
    assert!(iam.has_watcher());
    assert!(iam.info_policy("readonly").is_ok());
    assert_eq!(IamRefreshStatistics::total_refresh_successes(&*iam), 1);
    ctx.cancel();
}

#[tokio::test(start_paused = true)]
async fn startup_retries_a_transient_failure_while_loading_the_cache() {
    let iam = startup_iam();
    let objects = Arc::new(MemoryObjects::default());
    objects.fail_next_walk(StorageError::DiskNotFound);
    let ctx = Ctx::background().child();
    IAMSys::initialize(&iam, &ctx, objects, None, Duration::from_secs(90)).await;

    assert!(iam.ready_for_decisions());
    assert_eq!(IamRefreshStatistics::total_refresh_failures(&*iam), 1);
    assert_eq!(IamRefreshStatistics::total_refresh_successes(&*iam), 1);
    assert!(IamRefreshStatistics::last_refresh_time_unix_nano(&*iam) > 0);
    ctx.cancel();
}

#[tokio::test(start_paused = true)]
async fn a_corrupt_policy_leaves_iam_unready_until_the_policy_is_repaired() {
    let iam = startup_iam();
    let objects = Arc::new(MemoryObjects::default());
    let policy_path = get_policy_doc_path("broken");
    objects.insert(&policy_path, b"{".to_vec(), utc_now());
    let ctx = Ctx::background().child();
    tokio::time::timeout(Duration::from_secs(5), IAMSys::initialize(&iam, &ctx, objects.clone(), None, Duration::from_secs(90)))
        .await.unwrap();
    assert!(!iam.ready_for_decisions());
    assert_eq!(IamRefreshStatistics::total_refresh_failures(&*iam), 1);

    let repaired = PolicyDoc { policy: super::administration_tests::report_policy(), ..Default::default() };
    objects.insert(&policy_path, serde_json::to_vec(&repaired).unwrap(), utc_now());
    iam.refresh_once(&ctx).await;
    assert!(iam.ready_for_decisions());
    assert!(iam.info_policy("broken").is_ok());
    assert_eq!(IamRefreshStatistics::total_refresh_successes(&*iam), 1);
    ctx.cancel();
}

#[tokio::test(start_paused = true)]
async fn a_periodic_refresh_recovers_from_a_listing_failure_and_ends_on_cancellation() {
    let iam = startup_iam();
    let objects = Arc::new(MemoryObjects::default());
    iam.init_store(objects.clone(), None);
    let ctx = Ctx::background().child();
    iam.load(&ctx, true).await.unwrap();

    objects.fail_next_walk_item(StorageError::FaultyDisk);
    let interval = Duration::from_secs(10);
    let task = tokio::spawn({
        let iam = iam.clone();
        let ctx = ctx.clone();
        async move { iam.periodic_routines(&ctx, interval).await }
    });
    tokio::time::timeout(Duration::from_secs(45), async {
        while IamRefreshStatistics::total_refresh_successes(&*iam) < 2 {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }).await.unwrap();
    ctx.cancel();
    task.await.unwrap();
    assert_eq!(IamRefreshStatistics::total_refresh_failures(&*iam), 1);
    assert!(iam.ready_for_decisions());
}

#[tokio::test]
async fn object_backed_policy_edits_keep_native_policies_and_remove_custom_documents() {
    use super::administration_tests::report_policy;

    let iam = startup_iam();
    let ctx = Ctx::background();
    iam.init_store(Arc::new(MemoryObjects::default()), None);
    iam.load(&ctx, true).await.unwrap();
    assert!(!iam.has_watcher());

    let native = iam.info_policy("readonly").unwrap();
    let refusal = iam.delete_policy(&ctx, "readonly", true).await.unwrap_err();
    assert!(refusal.to_string().contains("inbuilt policy `readonly` not allowed to be deleted"));

    let override_policy = report_policy();
    iam.set_policy(&ctx, "readonly", override_policy.clone()).await.unwrap();
    assert_eq!(iam.info_policy("readonly").unwrap().policy, serde_json::to_vec(&override_policy).unwrap());
    iam.delete_policy(&ctx, "readonly", true).await.unwrap();
    assert_eq!(iam.info_policy("readonly").unwrap().policy, native.policy);

    let updated_at = iam.set_policy(&ctx, "read-reports", report_policy()).await.unwrap();
    assert_eq!(iam.info_policy("read-reports").unwrap().update_date, updated_at);
    iam.delete_policy(&ctx, "read-reports", true).await.unwrap();
    let absent = iam.info_policy("read-reports").err().unwrap();
    assert!(s3lite_errkit::has(&absent, &IamError::NoSuchPolicy));
    assert!(iam.info_policy("readonly").is_ok());
}

#[tokio::test]
async fn object_backed_group_policy_follows_group_membership_and_user_deletion() {
    use super::administration_tests::{add_reader, get_report, report_policy};

    let iam = startup_iam();
    let ctx = Ctx::background();
    iam.init_store(Arc::new(MemoryObjects::default()), None);
    iam.load(&ctx, true).await.unwrap();
    add_reader(&iam, &ctx).await;
    let team = "report-team";
    let notifier: &dyn IamChangeNotifier = &*iam;
    iam.add_users_to_group(&ctx, team, vec!["report-reader".into()]).await.unwrap();
    notifier.notify_for_group(&ctx, team).await;
    iam.set_policy(&ctx, "read-reports", report_policy()).await.unwrap();
    let assignment = admin_types::PolicyAssociationReq {
        group: team.into(), policies: vec!["read-reports".into()], ..Default::default()
    };
    let (_, attached, effective) = iam.policy_db_update_builtin(&ctx, true, assignment).await.unwrap();
    assert_eq!(attached, ["read-reports"]);
    assert_eq!(effective, ["read-reports"]);
    let mut read = get_report("report-reader", "reports");
    read.groups.push(team.into());
    assert!(iam.is_allowed(read.clone()).await);

    iam.delete_user(&ctx, "report-reader", true).await.unwrap();
    assert!(!iam.is_allowed(read).await);
    assert!(iam.get_group_description(team).await.unwrap().members.is_empty());
    iam.remove_users_from_group(&ctx, team, Vec::new()).await.1.unwrap();
    assert!(iam.list_groups(&ctx).await.unwrap().is_empty());
}

#[tokio::test]
async fn object_backed_iam_creates_rotates_and_deletes_service_account_credentials() {
    use super::administration_tests::{add_reader, report_policy};

    let iam = startup_iam();
    let ctx = Ctx::background();
    iam.init_store(Arc::new(MemoryObjects::default()), None);
    iam.load(&ctx, true).await.unwrap();
    add_reader(&iam, &ctx).await;
    let options = NewServiceAccountOpts { session_policy: Some(report_policy()), ..Default::default() };
    let (created, _) = iam.new_service_account(&ctx, "report-reader", Vec::new(), options).await.unwrap();
    assert_ne!(created.access_key, "report-reader");
    assert!(auth::is_access_key_valid(&created.access_key));
    assert!(auth::is_secret_key_valid(&created.secret_key));
    assert!(!created.session_token.is_empty());

    let replacement_secret = "new-report-audit-secret";
    let rotation = UpdateServiceAccountOpts { secret_key: replacement_secret.into(), parent_user: "report-reader".into(), ..Default::default() };
    iam.update_service_account(&ctx, &created.access_key, rotation).await.unwrap();
    let notifier: &dyn IamChangeNotifier = &*iam;
    notifier.notify_for_service_account(&ctx, &created.access_key).await;
    let (stored, _) = iam.get_service_account_identity(&ctx, &created.access_key).await.unwrap();
    assert_eq!(stored.credentials.secret_key, replacement_secret);
    let (visible, session_policy) = iam.get_service_account(&ctx, &created.access_key).await.unwrap();
    assert_eq!(visible.parent_user, "report-reader");
    assert!(visible.secret_key.is_empty());
    assert!(visible.session_token.is_empty());
    assert_eq!(session_policy, Some(report_policy()));

    iam.delete_service_account(&ctx, &created.access_key, true).await.unwrap();
    assert!(iam.list_service_accounts(&ctx, "report-reader").await.unwrap().is_empty());
    assert!(iam.check_key(&ctx, "report-reader").await.unwrap().1);
}

#[tokio::test(start_paused = true)]
async fn object_backed_startup_schedules_refreshes_until_the_application_stops() {
    let iam = startup_iam();
    let ctx = Ctx::background().child();
    let interval = Duration::from_secs(10);
    IAMSys::initialize(&iam, &ctx, Arc::new(MemoryObjects::default()), None, interval).await;
    assert_eq!(IamRefreshStatistics::total_refresh_successes(&*iam), 1);
    tokio::time::timeout(Duration::from_secs(30), async {
        while IamRefreshStatistics::total_refresh_successes(&*iam) < 2 {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }).await.unwrap();

    ctx.cancel();
    let completed = IamRefreshStatistics::total_refresh_successes(&*iam);
    tokio::time::sleep(Duration::from_secs(30)).await;
    assert_eq!(IamRefreshStatistics::total_refresh_successes(&*iam), completed);
}

#[test]
fn a_directory_backed_deployment_attaches_its_store_in_directory_mode() {
    let iam = startup_iam();
    iam.ldap_config.write().ldap.enabled = true;

    iam.init_store(Arc::new(MemoryObjects::default()), None);

    assert_eq!(*iam.users_sys_type.read(), LDAP_USERS_SYS_TYPE, "the store must speak the directory protocol");
    assert!(iam.initialized());
}

#[test]
fn a_builtin_directory_deployment_keeps_its_store_in_builtin_mode() {
    let iam = startup_iam();

    iam.init_store(Arc::new(MemoryObjects::default()), None);

    assert_eq!(*iam.users_sys_type.read(), SRV_USERS_SYS_TYPE.get(), "no directory means the built-in accounts");
    assert!(iam.initialized());
}
