//! The warm backends of the tiers: what each kind of tier refuses and what it builds from a whole configuration.
//! The Google service account is a throw-away key made for this test; nothing is ever sent to Google.
use s3lite_admin_types::{self as admin, TierAzure, TierConfig, TierGCS, TierS3, TierSrv};
use s3lite_tier::{AppState, new_warm_backend};

const GCS_CREDENTIALS: &str = "eyJ0eXBlIjogInNlcnZpY2VfYWNjb3VudCIsICJwcm9qZWN0X2lkIjogInRpZXItdGVzdCIsICJwcml2YXRlX2tleV9pZCI6ICIwMTIzNDU2Nzg5YWJjZGVmIiwgInByaXZhdGVfa2V5IjogIi0tLS0tQkVHSU4gUFJJVkFURSBLRVktLS0tLVxuTUlJRXZnSUJBREFOQmdrcWhraUc5dzBCQVFFRkFBU0NCS2d3Z2dTa0FnRUFBb0lCQVFEZzZvMUFweW1OS2xTd1xuVkxkcFhWZGV5RUdXeUtIeG45Tnp5cGxqN09vQTFpcjF5UUd1MkxObDJ6ajZKL0lnWFFIRThiWVQzUHFBZ2FWK1xuL3ZOSlRwSFJrcFdxSFdUYU5OQlYwdUZEQ3FNcVNHaXVLMlFzdjNqOWdoUkJZK0FwanljZXBDSWJ2Z0xUL2dzdVxueTZHQUNNOHZVMUlIMC9HYVRyaHI2dlhBODhobkFmODdZNmp4c2FDTzZqY1prRm1xWE1WWndnV21DQ0hRMUk4QlxuNVZGcjBXTFNzVTlMeWRpeWY3em1ZZU1UcTdZS3l2SmhZcXhkWkwvQVMyamUrQ3ZCM3BKemo2SFcrbGlmc1NHZFxuaVJyRDFLdkVMbHBUazVhTjRuWGJOQ2lqN0FRTXNBcS9JcjNFeE5adVVkWEduZ2F3VW0zOGlHUVpabi9PVUF6clxuNUVVM05nK2pBZ01CQUFFQ2dnRUFEU1NjLzg2RTRXaVJnd01BVU1UbWxTQlRUTnl6M0pYQUJTcUNwTkhlL3J1RlxuSTlCaUs4c2lvMElZa0poWVVCeC9QUGlrUml3MGxlRW9RRVU2WEQ5SXlzYXJ2a0Z5SWtUUnpuZHJPR3F5WVljblxucnRNcG9HcHo4ZG5IRmVjZ2lKZlg2N1RMQUI5WXRQWDBjS3RFNkdGd3ZLTG16cFJMc0ZPeDk5bkd1MGJEb0M2T1xucFpITTBFUmUrOVFRTnhoUmFLd3lOK0V5TVhRbkwxUk0vb1FWQWZuaXFXcWxHZm8rbjVSUlB6NVM5cDExdG5IMVxuZHR1RnZ1WFhsVzdFaXVHOGRTbVBkRFdxVDYwQ1VPcktsZTFDd2x6eUFiVDZlK1N1aVRXcHhpNW11aUtXSkJuU1xuSzI3Q29HNzEvb0JlUXo3T2ZoenZnLzN0Ny9Ndzd4TmdJMTZNdW45UCtRS0JnUUR5bUNYandVTjdsbXZOZUdvcFxubS94SEpvblU3OHR2cEF6d09oT1NXUytGRGVoM0d4bUZnVVhmZE8wM1NuMm5yVHdnNUZId0lldjV4REVQTVVzMlxuNCtiL21NSjNqNGV1SW42YjlkWXRFclF4ejNBK0lMVmxrV3NVcnFxbk5ia1BCZWJ3cUwxK3ZEcUpIOHFmUlhoMFxuUHhSdGFKdzZ2L01vUUZyd2pGOFBoSElXYlFLQmdRRHRXRkl0YTdYM0pTcWJQY2VROEpGR3BVRVpLU1U4RjNmQ1xuOU8rR1lnMmFRWG80ZVhZbWpQR0d3QkxjVjhIeGZuMlpxV0t4Z2o3SkJPR0Nsdk9SZnN4MkE3K0VFMlhKazkrWlxuU0VDWTZUc1o1Z1BjNTFIOFJoaDdHVHFoL2xKUDNwMENlVVFuT1JrdytqdVVwbmI4Z3N0Umd2VlRBTHlScThBV1xuVkZWUm5WODBUd0tCZ1FDc0l5Zm5sMUF5RnNkQjBlckt3YU5lUFV0YUxCa1hpN21la0NjcEZsMnd0UEM1NnlITlxuNksvUzRwNGNPS0EyNWFhZjFFTUwrSlgvOGFXNkdRazgxclFuczVaeHpnZkJtVHByb2lJcWMzWW5UZ0ZnSkVkeVxuM1orMDJrZS9SRkNmQjFvYWRER2FCeWdsK3NnRkFmOTV4UFRTdVlMNThSQXlCSkJDMWVmeUU5SDhkUUtCZ0dyVlxuNHNmSFFEVnJhVzVQdE5FdE9IZVFVMms3K0NMQWZZd29MTmxVc2NMSnpuWTFWbFdzQTl3Z0FWMWxzMHM5SU5SV1xuUnJLWWFpS2FLOWhZa25MZm5MRlNwcGFSRkxSVDk4WkxtNmc0OC8ySWFCeTdrMC8zVFhXN3VZVEpzY3Q1N1RyN1xuMHczRXllNGQ5VXZJVXE3L1FQNEQ4T0hYNXdtN1FjL0xUa3hhaGt4SkFvR0JBS0U0OXU2VTlXdi9iWU5tRzlvN1xuWXBsa1BKNkxseTg5d20xTDdIT0hvbFp3MHJRV0xYcEZHelNSYXV0dFFrSUF1TnlnWnNPdzhURDBESCtSOVVCYlxuSFRzbCs2VlJseUNDTjBnSUZDRzI3bUFsRnFETDFUaDJlOXFHbzFpbEZ3bXB6TENoNVlZRzYrR1p4SVVUSEJHaVxueXpKdlJLbTIxMkNERGNrSnJUWXJvK2ZoXG4tLS0tLUVORCBQUklWQVRFIEtFWS0tLS0tIiwgImNsaWVudF9lbWFpbCI6ICJ0aWVyQHRpZXItdGVzdC5pYW0uZ3NlcnZpY2VhY2NvdW50LmNvbSIsICJjbGllbnRfaWQiOiAiMTIzNDU2Nzg5MCIsICJhdXRoX3VyaSI6ICJodHRwczovL2FjY291bnRzLmdvb2dsZS5jb20vby9vYXV0aDIvYXV0aCIsICJ0b2tlbl91cmkiOiAiaHR0cHM6Ly9vYXV0aDIuZ29vZ2xlYXBpcy5jb20vdG9rZW4ifQ==";

