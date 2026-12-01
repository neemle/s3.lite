use super::*;
use crate::internal::config::endpoint::tests::{reply, with_http};
use crate::internal::config::settings_tests::kvs;
use crate::internal::config::policy::opa::set_policy_opa_config;
use s3lite_kernel::pkg::envname;

const ENV: [&str; 4] = [ENV_IAM_OPA_URL, ENV_IAM_OPA_AUTH_TOKEN, ENV_POLICY_OPA_URL, ENV_POLICY_OPA_AUTH_TOKEN];

struct Clean;
impl Drop for Clean {
    fn drop(&mut self) {
        for key in ENV {
            envname::drop_override(key);
        }
    }
}

#[tokio::test]
async fn old_and_current_opa_environment_overrides_take_priority_over_stored_settings() {
    let _lock = env::lock_set_env();
    let _clean = Clean;
    for name in ENV {
        envname::override_var(name, None);
    }
    let empty = lookup_config(&DEFAULT_KVS, None, None).await.unwrap();
    assert!(empty.url.is_none());
    assert!(!enabled(&DEFAULT_KVS));
    let invalid = kvs(&[(URL, "directory.example"), (AUTH_TOKEN, "stored-token")]);
    assert!(lookup_config(&invalid, None, None).await.is_err());
    assert!(lookup_config(&kvs(&[("invalid-setting", "on")]), None, None).await.is_err());

    let stored = kvs(&[(URL, "https://stored.example/check"), (AUTH_TOKEN, "stored-token")]);
    assert!(enabled(&stored));
    envname::override_var(ENV_POLICY_OPA_URL, Some("https://current.example/check"));
    envname::override_var(ENV_POLICY_OPA_AUTH_TOKEN, Some("current-token"));
    envname::override_var(ENV_IAM_OPA_URL, Some("https://legacy.example/check"));
    envname::override_var(ENV_IAM_OPA_AUTH_TOKEN, Some("legacy-token"));
    for (host, token, remove) in [
        ("legacy.example", "legacy-token", &[ENV_IAM_OPA_URL, ENV_IAM_OPA_AUTH_TOKEN][..]),
        ("current.example", "current-token", &[ENV_POLICY_OPA_URL, ENV_POLICY_OPA_AUTH_TOKEN][..]),
        ("stored.example", "stored-token", &[][..]),
    ] {
        let arguments = with_http(move |request| async move {
            assert_eq!(request.url().host_str(), Some(host));
            assert_eq!(request.headers()["authorization"], token);
            Ok(reply(204, ""))
        }, lookup_config(&stored, Some(reqwest::Client::new()), None)).await.unwrap();
        assert_eq!(arguments.url.unwrap().string(), format!("https://{host}/check"));
        assert_eq!(arguments.auth_token, token);
        assert!(arguments.transport.is_some());
        for key in remove {
            envname::override_var(key, None);
        }
    }

    let error = with_http(|_| async { Err(anyhow::anyhow!("OPA endpoint unavailable")) }, lookup_config(&stored, None, None)).await.err().unwrap();
    assert_eq!(error.to_string(), "OPA endpoint unavailable");
}

#[test]
fn legacy_opa_retains_a_configured_endpoint_and_token_as_kvs() {
    let mut saved = config::Config::default();
    set_policy_opa_config(&mut saved, &Args::default());
    assert!(!saved.contains_key(config::POLICY_OPA_SUB_SYS));
    let args = Args {
        url: Some(xnet::parse_httpurl("https://policy.example/check").unwrap()),
        auth_token: "fixture-policy-token".into(),
        ..Default::default()
    };
    set_policy_opa_config(&mut saved, &args);

    let current = &saved[config::POLICY_OPA_SUB_SYS][config::DEFAULT];
    assert_eq!(current.get_value(URL), "https://policy.example/check");
    assert_eq!(current.get_value(AUTH_TOKEN), "fixture-policy-token");
}
