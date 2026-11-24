//! The help of the configuration and the check of a configuration before it is applied: every sub-system accepts its defaults and
//! refuses a setting that cannot be used.
use crate::prelude::*;
use crate::support::TestServer;
use s3lite_services::internal::config;

fn with_setting(settings: &str) -> config::Config {
    try_setting(settings).unwrap_or_else(|error| panic!("{settings}: {error}"))
}

fn try_setting(settings: &str) -> std::result::Result<config::Config, Error> {
    let mut configuration = new_server_config();
    configuration.set_kvs(settings, &config::DEFAULT_KVS.read())?;
    Ok(configuration)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_help_names_the_sub_systems_their_keys_and_the_environment_variables_that_set_them() {
    let _server = TestServer::start("config-help").await;
    let everything = get_help("", "", false).unwrap();
    assert!(everything.sub_sys.is_empty());

    let api = get_help("api", "", false).unwrap();
    assert_eq!(api.sub_sys, "api");
    assert!(!api.multiple_targets);
    assert!(api.keys_help.0.iter().any(|key| key.key == "requests_max"));
    assert!(get_help("api:ignored-target", "", false).is_ok(), "the target is not part of the sub-system");
    let one_key = get_help("api", "requests_max", false).unwrap();
    assert_eq!(one_key.keys_help.0.len(), 1);
    let from_environment = get_help("api", "requests_max", true).unwrap();
    assert_eq!(from_environment.keys_help.0[0].key, "S3LITE_API_REQUESTS_MAX");
    assert!(get_help("api", "no-such-key", false).err().unwrap().to_string().contains("unknown key no-such-key"));
    assert!(get_help("no-such-sub-system", "", false).err().unwrap().to_string().contains("unknown sub-system"));

    let webhook = get_help("notify_webhook", "", true).unwrap();
    assert!(webhook.multiple_targets);
    assert_eq!(webhook.keys_help.0[0].key, "S3LITE_NOTIFY_WEBHOOK_ENABLE", "a sub-system with targets is enabled per target");
    assert!(get_help("policy_opa", "", false).is_ok(), "a deprecated sub-system still has its help");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_default_configuration_is_valid_for_every_sub_system_and_for_all_of_them_at_once() {
    let server = TestServer::start("config-valid").await;
    let configuration = new_server_config();
    validate_config(server.app, &Ctx::background(), &configuration, "").await.expect("the defaults of all sub-systems");
    for sub_sys in ["api", "heal", "scanner", "site", "compression", "batch", "drive", "storage_class", "identity_tls", "etcd", "identity_openid", "identity_ldap", "identity_plugin", "policy_plugin", "policy_opa", "logger_webhook", "audit_webhook", "notify_webhook"] {
        validate_config(server.app, &Ctx::background(), &configuration, sub_sys).await.unwrap_or_else(|error| panic!("{sub_sys}: {error}"));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_setting_that_cannot_be_used_is_refused_for_its_sub_system() {
    let server = TestServer::start("config-invalid").await;
    let ctx = Ctx::background();
    let refused = [
        ("api", "api requests_max=many"),
        ("heal", "heal bitrotscan=sometimes"),
        ("scanner", "scanner speed=ludicrous"),
        ("site", "site name=not_a_valid_name!!"),
        ("compression", "compression allow_encryption=maybe"),
        ("batch", "batch replication_workers_wait=lots"),
        ("storage_class", "storage_class standard=EC:99"),
        ("identity_plugin", "identity_plugin url=http://127.0.0.1:1/auth role_policy=readwrite"),
        ("identity_openid", "identity_openid config_url=http://127.0.0.1:1/.well-known/openid-configuration client_id=a"),
        ("policy_plugin", "policy_plugin url=http://127.0.0.1:1/authz"),
        ("policy_opa", "policy_opa url=http://127.0.0.1:1/opa"),
        ("etcd", "etcd endpoints=http://127.0.0.1:1"),
        ("identity_ldap", "identity_ldap server_addr=127.0.0.1:1 user_dn_search_base_dn=dc=example,dc=org user_dn_search_filter=(uid=%s)"),
        ("logger_webhook", "logger_webhook:one endpoint=not-a-url"),
        ("etcd", "etcd endpoints=not-an-endpoint enable=maybe"),
    ];
    let mut accepted = Vec::new();
    for (sub_sys, setting) in refused {
        let Ok(configuration) = try_setting(setting) else { continue };
        if validate_config(server.app, &ctx, &configuration, sub_sys).await.is_ok() {
            accepted.push(setting);
        }
    }
    assert!(accepted.is_empty(), "settings that were not refused: {accepted:?}");
    let broken_scanner = with_setting("scanner speed=ludicrous");
    assert!(validate_config(server.app, &ctx, &broken_scanner, "").await.is_err(), "one broken sub-system fails the check of all");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_storage_class_cannot_be_checked_before_the_object_layer_exists() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let _server = TestServer::start("config-no-layer").await;
    let configuration = new_server_config();
    assert!(validate_config(app, &Ctx::background(), &configuration, "storage_class").await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_provider_that_cannot_be_asked_and_a_target_that_cannot_be_reached_are_refused() {
    let server = TestServer::start("config-unreachable").await;
    let ctx = Ctx::background();
    let openid = with_setting("identity_openid config_url=http://127.0.0.1:1/.well-known/openid-configuration client_id=a client_secret=b");
    assert!(validate_config(server.app, &ctx, &openid, "identity_openid").await.is_err());
    // a notification target is tried only when the request names it
    let line = "notify_kafka:1 enable=on brokers=127.0.0.1:1 topic=events";
    let kafka = with_setting(line);
    validate_config(server.app, &ctx, &kafka, "notify_kafka").await.expect("a target nobody asked for is not tried");
    let named = ctx.with_value(config::TargetsFromConfig(config::parse_config_target_id(&mut std::io::Cursor::new(line)).expect("the target of the line")));
    assert!(validate_config(server.app, &named, &kafka, "notify_kafka").await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_authorization_plugin_that_answers_is_accepted_without_the_legacy_opa() {
    let server = TestServer::start("config-plugin-answers").await;
    let plugin = s3lite_testkit::scripted_http::Fake::start(|_| s3lite_testkit::scripted_http::Resp::ok()).await;
    let configuration = with_setting(&format!("policy_plugin url=http://{}/authz", plugin.host()));
    validate_config(server.app, &Ctx::background(), &configuration, "policy_plugin").await.expect("the plugin is there");
}
