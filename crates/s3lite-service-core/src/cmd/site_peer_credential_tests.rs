use super::*;
use crate::cmd::iam_directory_tests::TestDirectory;
use crate::internal::auth;

#[test]
fn a_rejected_site_peer_request_carries_the_site_replication_error_code() {
    let error = invalid_request();
    let site = error.downcast_ref::<SRError>().unwrap();
    assert_eq!(site.code, ERR_SITE_REPLICATION_INVALID_REQUEST);
    assert!(s3lite_errkit::has(site.cause.as_ref(), &RequestError::InvalidArgument));
}

#[tokio::test]
async fn site_calls_cannot_use_an_unavailable_identity_or_a_disabled_root_account() {
    let app = Box::leak(Box::new(AppState::new()));
    *app.iam.active_cred.write() = auth::Credentials {
        access_key: "root-storage".into(),
        secret_key: "root-storage-test-secret".into(),
        ..Default::default()
    };
    app.cells.cfg.api_config.mu.write().root_access = false;

    let action = policy::SITE_REPLICATION_INFO_ACTION;
    assert!(site_caller_secret(app, "replication-account", action).await.is_none());
    assert!(site_caller_secret(app, "root-storage", action).await.is_none());
}

#[tokio::test]
async fn a_site_caller_gets_its_secret_only_for_an_admin_action_its_policy_allows() {
    let app = Box::leak(Box::new(AppState::new()));
    *app.iam.active_cred.write() = auth::Credentials {
        access_key: "root-storage".into(),
        secret_key: "root-storage-test-secret".into(),
        ..Default::default()
    };
    let allowed = policy::SITE_REPLICATION_INFO_ACTION;
    let denied = policy::SITE_REPLICATION_REMOVE_ACTION;
    let user = auth::Credentials {
        access_key: "replication-account".into(),
        secret_key: "replication-account-test-secret".into(),
        ..Default::default()
    };
    let directory = Arc::new(TestDirectory {
        initialized: true,
        users: HashMap::from([(
            user.access_key.clone(),
            UserIdentity { credentials: user.clone(), ..Default::default() },
        )]),
        allowed: Some(policy::Action::from(allowed)),
        ..Default::default()
    });
    app.iam.iam_sys.svc_set(Some(directory.clone()));

    assert!(site_caller_secret(app, &user.access_key, denied).await.is_none());
    assert_eq!(site_caller_secret(app, &user.access_key, allowed).await.as_deref(), Some(user.secret_key.as_str()));
    let decisions = directory.decisions.lock();
    assert_eq!(decisions.len(), 2);
    assert_eq!(decisions[0].action, policy::Action::from(denied));
    assert_eq!(decisions[1].action, policy::Action::from(allowed));
    assert!(decisions.iter().all(|args| args.account_name == user.access_key && !args.is_owner));
}
