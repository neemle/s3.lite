use crate::tier::{AZURE, GCS, S3, SRV, TIER_CONFIG_VER};
use crate::{ServicePrincipalAuth, TierAzure, TierConfig, TierConfigError, TierGCS, TierS3, TierSrv, TierType};
use s3lite_msgp as msgp;
use serde_json::{Value, json};

fn configured_backends() -> [TierConfig; 4] {
    let common = |name, backend| TierConfig {
        version: TIER_CONFIG_VER.into(),
        type_: backend,
        name,
        ..Default::default()
    };
    [
        TierConfig {
            s3: Some(TierS3 {
                endpoint: "https://s3.example.test".into(),
                bucket: "cold".into(),
                prefix: "photos/".into(),
                region: "eu-west-3".into(),
                storage_class: "GLACIER".into(),
                aws_role: true,
                aws_role_arn: "arn:aws:iam::123456789012:role/Archive".into(),
                aws_role_web_identity_token_file: "/run/secrets/archive-token".into(),
                aws_role_session_name: "archive".into(),
                aws_role_duration_seconds: 1800,
                ..Default::default()
            }),
            ..common("AWS".into(), S3)
        },
        TierConfig {
            azure: Some(TierAzure {
                endpoint: "https://archive.blob.core.windows.net".into(),
                bucket: "cold".into(),
                prefix: "photos/".into(),
                region: "eu-west-3".into(),
                account_name: "archive".into(),
                storage_class: "Cool".into(),
                sp_auth: ServicePrincipalAuth {
                    tenant_id: "test-tenant".into(),
                    client_id: "test-archive".into(),
                    client_secret: "test-client-credential".into(),
                },
                ..Default::default()
            }),
            ..common("AZURE".into(), AZURE)
        },
        TierConfig {
            gcs: Some(TierGCS {
                endpoint: "https://storage.googleapis.com".into(),
                bucket: "cold".into(),
                prefix: "photos/".into(),
                region: "eu-west-3".into(),
                storage_class: "ARCHIVE".into(),
                creds: "eyJwcm9qZWN0X2lkIjoiYXJjaGl2ZSJ9".into(),
                ..Default::default()
            }),
            ..common("GCP".into(), GCS)
        },
        TierConfig {
            srv: Some(TierSrv {
                endpoint: "https://archive.example.test:9000".into(),
                bucket: "cold".into(),
                prefix: "photos/".into(),
                region: "eu-west-3".into(),
                access_key: "archive".into(),
                secret_key: "test-remote-tier-credential".into(),
                ..Default::default()
            }),
            ..common("PEER".into(), SRV)
        },
    ]
}

#[test]
fn each_tier_validates_and_selects_its_backend_settings() {
    for (configured, (endpoint, wire_name)) in configured_backends().into_iter().zip([
        ("https://s3.example.test", "s3"),
        ("https://archive.blob.core.windows.net", "azure"),
        ("https://storage.googleapis.com", "gcs"),
        ("https://archive.example.test:9000", "s3lite"),
    ]) {
        configured.ensure_valid().unwrap();
        assert_eq!(configured.endpoint(), endpoint);
        assert_eq!(configured.bucket(), "cold");
        assert_eq!(configured.prefix(), "photos/");
        assert_eq!(configured.region(), "eu-west-3");
        assert_eq!(configured.type_.to_string(), wire_name);
        assert_eq!(serde_json::to_value(&configured).unwrap()["Type"], wire_name);
    }
}

