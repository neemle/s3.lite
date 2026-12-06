use super::server_env_vars;
use s3lite_kernel::pkg::envname::{drop_override, override_var};

#[test]
fn reports_mask_configured_service_credentials() {
    let secrets = [
        "S3LITE_NOTIFY_WEBHOOK_AUTH_TOKEN_archive",
        "S3LITE_NOTIFY_WEBHOOK_AUTH_TOKEN_partner",
        "S3LITE_IDENTITY_OPENID_CLIENT_SECRET_staff",
        "S3LITE_LOGGER_WEBHOOK_AUTH_TOKEN",
        "SILO_AUDIT_WEBHOOK_AUTH_TOKEN_compliance",
        "S3LITE_IDENTITY_PLUGIN_AUTH_TOKEN",
        "S3LITE_POLICY_OPA_AUTH_TOKEN",
        "S3LITE_IAM_OPA_AUTHTOKEN",
        "S3LITE_POLICY_PLUGIN_AUTH_TOKEN",
        "S3LITE_NOTIFY_NATS_TOKEN_updates",
    ];
    let visible = "S3LITE_NOTIFY_WEBHOOK_ENDPOINT_archive_auth_token";
    let _restore = scopeguard::guard([secrets.as_slice(), &[visible]].concat(), |names| {
        for name in names {
            drop_override(name);
        }
    });
    for secret in secrets {
        override_var(secret, Some("placeholder-credential"));
    }
    override_var(visible, Some("https://audit.example.test"));

    let report = server_env_vars();
    for secret in secrets {
        assert_eq!(report[secret], "*** EXISTS, REDACTED ***", "{secret}");
    }
    assert_eq!(report[visible], "https://audit.example.test");
}
