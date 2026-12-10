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

mod backend_tier_tests;
