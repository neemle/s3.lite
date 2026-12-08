use super::handle::{IamMetricsHandle, ScrapePolicy};
use crate::{AppState, AuthCtx, ReqHead, RequestAuthorization, metrics_authorize};
use http::{HeaderMap, Method};
use parking_lot::Mutex;
use s3lite_auth::jwt::MapClaims;
use s3lite_ctx::Ctx;
use s3lite_policy::domain::policy;
use s3lite_types::reloc::api_errors::APIErrorCode;
use std::sync::Arc;

enum Authentication {
    InvalidToken,
    NoClaims,
    Identified(MapClaims),
}

s3lite_service_core::impl_hub_any!(Authentication);

#[async_trait::async_trait]
impl RequestAuthorization for Authentication {
    async fn authorize_request(&self, _: &AuthCtx<'_>, _: &Ctx, _: &ReqHead, _: policy::Action) -> APIErrorCode {
        panic!("metrics must authenticate through the metrics bearer-token port");
    }

    async fn metrics_request_authenticate(
        &self,
        _: &AuthCtx<'_>,
        _: &Ctx,
        _: &ReqHead,
    ) -> anyhow::Result<(Option<MapClaims>, Vec<String>, bool)> {
        match self {
            Self::InvalidToken => anyhow::bail!("invalid signature"),
            Self::NoClaims => Ok((None, Vec::new(), false)),
            Self::Identified(claims) => Ok((Some(claims.clone()), vec!["monitoring".into()], false)),
        }
    }
}

fn claims(issuer: &str) -> MapClaims {
    let mut claims = MapClaims {
        access_key: "scraper".into(),
        ..Default::default()
    };
    claims.set_access_key("scraper");
    claims.set("iss", issuer.into());
    claims
}

fn scrape_head() -> ReqHead {
    ReqHead::new(
        &Method::GET,
        &"/s3lite/metrics/v3/cluster/health".parse().unwrap(),
        &HeaderMap::new(),
        "127.0.0.1:40000",
        false,
    )
}

#[tokio::test]
async fn a_metrics_scrape_rejects_unidentified_requests_and_other_token_issuers() {
    let app = AppState::new();
    let auth = AuthCtx::of(&app);
    for source in [
        Authentication::InvalidToken,
        Authentication::NoClaims,
        Authentication::Identified(claims("sts")),
    ] {
        app.iam.request_auth.svc_set(Some(Arc::new(source)));
        let denied = metrics_authorize(&auth, &Ctx::background(), &scrape_head())
            .await
            .unwrap_err();
        assert_eq!(denied.code, "AccessDenied");
        assert_eq!(denied.http_status_code, 403);
    }
}

#[tokio::test]
async fn a_prometheus_token_only_allows_a_scrape_when_its_iam_policy_allows_it() {
    let app = AppState::new();
    app.iam
        .request_auth
        .svc_set(Some(Arc::new(Authentication::Identified(claims("prometheus")))));
    let auth = AuthCtx::of(&app);
    for allow in [true, false] {
        let checks = Arc::new(Mutex::new(Vec::new()));
        app.iam.iam_sys.svc_set(Some(Arc::new(IamMetricsHandle {
            scrape_policy: Some(ScrapePolicy {
                allow,
                checks: checks.clone(),
            }),
            ..Default::default()
        })));
        let result = metrics_authorize(&auth, &Ctx::background(), &scrape_head()).await;
        if allow {
            result.unwrap();
        } else {
            assert_eq!(result.unwrap_err().code, "AccessDenied");
        }
        let checks = checks.lock();
        assert_eq!(checks.len(), 1);
        let check = &checks[0];
        assert_eq!(check.action, policy::Action::from(policy::PROMETHEUS_ADMIN_ACTION));
        assert_eq!(check.account_name, "scraper");
        assert_eq!(check.groups, ["monitoring"]);
        assert!(!check.is_owner);
        assert_eq!(
            check.claims.get("iss").and_then(|claim| claim.as_str()),
            Some("prometheus")
        );
    }
}
