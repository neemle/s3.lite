use super::*;
use crate::internal::config::endpoint::tests::{reply, with_http};
use crate::internal::config::settings_tests::kvs;

#[test]
fn authentication_plugin_role_ids_are_stable_and_url_safe() {
    let endpoint = "https://identity.example.org/authenticate";
    assert_eq!(
        plugin_resource_id(endpoint, "").unwrap(),
        "idmp-WQ2QEY1QFK0VJLRb2QWIW1LsWtI"
    );
    assert_eq!(plugin_resource_id(endpoint, "Read_Only-2").unwrap(), "idmp-Read_Only-2");
    for invalid in ["tenant/backup", "backup=", "backup jobs", "équipe"] {
        assert!(plugin_resource_id(endpoint, invalid).is_err());
    }
}

#[tokio::test]
async fn plugin_is_absent_when_no_endpoint_is_configured() {
    assert!(!enabled(&KVS::default()));
    let configured = KVS(vec![config::KV {
        key: URL.into(),
        value: "https://identity.example.org/authenticate".into(),
        ..Default::default()
    }]);
    assert!(enabled(&configured));
    assert!(new(CancellationToken::new(), Args::default()).is_none());
    let (settings, outcome) = lookup_config(&DEFAULT_KVS, None, None, "eu-west-1").await;
    outcome.unwrap();
    assert!(settings.url.is_none());
    let empty_settings = Args { url: Some(xnet::URL::default()), ..Default::default() };
    assert!(new(CancellationToken::new(), empty_settings).is_none());
}

#[tokio::test]
async fn authentication_rejects_a_transport_endpoint_with_a_token_but_no_url() {
    let shutdown = CancellationToken::new();
    shutdown.cancel();
    let settings = Args {
        url: Some(xnet::URL::default()),
        auth_token: "retained-webhook-credential".into(),
        ..Default::default()
    };
    let role = settings.role_arn.clone();
    let plugin = new(shutdown, settings).unwrap();
    let error = with_http(
        |_| async { panic!("an incomplete webhook URL must fail before sending") },
        plugin.authenticate(role, "identity-token"),
    ).await.err().expect("an empty URL must fail");
    assert_eq!(error.downcast_ref(), Some(&url::ParseError::RelativeUrlWithoutBase));
}

#[tokio::test]
async fn an_authentication_plugin_requires_a_policy_before_probing_and_keeps_its_role() {
    for (values, expected) in [
        (&[("unknown", "value")][..], "unknown"),
        (&[(URL, "not-http")][..], "unexpected scheme"),
        (&[(URL, "https://identity.example/authenticate")][..], "role policy must"),
        (&[(URL, "https://identity.example/authenticate"), (ROLE_POLICY, "read"), (ROLE_ID, "invalid id")][..], "Role ID must match"),
    ] {
        let (settings, result) = lookup_config(&kvs(values), None, None, "eu-west-1").await;
        assert!(settings.url.is_none());
        assert!(result.unwrap_err().to_string().contains(expected));
    }

    let values = kvs(&[(URL, "https://identity.example/authenticate"), (ROLE_POLICY, "read-backups"), (ROLE_ID, "backup")]);
    let (settings, outcome) = with_http(|request| async move {
        assert_eq!(request.url().path(), "/authenticate");
        Ok(reply(204, ""))
    }, lookup_config(&values, Some(reqwest::Client::new()), None, "eu-west-1")).await;
    outcome.unwrap();
    let role = arn::new_iam_role_arn("idmp-backup", "eu-west-1").unwrap();
    assert_eq!(settings.role_arn, role);
    assert!(enabled(&values));
    let shutdown = CancellationToken::new();
    shutdown.cancel();
    let plugin = new(shutdown, settings).unwrap();
    assert_eq!(plugin.get_role_info()[&role], "read-backups");
    tokio::time::timeout(std::time::Duration::from_secs(1), async {
        while Arc::strong_count(&plugin) > 1 {
            tokio::task::yield_now().await;
        }
    }).await.expect("health check should release the plugin on shutdown");
}