#[test]
fn a_tier_requires_a_supported_version_name_and_matching_backend() {
    let mut tier = TierConfig::default();
    assert_eq!(
        tier.ensure_valid().unwrap_err().downcast_ref(),
        Some(&TierConfigError::InvalidConfigVersion)
    );
    tier.version = TIER_CONFIG_VER.into();
    assert_eq!(
        tier.ensure_valid().unwrap_err().downcast_ref(),
        Some(&TierConfigError::NameEmpty)
    );
    tier.name = "ARCHIVE".into();
    assert_eq!(
        tier.ensure_valid().unwrap_err().downcast_ref(),
        Some(&TierConfigError::TypeUnsupported)
    );
    assert_eq!(
        [tier.endpoint(), tier.bucket(), tier.prefix(), tier.region()],
        ["", "", "", ""]
    );
    assert_eq!(tier.duplicate().type_.to_string(), "unsupported");

    for (legacy_name, backend) in [("S3", S3), ("Azure", AZURE), ("GCS", GCS), ("S3lite", SRV)] {
        tier.type_ = serde_json::from_value(json!(legacy_name)).unwrap();
        assert_eq!(tier.type_, backend);
        assert_eq!(
            tier.ensure_valid().unwrap_err().downcast_ref(),
            Some(&TierConfigError::InvalidConfig)
        );
        assert_eq!(
            [tier.endpoint(), tier.bucket(), tier.prefix(), tier.region()],
            ["", "", "", ""]
        );
    }
    assert_eq!(TierType::from_name("swift").to_string(), "unsupported");
    assert!(serde_json::from_value::<TierType>(json!(1)).is_err());
}

#[test]
fn a_tier_listing_clears_credentials_and_keeps_the_backend_location() {
    let mut backends = configured_backends();
    let s3 = backends[0].s3.as_mut().unwrap();
    s3.aws_role = false;
    s3.access_key = "archive".into();
    s3.secret_key = "test-s3-credential".into();
    for (tier, provider, credential) in [
        (&backends[0], "S3", "SecretKey"),
        (&backends[2], "GCS", "Creds"),
        (&backends[3], "S3lite", "SecretKey"),
    ] {
        let listing = tier.duplicate();
        assert_eq!(listing.endpoint(), tier.endpoint());
        assert_eq!(listing.name, tier.name);
        assert_eq!(listing.region(), tier.region());
        let body = serde_json::to_value(listing).unwrap();
        assert_eq!(body[provider][credential], "REDACTED");
    }
}

#[test]
fn framed_tier_records_keep_all_four_backend_layouts_and_following_values() {
    let mut decoded = TierConfig::default();
    for tier in configured_backends() {
        let framed = msgp::append_bool(tier.marshal_msg(vec![0xc0]).unwrap(), true);
        let (keys, _) = msgp::read_map_header_bytes(&framed[1..]).unwrap();
        assert_eq!(keys, 7);
        let next = decoded.unmarshal_msg(&framed[1..]).unwrap();
        assert_eq!(decoded, tier);
        assert_eq!(msgp::read_bool_bytes(next).unwrap(), (true, &[][..]));
    }
    decoded
        .unmarshal_msg(&TierConfig::default().encode_msg(Vec::new()))
        .unwrap();
    assert_eq!(decoded, TierConfig::default());
}

