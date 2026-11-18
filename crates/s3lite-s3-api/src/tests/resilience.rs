//! What the server answers while it is not ready or overloaded: throttling, a frozen service, services that are not installed,
//! a missing object layer and handlers that panic.
use super::{run, Gateway, Req, Setup};
use http::StatusCode;
use s3lite_services::cmd::RequestsPool;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

#[test]
fn a_request_over_the_limit_waits_and_then_gets_too_many_requests() {
    run(async {
        let site = Gateway::start(Setup::bare()).await;
        let name = site.bucket_name("throttle");
        assert_eq!(Req::put(&name).send(&site).await.status, StatusCode::OK);
        let pool = Arc::new(RequestsPool::new(1));
        let held = pool.sem.clone().acquire_owned().await.expect("a slot");
        site.state.cfg.api_config.mu.write().requests_pool = Some(pool.clone());
        let started = std::time::Instant::now();
        let refused = Req::head(&name).send(&site).await;
        assert_eq!(refused.error_code(), "TooManyRequests", "{}", refused.shown());
        assert!(started.elapsed() >= std::time::Duration::from_secs(9), "the request waited for its deadline");
        assert_eq!(refused.header("x-ratelimit-limit"), "1");
        drop(held);
        let served = Req::head(&name).send(&site).await;
        assert_eq!(served.status, StatusCode::OK, "{}", served.shown());
        assert_eq!(served.header("x-ratelimit-remaining"), "0");
        assert_eq!(pool.len(), 0, "the slot is back once the answer is read");
    });
}

#[test]
fn a_frozen_service_holds_the_requests_until_it_is_thawed() {
    run(async {
        let site = Gateway::start(Setup::bare()).await;
        let name = site.bucket_name("freeze");
        assert_eq!(Req::put(&name).send(&site).await.status, StatusCode::OK);
        let thaw = CancellationToken::new();
        *site.state.life.service_freeze.write() = Some(Arc::new(thaw.clone()));
        let waiting = Req::head(&name).send(&site);
        let release = async {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            thaw.cancel();
        };
        let (reply, ()) = tokio::join!(waiting, release);
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.shown());
        let perf = Req::head(&name).header("x-s3lite-perf-test", "1").send(&site).await;
        assert!(perf.status == StatusCode::OK || perf.status.is_client_error(), "{}", perf.shown());
    });
}

#[test]
fn a_service_that_is_not_installed_is_a_503_and_not_a_crash() {
    run(async {
        let site = Gateway::start(Setup::bare()).await;
        let name = site.bucket_name("noservice");
        assert_eq!(Req::put(&name).send(&site).await.status, StatusCode::OK);
        site.state.buckets.policy_sys.svc_set(None);
        let refused = Req::get(&name).query("policy", "").send(&site).await;
        assert_eq!(refused.status, StatusCode::SERVICE_UNAVAILABLE, "{}", refused.shown());
        assert_eq!(refused.error_code(), "XMinioServerNotInitialized");
        assert!(refused.element("RequestId").is_some_and(|id| !id.is_empty()), "{}", refused.shown());
    });
}

#[test]
fn without_an_object_layer_the_operations_say_so() {
    run(async {
        let site = Gateway::start(Setup::bare()).await;
        let name = site.bucket_name("noobjects");
        assert_eq!(Req::put(&name).send(&site).await.status, StatusCode::OK);
        *site.state.infra.objects.write() = None;
        let refused = Req::head(&name).send(&site).await;
        assert_eq!(refused.status, StatusCode::SERVICE_UNAVAILABLE, "{}", refused.shown());
        let listed = Req::get("").send(&site).await;
        assert_eq!(listed.status, StatusCode::SERVICE_UNAVAILABLE, "{}", listed.shown());
    });
}

#[test]
fn a_site_whose_iam_is_not_ready_answers_a_retryable_error_for_other_keys() {
    run(async {
        let site = Gateway::start(Setup::bare()).await;
        *site.state.iam.iam_sys.write() = None;
        let other = Req::get("").user("somebody", "somebody-secret-key").send(&site).await;
        assert_eq!(other.status, StatusCode::SERVICE_UNAVAILABLE, "{}", other.shown());
        let root = Req::get("").send(&site).await;
        assert_eq!(root.status, StatusCode::SERVICE_UNAVAILABLE, "{}", root.shown());
    });
}