fn replication() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn s3(edit: impl FnOnce(&mut TierS3)) -> TierS3 {
    let mut tier = TierS3 { bucket: "bucket".to_string(), endpoint: "http://127.0.0.1:1".to_string(), access_key: "access".to_string(), secret_key: "secret".to_string(), ..Default::default() };
    edit(&mut tier);
    tier
}

fn azure(edit: impl FnOnce(&mut TierAzure)) -> TierAzure {
    let mut tier = TierAzure { account_name: "account".to_string(), bucket: "container".to_string(), account_key: "a2V5".to_string(), endpoint: "http://127.0.0.1:1".to_string(), ..Default::default() };
    edit(&mut tier);
    tier
}

fn named(type_: admin::TierType, edit: &dyn Fn(&mut TierConfig)) -> TierConfig {
    let mut tier = TierConfig { type_, name: "TIER".to_string(), ..Default::default() };
    edit(&mut tier);
    tier
}

#[tokio::test]
async fn an_s3_tier_is_built_from_a_whole_configuration() {
    let app = replication();
    for built in [
        named(admin::S3, &|tier| tier.s3 = Some(s3(|_| {}))),
        named(admin::S3, &|tier| tier.s3 = Some(s3(|tier| {
            tier.access_key.clear();
            tier.secret_key.clear();
            tier.aws_role = true;
        }))),
        named(admin::S3, &|tier| tier.s3 = Some(s3(|tier| {
            tier.access_key.clear();
            tier.secret_key.clear();
            tier.aws_role_arn = "arn".to_string();
            tier.aws_role_web_identity_token_file = "/token".to_string();
        }))),
        named(admin::S3, &|tier| tier.s3 = Some(s3(|tier| {
            tier.access_key.clear();
            tier.secret_key.clear();
            tier.aws_role_arn = "arn".to_string();
            tier.aws_role_web_identity_token_file = "/token".to_string();
            tier.aws_role_session_name = "named".to_string();
        }))),
    ] {
        assert!(new_warm_backend(&app.repl, built, false).await.is_ok());
    }
}

#[tokio::test]
async fn a_tier_of_another_kind_is_built_from_a_whole_configuration() {
    let app = replication();
    for built in [
        named(admin::AZURE, &|tier| tier.azure = Some(azure(|_| {}))),
        named(admin::AZURE, &|tier| {
            tier.azure = Some(azure(|azure| {
                azure.account_key.clear();
                azure.sp_auth = admin::ServicePrincipalAuth { tenant_id: "t".to_string(), client_id: "c".to_string(), client_secret: "s".to_string() };
            }))
        }),
        named(admin::GCS, &|tier| tier.gcs = Some(TierGCS { bucket: "bucket".to_string(), creds: GCS_CREDENTIALS.to_string(), ..Default::default() })),
        named(admin::SRV, &|tier| tier.srv = Some(TierSrv { endpoint: "http://127.0.0.1:1".to_string(), access_key: "a".to_string(), secret_key: "s".to_string(), bucket: "b".to_string(), ..Default::default() })),
    ] {
        assert!(new_warm_backend(&app.repl, built, false).await.is_ok());
    }
}