#[test]
fn standalone_backend_records_accept_the_legacy_backend_name() {
    let bytes = msgp::append_string(
        msgp::append_string(msgp::append_map_header(Vec::new(), 1), "Name"),
        "ARCHIVE",
    );
    let [s3, azure, gcs, service] = configured_backends();

    let mut result = TierS3::default();
    assert!(result.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(result.name, "ARCHIVE");
    let s3 = s3.s3.unwrap();
    result.unmarshal_msg(&s3.marshal_msg(Vec::new()).unwrap()).unwrap();
    assert_eq!((result.region, result.aws_role), (s3.region, true));

    let mut result = TierAzure::default();
    assert!(result.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(result.name, "ARCHIVE");
    let azure = azure.azure.unwrap();
    result.unmarshal_msg(&azure.marshal_msg(Vec::new()).unwrap()).unwrap();
    assert_eq!(result.account_name, azure.account_name);
    let mut principal = ServicePrincipalAuth::default();
    principal
        .unmarshal_msg(&azure.sp_auth.marshal_msg(Vec::new()).unwrap())
        .unwrap();
    assert_eq!(principal.client_id, azure.sp_auth.client_id);

    let mut result = TierGCS::default();
    assert!(result.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(result.name, "ARCHIVE");
    let gcs = gcs.gcs.unwrap();
    result.unmarshal_msg(&gcs.marshal_msg(Vec::new()).unwrap()).unwrap();
    assert_eq!(result.storage_class, gcs.storage_class);

    let mut result = TierSrv::default();
    assert!(result.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(result.name, "ARCHIVE");
    let srv = service.srv.unwrap();
    result.unmarshal_msg(&srv.marshal_msg(Vec::new()).unwrap()).unwrap();
    assert_eq!(result.bucket, srv.bucket);
}

#[test]
fn a_future_tier_field_is_skipped_but_a_bad_known_field_keeps_its_context() {
    let record = msgp::append_string(
        msgp::append_string(msgp::append_map_header(Vec::new(), 1), "ArchiveClass"),
        "DeepArchive",
    );
    let mut tier = TierConfig::default();
    assert!(tier.unmarshal_msg(&record).unwrap().is_empty());
    assert_eq!(tier, TierConfig::default());
    let truncated = msgp::append_string(msgp::append_map_header(Vec::new(), 1), "ArchiveClass");
    assert!(
        tier.unmarshal_msg(&truncated)
            .unwrap_err()
            .to_string()
            .contains("TierConfig")
    );

    let bad_name = msgp::append_bool(
        msgp::append_string(msgp::append_map_header(Vec::new(), 1), "Name"),
        false,
    );
    let error = tier.unmarshal_msg(&bad_name).unwrap_err();
    assert!(error.to_string().contains("Name"));
    assert!(serde_json::from_value::<TierConfig>(Value::Bool(false)).is_err());
}

#[test]
fn partial_azure_service_principal_settings_select_principal_authentication() {
    let tenant_only: TierAzure = serde_json::from_value(json!({"SPAuth": {"TenantID": "tenant-id"}})).unwrap();
    assert!(tenant_only.is_sp_enabled());
    let client_only: TierAzure = serde_json::from_value(json!({"SPAuth": {"ClientID": "client-id"}})).unwrap();
    assert!(client_only.is_sp_enabled());
}

#[test]
fn a_partial_tier_record_is_rejected_at_any_storage_read_boundary() {
    for tier in configured_backends() {
        let record = tier.encode_msg(Vec::new());
        for length in 0..record.len() {
            let result = TierConfig::default().unmarshal_msg(&record[..length]);
            assert!(
                result.is_err(),
                "{} ended at byte {length} of {}",
                tier.type_,
                record.len()
            );
        }
    }
}

#[test]
fn new_backend_fields_do_not_prevent_loading_a_known_archive_configuration() {
    let extra = |record: Vec<u8>| {
        let (fields, values) = msgp::read_map_header_bytes(&record).unwrap();
        let mut extended = msgp::append_map_header(Vec::new(), fields + 1);
        extended.extend_from_slice(values);
        msgp::append_string(msgp::append_string(extended, "Comment"), "cold archive")
    };
    let [s3, azure, gcs, srv] = configured_backends();
    let s3 = s3.s3.unwrap();
    let azure = azure.azure.unwrap();
    let gcs = gcs.gcs.unwrap();
    let srv = srv.srv.unwrap();

    let mut decoded = TierS3::default();
    assert!(
        decoded
            .unmarshal_msg(&extra(s3.encode_msg(Vec::new())))
            .unwrap()
            .is_empty()
    );
    assert_eq!(decoded, s3);
    let mut decoded = TierAzure::default();
    assert!(
        decoded
            .unmarshal_msg(&extra(azure.encode_msg(Vec::new())))
            .unwrap()
            .is_empty()
    );
    assert_eq!(decoded, azure);
    let mut decoded = ServicePrincipalAuth::default();
    assert!(
        decoded
            .unmarshal_msg(&extra(azure.sp_auth.encode_msg(Vec::new())))
            .unwrap()
            .is_empty()
    );
    assert_eq!(decoded, azure.sp_auth);
    let mut decoded = TierGCS::default();
    assert!(
        decoded
            .unmarshal_msg(&extra(gcs.encode_msg(Vec::new())))
            .unwrap()
            .is_empty()
    );
    assert_eq!(decoded, gcs);
    let mut decoded = TierSrv::default();
    assert!(
        decoded
            .unmarshal_msg(&extra(srv.encode_msg(Vec::new())))
            .unwrap()
            .is_empty()
    );
    assert_eq!(decoded, srv);
}
