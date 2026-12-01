use super::*;
use base64::Engine as _;

#[test]
fn a_stored_identity_keeps_the_policy_and_metadata_of_the_same_revision() {
    let app = AppState::new();
    let secret = "backup-service-secret";
    let policy_document = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::records/*"}]}"#;
    let mut claims = serde_json::Map::from_iter([
        (iam_policy_claim_name_sa(), serde_json::json!(EMBEDDED_POLICY_TYPE)),
        (
            policy::SESSION_POLICY_NAME.to_owned(),
            serde_json::json!(base64::engine::general_purpose::STANDARD.encode(policy_document)),
        ),
    ]);
    let identity = UserIdentity {
        credentials: auth::Credentials {
            access_key: "backup-service".into(),
            secret_key: secret.into(),
            name: "Records archive".into(),
            parent_user: "backup-operator".into(),
            groups: vec!["backup".into()],
            session_token: auth::jwt_sign_with_access_key("backup-service", &mut claims, secret),
            ..Default::default()
        },
        ..Default::default()
    };

    let extracted = extract_jwt_claims(&AuthCtx::of(&app), &identity).unwrap();
    assert_eq!(extracted.lookup("accessKey"), ("backup-service".into(), true));
    assert_eq!(
        extracted.lookup(&SESSION_POLICY_NAME_EXTRACTED),
        (policy_document.into(), true)
    );

    let snapshot = service_account_snapshot(&AuthCtx::of(&app), identity).unwrap();
    assert_eq!(snapshot.access_key, "backup-service");
    assert_eq!(snapshot.name, "Records archive");
    assert_eq!(snapshot.parent, "backup-operator");
    assert_eq!(snapshot.groups, ["backup"]);
    assert_eq!(
        snapshot.claims.get(policy::SESSION_POLICY_NAME),
        claims.get(policy::SESSION_POLICY_NAME)
    );
    assert!(!snapshot.claims.contains_key(SESSION_POLICY_NAME_EXTRACTED.as_str()));
    let policy = policy::parse_config(snapshot.session_policy.as_slice()).unwrap();
    assert_eq!(policy.statements.len(), 1);
    assert_eq!(policy.version, "2012-10-17");
}

#[tokio::test]
async fn an_iam_record_opens_with_its_current_or_legacy_kms_path() {
    let app = AppState::new();
    let auth = AuthCtx::of(&app);
    let record_path = "config/iam/users/backup/identity.json";
    let record = br#"{"version":1,"credentials":{"accessKey":"backup"}}"#;
    let kms = Arc::<kms::KMS>::from(kms::new_builtin("iam-test-key", &[7; 32]).unwrap());
    let sys = auth.host.node.sys_dirs();
    let meta = sys.meta();

    let sealed = config::encrypt_bytes(
        &kms,
        record,
        &kms::Context::from([(meta.to_owned(), pathx::join(&[meta, record_path]))]),
    )
    .await
    .unwrap();
    let ctx = Ctx::background();
    assert!(decrypt_data_with(&auth, &ctx, &sealed, record_path).await.is_err());
    *app.cells.cfg.kms.write() = Some(kms.clone());
    assert_eq!(
        decrypt_data_with(&auth, &ctx, &sealed, record_path).await.unwrap(),
        record
    );

    let legacy = config::encrypt_bytes(
        &kms,
        record,
        &kms::Context::from([(meta.to_owned(), record_path.to_owned())]),
    )
    .await
    .unwrap();
    assert_eq!(
        decrypt_data_with(&auth, &ctx, &legacy, record_path).await.unwrap(),
        record
    );
    assert!(
        decrypt_data_with(&auth, &ctx, &legacy, "config/iam/users/other/identity.json")
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_plain_iam_record_needs_no_kms_and_storage_cancellation_still_applies() {
    let app = AppState::new();
    let auth = AuthCtx::of(&app);
    let ctx = Ctx::background().child();
    let record = br#"{"version":1}"#;
    let path = "config/iam/users/backup/identity.json";
    assert_eq!(decrypt_data_with(&auth, &ctx, record, path).await.unwrap(), record);

    ctx.cancel();
    let error = decrypt_data_with(&auth, &ctx, record, path).await.unwrap_err();
    assert!(s3lite_ctx::is_canceled(&error));
}