#[tokio::test]
async fn an_s3_tier_without_a_whole_configuration_is_refused_with_the_same_error() {
    let app = replication();
    for refused in [
        named(admin::S3, &|_| {}),
        named(admin::S3, &|tier| tier.s3 = Some(s3(|tier| tier.aws_role_arn = "arn".to_string()))),
        named(admin::S3, &|tier| tier.s3 = Some(s3(|tier| tier.secret_key.clear()))),
        named(admin::S3, &|tier| tier.s3 = Some(s3(|tier| tier.aws_role = true))),
        named(admin::S3, &|tier| tier.s3 = Some(s3(|tier| {
            tier.access_key.clear();
            tier.secret_key.clear();
        }))),
        named(admin::S3, &|tier| tier.s3 = Some(s3(|tier| tier.bucket.clear()))),
    ] {
        let error = new_warm_backend(&app.repl, refused, false).await.err().expect("a refusal");
        assert!(s3lite_errkit::has(&error, &s3lite_types::reloc::usage::ERR_TIER_INVALID_CONFIG.clone()), "{error:#}");
    }
}

#[tokio::test]
async fn an_azure_gcs_or_remote_tier_without_a_whole_configuration_is_refused_with_the_same_error() {
    let app = replication();
    for refused in [
        named(admin::AZURE, &|tier| tier.azure = Some(azure(|azure| azure.account_name.clear()))),
        named(admin::AZURE, &|tier| tier.azure = Some(azure(|azure| azure.sp_auth.client_id = "c".to_string()))),
        named(admin::AZURE, &|tier| tier.azure = Some(azure(|azure| azure.account_key.clear()))),
        named(admin::GCS, &|_| {}),
        named(admin::GCS, &|tier| tier.gcs = Some(TierGCS { bucket: "bucket".to_string(), creds: "bm90IGpzb24".to_string(), ..Default::default() })),
        named(admin::SRV, &|_| {}),
        named(admin::AZURE, &|tier| tier.azure = Some(azure(|azure| azure.endpoint = "http://[".to_string()))),
        named(admin::GCS, &|tier| {
            tier.name = "a name that is no header value
".to_string();
            tier.gcs = Some(TierGCS { bucket: "bucket".to_string(), creds: GCS_CREDENTIALS.to_string(), ..Default::default() });
        }),
    ] {
        let error = new_warm_backend(&app.repl, refused, false).await.err().expect("a refusal");
        assert!(s3lite_errkit::has(&error, &s3lite_types::reloc::usage::ERR_TIER_INVALID_CONFIG.clone()), "{error:#}");
    }
}

#[tokio::test]
async fn a_tier_of_a_type_nobody_knows_is_refused_as_unsupported() {
    let app = replication();
    let unsupported = new_warm_backend(&app.repl, named(admin::TierType(0), &|_| {}), false).await.err().expect("a refusal");
    assert!(s3lite_errkit::has(&unsupported, &s3lite_types::reloc::usage::ERR_TIER_TYPE_UNSUPPORTED.clone()));
}

#[tokio::test]
async fn a_tier_of_another_kind_without_a_whole_configuration_is_refused() {
    let app = replication();
    let srv = |edit: fn(&mut TierSrv)| {
        let mut srv = TierSrv { endpoint: "http://127.0.0.1:1".to_string(), access_key: "a".to_string(), secret_key: "s".to_string(), bucket: "b".to_string(), ..Default::default() };
        edit(&mut srv);
        named(admin::SRV, &|tier| tier.srv = Some(srv.clone()))
    };
    let gcs = |edit: fn(&mut TierGCS)| {
        let mut gcs = TierGCS { bucket: "bucket".to_string(), creds: GCS_CREDENTIALS.to_string(), ..Default::default() };
        edit(&mut gcs);
        named(admin::GCS, &|tier| tier.gcs = Some(gcs.clone()))
    };
    for refused in [
        srv(|tier| tier.access_key.clear()),
        srv(|tier| tier.secret_key.clear()),
        srv(|tier| tier.bucket.clear()),
        srv(|tier| tier.endpoint = "no url".to_string()),
        gcs(|tier| tier.creds.clear()),
        gcs(|tier| tier.bucket.clear()),
        gcs(|tier| tier.creds = "not base64!".to_string()),
    ] {
        assert!(new_warm_backend(&app.repl, refused, false).await.is_err());
    }
}
