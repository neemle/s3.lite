use super::*;
use crate::cmd::iam_directory_tests::TestDirectory;

#[tokio::test]
async fn a_site_replicator_caches_the_service_identity_loaded_at_first_use() {
    let app = AppState::new();
    let credentials = SiteReplicatorCred::default();
    app.iam.iam_sys.svc_set(Some(Arc::new(TestDirectory::default())));
    assert!(credentials.get_value(&app.iam).await.is_err());
    assert!(!credentials.is_valid());

    let identity = UserIdentity {
        credentials: crate::internal::auth::Credentials {
            access_key: SITE_REPLICATOR_SVC_ACC.into(),
            secret_key: "site-replication-fixture-key".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    app.iam.iam_sys.svc_set(Some(Arc::new(TestDirectory {
        users: HashMap::from([(SITE_REPLICATOR_SVC_ACC.into(), identity)]),
        ..Default::default()
    })));
    assert_eq!(credentials.get_value(&app.iam).await.unwrap(), "site-replication-fixture-key");
    app.iam.iam_sys.svc_set(None);
    assert_eq!(credentials.get_value(&app.iam).await.unwrap(), "site-replication-fixture-key");
}

#[tokio::test]
async fn a_cached_site_replicator_secret_is_available_without_an_identity_store_read() {
    let app = AppState::new();
    let credentials = SiteReplicatorCred::default();
    assert!(!credentials.is_valid());

    credentials.set("previous-test-key");
    assert!(credentials.is_valid());
    assert_eq!(credentials.get_value(&app.iam).await.unwrap(), "previous-test-key");

    credentials.set("rotated-test-key");
    assert_eq!(credentials.get_value(&app.iam).await.unwrap(), "rotated-test-key");
    credentials.set("");
    assert!(!credentials.is_valid());
}
