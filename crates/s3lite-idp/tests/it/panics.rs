//! Panic paths: a close hook that panics reaches the caller (like in Go, nothing shields the caller) but never
//! leaves shared state held or poisoned; the unknown-role cases that used to panic now return errors.
use crate::common::{cfg, clean, client};
use crate::http::{HttpServer, Resp};
use crate::idp::Idp;
use s3lite_config::internal::config;
use s3lite_idp::internal::config::identity::{openid, plugin as authn};
use s3lite_kernel::domain::kernel::arn;
use s3lite_testkit::panic_message;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

async fn panics_with<F>(f: F) -> Option<String>
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    match tokio::spawn(f).await {
        Ok(()) => None,
        Err(error) if error.is_panic() => Some(panic_message(error.into_panic().as_ref())),
        Err(error) => panic!("task failed: {error}"),
    }
}

#[tokio::test]
async fn a_panicking_close_hook_of_the_authn_plugin_leaves_the_plugin_usable() {
    let _e = clean();
    let armed = Arc::new(AtomicBool::new(false));
    let server = HttpServer::start(|_, request| {
        if request.query("token").as_deref() == Some("boom") {
            Resp::text(500, "x")
        } else {
            Resp::json(200, &json!({"user": "u", "maxValiditySeconds": 3600, "claims": {}}))
        }
    });
    let kv = cfg(&[&format!("identity_plugin url={}/p role_policy=rw", server.base())]).kv(config::IDENTITY_PLUGIN_SUB_SYS, "_").clone();
    let a2 = armed.clone();
    let hook: Arc<dyn Fn(reqwest::Response) + Send + Sync> = Arc::new(move |_r| {
        if a2.load(Ordering::SeqCst) {
            panic!("close hook exploded");
        }
    });
    let (args, request) = authn::lookup_config(&kv, Some(client()), Some(hook), "").await;
    request.unwrap();
    let arn = args.role_arn.clone();
    let plugin = authn::new(CancellationToken::new(), args).unwrap();
    armed.store(true, Ordering::SeqCst);
    let (test_plugin, test_arn) = (plugin.clone(), arn.clone());
    let message = panics_with(async move {
        let _ = test_plugin.authenticate(test_arn, "boom").await;
    })
    .await;
    assert_eq!(message.as_deref(), Some("close hook exploded"));
    // the statistics lock is free and the next request works
    armed.store(false, Ordering::SeqCst);
    let _ = plugin.metrics();
    assert_eq!(plugin.authenticate(arn, "fine").await.unwrap().success.unwrap().user, "u");
}

#[tokio::test]
async fn a_panicking_close_hook_of_the_openid_lookup_does_not_poison_the_next_lookup() {
    let _e = clean();
    let idp = Idp::start();
    let line = format!("identity_openid config_url={} client_id=cid client_secret=s", idp.config_url());
    let hook: openid::CloseRespFn = Arc::new(|| panic!("discovery hook exploded"));
    let mut config = cfg(&[&line]);
    let message = panics_with(async move {
        let _ = openid::lookup_config(&mut config, Some(client()), Some(hook), "").await;
    })
    .await;
    assert_eq!(message.as_deref(), Some("discovery hook exploded"));
    let mut config = cfg(&[&line]);
    let openid_config = openid::lookup_config(&mut config, Some(client()), None, "").await.unwrap();
    assert!(openid_config.pub_keys.get("k1").is_some());
}

#[tokio::test]
async fn an_unknown_role_is_an_error_not_a_panic_when_loading_keys() {
    let _e = clean();
    let idp = Idp::start();
    let mut config = cfg(&[&format!("identity_openid config_url={} client_id=cid client_secret=s", idp.config_url())]);
    let openid_config = openid::lookup_config(&mut config, Some(client()), None, "").await.unwrap();
    let other = arn::new_iam_role_arn("nope", "").unwrap();
    let error = openid_config.populate_public_key(other.clone()).await.unwrap_err().to_string();
    assert_eq!(error, format!("Role {} does not exist", other));
}

#[tokio::test]
async fn looking_up_a_user_of_a_role_without_a_vendor_provider_reports_an_enabled_user() {
    let _e = clean();
    let idp = Idp::start();
    let mut config = cfg(&[&format!("identity_openid config_url={} client_id=cid client_secret=s role_policy=rw", idp.config_url())]);
    let openid_config = openid::lookup_config(&mut config, Some(client()), None, "us-east-1").await.unwrap();
    let role = openid_config.provider_cfgs["_"].get_role_arn();
    let user = openid_config.lookup_user(&role, "someone").await.unwrap();
    assert_eq!((user.id.as_str(), user.enabled), ("someone", true));
}
